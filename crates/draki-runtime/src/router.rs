use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Maximum redirect hops allowed during a single guarded navigation before declaring a redirect loop.
pub const DEFAULT_MAX_REDIRECT_HOPS: usize = 8;

/// Returns `true` when `s` is already in canonical normalized pathname form, verified in one
/// zero-allocation byte scan.
pub fn is_canonical_pathname(s: &str) -> bool {
    if s == "/" {
        return true;
    }
    let bytes = s.as_bytes();
    let len = bytes.len();
    if len < 2 || bytes[0] != b'/' {
        return false;
    }
    let last = bytes[len - 1];
    if last == b'/' {
        return false;
    }
    if last.is_ascii() {
        if last.is_ascii_whitespace() || last == 0x0b {
            return false;
        }
    } else if s.ends_with(char::is_whitespace) {
        return false;
    }

    let mut seg_start = 1usize;
    let mut i = 1usize;
    while i < len {
        match bytes[i] {
            b'\t' | b'\r' | b'\n' | b'\\' => return false,
            b'%' if i + 2 < len => {
                let h1 = bytes[i + 1];
                let h2 = bytes[i + 2].to_ascii_lowercase();
                if (h1 == b'2' && (h2 == b'e' || h2 == b'f')) || (h1 == b'5' && h2 == b'c') {
                    return false;
                }
            }
            b'/' => {
                let seg = &bytes[seg_start..i];
                if seg.is_empty() || seg == b"." || seg == b".." {
                    return false;
                }
                seg_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }

    let tail = &bytes[seg_start..len];
    !tail.is_empty() && tail != b"." && tail != b".."
}

/// Borrows `raw_path` with zero allocations when it is already canonical; otherwise returns
/// the normalized owned pathname.
pub fn normalize_pathname_cow(raw_path: &str) -> Cow<'_, str> {
    if is_canonical_pathname(raw_path) {
        return Cow::Borrowed(raw_path);
    }
    let trimmed = raw_path.trim();
    if is_canonical_pathname(trimmed) {
        return Cow::Borrowed(trimmed);
    }
    Cow::Owned(normalize_pathname_trimmed(trimmed))
}

#[inline]
fn next_unstripped_byte(bytes: &[u8], mut idx: usize) -> Option<(u8, usize)> {
    while idx < bytes.len() {
        let b = bytes[idx];
        if !matches!(b, b'\t' | b'\r' | b'\n') {
            return Some((b, idx + 1));
        }
        idx += 1;
    }
    None
}

#[inline]
fn finalize_segment(out: &mut String, seg_start: usize) {
    match &out[seg_start + 1..] {
        "" | "." => out.truncate(seg_start),
        ".." => {
            out.truncate(seg_start);
            if !out.is_empty() {
                let prev_slash = out.rfind('/').unwrap_or(0);
                out.truncate(prev_slash);
            }
        }
        _ => {}
    }
}

fn normalize_pathname_trimmed(trimmed: &str) -> String {
    if trimmed.is_empty() {
        return "/".to_owned();
    }

    let bytes = trimmed.as_bytes();
    let mut out = String::with_capacity(bytes.len() + 1);
    let mut seg_start = 0usize;
    out.push('/');

    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\t' | b'\r' | b'\n' => {
                i += 1;
            }
            b'/' | b'\\' => {
                finalize_segment(&mut out, seg_start);
                seg_start = out.len();
                out.push('/');
                i += 1;
            }
            b'%' => {
                if let Some((h1, next1)) = next_unstripped_byte(bytes, i + 1)
                    && let Some((h2_raw, next2)) = next_unstripped_byte(bytes, next1)
                {
                    let h2 = h2_raw.to_ascii_lowercase();
                    if h1 == b'2' && h2 == b'e' {
                        out.push('.');
                        i = next2;
                        continue;
                    }
                    if (h1 == b'2' && h2 == b'f') || (h1 == b'5' && h2 == b'c') {
                        finalize_segment(&mut out, seg_start);
                        seg_start = out.len();
                        out.push('/');
                        i = next2;
                        continue;
                    }
                }
                out.push('%');
                i += 1;
            }
            b if b.is_ascii() => {
                out.push(b as char);
                i += 1;
            }
            _ => {
                let ch = trimmed[i..]
                    .chars()
                    .next()
                    .expect("trimmed slice starts on valid UTF-8 boundary");
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    finalize_segment(&mut out, seg_start);
    if out.is_empty() {
        out.push('/');
    }
    out
}

/// Normalizes a URL pathname by trimming outer whitespace, stripping ASCII tabs/newlines,
/// normalizing backslashes and percent-encoded structural characters (`%2e`/`%2f`/`%5c`),
/// collapsing consecutive slashes, resolving `.` and `..` segments (clamped at `/`),
/// ensuring a single leading `/`, and stripping any trailing `/` except for `"/"`.
pub fn normalize_pathname(raw_path: &str) -> String {
    if is_canonical_pathname(raw_path) {
        return raw_path.to_owned();
    }
    let trimmed = raw_path.trim();
    if is_canonical_pathname(trimmed) {
        return trimmed.to_owned();
    }
    normalize_pathname_trimmed(trimmed)
}

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

#[inline]
fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_with_filter<'a>(
    input: &'a str,
    keep_encoded: impl Fn(u8, &[u8]) -> bool,
) -> Cow<'a, str> {
    let bytes = input.as_bytes();
    if !bytes.contains(&b'%') {
        return Cow::Borrowed(input);
    }

    let mut out = String::with_capacity(bytes.len());
    let mut raw_buf: Vec<u8> = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            let first = (hi << 4) | lo;
            if keep_encoded(first, &bytes[i + 3..]) {
                out.push_str(&input[i..i + 3]);
                i += 3;
                continue;
            }
            if first.is_ascii() {
                out.push(first as char);
                i += 3;
                continue;
            }

            let run_start = i;
            raw_buf.clear();
            raw_buf.push(first);
            i += 3;

            while i + 2 < bytes.len()
                && bytes[i] == b'%'
                && let (Some(nh), Some(nl)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
            {
                let next_byte = (nh << 4) | nl;
                if keep_encoded(next_byte, &bytes[i + 3..]) {
                    break;
                }
                raw_buf.push(next_byte);
                i += 3;
            }

            let mut slice = raw_buf.as_slice();
            let mut offset = 0usize;
            while !slice.is_empty() {
                match std::str::from_utf8(slice) {
                    Ok(valid) => {
                        out.push_str(valid);
                        break;
                    }
                    Err(err) => {
                        let valid_len = err.valid_up_to();
                        if valid_len > 0 {
                            let valid = std::str::from_utf8(&slice[..valid_len])
                                .expect("valid_up_to guarantees valid UTF-8 prefix");
                            out.push_str(valid);
                        }
                        let bad_len = err.error_len().unwrap_or(slice.len() - valid_len);
                        let raw_src_start = run_start + (offset + valid_len) * 3;
                        let raw_src_end = run_start + (offset + valid_len + bad_len) * 3;
                        out.push_str(&input[raw_src_start..raw_src_end]);
                        let advance = valid_len + bad_len;
                        offset += advance;
                        slice = &slice[advance..];
                    }
                }
            }
            continue;
        }

        if bytes[i] == b'%' {
            out.push('%');
            i += 1;
            continue;
        }

        let lit_start = i;
        i += 1;
        while i < bytes.len() && bytes[i] != b'%' {
            i += 1;
        }
        out.push_str(&input[lit_start..i]);
    }

    Cow::Owned(out)
}

