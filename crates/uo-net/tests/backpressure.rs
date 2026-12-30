//! What happens to a client that does not read what the shard sends it (issue #272), over real
//! loopback sockets.

#![allow(clippy::expect_used)]

use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::net::{TcpSocket, TcpStream};
use tokio::sync::oneshot;
use tokio::time::timeout;
use uo_net::{NetCommand, NetConfig, NetEvent, NetHandle, SessionId, spawn_network_server};
use uo_protocol::ServerPacket;
use uo_types::Serial;

/// Ends a test that hangs. No test may need it to pass: a busy machine is late (issue #646).
const PATIENCE: Duration = Duration::from_secs(120);

/// Letters of one [`numbered`] packet, two bytes each: more than a socket takes a few hundred of.
const TEXT: usize = 15_000;

async fn server(config: NetConfig) -> NetHandle {
    spawn_network_server(NetConfig {
        bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
        // These clients never log in.
        handshake_idle_timeout: Duration::from_secs(600),
        ..config
    })
    .await
    .expect("binds")
}

/// Leaves a client on a busy machine all the time it needs: only its queue can have it cut.
fn patient() -> NetConfig {
    NetConfig {
        write_timeout: PATIENCE,
        ..NetConfig::default()
    }
}

/// A client with a small receive buffer, and the session the server gave it.
async fn client(net: &mut NetHandle) -> (TcpStream, SessionId) {
    let socket = TcpSocket::new_v4().expect("a socket");
    socket.set_recv_buffer_size(4096).expect("a small buffer");
    let stream = socket.connect(net.local_addr).await.expect("connects");
    (stream, connected(net).await)
}

/// The session the server gave the client that just connected.
async fn connected(net: &mut NetHandle) -> SessionId {
    match timeout(PATIENCE, net.events_rx.recv()).await {
        Ok(Some(NetEvent::Connected { session, .. })) => session,
        other => panic!("no session: {other:?}"),
    }
}

/// A long message that carries `number` as its hue, which 0 would leave to the default.
fn numbered(number: u16) -> ServerPacket {
    ServerPacket::UnicodeMessage {
        serial: Serial::MINUS_ONE,
        graphic: 0xFFFF,
        msg_type: 0,
        hue: number,
        font: 3,
        lang: "ENU".to_string(),
        name: "System".to_string(),
        text: "a".repeat(TEXT),
    }
}

async fn send(net: &NetHandle, session: SessionId, packet: ServerPacket) {
    let sent = net.commands_tx.send(NetCommand::Send { session, packet });
    sent.await.expect("the router runs");
}

async fn disconnect(net: &NetHandle, session: SessionId) {
    let reason = "the shard said so".to_string();
    let sent = net
        .commands_tx
        .send(NetCommand::Disconnect { session, reason });
    sent.await.expect("the router runs");
}

/// Why `session` ended, or `None` when it is still there after [`PATIENCE`].
async fn ended(net: &mut NetHandle, session: SessionId) -> Option<String> {
    let wait = async {
        while let Some(event) = net.events_rx.recv().await {
            if let NetEvent::Disconnected {
                session: who,
                reason,
            } = event
                && who == session
            {
                return Some(reason);
            }
        }
        None
    };
    timeout(PATIENCE, wait).await.ok().flatten()
}

