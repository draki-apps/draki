use std::str::FromStr;

use derive_more::Display;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::I18nError;

const RTL_LANGUAGES: &[&str] = &[
    "ar", "he", "fa", "ur", "ps", "sd", "yi", "ug", "dv", "ckb", "iw", "ji",
];
const RTL_SCRIPTS: &[&str] = &["Arab", "Hebr", "Syrc", "Thaa", "Nkoo", "Adlm"];
const ZH_HANT_REGIONS: &[&str] = &["TW", "HK", "MO"];
const ZH_HANS_REGIONS: &[&str] = &["CN", "SG", "MY"];

/// Layout text direction associated with a locale.
#[derive(Debug, Display, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[display("{}", self.as_str())]
#[serde(rename_all = "lowercase")]
pub enum TextDirection {
    #[default]
    Ltr,
    Rtl,
}

impl TextDirection {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }

    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::Rtl)
    }
}

/// Validated, canonicalized BCP-47 language tag (e.g. `en-US`, `zh-Hant-TW`, `ar`).
#[derive(Debug, Display, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[display("{}", self.canonical)]
pub struct Locale {
    canonical: String,
    language: String,
    script: Option<String>,
    region: Option<String>,
    subtags: Vec<String>,
}

impl Locale {
    /// Parses and canonicalizes a BCP-47 locale tag, accepting `-` or `_` separators.
    pub fn parse(raw: &str) -> Result<Self, I18nError> {
        if raw.is_empty() {
            return Err(invalid_locale(raw, "locale tag must not be empty"));
        }
        if raw != raw.trim() {
            return Err(invalid_locale(
                raw,
                "locale tag must not have leading or trailing whitespace",
            ));
        }
        if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(invalid_locale(
                raw,
                "locale tag must not contain whitespace or control characters",
            ));
        }

        let parts: Vec<&str> = raw.split(['-', '_']).collect();
        if parts.iter().any(|p| p.is_empty()) {
            return Err(invalid_locale(raw, "locale tag contains an empty subtag"));
        }

        let primary = parts[0];
        if !(2..=8).contains(&primary.len()) || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err(invalid_locale(
                raw,
                "primary language subtag must be 2 to 8 ASCII letters",
            ));
        }
        let language = primary.to_ascii_lowercase();

        let mut canonical_subtags = Vec::with_capacity(parts.len());
        canonical_subtags.push(language.clone());

        let mut script: Option<String> = None;
        let mut region: Option<String> = None;
        let mut idx = 1usize;

        if language.len() <= 3
            && idx < parts.len()
            && parts[idx].len() == 3
            && parts[idx].bytes().all(|b| b.is_ascii_alphabetic())
        {
            canonical_subtags.push(parts[idx].to_ascii_lowercase());
            idx += 1;
        }

        if idx < parts.len()
            && parts[idx].len() == 4
            && parts[idx].bytes().all(|b| b.is_ascii_alphabetic())
        {
            let formatted = titlecase_ascii(parts[idx]);
            script = Some(formatted.clone());
            canonical_subtags.push(formatted);
            idx += 1;
        }

        if idx < parts.len() && is_region_subtag(parts[idx]) {
            let formatted = parts[idx].to_ascii_uppercase();
            region = Some(formatted.clone());
            canonical_subtags.push(formatted);
            idx += 1;
        }

        parse_trailing_subtags(raw, &parts[idx..], &mut canonical_subtags)?;

        let canonical = canonical_subtags.join("-");
        Ok(Self {
            canonical,
            language,
            script,
            region,
            subtags: canonical_subtags,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.canonical
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn script(&self) -> Option<&str> {
        self.script.as_deref()
    }

    pub fn region(&self) -> Option<&str> {
        self.region.as_deref()
    }

    /// Infers default [`TextDirection`] from the script subtag (if explicit) or primary language.
    pub fn default_direction(&self) -> TextDirection {
        if let Some(script) = &self.script {
            return if RTL_SCRIPTS.contains(&script.as_str()) {
                TextDirection::Rtl
            } else {
                TextDirection::Ltr
            };
        }
        if RTL_LANGUAGES.contains(&self.language.as_str()) {
            return TextDirection::Rtl;
        }
        TextDirection::Ltr
    }

    /// Generates an ordered, deduplicated BCP-47 prefix truncation fallback chain, optionally
    /// appending fallbacks for `default_locale`.
    pub fn fallback_chain(&self, default_locale: Option<&Locale>) -> Vec<Locale> {
        let mut chain = Vec::new();
        push_truncations(self, &mut chain);
        if let Some(default) = default_locale {
            push_truncations(default, &mut chain);
        }
        chain
    }

    /// Generates an extended catalog lookup & negotiation chain that inserts `<language>-<region>`
    /// (e.g. `zh-CN` for `zh-Hans-CN`) ahead of bare `<language>` (`zh`) when both script and
    /// region subtags are present.
    pub fn extended_lookup_chain(&self, default_locale: Option<&Locale>) -> Vec<Locale> {
        let mut chain = Vec::new();
        push_extended_truncations(self, &mut chain);
        if let Some(default) = default_locale {
            push_extended_truncations(default, &mut chain);
        }
        chain
    }
}

/// Normalizes an OS / POSIX locale string (e.g. `zh_CN.UTF-8`, `en_US@euro`, `C.UTF-8`)
/// into a canonical BCP-47 locale tag, returning `None` for `"C"`, `"POSIX"`, or malformed tags.
pub fn normalize_posix_locale_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("c")
        || trimmed.eq_ignore_ascii_case("posix")
    {
        return None;
    }
    let without_encoding = trimmed.split(['.', '@']).next().unwrap_or(trimmed).trim();
    if without_encoding.is_empty()
        || without_encoding.eq_ignore_ascii_case("c")
        || without_encoding.eq_ignore_ascii_case("posix")
    {
        return None;
    }
    Locale::parse(without_encoding)
        .ok()
        .map(|loc| loc.as_str().to_string())
}

