//! Pure `std::net::TcpListener` HTTP/1.1 + RFC 6455 WebSocket server with RAII cleanup.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::hub::{DevToolsHub, ScreenshotRequestError};
use crate::protocol::DevToolsCommand;
use crate::security;
use crate::ws::{self, WsFrame};

const UI_HTML: &str = include_str!("ui.html");
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_CONCURRENT_CONNECTIONS: usize = 64;
const IO_POLL_TIMEOUT: Duration = Duration::from_millis(25);
const HTTP_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_AWAIT_FRAME_TIMEOUT_MS: u64 = 2_000;
const MIN_AWAIT_FRAME_TIMEOUT_MS: u64 = 50;
const MAX_AWAIT_FRAME_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(2);

/// Local HTTP + WebSocket DevTools server. Dropping shuts down the listener and joins threads.
pub struct DevToolsServer {
    port: u16,
    hub: Arc<DevToolsHub>,
    shutdown: Arc<AtomicBool>,
    listener_thread: Option<JoinHandle<()>>,
}

impl DevToolsServer {
    pub fn start(port: u16, hub: Arc<DevToolsHub>) -> io::Result<Self> {
        Self::start_with_token(port, hub, None)
    }

    pub fn start_with_token(
        port: u16,
        hub: Arc<DevToolsHub>,
        auth_token: Option<String>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let actual_port = listener.local_addr()?.port();
        let shutdown = Arc::new(AtomicBool::new(false));
        let token: Option<Arc<str>> = auth_token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .map(Arc::from);

        let thread_shutdown = Arc::clone(&shutdown);
        let thread_hub = Arc::clone(&hub);
        let listener_thread = thread::Builder::new()
            .name(format!("draki-devtools-{actual_port}"))
            .spawn(move || {
                accept_loop(listener, actual_port, thread_hub, token, thread_shutdown)
            })?;

        Ok(Self {
            port: actual_port,
            hub,
            shutdown,
            listener_thread: Some(listener_thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn hub(&self) -> &Arc<DevToolsHub> {
        &self.hub
    }
}

impl Drop for DevToolsServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.hub.close_subscribers();
        // Wake blocking `accept()` on the listener thread.
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
        let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(200));
        if let Some(handle) = self.listener_thread.take() {
            let _ = handle.join();
        }
    }
}

fn accept_loop(
    listener: TcpListener,
    port: u16,
    hub: Arc<DevToolsHub>,
    auth_token: Option<Arc<str>>,
    shutdown: Arc<AtomicBool>,
) {
    let mut workers: Vec<JoinHandle<()>> = Vec::new();

    for incoming in listener.incoming() {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        workers.retain(|handle| !handle.is_finished());

        let stream = match incoming {
            Ok(s) => s,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                continue;
            }
        };

        if workers.len() >= MAX_CONCURRENT_CONNECTIONS {
            drop(stream);
            continue;
        }

        let conn_hub = Arc::clone(&hub);
        let conn_token = auth_token.clone();
        let conn_shutdown = Arc::clone(&shutdown);
        if let Ok(handle) = thread::Builder::new()
            .name("draki-devtools-conn".to_string())
            .spawn(move || handle_connection(stream, port, conn_hub, conn_token, conn_shutdown))
        {
            workers.push(handle);
        }
    }

    // Close the listening socket before waiting on active worker threads so
    // the port stops accepting connections immediately upon shutdown.
    drop(listener);

    for handle in workers {
        let _ = handle.join();
    }
}

struct HttpRequest {
    method: String,
    path: String,
    query: Option<String>,
    http_version: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
    leftover: Vec<u8>,
}

struct PrefixedReader<R> {
    prefix: Vec<u8>,
    pos: usize,
    inner: R,
}

impl<R> PrefixedReader<R> {
    fn inner_mut(&mut self) -> &mut R {
        &mut self.inner
    }
}

impl<R: Read> Read for PrefixedReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos < self.prefix.len() {
            let remaining = &self.prefix[self.pos..];
            let count = remaining.len().min(out.len());
            out[..count].copy_from_slice(&remaining[..count]);
            self.pos += count;
            return Ok(count);
        }
        self.inner.read(out)
    }
}

struct SubscriptionGuard<'a> {
    hub: &'a DevToolsHub,
    sub_id: u64,
}

impl Drop for SubscriptionGuard<'_> {
    fn drop(&mut self) {
        self.hub.unsubscribe(self.sub_id);
    }
}

#[derive(Deserialize)]
struct TraceExportRequest {
    format: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    draw_cursor: Option<bool>,
}

