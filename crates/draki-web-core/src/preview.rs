//! Lightweight native SSR preview runner used when a Web app binary runs outside `wasm32`.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use crate::error::WebError;
use crate::runtime::{WebApplication, WebController};

const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PREVIEW_HEADER_BYTES: usize = 32 * 1024;

const NON_PAGE_PATHS: &[&str] = &[
    "/favicon.ico",
    "/robots.txt",
    "/manifest.json",
    "/site.webmanifest",
    "/sitemap.xml",
    "/browserconfig.xml",
];

const NON_PAGE_PREFIXES: &[&str] = &["/images/", "/fonts/", "/assets/", "/static/"];

const NON_PAGE_EXTENSIONS: &[&str] = &[
    "ico",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "webp",
    "avif",
    "svg",
    "bmp",
    "css",
    "js",
    "mjs",
    "cjs",
    "ts",
    "map",
    "wasm",
    "json",
    "xml",
    "txt",
    "webmanifest",
    "woff",
    "woff2",
    "ttf",
    "otf",
    "eot",
    "pdf",
    "zip",
    "gz",
    "mp3",
    "mp4",
    "webm",
    "ogg",
    "wav",
];

/// Runs a native SSR preview for `controller`:
/// - When `DRAKI_WEB_SSR_ONCE=1` is set, prints the rendered HTML document to stdout and exits.
/// - Otherwise serves the rendered HTML document over HTTP on `127.0.0.1:${DRAKI_WEB_PORT:-3000}`.
pub fn run_native_preview<A: WebApplication>(
    mut controller: WebController<A>,
) -> Result<(), WebError> {
    controller.mount()?;
    if std::env::var("DRAKI_WEB_SSR_ONCE").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        println!("{}", controller.document_html());
        return Ok(());
    }

    let port = std::env::var("DRAKI_WEB_PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(3000);
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr)?;
    println!("[draki-web] Preview server listening at http://{addr}");
    println!("[draki-web] Tip: run `draki bundle --target wasm` to build a browser WASM bundle.");

    // Readers pull headers off the accept thread so a slow client cannot stall `accept`.
    // The controller stays on this thread because `WebController` is not `Send`.
    let (job_tx, job_rx) = flume::bounded::<TcpStream>(8);
    let (ready_tx, ready_rx) = flume::bounded::<(TcpStream, Vec<u8>)>(8);
    let accept_tx = job_tx;
    let _accept_thread = std::thread::spawn(move || {
        for incoming in listener.incoming() {
            let Ok(stream) = incoming else {
                continue;
            };
            if accept_tx
                .send_timeout(stream, Duration::from_millis(200))
                .is_err()
            {
                continue;
            }
        }
    });
    let mut readers = Vec::new();
    for _ in 0..2 {
        let jobs = job_rx.clone();
        let ready = ready_tx.clone();
        readers.push(std::thread::spawn(move || {
            while let Ok(mut stream) = jobs.recv() {
                let buf = read_preview_headers(&mut stream);
                if buf.is_empty() {
                    continue;
                }
                if !contains_header_terminator(&buf) {
                    let _ = stream.write_all(header_too_large_response().as_bytes());
                    let _ = stream.flush();
                    continue;
                }
                if ready.send((stream, buf)).is_err() {
                    break;
                }
            }
        }));
    }
    drop(job_rx);
    drop(ready_tx);
    while let Ok((mut stream, buf)) = ready_rx.recv() {
        let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
        let raw_request = String::from_utf8_lossy(&buf);
        let response = build_preview_response(&mut controller, &raw_request);
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }
    for reader in readers {
        let _ = reader.join();
    }
    Ok(())
}