#[inline]
fn percent_decode_query(input: &str) -> Cow<'_, str> {
    percent_decode_with_filter(input, |_, _| false)
}

#[inline]
fn keep_pathname_byte_encoded(byte: u8, rest: &[u8]) -> bool {
    if byte <= 0x1f || byte == 0x7f || byte == b'/' || byte == b'\\' {
        return true;
    }
    if byte == b'%' && rest.len() >= 2 {
        let h1 = rest[0];
        let h2 = rest[1].to_ascii_lowercase();
        if (h1 == b'2' && (h2 == b'e' || h2 == b'f')) || (h1 == b'5' && h2 == b'c') {
            return true;
        }
    }
    false
}

fn decode_normalized_pathname(normalized: Cow<'_, str>) -> String {
    if !normalized.as_bytes().contains(&b'%') {
        return normalized.into_owned();
    }
    let decoded = match percent_decode_with_filter(&normalized, keep_pathname_byte_encoded) {
        Cow::Borrowed(_) => return normalized.into_owned(),
        Cow::Owned(s) => s,
    };
    if is_canonical_pathname(&decoded) {
        decoded
    } else {
        normalize_pathname(&decoded)
    }
}

#[inline]
fn needs_pathname_percent_encode(byte: u8) -> bool {
    byte <= 0x1f || byte == 0x7f || matches!(byte, b' ' | b'%' | b'?' | b'#' | b'\\')
}

#[inline]
fn needs_query_percent_encode(byte: u8) -> bool {
    byte <= 0x1f || byte == 0x7f || matches!(byte, b' ' | b'%' | b'&' | b'=' | b'#')
}

#[inline]
fn encoded_len_with(s: &str, pred: fn(u8) -> bool) -> usize {
    let mut len = 0usize;
    for &b in s.as_bytes() {
        len += if pred(b) { 3 } else { 1 };
    }
    len
}

fn push_percent_encoded(out: &mut String, s: &str, pred: fn(u8) -> bool) {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if pred(bytes[i]) {
            let b = bytes[i];
            out.push('%');
            out.push(HEX_UPPER[(b >> 4) as usize] as char);
            out.push(HEX_UPPER[(b & 0x0f) as usize] as char);
            i += 1;
        } else {
            let start = i;
            i += 1;
            while i < bytes.len() && !pred(bytes[i]) {
                i += 1;
            }
            out.push_str(&s[start..i]);
        }
    }
}

/// Parsed URL location consisting of a normalized pathname, sorted query map, and optional hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub pathname: String,
    pub query: BTreeMap<String, String>,
    pub hash: Option<String>,
    bare_query_keys: BTreeSet<String>,
}

impl Default for Location {
    fn default() -> Self {
        Self {
            pathname: "/".to_owned(),
            query: BTreeMap::new(),
            hash: None,
            bare_query_keys: BTreeSet::new(),
        }
    }
}

impl Location {
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        let (before_hash, hash) = match trimmed.split_once('#') {
            Some((left, right)) => (left, Some(right.to_string())),
            None => (trimmed, None),
        };
        let (raw_path, raw_query) = match before_hash.split_once('?') {
            Some((left, right)) => (left, right),
            None => (before_hash, ""),
        };
        let pathname = decode_normalized_pathname(normalize_pathname_cow(raw_path));
        let mut query = BTreeMap::new();
        let mut bare_query_keys = BTreeSet::new();
        if !raw_query.is_empty() {
            for pair in raw_query.split('&') {
                if pair.is_empty() {
                    continue;
                }
                match pair.split_once('=') {
                    Some((k, v)) => {
                        let decoded_k = percent_decode_query(k).into_owned();
                        let decoded_v = percent_decode_query(v).into_owned();
                        if !bare_query_keys.is_empty() {
                            bare_query_keys.remove(&decoded_k);
                        }
                        query.insert(decoded_k, decoded_v);
                    }
                    None => {
                        let decoded_k = percent_decode_query(pair).into_owned();
                        bare_query_keys.insert(decoded_k.clone());
                        query.insert(decoded_k, String::new());
                    }
                }
            }
        }
        Self {
            pathname,
            query,
            hash,
            bare_query_keys,
        }
    }

    fn normalized(mut self) -> Self {
        if !is_canonical_pathname(&self.pathname) {
            self.pathname = normalize_pathname(&self.pathname);
        }
        if !self.bare_query_keys.is_empty() {
            self.bare_query_keys
                .retain(|k| self.query.get(k).is_some_and(String::is_empty));
        }
        self
    }

    pub fn pathname(&self) -> &str {
        &self.pathname
    }

    pub fn query(&self, key: &str) -> Option<&str> {
        self.query.get(key).map(String::as_str)
    }

    pub fn hash(&self) -> Option<&str> {
        self.hash.as_deref()
    }

    pub fn starts_with(&self, prefix: &str) -> bool {
        let p = normalize_pathname_cow(prefix);
        if p == "/" {
            return true;
        }
        let current = normalize_pathname_cow(&self.pathname);
        current
            .strip_prefix(p.as_ref())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    #[inline]
    fn is_bare_empty_query_entry(&self, key: &str, value: &str) -> bool {
        value.is_empty() && self.bare_query_keys.contains(key)
    }

    pub fn to_url(&self) -> String {
        let path = normalize_pathname_cow(&self.pathname);
        let encoded_path_len = encoded_len_with(&path, needs_pathname_percent_encode);
        let query_len = if self.query.is_empty() {
            0
        } else {
            self.query.len()
                + self
                    .query
                    .iter()
                    .map(|(k, v)| {
                        let k_len = encoded_len_with(k, needs_query_percent_encode);
                        if self.is_bare_empty_query_entry(k, v) {
                            k_len
                        } else {
                            k_len + 1 + encoded_len_with(v, needs_query_percent_encode)
                        }
                    })
                    .sum::<usize>()
        };
        let hash_len = self.hash.as_ref().map_or(0, |h| 1 + h.len());
        if query_len == 0 && hash_len == 0 && encoded_path_len == path.len() {
            return path.into_owned();
        }

        let mut out = String::with_capacity(encoded_path_len + query_len + hash_len);
        if encoded_path_len == path.len() {
            out.push_str(&path);
        } else {
            push_percent_encoded(&mut out, &path, needs_pathname_percent_encode);
        }
        if !self.query.is_empty() {
            out.push('?');
            for (idx, (k, v)) in self.query.iter().enumerate() {
                if idx > 0 {
                    out.push('&');
                }
                push_percent_encoded(&mut out, k, needs_query_percent_encode);
                if !self.is_bare_empty_query_entry(k, v) {
                    out.push('=');
                    push_percent_encoded(&mut out, v, needs_query_percent_encode);
                }
            }
        }
        if let Some(hash) = &self.hash {
            out.push('#');
            out.push_str(hash);
        }
        out
    }
}

/// Trait implemented by compiler-generated app `Route` enums so [`Router`] stays target- and app-agnostic.
pub trait DrakiRoute: Sized {
    fn match_pathname(pathname: &str) -> Option<Self>;
    fn to_pathname(&self) -> String;
}

