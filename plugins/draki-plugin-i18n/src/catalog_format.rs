use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use derive_more::Display;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::I18nError;
use crate::locale::Locale;

/// Supported standalone external translation catalog file formats.
#[derive(Debug, Display, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[display("{}", self.as_str())]
#[serde(rename_all = "lowercase")]
pub enum CatalogFormat {
    Json,
    Yaml,
    Toml,
}

impl CatalogFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
        }
    }

    /// Detects a [`CatalogFormat`] from a file extension (with or without leading `.`).
    pub fn from_extension(ext: &str) -> Option<Self> {
        let clean = ext.strip_prefix('.').unwrap_or(ext);
        if clean.eq_ignore_ascii_case("json") {
            Some(Self::Json)
        } else if clean.eq_ignore_ascii_case("yml") || clean.eq_ignore_ascii_case("yaml") {
            Some(Self::Yaml)
        } else if clean.eq_ignore_ascii_case("toml") {
            Some(Self::Toml)
        } else {
            None
        }
    }

    /// Detects a [`CatalogFormat`] from a file path's extension.
    pub fn from_path(path: &Path) -> Option<Self> {
        path.extension()
            .and_then(|os| os.to_str())
            .and_then(Self::from_extension)
    }
}

/// Flattened result of parsing a single-locale or `rust-i18n` `_version: 2` multi-locale catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParsedCatalog {
    Single(BTreeMap<String, String>),
    MultiV2(BTreeMap<Locale, BTreeMap<String, String>>),
}