fn inferred_chinese_script(locale: &Locale) -> Option<&'static str> {
    if locale.language() != "zh" {
        return None;
    }
    match locale.script() {
        Some("Hans") => return Some("Hans"),
        Some("Hant") => return Some("Hant"),
        _ => {}
    }
    if let Some(region) = locale.region() {
        if ZH_HANT_REGIONS.contains(&region) {
            return Some("Hant");
        }
        if ZH_HANS_REGIONS.contains(&region) {
            return Some("Hans");
        }
    }
    None
}

fn match_single_locale(target: &Locale, available: &[Locale]) -> Option<Locale> {
    for candidate in target.extended_lookup_chain(None) {
        if let Some(found) = available.iter().find(|avail| *avail == &candidate) {
            return Some(found.clone());
        }
    }

    if let (Some(script), Some(region)) = (target.script(), target.region())
        && let Some(found) = available.iter().find(|avail| {
            avail.language() == target.language()
                && avail.script() == Some(script)
                && avail.region() == Some(region)
        })
    {
        return Some(found.clone());
    }

    if let Some(region) = target.region()
        && let Some(found) = available
            .iter()
            .find(|avail| avail.language() == target.language() && avail.region() == Some(region))
    {
        return Some(found.clone());
    }

    if let Some(script) = target.script()
        && let Some(found) = available
            .iter()
            .find(|avail| avail.language() == target.language() && avail.script() == Some(script))
    {
        return Some(found.clone());
    }

    if let Some(zh_script) = inferred_chinese_script(target)
        && let Some(found) = available
            .iter()
            .find(|avail| inferred_chinese_script(avail) == Some(zh_script))
    {
        return Some(found.clone());
    }

    available
        .iter()
        .find(|avail| avail.language() == target.language())
        .cloned()
}

/// Negotiates the best supported catalog [`Locale`] across an ordered list of preferred BCP-47
/// or POSIX locale tags.
pub fn negotiate_locales<S: AsRef<str>>(
    preferred: &[S],
    available: &[Locale],
    fallback: &Locale,
) -> Locale {
    if available.is_empty() {
        return fallback.clone();
    }
    for raw in preferred {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("system")
            || trimmed.eq_ignore_ascii_case("auto")
        {
            continue;
        }
        let Some(target) =
            normalize_posix_locale_tag(trimmed).and_then(|tag| Locale::parse(&tag).ok())
        else {
            continue;
        };
        if let Some(matched) = match_single_locale(&target, available) {
            return matched;
        }
    }
    fallback.clone()
}

/// Negotiates the best supported catalog [`Locale`] for a raw user preference or OS locale string.
///
/// Walks the requested locale's extended BCP-47 fallback chain against `available`
/// (`zh-Hans-CN` -> `zh-Hans` -> `zh-CN` -> `zh`, `en_US.UTF-8` -> `en-US` -> `en`), then
/// matches script/region/Chinese-script-affinity siblings, primary-language siblings, and finally
/// returns `fallback`.
pub fn negotiate_locale(requested: &str, available: &[Locale], fallback: &Locale) -> Locale {
    negotiate_locales(&[requested], available, fallback)
}

