//! Tokio async TCP listener and per-session I/O bridge to `uo-world`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, timeout};
use tracing::{debug, info, warn};
use uo_crypto::EncryptionPolicy;
use uo_protocol::{ClientPacket, ServerPacket};
use uo_types::ClientVersion;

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
    /// Packets that may wait for one client (backpressure). It is cut when they are more.
    pub outbound_queue_capacity: usize,
    /// How long a client may take to accept one packet, or the last ones before a disconnect,
    /// once the buffers of its connection are full. It is cut after that. The system reports room
    /// again only when about a third of its buffer (4 MiB at most on Linux) has gone out, so this
    /// must leave a slow client the time for that.
    pub write_timeout: Duration,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 2593)),
            encryption_policy: EncryptionPolicy::UnencryptedOnly,
            handshake_idle_timeout: Duration::from_secs(5),
            event_channel_capacity: 4096,
            // Over three times the most sent at once to somebody arriving among 100 players, 1000
            // creatures and 600 items: 1185 packets, of which up to 573 were waiting (issue #272).
            // Since issue #291 a view of the ground is sent 128 items a tick, however many it has.
            outbound_queue_capacity: 4096,
            write_timeout: Duration::from_secs(10),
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
    /// Close the client TCP connection cleanly after flushing queued packets, or as it is once
    /// [`NetConfig::write_timeout`] is over or when the queue is full.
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

/// The shard's end of one session.
#[derive(Debug)]
struct Outbox {
    queue: mpsc::Sender<SessionMsg>,
    /// Set once, by whoever ends the session before its queue does.
    cut: watch::Sender<Option<Cut>>,
}

/// An end that does not wait for the client.
#[derive(Debug, Clone)]
struct Cut {
    reason: String,
    at: Instant,
}

impl Outbox {
    /// Queues `packet`. A client whose queue is full is cut: with one packet left out it would
    /// show a world that is not the shard's, and nothing would ever correct it.
    fn send(&self, session: SessionId, packet: ServerPacket) {
        // Nothing may follow a packet that was left out.
        if self.cut.borrow().is_some() {
            return;
        }
        if let Err(TrySendError::Full(_)) = self.queue.try_send(SessionMsg::Send(packet)) {
            warn!(?session, "outbound session queue full; disconnecting");
            self.cut(NOT_READING, Instant::now());
        }
    }

    /// Ends the session once what is queued has gone out, and at the latest at `deadline`.
    fn disconnect(&self, reason: String, deadline: Instant) {
        let last = SessionMsg::Disconnect(reason.clone());
        let at = match self.queue.try_send(last) {
            Ok(()) => deadline,
            Err(_) => Instant::now(),
        };
        self.cut(&reason, at);
    }