pub(crate) fn validate_key_segment(locale_label: &str, seg: &str) -> Result<(), I18nError> {
    if seg.trim().is_empty()
        || seg != seg.trim()
        || seg.chars().any(char::is_control)
        || seg.starts_with('.')
        || seg.ends_with('.')
        || seg.contains("..")
    {
        return Err(I18nError::CatalogFormat {
            locale: locale_label.to_string(),
            reason: format!("invalid catalog key segment `{seg}`"),
        });
    }
    if seg.contains('.') {
        for sub in seg.split('.') {
            if sub.trim().is_empty() || sub != sub.trim() {
                return Err(I18nError::CatalogFormat {
                    locale: locale_label.to_string(),
                    reason: format!("invalid catalog key segment `{seg}`"),
                });
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_prefix(locale_label: &str, prefix: &str) -> Result<(), I18nError> {
    if prefix.is_empty() {
        return Ok(());
    }
    if prefix.starts_with('.') || prefix.ends_with('.') || prefix.contains("..") {
        return Err(I18nError::CatalogFormat {
            locale: locale_label.to_string(),
            reason: format!("invalid catalog namespace prefix `{prefix}`"),
        });
    }
    for seg in prefix.split('.') {
        validate_key_segment(locale_label, seg)?;
    }
    Ok(())
}

/// Checks `out` for exact duplicate flattened keys as well as prefix-vs-leaf collisions
/// (`"a"` as a string colliding with `"a.b"` as a nested string, in either insertion order).
pub(crate) fn check_flat_key_collision(
    locale_label: &str,
    out: &BTreeMap<String, String>,
    full_key: &str,
    context_suffix: &str,
) -> Result<(), I18nError> {
    if out.contains_key(full_key) {
        return Err(I18nError::CatalogFormat {
            locale: locale_label.to_string(),
            reason: format!("duplicate flattened key `{full_key}`{context_suffix}"),
        });
    }
    for (idx, b) in full_key.bytes().enumerate() {
        if b == b'.' {
            let ancestor = &full_key[..idx];
            if out.contains_key(ancestor) {
                return Err(I18nError::CatalogFormat {
                    locale: locale_label.to_string(),
                    reason: format!(
                        "duplicate flattened key collision{context_suffix}: nested key `{full_key}` conflicts with leaf string key `{ancestor}`"
                    ),
                });
            }
        }
    }
    let child_prefix = format!("{full_key}.");
    if let Some((descendant, _)) = out.range(child_prefix.clone()..).next()
        && descendant.starts_with(&child_prefix)
    {
        return Err(I18nError::CatalogFormat {
            locale: locale_label.to_string(),
            reason: format!(
                "duplicate flattened key collision{context_suffix}: leaf key `{full_key}` conflicts with nested key `{descendant}`"
            ),
        });
    }
    Ok(())
}

pub(crate) fn strip_bom(raw: &str) -> &str {
    raw.strip_prefix('\u{feff}').unwrap_or(raw)
}

fn normalize_newlines(raw: &str) -> String {
    let without_bom = strip_bom(raw);
    if without_bom.contains('\r') {
        without_bom.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        without_bom.to_string()
    }
}

fn format_err(
    locale_label: &str,
    format: CatalogFormat,
    line: Option<usize>,
    msg: impl AsRef<str>,
) -> I18nError {
    let reason = match line {
        Some(line_no) => format!(
            "{} line {}: {}",
            format.as_str().to_ascii_uppercase(),
            line_no,
            msg.as_ref()
        ),
        None => format!("{}: {}", format.as_str().to_ascii_uppercase(), msg.as_ref()),
    };
    I18nError::CatalogFormat {
        locale: locale_label.to_string(),
        reason,
    }
}

/// Scans a syntactically valid JSON string to reject duplicate literal object keys
/// (including unicode-escaped equivalents such as `"a"` vs `"\u0061"`) with 1-based line diagnostics.
fn validate_no_duplicate_json_keys(locale_label: &str, src: &str) -> Result<(), I18nError> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ContainerKind {
        Object,
        Array,
    }

    struct ObjectScope {
        kind: ContainerKind,
        expect_key: bool,
        seen: BTreeSet<String>,
        path: Vec<String>,
    }

    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut stack: Vec<ObjectScope> = Vec::new();
    let mut pending_key: Option<String> = None;

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b' ' | b'\t' | b'\r' => {
                i += 1;
            }
            b'{' => {
                let mut next_path = stack.last().map(|s| s.path.clone()).unwrap_or_default();
                if let Some(k) = pending_key.take() {
                    next_path.push(k);
                }
                stack.push(ObjectScope {
                    kind: ContainerKind::Object,
                    expect_key: true,
                    seen: BTreeSet::new(),
                    path: next_path,
                });
                i += 1;
            }
            b'}' => {
                let _ = stack.pop();
                pending_key = None;
                if let Some(top) = stack.last_mut()
                    && top.kind == ContainerKind::Object
                {
                    top.expect_key = false;
                }
                i += 1;
            }
            b'[' => {
                pending_key = None;
                let next_path = stack.last().map(|s| s.path.clone()).unwrap_or_default();
                stack.push(ObjectScope {
                    kind: ContainerKind::Array,
                    expect_key: false,
                    seen: BTreeSet::new(),
                    path: next_path,
                });
                i += 1;
            }
            b']' => {
                let _ = stack.pop();
                if let Some(top) = stack.last_mut()
                    && top.kind == ContainerKind::Object
                {
                    top.expect_key = false;
                }
                i += 1;
            }
            b':' => {
                if let Some(top) = stack.last_mut()
                    && top.kind == ContainerKind::Object
                {
                    top.expect_key = false;
                }
                i += 1;
            }
            b',' => {
                pending_key = None;
                if let Some(top) = stack.last_mut()
                    && top.kind == ContainerKind::Object
                {
                    top.expect_key = true;
                }
                i += 1;
            }
            b'"' => {
                let str_line = line;
                let start = i;
                i += 1;
                while i < bytes.len() {
                    let ch = bytes[i];
                    if ch == b'\\' {
                        i += 2;
                        continue;
                    }
                    if ch == b'\n' {
                        line += 1;
                    }
                    if ch == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                if let Some(top) = stack.last_mut()
                    && top.kind == ContainerKind::Object
                    && top.expect_key
                {
                    let decoded: String = serde_json::from_str(&src[start..i]).unwrap_or_default();
                    if !top.seen.insert(decoded.clone()) {
                        let full = if top.path.is_empty() {
                            decoded
                        } else {
                            format!("{}.{decoded}", top.path.join("."))
                        };
                        return Err(format_err(
                            locale_label,
                            CatalogFormat::Json,
                            Some(str_line),
                            format!("duplicate JSON key `{full}`"),
                        ));
                    }
                    top.expect_key = false;
                    pending_key = Some(decoded);
                } else {
                    pending_key = None;
                }
            }
            _ => {
                pending_key = None;
                i += 1;
            }
        }
    }
    Ok(())
}

pub(crate) fn parse_catalog_document(
    locale_label: &str,
    format: CatalogFormat,
    raw: &str,
    prefix: &str,
) -> Result<ParsedCatalog, I18nError> {
    validate_prefix(locale_label, prefix)?;
    let root_val = match format {
        CatalogFormat::Json => {
            let clean = strip_bom(raw);
            if clean.trim().is_empty() {
                return Err(I18nError::InvalidJson {
                    locale: locale_label.to_string(),
                    message: "JSON catalog is empty; expected a `{ ... }` JSON object".to_string(),
                });
            }
            let parsed =
                serde_json::from_str::<Value>(clean).map_err(|err| I18nError::InvalidJson {
                    locale: locale_label.to_string(),
                    message: err.to_string(),
                })?;
            validate_no_duplicate_json_keys(locale_label, clean)?;
            parsed
        }
        CatalogFormat::Yaml => parse_yaml_value(locale_label, raw)?,
        CatalogFormat::Toml => parse_toml_value(locale_label, raw)?,
    };

    let Value::Object(mut root_map) = root_val else {
        return Err(I18nError::CatalogFormat {
            locale: locale_label.to_string(),
            reason: format!(
                "catalog root must be a {} object/mapping",
                format.as_str().to_ascii_uppercase()
            ),
        });
    };

    if let Some(version_val) = root_map.remove("_version") {
        let version_num = match &version_val {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.trim().parse::<u64>().ok(),
            _ => None,
        };
        match version_num {
            Some(1) => {}
            Some(2) => {
                if !prefix.is_empty() {
                    return Err(I18nError::CatalogFormat {
                        locale: locale_label.to_string(),
                        reason: "namespaced locale files must not use multi-locale `_version: 2`"
                            .to_string(),
                    });
                }
                let mut by_locale: BTreeMap<Locale, BTreeMap<String, String>> = BTreeMap::new();
                pivot_v2_object(locale_label, &root_map, "", &mut by_locale)?;
                return Ok(ParsedCatalog::MultiV2(by_locale));
            }
            _ => {
                return Err(I18nError::CatalogFormat {
                    locale: locale_label.to_string(),
                    reason: format!(
                        "unsupported `_version` value `{version_val}` (expected 1 or 2)"
                    ),
                });
            }
        }
    }

    let mut flat = BTreeMap::new();
    flatten_object_into(locale_label, &root_map, prefix, &mut flat)?;
    Ok(ParsedCatalog::Single(flat))
}

fn pivot_v2_object(
    locale_label: &str,
    map: &Map<String, Value>,
    key_prefix: &str,
    out: &mut BTreeMap<Locale, BTreeMap<String, String>>,
) -> Result<(), I18nError> {
    let all_strings = !map.is_empty() && map.values().all(Value::is_string);
    if all_strings && !key_prefix.is_empty() {
        let mut seen_locales_in_entry: BTreeMap<Locale, &str> = BTreeMap::new();
        for (raw_loc, val) in map {
            let Some(text) = val.as_str() else {
                continue;
            };
            let parsed_locale = Locale::parse(raw_loc)?;
            if let Some(prev_raw) =
                seen_locales_in_entry.insert(parsed_locale.clone(), raw_loc.as_str())
            {
                return Err(I18nError::CatalogFormat {
                    locale: parsed_locale.as_str().to_string(),
                    reason: format!(
                        "duplicate locale entries `{prev_raw}` and `{raw_loc}` for `{key_prefix}` both canonicalize to `{parsed_locale}`"
                    ),
                });
            }
            let slot = out.entry(parsed_locale.clone()).or_default();
            check_flat_key_collision(parsed_locale.as_str(), slot, key_prefix, "")?;
            slot.insert(key_prefix.to_string(), text.to_string());
        }
        return Ok(());
    }

    for (seg, child) in map {
        validate_key_segment(locale_label, seg)?;
        let next_key = if key_prefix.is_empty() {
            seg.clone()
        } else {
            format!("{key_prefix}.{seg}")
        };
        match child {
            Value::Object(child_map) => {
                pivot_v2_object(locale_label, child_map, &next_key, out)?;
            }
            _ => {
                return Err(I18nError::CatalogFormat {
                    locale: locale_label.to_string(),
                    reason: format!(
                        "`_version: 2` entry `{next_key}` must map locale tags to translation strings"
                    ),
                });
            }
        }
    }
    Ok(())
}

fn flatten_object_into(
    locale_label: &str,
    map: &Map<String, Value>,
    prefix: &str,
    out: &mut BTreeMap<String, String>,
) -> Result<(), I18nError> {
    for (seg, child) in map {
        validate_key_segment(locale_label, seg)?;
        let full_key = if prefix.is_empty() {
            seg.clone()
        } else {
            format!("{prefix}.{seg}")
        };
        match child {
            Value::String(text) => {
                check_flat_key_collision(locale_label, out, &full_key, "")?;
                out.insert(full_key, text.clone());
            }
            Value::Object(nested) => {
                flatten_object_into(locale_label, nested, &full_key, out)?;
            }
            other => {
                return Err(I18nError::CatalogFormat {
                    locale: locale_label.to_string(),
                    reason: format!(
                        "entry `{full_key}` has unsupported value type `{}` (expected string or object)",
                        json_type_name(other)
                    ),
                });
            }
        }
    }
    Ok(())
}

fn json_type_name(val: &Value) -> &'static str {
    match val {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn decode_unicode_escape(
    locale_label: &str,
    format: CatalogFormat,
    line: usize,
    hex: &str,
) -> Result<char, I18nError> {
    if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format_err(
            locale_label,
            format,
            Some(line),
            format!("invalid unicode escape `\\u{hex}`"),
        ));
    }
    let code = u32::from_str_radix(hex, 16).map_err(|_| {
        format_err(
            locale_label,
            format,
            Some(line),
            format!("invalid unicode escape `\\u{hex}`"),
        )
    })?;
    char::from_u32(code).ok_or_else(|| {
        format_err(
            locale_label,
            format,
            Some(line),
            format!("unicode escape U+{hex} is not a valid scalar value"),
        )
    })
}

fn insert_nested_path(
    locale_label: &str,
    format: CatalogFormat,
    line: usize,
    target: &mut Map<String, Value>,
    segments: &[String],
    val: Value,
) -> Result<(), I18nError> {
    let Some((leaf, parents)) = segments.split_last() else {
        return Err(format_err(
            locale_label,
            format,
            Some(line),
            "empty key path",
        ));
    };
    let mut cursor = target;
    for (idx, seg) in parents.iter().enumerate() {
        let entry = cursor
            .entry(seg.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        let Value::Object(next_map) = entry else {
            return Err(format_err(
                locale_label,
                format,
                Some(line),
                format!(
                    "key `{}` conflicts with an existing string value",
                    segments[..=idx].join(".")
                ),
            ));
        };
        cursor = next_map;
    }
    if cursor.contains_key(leaf) {
        return Err(format_err(
            locale_label,
            format,
            Some(line),
            format!("duplicate key `{}`", segments.join(".")),
        ));
    }
    cursor.insert(leaf.clone(), val);
    Ok(())
}

// ---------------------------------------------------------------------------
// YAML Catalog Parser
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum YamlToken {
    Entry {
        line_no: usize,
        indent: usize,
        key: String,
        raw_value: String,
    },
    FlowRoot {
        line_no: usize,
        raw_value: String,
    },
}

fn strip_yaml_inline_comment(text: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_is_ws = true;
    let mut chars = text.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if in_single {
            if ch == '\'' {
                if chars.peek().is_some_and(|(_, next)| *next == '\'') {
                    let _ = chars.next();
                } else {
                    in_single = false;
                }
            }
            prev_is_ws = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                let _ = chars.next();
            } else if ch == '"' {
                in_double = false;
            }
            prev_is_ws = false;
            continue;
        }
        match ch {
            '\'' => {
                in_single = true;
                prev_is_ws = false;
            }
            '"' => {
                in_double = true;
                prev_is_ws = false;
            }
            '#' if prev_is_ws => {
                return text[..idx].trim_end();
            }
            _ => {
                prev_is_ws = ch.is_whitespace();
            }
        }
    }
    text.trim_end()
}

