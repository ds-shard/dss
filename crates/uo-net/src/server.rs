//! Tokio async TCP listener and per-session I/O bridge to `uo-world`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};
use uo_crypto::EncryptionPolicy;
use uo_protocol::{ClientPacket, ServerPacket};
use uo_types::ClientVersion;
use uo_types::UohdMode;

use crate::state::{NetStateMachine, ProtocolState};

/// Unique monotonic session identifier assigned to each accepted TCP connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u64);

/// Network server configuration.
#[derive(Debug, Clone)]
pub struct NetConfig {
    /// TCP bind address (use `127.0.0.1:0` for ephemeral test ports, `0.0.0.0:2593` for production).
    pub bind_addr: SocketAddr,
    /// Login/Game encryption policy. `UnencryptedOnly` by default: the shard serves ClassicUO and
    /// GUO, which run unencrypted, and refuses the official client at its first login packet
    /// (RFC-0036). `Auto` would let an encrypted client log in, but its game login is refused.
    pub encryption_policy: EncryptionPolicy,
    /// Disconnect unauthenticated connections that fail to send seed/login within this timeout.
    pub handshake_idle_timeout: Duration,
    /// Bounded capacity for inbound `NetEvent` channel to `uo-world`.
    pub event_channel_capacity: usize,
    /// Bounded outbound queue per client session (backpressure).
    pub outbound_queue_capacity: usize,
    /// UOHD v1 framing for every session (RFC-0031): off by default, because a vanilla client
    /// misframes the UOHD layouts. With it on, client `0x02` and `0x08` frame at their UOHD
    /// lengths; `uo-world` offers the layouts before `0xA9` and sends them.
    pub uohd: UohdMode,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 2593)),
            encryption_policy: EncryptionPolicy::UnencryptedOnly,
            handshake_idle_timeout: Duration::from_secs(5),
            event_channel_capacity: 4096,
            outbound_queue_capacity: 512,
            uohd: UohdMode::Off,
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
    let next_id = Arc::new(AtomicU64::new(1));
    let mut accept_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = accept_shutdown.changed() => {
                    info!("uo-net accept loop shutting down");
                    break;
                }
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, peer)) => {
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
                            let uohd = config.uohd;
                            let idle_timeout = config.handshake_idle_timeout;

                            tokio::spawn(async move {
                                run_session(
                                    session,
                                    peer,
                                    stream,
                                    policy,
                                    uohd,
                                    idle_timeout,
                                    events_tx_clone,
                                    sess_rx,
                                    sess_shutdown,
                                )
                                .await;
                                sessions_clone.write().await.remove(&session);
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

#[allow(clippy::too_many_arguments)]
async fn run_session(
    session: SessionId,
    peer: SocketAddr,
    mut stream: TcpStream,
    policy: EncryptionPolicy,
    uohd: UohdMode,
    handshake_idle_timeout: Duration,
    events_tx: mpsc::Sender<NetEvent>,
    mut out_rx: mpsc::Receiver<SessionMsg>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    debug!(?session, %peer, "session connected");
    if events_tx
        .send(NetEvent::Connected { session, peer })
        .await
        .is_err()
    {
        return;
    }

    let mut sm = NetStateMachine::new(policy).with_uohd(uohd);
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
                        match sm.feed_bytes(&read_buf[..n]) {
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
                                        return;
                                    }
                                }
                            }
                            Err(err) => {
                                warn!(?session, %err, "framing/protocol violation; disconnecting");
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
}