/// Outcome returned by a [`RouteGuard`] hook when evaluating a navigation transition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardDecision {
    Allow,
    Redirect(Location),
    Block(String),
}

/// Result of a guard-checked navigation attempt on [`Router`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationResult {
    Navigated(Location),
    Unchanged,
    Redirected {
        from: Location,
        to: Location,
        hops: usize,
    },
    Blocked {
        target: Location,
        reason: String,
    },
    RedirectLoop {
        target: Location,
        max_hops: usize,
    },
}

impl NavigationResult {
    /// Returns `true` if navigation completed (either directly or after redirect resolution).
    pub fn did_navigate(&self) -> bool {
        matches!(self, Self::Navigated(_) | Self::Redirected { .. })
    }
}

/// Intercepts route transitions for authentication, permissions, unsaved-changes checks, and redirects.
pub trait RouteGuard: Send + Sync {
    fn before_navigate(&self, _from: &Location, _to: &Location) -> GuardDecision {
        GuardDecision::Allow
    }

    fn can_deactivate(&self, _from: &Location, _to: &Location) -> GuardDecision {
        GuardDecision::Allow
    }
}

/// Navigation commands handled by the host application shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouterMessage {
    Push(Location),
    Replace(Location),
    Back,
    Forward,
    Jump(usize),
    SetLoading(bool),
    SetError(Option<String>),
    ClearError,
}

/// Maximum history entries retained by [`Router`]. Older entries are dropped from the front.
pub const MAX_ROUTER_HISTORY: usize = 512;

/// Browser-like linear history stack supporting push, replace, back, forward, guards, and boundary state.
#[derive(Clone, derive_more::Debug)]
pub struct Router {
    history: Vec<Location>,
    cursor: usize,
    #[debug("{}", guards.len())]
    guards: Vec<Arc<dyn RouteGuard>>,
    loading: bool,
    error: Option<String>,
    max_redirect_hops: usize,
}

impl Router {
    pub fn new(initial: Location) -> Self {
        Self {
            history: vec![initial.normalized()],
            cursor: 0,
            guards: Vec::new(),
            loading: false,
            error: None,
            max_redirect_hops: DEFAULT_MAX_REDIRECT_HOPS,
        }
    }

    pub fn with_max_redirect_hops(mut self, max_hops: usize) -> Self {
        self.max_redirect_hops = max_hops;
        self
    }

    pub fn add_guard(&mut self, guard: Arc<dyn RouteGuard>) {
        self.guards.push(guard);
    }

    pub fn guard_count(&self) -> usize {
        self.guards.len()
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn set_error(&mut self, error: Option<String>) {
        self.error = error;
    }

    pub fn clear_error(&mut self) {
        self.error = None;
    }

    pub fn current(&self) -> &Location {
        &self.history[self.cursor]
    }

    pub fn current_route<R: DrakiRoute>(&self) -> Option<R> {
        R::match_pathname(self.pathname())
    }

    pub fn pathname(&self) -> &str {
        self.current().pathname()
    }

    pub fn query(&self, key: &str) -> Option<&str> {
        self.current().query(key)
    }

    pub fn hash(&self) -> Option<&str> {
        self.current().hash()
    }

    pub fn starts_with(&self, prefix: &str) -> bool {
        self.current().starts_with(prefix)
    }

    pub fn depth(&self) -> usize {
        self.cursor + 1
    }

    pub fn history(&self) -> &[Location] {
        &self.history
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.history.len()
    }

    pub fn push(&mut self, location: Location) -> bool {
        let location = location.normalized();
        if self.current() == &location {
            return false;
        }
        self.history.truncate(self.cursor + 1);
        self.history.push(location);
        self.cursor += 1;
        self.trim_history();
        self.loading = false;
        self.error = None;
        true
    }

    fn trim_history(&mut self) {
        if self.history.len() <= MAX_ROUTER_HISTORY {
            return;
        }
        let overflow = self.history.len() - MAX_ROUTER_HISTORY;
        self.history.drain(0..overflow);
        self.cursor = self.cursor.saturating_sub(overflow);
    }

    pub fn replace(&mut self, location: Location) -> bool {
        let location = location.normalized();
        if self.current() == &location {
            return false;
        }
        self.history[self.cursor] = location;
        self.loading = false;
        self.error = None;
        true
    }

    fn evaluate_guards(&self, initial_target: Location) -> NavigationResult {
        self.evaluate_guards_from(initial_target, false)
    }

    fn evaluate_guards_from(
        &self,
        initial_target: Location,
        allow_identical: bool,
    ) -> NavigationResult {
        let initial_target = initial_target.normalized();
        if !allow_identical && self.current() == &initial_target {
            return NavigationResult::Unchanged;
        }
        if self.guards.is_empty() {
            return NavigationResult::Navigated(initial_target);
        }

        let from = self.current();
        let mut target = initial_target.clone();
        let mut hops: usize = 0;

        'resolve: loop {
            for phase_is_deactivate in [true, false] {
                for guard in &self.guards {
                    let decision = if phase_is_deactivate {
                        guard.can_deactivate(from, &target)
                    } else {
                        guard.before_navigate(from, &target)
                    };
                    match decision {
                        GuardDecision::Allow => {}
                        GuardDecision::Block(reason) => {
                            return NavigationResult::Blocked { target, reason };
                        }
                        GuardDecision::Redirect(next) => {
                            let next = next.normalized();
                            hops += 1;
                            if hops > self.max_redirect_hops {
                                return NavigationResult::RedirectLoop {
                                    target: next,
                                    max_hops: self.max_redirect_hops,
                                };
                            }
                            target = next;
                            continue 'resolve;
                        }
                    }
                }
            }
            break;
        }

        if hops > 0 {
            NavigationResult::Redirected {
                from: initial_target,
                to: target,
                hops,
            }
        } else if !allow_identical && from == &target {
            NavigationResult::Unchanged
        } else {
            NavigationResult::Navigated(target)
        }
    }

    pub fn navigate_checked(&mut self, location: Location) -> NavigationResult {
        let result = self.evaluate_guards(location);
        match &result {
            NavigationResult::Navigated(dest) => {
                let _ = self.push(dest.clone());
            }
            NavigationResult::Redirected { to, .. } => {
                let _ = self.push(to.clone());
                self.loading = false;
                self.error = None;
            }
            NavigationResult::Unchanged
            | NavigationResult::Blocked { .. }
            | NavigationResult::RedirectLoop { .. } => {}
        }
        result
    }

    pub fn replace_checked(&mut self, location: Location) -> NavigationResult {
        let result = self.evaluate_guards(location);
        match &result {
            NavigationResult::Navigated(dest) => {
                let _ = self.replace(dest.clone());
            }
            NavigationResult::Redirected { to, .. } => {
                let _ = self.replace(to.clone());
                self.loading = false;
                self.error = None;
            }
            NavigationResult::Unchanged
            | NavigationResult::Blocked { .. }
            | NavigationResult::RedirectLoop { .. } => {}
        }
        result
    }

