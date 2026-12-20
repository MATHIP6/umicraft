// SPDX-License-Identifier: MIT OR Apache-2.0

//! The tokio connection: framing + optional compression/encryption plumbing.
//!
//! Layer ordering matches the 1.8 protocol: a packet body is built with id +
//! fields, optionally zlib-framed ([`umicraft_protocol::Framing`]), then — as a
//! whole frame — encrypted with the CFB8 stream cipher before hitting the
//! socket. Reads run the reverse: decrypt raw socket bytes, accumulate into a
//! pending buffer, and peel whole frames off it, so a truncated TCP read is
//! simply "wait for more bytes" (frames only peek at complete varints).

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::time::Instant;
use umicraft_protocol::encryption::{AesCfb8Stream, ConnectionCiphers};
use umicraft_protocol::framing::MAX_PACKET_LEN;
use umicraft_protocol::varint::take_var_u32;
use umicraft_protocol::{EncodablePacket, Framing, ProtocolError};

use crate::error::NetError;

/// How long the server may stay silent before the connection is dropped:
/// MCP `NetworkManager`'s `ReadTimeoutHandler(30)` (`disconnect.timeout`).
/// Only received bytes reset it, so a client that keeps sending still times
/// out when the server goes quiet.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a TCP connect may take: netty's default `CONNECT_TIMEOUT_MILLIS`
/// (30 000), which the reference client keeps.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// A connected (or connecting) 1.8 client socket, half-duplicated for
/// concurrent-safe sequential use.
pub struct Connection {
    host: String,
    port: u16,
    read_half: OwnedReadHalf,
    write_half: OwnedWriteHalf,
    framing: Framing,
    read_cipher: Option<AesCfb8Stream>,
    write_cipher: Option<AesCfb8Stream>,
    /// Decrypted bytes not yet peeled into a complete frame.
    pending: Vec<u8>,
    /// Sliding window cursor into `pending`. Bytes in `0..cursor` have already
    /// been peeled into frames and do not need to be shifted until compaction.
    cursor: usize,
    /// Reusable socket read scratch (peeked decrypt target, 64 KiB).
    recv_buf: Vec<u8>,
    /// Reusable scratch buffer for encoding packet bodies.
    write_body_buf: Vec<u8>,
    /// Reusable scratch buffer for framed/encrypted write payloads.
    write_frame_buf: Vec<u8>,
    /// When the socket last delivered bytes; the read timeout counts from here.
    last_read: Instant,
    /// How long the server may stay silent ([`READ_TIMEOUT`] by default).
    read_timeout: Duration,
}