fn parse_yaml_double_quoted<'a>(
    locale_label: &str,
    line_no: usize,
    raw: &'a str,
) -> Result<(String, &'a str), I18nError> {
    let mut out = String::new();
    let mut chars = raw.char_indices();
    let Some((_, '"')) = chars.next() else {
        return Err(format_err(
            locale_label,
            CatalogFormat::Yaml,
            Some(line_no),
            "expected opening `\"`",
        ));
    };

    while let Some((idx, ch)) = chars.next() {
        if ch == '"' {
            return Ok((out, &raw[idx + 1..]));
        }
        if ch == '\\' {
            let Some((esc_idx, esc)) = chars.next() else {
                return Err(format_err(
                    locale_label,
                    CatalogFormat::Yaml,
                    Some(line_no),
                    "unterminated escape sequence in double-quoted string",
                ));
            };
            match esc {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                '0' => out.push('\0'),
                'a' => out.push('\x07'),
                'b' => out.push('\x08'),
                't' | '\t' => out.push('\t'),
                'n' => out.push('\n'),
                'v' => out.push('\x0b'),
                'f' => out.push('\x0c'),
                'r' => out.push('\r'),
                'e' => out.push('\x1b'),
                ' ' => out.push(' '),
                'N' => out.push('\u{0085}'),
                '_' => out.push('\u{00a0}'),
                'x' => {
                    let after = &raw[esc_idx + 1..];
                    if after.len() < 2 || !after.is_char_boundary(2) {
                        return Err(format_err(
                            locale_label,
                            CatalogFormat::Yaml,
                            Some(line_no),
                            "incomplete `\\xHH` escape",
                        ));
                    }
                    out.push(decode_unicode_escape(
                        locale_label,
                        CatalogFormat::Yaml,
                        line_no,
                        &after[..2],
                    )?);
                    let _ = chars.next();
                    let _ = chars.next();
                }
                'u' => {
                    let after = &raw[esc_idx + 1..];
                    if after.len() < 4 || !after.is_char_boundary(4) {
                        return Err(format_err(
                            locale_label,
                            CatalogFormat::Yaml,
                            Some(line_no),
                            "incomplete `\\uXXXX` escape",
                        ));
                    }
                    out.push(decode_unicode_escape(
                        locale_label,
                        CatalogFormat::Yaml,
                        line_no,
                        &after[..4],
                    )?);
                    for _ in 0..4 {
                        let _ = chars.next();
                    }
                }
                'U' => {
                    let after = &raw[esc_idx + 1..];
                    if after.len() < 8 || !after.is_char_boundary(8) {
                        return Err(format_err(
                            locale_label,
                            CatalogFormat::Yaml,
                            Some(line_no),
                            "incomplete `\\UXXXXXXXX` escape",
                        ));
                    }
                    out.push(decode_unicode_escape(
                        locale_label,
                        CatalogFormat::Yaml,
                        line_no,
                        &after[..8],
                    )?);
                    for _ in 0..8 {
                        let _ = chars.next();
                    }
                }
                other => {
                    return Err(format_err(
                        locale_label,
                        CatalogFormat::Yaml,
                        Some(line_no),
                        format!("unsupported escape `\\{other}` in double-quoted string"),
                    ));
                }
            }
            continue;
        }
        out.push(ch);
    }

    Err(format_err(
        locale_label,
        CatalogFormat::Yaml,
        Some(line_no),
        "unclosed double-quoted string",
    ))
}