impl FromStr for Locale {
    type Err = I18nError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl AsRef<str> for Locale {
    fn as_ref(&self) -> &str {
        &self.canonical
    }
}

impl Serialize for Locale {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.canonical)
    }
}

impl<'de> Deserialize<'de> for Locale {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

fn parse_trailing_subtags(
    raw: &str,
    trailing: &[&str],
    out: &mut Vec<String>,
) -> Result<(), I18nError> {
    let mut in_extension = false;
    let mut in_private_use = false;
    let mut expect_extension_value = false;

    for (idx, part) in trailing.iter().enumerate() {
        if !(1..=8).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(invalid_locale(
                raw,
                "subtags must be 1 to 8 ASCII alphanumeric characters",
            ));
        }
        if in_private_use {
            out.push(part.to_ascii_lowercase());
        } else if expect_extension_value {
            if part.len() < 2 {
                return Err(invalid_locale(
                    raw,
                    "extension singleton must be followed by a 2 to 8 character subtag",
                ));
            }
            expect_extension_value = false;
            out.push(part.to_ascii_lowercase());
        } else if part.len() == 1 {
            if idx + 1 >= trailing.len() {
                return Err(invalid_locale(
                    raw,
                    "singleton extension or private-use subtag must be followed by a value",
                ));
            }
            let lower = part.to_ascii_lowercase();
            if lower == "x" {
                in_private_use = true;
            } else {
                in_extension = true;
                expect_extension_value = true;
            }
            out.push(lower);
        } else if in_extension || is_variant_subtag(part) {
            out.push(part.to_ascii_lowercase());
        } else {
            return Err(invalid_locale(
                raw,
                "unexpected or malformed subtag in BCP-47 tag",
            ));
        }
    }
    Ok(())
}

fn is_dangling_singleton_prefix(subtags: &[String], len: usize) -> bool {
    let last_idx = len - 1;
    if subtags[last_idx].len() != 1 {
        return false;
    }
    // Inside private-use (`-x-...`), 1-char subtags after `x` are valid values, not singletons.
    !subtags[1..last_idx].iter().any(|s| s == "x")
}

fn push_truncations(locale: &Locale, out: &mut Vec<Locale>) {
    for len in (1..=locale.subtags.len()).rev() {
        if is_dangling_singleton_prefix(&locale.subtags, len) {
            continue;
        }
        let candidate_str = locale.subtags[..len].join("-");
        if let Ok(candidate) = Locale::parse(&candidate_str)
            && !out.contains(&candidate)
        {
            out.push(candidate);
        }
    }
}

fn push_extended_truncations(locale: &Locale, out: &mut Vec<Locale>) {
    for len in (2..=locale.subtags.len()).rev() {
        if is_dangling_singleton_prefix(&locale.subtags, len) {
            continue;
        }
        let candidate_str = locale.subtags[..len].join("-");
        if let Ok(candidate) = Locale::parse(&candidate_str)
            && !out.contains(&candidate)
        {
            out.push(candidate);
        }
    }
    if locale.script.is_some()
        && let Some(region) = &locale.region
    {
        let lang_region = format!("{}-{region}", locale.language);
        if let Ok(candidate) = Locale::parse(&lang_region)
            && !out.contains(&candidate)
        {
            out.push(candidate);
        }
    }
    if let Ok(primary) = Locale::parse(&locale.language)
        && !out.contains(&primary)
    {
        out.push(primary);
    }
}

fn titlecase_ascii(subtag: &str) -> String {
    let mut chars = subtag.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(subtag.len());
    out.push(first.to_ascii_uppercase());
    for ch in chars {
        out.push(ch.to_ascii_lowercase());
    }
    out
}

fn is_region_subtag(subtag: &str) -> bool {
    (subtag.len() == 2 && subtag.bytes().all(|b| b.is_ascii_alphabetic()))
        || (subtag.len() == 3 && subtag.bytes().all(|b| b.is_ascii_digit()))
}

fn is_variant_subtag(subtag: &str) -> bool {
    (5..=8).contains(&subtag.len()) || (subtag.len() == 4 && subtag.as_bytes()[0].is_ascii_digit())
}

fn invalid_locale(raw: &str, reason: &str) -> I18nError {
    I18nError::InvalidLocale {
        raw: raw.to_string(),
        reason: reason.to_string(),
    }
}
