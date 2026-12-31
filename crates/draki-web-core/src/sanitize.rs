//! Pure-Rust HTML, SVG, URL, attribute, and CSS sanitization helpers for `draki-web-core`.

use crate::render::escape_attr;

const BLOCKED_HTML_TAGS: &[&str] = &[
    "script",
    "style",
    "iframe",
    "frame",
    "frameset",
    "object",
    "embed",
    "applet",
    "base",
    "meta",
    "link",
    "template",
    "noscript",
    "svg",
    "math",
    "foreignobject",
    "input",
    "dialog",
    "portal",
    "fencedframe",
    "select",
    "option",
    "optgroup",
    "textarea",
    "datalist",
];

const RAW_HTML_DROP_WITH_BODY_TAGS: &[&str] = &[
    "script",
    "style",
    "iframe",
    "frame",
    "frameset",
    "textarea",
    "object",
    "applet",
    "noscript",
    "template",
    "foreignobject",
    "svg",
    "math",
    "xmp",
    "noembed",
    "noframes",
    "plaintext",
    "title",
    "dialog",
    "portal",
    "fencedframe",
    "select",
    "option",
    "optgroup",
    "datalist",
];

const RAW_HTML_DROP_TAG_ONLY: &[&str] = &["embed", "base", "meta", "link", "input"];

/// `id` / `name` values that clobber `document` or `window` built-ins.
const DOM_CLOBBER_NAMES: &[&str] = &[
    "location",
    "cookie",
    "domain",
    "document",
    "forms",
    "body",
    "head",
    "window",
    "top",
    "parent",
    "self",
    "frames",
    "opener",
    "constructor",
    "prototype",
    "__proto__",
    "queryselector",
    "queryselectorall",
    "getelementbyid",
    "getelementsbyname",
    "getelementsbytagname",
    "getelementsbyclassname",
    "createelement",
    "write",
    "writeln",
    "innerhtml",
    "outerhtml",
    "textcontent",
    "children",
    "firstchild",
    "lastchild",
    "contentwindow",
    "contentdocument",
    "srcdoc",
    "attributes",
    "ownerdocument",
    "parentnode",
    "parentelement",
    "nodetype",
    "nodename",
    "tagname",
    "namespaceuri",
    "defaultview",
    "implementation",
    "documenturi",
    "referrer",
    "readystate",
    "all",
    "images",
    "links",
    "embeds",
    "plugins",
    "scripts",
    "anchors",
    "applets",
    "classname",
    "execcommand",
    "open",
    "close",
    "title",
    "url",
];

const RAWTEXT_NON_NESTING_TAGS: &[&str] = &[
    "script",
    "style",
    "iframe",
    "noscript",
    "textarea",
    "xmp",
    "noembed",
    "noframes",
    "title",
    "plaintext",
];

const SVG_DROP_WITH_BODY_TAGS: &[&str] = &[
    "script",
    "style",
    "iframe",
    "object",
    "applet",
    "noscript",
    "template",
    "foreignobject",
];

const ALLOWED_SVG_TAGS: &[&str] = &[
    "svg",
    "g",
    "defs",
    "symbol",
    "use",
    "title",
    "desc",
    "clippath",
    "mask",
    "pattern",
    "lineargradient",
    "radialgradient",
    "stop",
    "filter",
    "fegaussianblur",
    "feoffset",
    "feblend",
    "fecolormatrix",
    "fecomposite",
    "feflood",
    "femerge",
    "femergenode",
    "fedropshadow",
    "path",
    "circle",
    "ellipse",
    "rect",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textpath",
    "marker",
    "a",
    "image",
];

const SVG_URL_PRESENTATION_ATTRS: &[&str] = &[
    "filter",
    "clip-path",
    "mask",
    "fill",
    "stroke",
    "marker-start",
    "marker-mid",
    "marker-end",
    "cursor",
];

const BLOCKED_CSS_FUNCTIONS: &[&str] = &[
    "expression",
    "image-set",
    "-webkit-image-set",
    "-moz-image-set",
    "-o-image-set",
    "image",
    "src",
];

const SAFE_DATA_IMAGE_PREFIXES: &[&str] = &[
    "image/png;base64",
    "image/jpeg;base64",
    "image/jpg;base64",
    "image/gif;base64",
    "image/webp;base64",
    "image/avif;base64",
];