fn parse_yaml_single_quoted<'a>(
    locale_label: &str,
    line_no: usize,
    raw: &'a str,
) -> Result<(String, &'a str), I18nError> {
    let mut out = String::new();
    let mut chars = raw.char_indices().peekable();
    let Some((_, '\'')) = chars.next() else {
        return Err(format_err(
            locale_label,
            CatalogFormat::Yaml,
            Some(line_no),
            "expected opening `'`",
        ));
    };

    while let Some((idx, ch)) = chars.next() {
        if ch == '\'' {
            if chars.peek().is_some_and(|(_, next)| *next == '\'') {
                let _ = chars.next();
                out.push('\'');
                continue;
            }
            return Ok((out, &raw[idx + 1..]));
        }
        out.push(ch);
    }

    Err(format_err(
        locale_label,
        CatalogFormat::Yaml,
        Some(line_no),
        "unclosed single-quoted string",
    ))
}

fn split_yaml_key_value(
    locale_label: &str,
    line_no: usize,
    content: &str,
) -> Result<(String, String), I18nError> {
    let trimmed = content.trim_start();
    if trimmed == "-" || trimmed.starts_with("- ") {
        return Err(format_err(
            locale_label,
            CatalogFormat::Yaml,
            Some(line_no),
            "YAML sequences/arrays are not valid in i18n catalogs; expected key-value mappings",
        ));
    }

    if trimmed.starts_with('"') {
        let (key, rest) = parse_yaml_double_quoted(locale_label, line_no, trimmed)?;
        let after_key = rest.trim_start();
        let Some(after_colon) = after_key.strip_prefix(':') else {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("expected `:` after quoted key `{key}`"),
            ));
        };
        if !after_colon.is_empty() && !after_colon.starts_with(char::is_whitespace) {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("expected whitespace after `:` for key `{key}`"),
            ));
        }
        return Ok((
            key,
            strip_yaml_inline_comment(after_colon.trim_start()).to_string(),
        ));
    }

    if trimmed.starts_with('\'') {
        let (key, rest) = parse_yaml_single_quoted(locale_label, line_no, trimmed)?;
        let after_key = rest.trim_start();
        let Some(after_colon) = after_key.strip_prefix(':') else {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("expected `:` after quoted key `{key}`"),
            ));
        };
        if !after_colon.is_empty() && !after_colon.starts_with(char::is_whitespace) {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("expected whitespace after `:` for key `{key}`"),
            ));
        }
        return Ok((
            key,
            strip_yaml_inline_comment(after_colon.trim_start()).to_string(),
        ));
    }

    for (idx, ch) in trimmed.char_indices() {
        if ch == ':' {
            let after = &trimmed[idx + 1..];
            if after.is_empty() || after.starts_with(char::is_whitespace) {
                let key = trimmed[..idx].trim_end();
                if key.is_empty() {
                    return Err(format_err(
                        locale_label,
                        CatalogFormat::Yaml,
                        Some(line_no),
                        "mapping key must not be empty",
                    ));
                }
                return Ok((
                    key.to_string(),
                    strip_yaml_inline_comment(after.trim_start()).to_string(),
                ));
            }
        }
    }

    Err(format_err(
        locale_label,
        CatalogFormat::Yaml,
        Some(line_no),
        format!("expected `key: value` mapping entry, got `{trimmed}`"),
    ))
}

fn is_yaml_non_string_scalar(raw: &str) -> bool {
    if raw.eq_ignore_ascii_case("true")
        || raw.eq_ignore_ascii_case("false")
        || raw.eq_ignore_ascii_case("null")
        || raw == "~"
    {
        return true;
    }
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit() || b == b'_');
    }
    if let Some(oct) = raw.strip_prefix("0o").or_else(|| raw.strip_prefix("0O")) {
        return !oct.is_empty() && oct.bytes().all(|b| (b'0'..=b'7').contains(&b) || b == b'_');
    }
    let clean = raw.replace('_', "");
    clean.parse::<i64>().is_ok()
        || (clean.parse::<f64>().is_ok_and(f64::is_finite)
            && clean.bytes().any(|b| b.is_ascii_digit()))
}

