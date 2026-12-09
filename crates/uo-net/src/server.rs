//! Tokio async TCP listener and per-session I/O bridge to `uo-world`.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};
use uo_crypto::EncryptionPolicy;
use uo_protocol::{ClientPacket, ServerPacket};
use uo_types::ClientVersion;

use crate::phase::DEFAULT_MAX_PHASE_VIOLATIONS;
use crate::rate_limit::{IpRateLimiter, RateDecision, RateLimitConfig};
use crate::state::{NetStateMachine, ProtocolState};

/// Accepts between opportunistic [`IpRateLimiter::prune`] sweeps.
const PRUNE_EVERY_ACCEPTS: u64 = 256;

/// Unique monotonic session identifier assigned to each accepted TCP connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u64);

/// Network server configuration.
#[derive(Debug, Clone)]
pub struct NetConfig {
    /// TCP bind address (use `127.0.0.1:0` for ephemeral test ports, `0.0.0.0:2593` for production).
    pub bind_addr: SocketAddr,
    /// Login/Game encryption policy (`Auto` supports both ClassicUO and encrypted OSI clients).
    pub encryption_policy: EncryptionPolicy,
    /// Disconnect unauthenticated connections that fail to send seed/login within this timeout.
    pub handshake_idle_timeout: Duration,
    /// Bounded capacity for inbound `NetEvent` channel to `uo-world`.
    pub event_channel_capacity: usize,
    /// Bounded outbound queue per client session (backpressure).
    pub outbound_queue_capacity: usize,
    /// Per-IP connection rate limiting applied on accept (before any session state exists).
    pub rate_limit: RateLimitConfig,
    /// Dropped out-of-phase packets tolerated per session before disconnecting.
    pub max_phase_violations: u32,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 2593)),
            encryption_policy: EncryptionPolicy::Auto,
            handshake_idle_timeout: Duration::from_secs(5),
            event_channel_capacity: 4096,
            outbound_queue_capacity: 512,
            rate_limit: RateLimitConfig::default(),
            max_phase_violations: DEFAULT_MAX_PHASE_VIOLATIONS,
        }
    }
}

/// Inbound network events delivered from `uo-net` to `uo-world`.
#[derive(Debug, Clone)]
pub enum NetEvent {
    /// A new TCP connection was accepted (`TCP_NODELAY = true`).
    Connected {
        /// Assigned session identifier.
        session: SessionId,
        /// Client remote address.
        peer: SocketAddr,
    },
    /// A complete UO packet was framed and decoded for `session`.
    Packet {
        /// Session identifier.
        session: SessionId,
        /// Current detected client version.
        client_version: ClientVersion,
        /// Decoded client packet.
        packet: ClientPacket,
    },
    /// The connection closed cleanly or due to a protocol/I/O error.
    Disconnected {
        /// Session identifier.
        session: SessionId,
        /// Human-readable disconnect reason.
        reason: String,
    },
}

/// Outbound commands sent from `uo-world` back to a specific `uo-net` session task.
#[derive(Debug, Clone)]
pub enum NetCommand {
    /// Serialize (and Huffman-compress if post-`0x91`) and write `packet` to the client socket.
    Send {
        /// Target session.
        session: SessionId,
        /// Packet to send.
        packet: ServerPacket,
    },
    /// Close the client TCP connection cleanly after flushing queued packets.
    Disconnect {
        /// Target session.
        session: SessionId,
        /// Reason for logs.
        reason: String,
    },
}

/// Handle returned by [`spawn_network_server`] for `uo-world` and shutdown coordination.
#[derive(Debug)]
pub struct NetHandle {
    /// Actual bound TCP address (useful when binding `:0`).
    pub local_addr: SocketAddr,
    /// Receiver for inbound client events.
    pub events_rx: mpsc::Receiver<NetEvent>,
    /// Sender for outbound commands targeting active sessions.
    pub commands_tx: mpsc::Sender<NetCommand>,
    shutdown_tx: watch::Sender<bool>,
}