const MANAGED_HTML_ATTRS: &[&str] = &["data-draki-id", "id", "class", "style"];

const URL_ATTRS: &[&str] = &[
    "href",
    "src",
    "action",
    "formaction",
    "xlink:href",
    "poster",
    "cite",
    "background",
];

/// Sanitizes a URL attribute value, blocking executable schemes (`javascript:`, `vbscript:`,
/// `data:text/html`, `data:image/svg+xml`, `blob:`, etc.) and protocol-relative bypasses.
///
/// When `allow_data_image` is `true`, only raster `data:image/(png|jpeg|jpg|gif|webp|avif);base64,`
/// payloads with valid base64 characters are accepted.
pub(crate) fn sanitize_url(raw: &str, allow_data_image: bool) -> Option<String> {
    let stripped: String = raw.chars().filter(|c| !c.is_ascii_control()).collect();
    let cleaned = stripped.trim();
    if cleaned.is_empty() {
        return None;
    }

    if cleaned.starts_with("//") || cleaned.starts_with("/\\") || cleaned.starts_with('\\') {
        return None;
    }

    if cleaned.starts_with('/')
        || cleaned.starts_with("./")
        || cleaned.starts_with("../")
        || cleaned.starts_with('#')
        || cleaned.starts_with('?')
    {
        return Some(cleaned.to_string());
    }

    let first_delim = cleaned.find([':', '/', '?', '#']);
    let Some(colon_idx) = first_delim.filter(|&idx| cleaned.as_bytes()[idx] == b':') else {
        return Some(cleaned.to_string());
    };

    let scheme = cleaned[..colon_idx].to_ascii_lowercase();
    match scheme.as_str() {
        "http" | "https" | "mailto" | "tel" => Some(cleaned.to_string()),
        "data" if allow_data_image => {
            let rest = &cleaned[colon_idx + 1..];
            let (meta, payload) = rest.split_once(',')?;
            let meta_lower = meta.to_ascii_lowercase();
            if !SAFE_DATA_IMAGE_PREFIXES.contains(&meta_lower.as_str()) {
                return None;
            }
            if payload.is_empty()
                || !payload
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
            {
                return None;
            }
            Some(cleaned.to_string())
        }
        _ => None,
    }
}

/// Sanitizes an attribute value containing space-separated URLs (`ping`).
pub(crate) fn sanitize_url_list(raw: &str) -> Option<String> {
    let mut safe = Vec::new();
    for token in raw.split_whitespace() {
        safe.push(sanitize_url(token, false)?);
    }
    if safe.is_empty() {
        None
    } else {
        Some(safe.join(" "))
    }
}

/// Sanitizes an HTML `srcset` attribute by validating every comma-separated candidate URL
/// (including `data:image/*;base64,...` internal commas and comma-without-whitespace separators)
/// and strict width/density descriptors (`^[0-9]+(\.[0-9]+)?[wx]$`).
pub(crate) fn sanitize_srcset(raw: &str) -> Option<String> {
    let mut rest = raw.trim();
    if rest.is_empty() {
        return None;
    }

    let mut candidates = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return None;
        }

        let url_end = find_srcset_url_end(rest);
        let safe_url = sanitize_url(&rest[..url_end], true)?;
        rest = &rest[url_end..];

        if let Some(after_comma) = rest.strip_prefix(',') {
            candidates.push(safe_url);
            rest = after_comma;
            if rest.trim().is_empty() {
                return None;
            }
            continue;
        }

        rest = rest.trim_start();
        if rest.is_empty() {
            candidates.push(safe_url);
            break;
        }

        if let Some(after_comma) = rest.strip_prefix(',') {
            candidates.push(safe_url);
            rest = after_comma;
            if rest.trim().is_empty() {
                return None;
            }
            continue;
        }

        let (desc_raw, more) = match rest.split_once(',') {
            Some((d, after)) => (d.trim(), Some(after)),
            None => (rest.trim(), None),
        };
        if !is_valid_srcset_descriptor(desc_raw) {
            return None;
        }
        candidates.push(format!("{safe_url} {desc_raw}"));

        match more {
            Some(after_comma) => {
                rest = after_comma;
                if rest.trim().is_empty() {
                    return None;
                }
            }
            None => break,
        }
    }

    Some(candidates.join(", "))
}

