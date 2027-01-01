//! Shared plugin protocol, identifier, and security helpers.
//!
//! Plugins should delegate JSON payload handling, application-id checks, Unix
//! directory hardening, and background event pumps here instead of copying them.

use std::fmt::Write as _;
#[cfg(unix)]
use std::path::Path;

#[inline]
fn is_correlation_key_bytes(key: &[u8]) -> bool {
    matches!(
        key,
        b"correlationId" | b"requestId" | b"correlation_id" | b"request_id"
    )
}

/// Escapes `value` for inclusion inside a JSON string literal.
///
/// The result does not include surrounding quotes. It matches `serde_json`'s
/// default string escaping, including `\b`, `\f`, and other controls as `\u00xx`.
pub fn json_escape_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let b = c as u8;
                let _ = write!(out, "\\u{:04x}", b);
            }
            c => out.push(c),
        }
    }
    out
}

/// Depth-1 extraction of a top-level correlation id.
///
/// Accepts `correlationId`, `requestId`, `correlation_id`, and `request_id`.
/// String values are JSON-unescaped. Numbers are returned as their canonical
/// literal. Nested objects and arrays are ignored. Returns `None` when the
/// payload is not a JSON object or no supported key is present.
pub fn extract_plugin_correlation_id(payload: &str) -> Option<String> {
    let mut cursor = JsonCursor::new(payload.trim().as_bytes());
    if cursor.bump() != Some(b'{') {
        return None;
    }
    cursor.skip_ws();
    if cursor.peek() == Some(b'}') {
        return None;
    }
    loop {
        cursor.skip_ws();
        let is_match = cursor.parse_is_correlation_key()?;
        cursor.skip_ws();
        if cursor.bump() != Some(b':') {
            return None;
        }
        cursor.skip_ws();
        if is_match {
            if let Some(id) = cursor.parse_correlation_value()? {
                return Some(id);
            }
        } else {
            cursor.skip_value()?;
        }
        cursor.skip_ws();
        match cursor.bump() {
            Some(b',') => continue,
            Some(b'}') => return None,
            _ => return None,
        }
    }
}

/// Decodes a plugin result payload.
///
/// A JSON string is fully unescaped (`\"`, `\\`, `\/`, `\b`, `\f`, `\n`,
/// `\r`, `\t`, `\uXXXX`, and surrogate pairs). Malformed strings, lone
/// surrogates, and non-string payloads fall back to the original text.
pub fn parse_plugin_result_payload(payload: &str) -> String {
    let trimmed = payload.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let body = &trimmed[1..trimmed.len() - 1];
        if let Some(decoded) = unescape_json_string(body) {
            return decoded;
        }
    }
    payload.to_string()
}

/// Returns `true` when `kind` represents a plugin result event.
///
/// Matches the canonical generic kinds (`"result"`, `"picked"`, `"saved"`,
/// `"captured"`) and command-scoped `<command>_result` kinds with a non-empty
/// command prefix.
pub fn is_plugin_result_kind(kind: &str) -> bool {
    matches!(kind, "result" | "picked" | "saved" | "captured")
        || kind
            .strip_suffix("_result")
            .is_some_and(|prefix| !prefix.is_empty())
}

/// Returns `true` when `kind` represents a plugin error event.
///
/// Matches the canonical generic kinds (`"error"`, `"failed"`) and
/// command-scoped `<command>_error` kinds with a non-empty command prefix.
pub fn is_plugin_error_kind(kind: &str) -> bool {
    matches!(kind, "error" | "failed")
        || kind
            .strip_suffix("_error")
            .is_some_and(|prefix| !prefix.is_empty())
}

