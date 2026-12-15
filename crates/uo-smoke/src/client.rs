//! [`WireClient`]: one client TCP connection to a shard.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpSocket, TcpStream};
use tokio::time::timeout;
use uo_crypto::huffman::HuffmanDecoder;
use uo_protocol::{ClientPacket, ServerPacket, decode_server_packet, encode_client_packet};
use uo_types::packet_table::{PacketLength, PacketLengthTable};
use uo_types::{ClientVersion, MAX_PACKET_SIZE};

/// How long a read or write waits by default before failing, so a hung server fails fast.
pub const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// Most decoded bytes buffered before a packet must be complete.
pub const MAX_DECODED_BUFFER: usize = MAX_PACKET_SIZE * 2;

/// One TCP connection to a shard, as a ClassicUO client makes it.
#[derive(Debug)]
pub struct WireClient {
    stream: TcpStream,
    version: ClientVersion,
    table: PacketLengthTable,
    huffman: Option<HuffmanDecoder>,
    decoded_buf: Vec<u8>,
    read_buf: Vec<u8>,
    read_timeout: Duration,
    wire_bytes_received: u64,
}

impl WireClient {
    /// Connects to `addr` with `TCP_NODELAY`, as a client of `version`.
    ///
    /// # Errors
    /// The connection failed or timed out.
    pub async fn connect(addr: SocketAddr, version: ClientVersion) -> Result<Self, String> {
        Self::connect_from(addr, None, version).await
    }

    /// Like [`Self::connect`], from the local address `local` when given (port chosen by the
    /// system), so many clients on one machine can look like different hosts on loopback.
    ///
    /// # Errors
    /// The local address could not be bound, or the connection failed or timed out.
    pub async fn connect_from(
        addr: SocketAddr,
        local: Option<IpAddr>,
        version: ClientVersion,
    ) -> Result<Self, String> {
        let connecting = async {
            match local {
                None => TcpStream::connect(addr).await,
                Some(ip) => {
                    let socket = if ip.is_ipv4() {
                        TcpSocket::new_v4()
                    } else {
                        TcpSocket::new_v6()
                    }?;
                    socket.bind(SocketAddr::new(ip, 0))?;
                    socket.connect(addr).await
                }
            }
        };
        let stream = timeout(READ_TIMEOUT, connecting)
            .await
            .map_err(|_| format!("timed out connecting to {addr}"))?
            .map_err(|e| format!("failed to connect to {addr}: {e}"))?;
        stream
            .set_nodelay(true)
            .map_err(|e| format!("failed to enable TCP_NODELAY on {addr}: {e}"))?;

        Ok(Self {
            stream,
            version,
            table: PacketLengthTable::for_version(version),
            huffman: None,
            decoded_buf: Vec::with_capacity(4096),
            read_buf: vec![0u8; 4096],
            read_timeout: READ_TIMEOUT,
            wire_bytes_received: 0,
        })
    }

    /// How long a read waits for the server before failing (default [`READ_TIMEOUT`]).
    pub const fn set_read_timeout(&mut self, read_timeout: Duration) {
        self.read_timeout = read_timeout;
    }

    /// Bytes received from the socket so far, as they came on the wire (compressed after
    /// `0x91`).
    #[must_use]
    pub const fn wire_bytes_received(&self) -> u64 {
        self.wire_bytes_received
    }

    /// The client version this connection speaks.
    #[must_use]
    pub const fn version(&self) -> ClientVersion {
        self.version
    }

    /// Starts Huffman-decoding everything the server sends from now on (right after `0x91`).
    pub fn enable_huffman(&mut self) {
        self.huffman = Some(HuffmanDecoder::new());
    }

    /// Writes `bytes` as they are and flushes.
    ///
    /// # Errors
    /// The write failed or timed out.
    pub async fn write_raw(&mut self, bytes: &[u8]) -> Result<(), String> {
        timeout(READ_TIMEOUT, self.stream.write_all(bytes))
            .await
            .map_err(|_| "timed out writing bytes to shard".to_string())?
            .map_err(|e| format!("TCP write error: {e}"))?;
        timeout(READ_TIMEOUT, self.stream.flush())
            .await
            .map_err(|_| "timed out flushing TCP stream".to_string())?
            .map_err(|e| format!("TCP flush error: {e}"))
    }

    /// Encodes and sends `pkt`, returning its length on the wire.
    ///
    /// # Errors
    /// The packet could not be encoded or written.
    pub async fn send_packet(&mut self, pkt: &ClientPacket) -> Result<usize, String> {
        let wire = encode_client_packet(pkt)
            .map_err(|e| format!("failed to encode client packet {pkt:?}: {e}"))?;
        let len = wire.len();
        self.write_raw(&wire).await?;
        Ok(len)
    }