fn find_srcset_url_end(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let is_data = bytes
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"data:"));
    let mut seen_data_comma = false;
    for (idx, &b) in bytes.iter().enumerate() {
        if b.is_ascii_whitespace() {
            return idx;
        }
        if b == b',' {
            if is_data && !seen_data_comma {
                seen_data_comma = true;
                continue;
            }
            return idx;
        }
    }
    bytes.len()
}

fn is_valid_srcset_descriptor(desc: &str) -> bool {
    let bytes = desc.as_bytes();
    let Some((&unit, num)) = bytes.split_last() else {
        return false;
    };
    if !matches!(unit, b'w' | b'x') || num.is_empty() {
        return false;
    }
    match num.iter().position(|&b| b == b'.') {
        Some(dot) => {
            let (int_part, rest) = num.split_at(dot);
            let frac_part = &rest[1..];
            !int_part.is_empty()
                && !frac_part.is_empty()
                && int_part.iter().all(u8::is_ascii_digit)
                && frac_part.iter().all(u8::is_ascii_digit)
        }
        None => num.iter().all(u8::is_ascii_digit),
    }
}

/// Validates and normalizes an HTML tag name, falling back to `"div"` for malformed or
/// dangerous/executable tags.
pub(crate) fn sanitize_html_tag(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty()
        || !trimmed
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || BLOCKED_HTML_TAGS.contains(&trimmed.as_str())
    {
        return "div".to_string();
    }
    trimmed
}

/// Validates an HTML attribute name for `format_open_tag`, rejecting invalid characters,
/// `on*` event handlers, `srcdoc`, and managed attributes (`data-draki-id`, `id`, `class`, `style`).
pub(crate) fn sanitize_attr_name(name: &str) -> Option<String> {
    if !is_valid_attr_token(name) {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("on")
        || lower == "srcdoc"
        || MANAGED_HTML_ATTRS.contains(&lower.as_str())
    {
        return None;
    }
    Some(lower)
}

pub(crate) fn is_url_attr(lower_attr: &str) -> bool {
    URL_ATTRS.contains(&lower_attr)
}

/// Validates a CSS property name against standard identifiers or non-empty `--*` custom properties.
pub(crate) fn is_valid_css_property_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let is_ident_tail = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-';
    if let Some(rest) = bytes.strip_prefix(b"--") {
        !rest.is_empty() && rest.iter().all(is_ident_tail)
    } else {
        bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.iter().all(is_ident_tail)
    }
}

/// Validates a CSS property value against rule-breakout, backslash-escape obfuscation,
/// comment/tag breakout, unsafe CSS functions (`expression`, `image-set`, `image`, `src`),
/// and unsafe `url(...)` payloads.
pub(crate) fn is_safe_css_value(value: &str) -> bool {
    is_safe_css_value_inner(value, false)
}

fn is_safe_css_value_inner(value: &str, local_fragments_only: bool) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed
        .chars()
        .any(|c| matches!(c, '{' | '}' | ';' | '\\') || c.is_ascii_control())
    {
        return false;
    }
    if trimmed.contains("/*") || trimmed.contains("*/") || trimmed.contains("</") {
        return false;
    }

    let lower = trimmed.to_ascii_lowercase();
    if BLOCKED_CSS_FUNCTIONS
        .iter()
        .any(|func| contains_css_function(&lower, func))
    {
        return false;
    }
    if !check_css_urls(&lower, local_fragments_only) {
        return false;
    }
    true
}

/// Sanitizes an inline CSS `style` attribute value by keeping only valid, safe declarations.
fn sanitize_inline_css_inner(raw: &str, local_fragments_only: bool) -> String {
    let mut safe = Vec::new();
    for decl in raw.split(';') {
        let Some((name, val)) = decl.split_once(':') else {
            continue;
        };
        let prop = name.trim();
        let value = val.trim();
        if is_valid_css_property_name(prop) && is_safe_css_value_inner(value, local_fragments_only)
        {
            safe.push(format!("{prop}: {value}"));
        }
    }
    safe.join("; ")
}

/// Sanitizes raw HTML markup, stripping executable tags, event handler attributes, `srcdoc`,
/// unsafe URLs, and unsafe inline CSS while preserving safe semantic markup.
pub(crate) fn sanitize_raw_html(html: &str) -> String {
    sanitize_markup(html, MarkupMode::Html)
}

