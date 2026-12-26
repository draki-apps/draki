//! Minimal RFC 6455 WebSocket handshake and frame codec built purely on `std::io`.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use aws_lc_rs::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY};
use base64::Engine as _;

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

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
pub fn write_handshake_response(writer: &mut impl Write, sec_websocket_key: &str) -> io::Result<()> {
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
pub fn read_frame(reader: &mut impl Read, shutdown: &AtomicBool) -> io::Result<Option<WsFrame>> {
    let mut fragment: Option<FragmentBuffer> = None;

    loop {
        let first_byte = match read_first_byte(reader)? {
            Some(b) => b,
            None => {
                if fragment.is_none() || shutdown.load(Ordering::Acquire) {
                    return Ok(None);
                }
                continue;
            }
        };

        let mut second = [0u8; 1];
        read_exact_retry(reader, &mut second, shutdown)?;
        let fin = (first_byte & 0x80) != 0;
        let opcode = first_byte & 0x0F;
        let masked = (second[0] & 0x80) != 0;
        let len_code = second[0] & 0x7F;

        let payload_len: usize = match len_code {
            126 => {
                let mut ext = [0u8; 2];
                read_exact_retry(reader, &mut ext, shutdown)?;
                u16::from_be_bytes(ext) as usize
            }
            127 => {
                let mut ext = [0u8; 8];
                read_exact_retry(reader, &mut ext, shutdown)?;
                let len64 = u64::from_be_bytes(ext);
                usize::try_from(len64).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "websocket frame length overflow")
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

        let mask_key = if masked {
            let mut key = [0u8; 4];
            read_exact_retry(reader, &mut key, shutdown)?;
            Some(key)
        } else {
            None
        };

        let mut payload = vec![0u8; payload_len];
        if payload_len > 0 {
            read_exact_retry(reader, &mut payload, shutdown)?;
        }
        if let Some(key) = mask_key {
            for (idx, byte) in payload.iter_mut().enumerate() {
                *byte ^= key[idx % 4];
            }
        }

        match opcode {
            OPCODE_PING => return Ok(Some(WsFrame::Ping(payload))),
            OPCODE_PONG => return Ok(Some(WsFrame::Pong(payload))),
            OPCODE_CLOSE => return Ok(Some(WsFrame::Close(payload))),
            OPCODE_TEXT => {
                if fragment.is_some() {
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
                fragment = Some(FragmentBuffer {
                    kind: FragmentKind::Text,
                    data: payload,
                });
            }
            OPCODE_BINARY => {
                if fragment.is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected binary frame during fragmented message",
                    ));
                }
                if fin {
                    return Ok(Some(WsFrame::Binary(payload)));
                }
                fragment = Some(FragmentBuffer {
                    kind: FragmentKind::Binary,
                    data: payload,
                });
            }
            OPCODE_CONTINUATION => {
                let Some(buf) = fragment.as_mut() else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unexpected continuation frame",
                    ));
                };
                if buf.data.len() + payload.len() > MAX_FRAME_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "fragmented websocket message exceeds maximum size",
                    ));
                }
                buf.data.extend_from_slice(&payload);
                if fin {
                    let finished = fragment.take().expect("fragment buffer just mutated");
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
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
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
) -> io::Result<()> {
    while !buf.is_empty() {
        match reader.read(buf) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected eof inside websocket frame",
                ));
            }
            Ok(n) => {
                buf = &mut buf[n..];
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                if shutdown.load(Ordering::Acquire) {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "server shutdown"));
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
        let raw = [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58];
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
}
