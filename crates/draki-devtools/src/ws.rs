//! Minimal RFC 6455 WebSocket handshake and frame codec built purely on `std::io`.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY};
use base64::Engine as _;

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
const MAX_FRAGMENTS_PER_MESSAGE: usize = 1024;
/// Maximum time allowed to finish reading a frame or fragmented message once its first byte arrives.
pub const FRAME_READ_DEADLINE: Duration = Duration::from_secs(10);

const OPCODE_CONTINUATION: u8 = 0x0;
const OPCODE_TEXT: u8 = 0x1;
const OPCODE_BINARY: u8 = 0x2;
const OPCODE_CLOSE: u8 = 0x8;
const OPCODE_PING: u8 = 0x9;
const OPCODE_PONG: u8 = 0xA;

/// Decoded WebSocket message or control frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsFrame {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close(Vec<u8>),
}

/// Computes the RFC 6455 §1.3 `Sec-WebSocket-Accept` header value for a client `Sec-WebSocket-Key`.
///
/// RFC 6455 §1.3 mandates SHA-1 strictly for the WebSocket upgrade handshake token.
pub fn compute_accept_key(sec_websocket_key: &str) -> String {
    let mut ctx = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    ctx.update(sec_websocket_key.trim().as_bytes());
    ctx.update(WS_GUID.as_bytes());
    let digest = ctx.finish();
    base64::engine::general_purpose::STANDARD.encode(digest.as_ref())
}

/// Writes the HTTP `101 Switching Protocols` WebSocket handshake response.
pub fn write_handshake_response(
    writer: &mut impl Write,
    sec_websocket_key: &str,
) -> io::Result<()> {
    let accept = compute_accept_key(sec_websocket_key);
    write!(
        writer,
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\
         \r\n"
    )?;
    writer.flush()
}

enum FragmentKind {
    Text,
    Binary,
}

struct FragmentBuffer {
    kind: FragmentKind,
    data: Vec<u8>,
}

/// Reads the next WebSocket frame.
///
/// Returns `Ok(None)` when the read times out on a frame boundary so callers can poll `shutdown`.
/// Once any byte of a frame arrives, the remaining bytes (and any continuation fragments) must
/// complete within [`FRAME_READ_DEADLINE`] or `io::ErrorKind::TimedOut` is returned.
pub fn read_frame(reader: &mut impl Read, shutdown: &AtomicBool) -> io::Result<Option<WsFrame>> {
    // Public decoder accepts server (unmasked) and client (masked) frames.
    let mut ingress = WsIngress::lenient();
    read_frame_stateful(reader, shutdown, FRAME_READ_DEADLINE, &mut ingress)
}

#[cfg(test)]
pub(crate) fn read_frame_with_deadline(
    reader: &mut impl Read,
    shutdown: &AtomicBool,
    frame_timeout: Duration,
) -> io::Result<Option<WsFrame>> {
    let mut ingress = WsIngress::lenient();
    read_frame_stateful(reader, shutdown, frame_timeout, &mut ingress)
}

/// In-progress fragmented message preserved across interleaved control frames.
pub(crate) struct WsIngress {
    fragment: Option<FragmentBuffer>,
    fragment_count: usize,
    frame_deadline: Option<Instant>,
    /// When true, unmasked frames are rejected (RFC 6455 §5.1 client-to-server).
    require_mask: bool,
}

impl Default for WsIngress {
    fn default() -> Self {
        Self {
            fragment: None,
            fragment_count: 0,
            frame_deadline: None,
            require_mask: true,
        }
    }
}

impl WsIngress {
    fn lenient() -> Self {
        Self {
            require_mask: false,
            ..Self::default()
        }
    }
}