/// Returns `true` when plugin event `kind` can resolve a pending `command`.
///
/// Command-scoped `<cmd>_result` / `<cmd>_error` events match only when
/// `cmd == command`. Generic result/error kinds (`"result"`, `"picked"`,
/// `"saved"`, `"captured"`, `"error"`, `"failed"`) match any pending command
/// on the same plugin. Non-result/non-error kinds never match.
pub fn plugin_event_matches_command(kind: &str, command: &str) -> bool {
    if !is_plugin_result_kind(kind) && !is_plugin_error_kind(kind) {
        return false;
    }
    if let Some(prefix) = kind
        .strip_suffix("_result")
        .or_else(|| kind.strip_suffix("_error"))
        .filter(|prefix| !prefix.is_empty())
    {
        return prefix == command;
    }
    true
}

/// Validates an application identifier used for paths, sockets, and storage keys.
///
/// The identifier must be non-empty, free of surrounding whitespace, must not
/// be `.` / `..` or contain `..`, and may only use ASCII alphanumerics, `.`,
/// `-`, or `_`.
pub fn validate_app_id(app_id: &str) -> Result<(), String> {
    if app_id.is_empty() || app_id.trim().is_empty() {
        return Err("identifier must not be empty".to_string());
    }
    if app_id != app_id.trim() {
        return Err("identifier must not have leading or trailing whitespace".to_string());
    }
    if app_id == "." || app_id == ".." || app_id.contains("..") {
        return Err("identifier must not be a relative path segment or contain `..`".to_string());
    }
    if !app_id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    {
        return Err(
            "identifier may only contain ASCII alphanumerics, `.`, `-`, or `_` and must not contain control characters or path separators"
                .to_string(),
        );
    }
    Ok(())
}

/// Returns the effective user id (`geteuid`).
#[cfg(unix)]
pub fn unix_euid() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: `geteuid` is a thread-safe POSIX syscall with no preconditions or memory side effects.
    unsafe { geteuid() }
}

/// Creates or tightens `path` so it is an owner-only (`0o700`) directory.
///
/// Rejects symlinks, non-directories, a mismatched owner, and group/world
/// writable modes. Owner-readable directories that are not group/world
/// writable are tightened to `0o700` through the opened directory descriptor.
#[cfg(unix)]
pub fn ensure_secure_unix_dir(path: &Path) -> std::io::Result<()> {
    ensure_secure_unix_dir_for_uid(path, unix_euid())
}

/// [`ensure_secure_unix_dir`] with an explicit expected owner.
#[cfg(unix)]
pub fn ensure_secure_unix_dir_for_uid(path: &Path, expected_uid: u32) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    let create_err = match std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
    {
        Ok(()) => None,
        Err(err) if err.kind() == ErrorKind::AlreadyExists => None,
        Err(source) => Some(source),
    };

    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(source) => return Err(create_err.unwrap_or(source)),
    };
    if meta.file_type().is_symlink() {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "directory must not be a symlink",
        ));
    }
    if !meta.is_dir() {
        return Err(create_err.unwrap_or_else(|| {
            Error::new(
                ErrorKind::NotADirectory,
                "directory path is not a directory",
            )
        }));
    }
    if meta.uid() != expected_uid {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            format!(
                "directory is owned by uid {}, expected uid {expected_uid}",
                meta.uid()
            ),
        ));
    }

    let mode = meta.mode() & 0o777;
    if mode & 0o022 != 0 {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            format!(
                "directory has group/world-writable permissions {mode:#05o}; expected owner-only access (0o700)"
            ),
        ));
    }
    if mode & 0o077 != 0 {
        let dir_fd = std::fs::File::open(path)?;
        let fd_meta = dir_fd.metadata()?;
        if !fd_meta.is_dir()
            || fd_meta.dev() != meta.dev()
            || fd_meta.ino() != meta.ino()
            || fd_meta.uid() != expected_uid
            || (fd_meta.mode() & 0o022) != 0
        {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "directory changed during security verification",
            ));
        }
        dir_fd.set_permissions(std::fs::Permissions::from_mode(0o700))?;
        let verified = std::fs::symlink_metadata(path)?;
        if verified.file_type().is_symlink()
            || !verified.is_dir()
            || verified.dev() != fd_meta.dev()
            || verified.ino() != fd_meta.ino()
            || verified.uid() != expected_uid
            || (verified.mode() & 0o077) != 0
        {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "directory failed post-fchmod security verification",
            ));
        }
    }
    Ok(())
}