    /// The next whole server packet, undecoded. Cancel-safe: dropping the future loses no
    /// bytes, so it can sit in a `select!` beside timers.
    ///
    /// # Errors
    /// The read timed out, the server closed the connection, or the stream is malformed.
    pub async fn next_raw_frame(&mut self) -> Result<Vec<u8>, String> {
        loop {
            if let Some(frame) = try_extract_frame(&mut self.decoded_buf, &self.table)? {
                return Ok(frame);
            }

            let n = timeout(self.read_timeout, self.stream.read(&mut self.read_buf))
                .await
                .map_err(|_| {
                    format!(
                        "timed out after {}s waiting for server packet (buffered {} decoded bytes)",
                        self.read_timeout.as_secs(),
                        self.decoded_buf.len()
                    )
                })?
                .map_err(|e| format!("TCP read error: {e}"))?;

            if n == 0 {
                return Err(format!(
                    "server closed TCP connection unexpectedly ({} partial decoded bytes buffered)",
                    self.decoded_buf.len()
                ));
            }

            self.wire_bytes_received += u64::try_from(n).unwrap_or(u64::MAX);
            let chunk = &self.read_buf[..n];
            if let Some(decoder) = self.huffman.as_mut() {
                decoder
                    .decompress(chunk, &mut self.decoded_buf, MAX_DECODED_BUFFER)
                    .map_err(|e| format!("Huffman decompression failed: {e}"))?;
            } else {
                if self.decoded_buf.len().saturating_add(chunk.len()) > MAX_DECODED_BUFFER {
                    return Err("uncompressed receive buffer overflow".to_string());
                }
                self.decoded_buf.extend_from_slice(chunk);
            }
        }
    }

    /// The next server packet, decoded.
    ///
    /// # Errors
    /// As [`Self::next_raw_frame`], or the packet does not decode.
    pub async fn next_packet(&mut self) -> Result<(Vec<u8>, ServerPacket), String> {
        let frame = self.next_raw_frame().await?;
        let pkt = decode_server_packet(&frame, self.version)
            .map_err(|e| format!("failed to decode server packet 0x{:02X}: {e}", frame[0]))?;
        Ok((frame, pkt))
    }

    /// Reads the next server packet, automatically replying to any `0xBD` ClientVersionRequest.
    ///
    /// # Errors
    /// As [`Self::next_packet`].
    pub async fn next_game_packet(&mut self) -> Result<(Vec<u8>, ServerPacket), String> {
        loop {
            let (frame, pkt) = self.next_packet().await?;
            if matches!(pkt, ServerPacket::ClientVersionRequest) {
                self.send_packet(&ClientPacket::ClientVersionReport {
                    version: self.version.to_string(),
                })
                .await?;
                continue;
            }
            return Ok((frame, pkt));
        }
    }

    /// Closes the connection.
    pub async fn shutdown(mut self) {
        let _ = self.stream.shutdown().await;
    }
}

/// Takes the first whole packet off the front of `buf`, if there is one.
///
/// # Errors
/// A dynamic packet declares a length below 3.
pub fn try_extract_frame(
    buf: &mut Vec<u8>,
    table: &PacketLengthTable,
) -> Result<Option<Vec<u8>>, String> {
    if buf.is_empty() {
        return Ok(None);
    }

    let packet_id = buf[0];
    let needed = match table.get(packet_id) {
        PacketLength::Fixed(len) => len,
        PacketLength::Dynamic => {
            if buf.len() < 3 {
                return Ok(None);
            }
            let dyn_len = usize::from(u16::from_be_bytes([buf[1], buf[2]]));
            if dyn_len < 3 {
                return Err(format!(
                    "server sent invalid dynamic packet length {dyn_len} for 0x{packet_id:02X}"
                ));
            }
            dyn_len
        }
    };

    if buf.len() < needed {
        return Ok(None);
    }

    let frame: Vec<u8> = buf.drain(..needed).collect();
    Ok(Some(frame))
}

#[cfg(test)]
mod tests {
    use super::*;
    use uo_crypto::huffman;
    use uo_protocol::encode_server_packet;
    use uo_types::Notoriety;

    #[test]
    fn try_extract_frame_handles_coalesced_huffman_stream() -> Result<(), String> {
        let table = PacketLengthTable::for_version(ClientVersion::DEFAULT_CLASSIC_UO);
        let p1 = encode_server_packet(&ServerPacket::SupportedFeatures {
            flags: 0x0003_801F,
            extended: true,
        })
        .map_err(|e| e.to_string())?;
        let p2 = encode_server_packet(&ServerPacket::MoveAck {
            sequence: 7,
            notoriety: Notoriety::Innocent,
        })
        .map_err(|e| e.to_string())?;
        let p3 = encode_server_packet(&ServerPacket::LoginComplete).map_err(|e| e.to_string())?;

        let mut wire = huffman::compress(&p1);
        huffman::compress_append(&p2, &mut wire);
        huffman::compress_append(&p3, &mut wire);

        let mut huff = HuffmanDecoder::new();
        let mut decoded = Vec::new();
        let mut frames = Vec::new();
        for b in &wire {
            huff.decompress(std::slice::from_ref(b), &mut decoded, MAX_DECODED_BUFFER)
                .map_err(|e| e.to_string())?;
            while let Some(frame) = try_extract_frame(&mut decoded, &table)? {
                frames.push(frame);
            }
        }

        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0], p1);
        assert_eq!(frames[1], p2);
        assert_eq!(frames[2], p3);
        assert!(decoded.is_empty());
        Ok(())
    }

    #[test]
    fn try_extract_frame_rejects_dynamic_length_below_three() {
        let table = PacketLengthTable::for_version(ClientVersion::DEFAULT_CLASSIC_UO);
        let mut buf = vec![0xAE, 0x00, 0x02];
        assert!(try_extract_frame(&mut buf, &table).is_err());
    }
}