pub(crate) fn read_frame_stateful(
    reader: &mut impl Read,
    shutdown: &AtomicBool,
    frame_timeout: Duration,
    ingress: &mut WsIngress,
) -> io::Result<Option<WsFrame>> {
    loop {
        if ingress.fragment.is_some() {
            if shutdown.load(Ordering::Acquire) {
                return Ok(None);
            }
            if ingress.frame_deadline.is_some_and(|d| Instant::now() >= d) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "websocket fragmented frame read timed out",
                ));
            }
        }

        if ingress.fragment.is_none() {
            ingress.frame_deadline = None;
            ingress.fragment_count = 0;
        }

        let first_byte = match read_first_byte(reader)? {
            Some(b) => b,
            None => {
                if ingress.fragment.is_none() || shutdown.load(Ordering::Acquire) {
                    return Ok(None);
                }
                if ingress.frame_deadline.is_some_and(|d| Instant::now() >= d) {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "websocket fragmented frame read timed out",
                    ));
                }
                continue;
            }
        };

        let deadline = *ingress.frame_deadline.get_or_insert_with(|| {
            Instant::now()
                .checked_add(frame_timeout)
                .unwrap_or_else(Instant::now)
        });

        let mut second = [0u8; 1];
        read_exact_retry(reader, &mut second, shutdown, deadline)?;
        let fin = (first_byte & 0x80) != 0;
        let opcode = first_byte & 0x0F;
        let masked = (second[0] & 0x80) != 0;
        let len_code = second[0] & 0x7F;

        let payload_len: usize = match len_code {
            126 => {
                let mut ext = [0u8; 2];
                read_exact_retry(reader, &mut ext, shutdown, deadline)?;
                u16::from_be_bytes(ext) as usize
            }
            127 => {
                let mut ext = [0u8; 8];
                read_exact_retry(reader, &mut ext, shutdown, deadline)?;
                let len64 = u64::from_be_bytes(ext);
                usize::try_from(len64).map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "websocket frame length overflow",
                    )
                })?
            }
            len => len as usize,
        };

        if payload_len > MAX_FRAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "websocket frame exceeds maximum size",
            ));
        }
        let is_control = matches!(opcode, OPCODE_CLOSE | OPCODE_PING | OPCODE_PONG);
        if is_control && !fin {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "fragmented websocket control frame",
            ));
        }
        if is_control && payload_len > 125 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "websocket control frame exceeds 125 bytes",
            ));
        }
        if ingress.require_mask && !masked {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "websocket client frames must be masked",
            ));
        }

        let payload = if masked {
            let mut mask_key = [0u8; 4];
            read_exact_retry(reader, &mut mask_key, shutdown, deadline)?;
            let mut payload = read_payload_chunked(reader, payload_len, shutdown, deadline)?;
            for (idx, byte) in payload.iter_mut().enumerate() {
                *byte ^= mask_key[idx % 4];
            }
            payload
        } else {
            read_payload_chunked(reader, payload_len, shutdown, deadline)?
        };
        match opcode {
            OPCODE_PING => return Ok(Some(WsFrame::Ping(payload))),
            OPCODE_PONG => return Ok(Some(WsFrame::Pong(payload))),
            OPCODE_CLOSE => return Ok(Some(WsFrame::Close(payload))),
            OPCODE_TEXT => {
                if ingress.fragment.is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected text frame during fragmented message",
                    ));
                }
                if fin {
                    let text = String::from_utf8(payload).map_err(|e| {
                        io::Error::new(io::ErrorKind::InvalidData, format!("invalid utf8: {e}"))
                    })?;
                    return Ok(Some(WsFrame::Text(text)));
                }
                ingress.fragment = Some(FragmentBuffer {
                    kind: FragmentKind::Text,
                    data: payload,
                });
                ingress.fragment_count = 1;
            }
            OPCODE_BINARY => {
                if ingress.fragment.is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected binary frame during fragmented message",
                    ));
                }
                if fin {
                    return Ok(Some(WsFrame::Binary(payload)));
                }
                ingress.fragment = Some(FragmentBuffer {
                    kind: FragmentKind::Binary,
                    data: payload,
                });
                ingress.fragment_count = 1;
            }
            OPCODE_CONTINUATION => {
                let Some(buf) = ingress.fragment.as_mut() else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected continuation frame",
                    ));
                };
                ingress.fragment_count = ingress.fragment_count.saturating_add(1);
                if ingress.fragment_count > MAX_FRAGMENTS_PER_MESSAGE {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "fragmented websocket message exceeds maximum fragment count",
                    ));
                }
                if buf.data.len() + payload.len() > MAX_FRAME_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "fragmented websocket message exceeds maximum size",
                    ));
                }
                buf.data.extend_from_slice(&payload);
                if fin {
                    let finished = ingress
                        .fragment
                        .take()
                        .expect("fragment buffer just mutated");
                    return match finished.kind {
                        FragmentKind::Text => {
                            let text = String::from_utf8(finished.data).map_err(|e| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    format!("invalid utf8: {e}"),
                                )
                            })?;
                            Ok(Some(WsFrame::Text(text)))
                        }
                        FragmentKind::Binary => Ok(Some(WsFrame::Binary(finished.data))),
                    };
                }
            }
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unsupported websocket opcode 0x{other:x}"),
                ));
            }
        }
    }
}