fn parse_yaml_flow_map(locale_label: &str, line_no: usize, raw: &str) -> Result<Value, I18nError> {
    let inner = raw[1..raw.len() - 1].trim();
    let mut out = Map::new();
    if inner.is_empty() {
        return Ok(Value::Object(out));
    }

    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = inner.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if in_single {
            if ch == '\'' {
                if chars.peek().is_some_and(|(_, next)| *next == '\'') {
                    let _ = chars.next();
                } else {
                    in_single = false;
                }
            }
            continue;
        }
        if in_double {
            if ch == '\\' {
                let _ = chars.next();
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        match ch {
            '\'' => in_single = true,
            '"' => in_double = true,
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if in_single || in_double || depth != 0 {
        return Err(format_err(
            locale_label,
            CatalogFormat::Yaml,
            Some(line_no),
            "malformed inline YAML flow mapping",
        ));
    }
    parts.push(&inner[start..]);

    for part in parts {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (key, raw_val) = split_yaml_key_value(locale_label, line_no, trimmed)?;
        if out.contains_key(&key) {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("duplicate key `{key}`"),
            ));
        }
        let val = parse_yaml_inline_value(locale_label, line_no, &key, &raw_val, false)?;
        out.insert(key, val);
    }

    Ok(Value::Object(out))
}

fn parse_yaml_inline_value(
    locale_label: &str,
    line_no: usize,
    key: &str,
    raw_val: &str,
    is_root: bool,
) -> Result<Value, I18nError> {
    if raw_val.starts_with('[') {
        return Err(format_err(
            locale_label,
            CatalogFormat::Yaml,
            Some(line_no),
            format!("key `{key}` has unsupported array value (expected string or nested mapping)"),
        ));
    }
    if raw_val.starts_with('{') {
        if !raw_val.ends_with('}') {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("unclosed inline flow mapping for key `{key}`"),
            ));
        }
        return parse_yaml_flow_map(locale_label, line_no, raw_val);
    }
    if raw_val.starts_with('"') {
        let (parsed, rest) = parse_yaml_double_quoted(locale_label, line_no, raw_val)?;
        if !strip_yaml_inline_comment(rest).trim().is_empty() {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("unexpected trailing characters after double-quoted value for key `{key}`"),
            ));
        }
        return Ok(Value::String(parsed));
    }
    if raw_val.starts_with('\'') {
        let (parsed, rest) = parse_yaml_single_quoted(locale_label, line_no, raw_val)?;
        if !strip_yaml_inline_comment(rest).trim().is_empty() {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("unexpected trailing characters after single-quoted value for key `{key}`"),
            ));
        }
        return Ok(Value::String(parsed));
    }
    if is_root
        && key == "_version"
        && let Ok(ver) = raw_val.parse::<u64>()
    {
        return Ok(Value::Number(ver.into()));
    }
    if is_yaml_non_string_scalar(raw_val) {
        return Err(format_err(
            locale_label,
            CatalogFormat::Yaml,
            Some(line_no),
            format!(
                "key `{key}` has non-string scalar `{raw_val}` (quote it if you intended a literal string)"
            ),
        ));
    }
    Ok(Value::String(raw_val.to_string()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum YamlChomp {
    Clip,
    Strip,
    Keep,
}

fn parse_yaml_block_scalar(
    locale_label: &str,
    header_line_no: usize,
    raw_header: &str,
    parent_indent: usize,
    raw_lines: &[&str],
    start_idx: usize,
) -> Result<(String, usize), I18nError> {
    let folded = raw_header.starts_with('>');
    let modifiers = raw_header[1..].trim();
    let mut chomp = YamlChomp::Clip;
    let mut explicit_indent: Option<usize> = None;

    for ch in modifiers.chars() {
        match ch {
            '-' => chomp = YamlChomp::Strip,
            '+' => chomp = YamlChomp::Keep,
            '1'..='9' => explicit_indent = Some((ch as usize) - ('0' as usize)),
            _ => {
                return Err(format_err(
                    locale_label,
                    CatalogFormat::Yaml,
                    Some(header_line_no),
                    format!("invalid block scalar header `{raw_header}`"),
                ));
            }
        }
    }

    let mut collected: Vec<String> = Vec::new();
    let mut idx = start_idx;
    let mut block_indent = explicit_indent.map(|n| parent_indent + n);

    while idx < raw_lines.len() {
        let line = raw_lines[idx];
        let spaces = line.bytes().take_while(|b| *b == b' ').count();
        if line.as_bytes().get(spaces) == Some(&b'\t') {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(idx + 1),
                "tab characters are not allowed for YAML indentation",
            ));
        }
        if spaces == line.len() {
            collected.push(String::new());
            idx += 1;
            continue;
        }
        if spaces <= parent_indent {
            break;
        }
        let target_indent = *block_indent.get_or_insert(spaces);
        if spaces < target_indent {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(idx + 1),
                "inconsistent indentation inside YAML block scalar",
            ));
        }
        collected.push(line[target_indent..].to_string());
        idx += 1;
    }

    if block_indent.is_none() {
        let empty_val = if chomp == YamlChomp::Keep {
            "\n".to_string()
        } else {
            String::new()
        };
        return Ok((empty_val, idx));
    }

    let mut trailing_empty = 0usize;
    while collected.last().is_some_and(String::is_empty) {
        collected.pop();
        trailing_empty += 1;
    }

    if collected.is_empty() {
        let val = if chomp == YamlChomp::Keep {
            "\n".repeat(trailing_empty)
        } else {
            String::new()
        };
        return Ok((val, idx));
    }

    let body = if !folded {
        collected.join("\n")
    } else {
        let mut acc = String::new();
        let mut i = 0usize;
        while i < collected.len() {
            let cur = &collected[i];
            if i == 0 {
                acc.push_str(cur);
                i += 1;
                continue;
            }
            if cur.is_empty() {
                let mut empty_count = 0usize;
                let prev_line = &collected[i - 1];
                while i < collected.len() && collected[i].is_empty() {
                    empty_count += 1;
                    i += 1;
                }
                let next_line = collected.get(i);
                let around_indented = prev_line.starts_with(' ')
                    || next_line.is_some_and(|line| line.starts_with(' '));
                let newlines = if around_indented {
                    empty_count + 1
                } else {
                    empty_count
                };
                for _ in 0..newlines {
                    acc.push('\n');
                }
                if let Some(next_str) = next_line {
                    acc.push_str(next_str);
                    i += 1;
                }
                continue;
            }
            let prev = &collected[i - 1];
            if cur.starts_with(' ') || prev.starts_with(' ') {
                acc.push('\n');
                acc.push_str(cur);
            } else {
                acc.push(' ');
                acc.push_str(cur);
            }
            i += 1;
        }
        acc
    };

    let suffix = match chomp {
        YamlChomp::Strip => String::new(),
        YamlChomp::Keep => "\n".repeat(1 + trailing_empty),
        YamlChomp::Clip => "\n".to_string(),
    };
    Ok((format!("{body}{suffix}"), idx))
}