impl Connection {
    /// Opens a TCP connection after resolving `host` (DNS-resolvable or IP).
    ///
    /// On port 25565 a name is first looked up as a `_minecraft._tcp` SRV
    /// record; when one answers, its target host and port replace the typed
    /// ones, for the socket and for [`Connection::host`] / [`Connection::port`]
    /// (which the `Handshake` sends), as MCP `ServerAddress` does.
    ///
    /// The lookup is a separate step so that a name that does not resolve is
    /// told apart from a refused or timed out connection, as vanilla's
    /// `GuiConnecting` does (`UnknownHostException`).
    ///
    /// # Errors
    /// [`NetError::UnknownHost`] when the name gives no address,
    /// [`NetError::TimedOut`] after [`CONNECT_TIMEOUT`], [`NetError::Io`] on
    /// connect failure.
    pub async fn connect(host: &str, port: u16) -> Result<Self, NetError> {
        let target = crate::srv::minecraft_target(host, port).await;
        let (host, port) = target
            .as_ref()
            .map_or((host, port), |(host, port)| (host.as_str(), *port));
        let unknown = || NetError::UnknownHost {
            host: host.to_string(),
        };
        let addresses: Vec<_> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|_| unknown())?
            .collect();
        if addresses.is_empty() {
            return Err(unknown());
        }
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(&addresses[..]))
            .await
            .map_err(|_| NetError::TimedOut {
                operation: "connect",
            })??;
        // The vanilla client sets TCP_NODELAY (netty `TCP_NODELAY`). Without
        // it Nagle's algorithm holds a small packet until the previous one is
        // acknowledged, so a swing and its attack sent in one tick reached the
        // server about 40 ms apart (observed in a P6 capture).
        stream.set_nodelay(true)?;
        Ok(Self::adopt(stream, host, port))
    }

    /// Wraps an already-connected stream — the fake servers in
    /// `umicraft-testkit` use this on their accept side to share the exact
    /// production framing logic from both ends of a test socket.
    #[must_use]
    pub fn adopt(stream: TcpStream, host: &str, port: u16) -> Self {
        let (read_half, write_half) = stream.into_split();
        Self {
            host: host.to_string(),
            port,
            read_half,
            write_half,
            framing: Framing::Raw,
            read_cipher: None,
            write_cipher: None,
            pending: Vec::with_capacity(65536),
            cursor: 0,
            recv_buf: vec![0u8; 65536],
            write_body_buf: Vec::with_capacity(512),
            write_frame_buf: Vec::with_capacity(1024),
            last_read: Instant::now(),
            read_timeout: READ_TIMEOUT,
        }
    }

    /// Changes how long the server may stay silent before
    /// [`Connection::read_packet`] fails with [`NetError::TimedOut`].
    pub fn set_read_timeout(&mut self, timeout: Duration) {
        self.read_timeout = timeout;
    }

    /// The host part of the connect target (handshake default address).
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port of the connect target.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Applies a `Set Compression` threshold. A negative threshold disables
    /// the compression layer; zero compresses every packet, as MCP
    /// `NetworkManager.setCompressionTreshold` does (`>= 0` turns
    /// compression on).
    ///
    /// Left public for test instrumentation (fake servers that negotiate
    /// compression mid-stream).
    pub fn set_compression_threshold(&mut self, threshold: i32) {
        self.framing = if threshold < 0 {
            Framing::Raw
        } else {
            Framing::Compressed {
                threshold: threshold as u32,
            }
        };
    }

    /// Switches the connection to encrypted transport with `shared_secret`
    /// (16 bytes; key and IV are both the secret, per the 1.8 protocol).
    ///
    /// # Errors
    /// [`NetError::Protocol`] when the secret length is wrong.
    pub fn enable_encryption(&mut self, shared_secret: &[u8]) -> Result<(), NetError> {
        let ciphers = ConnectionCiphers::derive(shared_secret)?;
        self.write_cipher = Some(ciphers.encrypt);
        self.read_cipher = Some(ciphers.decrypt);
        Ok(())
    }

    /// Sends one packet: builds id + body, applies the framing/encryption
    /// layers, and flushes to the socket using reusable write scratch buffers.
    ///
    /// # Errors
    /// [`NetError`] on encode or transport failure.
    pub async fn write_packet<PKT: EncodablePacket>(
        &mut self,
        packet: &PKT,
    ) -> Result<(), NetError> {
        self.write_body_buf.clear();
        self.write_frame_buf.clear();
        self.write_body_buf.push(packet.packet_id());
        EncodablePacket::encode_body(packet, &mut self.write_body_buf)?;
        self.framing
            .write_frame(&mut self.write_frame_buf, &self.write_body_buf)?;
        if let Some(cipher) = self.write_cipher.as_mut() {
            cipher.encrypt(&mut self.write_frame_buf);
        }
        self.write_half.write_all(&self.write_frame_buf).await?;
        Ok(())
    }

    /// Sends multiple packets in a single encrypted batch flush.
    ///
    /// Encodes each packet into a contiguous write buffer and sends them
    /// via a single socket write syscall, avoiding per-packet TCP framing overhead.
    ///
    /// # Errors
    /// [`NetError`] on encode or transport failure.
    pub async fn write_packets<PKT: EncodablePacket>(
        &mut self,
        packets: &[PKT],
    ) -> Result<(), NetError> {
        if packets.is_empty() {
            return Ok(());
        }
        if packets.len() == 1 {
            return self.write_packet(&packets[0]).await;
        }
        self.write_frame_buf.clear();
        for packet in packets {
            self.write_body_buf.clear();
            self.write_body_buf.push(packet.packet_id());
            EncodablePacket::encode_body(packet, &mut self.write_body_buf)?;
            self.framing
                .write_frame(&mut self.write_frame_buf, &self.write_body_buf)?;
        }
        if let Some(cipher) = self.write_cipher.as_mut() {
            cipher.encrypt(&mut self.write_frame_buf);
        }
        self.write_half.write_all(&self.write_frame_buf).await?;
        Ok(())
    }

    /// Sends multiple packet references in a single encrypted batch flush.
    ///
    /// # Errors
    /// [`NetError`] on encode or transport failure.
    pub async fn write_packet_refs<PKT: EncodablePacket>(
        &mut self,
        packets: &[&PKT],
    ) -> Result<(), NetError> {
        if packets.is_empty() {
            return Ok(());
        }
        if packets.len() == 1 {
            return self.write_packet(packets[0]).await;
        }
        self.write_frame_buf.clear();
        for packet in packets {
            self.write_body_buf.clear();
            self.write_body_buf.push(packet.packet_id());
            EncodablePacket::encode_body(*packet, &mut self.write_body_buf)?;
            self.framing
                .write_frame(&mut self.write_frame_buf, &self.write_body_buf)?;
        }
        if let Some(cipher) = self.write_cipher.as_mut() {
            cipher.encrypt(&mut self.write_frame_buf);
        }
        self.write_half.write_all(&self.write_frame_buf).await?;
        Ok(())
    }

    /// Reads the next packet as `(id, body)`; unknown ids are returned to the
    /// caller for a per-state decision (the play state tolerates unknowable
    /// packet spam from real servers).
    ///
    /// Uses an $O(1)$ cursor sliding window over `pending` to eliminate repeated
    /// quadratic buffer shifting when multiple packets arrive in a single TCP read.
    ///
    /// The server may stay silent for the read timeout ([`READ_TIMEOUT`]
    /// unless [`Connection::set_read_timeout`] changed it) at most, counted
    /// from the last bytes it sent; dropping this future and calling it again
    /// does not restart that clock.
    ///
    /// # Errors
    /// [`NetError::ConnectionClosed`] on EOF, [`NetError::Protocol`] on
    /// malformed frames, [`NetError::Io`] on socket failure,
    /// [`NetError::TimedOut`] after the read timeout without data.
    pub async fn read_packet(&mut self) -> Result<(u8, Vec<u8>), NetError> {
        loop {
            let pending_slice = &self.pending[self.cursor..];
            let peeled = take_packet_slice(pending_slice, self.framing).map_err(|err| {
                tracing::warn!(pending_len = pending_slice.len(), framing = ?self.framing, %err, "frame split failed");
                err
            })?;
            if let Some(peeled) = peeled {
                self.cursor += peeled.bytes_consumed;
                if self.cursor == self.pending.len() {
                    self.pending.clear();
                    self.cursor = 0;
                }
                return Ok((peeled.packet_id, peeled.body));
            }

            // Compact pending buffer only before reading more socket data.
            if self.cursor > 0 {
                let remaining = self.pending.len() - self.cursor;
                self.pending.copy_within(self.cursor.., 0);
                self.pending.truncate(remaining);
                self.cursor = 0;
            }

            let deadline = self.last_read + self.read_timeout;
            let read = self.read_half.read(self.recv_buf.as_mut_slice());
            let n = tokio::time::timeout_at(deadline, read)
                .await
                .map_err(|_| NetError::TimedOut { operation: "read" })??;
            self.last_read = Instant::now();
            if n == 0 {
                return Err(NetError::ConnectionClosed);
            }
            let chunk = &mut self.recv_buf[..n];
            if let Some(cipher) = self.read_cipher.as_mut() {
                cipher.decrypt(chunk);
            }
            self.pending.extend_from_slice(chunk);
        }
    }
}