    fn move_cursor_checked(&mut self, target_index: usize) -> NavigationResult {
        let target = self.history[target_index].clone();
        // Identical locations at a different history index are still a cursor move when guards allow.
        let result = self.evaluate_guards_from(target, true);
        match &result {
            NavigationResult::Navigated(_) => {
                self.cursor = target_index;
                self.loading = false;
                self.error = None;
            }
            NavigationResult::Redirected { to, .. } => {
                let _ = self.push(to.clone());
                self.loading = false;
                self.error = None;
            }
            NavigationResult::Unchanged
            | NavigationResult::Blocked { .. }
            | NavigationResult::RedirectLoop { .. } => {}
        }
        result
    }

    pub fn back_checked(&mut self) -> NavigationResult {
        if self.cursor == 0 {
            return NavigationResult::Unchanged;
        }
        self.move_cursor_checked(self.cursor - 1)
    }

    pub fn forward_checked(&mut self) -> NavigationResult {
        if self.cursor + 1 >= self.history.len() {
            return NavigationResult::Unchanged;
        }
        self.move_cursor_checked(self.cursor + 1)
    }

    pub fn jump_to_checked(&mut self, index: usize) -> NavigationResult {
        if index >= self.history.len() || index == self.cursor {
            return NavigationResult::Unchanged;
        }
        self.move_cursor_checked(index)
    }

    pub fn back(&mut self) -> bool {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.loading = false;
            self.error = None;
            true
        } else {
            false
        }
    }

    pub fn forward(&mut self) -> bool {
        if self.cursor + 1 < self.history.len() {
            self.cursor += 1;
            self.loading = false;
            self.error = None;
            true
        } else {
            false
        }
    }

    pub fn jump_to(&mut self, index: usize) -> bool {
        if index < self.history.len() && index != self.cursor {
            self.cursor = index;
            self.loading = false;
            self.error = None;
            true
        } else {
            false
        }
    }
}

/// Unified event envelope emitted by routed pages and parallel slots.
#[derive(Debug, Clone)]
pub enum RouteEvent<M> {
    Local(M),
    Router(RouterMessage),
    Theme(crate::ThemeMessage),
    Noop,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    enum SampleRoute {
        Home,
        Settings(String),
    }

    impl DrakiRoute for SampleRoute {
        fn match_pathname(pathname: &str) -> Option<Self> {
            let trimmed = pathname.trim_matches('/');
            if trimmed.is_empty() {
                return Some(Self::Home);
            }
            let parts: Vec<&str> = trimmed.split('/').collect();
            if parts.len() == 2 && parts[0] == "settings" {
                return Some(Self::Settings(parts[1].to_string()));
            }
            None
        }

        fn to_pathname(&self) -> String {
            match self {
                Self::Home => "/".to_string(),
                Self::Settings(section) => format!("/settings/{section}"),
            }
        }
    }

    #[test]
    fn location_parses_query_hash_and_roundtrips() {
        let loc = Location::parse(" /settings/general/?b=2&a=1&flag#top ");
        assert_eq!(loc.pathname(), "/settings/general");
        assert_eq!(loc.query("a"), Some("1"));
        assert_eq!(loc.query("b"), Some("2"));
        assert_eq!(loc.query("flag"), Some(""));
        assert_eq!(loc.hash(), Some("top"));
        assert!(loc.starts_with("/"));
        assert!(loc.starts_with("/settings"));
        assert!(!loc.starts_with("/set"));
        assert_eq!(loc.to_url(), "/settings/general?a=1&b=2&flag#top");

        assert_eq!(Location::parse("/").pathname(), "/");
        assert_eq!(Location::parse("").pathname(), "/");
        assert_eq!(Location::parse("///?").pathname(), "/");
        let query_only = Location::parse("?k=a=b#sec");
        assert_eq!(query_only.pathname(), "/");
        assert_eq!(query_only.query("k"), Some("a=b"));
        assert_eq!(query_only.hash(), Some("sec"));
    }

    #[test]
    fn router_history_stack_truncation_and_generic_route_matching() {
        let mut router = Router::new(Location::parse("/"));
        assert_eq!(router.depth(), 1);
        assert!(!router.can_go_back());
        assert!(!router.can_go_forward());
        assert!(!router.back());
        assert_eq!(
            router.current_route::<SampleRoute>(),
            Some(SampleRoute::Home)
        );

        // Pushing or replacing with the same location is a no-op.
        assert!(!router.push(Location::parse("/")));
        assert!(!router.replace(Location::parse("/")));
        assert!(router.push(Location::parse("/settings/profile?tab=bio")));
        assert_eq!(router.depth(), 2);
        assert!(router.can_go_back());
        assert_eq!(
            router.current_route::<SampleRoute>(),
            Some(SampleRoute::Settings("profile".to_string()))
        );
        assert_eq!(router.query("tab"), Some("bio"));

        // Replace keeps depth and updates current entry.
        assert!(router.replace(Location::parse("/settings/security")));
        assert_eq!(router.depth(), 2);
        assert_eq!(router.pathname(), "/settings/security");

        // Back / forward navigation.
        assert!(router.back());
        assert_eq!(router.pathname(), "/");
        assert!(router.can_go_forward());
        assert!(router.forward());
        assert_eq!(router.pathname(), "/settings/security");
        assert!(!router.forward());

        // Pushing after back truncates forward history; unknown path yields None.
        assert!(router.back());
        assert!(router.can_go_forward());
        assert!(router.push(Location::parse("/unknown")));
        assert!(!router.can_go_forward());
        assert_eq!(router.depth(), 2);
        assert_eq!(router.current_route::<SampleRoute>(), None);
    }

    #[test]
    fn jump_to_duplicate_non_adjacent_history_moves_cursor_and_history_is_capped() {
        let mut router = Router::new(Location::parse("/a"));
        assert!(router.push(Location::parse("/b")));
        assert!(router.push(Location::parse("/a")));
        assert_eq!(router.cursor(), 2);
        assert!(router.back());
        assert_eq!(router.cursor(), 1);
        assert_eq!(
            router.jump_to_checked(2),
            NavigationResult::Navigated(Location::parse("/a"))
        );
        assert_eq!(router.cursor(), 2);
        assert_eq!(router.pathname(), "/a");

        // Same location as current but a different non-adjacent index still moves the cursor.
        assert!(router.push(Location::parse("/c")));
        assert_eq!(router.cursor(), 3);
        assert_eq!(
            router.jump_to_checked(0),
            NavigationResult::Navigated(Location::parse("/a"))
        );
        assert_eq!(router.cursor(), 0);
        assert_eq!(
            router.jump_to_checked(2),
            NavigationResult::Navigated(Location::parse("/a"))
        );
        assert_eq!(router.cursor(), 2);

        let mut capped = Router::new(Location::parse("/start"));
        for idx in 0..(MAX_ROUTER_HISTORY + 10) {
            assert!(capped.push(Location::parse(&format!("/p/{idx}"))));
        }
        assert_eq!(capped.history().len(), MAX_ROUTER_HISTORY);
        assert_eq!(capped.cursor(), MAX_ROUTER_HISTORY - 1);
        assert_eq!(capped.pathname(), &format!("/p/{}", MAX_ROUTER_HISTORY + 9));
        assert_ne!(capped.history()[0].pathname(), "/start");
    }