/// The numbers of the whole packets left in the stream, which must have ended.
async fn numbers(mut stream: TcpStream) -> Vec<u16> {
    let mut wire = Vec::new();
    // A connection cut with data under way may end in a reset.
    let _ = timeout(PATIENCE, stream.read_to_end(&mut wire))
        .await
        .expect("the server closed the connection");
    let (mut rest, mut found) = (&wire[..], Vec::new());
    while let [0xAE, high, low, ..] = *rest {
        let length = usize::from(u16::from_be_bytes([high, low]));
        let Some((packet, after)) = rest.split_at_checked(length) else {
            break;
        };
        found.push(u16::from_be_bytes([packet[10], packet[11]]));
        rest = after;
    }
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_whose_queue_is_full_is_cut_and_misses_nothing_before_that() {
    let mut net = server(NetConfig {
        outbound_queue_capacity: 16,
        ..NetConfig::default()
    })
    .await;
    let (mut stream, session) = client(&mut net).await;
    // It reads at first, so the session is surely writing when the rest comes.
    send(&net, session, numbered(1)).await;
    let mut head = [0; 3];
    stream.read_exact(&mut head).await.expect("a packet");
    let length = usize::from(u16::from_be_bytes([head[1], head[2]]));
    let mut body = vec![0; length - head.len()];
    stream.read_exact(&mut body).await.expect("all of it");
    for number in 2..=1000 {
        send(&net, session, numbered(number)).await;
    }
    let reason = ended(&mut net, session).await.expect("the client is cut");
    assert!(reason.contains("does not read"), "{reason}");
    let got = numbers(stream).await;
    assert!(got.len() < 999, "nothing was left out");
    assert!(
        got.iter().copied().eq(2..got.len() as u16 + 2),
        "a packet is missing: {got:?}"
    );
}

/// Slow, but never so slow that one write takes too long: only the disconnect can end it early.
/// Halfway it waits for that. A write that starts then is given up later than the disconnect is.
#[tokio::test(flavor = "multi_thread")]
async fn a_disconnect_does_not_wait_for_a_client_that_reads_slowly() {
    const SENT: u16 = 2000;
    let mut net = server(NetConfig {
        write_timeout: Duration::from_secs(1),
        ..NetConfig::default()
    })
    .await;
    let stream = TcpStream::connect(net.local_addr).await.expect("connects");
    let session = connected(&mut net).await;
    let all = usize::from(SENT) * TEXT * 2;
    let (over_tx, over_rx) = oneshot::channel::<()>();
    // At most 20 MB a second, of 60 MB.
    let reader = tokio::spawn(async move {
        let (mut stream, mut some, mut read) = (stream, vec![0; 60_000], 0);
        while read < all / 2 && stream.read_exact(&mut some).await.is_ok() {
            read += some.len();
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        let _ = over_rx.await;
        while let Ok(more @ 1..) = stream.read(&mut some).await {
            read += more;
        }
        read
    });
    for number in 1..=SENT {
        send(&net, session, numbered(number)).await;
    }
    disconnect(&net, session).await;
    let reason = ended(&mut net, session).await;
    assert_eq!(reason.as_deref(), Some("the shard said so"));
    over_tx.send(()).expect("the reader waits");
    let read = reader.await.expect("the reader ends");
    assert!(read < all, "it waited for all of it");
}

/// The shard's commands are handed out at once, whatever a session has to write: with a turn for the
/// session after every few of them, a disconnect behind many came seconds late (issue #646). One
/// thread, so that the turns are always the same.
#[tokio::test]
async fn a_disconnect_does_not_wait_for_what_was_sent_before_it_to_be_written() {
    const SENT: u16 = 2000;
    let mut net = server(NetConfig {
        write_timeout: Duration::ZERO,
        ..NetConfig::default()
    })
    .await;
    let (stream, session) = client(&mut net).await;
    // Without a wait, so that all of them are there when the server has its turn.
    for number in 1..=SENT {
        let packet = numbered(number);
        let sent = net
            .commands_tx
            .try_send(NetCommand::Send { session, packet });
        sent.expect("room for all");
    }
    disconnect(&net, session).await;
    let reason = ended(&mut net, session).await;
    assert_eq!(reason.as_deref(), Some("the shard said so"));
    let got = numbers(stream).await.len();
    assert!(got < 20, "{got} packets were written first");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stopped_reading_is_cut_though_little_is_sent() {
    let mut net = server(NetConfig {
        write_timeout: Duration::from_millis(300),
        outbound_queue_capacity: 4096,
        ..NetConfig::default()
    })
    .await;
    let (_stream, session) = client(&mut net).await;
    for number in 1..=1000 {
        send(&net, session, numbered(number)).await;
    }
    let reason = ended(&mut net, session).await.expect("the client is cut");
    assert!(reason.contains("does not read"), "{reason}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_reads_gets_everything_sent_before_its_disconnect() {
    let mut net = server(patient()).await;
    let (stream, session) = client(&mut net).await;
    let reader = tokio::spawn(numbers(stream));
    for number in 1..=200 {
        send(&net, session, numbered(number)).await;
    }
    disconnect(&net, session).await;
    let reason = ended(&mut net, session).await;
    assert_eq!(reason.as_deref(), Some("the shard said so"));
    let got = reader.await.expect("the reader ends");
    assert!(got.iter().copied().eq(1..=200), "{got:?}");
}

/// Somebody arriving in a crowded place is sent well over a thousand packets at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_is_slow_to_start_reading_is_not_cut() {
    let mut net = server(patient()).await;
    let (stream, session) = client(&mut net).await;
    for number in 1..=1500 {
        send(&net, session, numbered(number)).await;
    }
    disconnect(&net, session).await;
    let reader = tokio::spawn(numbers(stream));
    let reason = ended(&mut net, session).await;
    assert_eq!(reason.as_deref(), Some("the shard said so"));
    let got = reader.await.expect("the reader ends");
    assert!(got.iter().copied().eq(1..=1500), "{} packets", got.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shutdown_ends_a_session_that_is_stuck_writing() {
    let mut net = server(NetConfig {
        outbound_queue_capacity: 4096,
        ..NetConfig::default()
    })
    .await;
    let (_stream, session) = client(&mut net).await;
    for number in 1..=1000 {
        send(&net, session, numbered(number)).await;
    }
    // By then the buffers are full, and the session waits to write.
    tokio::time::sleep(Duration::from_millis(300)).await;
    net.shutdown();
    let reason = ended(&mut net, session).await;
    assert_eq!(reason.as_deref(), Some("server shutdown"));
}