fn read_preview_headers(stream: &mut TcpStream) -> Vec<u8> {
    let deadline = Instant::now() + SOCKET_IO_TIMEOUT;
    let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
    let mut req_buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    while req_buf.len() < MAX_PREVIEW_HEADER_BYTES {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        let _ = stream.set_read_timeout(Some(remaining));
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let room = MAX_PREVIEW_HEADER_BYTES - req_buf.len();
                let take = n.min(room);
                req_buf.extend_from_slice(&chunk[..take]);
                if contains_header_terminator(&req_buf) {
                    break;
                }
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    req_buf
}

/// Serves a single HTTP request on `stream` with bounded read/write timeouts.
pub fn handle_preview_stream<A: WebApplication>(
    controller: &mut WebController<A>,
    mut stream: TcpStream,
) {
    let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
    let req_buf = read_preview_headers(&mut stream);
    if req_buf.is_empty() {
        return;
    }
    if !contains_header_terminator(&req_buf) {
        let _ = stream.write_all(header_too_large_response().as_bytes());
        let _ = stream.flush();
        return;
    }
    let raw_request = String::from_utf8_lossy(&req_buf);
    let response = build_preview_response(controller, &raw_request);
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn contains_header_terminator(buf: &[u8]) -> bool {
    buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.windows(2).any(|w| w == b"\n\n")
}

/// Evaluates a raw HTTP/1.1 preview request, navigating `controller` only on `GET` requests
/// targeting HTML pages and returning `404 Not Found` without mutating state otherwise.
pub fn build_preview_response<A: WebApplication>(
    controller: &mut WebController<A>,
    raw_request: &str,
) -> String {
    let Some((method, path)) = parse_request_line(raw_request) else {
        return not_found_response();
    };
    if !preview_host_is_loopback(raw_request) {
        return bad_request_response("Host must be a loopback address");
    }
    if method != "GET" {
        return not_found_response();
    }
    let accept = parse_accept_header(raw_request);
    if !is_html_page_request(path, accept) {
        return not_found_response();
    }

    controller.navigate(path);
    let body = controller.document_html();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

fn not_found_response() -> String {
    "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found".to_string()
}

fn bad_request_response(message: &str) -> String {
    format!(
        "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{message}",
        message.len()
    )
}

fn header_too_large_response() -> String {
    bad_request_response("request headers exceed 32 KiB")
}

fn preview_host_is_loopback(req: &str) -> bool {
    let Some(host) = header_value(req, "host") else {
        return false;
    };
    let host = host.trim();
    if host.is_empty() {
        return false;
    }
    let hostname = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or(host)
    };
    matches!(
        hostname.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

fn header_value<'a>(req: &'a str, name: &str) -> Option<&'a str> {
    for line in req.lines().skip(1) {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            break;
        }
        if let Some((key, value)) = trimmed.split_once(':')
            && key.trim().eq_ignore_ascii_case(name)
        {
            return Some(value.trim());
        }
    }
    None
}

fn parse_request_line(req: &str) -> Option<(&str, &str)> {
    let first_line = req.lines().next()?;
    let mut parts = first_line.split_whitespace();
    let method = parts.next()?;
    let path = parts.next()?;
    if path.starts_with('/') {
        Some((method, path))
    } else {
        None
    }
}

fn parse_accept_header(req: &str) -> Option<&str> {
    for line in req.lines().skip(1) {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("accept")
        {
            return Some(value.trim());
        }
    }
    None
}

fn is_html_page_request(path: &str, accept: Option<&str>) -> bool {
    let pathname = path.split(['?', '#']).next().unwrap_or(path);
    let lower_path = pathname.to_ascii_lowercase();

    if NON_PAGE_PATHS.contains(&lower_path.as_str()) {
        return false;
    }
    if NON_PAGE_PREFIXES
        .iter()
        .any(|prefix| lower_path.starts_with(prefix))
    {
        return false;
    }

    if let Some(last_segment) = lower_path.rsplit('/').next()
        && let Some((_, ext)) = last_segment.rsplit_once('.')
        && NON_PAGE_EXTENSIONS.contains(&ext)
    {
        return false;
    }

    if let Some(accept_val) = accept
        && !accept_allows_html(accept_val)
    {
        return false;
    }

    true
}

fn accept_allows_html(accept: &str) -> bool {
    let trimmed = accept.trim();
    if trimmed.is_empty() {
        return true;
    }

    let mut explicit_html_q: Option<f32> = None;
    let mut wildcard_allowed = false;

    for raw_range in trimmed.split(',') {
        let mut parts = raw_range.split(';');
        let media = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        let q = parts
            .find_map(|param| {
                let (k, v) = param.split_once('=')?;
                if k.trim().eq_ignore_ascii_case("q") {
                    v.trim().parse::<f32>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(1.0);

        match media.as_str() {
            "text/html" => explicit_html_q = Some(q),
            "text/*" | "*/*" if q > 0.0 => wildcard_allowed = true,
            _ => {}
        }
    }

    match explicit_html_q {
        Some(q) => q > 0.0,
        None => wildcard_allowed,
    }
}