impl NetHandle {
    /// Triggers graceful shutdown of the TCP listener and active client tasks.
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

/// Binds the TCP listener and spawns the async `uo-net` acceptor + command router.
pub async fn spawn_network_server(config: NetConfig) -> std::io::Result<NetHandle> {
    let listener = TcpListener::bind(config.bind_addr).await?;
    let local_addr = listener.local_addr()?;
    info!(%local_addr, "uo-net TCP listener bound");

    let (events_tx, events_rx) = mpsc::channel(config.event_channel_capacity);
    let (commands_tx, mut commands_rx) = mpsc::channel::<NetCommand>(config.event_channel_capacity);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // Registry mapping SessionId -> per-session outbound command sender.
    let sessions: Arc<
        tokio::sync::RwLock<std::collections::HashMap<SessionId, mpsc::Sender<SessionMsg>>>,
    > = Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new()));

    // Spawn outbound command dispatcher task.
    let sessions_router = Arc::clone(&sessions);
    let mut router_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = router_shutdown.changed() => break,
                maybe_cmd = commands_rx.recv() => {
                    let Some(cmd) = maybe_cmd else { break };
                    match cmd {
                        NetCommand::Send { session, packet } => {
                            let tx = {
                                let guard = sessions_router.read().await;
                                guard.get(&session).cloned()
                            };
                            if let Some(tx) = tx
                                && tx.try_send(SessionMsg::Send(packet)).is_err()
                            {
                                warn!(?session, "outbound session queue full; dropping packet");
                            }
                        }
                        NetCommand::Disconnect { session, reason } => {
                            let tx = {
                                let guard = sessions_router.read().await;
                                guard.get(&session).cloned()
                            };
                            if let Some(tx) = tx {
                                let _ = tx.try_send(SessionMsg::Disconnect(reason));
                            }
                        }
                    }
                }
            }
        }
    });

    // Spawn TCP accept loop.
    let limiter = Arc::new(Mutex::new(IpRateLimiter::new(config.rate_limit.clone())));
    let next_id = Arc::new(AtomicU64::new(1));
    let mut accept_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut accept_count: u64 = 0;
        loop {
            tokio::select! {
                _ = accept_shutdown.changed() => {
                    info!("uo-net accept loop shutting down");
                    break;
                }
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, peer)) => {
                            let ip = peer.ip();
                            let accepted_at = Instant::now();
                            let decision = {
                                let mut guard = lock_limiter(&limiter);
                                accept_count = accept_count.wrapping_add(1);
                                if accept_count.is_multiple_of(PRUNE_EVERY_ACCEPTS) {
                                    guard.prune(accepted_at);
                                }
                                guard.try_acquire(ip, accepted_at)
                            };
                            if let RateDecision::Deny(reason) = decision {
                                debug!(%peer, ?reason, "connection refused by IP rate limiter");
                                drop(stream);
                                continue;
                            }
                            if let Err(err) = stream.set_nodelay(true) {
                                warn!(%peer, %err, "failed to set TCP_NODELAY");
                            }
                            let session = SessionId(next_id.fetch_add(1, Ordering::Relaxed));
                            let (sess_tx, sess_rx) = mpsc::channel(config.outbound_queue_capacity);
                            sessions.write().await.insert(session, sess_tx);

                            let events_tx_clone = events_tx.clone();
                            let sessions_clone = Arc::clone(&sessions);
                            let sess_shutdown = shutdown_rx.clone();
                            let policy = config.encryption_policy;
                            let idle_timeout = config.handshake_idle_timeout;
                            let max_violations = config.max_phase_violations;
                            let limiter_clone = Arc::clone(&limiter);

                            tokio::spawn(async move {
                                let outcome = run_session(
                                    session,
                                    peer,
                                    stream,
                                    NetStateMachine::new(policy)
                                        .with_max_phase_violations(max_violations),
                                    idle_timeout,
                                    events_tx_clone,
                                    sess_rx,
                                    sess_shutdown,
                                )
                                .await;
                                sessions_clone.write().await.remove(&session);
                                let now = Instant::now();
                                let mut guard = lock_limiter(&limiter_clone);
                                guard.release(ip, now);
                                match outcome {
                                    SessionOutcome::Abusive => {
                                        if let Some(backoff) = guard.record_failure(ip, now) {
                                            warn!(%peer, ?backoff, "IP backed off after repeated session failures");
                                        }
                                    }
                                    SessionOutcome::Handshaken => guard.record_success(ip),
                                    SessionOutcome::Neutral => {}
                                }
                            });
                        }
                        Err(err) => {
                            warn!(%err, "TCP accept error");
                        }
                    }
                }
            }
        }
    });

    Ok(NetHandle {
        local_addr,
        events_rx,
        commands_tx,
        shutdown_tx,
    })
}

enum SessionMsg {
    Send(ServerPacket),
    Disconnect(String),
}

/// How a session ended, as seen by the IP rate limiter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionOutcome {
    /// Protocol violation or handshake idle timeout (counts toward backoff).
    Abusive,
    /// Completed a login (`0xA0` relay) or game (`0x91`) handshake (clears penalties).
    Handshaken,
    /// Anything else (shutdown, I/O error, world-initiated disconnect before handshake).
    Neutral,
}