fn parse_yaml_value(locale_label: &str, raw_input: &str) -> Result<Value, I18nError> {
    let cleaned = normalize_newlines(raw_input);
    let raw_lines: Vec<&str> = cleaned.split('\n').collect();
    let mut tokens: Vec<YamlToken> = Vec::new();
    let mut doc_ended = false;
    let mut idx = 0usize;

    while idx < raw_lines.len() {
        let raw_line = raw_lines[idx];
        let line_no = idx + 1;
        let indent = raw_line.bytes().take_while(|b| *b == b' ').count();
        if raw_line.as_bytes().get(indent) == Some(&b'\t') {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                "tab characters are not allowed for YAML indentation",
            ));
        }
        let rest = &raw_line[indent..];
        let trimmed = rest.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            idx += 1;
            continue;
        }
        if indent == 0 && (trimmed == "---" || trimmed.starts_with("--- ")) {
            if !tokens.is_empty() {
                return Err(format_err(
                    locale_label,
                    CatalogFormat::Yaml,
                    Some(line_no),
                    "multiple YAML documents in one catalog file are not supported",
                ));
            }
            doc_ended = false;
            idx += 1;
            continue;
        }
        if indent == 0 && (trimmed == "..." || trimmed.starts_with("... ")) {
            doc_ended = true;
            idx += 1;
            continue;
        }
        if doc_ended {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                "unexpected content after YAML document end marker `...`",
            ));
        }
        if indent == 0 && tokens.is_empty() && trimmed.starts_with('{') && trimmed.ends_with('}') {
            tokens.push(YamlToken::FlowRoot {
                line_no,
                raw_value: strip_yaml_inline_comment(trimmed).to_string(),
            });
            idx += 1;
            continue;
        }

        let (key, raw_value) = split_yaml_key_value(locale_label, line_no, rest)?;
        if raw_value.starts_with('|') || raw_value.starts_with('>') {
            let (block_str, next_idx) = parse_yaml_block_scalar(
                locale_label,
                line_no,
                &raw_value,
                indent,
                &raw_lines,
                idx + 1,
            )?;
            let encoded =
                serde_json::to_string(&block_str).unwrap_or_else(|_| format!("\"{block_str}\""));
            tokens.push(YamlToken::Entry {
                line_no,
                indent,
                key,
                raw_value: encoded,
            });
            idx = next_idx;
            continue;
        }

        tokens.push(YamlToken::Entry {
            line_no,
            indent,
            key,
            raw_value,
        });
        idx += 1;
    }

    if tokens.is_empty() {
        return Ok(Value::Object(Map::new()));
    }

    if tokens.len() == 1
        && let YamlToken::FlowRoot {
            line_no,
            ref raw_value,
        } = tokens[0]
    {
        return parse_yaml_flow_map(locale_label, line_no, raw_value);
    }

    let mut entries = Vec::with_capacity(tokens.len());
    for tok in tokens {
        match tok {
            YamlToken::Entry {
                line_no,
                indent,
                key,
                raw_value,
            } => entries.push((line_no, indent, key, raw_value)),
            YamlToken::FlowRoot { line_no, .. } => {
                return Err(format_err(
                    locale_label,
                    CatalogFormat::Yaml,
                    Some(line_no),
                    "cannot mix root flow mapping with block mappings",
                ));
            }
        }
    }

    let mut cursor = 0usize;
    let root_indent = entries[0].1;
    let root_map = parse_yaml_block(locale_label, &entries, &mut cursor, root_indent, true)?;
    if cursor < entries.len() {
        let (line_no, _, ref key, _) = entries[cursor];
        return Err(format_err(
            locale_label,
            CatalogFormat::Yaml,
            Some(line_no),
            format!("unexpected indentation at key `{key}`"),
        ));
    }
    Ok(Value::Object(root_map))
}

type YamlEntryTuple = (usize, usize, String, String);

fn parse_yaml_block(
    locale_label: &str,
    entries: &[YamlEntryTuple],
    cursor: &mut usize,
    expected_indent: usize,
    is_root: bool,
) -> Result<Map<String, Value>, I18nError> {
    let mut map = Map::new();
    while *cursor < entries.len() {
        let (line_no, indent, ref key, ref raw_value) = entries[*cursor];
        if indent < expected_indent {
            break;
        }
        if indent > expected_indent {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("unexpected indentation ({indent} spaces, expected {expected_indent})"),
            ));
        }
        if map.contains_key(key) {
            return Err(format_err(
                locale_label,
                CatalogFormat::Yaml,
                Some(line_no),
                format!("duplicate key `{key}`"),
            ));
        }
        *cursor += 1;

        if raw_value.is_empty() {
            let Some(&(_, next_indent, _, _)) = entries.get(*cursor) else {
                return Err(format_err(
                    locale_label,
                    CatalogFormat::Yaml,
                    Some(line_no),
                    format!(
                        "key `{key}` has an empty value; use `\"\"` for an empty string or indent nested keys"
                    ),
                ));
            };
            if next_indent <= expected_indent {
                return Err(format_err(
                    locale_label,
                    CatalogFormat::Yaml,
                    Some(line_no),
                    format!(
                        "key `{key}` has an empty value; use `\"\"` for an empty string or indent nested keys"
                    ),
                ));
            }
            let child = parse_yaml_block(locale_label, entries, cursor, next_indent, false)?;
            map.insert(key.clone(), Value::Object(child));
        } else {
            let val = parse_yaml_inline_value(locale_label, line_no, key, raw_value, is_root)?;
            map.insert(key.clone(), val);
        }
    }
    Ok(map)
}

// ---------------------------------------------------------------------------
// TOML Catalog Parser
// ---------------------------------------------------------------------------

struct TomlParser<'a> {
    locale_label: &'a str,
    src: &'a str,
    pos: usize,
    line: usize,
    root: Map<String, Value>,
    defined_tables: BTreeSet<String>,
    inline_tables: BTreeSet<String>,
}

impl<'a> TomlParser<'a> {
    fn new(locale_label: &'a str, src: &'a str) -> Self {
        Self {
            locale_label,
            src,
            pos: 0,
            line: 1,
            root: Map::new(),
            defined_tables: BTreeSet::new(),
            inline_tables: BTreeSet::new(),
        }
    }