/// Background plugin event pump backed by a bounded stop channel.
///
/// `Drop` and [`PluginEventPump::stop`] signal the worker and join it. The
/// worker receives the stop [`flume::Receiver`] and must exit once that
/// receiver is signaled or disconnected.
#[cfg(not(target_arch = "wasm32"))]
pub struct PluginEventPump {
    stop_tx: Option<flume::Sender<()>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl PluginEventPump {
    /// Spawns `work` on a named thread. `work` is given the stop receiver.
    pub fn start<F>(thread_name: impl Into<String>, work: F) -> std::io::Result<Self>
    where
        F: FnOnce(flume::Receiver<()>) + Send + 'static,
    {
        let (stop_tx, stop_rx) = flume::bounded::<()>(1);
        let worker = std::thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || work(stop_rx))?;
        Ok(Self {
            stop_tx: Some(stop_tx),
            worker: Some(worker),
        })
    }

    /// Signals the worker to stop and joins it. Further calls are no-ops.
    pub fn stop(&mut self) {
        if let Some(stop_tx) = self.stop_tx.take() {
            let _ = stop_tx.try_send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for PluginEventPump {
    fn drop(&mut self) {
        self.stop();
    }
}

struct JsonCursor<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl<'a> JsonCursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, index: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.index).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.index += 1;
        Some(byte)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.index += 1;
        }
    }

    fn scan_string(&mut self) -> Option<(&'a [u8], bool)> {
        if self.bump() != Some(b'"') {
            return None;
        }
        let start = self.index;
        let mut escaped = false;
        let mut has_escape = false;
        while let Some(byte) = self.bump() {
            if escaped {
                escaped = false;
                continue;
            }
            match byte {
                b'\\' => {
                    escaped = true;
                    has_escape = true;
                }
                b'"' => return Some((&self.bytes[start..self.index - 1], has_escape)),
                _ => {}
            }
        }
        None
    }

    fn parse_is_correlation_key(&mut self) -> Option<bool> {
        let (raw, has_escape) = self.scan_string()?;
        if !has_escape {
            return Some(is_correlation_key_bytes(raw));
        }
        let body = std::str::from_utf8(raw).ok()?;
        match_escaped_correlation_key(body)
    }

    fn parse_string(&mut self) -> Option<String> {
        let (raw, has_escape) = self.scan_string()?;
        let body = std::str::from_utf8(raw).ok()?;
        if !has_escape {
            return Some(body.to_owned());
        }
        unescape_json_string(body)
    }

    fn finish_string(&mut self) -> Option<()> {
        let mut escaped = false;
        while let Some(byte) = self.bump() {
            if escaped {
                escaped = false;
                continue;
            }
            match byte {
                b'\\' => escaped = true,
                b'"' => return Some(()),
                _ => {}
            }
        }
        None
    }

    fn skip_value(&mut self) -> Option<()> {
        match self.peek()? {
            b'"' => {
                let (raw, has_escape) = self.scan_string()?;
                if has_escape {
                    let body = std::str::from_utf8(raw).ok()?;
                    validate_json_string_escapes(body)?;
                }
                Some(())
            }
            b'-' | b'0'..=b'9' => self.skip_number(),
            b'{' => self.skip_container(b'{', b'}'),
            b'[' => self.skip_container(b'[', b']'),
            b't' => self.consume_literal(b"true"),
            b'f' => self.consume_literal(b"false"),
            b'n' => self.consume_literal(b"null"),
            _ => None,
        }
    }

    fn parse_correlation_value(&mut self) -> Option<Option<String>> {
        match self.peek()? {
            b'"' => self.parse_string().map(Some),
            b'-' | b'0'..=b'9' => self.parse_number_text().map(Some),
            b'{' => {
                self.skip_container(b'{', b'}')?;
                Some(None)
            }
            b'[' => {
                self.skip_container(b'[', b']')?;
                Some(None)
            }
            b't' => {
                self.consume_literal(b"true")?;
                Some(None)
            }
            b'f' => {
                self.consume_literal(b"false")?;
                Some(None)
            }
            b'n' => {
                self.consume_literal(b"null")?;
                Some(None)
            }
            _ => None,
        }
    }