    /// Sets when the session ends whatever its client does. The first call stands.
    fn cut(&self, reason: &str, at: Instant) {
        self.cut.send_if_modified(|cut| {
            let first = cut.is_none();
            if first {
                let reason = reason.to_string();
                *cut = Some(Cut { reason, at });
            }
            first
        });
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
    let sessions: Arc<tokio::sync::RwLock<std::collections::HashMap<SessionId, Outbox>>> =
        Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new()));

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
                            if let Some(outbox) = sessions_router.read().await.get(&session) {
                                outbox.send(session, packet);
                            }
                        }
                        NetCommand::Disconnect { session, reason } => {
                            if let Some(outbox) = sessions_router.read().await.get(&session) {
                                outbox.disconnect(reason, Instant::now() + config.write_timeout);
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
                            let (queue, sess_rx) = mpsc::channel(config.outbound_queue_capacity);
                            let (cut, cut_rx) = watch::channel(None);
                            sessions.write().await.insert(session, Outbox { queue, cut });

                            let events_tx_clone = events_tx.clone();
                            let sessions_clone = Arc::clone(&sessions);
                            let policy = config.encryption_policy;
                            let idle_timeout = config.handshake_idle_timeout;
                            let write_timeout = config.write_timeout;
                            let ends = Ends {
                                cut: cut_rx,
                                shutdown: shutdown_rx.clone(),
                            };

                            tokio::spawn(async move {
                                run_session(
                                    session,
                                    peer,
                                    stream,
                                    policy,
                                    idle_timeout,
                                    write_timeout,
                                    events_tx_clone,
                                    sess_rx,
                                    ends,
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

#[derive(Debug)]
enum SessionMsg {
    Send(ServerPacket),
    Disconnect(String),
}

/// Why a client that takes nothing more is cut.
const NOT_READING: &str = "the client does not read what it is sent";

static DIRECT: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("PROBE_DIRECT").is_some());

/// What ends a session from the server's side, whatever its client does.
struct Ends {
    cut: watch::Receiver<Option<Cut>>,
    shutdown: watch::Receiver<bool>,
}

impl Ends {
    /// Waits until the session must end, and returns why.
    async fn reached(&mut self) -> String {
        let cut = async {
            let cut = match self.cut.wait_for(Option::is_some).await {
                Ok(cut) => cut.clone(),
                Err(_) => None,
            };
            match cut {
                Some(Cut { reason, at }) => {
                    if *DIRECT && Instant::now() >= at {
                        return reason;
                    }
                    tokio::time::sleep_until(at).await;
                    reason
                }
                // The router is gone, and with it whoever could cut the session.
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            reason = cut => reason,
            _ = self.shutdown.changed() => "server shutdown".to_string(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_session(
    session: SessionId,
    peer: SocketAddr,
    mut stream: TcpStream,
    policy: EncryptionPolicy,
    handshake_idle_timeout: Duration,
    write_timeout: Duration,
    events_tx: mpsc::Sender<NetEvent>,
    mut out_rx: mpsc::Receiver<SessionMsg>,
    mut ends: Ends,
) {
    debug!(?session, %peer, "session connected");
    if events_tx
        .send(NetEvent::Connected { session, peer })
        .await
        .is_err()
    {
        return;
    }

    let mut sm = NetStateMachine::new(policy);
    let mut read_buf = [0u8; 4096];
    let handshake_deadline = tokio::time::sleep(handshake_idle_timeout);
    tokio::pin!(handshake_deadline);

    let mut past: Option<(Instant, u32, Instant)> = None;
    let mut told: Option<Instant> = None;
    let mut longest = Duration::ZERO;
    let mut turn = Instant::now();
    let disconnect_reason: String = loop {
        let now = Instant::now();
        longest = longest.max(now - turn);
        turn = now;
        let at = ends.cut.borrow().as_ref().map(|cut| cut.at);
        if let Some(at) = at {
            told.get_or_insert(now);
            if now >= at {
                past.get_or_insert((now, 0, at)).1 += 1;
            }
        }
        let awaiting_handshake = matches!(
            sm.state(),
            ProtocolState::AwaitingSeed
                | ProtocolState::LoginAwaitingAccount
                | ProtocolState::GameAwaitingLogin
        );

        tokio::select! {
            reason = ends.reached() => break reason,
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
                                // A client that reads nothing would hold this for good.
                                tokio::select! {
                                    written = timeout(write_timeout, stream.write_all(&wire)) => {
                                        match written {
                                            Ok(Ok(())) => {}
                                            Ok(Err(err)) => break format!("write error: {err}"),
                                            Err(_) => break NOT_READING.to_string(),
                                        }
                                    }
                                    reason = ends.reached() => break reason,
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

    if let Some((first, turns, at)) = past {
        eprintln!("Y ended {:?} past the deadline; seen past it {:?} after, then {turns} turns of the loop; heard of the cut {:?} before the deadline; longest turn {longest:?}", at.elapsed(), first - at, told.map(|t| at.saturating_duration_since(t)));
    }
    debug!(?session, reason = %disconnect_reason, "session disconnected");
    let _ = events_tx
        .send(NetEvent::Disconnected {
            session,
            reason: disconnect_reason,
        })
        .await;
}