    fn err(&self, line: usize, msg: impl AsRef<str>) -> I18nError {
        format_err(self.locale_label, CatalogFormat::Toml, Some(line), msg)
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn starts_with(&self, pat: &str) -> bool {
        self.rest().starts_with(pat)
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek()?;
        if ch == '\n' {
            self.line += 1;
        }
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn advance_ascii(&mut self, count: usize) {
        for _ in 0..count {
            let _ = self.next_char();
        }
    }

    fn skip_horizontal_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
    }

    fn skip_ws_and_comments(&mut self) {
        while let Some(ch) = self.peek() {
            match ch {
                ' ' | '\t' | '\n' => {
                    let _ = self.next_char();
                }
                '#' => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        let _ = self.next_char();
                    }
                }
                _ => break,
            }
        }
    }

    fn skip_rest_of_line(&mut self) -> Result<(), I18nError> {
        self.skip_horizontal_ws();
        if self.peek() == Some('#') {
            while let Some(c) = self.peek() {
                if c == '\n' {
                    break;
                }
                let _ = self.next_char();
            }
        }
        match self.peek() {
            None => Ok(()),
            Some('\n') => {
                let _ = self.next_char();
                Ok(())
            }
            Some(other) => Err(self.err(self.line, format!("unexpected trailing token `{other}`"))),
        }
    }

    fn parse_basic_string(&mut self, multiline: bool) -> Result<String, I18nError> {
        let start_line = self.line;
        self.advance_ascii(if multiline { 3 } else { 1 });
        if multiline && self.peek() == Some('\n') {
            let _ = self.next_char();
        }

        let mut out = String::new();
        while self.pos < self.src.len() {
            if multiline {
                if self.starts_with("\"\"\"") {
                    let quote_run = self.rest().bytes().take_while(|b| *b == b'"').count();
                    if quote_run > 5 {
                        return Err(self.err(
                            start_line,
                            "too many consecutive quotes in multiline basic string",
                        ));
                    }
                    for _ in 0..(quote_run - 3) {
                        out.push('"');
                    }
                    self.advance_ascii(quote_run);
                    return Ok(out);
                }
            } else {
                match self.peek() {
                    Some('"') => {
                        let _ = self.next_char();
                        return Ok(out);
                    }
                    Some('\n') => {
                        return Err(self.err(start_line, "unclosed single-line basic string"));
                    }
                    _ => {}
                }
            }

            let Some(ch) = self.next_char() else {
                break;
            };
            if ch == '\\' {
                if multiline {
                    let ws_bytes = self
                        .rest()
                        .bytes()
                        .take_while(|b| *b == b' ' || *b == b'\t')
                        .count();
                    if self.rest().as_bytes().get(ws_bytes) == Some(&b'\n') {
                        self.advance_ascii(ws_bytes + 1);
                        while matches!(self.peek(), Some(' ' | '\t' | '\n')) {
                            let _ = self.next_char();
                        }
                        continue;
                    }
                }
                let Some(esc) = self.next_char() else {
                    return Err(self.err(start_line, "unterminated escape sequence"));
                };
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'b' => out.push('\x08'),
                    'f' => out.push('\x0c'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'e' => out.push('\x1b'),
                    'u' => {
                        if self.rest().len() < 4 || !self.rest().is_char_boundary(4) {
                            return Err(self.err(self.line, "incomplete `\\uXXXX` escape"));
                        }
                        let hex = &self.rest()[..4];
                        out.push(decode_unicode_escape(
                            self.locale_label,
                            CatalogFormat::Toml,
                            self.line,
                            hex,
                        )?);
                        self.advance_ascii(4);
                    }
                    'U' => {
                        if self.rest().len() < 8 || !self.rest().is_char_boundary(8) {
                            return Err(self.err(self.line, "incomplete `\\UXXXXXXXX` escape"));
                        }
                        let hex = &self.rest()[..8];
                        out.push(decode_unicode_escape(
                            self.locale_label,
                            CatalogFormat::Toml,
                            self.line,
                            hex,
                        )?);
                        self.advance_ascii(8);
                    }
                    other => {
                        return Err(
                            self.err(self.line, format!("unsupported TOML escape `\\{other}`"))
                        );
                    }
                }
                continue;
            }
            out.push(ch);
        }

        Err(self.err(start_line, "unclosed TOML basic string"))
    }

    fn parse_literal_string(&mut self, multiline: bool) -> Result<String, I18nError> {
        let start_line = self.line;
        self.advance_ascii(if multiline { 3 } else { 1 });
        if multiline && self.peek() == Some('\n') {
            let _ = self.next_char();
        }

        let mut out = String::new();
        while self.pos < self.src.len() {
            if multiline {
                if self.starts_with("'''") {
                    let quote_run = self.rest().bytes().take_while(|b| *b == b'\'').count();
                    if quote_run > 5 {
                        return Err(self.err(
                            start_line,
                            "too many consecutive quotes in multiline literal string",
                        ));
                    }
                    for _ in 0..(quote_run - 3) {
                        out.push('\'');
                    }
                    self.advance_ascii(quote_run);
                    return Ok(out);
                }
            } else {
                match self.peek() {
                    Some('\'') => {
                        let _ = self.next_char();
                        return Ok(out);
                    }
                    Some('\n') => {
                        return Err(self.err(start_line, "unclosed single-line literal string"));
                    }
                    _ => {}
                }
            }
            if let Some(ch) = self.next_char() {
                out.push(ch);
            }
        }

        Err(self.err(start_line, "unclosed TOML literal string"))
    }

    fn parse_key_segment(&mut self) -> Result<String, I18nError> {
        self.skip_horizontal_ws();
        match self.peek() {
            Some('"') => {
                if self.starts_with("\"\"\"") {
                    return Err(
                        self.err(self.line, "multiline strings cannot be used as TOML keys")
                    );
                }
                self.parse_basic_string(false)
            }
            Some('\'') => {
                if self.starts_with("'''") {
                    return Err(
                        self.err(self.line, "multiline strings cannot be used as TOML keys")
                    );
                }
                self.parse_literal_string(false)
            }
            _ => {
                let start = self.pos;
                while let Some(ch) = self.peek() {
                    if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.pos == start {
                    return Err(self.err(self.line, "expected TOML key segment"));
                }
                Ok(self.src[start..self.pos].to_string())
            }
        }
    }

    fn parse_key_path(&mut self) -> Result<Vec<String>, I18nError> {
        let mut segments = vec![self.parse_key_segment()?];
        loop {
            self.skip_horizontal_ws();
            if self.peek() == Some('.') {
                let _ = self.next_char();
                segments.push(self.parse_key_segment()?);
            } else {
                break;
            }
        }
        Ok(segments)
    }

    fn parse_inline_table(&mut self) -> Result<Value, I18nError> {
        let table_line = self.line;
        let _ = self.next_char(); // '{'
        let mut out = Map::new();

        self.skip_ws_and_comments();
        if self.peek() == Some('}') {
            let _ = self.next_char();
            return Ok(Value::Object(out));
        }

        while self.pos < self.src.len() {
            self.skip_ws_and_comments();
            if self.peek() == Some('}') {
                let _ = self.next_char();
                return Ok(Value::Object(out));
            }
            let key_path = self.parse_key_path()?;
            self.skip_horizontal_ws();
            if self.peek() != Some('=') {
                return Err(self.err(
                    self.line,
                    format!(
                        "expected `=` after key `{}` in inline table",
                        key_path.join(".")
                    ),
                ));
            }
            let _ = self.next_char();
            self.skip_horizontal_ws();
            let val = self.parse_value(&key_path, false)?;
            insert_nested_path(
                self.locale_label,
                CatalogFormat::Toml,
                self.line,
                &mut out,
                &key_path,
                val,
            )?;

            self.skip_ws_and_comments();
            match self.peek() {
                Some(',') => {
                    let _ = self.next_char();
                }
                Some('}') => {
                    let _ = self.next_char();
                    return Ok(Value::Object(out));
                }
                _ => {
                    return Err(
                        self.err(table_line, "expected `,` or `}` inside TOML inline table")
                    );
                }
            }
        }

        Err(self.err(table_line, "unclosed TOML inline table"))
    }

    fn parse_value(
        &mut self,
        full_path: &[String],
        is_top_level_version: bool,
    ) -> Result<Value, I18nError> {
        match self.peek() {
            None | Some('\n' | '#') => Err(self.err(
                self.line,
                format!("missing value for key `{}`", full_path.join(".")),
            )),
            Some('"') => {
                let multi = self.starts_with("\"\"\"");
                Ok(Value::String(self.parse_basic_string(multi)?))
            }
            Some('\'') => {
                let multi = self.starts_with("'''");
                Ok(Value::String(self.parse_literal_string(multi)?))
            }
            Some('{') => self.parse_inline_table(),
            Some('[') => Err(self.err(
                self.line,
                format!(
                    "key `{}` has unsupported array value (expected string or table)",
                    full_path.join(".")
                ),
            )),
            Some(_) => {
                let start = self.pos;
                while let Some(ch) = self.peek() {
                    if ch.is_whitespace() || matches!(ch, '#' | ',' | '}' | ']') {
                        break;
                    }
                    let _ = self.next_char();
                }
                let token = &self.src[start..self.pos];
                if is_top_level_version && let Ok(ver) = token.parse::<u64>() {
                    return Ok(Value::Number(ver.into()));
                }
                Err(self.err(
                    self.line,
                    format!(
                        "key `{}` has non-string value `{token}` (TOML i18n messages must be quoted strings)",
                        full_path.join(".")
                    ),
                ))
            }
        }
    }

    fn ensure_table(&mut self, path: &[String], line_no: usize) -> Result<(), I18nError> {
        let joined = path.join("\0");
        if self.defined_tables.contains(&joined) || self.inline_tables.contains(&joined) {
            return Err(self.err(
                line_no,
                format!("duplicate TOML table `[{}]`", path.join(".")),
            ));
        }
        self.defined_tables.insert(joined);

        let mut cursor = &mut self.root;
        for idx in 0..path.len() {
            let prefix_key = path[..=idx].join("\0");
            if self.inline_tables.contains(&prefix_key) {
                return Err(self.err(
                    line_no,
                    format!(
                        "cannot extend closed inline table `{}`",
                        path[..=idx].join(".")
                    ),
                ));
            }
            let seg = &path[idx];
            let entry = cursor
                .entry(seg.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            let Value::Object(next_map) = entry else {
                return Err(self.err(
                    line_no,
                    format!(
                        "table `{}` conflicts with an existing string value",
                        path[..=idx].join(".")
                    ),
                ));
            };
            cursor = next_map;
        }
        Ok(())
    }

    fn parse(mut self) -> Result<Value, I18nError> {
        let mut current_table: Vec<String> = Vec::new();

        while self.pos < self.src.len() {
            self.skip_ws_and_comments();
            if self.pos >= self.src.len() {
                break;
            }

            if self.peek() == Some('[') {
                let line_no = self.line;
                if self.starts_with("[[") {
                    return Err(self.err(
                        line_no,
                        "TOML array-of-tables `[[...]]` is not supported in i18n catalogs",
                    ));
                }
                let _ = self.next_char(); // '['
                let table_path = self.parse_key_path()?;
                self.skip_horizontal_ws();
                if self.peek() != Some(']') {
                    return Err(self.err(line_no, "expected closing `]` for TOML table header"));
                }
                let _ = self.next_char(); // ']'
                self.ensure_table(&table_path, line_no)?;
                current_table = table_path;
                self.skip_rest_of_line()?;
                continue;
            }

            let line_no = self.line;
            let rel_key = self.parse_key_path()?;
            self.skip_horizontal_ws();
            if self.peek() != Some('=') {
                return Err(self.err(
                    line_no,
                    format!("expected `=` after key `{}`", rel_key.join(".")),
                ));
            }
            let _ = self.next_char(); // '='
            self.skip_horizontal_ws();

            let mut full_path = Vec::with_capacity(current_table.len() + rel_key.len());
            full_path.extend(current_table.iter().cloned());
            full_path.extend(rel_key);

            for idx in 1..full_path.len() {
                let prefix_key = full_path[..idx].join("\0");
                if self.inline_tables.contains(&prefix_key) {
                    return Err(self.err(
                        line_no,
                        format!(
                            "cannot add keys to inline table `{}`",
                            full_path[..idx].join(".")
                        ),
                    ));
                }
            }

            let is_top_version = full_path.len() == 1 && full_path[0] == "_version";
            let val = self.parse_value(&full_path, is_top_version)?;
            if val.is_object() {
                self.inline_tables.insert(full_path.join("\0"));
            }
            insert_nested_path(
                self.locale_label,
                CatalogFormat::Toml,
                line_no,
                &mut self.root,
                &full_path,
                val,
            )?;
            self.skip_rest_of_line()?;
        }

        Ok(Value::Object(self.root))
    }
}

fn parse_toml_value(locale_label: &str, raw_input: &str) -> Result<Value, I18nError> {
    let cleaned = normalize_newlines(raw_input);
    TomlParser::new(locale_label, &cleaned).parse()
}