    #[test]
    fn router_history_cursor_and_jump_to() {
        let mut router = Router::new(Location::parse("/"));
        assert_eq!(router.cursor(), 0);
        assert_eq!(router.history().len(), 1);
        assert_eq!(router.history()[0].pathname(), "/");

        assert!(router.push(Location::parse("/settings/profile")));
        assert!(router.push(Location::parse("/settings/billing?plan=pro")));
        assert_eq!(router.cursor(), 2);
        assert_eq!(router.history().len(), 3);

        // Jumping to the current index or out-of-bounds returns false.
        assert!(!router.jump_to(2));
        assert!(!router.jump_to(3));
        assert!(!router.jump_to(99));
        assert_eq!(router.cursor(), 2);

        // Valid backward and forward time-travel jumps.
        assert!(router.jump_to(0));
        assert_eq!(router.cursor(), 0);
        assert_eq!(router.pathname(), "/");
        assert!(!router.can_go_back());
        assert!(router.can_go_forward());

        assert!(router.jump_to(2));
        assert_eq!(router.cursor(), 2);
        assert_eq!(router.pathname(), "/settings/billing");
        assert_eq!(router.query("plan"), Some("pro"));
        assert!(router.can_go_back());
        assert!(!router.can_go_forward());

        // Valid jump_to clears route error; out-of-bounds/no-op jump preserves it.
        router.set_error(Some("stale error".to_string()));
        assert!(!router.jump_to(99));
        assert_eq!(router.error(), Some("stale error"));
        assert!(!router.jump_to(2));
        assert_eq!(router.error(), Some("stale error"));
        assert!(router.jump_to(1));
        assert_eq!(router.error(), None);
    }

    struct AuthGuard {
        authenticated: bool,
    }

    impl RouteGuard for AuthGuard {
        fn before_navigate(&self, _from: &Location, to: &Location) -> GuardDecision {
            if !self.authenticated && to.starts_with("/admin") {
                GuardDecision::Redirect(Location::parse("/login?next=admin"))
            } else if to.pathname() == "/forbidden" {
                GuardDecision::Block("insufficient permissions".to_string())
            } else {
                GuardDecision::Allow
            }
        }
    }

    struct UnsavedFormGuard {
        dirty: bool,
    }

    impl RouteGuard for UnsavedFormGuard {
        fn can_deactivate(&self, from: &Location, _to: &Location) -> GuardDecision {
            if self.dirty && from.pathname() == "/editor" {
                GuardDecision::Block("unsaved changes".to_string())
            } else {
                GuardDecision::Allow
            }
        }
    }

    struct DeactivateRedirectGuard;

    impl RouteGuard for DeactivateRedirectGuard {
        fn can_deactivate(&self, from: &Location, to: &Location) -> GuardDecision {
            if from.pathname() == "/draft" && to.pathname() != "/confirm-exit" {
                GuardDecision::Redirect(Location::parse("/confirm-exit"))
            } else {
                GuardDecision::Allow
            }
        }
    }

    struct CountingBlockGuard(std::sync::atomic::AtomicUsize);

    impl RouteGuard for CountingBlockGuard {
        fn before_navigate(&self, _from: &Location, _to: &Location) -> GuardDecision {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            GuardDecision::Block("must not run".to_string())
        }
    }

    struct ChainRedirectGuard;

    impl RouteGuard for ChainRedirectGuard {
        fn before_navigate(&self, _from: &Location, to: &Location) -> GuardDecision {
            match to.pathname() {
                "/legacy" => GuardDecision::Redirect(Location::parse("/v1")),
                "/v1" => GuardDecision::Redirect(Location::parse("/v2")),
                "/loop-a" => GuardDecision::Redirect(Location::parse("/loop-b")),
                "/loop-b" => GuardDecision::Redirect(Location::parse("/loop-a")),
                _ => GuardDecision::Allow,
            }
        }
    }