/// Sanitizes SVG markup, stripping executable tags (`script`, `foreignObject`, `iframe`, `style`),
/// `on*` attributes, `srcdoc`, and unsafe `href`/`xlink:href`/presentation `url(...)` values
/// while preserving safe SVG elements.
pub(crate) fn sanitize_svg_markup(markup: &str) -> String {
    sanitize_markup(markup, MarkupMode::Svg)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MarkupMode {
    Html,
    Svg,
}

fn is_valid_attr_token(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_' | b':'))
}

fn contains_css_function(lower: &str, func_name: &str) -> bool {
    let mut rest = lower;
    while let Some(idx) = rest.find(func_name) {
        let before_ok = idx == 0
            || !rest.as_bytes()[idx - 1].is_ascii_alphanumeric()
                && rest.as_bytes()[idx - 1] != b'-'
                && rest.as_bytes()[idx - 1] != b'_';
        let after = &rest[idx + func_name.len()..];
        if before_ok && after.trim_start().starts_with('(') {
            return true;
        }
        rest = after;
    }
    false
}

/// Validates every CSS `url(...)` call in `lower`. When `local_fragments_only` is `true`,
/// every `url(...)` target must be a local `#fragment` reference.
fn check_css_urls(lower: &str, local_fragments_only: bool) -> bool {
    let mut rest = lower;
    while let Some(idx) = rest.find("url") {
        let before_ok = idx == 0
            || !rest.as_bytes()[idx - 1].is_ascii_alphanumeric()
                && rest.as_bytes()[idx - 1] != b'-'
                && rest.as_bytes()[idx - 1] != b'_';
        let after_url = &rest[idx + 3..];
        let trimmed_after = after_url.trim_start();
        if before_ok && let Some(inside) = trimmed_after.strip_prefix('(') {
            let Some(close_idx) = inside.find(')') else {
                return false;
            };
            let arg = inside[..close_idx].trim();
            let unquoted = strip_matching_quotes(arg).trim();
            let Some(safe_url) = sanitize_url(unquoted, false) else {
                return false;
            };
            if local_fragments_only && (!safe_url.starts_with('#') || safe_url.len() <= 1) {
                return false;
            }
            rest = &inside[close_idx + 1..];
            continue;
        }
        rest = after_url;
    }
    true
}

fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn sanitize_markup(input: &str, mode: MarkupMode) -> String {
    let len = input.len();
    let mut out = String::with_capacity(len);
    let mut pos = 0;
    let mut svg_depth: usize = 0;

    while pos < len {
        let Some(rel_lt) = input[pos..].find('<') else {
            out.push_str(&input[pos..]);
            break;
        };
        out.push_str(&input[pos..pos + rel_lt]);
        pos += rel_lt;

        if let Some(after_special) = skip_special_markup(input, pos) {
            pos = after_special;
            continue;
        }

        if input[pos..].starts_with("</") {
            match parse_close_tag(input, pos) {
                Some((tag_name, next_pos)) => {
                    let lower = tag_name.to_ascii_lowercase();
                    let allowed_here = is_allowed_markup_tag(&lower, mode)
                        && !(mode == MarkupMode::Svg
                            && svg_depth == 0
                            && matches!(lower.as_str(), "title" | "desc"));
                    if allowed_here {
                        let emitted = match mode {
                            MarkupMode::Html => lower.clone(),
                            MarkupMode::Svg => tag_name.to_string(),
                        };
                        out.push_str("</");
                        out.push_str(&emitted);
                        out.push('>');
                    }
                    if mode == MarkupMode::Svg && lower == "svg" {
                        svg_depth = svg_depth.saturating_sub(1);
                    }
                    pos = next_pos;
                }
                None => {
                    out.push_str("&lt;");
                    pos += 1;
                }
            }
            continue;
        }

        match parse_open_tag(input, pos) {
            OpenTagParse::Parsed {
                tag_name,
                attrs,
                self_closing,
                next_pos,
            } => {
                let lower = tag_name.to_ascii_lowercase();
                pos = next_pos;

                if mode == MarkupMode::Svg
                    && svg_depth == 0
                    && matches!(lower.as_str(), "title" | "desc")
                {
                    if !self_closing {
                        pos = skip_element_body(input, pos, &lower);
                    }
                    continue;
                }

                if is_drop_with_body_tag(&lower, mode) {
                    let honors_self_closing = self_closing
                        && (mode == MarkupMode::Svg
                            || matches!(lower.as_str(), "svg" | "math" | "foreignobject"));
                    if !honors_self_closing {
                        pos = skip_element_body(input, pos, &lower);
                    }
                    continue;
                }

                if !is_allowed_markup_tag(&lower, mode) {
                    continue;
                }

                if mode == MarkupMode::Svg && lower == "svg" && !self_closing {
                    svg_depth += 1;
                }

                let emitted_tag = match mode {
                    MarkupMode::Html => lower.clone(),
                    MarkupMode::Svg => tag_name.to_string(),
                };
                out.push('<');
                out.push_str(&emitted_tag);
                emit_sanitized_attrs(&mut out, &lower, attrs, mode);
                if self_closing {
                    out.push_str("/>");
                } else {
                    out.push('>');
                }
            }
            OpenTagParse::StrayLt => {
                out.push_str("&lt;");
                pos += 1;
            }
            OpenTagParse::IncompleteAtEof => {
                break;
            }
        }
    }

    out
}

fn skip_special_markup(input: &str, pos: usize) -> Option<usize> {
    let tail = &input[pos..];
    let len = input.len();
    for (prefix, end_marker) in [
        ("<!--", "-->"),
        ("<![CDATA[", "]]>"),
        ("<?", "?>"),
        ("<!", ">"),
    ] {
        if tail.starts_with(prefix) {
            let search_from = pos + prefix.len();
            return Some(match input[search_from..].find(end_marker) {
                Some(end) => search_from + end + end_marker.len(),
                None => len,
            });
        }
    }
    None
}

fn emit_sanitized_attrs(
    out: &mut String,
    lower_tag: &str,
    attrs: Vec<(String, String)>,
    mode: MarkupMode,
) {
    for (raw_name, raw_val) in attrs {
        if !is_valid_attr_token(&raw_name) {
            continue;
        }
        let lower_attr = raw_name.to_ascii_lowercase();
        if lower_attr.starts_with("on")
            || lower_attr == "srcdoc"
            || lower_attr == "data-draki-id"
            || (mode == MarkupMode::Html && lower_attr == "formaction")
        {
            continue;
        }
        let emitted_attr = match mode {
            MarkupMode::Html => lower_attr.clone(),
            MarkupMode::Svg => raw_name,
        };
        let decoded = decode_html_entities(&raw_val);

        if is_url_attr(&lower_attr) {
            let allow_data_image =
                mode == MarkupMode::Html && lower_tag == "img" && lower_attr == "src";
            let Some(safe_url) = sanitize_url(&decoded, allow_data_image) else {
                continue;
            };
            if mode == MarkupMode::Svg && lower_tag == "use" && !safe_url.starts_with('#') {
                continue;
            }
            push_escaped_attr(out, &emitted_attr, &safe_url);
            continue;
        }

        if mode == MarkupMode::Svg && SVG_URL_PRESENTATION_ATTRS.contains(&lower_attr.as_str()) {
            let lower_val = decoded.to_ascii_lowercase();
            if is_safe_css_value(&decoded) && check_css_urls(&lower_val, true) {
                push_escaped_attr(out, &emitted_attr, &decoded);
            }
            continue;
        }

        if lower_attr == "srcset" {
            if let Some(safe_srcset) = sanitize_srcset(&decoded) {
                push_escaped_attr(out, &emitted_attr, &safe_srcset);
            }
            continue;
        }

        if lower_attr == "ping" {
            if let Some(safe_ping) = sanitize_url_list(&decoded) {
                push_escaped_attr(out, &emitted_attr, &safe_ping);
            }
            continue;
        }

        if lower_attr == "style" {
            let local_only = mode == MarkupMode::Svg;
            let safe_css = sanitize_inline_css_inner(&decoded, local_only);
            if !safe_css.is_empty() {
                push_escaped_attr(out, "style", &safe_css);
            }
            continue;
        }

        if mode == MarkupMode::Html
            && matches!(lower_attr.as_str(), "id" | "name")
            && is_dom_clobber_value(&decoded)
        {
            continue;
        }

        push_escaped_attr(out, &emitted_attr, &decoded);
    }
}

fn push_escaped_attr(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    out.push_str(&escape_attr(value));
    out.push('"');
}

fn is_dom_clobber_value(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if DOM_CLOBBER_NAMES.contains(&lower.as_str()) {
        return true;
    }
    let handler_like = lower.starts_with("on")
        && lower.len() > 2
        && lower
            .chars()
            .nth(2)
            .is_some_and(|c| c.is_ascii_alphabetic());
    handler_like
        || lower.contains('<')
        || lower.contains('>')
        || lower.contains('"')
        || lower.contains('\'')
}

fn is_drop_with_body_tag(lower_tag: &str, mode: MarkupMode) -> bool {
    match mode {
        MarkupMode::Html => RAW_HTML_DROP_WITH_BODY_TAGS.contains(&lower_tag),
        MarkupMode::Svg => SVG_DROP_WITH_BODY_TAGS.contains(&lower_tag),
    }
}

fn is_allowed_markup_tag(lower_tag: &str, mode: MarkupMode) -> bool {
    match mode {
        MarkupMode::Html => {
            !RAW_HTML_DROP_WITH_BODY_TAGS.contains(&lower_tag)
                && !RAW_HTML_DROP_TAG_ONLY.contains(&lower_tag)
                && !BLOCKED_HTML_TAGS.contains(&lower_tag)
        }
        MarkupMode::Svg => ALLOWED_SVG_TAGS.contains(&lower_tag),
    }
}

fn parse_close_tag(input: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    let mut idx = start + 2;
    let name_start = idx;
    if !bytes.get(idx).is_some_and(u8::is_ascii_alphabetic) {
        return None;
    }
    while idx < bytes.len()
        && (bytes[idx].is_ascii_alphanumeric() || matches!(bytes[idx], b'-' | b':'))
    {
        idx += 1;
    }
    let name = &input[name_start..idx];
    match bytes.get(idx) {
        Some(&b'>') => Some((name, idx + 1)),
        Some(&b) if b.is_ascii_whitespace() || b == b'/' => {
            let gt_offset = input[idx..].find('>')?;
            Some((name, idx + gt_offset + 1))
        }
        _ => None,
    }
}

enum OpenTagParse<'a> {
    Parsed {
        tag_name: &'a str,
        attrs: Vec<(String, String)>,
        self_closing: bool,
        next_pos: usize,
    },
    StrayLt,
    IncompleteAtEof,
}