/// Writes an unmasked server-to-client text frame.
pub fn write_text_frame(writer: &mut impl Write, text: &str) -> io::Result<()> {
    write_server_frame(writer, OPCODE_TEXT, text.as_bytes())
}

/// Writes an unmasked server-to-client Pong frame.
pub fn write_pong_frame(writer: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let capped = &payload[..payload.len().min(125)];
    write_server_frame(writer, OPCODE_PONG, capped)
}

/// Writes an unmasked server-to-client Close frame with an optional status code.
pub fn write_close_frame(writer: &mut impl Write, code: Option<u16>) -> io::Result<()> {
    match code {
        Some(c) => write_server_frame(writer, OPCODE_CLOSE, &c.to_be_bytes()),
        None => write_server_frame(writer, OPCODE_CLOSE, &[]),
    }
}

/// Encodes a masked client-to-server text frame (RFC 6455 Section 5.3).
pub fn encode_client_text_frame(text: &str, mask: [u8; 4]) -> Vec<u8> {
    encode_client_frame(OPCODE_TEXT, text.as_bytes(), mask)
}

/// Encodes a masked client-to-server frame with an arbitrary opcode.
pub fn encode_client_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | (opcode & 0x0F));
    let len = payload.len();
    if len <= 125 {
        out.push(0x80 | (len as u8));
    } else if len <= u16::MAX as usize {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (idx, &b) in payload.iter().enumerate() {
        out.push(b ^ mask[idx % 4]);
    }
    out
}

fn read_payload_chunked(
    reader: &mut impl Read,
    payload_len: usize,
    shutdown: &AtomicBool,
    deadline: Instant,
) -> io::Result<Vec<u8>> {
    const CHUNK: usize = 16 * 1024;
    let mut payload = Vec::new();
    let mut remaining = payload_len;
    while remaining > 0 {
        let chunk = remaining.min(CHUNK);
        payload.try_reserve(chunk).map_err(|err| {
            io::Error::new(
                io::ErrorKind::OutOfMemory,
                format!("websocket payload reservation failed: {err}"),
            )
        })?;
        let start = payload.len();
        payload.resize(start + chunk, 0);
        read_exact_retry(reader, &mut payload[start..], shutdown, deadline)?;
        remaining -= chunk;
    }
    Ok(payload)
}

fn write_server_frame(writer: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut header = Vec::with_capacity(10);
    header.push(0x80 | (opcode & 0x0F));
    let len = payload.len();
    if len <= 125 {
        header.push(len as u8);
    } else if len <= u16::MAX as usize {
        header.push(126);
        header.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        header.push(127);
        header.extend_from_slice(&(len as u64).to_be_bytes());
    }
    writer.write_all(&header)?;
    if !payload.is_empty() {
        writer.write_all(payload)?;
    }
    writer.flush()
}