    fn parse_number_text(&mut self) -> Option<String> {
        let start = self.index;
        self.skip_number()?;
        std::str::from_utf8(&self.bytes[start..self.index])
            .ok()
            .map(str::to_string)
    }

    fn skip_number(&mut self) -> Option<()> {
        if self.peek() == Some(b'-') {
            self.bump();
        }
        let mut saw_digit = false;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            saw_digit = true;
            self.bump();
        }
        if self.peek() == Some(b'.') {
            self.bump();
            let mut fraction = false;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                fraction = true;
                self.bump();
            }
            if !fraction {
                return None;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.bump();
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.bump();
            }
            let mut exponent = false;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                exponent = true;
                self.bump();
            }
            if !exponent {
                return None;
            }
        }
        if saw_digit { Some(()) } else { None }
    }

    fn consume_literal(&mut self, literal: &[u8]) -> Option<()> {
        if !self.bytes[self.index..].starts_with(literal) {
            return None;
        }
        self.index += literal.len();
        match self.peek() {
            None | Some(b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t') => Some(()),
            _ => None,
        }
    }

    fn skip_container(&mut self, open: u8, close: u8) -> Option<()> {
        if self.bump() != Some(open) {
            return None;
        }
        let mut depth = 1usize;
        while depth > 0 {
            match self.bump()? {
                b'"' => self.finish_string()?,
                byte if byte == open => depth += 1,
                byte if byte == close => depth -= 1,
                _ => {}
            }
        }
        Some(())
    }
}

fn decode_json_chars(input: &str, mut on_char: impl FnMut(char)) -> Option<()> {
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            on_char(ch);
            continue;
        }
        let decoded = match chars.next()? {
            '"' => '"',
            '\\' => '\\',
            '/' => '/',
            'b' => '\u{0008}',
            'f' => '\u{000c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => {
                let unit = read_hex4(&mut chars)?;
                if (0xD800..=0xDBFF).contains(&unit) {
                    if chars.next() != Some('\\') || chars.next() != Some('u') {
                        return None;
                    }
                    let low = read_hex4(&mut chars)?;
                    if !(0xDC00..=0xDFFF).contains(&low) {
                        return None;
                    }
                    let code_point =
                        0x1_0000 + (((u32::from(unit) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                    char::from_u32(code_point)?
                } else if (0xDC00..=0xDFFF).contains(&unit) {
                    return None;
                } else {
                    char::from_u32(u32::from(unit))?
                }
            }
            _ => return None,
        };
        on_char(decoded);
    }
    Some(())
}

fn unescape_json_string(input: &str) -> Option<String> {
    let mut out = String::with_capacity(input.len());
    decode_json_chars(input, |ch| out.push(ch))?;
    Some(out)
}

fn validate_json_string_escapes(input: &str) -> Option<()> {
    decode_json_chars(input, |_| {})
}

fn match_escaped_correlation_key(input: &str) -> Option<bool> {
    let mut buf = [0u8; 16];
    let mut len = 0usize;
    let mut overflow = false;
    decode_json_chars(input, |ch| {
        if overflow {
            return;
        }
        let need = ch.len_utf8();
        if len + need <= buf.len() {
            ch.encode_utf8(&mut buf[len..]);
            len += need;
        } else {
            overflow = true;
        }
    })?;
    Some(!overflow && is_correlation_key_bytes(&buf[..len]))
}