fn parse_open_tag(input: &str, start: usize) -> OpenTagParse<'_> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut idx = start + 1;
    if !bytes.get(idx).is_some_and(u8::is_ascii_alphabetic) {
        return OpenTagParse::StrayLt;
    }
    let name_start = idx;
    while idx < len && (bytes[idx].is_ascii_alphanumeric() || matches!(bytes[idx], b'-' | b':')) {
        idx += 1;
    }
    let tag_name = &input[name_start..idx];
    let mut attrs = Vec::new();
    let mut self_closing = false;

    loop {
        while idx < len && (bytes[idx].is_ascii_whitespace() || bytes[idx] == b'/') {
            if bytes[idx] == b'/' && bytes.get(idx + 1) == Some(&b'>') {
                self_closing = true;
                return OpenTagParse::Parsed {
                    tag_name,
                    attrs,
                    self_closing,
                    next_pos: idx + 2,
                };
            }
            idx += 1;
        }
        if idx >= len {
            return OpenTagParse::IncompleteAtEof;
        }
        if bytes[idx] == b'>' {
            return OpenTagParse::Parsed {
                tag_name,
                attrs,
                self_closing,
                next_pos: idx + 1,
            };
        }
        if bytes[idx] == b'<' {
            return OpenTagParse::StrayLt;
        }

        let attr_start = idx;
        while idx < len
            && !bytes[idx].is_ascii_whitespace()
            && !matches!(bytes[idx], b'=' | b'>' | b'/' | b'<')
        {
            idx += 1;
        }
        if idx == attr_start {
            idx += 1;
            continue;
        }
        let attr_name = input[attr_start..idx].to_string();

        while idx < len && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }

        let attr_val = if bytes.get(idx) == Some(&b'=') {
            idx += 1;
            while idx < len && bytes[idx].is_ascii_whitespace() {
                idx += 1;
            }
            if idx >= len {
                return OpenTagParse::IncompleteAtEof;
            }
            match bytes[idx] {
                b'"' | b'\'' => {
                    let quote = bytes[idx];
                    idx += 1;
                    let val_start = idx;
                    while idx < len && bytes[idx] != quote {
                        idx += 1;
                    }
                    if idx >= len {
                        return OpenTagParse::IncompleteAtEof;
                    }
                    let val = input[val_start..idx].to_string();
                    idx += 1;
                    val
                }
                _ => {
                    let val_start = idx;
                    while idx < len
                        && !bytes[idx].is_ascii_whitespace()
                        && !matches!(bytes[idx], b'>' | b'<')
                    {
                        if bytes[idx] == b'/' && bytes.get(idx + 1) == Some(&b'>') {
                            break;
                        }
                        idx += 1;
                    }
                    input[val_start..idx].to_string()
                }
            }
        } else {
            String::new()
        };

        attrs.push((attr_name, attr_val));
    }
}