fn read_first_byte(reader: &mut impl Read) -> io::Result<Option<u8>> {
    let mut byte = [0u8; 1];
    loop {
        match reader.read(&mut byte) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "websocket stream closed",
                ));
            }
            Ok(_) => return Ok(Some(byte[0])),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(None);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

fn read_exact_retry(
    reader: &mut impl Read,
    mut buf: &mut [u8],
    shutdown: &AtomicBool,
    deadline: Instant,
) -> io::Result<()> {
    while !buf.is_empty() {
        if shutdown.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "server shutdown",
            ));
        }
        match reader.read(buf) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected eof inside websocket frame",
                ));
            }
            Ok(n) => {
                buf = &mut buf[n..];
                if !buf.is_empty() && Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "websocket frame read timed out",
                    ));
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if shutdown.load(Ordering::Acquire) {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "server shutdown",
                    ));
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "websocket frame read timed out",
                    ));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn rfc6455_accept_key_matches_spec_vector() {
        assert_eq!(
            compute_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn masked_client_frame_and_extended_length_roundtrip() {
        let shutdown = AtomicBool::new(false);

        // Short (<126 bytes) masked frame.
        let short_wire = encode_client_text_frame("hello devtools", [0x37, 0xFA, 0x21, 0x3D]);
        let mut cursor = Cursor::new(short_wire);
        assert_eq!(
            read_frame(&mut cursor, &shutdown).expect("read short"),
            Some(WsFrame::Text("hello devtools".into()))
        );

        // Medium (16-bit extended length) masked frame.
        let medium_payload = "x".repeat(512);
        let med_wire = encode_client_text_frame(&medium_payload, [0xAA, 0xBB, 0xCC, 0xDD]);
        let mut cursor = Cursor::new(med_wire);
        assert_eq!(
            read_frame(&mut cursor, &shutdown).expect("read medium"),
            Some(WsFrame::Text(medium_payload))
        );

        // Server text frame roundtrip.
        let mut server_wire = Vec::new();
        let big_text = "y".repeat(70_000);
        write_text_frame(&mut server_wire, &big_text).expect("write big");
        let mut cursor = Cursor::new(server_wire);
        assert_eq!(
            read_frame(&mut cursor, &shutdown).expect("read big"),
            Some(WsFrame::Text(big_text))
        );
    }

    #[test]
    fn control_frames_ping_pong_close_roundtrip() {
        let shutdown = AtomicBool::new(false);

        let ping_wire = encode_client_frame(OPCODE_PING, b"hi", [1, 2, 3, 4]);
        let mut cursor = Cursor::new(ping_wire);
        assert_eq!(
            read_frame(&mut cursor, &shutdown).expect("read ping"),
            Some(WsFrame::Ping(b"hi".to_vec()))
        );

        let mut pong_wire = Vec::new();
        write_pong_frame(&mut pong_wire, b"hi").expect("write pong");
        let mut cursor = Cursor::new(pong_wire);
        assert_eq!(
            read_frame(&mut cursor, &shutdown).expect("read pong"),
            Some(WsFrame::Pong(b"hi".to_vec()))
        );

        let mut close_wire = Vec::new();
        write_close_frame(&mut close_wire, Some(1000)).expect("write close");
        let mut cursor = Cursor::new(close_wire);
        assert_eq!(
            read_frame(&mut cursor, &shutdown).expect("read close"),
            Some(WsFrame::Close(1000u16.to_be_bytes().to_vec()))
        );
    }

    #[test]
    fn rfc6455_section_5_7_masked_hello_vector_decodes_cleanly() {
        let shutdown = AtomicBool::new(false);
        // RFC 6455 §5.7: A single-frame masked text message containing "Hello".
        let raw = [
            0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58,
        ];
        let mut cursor = Cursor::new(raw);
        assert_eq!(
            read_frame(&mut cursor, &shutdown).expect("decode rfc vector"),
            Some(WsFrame::Text("Hello".into()))
        );
    }

    #[test]
    fn orphan_continuation_frame_is_rejected_as_invalid_data() {
        let shutdown = AtomicBool::new(false);
        let orphan = encode_client_frame(OPCODE_CONTINUATION, b"orphan", [1, 2, 3, 4]);
        let mut cursor = Cursor::new(orphan);
        let err = read_frame(&mut cursor, &shutdown).expect_err("orphan continuation should fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    enum MockStep {
        Bytes(Vec<u8>),
        WouldBlock,
        TriggerShutdown,
    }

    struct ScriptedReader<'a> {
        steps: std::collections::VecDeque<MockStep>,
        repeat_would_block_at_end: bool,
        shutdown_hook: Option<&'a AtomicBool>,
    }

    impl<'a> ScriptedReader<'a> {
        fn new(steps: Vec<MockStep>, repeat_would_block_at_end: bool) -> Self {
            Self {
                steps: steps.into(),
                repeat_would_block_at_end,
                shutdown_hook: None,
            }
        }

        fn with_shutdown(
            steps: Vec<MockStep>,
            repeat_would_block_at_end: bool,
            shutdown_hook: &'a AtomicBool,
        ) -> Self {
            Self {
                steps: steps.into(),
                repeat_would_block_at_end,
                shutdown_hook: Some(shutdown_hook),
            }
        }
    }

    impl Read for ScriptedReader<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            loop {
                match self.steps.pop_front() {
                    Some(MockStep::TriggerShutdown) => {
                        if let Some(flag) = self.shutdown_hook {
                            flag.store(true, Ordering::Release);
                        }
                        continue;
                    }
                    Some(MockStep::Bytes(mut chunk)) => {
                        let count = chunk.len().min(out.len());
                        out[..count].copy_from_slice(&chunk[..count]);
                        if count < chunk.len() {
                            let remainder = chunk.split_off(count);
                            self.steps.push_front(MockStep::Bytes(remainder));
                        }
                        return Ok(count);
                    }
                    Some(MockStep::WouldBlock) => {
                        return Err(io::Error::new(io::ErrorKind::WouldBlock, "would block"));
                    }
                    None if self.repeat_would_block_at_end => {
                        return Err(io::Error::new(io::ErrorKind::WouldBlock, "stalled"));
                    }
                    None => return Ok(0),
                }
            }
        }
    }

    #[test]
    fn idle_connection_returns_none_while_stalled_partial_and_fragmented_frames_time_out() {
        let shutdown = AtomicBool::new(false);

        // Idle connection (0 bytes arrived yet) returns Ok(None) rather than timing out.
        let mut idle = ScriptedReader::new(vec![], true);
        assert_eq!(
            read_frame_with_deadline(&mut idle, &shutdown, Duration::ZERO).expect("idle poll"),
            None
        );

        // Slow-Loris: 1 byte of frame header arrived, then stalls indefinitely -> TimedOut.
        let mut partial_header = ScriptedReader::new(vec![MockStep::Bytes(vec![0x81])], true);
        let err = read_frame_with_deadline(&mut partial_header, &shutdown, Duration::ZERO)
            .expect_err("partial header must time out");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);

        // Slow-Loris: masked frame header + mask arrived, only 2 of 5 payload bytes -> TimedOut.
        let full = encode_client_text_frame("Hello", [0x37, 0xFA, 0x21, 0x3D]);
        let mut partial_payload =
            ScriptedReader::new(vec![MockStep::Bytes(full[..full.len() - 3].to_vec())], true);
        let err = read_frame_with_deadline(&mut partial_payload, &shutdown, Duration::ZERO)
            .expect_err("partial payload must time out");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);

        // Slow-Loris across fragmented message: FIN=0 text fragment followed by stall -> TimedOut.
        let mut frag_start = encode_client_text_frame("hi", [1, 2, 3, 4]);
        frag_start[0] = OPCODE_TEXT; // Clear FIN bit.
        let mut stalled_frag = ScriptedReader::new(vec![MockStep::Bytes(frag_start)], true);
        let err = read_frame_with_deadline(&mut stalled_frag, &shutdown, Duration::ZERO)
            .expect_err("stalled fragmented message must time out");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(
            err.to_string().contains("fragmented"),
            "expected fragmented timeout message, got: {err}"
        );

        // Slow-Loris byte-trickle: 1 byte per Ok(n) read with zero WouldBlock still hits deadline.
        let trickle_steps: Vec<MockStep> = full.iter().map(|&b| MockStep::Bytes(vec![b])).collect();
        let mut trickle = ScriptedReader::new(trickle_steps, false);
        let err = read_frame_with_deadline(&mut trickle, &shutdown, Duration::ZERO)
            .expect_err("byte-trickle past deadline must time out");
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);

        // Infinite empty-continuation attack hits MAX_FRAGMENTS_PER_MESSAGE cleanly.
        let mut many_frags = Vec::new();
        let mut start = encode_client_frame(OPCODE_TEXT, b"a", [1, 2, 3, 4]);
        start[0] = OPCODE_TEXT;
        many_frags.extend_from_slice(&start);
        let mut empty_cont = encode_client_frame(OPCODE_CONTINUATION, b"", [1, 2, 3, 4]);
        empty_cont[0] = OPCODE_CONTINUATION;
        for _ in 0..MAX_FRAGMENTS_PER_MESSAGE {
            many_frags.extend_from_slice(&empty_cont);
        }
        let mut cursor = Cursor::new(many_frags);
        let err = read_frame_with_deadline(&mut cursor, &shutdown, Duration::from_secs(5))
            .expect_err("excessive continuation fragments must fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(
            err.to_string().contains("maximum fragment count"),
            "unexpected error: {err}"
        );

        // Valid multi-fragment text and binary messages reassemble cleanly.
        let mut multi_text = Vec::new();
        let mut f1 = encode_client_frame(OPCODE_TEXT, b"hel", [1, 2, 3, 4]);
        f1[0] = OPCODE_TEXT;
        let mut f2 = encode_client_frame(OPCODE_CONTINUATION, b"lo ", [5, 6, 7, 8]);
        f2[0] = OPCODE_CONTINUATION;
        let f3 = encode_client_frame(OPCODE_CONTINUATION, b"world", [9, 10, 11, 12]);
        multi_text.extend_from_slice(&f1);
        multi_text.extend_from_slice(&f2);
        multi_text.extend_from_slice(&f3);
        let mut cursor = Cursor::new(multi_text);
        assert_eq!(
            read_frame_with_deadline(&mut cursor, &shutdown, Duration::from_secs(5))
                .expect("reassembled text"),
            Some(WsFrame::Text("hello world".into()))
        );

        let mut multi_bin = Vec::new();
        let mut b1 = encode_client_frame(OPCODE_BINARY, &[0xDE, 0xAD], [1, 2, 3, 4]);
        b1[0] = OPCODE_BINARY;
        let b2 = encode_client_frame(OPCODE_CONTINUATION, &[0xBE, 0xEF], [5, 6, 7, 8]);
        multi_bin.extend_from_slice(&b1);
        multi_bin.extend_from_slice(&b2);
        let mut cursor = Cursor::new(multi_bin);
        assert_eq!(
            read_frame_with_deadline(&mut cursor, &shutdown, Duration::from_secs(5))
                .expect("reassembled binary"),
            Some(WsFrame::Binary(vec![0xDE, 0xAD, 0xBE, 0xEF]))
        );

        // Shutdown interrupts partial single-frame reads and exits fragmented reads cleanly.
        let shutdown_active = AtomicBool::new(true);
        let mut partial_on_shutdown = ScriptedReader::new(vec![MockStep::Bytes(vec![0x81])], true);
        let err = read_frame_with_deadline(
            &mut partial_on_shutdown,
            &shutdown_active,
            Duration::from_secs(5),
        )
        .expect_err("shutdown must interrupt partial read");
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);

        // When shutdown arrives between fragments, fragmented read returns Ok(None) cleanly.
        let mid_frag_shutdown = AtomicBool::new(false);
        let mut frag_on_shutdown = ScriptedReader::with_shutdown(
            vec![
                MockStep::Bytes(f1),
                MockStep::TriggerShutdown,
                MockStep::WouldBlock,
            ],
            true,
            &mid_frag_shutdown,
        );
        assert_eq!(
            read_frame_with_deadline(
                &mut frag_on_shutdown,
                &mid_frag_shutdown,
                Duration::from_secs(5)
            )
            .expect("shutdown exits fragmented read cleanly"),
            None
        );

        // Transient WouldBlock within deadline completes and decodes cleanly.
        let split = full.len() / 2;
        let mut bursty = ScriptedReader::new(
            vec![
                MockStep::Bytes(full[..split].to_vec()),
                MockStep::WouldBlock,
                MockStep::WouldBlock,
                MockStep::Bytes(full[split..].to_vec()),
            ],
            false,
        );
        assert_eq!(
            read_frame_with_deadline(&mut bursty, &shutdown, Duration::from_secs(5))
                .expect("bursty frame"),
            Some(WsFrame::Text("Hello".into()))
        );
    }

    #[test]
    fn client_frames_reject_unmasked_fragmented_or_oversized_control_and_keep_fragments_across_ping()
     {
        let shutdown = AtomicBool::new(false);
        let mut ingress = WsIngress::default();
        let unmasked = [0x81u8, 0x05, b'h', b'e', b'l', b'l', b'o'];
        let mut cursor = Cursor::new(&unmasked[..]);
        let err = read_frame_stateful(&mut cursor, &shutdown, Duration::from_secs(1), &mut ingress)
            .expect_err("unmasked client frame");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("masked"));

        let mut frag_ping = encode_client_frame(OPCODE_PING, b"x", [1, 2, 3, 4]);
        frag_ping[0] = OPCODE_PING;
        let mut cursor = Cursor::new(frag_ping);
        let err = read_frame_stateful(
            &mut cursor,
            &shutdown,
            Duration::from_secs(1),
            &mut WsIngress::default(),
        )
        .expect_err("fragmented control");
        assert!(err.to_string().contains("fragmented"));

        let huge = encode_client_frame(OPCODE_PING, &[0u8; 126], [9, 8, 7, 6]);
        let mut cursor = Cursor::new(huge);
        let err = read_frame_stateful(
            &mut cursor,
            &shutdown,
            Duration::from_secs(1),
            &mut WsIngress::default(),
        )
        .expect_err("oversized control");
        assert!(err.to_string().contains("125"));

        let mut bytes = Vec::new();
        let mut start = encode_client_frame(OPCODE_TEXT, b"hel", [1, 2, 3, 4]);
        start[0] = OPCODE_TEXT;
        bytes.extend_from_slice(&start);
        bytes.extend_from_slice(&encode_client_frame(OPCODE_PING, b"p", [4, 3, 2, 1]));
        bytes.extend_from_slice(&encode_client_frame(
            OPCODE_CONTINUATION,
            b"lo",
            [8, 7, 6, 5],
        ));
        let mut cursor = Cursor::new(bytes);
        let mut ingress = WsIngress::default();
        assert_eq!(
            read_frame_stateful(&mut cursor, &shutdown, Duration::from_secs(1), &mut ingress)
                .expect("interleaved ping"),
            Some(WsFrame::Ping(b"p".to_vec()))
        );
        assert!(ingress.fragment.is_some(), "fragment must survive a ping");
        assert_eq!(
            read_frame_stateful(&mut cursor, &shutdown, Duration::from_secs(1), &mut ingress)
                .expect("continuation after ping"),
            Some(WsFrame::Text("hello".into()))
        );
    }
}