/// A parsed packet from the connection pending buffer.
struct PeeledPacket {
    bytes_consumed: usize,
    packet_id: u8,
    body: Vec<u8>,
}

/// Peels one complete packet `(id, body)` from `slice`, returning bytes consumed and the packet.
fn take_packet_slice(
    slice: &[u8],
    framing: Framing,
) -> Result<Option<PeeledPacket>, ProtocolError> {
    let mut consumed = 0usize;
    let Some(raw_len) = take_var_u32(slice, &mut consumed)? else {
        return Ok(None);
    };
    let packet_len = raw_len as usize;
    if packet_len > MAX_PACKET_LEN {
        return Err(ProtocolError::PacketTooLarge {
            size: packet_len,
            limit: MAX_PACKET_LEN,
        });
    }
    if packet_len == 0 {
        return Err(ProtocolError::Invariant("zero-length packet".to_string()));
    }
    let total = consumed + packet_len;
    if slice.len() < total {
        return Ok(None);
    }
    let frame = &slice[consumed..total];
    let (packet_id, body) = framing.unwrap_packet(frame)?;
    Ok(Some(PeeledPacket {
        bytes_consumed: total,
        packet_id,
        body,
    }))
}

/// Peels one complete framed packet (uncompressed) off `pending`, preferring
/// `Ok(None)` when the buffer holds an incomplete frame.
///
/// Kept for backward compatibility with framing unit tests.
#[cfg(test)]
fn take_framed_packet(
    pending: &mut Vec<u8>,
    framing: Framing,
) -> Result<Option<Vec<u8>>, ProtocolError> {
    let mut consumed = 0usize;
    let Some(raw_len) = take_var_u32(pending, &mut consumed)? else {
        return Ok(None);
    };
    let packet_len = raw_len as usize;
    if packet_len > MAX_PACKET_LEN {
        return Err(ProtocolError::PacketTooLarge {
            size: packet_len,
            limit: MAX_PACKET_LEN,
        });
    }
    if packet_len == 0 {
        // Same refusal as `Framing::read_frame`: no packet id can follow.
        return Err(ProtocolError::Invariant("zero-length packet".to_string()));
    }
    let total = consumed + packet_len;
    if pending.len() < total {
        return Ok(None);
    }
    let packet = framing.unwrap_body(&pending[consumed..total])?;
    pending.drain(..total);
    Ok(Some(packet))
}