fn skip_element_body(input: &str, start: usize, lower_tag: &str) -> usize {
    let len = input.len();
    if lower_tag == "plaintext" {
        return len;
    }
    let nestable = !RAWTEXT_NON_NESTING_TAGS.contains(&lower_tag);
    let mut depth = 1usize;
    let mut pos = start;

    while pos < len {
        let Some(rel_lt) = input[pos..].find('<') else {
            return len;
        };
        pos += rel_lt;

        if nestable && let Some(after_special) = skip_special_markup(input, pos) {
            pos = after_special;
            continue;
        }

        if input[pos..].starts_with("</")
            && let Some((close_name, next_pos)) = parse_close_tag(input, pos)
            && close_name.eq_ignore_ascii_case(lower_tag)
        {
            depth -= 1;
            pos = next_pos;
            if depth == 0 {
                return pos;
            }
            continue;
        }

        if nestable {
            match parse_open_tag(input, pos) {
                OpenTagParse::Parsed {
                    tag_name,
                    self_closing,
                    next_pos,
                    ..
                } => {
                    if tag_name.eq_ignore_ascii_case(lower_tag) && !self_closing {
                        depth += 1;
                    }
                    pos = next_pos;
                    continue;
                }
                OpenTagParse::IncompleteAtEof => return len,
                OpenTagParse::StrayLt => {}
            }
        }

        pos += 1;
    }

    len
}

fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut pos = 0;

    while pos < len {
        if bytes[pos] != b'&' {
            let next_amp = input[pos..].find('&').map_or(len, |i| pos + i);
            out.push_str(&input[pos..next_amp]);
            pos = next_amp;
            continue;
        }

        if let Some((decoded, next_pos)) = parse_entity(input, pos) {
            out.push(decoded);
            pos = next_pos;
        } else {
            out.push('&');
            pos += 1;
        }
    }
    out
}

fn parse_entity(input: &str, start: usize) -> Option<(char, usize)> {
    let rest = &input[start + 1..];
    if let Some(num) = rest.strip_prefix('#') {
        let (radix, digits_str, prefix_len) =
            if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                (16u32, hex, 3usize)
            } else {
                (10u32, num, 2usize)
            };
        let digit_count = digits_str
            .bytes()
            .take_while(|b| {
                if radix == 16 {
                    b.is_ascii_hexdigit()
                } else {
                    b.is_ascii_digit()
                }
            })
            .count();
        if digit_count == 0 {
            return None;
        }
        let code = u32::from_str_radix(&digits_str[..digit_count], radix).ok()?;
        let ch = char::from_u32(code).unwrap_or('\u{FFFD}');
        let mut next = start + prefix_len + digit_count;
        if input.as_bytes().get(next) == Some(&b';') {
            next += 1;
        }
        return Some((ch, next));
    }

    let semi_idx = rest.find(';')?;
    if semi_idx == 0 || semi_idx > 12 {
        return None;
    }
    let name = &rest[..semi_idx];
    let ch = match name.to_ascii_lowercase().as_str() {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "colon" => ':',
        "tab" => '\t',
        "newline" => '\n',
        "sol" => '/',
        "bsol" => '\\',
        "lpar" => '(',
        "rpar" => ')',
        _ => return None,
    };
    Some((ch, start + 1 + semi_idx + 1))
}