fn handle_connection(
    mut stream: TcpStream,
    port: u16,
    hub: Arc<DevToolsHub>,
    auth_token: Option<Arc<str>>,
    shutdown: Arc<AtomicBool>,
) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(IO_POLL_TIMEOUT));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

    let req = match read_http_request(&mut stream, &shutdown) {
        Ok(Some(r)) => r,
        Ok(None) => return,
        Err(err) if err.kind() == io::ErrorKind::InvalidData => {
            let body = serde_json::json!({ "error": err.to_string() }).to_string();
            let _ = write_http_response(
                &mut stream,
                400,
                "Bad Request",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
            return;
        }
        Err(_) => return,
    };

    if let Err(reason) = security::validate_request_host(
        req.headers.get("host").map(String::as_str),
        &req.http_version,
        port,
    ) {
        let body = serde_json::json!({ "error": reason }).to_string();
        let _ = write_http_response(
            &mut stream,
            403,
            "Forbidden",
            "application/json; charset=utf-8",
            body.as_bytes(),
        );
        return;
    }

    if let Err(reason) =
        security::validate_origin_header(req.headers.get("origin").map(String::as_str), port)
    {
        let body = serde_json::json!({ "error": reason }).to_string();
        let _ = write_http_response(
            &mut stream,
            403,
            "Forbidden",
            "application/json; charset=utf-8",
            body.as_bytes(),
        );
        return;
    }

    if req.method == "OPTIONS" {
        let _ = write_http_response(&mut stream, 204, "No Content", "text/plain", b"");
        return;
    }

    let auth_header = req.headers.get("authorization").map(String::as_str);
    if req.path == "/ws" {
        if let Err(reason) =
            security::authorize_ws_request(auth_token.as_deref(), auth_header, req.query.as_deref())
        {
            let _ = write_unauthorized_response(&mut stream, reason);
            return;
        }
    } else if req.path.starts_with("/api/")
        && req.path != "/api/health"
        && let Err(reason) = security::authorize_http_request(auth_token.as_deref(), auth_header)
    {
        let _ = write_unauthorized_response(&mut stream, reason);
        return;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => {
            let _ = write_http_response(
                &mut stream,
                200,
                "OK",
                "text/html; charset=utf-8",
                UI_HTML.as_bytes(),
            );
        }
        ("GET", "/api/health") => {
            let body = serde_json::json!({
                "ok": true,
                "engine": hub.engine(),
                "port": port,
            })
            .to_string();
            let _ = write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
        ("GET", "/api/snapshot") => {
            let body = serde_json::to_string(&hub.snapshot()).unwrap_or_else(|_| "{}".to_string());
            let _ = write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
        ("GET", "/api/nodes") => {
            let body =
                serde_json::to_string(&hub.live_nodes()).unwrap_or_else(|_| "{}".to_string());
            let _ = write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
        ("GET", "/api/windows") => {
            let body =
                serde_json::to_string(&hub.live_windows()).unwrap_or_else(|_| "{}".to_string());
            let _ = write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
        ("GET", "/api/screenshot") => {
            let window_label = security::extract_query_param(req.query.as_deref(), "window");
            match hub.request_screenshot(window_label.as_deref(), DEFAULT_SCREENSHOT_TIMEOUT) {
                Ok(png_bytes) => {
                    let _ = write_http_response(&mut stream, 200, "OK", "image/png", &png_bytes);
                }
                Err(ScreenshotRequestError::WindowNotFound(err)) => {
                    let body = serde_json::json!({ "error": err }).to_string();
                    let _ = write_http_response(
                        &mut stream,
                        404,
                        "Not Found",
                        "application/json; charset=utf-8",
                        body.as_bytes(),
                    );
                }
                Err(ScreenshotRequestError::Unavailable(err)) => {
                    let body = serde_json::json!({ "error": err }).to_string();
                    let _ = write_http_response(
                        &mut stream,
                        503,
                        "Service Unavailable",
                        "application/json; charset=utf-8",
                        body.as_bytes(),
                    );
                }
            }
        }
        ("GET", "/api/trace") => {
            let body = serde_json::to_string(&hub.export_trace_bundle())
                .unwrap_or_else(|_| "{}".to_string());
            let _ = write_http_response(
                &mut stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
        ("POST", "/api/trace/export") => {
            match serde_json::from_slice::<TraceExportRequest>(&req.body) {
                Ok(export_req) => {
                    let res = hub.export_recording(
                        &export_req.format,
                        export_req.path.as_deref().map(Path::new),
                        export_req.draw_cursor.unwrap_or(true),
                    );
                    match res {
                        Ok(saved) => {
                            let body = serde_json::json!({
                                "ok": true,
                                "path": saved.display().to_string(),
                            })
                            .to_string();
                            let _ = write_http_response(
                                &mut stream,
                                200,
                                "OK",
                                "application/json; charset=utf-8",
                                body.as_bytes(),
                            );
                        }
                        Err(err) => {
                            let body = serde_json::json!({ "error": err }).to_string();
                            let _ = write_http_response(
                                &mut stream,
                                400,
                                "Bad Request",
                                "application/json; charset=utf-8",
                                body.as_bytes(),
                            );
                        }
                    }
                }
                Err(err) => {
                    let body = serde_json::json!({ "error": err.to_string() }).to_string();
                    let _ = write_http_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        "application/json; charset=utf-8",
                        body.as_bytes(),
                    );
                }
            }
        }
        ("POST", "/api/command") => match serde_json::from_slice::<serde_json::Value>(&req.body) {
            Ok(raw_val) => {
                let body_await_frame = raw_val
                    .get("await_frame")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let query_await_frame =
                    security::extract_query_param(req.query.as_deref(), "await_frame")
                        .is_some_and(|v| security::is_truthy_env(&v));
                let await_frame = body_await_frame || query_await_frame;
                let timeout_ms = raw_val
                    .get("timeout_ms")
                    .and_then(|v| v.as_u64())
                    .or_else(|| {
                        security::extract_query_param(req.query.as_deref(), "timeout_ms")
                            .and_then(|v| v.parse::<u64>().ok())
                    })
                    .unwrap_or(DEFAULT_AWAIT_FRAME_TIMEOUT_MS)
                    .clamp(MIN_AWAIT_FRAME_TIMEOUT_MS, MAX_AWAIT_FRAME_TIMEOUT_MS);

                match serde_json::from_value::<DevToolsCommand>(raw_val) {
                    Ok(cmd) => {
                        let (mut snap, cmd_id, seq_before) = hub.apply_command_tracked(cmd);
                        if await_frame {
                            let _ = hub.wait_for_command_frame(
                                cmd_id,
                                seq_before,
                                Duration::from_millis(timeout_ms),
                            );
                            snap = hub.snapshot();
                        }
                        let body =
                            serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_string());
                        let _ = write_http_response(
                            &mut stream,
                            200,
                            "OK",
                            "application/json; charset=utf-8",
                            body.as_bytes(),
                        );
                    }
                    Err(err) => {
                        let body = serde_json::json!({ "error": err.to_string() }).to_string();
                        let _ = write_http_response(
                            &mut stream,
                            400,
                            "Bad Request",
                            "application/json; charset=utf-8",
                            body.as_bytes(),
                        );
                    }
                }
            }
            Err(err) => {
                let body = serde_json::json!({ "error": err.to_string() }).to_string();
                let _ = write_http_response(
                    &mut stream,
                    400,
                    "Bad Request",
                    "application/json; charset=utf-8",
                    body.as_bytes(),
                );
            }
        },
        ("GET", "/ws") => {
            let upgrade_ok = req
                .headers
                .get("upgrade")
                .is_some_and(|v| header_contains_token(v, "websocket"));
            let connection_ok = req
                .headers
                .get("connection")
                .is_some_and(|v| header_contains_token(v, "upgrade"));
            let version_ok = req
                .headers
                .get("sec-websocket-version")
                .is_some_and(|v| v.trim() == "13");
            let ws_key = req.headers.get("sec-websocket-key").cloned();
            match (upgrade_ok && connection_ok && version_ok, ws_key) {
                (true, Some(key)) => {
                    if ws::write_handshake_response(&mut stream, &key).is_ok() {
                        run_websocket_session(stream, req.leftover, hub, shutdown);
                    }
                }
                _ => {
                    let body = r#"{"error":"invalid websocket upgrade request"}"#;
                    let _ = write_http_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        "application/json; charset=utf-8",
                        body.as_bytes(),
                    );
                }
            }
        }
        _ => {
            let body = r#"{"error":"not found"}"#;
            let _ = write_http_response(
                &mut stream,
                404,
                "Not Found",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
    }
}

fn run_websocket_session(
    mut stream: TcpStream,
    leftover: Vec<u8>,
    hub: Arc<DevToolsHub>,
    shutdown: Arc<AtomicBool>,
) {
    // Push initial snapshot immediately upon WebSocket connection.
    let initial = serde_json::to_string(&hub.snapshot()).unwrap_or_else(|_| "{}".to_string());
    if ws::write_text_frame(&mut stream, &initial).is_err() {
        return;
    }

    let (sub_id, notify_rx) = hub.subscribe();
    let _sub_guard = SubscriptionGuard { hub: &hub, sub_id };

    let mut reader = PrefixedReader {
        prefix: leftover,
        pos: 0,
        inner: stream,
    };

    let mut ws_ingress = ws::WsIngress::default();
    while !shutdown.load(Ordering::Acquire) {
        match notify_rx.try_recv() {
            Ok(()) => {
                let json =
                    serde_json::to_string(&hub.snapshot()).unwrap_or_else(|_| "{}".to_string());
                if ws::write_text_frame(reader.inner_mut(), &json).is_err() {
                    break;
                }
            }
            Err(flume::TryRecvError::Empty) => {}
            Err(flume::TryRecvError::Disconnected) => break,
        }

        match ws::read_frame_stateful(
            &mut reader,
            &shutdown,
            ws::FRAME_READ_DEADLINE,
            &mut ws_ingress,
        ) {
            Ok(None) => continue,
            Ok(Some(WsFrame::Text(payload))) => {
                if let Ok(cmd) = serde_json::from_str::<DevToolsCommand>(&payload) {
                    hub.apply_command(cmd);
                }
            }
            Ok(Some(WsFrame::Ping(data))) => {
                if ws::write_pong_frame(reader.inner_mut(), &data).is_err() {
                    break;
                }
            }
            Ok(Some(WsFrame::Close(_))) => {
                let _ = ws::write_close_frame(reader.inner_mut(), Some(1000));
                break;
            }
            Ok(Some(WsFrame::Pong(_))) | Ok(Some(WsFrame::Binary(_))) => {}
            Err(_) => break,
        }
    }
}

fn header_contains_token(value: &str, token: &str) -> bool {
    value
        .split(',')
        .any(|part| part.trim().eq_ignore_ascii_case(token))
}

fn read_http_request(
    stream: &mut TcpStream,
    shutdown: &AtomicBool,
) -> io::Result<Option<HttpRequest>> {
    let deadline = Instant::now() + HTTP_REQUEST_TIMEOUT;
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "http headers exceed limit",
            ));
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if shutdown.load(Ordering::Acquire) || Instant::now() >= deadline {
                    return Ok(None);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    };

    let header_str = std::str::from_utf8(&buf[..header_end])
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut lines = header_str.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing request line"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing http method"))?
        .to_string();
    let raw_target = parts
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing http path"))?;
    let http_version = parts
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing http version"))?
        .to_string();
    if parts.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "malformed http request line",
        ));
    }
    let (path, query) = match raw_target.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (raw_target.to_string(), None),
    };

    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let key = name.trim_matches([' ', '\t']).to_ascii_lowercase();
            if matches!(
                key.as_str(),
                "host" | "origin" | "authorization" | "content-length"
            ) && headers.contains_key(&key)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "duplicate singleton http header",
                ));
            }
            headers.insert(key, value.trim_matches([' ', '\t']).to_string());
        }
    }

    if headers.get("transfer-encoding").is_some_and(|value| {
        value
            .split(',')
            .any(|part| part.trim().eq_ignore_ascii_case("chunked"))
    }) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chunked transfer encoding is not supported",
        ));
    }

    let content_length: usize = match headers.get("content-length") {
        Some(raw_len) => raw_len.parse::<usize>().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "invalid content-length header")
        })?,
        None => 0,
    };
    if content_length > MAX_BODY_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "http body exceeds limit",
        ));
    }

    let body_start = header_end + 4;
    let remaining_bytes = &buf[body_start..];

    let (body, leftover) = if content_length > 0 {
        let mut body = Vec::with_capacity(content_length);
        let initial_take = remaining_bytes.len().min(content_length);
        body.extend_from_slice(&remaining_bytes[..initial_take]);
        let leftover = remaining_bytes[initial_take..].to_vec();

        while body.len() < content_length {
            let needed = content_length - body.len();
            let to_read = needed.min(chunk.len());
            match stream.read(&mut chunk[..to_read]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "unexpected eof in http body",
                    ));
                }
                Ok(n) => body.extend_from_slice(&chunk[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if shutdown.load(Ordering::Acquire) || Instant::now() >= deadline {
                        return Ok(None);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        (body, leftover)
    } else {
        (Vec::new(), remaining_bytes.to_vec())
    };

    Ok(Some(HttpRequest {
        method,
        path,
        query,
        http_version,
        headers,
        body,
        leftover,
    }))
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\
         \r\n",
        body.len()
    )?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn write_unauthorized_response(stream: &mut TcpStream, reason: &str) -> io::Result<()> {
    let body = serde_json::json!({ "error": reason }).to_string();
    write!(
        stream,
        "HTTP/1.1 401 Unauthorized\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         WWW-Authenticate: Bearer realm=\"draki-devtools\"\r\n\
         Connection: close\r\n\
         \r\n",
        body.len()
    )?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{DevToolsSnapshot, StyleOverride};
    use draki_runtime::{ChartOverride, Location, Router};

    fn http_exchange_raw(port: u16, raw_request: &str) -> (u16, String, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("timeout");
        stream.write_all(raw_request.as_bytes()).expect("write");
        stream.flush().expect("flush");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).expect("read");
        let split = find_subslice(&raw, b"\r\n\r\n").expect("http separator");
        let head = String::from_utf8_lossy(&raw[..split]).into_owned();
        let status: u16 = head
            .lines()
            .next()
            .expect("status line")
            .split_whitespace()
            .nth(1)
            .expect("status code")
            .parse()
            .expect("u16 status");
        let body = String::from_utf8(raw[split + 4..].to_vec()).expect("utf8 body");
        (status, head, body)
    }

    fn http_exchange(port: u16, raw_request: &str) -> (u16, String) {
        let (status, _, body) = http_exchange_raw(port, raw_request);
        (status, body)
    }

    fn post_command(port: u16, cmd: &DevToolsCommand) -> (u16, String) {
        let payload = serde_json::to_string(cmd).expect("serialize cmd");
        let req = format!(
            "POST /api/command HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\
             \r\n\
             {payload}",
            payload.len()
        );
        http_exchange(port, &req)
    }

    #[test]
    fn http_endpoints_serve_ui_health_snapshot_and_commands() {
        let _debug_guard = crate::test_support::RuntimeDebugGuard::lock();
        let hub = DevToolsHub::new("iced", "Integration App", r#"{"routes":["/","/docs"]}"#);
        let mut router = Router::new(Location::parse("/"));
        router.push(Location::parse("/docs?section=intro"));
        router.push(Location::parse("/settings"));
        hub.update_router(&router, Some("/settings".into()), vec![], vec![]);

        let server = DevToolsServer::start(0, Arc::clone(&hub)).expect("start server");
        let port = server.port();
        assert_ne!(port, 0);

        // GET /
        let (status, html) = http_exchange(
            port,
            &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        assert!(html.contains("Draki DevTools"));

        // GET /api/health
        let (status, health_body) = http_exchange(
            port,
            &format!("GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        let health: serde_json::Value = serde_json::from_str(&health_body).expect("health json");
        assert_eq!(health["ok"], true);
        assert_eq!(health["engine"], "iced");
        assert_eq!(health["port"], port);

        // GET /api/snapshot
        let (status, snap_body) = http_exchange(
            port,
            &format!("GET /api/snapshot HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        let snap: DevToolsSnapshot = serde_json::from_str(&snap_body).expect("snapshot json");
        assert_eq!(snap.router.cursor, 2);
        assert_eq!(snap.router.pathname, "/settings");

        // POST /api/command — RouterJump
        let (status, body) = post_command(port, &DevToolsCommand::RouterJump { index: 1 });
        assert_eq!(status, 200);
        let snap: DevToolsSnapshot = serde_json::from_str(&body).expect("jump snap");
        assert_eq!(snap.router.cursor, 1);
        assert_eq!(snap.router.pathname, "/docs");
        assert_eq!(
            snap.router.query.get("section").map(String::as_str),
            Some("intro")
        );

        // POST /api/command — SetStyleOverride
        let (status, body) = post_command(
            port,
            &DevToolsCommand::SetStyleOverride {
                node_id: "hero-card".into(),
                patch: StyleOverride {
                    bg: Some("#1e293b".into()),
                    radius: Some(14.0),
                    ..Default::default()
                },
            },
        );
        assert_eq!(status, 200);
        let snap: DevToolsSnapshot = serde_json::from_str(&body).expect("style snap");
        assert_eq!(
            snap.style_overrides
                .get("hero-card")
                .and_then(|s| s.bg.as_deref()),
            Some("#1e293b")
        );

        // POST /api/command — AnimSetTimeScale
        let (status, body) = post_command(port, &DevToolsCommand::AnimSetTimeScale { scale: 0.25 });
        assert_eq!(status, 200);
        let snap: DevToolsSnapshot = serde_json::from_str(&body).expect("anim snap");
        assert!((snap.anim_debug.time_scale - 0.25).abs() < 1e-5);
        let _ = post_command(port, &DevToolsCommand::AnimReset);

        // POST /api/command — ChartSetOverride
        let (status, body) = post_command(
            port,
            &DevToolsCommand::ChartSetOverride {
                chart_id: "http-test-chart".into(),
                patch: ChartOverride {
                    show_grid: Some(false),
                    smooth: Some(true),
                    ..Default::default()
                },
            },
        );
        assert_eq!(status, 200);
        let snap: DevToolsSnapshot = serde_json::from_str(&body).expect("chart snap");
        assert_eq!(
            snap.chart_overrides
                .get("http-test-chart")
                .and_then(|c| c.show_grid),
            Some(false)
        );
        let _ = post_command(
            port,
            &DevToolsCommand::ChartClearOverride {
                chart_id: Some("http-test-chart".into()),
            },
        );

        // Malformed POST /api/command returns 400 with structured error JSON.
        let bad_req = format!(
            "POST /api/command HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 11\r\n\r\n{{not valid}}"
        );
        let (status, err_body) = http_exchange(port, &bad_req);
        assert_eq!(status, 400);
        let err_json: serde_json::Value = serde_json::from_str(&err_body).expect("400 json body");
        assert!(
            err_json["error"]
                .as_str()
                .is_some_and(|msg| !msg.is_empty()),
            "expected non-empty error field, got: {err_json}"
        );

        drop(server);
    }

    #[test]
    fn websocket_handshake_command_and_live_broadcast() {
        let hub = DevToolsHub::new("gpui", "WS App", "{}");
        let server = DevToolsServer::start(0, Arc::clone(&hub)).expect("start server");
        let port = server.port();

        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect ws");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("timeout");

        let ws_key = "dGhlIHNhbXBsZSBub25jZQ==";
        let upgrade = format!(
            "GET /ws HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {ws_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\
             \r\n"
        );
        stream.write_all(upgrade.as_bytes()).expect("send upgrade");
        stream.flush().expect("flush upgrade");

        // Read handshake response headers up to \r\n\r\n without losing any pipelined WS frame bytes.
        let mut resp_buf = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            stream.read_exact(&mut byte).expect("read handshake byte");
            resp_buf.push(byte[0]);
            if resp_buf.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let resp_str = String::from_utf8(resp_buf).expect("handshake utf8");
        assert!(resp_str.starts_with("HTTP/1.1 101 Switching Protocols"));
        assert!(resp_str.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));

        // 1. Receive initial snapshot frame immediately.
        let shutdown = AtomicBool::new(false);
        let initial = ws::read_frame(&mut stream, &shutdown)
            .expect("read initial frame")
            .expect("initial frame present");
        let WsFrame::Text(initial_json) = initial else {
            panic!("expected text frame, got {initial:?}");
        };
        let initial_snap: DevToolsSnapshot =
            serde_json::from_str(&initial_json).expect("initial snapshot json");
        assert_eq!(initial_snap.engine, "gpui");
        assert!(!initial_snap.layout_explain);

        // 2. Send a masked WebSocket command frame and receive the live broadcast snapshot.
        let cmd_json =
            serde_json::to_string(&DevToolsCommand::ToggleLayoutExplain { enabled: true })
                .expect("serialize ws cmd");
        let frame = ws::encode_client_text_frame(&cmd_json, [0x11, 0x22, 0x33, 0x44]);
        stream.write_all(&frame).expect("send ws cmd");
        stream.flush().expect("flush ws cmd");

        let updated = ws::read_frame(&mut stream, &shutdown)
            .expect("read broadcast frame")
            .expect("broadcast frame present");
        let WsFrame::Text(updated_json) = updated else {
            panic!("expected broadcast text frame, got {updated:?}");
        };
        let updated_snap: DevToolsSnapshot =
            serde_json::from_str(&updated_json).expect("updated snapshot json");
        assert!(updated_snap.layout_explain);
        assert!(hub.layout_explain());

        // 3. Ping -> Pong roundtrip.
        let ping = ws::encode_client_frame(0x9, b"ping", [0x55, 0x66, 0x77, 0x88]);
        stream.write_all(&ping).expect("send ping");
        stream.flush().expect("flush ping");
        let pong = ws::read_frame(&mut stream, &shutdown)
            .expect("read pong")
            .expect("pong present");
        assert_eq!(pong, WsFrame::Pong(b"ping".to_vec()));

        // Close cleanly and drop server (verifies RAII shutdown joins all threads).
        let close = ws::encode_client_frame(0x8, &1000u16.to_be_bytes(), [1, 2, 3, 4]);
        let _ = stream.write_all(&close);
        drop(stream);
        drop(server);
    }

    #[test]
    fn http_trace_get_and_export_endpoints_work_and_validate_format() {
        use crate::recorder::{DrakiTraceBundle, PointerButton, RecorderConfig};
        use crate::test_support::TempDirGuard;

        let dir = TempDirGuard::new("server-trace-export");
        let outside = TempDirGuard::new("server-trace-outside");
        let hub =
            DevToolsHub::new("iced", "Trace API App", "{}").with_allowed_export_dir(dir.path());
        hub.start_recording(RecorderConfig {
            fps: 10,
            show_overlay: true,
            ..RecorderConfig::default()
        });
        hub.record_pointer_move(10.0, 20.0);
        hub.record_pointer_down(15.0, 25.0, PointerButton::Left, Some("go-btn".into()));
        hub.record_frame_rgba(8, 8, &vec![0x44u8; 8 * 8 * 4]);

        let server = DevToolsServer::start(0, Arc::clone(&hub)).expect("start server");
        let port = server.port();

        // GET /api/trace returns the live trace bundle.
        let (status, trace_body) = http_exchange(
            port,
            &format!("GET /api/trace HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        let trace: DrakiTraceBundle = serde_json::from_str(&trace_body).expect("parse trace json");
        assert_eq!(trace.app_title, "Trace API App");
        assert_eq!(trace.viewport, (8, 8));
        assert_eq!(trace.frames.len(), 1);
        assert_eq!(trace.events.len(), 2);

        // POST /api/trace/export writes a .draki-trace.json to requested path.
        let out_path = dir.path().join("exported.draki-trace.json");
        let payload = serde_json::json!({
            "format": "trace",
            "path": out_path.display().to_string(),
            "draw_cursor": true
        })
        .to_string();
        let req = format!(
            "POST /api/trace/export HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\
             \r\n\
             {payload}",
            payload.len()
        );
        let (status, resp_body) = http_exchange(port, &req);
        assert_eq!(status, 200);
        let resp: serde_json::Value = serde_json::from_str(&resp_body).expect("export resp json");
        assert_eq!(resp["ok"], true);
        assert_eq!(resp["path"], out_path.display().to_string());
        let loaded = DrakiTraceBundle::load_from_path(&out_path).expect("load exported trace");
        assert_eq!(loaded.app_title, "Trace API App");
        assert_eq!(loaded.viewport, (8, 8));
        assert_eq!(loaded.frames.len(), 1);
        assert_eq!(loaded.events.len(), 2);
        assert_eq!(
            hub.recorder_status().last_export_path.as_deref(),
            Some(out_path.to_string_lossy().as_ref())
        );

        // Unknown format returns 400 and records last_export_error.
        let bad_fmt = r#"{"format":"avi"}"#;
        let bad_req = format!(
            "POST /api/trace/export HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\
             \r\n\
             {bad_fmt}",
            bad_fmt.len()
        );
        let (status, err_body) = http_exchange(port, &bad_req);
        assert_eq!(status, 400);
        let err_json: serde_json::Value = serde_json::from_str(&err_body).expect("400 json");
        assert!(
            err_json["error"]
                .as_str()
                .is_some_and(|s| s.contains("unsupported export format"))
        );
        assert!(
            hub.recorder_status()
                .last_export_error
                .as_deref()
                .is_some_and(|s| s.contains("unsupported export format"))
        );

        // Malformed JSON returns 400 with structured error.
        let bad_json = "{not json";
        let malformed_req = format!(
            "POST /api/trace/export HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\
             \r\n\
             {bad_json}",
            bad_json.len()
        );
        let (status, bad_body) = http_exchange(port, &malformed_req);
        assert_eq!(status, 400);
        let bad_err: serde_json::Value = serde_json::from_str(&bad_body).expect("malformed json");
        assert!(bad_err["error"].as_str().is_some_and(|s| !s.is_empty()));

        // GET /api/nodes exposes the latest committed live node bounds snapshot.
        hub.begin_frame_nodes(1024.0, 768.0);
        hub.record_node_bounds(crate::protocol::LiveNodeBounds {
            node_id: "page:Home#5".into(),
            test_id: Some("nav-forms".into()),
            tag: Some("Link".into()),
            text: Some("Forms".into()),
            window_label: String::new(),
            x: 16.0,
            y: 88.0,
            width: 180.0,
            height: 32.0,
        });
        hub.commit_frame_nodes();
        let (status, nodes_body) = http_exchange(
            port,
            &format!("GET /api/nodes HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        let nodes: crate::protocol::LiveNodesSnapshot =
            serde_json::from_str(&nodes_body).expect("live nodes json");
        assert_eq!(nodes.frame_seq, 1);
        assert_eq!(
            (nodes.viewport_width, nodes.viewport_height),
            (1024.0, 768.0)
        );
        assert_eq!(nodes.nodes.len(), 1);
        assert_eq!(nodes.nodes[0].test_id.as_deref(), Some("nav-forms"));
        assert_eq!(nodes.nodes[0].text.as_deref(), Some("Forms"));

        // Path traversal, outside dir, and flag-prefixed export paths are rejected with 400.
        let unsafe_cases = [
            (
                outside
                    .path()
                    .join("escaped.draki-trace.json")
                    .display()
                    .to_string(),
                "outside allowed export directory",
            ),
            (
                "../escaped.draki-trace.json".to_string(),
                "parent directory traversal",
            ),
            (
                "-flag.draki-trace.json".to_string(),
                "must not start with '-'",
            ),
        ];
        for (unsafe_path, expected_substr) in unsafe_cases {
            let body = serde_json::json!({
                "format": "trace",
                "path": unsafe_path,
            })
            .to_string();
            let req = format!(
                "POST /api/trace/export HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Content-Type: application/json\r\n\
                 Content-Length: {}\r\n\
                 Connection: close\r\n\
                 \r\n\
                 {body}",
                body.len()
            );
            let (status, resp) = http_exchange(port, &req);
            assert_eq!(
                status, 400,
                "expected 400 for unsafe path {unsafe_path}, got {resp}"
            );
            let err_json: serde_json::Value = serde_json::from_str(&resp).expect("400 json");
            assert!(
                err_json["error"]
                    .as_str()
                    .is_some_and(|msg| msg.contains(expected_substr)),
                "expected error containing {expected_substr:?} for {unsafe_path}, got: {err_json}"
            );
        }
        assert!(!outside.path().join("escaped.draki-trace.json").exists());
        assert!(!dir.path().join("-flag.draki-trace.json").exists());

        drop(server);
    }

    #[test]
    fn http_and_ws_reject_dns_rebinding_foreign_origins_and_never_emit_wildcard_cors() {
        let hub = DevToolsHub::new("iced", "Security App", "{}");
        let server = DevToolsServer::start(0, Arc::clone(&hub)).expect("start server");
        let port = server.port();
        let wrong_port = if port == u16::MAX { port - 1 } else { port + 1 };

        // Response headers must never contain Access-Control-Allow-Origin on GET or OPTIONS.
        for req in [
            format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
            format!("GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
            format!(
                "OPTIONS /api/command HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Origin: http://127.0.0.1:{port}\r\n\r\n"
            ),
        ] {
            let (_, head, _) = http_exchange_raw(port, &req);
            assert!(
                !head
                    .to_ascii_lowercase()
                    .contains("access-control-allow-origin"),
                "unexpected CORS header in response for {req:?}: {head}"
            );
        }

        // Non-loopback Host, wrong-port Host, and missing HTTP/1.1 Host are rejected with 403.
        let bad_host_cases = [
            (
                "GET /api/snapshot HTTP/1.1\r\nHost: evil.example\r\n\r\n".to_string(),
                "non-loopback Host header rejected",
            ),
            (
                format!("GET /api/snapshot HTTP/1.1\r\nHost: evil.example:{port}\r\n\r\n"),
                "non-loopback Host header rejected",
            ),
            (
                format!("GET /api/snapshot HTTP/1.1\r\nHost: 127.0.0.1:{wrong_port}\r\n\r\n"),
                "Host header port mismatch",
            ),
            (
                "GET /api/snapshot HTTP/1.1\r\n\r\n".to_string(),
                "missing Host header",
            ),
        ];
        for (bad_req, expected_error) in bad_host_cases {
            let (status, body) = http_exchange(port, &bad_req);
            assert_eq!(status, 403, "expected 403 for request: {bad_req:?}");
            let err_json: serde_json::Value = serde_json::from_str(&body).expect("403 json");
            assert_eq!(err_json["error"], expected_error);
        }

        // HTTP/1.0 without Host is allowed, as are localhost and [::1] loopback hosts.
        for valid_health_req in [
            "GET /api/health HTTP/1.0\r\n\r\n".to_string(),
            format!("GET /api/health HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"),
            format!("GET /api/health HTTP/1.1\r\nHost: [::1]:{port}\r\n\r\n"),
        ] {
            let (status, body) = http_exchange(port, &valid_health_req);
            assert_eq!(status, 200);
            let health: serde_json::Value = serde_json::from_str(&body).expect("health json");
            assert_eq!(health["ok"], true);
        }

        // Foreign, null, and wrong-port Origins are rejected with 403 on OPTIONS, GET, POST, /ws
        // and must NOT mutate hub state.
        assert!(!hub.layout_explain());
        let wrong_port_origin = format!("http://127.0.0.1:{wrong_port}");
        let https_origin = format!("https://127.0.0.1:{port}");
        let bad_origins = [
            ("https://evil.example", "non-http Origin rejected"),
            ("null", "invalid Origin header"),
            (wrong_port_origin.as_str(), "Origin port mismatch"),
            (https_origin.as_str(), "non-http Origin rejected"),
        ];
        for (origin, expected_error) in bad_origins {
            let opt_req = format!(
                "OPTIONS /api/command HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\n\r\n"
            );
            let (status, head, body) = http_exchange_raw(port, &opt_req);
            assert_eq!(status, 403);
            assert!(
                !head
                    .to_ascii_lowercase()
                    .contains("access-control-allow-origin")
            );
            let err_json: serde_json::Value = serde_json::from_str(&body).expect("403 opt json");
            assert_eq!(err_json["error"], expected_error);

            let get_req = format!(
                "GET /api/snapshot HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\n\r\n"
            );
            let (status, body) = http_exchange(port, &get_req);
            assert_eq!(status, 403);
            let err_json: serde_json::Value = serde_json::from_str(&body).expect("403 get json");
            assert_eq!(err_json["error"], expected_error);

            let post_body = r#"{"type":"toggle_layout_explain","enabled":true}"#;
            let post_req = format!(
                "POST /api/command HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Origin: {origin}\r\n\
                 Content-Length: {}\r\n\r\n{post_body}",
                post_body.len()
            );
            let (status, body) = http_exchange(port, &post_req);
            assert_eq!(status, 403);
            let err_json: serde_json::Value = serde_json::from_str(&body).expect("403 post json");
            assert_eq!(err_json["error"], expected_error);
            assert!(
                !hub.layout_explain(),
                "rejected foreign-Origin POST must not mutate hub state"
            );

            let ws_req = format!(
                "GET /ws HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Origin: {origin}\r\n\
                 Upgrade: websocket\r\n\
                 Connection: Upgrade\r\n\
                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                 Sec-WebSocket-Version: 13\r\n\r\n"
            );
            let (status, body) = http_exchange(port, &ws_req);
            assert_eq!(status, 403);
            let err_json: serde_json::Value = serde_json::from_str(&body).expect("403 ws json");
            assert_eq!(err_json["error"], expected_error);
        }

        // Exact same-origin loopback succeeds on OPTIONS and GET.
        for origin in [
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
            format!("http://[::1]:{port}"),
        ] {
            let opt_req = format!(
                "OPTIONS /api/command HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\n\r\n"
            );
            let (status, head, _) = http_exchange_raw(port, &opt_req);
            assert_eq!(status, 204);
            assert!(
                !head
                    .to_ascii_lowercase()
                    .contains("access-control-allow-origin")
            );

            let get_req = format!(
                "GET /api/snapshot HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\n\r\n"
            );
            let (status, snap_body) = http_exchange(port, &get_req);
            assert_eq!(status, 200);
            let snap: DevToolsSnapshot = serde_json::from_str(&snap_body).expect("snapshot json");
            assert_eq!(snap.app_title, "Security App");
        }

        // Duplicate singleton headers (Host, Origin, Authorization, Content-Length) return 400.
        for dup_req in [
            format!(
                "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nHost: evil.example\r\n\r\n"
            ),
            format!(
                "GET /api/health HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Origin: http://127.0.0.1:{port}\r\n\
                 Origin: https://evil.example\r\n\r\n"
            ),
            format!(
                "GET /api/health HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Authorization: Bearer a\r\n\
                 Authorization: Bearer b\r\n\r\n"
            ),
            format!(
                "POST /api/command HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Content-Length: 2\r\n\
                 Content-Length: 2\r\n\r\n{{}}"
            ),
        ] {
            let (status, body) = http_exchange(port, &dup_req);
            assert_eq!(
                status, 400,
                "expected 400 for duplicate header request: {dup_req:?}"
            );
            assert!(
                body.contains("duplicate singleton http header"),
                "unexpected: {body}"
            );
        }

        drop(server);
    }

    #[test]
    fn optional_auth_token_protects_api_and_ws_while_allowing_ui_and_health() {
        let hub = DevToolsHub::new("gpui", "Auth App", "{}");
        let server = DevToolsServer::start_with_token(
            0,
            Arc::clone(&hub),
            Some("super-secret-token".to_string()),
        )
        .expect("start authenticated server");
        let port = server.port();

        let assert_401 = |req: &str| {
            let (status, head, body) = http_exchange_raw(port, req);
            assert_eq!(status, 401, "expected 401 for {req:?}");
            assert!(
                head.contains("WWW-Authenticate: Bearer realm=\"draki-devtools\""),
                "missing WWW-Authenticate header: {head}"
            );
            let parsed: serde_json::Value = serde_json::from_str(&body).expect("401 json");
            assert_eq!(parsed["error"], "unauthorized");
        };

        // GET / and GET /api/health remain accessible without a token.
        let (status, html) = http_exchange(
            port,
            &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        assert!(html.contains("Draki DevTools"));

        let (status, health_body) = http_exchange(
            port,
            &format!("GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        let health: serde_json::Value = serde_json::from_str(&health_body).expect("health json");
        assert_eq!(health["ok"], true);
        assert_eq!(health["engine"], "gpui");

        // Protected /api/* endpoints return 401 without token or with wrong token, without mutating hub.
        assert_401(&format!(
            "GET /api/snapshot HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
        ));
        assert_401(&format!(
            "GET /api/snapshot HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Authorization: Bearer wrong-token\r\n\r\n"
        ));
        assert_401(&format!(
            "GET /api/trace HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
        ));

        let export_body = r#"{"format":"trace"}"#;
        assert_401(&format!(
            "POST /api/trace/export HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Content-Length: {}\r\n\r\n{export_body}",
            export_body.len()
        ));

        let cmd_body = r#"{"type":"toggle_layout_explain","enabled":true}"#;
        assert_401(&format!(
            "POST /api/command HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Content-Length: {}\r\n\r\n{cmd_body}",
            cmd_body.len()
        ));
        assert!(
            !hub.layout_explain(),
            "unauthorized POST /api/command must not mutate hub state"
        );

        assert_401(&format!(
            "GET /ws HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        ));
        assert_401(&format!(
            "GET /ws?token=wrong HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        ));

        // Valid bearer token unlocks /api/snapshot.
        let (status, snap_body) = http_exchange(
            port,
            &format!(
                "GET /api/snapshot HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Authorization: Bearer super-secret-token\r\n\r\n"
            ),
        );
        assert_eq!(status, 200);
        let snap: DevToolsSnapshot = serde_json::from_str(&snap_body).expect("auth snapshot json");
        assert_eq!(snap.app_title, "Auth App");

        // Helper to connect over /ws, verify 101, and read the initial DevToolsSnapshot frame.
        let assert_ws_receives_snapshot = |upgrade_req: &str| {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect ws");
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .expect("timeout");
            stream
                .write_all(upgrade_req.as_bytes())
                .expect("send ws auth");
            stream.flush().expect("flush ws auth");
            let mut resp = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                stream.read_exact(&mut byte).expect("read handshake byte");
                resp.push(byte[0]);
                if resp.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            assert!(
                String::from_utf8_lossy(&resp).starts_with("HTTP/1.1 101 Switching Protocols"),
                "expected 101 upgrade with valid ws auth"
            );
            let shutdown = AtomicBool::new(false);
            let frame = ws::read_frame(&mut stream, &shutdown)
                .expect("read initial ws frame")
                .expect("initial ws frame present");
            let WsFrame::Text(payload) = frame else {
                panic!("expected text snapshot frame, got {frame:?}");
            };
            let ws_snap: DevToolsSnapshot =
                serde_json::from_str(&payload).expect("parse initial ws snapshot");
            assert_eq!(ws_snap.app_title, "Auth App");
        };

        // Valid ?token=<token> unlocks /ws and streams initial snapshot.
        assert_ws_receives_snapshot(&format!(
            "GET /ws?token=super-secret-token HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Origin: http://127.0.0.1:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        ));

        // Valid Authorization: Bearer header also unlocks /ws and streams initial snapshot.
        assert_ws_receives_snapshot(&format!(
            "GET /ws HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Authorization: Bearer super-secret-token\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        ));

        drop(server);
    }

    #[test]
    fn chunked_transfer_and_incomplete_websocket_upgrade_are_rejected() {
        let hub = DevToolsHub::new("iced", "Reject", "{}");
        let server = DevToolsServer::start(0, Arc::clone(&hub)).expect("start");
        let port = server.port();

        let chunked = format!(
            "POST /api/command HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
        );
        let (status, body) = http_exchange(port, &chunked);
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("chunked"), "{body}");

        let missing_version = format!(
            "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        );
        let (status, body) = http_exchange(port, &missing_version);
        assert_eq!(status, 400, "{body}");

        let bad_version = format!(
            "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 8\r\n\r\n"
        );
        let (status, _) = http_exchange(port, &bad_version);
        assert_eq!(status, 400);
        drop(server);
    }

    fn http_exchange_bytes(port: u16, raw_request: &str) -> (u16, String, Vec<u8>) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("timeout");
        stream.write_all(raw_request.as_bytes()).expect("write");
        stream.flush().expect("flush");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).expect("read");
        let split = find_subslice(&raw, b"\r\n\r\n").expect("http separator");
        let head = String::from_utf8_lossy(&raw[..split]).into_owned();
        let status: u16 = head
            .lines()
            .next()
            .expect("status line")
            .split_whitespace()
            .nth(1)
            .expect("status code")
            .parse()
            .expect("u16 status");
        (status, head, raw[split + 4..].to_vec())
    }

    #[test]
    fn http_windows_screenshot_and_await_frame_endpoints_work_deterministically() {
        use crate::compositor::encode_rgba_to_png;
        use crate::protocol::{LiveWindowInfo, LiveWindowsSnapshot};

        let hub = DevToolsHub::new("gpui", "Multi-Window API", "{}");
        hub.upsert_window_info(LiveWindowInfo {
            label: "main".into(),
            title: "Main Window".into(),
            route: "/".into(),
            visible: true,
            focused: false,
            viewport_width: 1200.0,
            viewport_height: 800.0,
            frame_seq: 0,
            page_state_debug: "MainState".into(),
        });
        hub.upsert_window_info(LiveWindowInfo {
            label: "settings".into(),
            title: "Settings Window".into(),
            route: "/settings".into(),
            visible: true,
            focused: true,
            viewport_width: 600.0,
            viewport_height: 450.0,
            frame_seq: 0,
            page_state_debug: "SettingsState".into(),
        });
        hub.begin_frame_nodes_for("main", 1200.0, 800.0);
        hub.commit_frame_nodes_for("main");
        hub.begin_frame_nodes_for("settings", 600.0, 450.0);
        hub.commit_frame_nodes_for("settings");

        let main_png = encode_rgba_to_png(4, 4, &[0x11u8; 4 * 4 * 4]).expect("main png");
        let settings_png = encode_rgba_to_png(6, 4, &[0x77u8; 6 * 4 * 4]).expect("settings png");

        let server = DevToolsServer::start(0, Arc::clone(&hub)).expect("start server");
        let port = server.port();

        // 1. GET /api/windows returns both windows with focus and viewport metadata.
        let (status, body) = http_exchange(
            port,
            &format!("GET /api/windows HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        let wins: LiveWindowsSnapshot = serde_json::from_str(&body).expect("windows json");
        assert_eq!(wins.focused_window.as_deref(), Some("settings"));
        assert_eq!(wins.windows.len(), 2);
        assert_eq!(wins.windows[0].label, "main");
        assert_eq!(wins.windows[1].label, "settings");
        assert!(wins.windows[1].focused);

        // 2. GET /api/screenshot returns 503 when no frame exists, 404 for unknown window.
        let (status, _, _) = http_exchange_bytes(
            port,
            &format!("GET /api/screenshot HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 503);

        let (status, _, _) = http_exchange_bytes(
            port,
            &format!(
                "GET /api/screenshot?window=missing HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
            ),
        );
        assert_eq!(status, 404);

        // 3. Cached PNGs serve exact raw image/png bytes per window label.
        hub.set_window_screenshot_png("main", main_png.clone());
        hub.set_window_screenshot_png("settings", settings_png.clone());

        let (status, head, bytes) = http_exchange_bytes(
            port,
            &format!("GET /api/screenshot HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        assert!(head.contains("Content-Type: image/png"));
        assert_eq!(bytes, settings_png);

        let (status, head, bytes) = http_exchange_bytes(
            port,
            &format!("GET /api/screenshot?window=main HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert_eq!(status, 200);
        assert!(head.contains("Content-Type: image/png"));
        assert_eq!(bytes, main_png);

        // 4. On-demand live poller fulfills GET /api/screenshot?window=settings dynamically.
        let live_png = encode_rgba_to_png(8, 6, &[0xAAu8; 8 * 6 * 4]).expect("live png");
        let poller_hub = Arc::clone(&hub);
        let poller_png = live_png.clone();
        let poller_guard = hub.register_live_poller();
        let poller_thread = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                let reqs = poller_hub.drain_screenshot_requests_for_window("settings");
                if !reqs.is_empty() {
                    for req in reqs {
                        req.respond(Ok(poller_png.clone()));
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        let (status, head, bytes) = http_exchange_bytes(
            port,
            &format!(
                "GET /api/screenshot?window=settings HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
            ),
        );
        poller_thread.join().expect("poller join");
        assert_eq!(status, 200);
        assert!(head.contains("Content-Type: image/png"));
        assert_eq!(bytes, live_png);

        // 5. POST /api/command with await_frame=true waits until command drains AND frame advances.
        let await_hub = Arc::clone(&hub);
        let await_worker = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                let cmds = await_hub.drain_commands_for_window("main");
                if !cmds.is_empty() {
                    await_hub.update_state(
                        "PostFrameState { clicked: true }".into(),
                        String::new(),
                        String::new(),
                    );
                    await_hub.begin_frame_nodes_for("main", 1200.0, 800.0);
                    await_hub.commit_frame_nodes_for("main");
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        let payload =
            r#"{"type":"click_node","test_id":"go-btn","window_label":"main","await_frame":true}"#;
        let req = format!(
            "POST /api/command HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\
             \r\n\
             {payload}",
            payload.len()
        );
        let (status, resp_body) = http_exchange(port, &req);
        await_worker.join().expect("await worker join");
        drop(poller_guard);
        assert_eq!(status, 200);
        let snap: DevToolsSnapshot = serde_json::from_str(&resp_body).expect("post-frame snap");
        assert_eq!(snap.page_state_debug, "PostFrameState { clicked: true }");

        drop(server);
    }
}