    #[test]
    fn route_guards_handle_redirect_block_can_deactivate_and_loop_protection() {
        // Proves unchanged navigation truly skips guards.
        let calls = Arc::new(CountingBlockGuard(std::sync::atomic::AtomicUsize::new(0)));
        let mut noop_router = Router::new(Location::parse("/"));
        noop_router.add_guard(calls.clone());
        assert_eq!(
            noop_router.navigate_checked(Location::parse("/")),
            NavigationResult::Unchanged
        );
        assert_eq!(calls.0.load(std::sync::atomic::Ordering::SeqCst), 0);

        let mut router = Router::new(Location::parse("/"));
        router.add_guard(Arc::new(AuthGuard {
            authenticated: false,
        }));
        router.add_guard(Arc::new(ChainRedirectGuard));
        assert_eq!(router.guard_count(), 2);

        // Allowed navigation succeeds and updates history.
        let ok = router.navigate_checked(Location::parse("/docs"));
        assert_eq!(ok, NavigationResult::Navigated(Location::parse("/docs")));
        assert!(ok.did_navigate());
        assert_eq!(router.pathname(), "/docs");
        assert_eq!(router.depth(), 2);

        // Single-hop redirect from /admin/users -> /login?next=admin.
        let redirected = router.navigate_checked(Location::parse("/admin/users"));
        assert_eq!(
            redirected,
            NavigationResult::Redirected {
                from: Location::parse("/admin/users"),
                to: Location::parse("/login?next=admin"),
                hops: 1,
            }
        );
        assert!(redirected.did_navigate());
        assert_eq!(router.pathname(), "/login");
        assert_eq!(router.query("next"), Some("admin"));
        assert_eq!(router.depth(), 3);

        // Redirect landing on current location deduplicates history while still reporting Redirected.
        router.set_error(Some("stale".to_string()));
        let same_dest = router.navigate_checked(Location::parse("/admin/again"));
        assert_eq!(
            same_dest,
            NavigationResult::Redirected {
                from: Location::parse("/admin/again"),
                to: Location::parse("/login?next=admin"),
                hops: 1,
            }
        );
        assert_eq!(router.depth(), 3);
        assert_eq!(router.error(), None);

        // Multi-hop redirect via replace_checked keeps depth unchanged and clears error.
        router.set_error(Some("old".to_string()));
        let multi = router.replace_checked(Location::parse("/legacy"));
        assert_eq!(
            multi,
            NavigationResult::Redirected {
                from: Location::parse("/legacy"),
                to: Location::parse("/v2"),
                hops: 2,
            }
        );
        assert_eq!(router.pathname(), "/v2");
        assert_eq!(router.depth(), 3);
        assert_eq!(router.error(), None);

        // Blocked navigation leaves history untouched.
        let blocked = router.navigate_checked(Location::parse("/forbidden"));
        assert_eq!(
            blocked,
            NavigationResult::Blocked {
                target: Location::parse("/forbidden"),
                reason: "insufficient permissions".to_string(),
            }
        );
        assert!(!blocked.did_navigate());
        assert_eq!(router.pathname(), "/v2");
        assert_eq!(router.depth(), 3);

        // Infinite redirect loop is bounded by max_redirect_hops.
        let looped = router.navigate_checked(Location::parse("/loop-a"));
        assert_eq!(
            looped,
            NavigationResult::RedirectLoop {
                target: Location::parse("/loop-b"),
                max_hops: DEFAULT_MAX_REDIRECT_HOPS,
            }
        );
        assert!(!looped.did_navigate());
        assert_eq!(router.pathname(), "/v2");
        assert_eq!(router.depth(), 3);

        // Exact max_redirect_hops boundary: 2 hops succeeds at limit 2, loops at limit 1 and 0.
        let mut exact_limit = Router::new(Location::parse("/")).with_max_redirect_hops(2);
        exact_limit.add_guard(Arc::new(ChainRedirectGuard));
        assert_eq!(
            exact_limit.navigate_checked(Location::parse("/legacy")),
            NavigationResult::Redirected {
                from: Location::parse("/legacy"),
                to: Location::parse("/v2"),
                hops: 2,
            }
        );

        let mut tight_limit = Router::new(Location::parse("/")).with_max_redirect_hops(1);
        tight_limit.add_guard(Arc::new(ChainRedirectGuard));
        assert_eq!(
            tight_limit.navigate_checked(Location::parse("/legacy")),
            NavigationResult::RedirectLoop {
                target: Location::parse("/v2"),
                max_hops: 1,
            }
        );

        let mut zero_limit = Router::new(Location::parse("/")).with_max_redirect_hops(0);
        zero_limit.add_guard(Arc::new(ChainRedirectGuard));
        assert_eq!(
            zero_limit.navigate_checked(Location::parse("/legacy")),
            NavigationResult::RedirectLoop {
                target: Location::parse("/v1"),
                max_hops: 0,
            }
        );

        // can_deactivate prevents leaving /editor when form is dirty.
        let mut editor_router = Router::new(Location::parse("/editor"));
        editor_router.add_guard(Arc::new(UnsavedFormGuard { dirty: true }));
        let cant_leave = editor_router.navigate_checked(Location::parse("/home"));
        assert_eq!(
            cant_leave,
            NavigationResult::Blocked {
                target: Location::parse("/home"),
                reason: "unsaved changes".to_string(),
            }
        );
        assert_eq!(editor_router.pathname(), "/editor");

        // can_deactivate can redirect to a confirmation route.
        let mut draft_router = Router::new(Location::parse("/draft"));
        draft_router.add_guard(Arc::new(DeactivateRedirectGuard));
        assert_eq!(
            draft_router.navigate_checked(Location::parse("/home")),
            NavigationResult::Redirected {
                from: Location::parse("/home"),
                to: Location::parse("/confirm-exit"),
                hops: 1,
            }
        );
        assert_eq!(draft_router.pathname(), "/confirm-exit");

        // before_navigate redirect must re-evaluate can_deactivate against the redirected target.
        struct OnlyLeaveEditorToSaveDraft;
        impl RouteGuard for OnlyLeaveEditorToSaveDraft {
            fn can_deactivate(&self, from: &Location, to: &Location) -> GuardDecision {
                if from.pathname() == "/editor" && to.pathname() != "/save-draft" {
                    GuardDecision::Block("must save draft first".to_string())
                } else {
                    GuardDecision::Allow
                }
            }
        }
        struct RedirectSaveDraftToLogin;
        impl RouteGuard for RedirectSaveDraftToLogin {
            fn before_navigate(&self, _from: &Location, to: &Location) -> GuardDecision {
                if to.pathname() == "/save-draft" {
                    GuardDecision::Redirect(Location::parse("/login"))
                } else {
                    GuardDecision::Allow
                }
            }
        }
        let mut cross_phase = Router::new(Location::parse("/editor"));
        cross_phase.add_guard(Arc::new(OnlyLeaveEditorToSaveDraft));
        cross_phase.add_guard(Arc::new(RedirectSaveDraftToLogin));
        assert_eq!(
            cross_phase.navigate_checked(Location::parse("/save-draft")),
            NavigationResult::Blocked {
                target: Location::parse("/login"),
                reason: "must save draft first".to_string(),
            }
        );
        assert_eq!(cross_phase.pathname(), "/editor");

        // back_checked, forward_checked, and jump_to_checked enforce both can_deactivate and before_navigate.
        let mut hist_router = Router::new(Location::parse("/admin/panel"));
        assert!(hist_router.push(Location::parse("/home")));
        assert!(hist_router.push(Location::parse("/editor")));
        hist_router.add_guard(Arc::new(UnsavedFormGuard { dirty: true }));
        assert_eq!(
            hist_router.back_checked(),
            NavigationResult::Blocked {
                target: Location::parse("/home"),
                reason: "unsaved changes".to_string(),
            }
        );
        assert_eq!(hist_router.pathname(), "/editor");
        assert_eq!(
            hist_router.jump_to_checked(0),
            NavigationResult::Blocked {
                target: Location::parse("/admin/panel"),
                reason: "unsaved changes".to_string(),
            }
        );
        assert_eq!(hist_router.cursor(), 2);

        let mut auth_hist = Router::new(Location::parse("/admin/panel"));
        assert!(auth_hist.push(Location::parse("/home")));
        auth_hist.add_guard(Arc::new(AuthGuard {
            authenticated: false,
        }));
        assert_eq!(
            auth_hist.back_checked(),
            NavigationResult::Redirected {
                from: Location::parse("/admin/panel"),
                to: Location::parse("/login?next=admin"),
                hops: 1,
            }
        );
        assert_eq!(auth_hist.pathname(), "/login");
        assert_eq!(auth_hist.forward_checked(), NavigationResult::Unchanged);
        assert_eq!(auth_hist.jump_to_checked(99), NavigationResult::Unchanged);
    }

    #[test]
    fn router_boundary_loading_and_error_state_clear_on_navigation() {
        let mut router = Router::new(Location::parse("/"));
        router.set_loading(true);
        router.set_error(Some("network timeout".to_string()));

        // Blocked, unchanged, and redirect-loop navigations preserve existing loading & error state.
        router.add_guard(Arc::new(AuthGuard {
            authenticated: false,
        }));
        router.add_guard(Arc::new(ChainRedirectGuard));
        assert!(
            !router
                .navigate_checked(Location::parse("/forbidden"))
                .did_navigate()
        );
        assert!(router.is_loading());
        assert_eq!(router.error(), Some("network timeout"));
        assert!(
            !router
                .navigate_checked(Location::parse("/loop-a"))
                .did_navigate()
        );
        assert_eq!(router.error(), Some("network timeout"));
        assert!(!router.push(Location::parse("/")));
        assert_eq!(router.error(), Some("network timeout"));

        // Successful navigation clears both loading and error cleanly.
        assert!(
            router
                .navigate_checked(Location::parse("/docs"))
                .did_navigate()
        );
        assert!(!router.is_loading());
        assert_eq!(router.error(), None);

        // replace, back_checked, and forward_checked clear loading and error on success.
        router.set_loading(true);
        router.set_error(Some("replace err".to_string()));
        assert!(router.replace(Location::parse("/docs?tab=api")));
        assert!(!router.is_loading());
        assert_eq!(router.error(), None);

        router.set_loading(true);
        router.set_error(Some("back err".to_string()));
        assert!(router.back_checked().did_navigate());
        assert!(!router.is_loading());
        assert_eq!(router.error(), None);

        router.set_loading(true);
        router.set_error(Some("forward err".to_string()));
        assert!(router.forward_checked().did_navigate());
        assert!(!router.is_loading());
        assert_eq!(router.error(), None);

        // Explicit clear_error works without navigation.
        router.set_error(Some("render failed".to_string()));
        router.clear_error();
        assert_eq!(router.error(), None);

        let debug_str = format!("{router:?}");
        assert!(debug_str.contains("Router"));
        assert!(debug_str.contains("guards: 2"));
    }