fn read_hex4(chars: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut value = 0u16;
    for _ in 0..4 {
        let digit = chars.next()?.to_digit(16)?;
        value = value.checked_mul(16)?.checked_add(digit as u16)?;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_escape_matches_serde_and_roundtrips_through_parse() {
        let samples = [
            "",
            "plain",
            "quote\"slash\\",
            "line\n\r\t",
            "\u{0008}\u{000c}\u{0001}",
            "emoji 😀",
            "mixed / path",
        ];
        for sample in samples {
            let encoded = format!("\"{}\"", json_escape_string(sample));
            assert_eq!(
                encoded,
                serde_json::to_string(sample).unwrap(),
                "{sample:?}"
            );
            assert_eq!(parse_plugin_result_payload(&encoded), sample);
        }
    }

    #[test]
    fn parse_unescapes_controls_unicode_and_surrogate_pairs_or_falls_back() {
        assert_eq!(
            parse_plugin_result_payload(r#""\b\f\n\r\t\/""#),
            "\u{0008}\u{000c}\n\r\t/"
        );
        assert_eq!(parse_plugin_result_payload(r#""\u0041\u00e9""#), "Aé");
        assert_eq!(parse_plugin_result_payload(r#""\uD83D\uDE00""#), "😀");
        assert_eq!(parse_plugin_result_payload(r#""\uD800""#), r#""\uD800""#);
        assert_eq!(parse_plugin_result_payload(r#""\q""#), r#""\q""#);
        assert_eq!(parse_plugin_result_payload("null"), "null");
        assert_eq!(parse_plugin_result_payload("  raw  "), "  raw  ");
    }

    #[test]
    fn extracts_only_top_level_correlation_keys() {
        assert_eq!(
            extract_plugin_correlation_id(r#"{"correlationId":42}"#).as_deref(),
            Some("42")
        );
        assert_eq!(
            extract_plugin_correlation_id(r#"{"request_id":"abc-1"}"#).as_deref(),
            Some("abc-1")
        );
        assert_eq!(
            extract_plugin_correlation_id(r#"{"nested":{"correlationId":1},"requestId":"z"}"#)
                .as_deref(),
            Some("z")
        );
        assert_eq!(
            extract_plugin_correlation_id(r#"{"note":"correlationId","correlation_id":"ok"}"#)
                .as_deref(),
            Some("ok")
        );
        assert_eq!(
            extract_plugin_correlation_id(r#"{"correlationId":"a\"b","requestId":"later"}"#)
                .as_deref(),
            Some("a\"b")
        );
        assert_eq!(extract_plugin_correlation_id(r#"{"other":1}"#), None);
        assert_eq!(extract_plugin_correlation_id("not-json"), None);
        assert_eq!(extract_plugin_correlation_id("[]"), None);
    }

    #[test]
    fn plugin_result_and_error_kind_matchers_align_across_engines() {
        for kind in [
            "result",
            "picked",
            "saved",
            "captured",
            "pick_file_result",
            "get_result",
        ] {
            assert!(is_plugin_result_kind(kind), "expected result kind: {kind}");
            assert!(!is_plugin_error_kind(kind), "unexpected error kind: {kind}");
        }

        for kind in ["error", "failed", "pick_file_error", "persist_error"] {
            assert!(is_plugin_error_kind(kind), "expected error kind: {kind}");
            assert!(!is_plugin_result_kind(kind), "unexpected result kind: {kind}");
        }

        for kind in ["", "_result", "_error", "pick_file", "left_click", "changed"] {
            assert!(!is_plugin_result_kind(kind), "unexpected result kind: {kind}");
            assert!(!is_plugin_error_kind(kind), "unexpected error kind: {kind}");
            assert!(
                !plugin_event_matches_command(kind, "pick_file"),
                "non-reply kind must not match: {kind}"
            );
        }

        assert!(plugin_event_matches_command("pick_file_result", "pick_file"));
        assert!(plugin_event_matches_command("pick_file_error", "pick_file"));
        assert!(!plugin_event_matches_command("pick_file_result", "save_file"));
        assert!(!plugin_event_matches_command("pick_file_error", "save_file"));

        assert!(plugin_event_matches_command("result", "read"));
        assert!(plugin_event_matches_command("picked", "pick_file"));
        assert!(plugin_event_matches_command("saved", "save_file"));
        assert!(plugin_event_matches_command("captured", "capture"));
        assert!(plugin_event_matches_command("error", "read"));
        assert!(plugin_event_matches_command("failed", "write"));

        assert!(!plugin_event_matches_command("_result", ""));
        assert!(!plugin_event_matches_command("_error", ""));
        assert!(!plugin_event_matches_command("pick_file_result", ""));
        assert!(!is_plugin_result_kind("RESULT"));
        assert!(!is_plugin_error_kind("Error"));
        assert!(is_plugin_result_kind("error_result") && !is_plugin_error_kind("error_result"));
        assert!(is_plugin_error_kind("result_error") && !is_plugin_result_kind("result_error"));
    }

    #[test]
    fn validate_app_id_uses_one_identifier_ruleset() {
        assert!(validate_app_id("dev.draki.mark-1_test").is_ok());
        for (bad, expected) in [
            ("", "must not be empty"),
            ("   ", "must not be empty"),
            (" dev.draki", "leading or trailing whitespace"),
            (".", "relative path segment"),
            ("..", "contain `..`"),
            ("Draki..App", "contain `..`"),
            ("dev/draki", "ASCII alphanumerics"),
            ("Draki\\App", "control characters or path separators"),
            ("Bad\nName", "control characters or path separators"),
            ("dev draki", "ASCII alphanumerics"),
        ] {
            let err = validate_app_id(bad).expect_err(bad);
            assert!(
                err.contains(expected),
                "expected `{expected}` in `{err}` for `{bad}`"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn ensure_secure_unix_dir_creates_0700_and_rejects_unsafe_entries() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = std::env::temp_dir().join(format!(
            "draki-secure-dir-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let uid = unix_euid();

        let private_dir = root.join(format!("draki-uid-{uid}"));
        ensure_secure_unix_dir_for_uid(&private_dir, uid).unwrap();
        let mode = std::fs::symlink_metadata(&private_dir)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
        ensure_secure_unix_dir(&private_dir).unwrap();

        let file_blocker = root.join("regular-file");
        std::fs::write(&file_blocker, b"not-a-dir").unwrap();
        let file_err = ensure_secure_unix_dir_for_uid(&file_blocker, uid).unwrap_err();
        assert_eq!(file_err.kind(), std::io::ErrorKind::NotADirectory);
        assert!(file_err.to_string().contains("not a directory"));

        let wrong_uid =
            ensure_secure_unix_dir_for_uid(&private_dir, uid.wrapping_add(1)).unwrap_err();
        assert_eq!(wrong_uid.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(wrong_uid.to_string().contains("owned by uid"));

        let link_dir = root.join("squatted-link");
        symlink(&private_dir, &link_dir).unwrap();
        let sym_err = ensure_secure_unix_dir_for_uid(&link_dir, uid).unwrap_err();
        assert!(sym_err.to_string().contains("symlink"));

        for (name, perm) in [("group-writable-dir", 0o770), ("world-writable-dir", 0o777)] {
            let writable_dir = root.join(name);
            std::fs::create_dir(&writable_dir).unwrap();
            std::fs::set_permissions(&writable_dir, std::fs::Permissions::from_mode(perm)).unwrap();
            let perm_err = ensure_secure_unix_dir_for_uid(&writable_dir, uid).unwrap_err();
            assert!(perm_err.to_string().contains("group/world-writable"));
        }

        let tighten_dir = root.join("tighten-0755-dir");
        std::fs::create_dir(&tighten_dir).unwrap();
        std::fs::set_permissions(&tighten_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        ensure_secure_unix_dir_for_uid(&tighten_dir, uid).unwrap();
        let tightened = std::fs::symlink_metadata(&tighten_dir)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(tightened, 0o700);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn plugin_event_pump_stops_and_joins_on_drop() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let finished = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&finished);
        let pump = PluginEventPump::start("draki-plugin-pump-test", move |stop_rx| {
            let _ = stop_rx.recv();
            flag.store(true, Ordering::SeqCst);
        })
        .expect("spawn pump");
        drop(pump);
        assert!(finished.load(Ordering::SeqCst));
    }
}
