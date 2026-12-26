//! Lightweight native SSR preview runner used when a Web app binary runs outside `wasm32`.

use std::io::{Read, Write};
use std::net::TcpListener;

use crate::error::WebError;
use crate::runtime::{WebApplication, WebController};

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

    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            continue;
        };
        let mut req_buf = [0u8; 2048];
        let read_len = stream.read(&mut req_buf).unwrap_or(0);
        let req_line = String::from_utf8_lossy(&req_buf[..read_len]);
        if let Some(path) = parse_request_path(&req_line)
            && path != "/favicon.ico"
        {
            controller.navigate(path);
        }
        let body = controller.document_html();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }
    Ok(())
}

fn parse_request_path(req: &str) -> Option<&str> {
    let first_line = req.lines().next()?;
    let mut parts = first_line.split_whitespace();
    let _method = parts.next()?;
    let path = parts.next()?;
    if path.starts_with('/') {
        Some(path)
    } else {
        None
    }
}