#[cfg(test)]
mod tests {
    use super::*;
    use umicraft_protocol::State;

    fn push_var(pending: &mut Vec<u8>, value: u32) {
        umicraft_protocol::varint::write_var_u32(pending, value).unwrap();
    }

    #[tokio::test]
    async fn a_zero_threshold_compresses_and_a_negative_one_turns_compression_off() {
        // Regression: a zero threshold turned compression off, while 1.8.9
        // compresses every packet from `>= 0` on.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut connection = Connection::connect("127.0.0.1", port).await.unwrap();
        connection.set_compression_threshold(0);
        assert_eq!(connection.framing, Framing::Compressed { threshold: 0 });
        connection.set_compression_threshold(256);
        assert_eq!(connection.framing, Framing::Compressed { threshold: 256 });
        connection.set_compression_threshold(-1);
        assert_eq!(connection.framing, Framing::Raw);
    }

    #[tokio::test]
    async fn a_silent_server_times_out_even_when_the_read_is_restarted() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut connection = Connection::connect("127.0.0.1", port).await.unwrap();
        let (_server, _) = listener.accept().await.unwrap();
        connection.set_read_timeout(Duration::from_millis(200));
        // Dropping the read and starting it again (as the play loop does when
        // a command wins its race) must not restart the clock.
        for _ in 0..3 {
            let read =
                tokio::time::timeout(Duration::from_millis(50), connection.read_packet()).await;
            assert!(read.is_err(), "nothing to read yet");
        }
        let error = connection.read_packet().await.unwrap_err();
        assert!(matches!(error, NetError::TimedOut { operation: "read" }));
    }

    #[tokio::test]
    async fn a_connection_sends_small_packets_at_once() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let connection = Connection::connect("127.0.0.1", port).await.unwrap();
        assert!(connection.write_half.as_ref().nodelay().unwrap());
    }

    #[tokio::test]
    async fn a_name_without_an_address_is_an_unknown_host() {
        // `.invalid` never resolves (RFC 2606).
        let error = Connection::connect("no-such-host.invalid", 25565).await;
        assert!(
            matches!(error, Err(NetError::UnknownHost { ref host }) if host == "no-such-host.invalid")
        );
    }

    #[tokio::test]
    async fn a_closed_port_is_a_refused_connection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let error = Connection::connect("127.0.0.1", port).await;
        assert!(matches!(
            error,
            Err(NetError::Io(ref io)) if io.kind() == std::io::ErrorKind::ConnectionRefused
        ));
    }

    #[test]
    fn incomplete_frames_wait_for_more_bytes() {
        let mut pending = Vec::new();
        push_var(&mut pending, 10); // declares a 10-byte body...
                                    // ...but only 3 arrive: no frame is peeled, no error raised.
        pending.extend_from_slice(&[1, 2, 3]);
        assert!(take_framed_packet(&mut pending, Framing::Raw)
            .unwrap()
            .is_none());

        // The rest completes it.
        pending.extend_from_slice(&[4, 5, 6, 7, 8, 9, 10]);
        let packet = take_framed_packet(&mut pending, Framing::Raw)
            .unwrap()
            .unwrap();
        assert_eq!(packet, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        assert!(pending.is_empty());
    }

    #[test]
    fn multiple_frames_are_peeled_in_order() {
        let mut pending = Vec::new();
        push_var(&mut pending, 1);
        pending.push(0x41);
        push_var(&mut pending, 2);
        pending.extend_from_slice(&[0x42, 0x43]);
        assert_eq!(
            take_framed_packet(&mut pending, Framing::Raw).unwrap(),
            Some(vec![0x41])
        );
        assert_eq!(
            take_framed_packet(&mut pending, Framing::Raw).unwrap(),
            Some(vec![0x42, 0x43])
        );
    }

    #[test]
    fn compression_layer_is_unwrapped_by_take() {
        let mut pending = Vec::new();
        // Build [len][uncompressed-len 0][body] by hand for the passthrough.
        let body = vec![0x07u8; 40];
        let mut packet = umicraft_protocol::varint::var_u32_to_vec(0);
        packet.extend(&body);
        push_var(&mut pending, packet.len() as u32);
        pending.extend(&packet);
        let peeled = take_framed_packet(&mut pending, Framing::Compressed { threshold: 256 })
            .unwrap()
            .unwrap();
        assert_eq!(peeled, body);

        // Truly compressed body of a repetitive payload also round-trips.
        let framing_write = Framing::Compressed { threshold: 16 };
        let mut buffer = Vec::new();
        framing_write.write_frame(&mut buffer, &body).unwrap();
        pending.extend_from_slice(&buffer);
        assert_eq!(
            take_framed_packet(&mut pending, Framing::Compressed { threshold: 16 })
                .unwrap()
                .unwrap(),
            body
        );
    }

    #[test]
    fn hostile_declarations_error() {
        let mut pending = Vec::new();
        push_var(&mut pending, (MAX_PACKET_LEN as u64 + 1) as u32);
        assert!(matches!(
            take_framed_packet(&mut pending, Framing::Raw),
            Err(ProtocolError::PacketTooLarge { .. })
        ));

        let mut pending = Vec::new();
        push_var(&mut pending, 0);
        assert!(matches!(
            take_framed_packet(&mut pending, Framing::Raw),
            Err(ProtocolError::Invariant(_))
        ));
    }

    /// The unexpected-id reporting shape used by higher layers.
    #[test]
    fn unexpected_packet_error_is_typed() {
        let err = NetError::UnexpectedPacket {
            state: State::Login,
            id: 0x42,
        };
        assert!(err.to_string().contains("0x42"));
    }
}