    #[test]
    fn canonical_path_normalization_prevents_traversal_and_guard_bypass() {
        // Direct normalize_pathname and Location::parse cases.
        assert_eq!(normalize_pathname(""), "/");
        assert_eq!(normalize_pathname("/"), "/");
        assert_eq!(normalize_pathname("///"), "/");
        assert_eq!(normalize_pathname("///admin//users"), "/admin/users");
        assert_eq!(normalize_pathname("admin/users"), "/admin/users");
        assert_eq!(normalize_pathname("/admin/users/"), "/admin/users");
        assert_eq!(normalize_pathname("/public/../admin"), "/admin");
        assert_eq!(normalize_pathname("/docs/../../etc/passwd"), "/etc/passwd");
        assert_eq!(normalize_pathname("/a/./b/../c"), "/a/c");
        assert_eq!(normalize_pathname("/../../"), "/");
        assert_eq!(normalize_pathname("."), "/");
        assert_eq!(normalize_pathname(".."), "/");
        assert_eq!(normalize_pathname("/admin/."), "/admin");
        assert_eq!(normalize_pathname("/admin/.."), "/");
        assert_eq!(normalize_pathname("/admin/foo..bar"), "/admin/foo..bar");
        assert_eq!(normalize_pathname("/admin/.hidden"), "/admin/.hidden");

        // Encoded traversal, backslashes, surrounding whitespace, and ASCII tabs/newlines.
        assert_eq!(normalize_pathname("/public/%2e%2e/admin"), "/admin");
        assert_eq!(normalize_pathname("/public/.%2E/admin"), "/admin");
        assert_eq!(normalize_pathname("/admin%2fusers"), "/admin/users");
        assert_eq!(normalize_pathname("/public%2F..%2Fadmin"), "/admin");
        assert_eq!(normalize_pathname("/public%5c..%5Cadmin"), "/admin");
        assert_eq!(
            normalize_pathname("\\public\\..\\admin\\users"),
            "/admin/users"
        );
        assert_eq!(normalize_pathname("  /admin/users  "), "/admin/users");
        assert_eq!(normalize_pathname("/pub\tlic/..\r\n/admin"), "/admin");
        assert_eq!(normalize_pathname("/public/%2\te%2e/admin"), "/admin");
        assert_eq!(normalize_pathname("   \t\r\n  "), "/");
        assert_eq!(
            normalize_pathname("/café/100%20ok/%2e%2e/用户"),
            "/café/用户"
        );
        assert_eq!(normalize_pathname("/100%"), "/100%");
        assert_eq!(normalize_pathname("/100%2"), "/100%2");

        // Query and hash are split before pathname normalization and preserved verbatim.
        let traversed = Location::parse(" /public/../admin//users/?next=/a/../b&raw=..#frag/../1 ");
        assert_eq!(traversed.pathname(), "/admin/users");
        assert_eq!(traversed.query("next"), Some("/a/../b"));
        assert_eq!(traversed.query("raw"), Some(".."));
        assert_eq!(traversed.hash(), Some("frag/../1"));
        let spaced_query = Location::parse("/admin ?tab=1");
        assert_eq!(spaced_query.pathname(), "/admin");
        assert_eq!(spaced_query.query("tab"), Some("1"));
        assert_eq!(
            Location::parse("#only-hash"),
            Location {
                pathname: "/".to_string(),
                query: BTreeMap::new(),
                hash: Some("only-hash".to_string()),
                ..Location::default()
            }
        );

        // starts_with normalizes prefixes and respects segment boundaries.
        let admin_users = Location::parse("///admin//users/");
        assert!(admin_users.starts_with("/admin"));
        assert!(admin_users.starts_with("admin"));
        assert!(admin_users.starts_with("///admin/"));
        assert!(admin_users.starts_with("/public/../admin"));
        assert!(admin_users.starts_with("/public/%2e%2e/admin"));
        assert!(admin_users.starts_with("\\admin\\"));
        assert!(admin_users.starts_with("/admin/users"));
        assert!(admin_users.starts_with("/"));
        assert!(admin_users.starts_with(""));
        assert!(admin_users.starts_with("///"));
        assert!(!admin_users.starts_with("/admin/user"));

        let administrator = Location::parse("/administrator");
        assert!(!administrator.starts_with("/admin"));
        assert!(!administrator.starts_with("admin"));
        assert!(!administrator.starts_with("///admin/"));
        assert!(administrator.starts_with("/administrator"));

        // Raw struct-literal Locations normalize in starts_with, to_url, Router::new/push/replace.
        let raw_literal = Location {
            pathname: " /public/%2e%2e\\admin//panel\n ".to_string(),
            query: BTreeMap::from([("tab".to_string(), "1".to_string())]),
            hash: Some("top".to_string()),
            ..Location::default()
        };
        assert!(raw_literal.starts_with("/admin"));
        assert!(raw_literal.starts_with("admin"));
        assert_eq!(raw_literal.to_url(), "/admin/panel?tab=1#top");

        let mut raw_router = Router::new(Location {
            pathname: "///public/../home//".to_string(),
            query: BTreeMap::new(),
            hash: None,
            ..Location::default()
        });
        assert_eq!(raw_router.pathname(), "/home");
        assert!(raw_router.push(Location {
            pathname: "\\public\\..\\admin%2fusers".to_string(),
            query: BTreeMap::new(),
            hash: None,
            ..Location::default()
        }));
        assert_eq!(raw_router.pathname(), "/admin/users");
        assert!(!raw_router.push(Location::parse("/public/../admin/users/")));
        assert!(raw_router.replace(Location {
            pathname: "a/./b/%2e%2e/c".to_string(),
            query: BTreeMap::new(),
            hash: None,
            ..Location::default()
        }));
        assert_eq!(raw_router.pathname(), "/a/c");

        // GuardDecision::Redirect returning a raw unnormalized Location is also normalized.
        struct UnnormalizedRedirectGuard;
        impl RouteGuard for UnnormalizedRedirectGuard {
            fn before_navigate(&self, _from: &Location, to: &Location) -> GuardDecision {
                if to.pathname() == "/old" {
                    GuardDecision::Redirect(Location {
                        pathname: " /legacy/%2e%2e\\login// ".to_string(),
                        query: BTreeMap::new(),
                        hash: None,
                        ..Location::default()
                    })
                } else {
                    GuardDecision::Allow
                }
            }
        }
        let mut redirect_router = Router::new(Location::parse("/"));
        redirect_router.add_guard(Arc::new(UnnormalizedRedirectGuard));
        assert_eq!(
            redirect_router.navigate_checked(Location {
                pathname: "///public/../old".to_string(),
                query: BTreeMap::new(),
                hash: None,
                ..Location::default()
            }),
            NavigationResult::Redirected {
                from: Location::parse("/old"),
                to: Location::parse("/login"),
                hops: 1,
            }
        );
        assert_eq!(redirect_router.pathname(), "/login");

        // RouteGuard cannot be bypassed with slashes, missing `/`, `..`, `%2e%2e`, `%2f`, `%5c`, `\`, spaces, or tabs/newlines.
        let bypass_cases: Vec<(Location, &str)> = vec![
            (Location::parse("///admin/users"), "/admin/users"),
            (Location::parse("admin/users"), "/admin/users"),
            (Location::parse("/public/../admin"), "/admin"),
            (Location::parse("/docs/../../admin/panel"), "/admin/panel"),
            (Location::parse("/a/./b/../../admin"), "/admin"),
            (Location::parse("/public/%2e%2e/admin"), "/admin"),
            (Location::parse("/public/.%2E/admin"), "/admin"),
            (Location::parse("/admin%2fusers"), "/admin/users"),
            (Location::parse("/public%5c..%5Cadmin"), "/admin"),
            (Location::parse("\\public\\..\\admin"), "/admin"),
            (Location::parse("/admin ?tab=1"), "/admin"),
            (Location::parse("/pub\tlic/..\n/admin"), "/admin"),
            (
                Location {
                    pathname: "///public/%2e%2e\\admin/secret".to_string(),
                    query: BTreeMap::new(),
                    hash: None,
                    ..Location::default()
                },
                "/admin/secret",
            ),
        ];

        for (bypass_attempt, expected_pathname) in bypass_cases {
            let mut guarded = Router::new(Location::parse("/"));
            guarded.add_guard(Arc::new(AuthGuard {
                authenticated: false,
            }));
            let expected_from = Location {
                pathname: expected_pathname.to_string(),
                query: bypass_attempt.query.clone(),
                hash: bypass_attempt.hash.clone(),
                bare_query_keys: bypass_attempt.bare_query_keys.clone(),
            };
            let res = guarded.navigate_checked(bypass_attempt);
            assert_eq!(
                res,
                NavigationResult::Redirected {
                    from: expected_from,
                    to: Location::parse("/login?next=admin"),
                    hops: 1,
                }
            );
            assert_eq!(guarded.pathname(), "/login");
        }

        // `/administrator` is NOT under `/admin` and remains allowed.
        let mut allowed_router = Router::new(Location::parse("/"));
        allowed_router.add_guard(Arc::new(AuthGuard {
            authenticated: false,
        }));
        let allowed =
            allowed_router.navigate_checked(Location::parse("///public/%2e%2e/administrator"));
        assert_eq!(
            allowed,
            NavigationResult::Navigated(Location::parse("/administrator"))
        );
        assert_eq!(allowed_router.pathname(), "/administrator");
    }