/// Locks the shared limiter, recovering from poisoning (the limiter holds no invariants that a
/// panicking holder could break mid-update in a way that matters for admission decisions).
fn lock_limiter(limiter: &Mutex<IpRateLimiter>) -> MutexGuard<'_, IpRateLimiter> {
    limiter
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[allow(clippy::too_many_arguments)]
async fn run_session(
    session: SessionId,
    peer: SocketAddr,
    mut stream: TcpStream,
    mut sm: NetStateMachine,
    handshake_idle_timeout: Duration,
    events_tx: mpsc::Sender<NetEvent>,
    mut out_rx: mpsc::Receiver<SessionMsg>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> SessionOutcome {
    debug!(?session, %peer, "session connected");
    if events_tx
        .send(NetEvent::Connected { session, peer })
        .await
        .is_err()
    {
        return SessionOutcome::Neutral;
    }

    let mut handshaken = false;
    let mut abusive = false;
    let mut read_buf = [0u8; 4096];
    let handshake_deadline = tokio::time::sleep(handshake_idle_timeout);
    tokio::pin!(handshake_deadline);

    let disconnect_reason: String = loop {
        let awaiting_handshake = matches!(
            sm.state(),
            ProtocolState::AwaitingSeed
                | ProtocolState::LoginAwaitingAccount
                | ProtocolState::GameAwaitingLogin
        );

        tokio::select! {
            _ = shutdown_rx.changed() => {
                break "server shutdown".to_string();
            }
            () = &mut handshake_deadline, if awaiting_handshake => {
                abusive = true;
                break "handshake idle timeout".to_string();
            }
            maybe_out = out_rx.recv() => {
                let Some(msg) = maybe_out else {
                    break "command channel closed".to_string();
                };
                match msg {
                    SessionMsg::Send(pkt) => {
                        let is_relay = matches!(pkt, ServerPacket::PlayServerRelay { .. });
                        match sm.encode_outbound(&pkt) {
                            Ok(wire) => {
                                if let Err(err) = stream.write_all(&wire).await {
                                    break format!("write error: {err}");
                                }
                                if is_relay {
                                    sm.mark_relay_sent();
                                }
                            }
                            Err(err) => {
                                break format!("encode error: {err}");
                            }
                        }
                    }
                    SessionMsg::Disconnect(reason) => {
                        let _ = stream.shutdown().await;
                        break reason;
                    }
                }
            }
            read_res = stream.read(&mut read_buf) => {
                match read_res {
                    Ok(0) => break "peer closed connection".to_string(),
                    Ok(n) => {
                        let fed = sm.feed_bytes(&read_buf[..n]);
                        handshaken |= matches!(
                            sm.state(),
                            ProtocolState::LoginRelaySent | ProtocolState::InGame
                        );
                        match fed {
                            Ok(packets) => {
                                let client_version = sm.client_version();
                                for packet in packets {
                                    if events_tx
                                        .send(NetEvent::Packet {
                                            session,
                                            client_version,
                                            packet,
                                        })
                                        .await
                                        .is_err()
                                    {
                                        return SessionOutcome::Neutral;
                                    }
                                }
                            }
                            Err(err) => {
                                warn!(?session, %err, "framing/protocol violation; disconnecting");
                                abusive = true;
                                break err.to_string();
                            }
                        }
                    }
                    Err(err) => {
                        break format!("read error: {err}");
                    }
                }
            }
        }
    };

    debug!(?session, reason = %disconnect_reason, "session disconnected");
    let _ = events_tx
        .send(NetEvent::Disconnected {
            session,
            reason: disconnect_reason,
        })
        .await;
    if abusive {
        SessionOutcome::Abusive
    } else if handshaken {
        SessionOutcome::Handshaken
    } else {
        SessionOutcome::Neutral
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    #[tokio::test]
    async fn accept_path_refuses_ips_over_the_rate_limit() {
        let mut handle = spawn_network_server(NetConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            rate_limit: RateLimitConfig {
                max_attempts_per_window: 1,
                window: Duration::from_secs(60),
                ..RateLimitConfig::default()
            },
            ..NetConfig::default()
        })
        .await
        .expect("bind");

        let _first = TcpStream::connect(handle.local_addr)
            .await
            .expect("connect 1");
        let ev = timeout(Duration::from_secs(5), handle.events_rx.recv())
            .await
            .expect("event in time")
            .expect("event");
        assert!(matches!(ev, NetEvent::Connected { .. }));

        // Second attempt inside the window: the listener closes it without creating a session.
        let mut second = TcpStream::connect(handle.local_addr)
            .await
            .expect("connect 2");
        let mut buf = [0u8; 1];
        let read = timeout(Duration::from_secs(5), second.read(&mut buf))
            .await
            .expect("closed in time");
        assert!(matches!(read, Ok(0) | Err(_)));
        assert!(
            timeout(Duration::from_millis(200), handle.events_rx.recv())
                .await
                .is_err(),
            "refused connection must not emit NetEvent::Connected"
        );
        handle.shutdown();
    }
}