    #[test]
    fn location_percent_decodes_encodes_and_preserves_empty_query_values_across_roundtrips() {
        // 1. Dynamic path segments & UTF-8 percent-decoding + DrakiRoute extraction.
        let decoded_route = Location::parse(
            "/settings/My%20Profile%20%26%20%E7%94%A8%E6%88%B7%231%3Fv%252?q=hello%20world#sec",
        );
        assert_eq!(
            decoded_route.pathname(),
            "/settings/My Profile & 用户#1?v%2"
        );
        assert!(is_canonical_pathname(decoded_route.pathname()));
        assert_eq!(decoded_route.query("q"), Some("hello world"));
        assert_eq!(decoded_route.hash(), Some("sec"));

        let mut router = Router::new(decoded_route.clone());
        assert_eq!(
            router.current_route::<SampleRoute>(),
            Some(SampleRoute::Settings("My Profile & 用户#1?v%2".to_string()))
        );
        let serialized = router.current().to_url();
        assert_eq!(
            serialized,
            "/settings/My%20Profile%20&%20用户%231%3Fv%252?q=hello%20world#sec"
        );
        assert_eq!(Location::parse(&serialized), decoded_route);

        // Encoded vs direct UTF-8 path segments normalize to the exact same Location.
        assert_eq!(
            Location::parse("/settings/%E7%94%A8%E6%88%B7"),
            Location::parse("/settings/用户")
        );

        // 2. Query keys/values containing `&`, `=`, `#`, `%`, spaces, and UTF-8 roundtrip losslessly.
        let complex_url = "/settings/general?empty=&expr=a%26b%3Dc%23d%20100%25&flag&k%20%26%3D%23%251=val%20%E2%9C%93#anchor";
        let complex = Location::parse(complex_url);
        assert_eq!(complex.query("empty"), Some(""));
        assert_eq!(complex.query("flag"), Some(""));
        assert_eq!(complex.query("expr"), Some("a&b=c#d 100%"));
        assert_eq!(complex.query("k &=#%1"), Some("val ✓"));
        assert_eq!(complex.hash(), Some("anchor"));
        assert_eq!(
            complex.to_url(),
            "/settings/general?empty=&expr=a%26b%3Dc%23d%20100%25&flag&k%20%26%3D%23%251=val%20✓#anchor"
        );
        assert_eq!(Location::parse(&complex.to_url()), complex);

        // 3. Explicit `?k=` preserves `=` in `to_url()` and remains distinct from bare `?k`.
        let explicit_empty = Location::parse("/search?k=");
        assert_eq!(explicit_empty.query("k"), Some(""));
        assert_eq!(explicit_empty.to_url(), "/search?k=");
        assert_eq!(Location::parse(&explicit_empty.to_url()), explicit_empty);

        let bare_flag = Location::parse("/search?k");
        assert_eq!(bare_flag.query("k"), Some(""));
        assert_eq!(bare_flag.to_url(), "/search?k");
        assert_ne!(explicit_empty, bare_flag);
        assert!(router.replace(bare_flag));
        assert_eq!(router.current().to_url(), "/search?k");
        assert!(router.replace(explicit_empty));
        assert_eq!(router.current().to_url(), "/search?k=");

        // Programmatic `query.insert(k, "")` also preserves `=`.
        let mut programmatic = Location::parse("/search");
        programmatic
            .query
            .insert("filter".to_string(), String::new());
        programmatic
            .query
            .insert("raw".to_string(), "x=1&y=2#frag 50%".to_string());
        assert_eq!(
            programmatic.to_url(),
            "/search?filter=&raw=x%3D1%26y%3D2%23frag%2050%25"
        );
        assert_eq!(Location::parse(&programmatic.to_url()), programmatic);

        // 4. Invalid `%`, incomplete `%2`, non-hex `%ZZ`, and invalid UTF-8 `%FF` never panic.
        let malformed = Location::parse(
            "/settings/100%&%2&%ZZ&%E7%94%A8%FF%E6%88%B7?bad=%&short=%2&hex=%ZZ&utf8=%E7%94%A8%FF%E6%88%B7&trunc=%E7%94",
        );
        assert_eq!(malformed.pathname(), "/settings/100%&%2&%ZZ&用%FF户");
        assert!(is_canonical_pathname(malformed.pathname()));
        assert_eq!(malformed.query("bad"), Some("%"));
        assert_eq!(malformed.query("short"), Some("%2"));
        assert_eq!(malformed.query("hex"), Some("%ZZ"));
        assert_eq!(malformed.query("utf8"), Some("用%FF户"));
        assert_eq!(malformed.query("trunc"), Some("%E7%94"));
        assert_eq!(Location::parse(&malformed.to_url()), malformed);

        // 5. Double-encoded traversal sequences never bypass canonical path guards.
        let double_encoded = Location::parse("/public/%252e%252e/admin");
        assert_eq!(double_encoded.pathname(), "/public/%252e%252e/admin");
        assert!(is_canonical_pathname(double_encoded.pathname()));
        assert!(!double_encoded.starts_with("/admin"));
    }
}
