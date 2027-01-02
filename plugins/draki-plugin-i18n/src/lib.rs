//! Dynamic runtime and compile-time internationalization (`i18n`) plugin for Draki.

mod catalog_format;
mod engine;
mod error;
mod format;
mod locale;
mod plural;
#[cfg(test)]
mod tests;

use std::path::Path;

use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, BootContext, DrakiPlugin, EngineKind, PluginError, SystemEvent,
    TargetPlatform,
};
use serde_json::Value;

pub use catalog_format::CatalogFormat;
pub use engine::{
    CatalogDiagnostics, CatalogFileLoader, DiscoveredLocaleFile, DummyI18nEventListener,
    FsCatalogLoader, I18nEngine, I18nEvent, I18nEventListener, MissingKeyPolicy,
    MockIoCatalogLoader, PLUGIN_NAME, PlaceholderMismatch, detect_web_locales,
};
pub use error::I18nError;
pub use format::{
    FormatValue, extract_placeholders, format_args_vec, format_template, format_template_owned,
    validate_template,
};
pub use locale::{
    Locale, TextDirection, negotiate_locale, negotiate_locales, normalize_posix_locale_tag,
};
pub use plural::{PluralCategory, plural_category};

/// Embeds standalone external locale catalog files (`.json`, `.yml`, `.yaml`, `.toml`) at compile
/// time via `include_str!(...)` into a validated [`I18nEngine`].
///
/// # Example
/// ```ignore
/// let engine = draki_plugin_i18n::include_i18n_engine!(
///     default = "en",
///     "en" => "../locales/en.json",
///     "zh-CN" => "../locales/zh-CN.json",
/// )?;
/// ```
#[macro_export]
macro_rules! include_i18n_engine {
    (
        default = $default_locale:expr,
        $(allow_partial = $allow_partial:expr,)?
        $(
            $locale:literal => $path:literal
        ),+ $(,)?
    ) => {{
        (|| -> ::std::result::Result<$crate::I18nEngine, $crate::I18nError> {
            let engine = $crate::I18nEngine::new($default_locale)?;
            let mut __seen_locales = ::std::collections::BTreeMap::<$crate::Locale, &'static str>::new();
            $(
                let parsed_locale = $crate::Locale::parse($locale)?;
                if let ::std::option::Option::Some(prev_raw) =
                    __seen_locales.insert(parsed_locale.clone(), $locale)
                {
                    return ::std::result::Result::Err($crate::I18nError::CatalogFormat {
                        locale: parsed_locale.as_str().to_string(),
                        reason: ::std::format!(
                            "duplicate locale entries `{}` and `{}` in include_locales! both canonicalize to `{}`",
                            prev_raw,
                            $locale,
                            parsed_locale
                        ),
                    });
                }
                let format = $crate::CatalogFormat::from_path(::std::path::Path::new($path))
                    .ok_or_else(|| $crate::I18nError::CatalogFormat {
                        locale: parsed_locale.as_str().to_string(),
                        reason: ::std::format!("unsupported catalog file extension on `{}`", $path),
                    })?;
                engine.load_catalog_str(parsed_locale.as_str(), format, include_str!($path))?;
            )+
            let allow_partial = false $(|| $allow_partial)?;
            engine.validate_catalogs(allow_partial)?;
            ::std::result::Result::Ok(engine)
        })()
    }};
    (
        default = $default_locale:expr,
        $(allow_partial = $allow_partial:expr,)?
        shared = $shared_path:literal $(,)?
    ) => {{
        (|| -> ::std::result::Result<$crate::I18nEngine, $crate::I18nError> {
            let engine = $crate::I18nEngine::new($default_locale)?;
            let format = $crate::CatalogFormat::from_path(::std::path::Path::new($shared_path))
                .ok_or_else(|| $crate::I18nError::CatalogFormat {
                    locale: "shared".to_string(),
                    reason: ::std::format!("unsupported catalog file extension on `{}`", $shared_path),
                })?;
            engine.load_shared_catalog_str(format, include_str!($shared_path))?;
            let allow_partial = false $(|| $allow_partial)?;
            engine.validate_catalogs(allow_partial)?;
            ::std::result::Result::Ok(engine)
        })()
    }};
}

/// Embeds standalone external locale catalog files (`.json`, `.yml`, `.yaml`, `.toml`) at compile
/// time via `include_str!(...)` into a ready-to-register [`I18nPlugin`].
///
/// # Example
/// ```ignore
/// let i18n_plugin = draki_plugin_i18n::include_locales!(
///     default = "en",
///     "en" => "../locales/en.yml",
///     "zh-CN" => "../locales/zh-CN.yml",
/// )?;
/// ```
#[macro_export]
macro_rules! include_locales {
    ($($tt:tt)+) => {{
        $crate::include_i18n_engine!($($tt)+).map($crate::I18nPlugin::with_engine)
    }};
}

const OUTBOUND_EVENT_KINDS: &[&str] = &[
    "locale_changed",
    "catalog_loaded",
    "override_updated",
    "override_removed",
    "overrides_cleared",
    "missing_key",
    "resolve_result",
    "load_file_error",
    "error",
];

/// Cross-engine Draki plugin exposing [`I18nEngine`] to lifecycle hooks and `pluginEffect("i18n", ...)` commands.
pub struct I18nPlugin {
    engine: I18nEngine,
}

impl I18nPlugin {
    pub fn new(default_locale: &str) -> Result<Self, I18nError> {
        Ok(Self::with_engine(I18nEngine::new(default_locale)?))
    }

    /// Discovers and loads all external locale catalog files (`.json`, `.yml`, `.yaml`, `.toml`)
    /// inside `locales_dir` and returns a configured [`I18nPlugin`].
    pub fn from_locales_dir(
        locales_dir: impl AsRef<Path>,
        default_locale: &str,
    ) -> Result<Self, I18nError> {
        Ok(Self::with_engine(I18nEngine::from_locales_dir(
            locales_dir,
            default_locale,
        )?))
    }

    pub fn with_engine(engine: I18nEngine) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> &I18nEngine {
        &self.engine
    }

    fn dispatch_command(
        &self,
        ctx: &BootContext,
        command: &str,
        raw_payload: &str,
    ) -> Result<(), I18nError> {
        let payload = catalog_format::strip_bom(raw_payload);
        match command {
            "set_locale" => {
                let locale = parse_single_field(command, payload, "locale")?;
                self.engine.set_locale(&locale)?;
                Ok(())
            }
            "load_json" => {
                let (locale, raw_json) = parse_load_json_payload(payload)?;
                self.engine.load_catalog_json(&locale, &raw_json)?;
                Ok(())
            }
            "load_yaml" => {
                let (locale, raw_yaml) = parse_load_text_payload("load_yaml", payload, "yaml")?;
                self.engine.load_catalog_yaml(&locale, &raw_yaml)?;
                Ok(())
            }
            "load_toml" => {
                let (locale, raw_toml) = parse_load_text_payload("load_toml", payload, "toml")?;
                self.engine.load_catalog_toml(&locale, &raw_toml)?;
                Ok(())
            }
            "load_file" => {
                let (locale, path) = parse_pair_payload(command, payload, "locale", "path")?;
                self.engine.load_catalog_file(&locale, &path)?;
                Ok(())
            }
            "load_dir" => {
                let dir_path = parse_single_field("load_dir", payload, "path")?;
                self.engine.load_locales_dir(&dir_path)?;
                Ok(())
            }
            "set_override" => {
                let (locale, key, template) = parse_override_payload(payload)?;
                self.engine.set_override(&locale, &key, template)?;
                Ok(())
            }
            "remove_override" => {
                let (locale, key) = parse_pair_payload(command, payload, "locale", "key")?;
                self.engine.remove_override(&locale, &key)?;
                Ok(())
            }
            "clear_overrides" => {
                let locale = parse_optional_single_field(command, payload, "locale")?;
                let _ = self.engine.clear_overrides(locale.as_deref())?;
                Ok(())
            }
            "resolve" => {
                let (locale, key, args) = parse_resolve_payload(payload)?;
                let formatted = self.engine.format_owned(locale.as_deref(), &key, &args)?;
                let json_str = serde_json::to_string(&formatted).unwrap_or(formatted);
                let _ = ctx
                    .handle()
                    .emit_plugin_event(PLUGIN_NAME, "resolve_result", json_str);
                Ok(())
            }
            other => Err(I18nError::InvalidEventPayload {
                command: other.to_string(),
                message: format!("unknown i18n command `{other}`"),
            }),
        }
    }
}

impl Drop for I18nPlugin {
    fn drop(&mut self) {
        self.engine.detach_handle();
    }
}

impl DrakiPlugin for I18nPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        self.engine.attach_handle(ctx.handle().clone());
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != PLUGIN_NAME {
            return;
        }
        if OUTBOUND_EVENT_KINDS.contains(&plugin_event.kind.as_str()) {
            return;
        }

        if let Err(err) = self.dispatch_command(ctx, &plugin_event.kind, &plugin_event.payload) {
            let body = serde_json::json!({
                "command": plugin_event.kind,
                "error": err.to_string(),
            })
            .to_string();
            let error_kind = if matches!(plugin_event.kind.as_str(), "load_file" | "load_dir") {
                "load_file_error"
            } else {
                "error"
            };
            let _ = ctx
                .handle()
                .emit_plugin_event(PLUGIN_NAME, error_kind, body);
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.engine.detach_handle();
    }
}

fn parse_single_field(command: &str, payload: &str, field: &str) -> Result<String, I18nError> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return Err(I18nError::InvalidEventPayload {
            command: command.to_string(),
            message: format!("missing required `{field}` payload"),
        });
    }
    if trimmed.starts_with('{') {
        let obj = parse_json_object(command, trimmed)?;
        let val = obj.get(field).and_then(Value::as_str).ok_or_else(|| {
            I18nError::InvalidEventPayload {
                command: command.to_string(),
                message: format!("JSON payload missing string field `{field}`"),
            }
        })?;
        return Ok(val.to_string());
    }
    Ok(trimmed.to_string())
}

fn parse_optional_single_field(
    command: &str,
    payload: &str,
    field: &str,
) -> Result<Option<String>, I18nError> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.starts_with('{') {
        let obj = parse_json_object(command, trimmed)?;
        return match obj.get(field) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            _ => Err(I18nError::InvalidEventPayload {
                command: command.to_string(),
                message: format!("JSON field `{field}` must be a string or null"),
            }),
        };
    }
    Ok(Some(trimmed.to_string()))
}

fn parse_pair_payload(
    command: &str,
    payload: &str,
    first_field: &str,
    second_field: &str,
) -> Result<(String, String), I18nError> {
    let trimmed = payload.trim_start();
    if trimmed.starts_with('{') {
        let obj = parse_json_object(command, trimmed)?;
        let a = require_json_str(command, &obj, first_field)?;
        let b = require_json_str(command, &obj, second_field)?;
        return Ok((a, b));
    }
    let (a, b) = payload
        .split_once('\n')
        .ok_or_else(|| I18nError::InvalidEventPayload {
            command: command.to_string(),
            message: format!("expected `{first_field}\\n{second_field}` or JSON object payload"),
        })?;
    Ok((
        a.trim().to_string(),
        catalog_format::strip_bom(b).to_string(),
    ))
}

fn parse_load_json_payload(payload: &str) -> Result<(String, String), I18nError> {
    let trimmed = payload.trim_start();
    if trimmed.starts_with('{') {
        let obj = parse_json_object("load_json", trimmed)?;
        let locale = require_json_str("load_json", &obj, "locale")?;
        let raw_json = match obj.get("json").or_else(|| obj.get("catalog")) {
            Some(Value::String(s)) => s.clone(),
            Some(val @ Value::Object(_)) => val.to_string(),
            _ => {
                return Err(I18nError::InvalidEventPayload {
                    command: "load_json".to_string(),
                    message: "JSON payload missing `json` (string or object) field".to_string(),
                });
            }
        };
        return Ok((locale, raw_json));
    }
    let (locale, raw_json) =
        payload
            .split_once('\n')
            .ok_or_else(|| I18nError::InvalidEventPayload {
                command: "load_json".to_string(),
                message: "expected `<locale>\\n<json>` or JSON object payload".to_string(),
            })?;
    Ok((locale.trim().to_string(), raw_json.to_string()))
}

fn parse_load_text_payload(
    command: &str,
    payload: &str,
    field: &str,
) -> Result<(String, String), I18nError> {
    let trimmed = payload.trim_start();
    if trimmed.starts_with('{') {
        let obj = parse_json_object(command, trimmed)?;
        let locale = require_json_str(command, &obj, "locale")?;
        let raw_text = obj
            .get(field)
            .or_else(|| obj.get("catalog"))
            .and_then(Value::as_str)
            .ok_or_else(|| I18nError::InvalidEventPayload {
                command: command.to_string(),
                message: format!("JSON payload missing string field `{field}`"),
            })?;
        return Ok((locale, raw_text.to_string()));
    }
    let (locale, raw_text) =
        payload
            .split_once('\n')
            .ok_or_else(|| I18nError::InvalidEventPayload {
                command: command.to_string(),
                message: format!("expected `<locale>\\n<{field}>` or JSON object payload"),
            })?;
    Ok((locale.trim().to_string(), raw_text.to_string()))
}

fn parse_override_payload(payload: &str) -> Result<(String, String, String), I18nError> {
    let trimmed = payload.trim_start();
    if trimmed.starts_with('{') {
        let obj = parse_json_object("set_override", trimmed)?;
        let locale = require_json_str("set_override", &obj, "locale")?;
        let key = require_json_str("set_override", &obj, "key")?;
        let template = require_json_str("set_override", &obj, "template")?;
        return Ok((locale, key, template));
    }
    let (locale, rest) =
        payload
            .split_once('\n')
            .ok_or_else(|| I18nError::InvalidEventPayload {
                command: "set_override".to_string(),
                message: "expected `<locale>\\n<key>\\n<template>` or JSON object payload"
                    .to_string(),
            })?;
    let (key, template) = rest
        .split_once('\n')
        .ok_or_else(|| I18nError::InvalidEventPayload {
            command: "set_override".to_string(),
            message: "expected `<locale>\\n<key>\\n<template>` or JSON object payload".to_string(),
        })?;
    Ok((
        locale.trim().to_string(),
        key.trim().to_string(),
        template.to_string(),
    ))
}

type ResolvePayload = (Option<String>, String, Vec<(String, FormatValue)>);

fn parse_resolve_payload(payload: &str) -> Result<ResolvePayload, I18nError> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return Err(I18nError::InvalidEventPayload {
            command: "resolve".to_string(),
            message: "missing translation key".to_string(),
        });
    }
    if trimmed.starts_with('{') {
        let obj = parse_json_object("resolve", trimmed)?;
        let key = require_json_str("resolve", &obj, "key")?;
        if key.trim().is_empty() {
            return Err(I18nError::InvalidEventPayload {
                command: "resolve".to_string(),
                message: "translation key must not be empty".to_string(),
            });
        }
        let locale = match obj.get("locale") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            _ => {
                return Err(I18nError::InvalidEventPayload {
                    command: "resolve".to_string(),
                    message: "JSON field `locale` must be a string".to_string(),
                });
            }
        };
        let mut args = Vec::new();
        if let Some(raw_args) = obj.get("args") {
            match raw_args {
                Value::Null => {}
                Value::Object(map) => {
                    for (k, v) in map {
                        args.push(parse_json_typed_arg_pair(k, v));
                    }
                }
                Value::Array(entries) => {
                    for entry in entries {
                        let pair = entry.as_array().filter(|a| a.len() == 2).ok_or_else(|| {
                            I18nError::InvalidEventPayload {
                                command: "resolve".to_string(),
                                message: "JSON `args` array entries must be [key, value] pairs"
                                    .to_string(),
                            }
                        })?;
                        let raw_key =
                            pair[0]
                                .as_str()
                                .ok_or_else(|| I18nError::InvalidEventPayload {
                                    command: "resolve".to_string(),
                                    message: "JSON `args` pair key must be a string".to_string(),
                                })?;
                        args.push(parse_json_typed_arg_pair(raw_key, &pair[1]));
                    }
                }
                _ => {
                    return Err(I18nError::InvalidEventPayload {
                        command: "resolve".to_string(),
                        message:
                            "JSON field `args` must be an object or array of [key, value] pairs"
                                .to_string(),
                    });
                }
            }
        }
        return Ok((locale, key, args));
    }

    let lines: Vec<&str> = payload.split('\n').collect();
    let key = lines[0].trim();
    if key.is_empty() {
        return Err(I18nError::InvalidEventPayload {
            command: "resolve".to_string(),
            message: "translation key must not be empty".to_string(),
        });
    }
    let rest = &lines[1..];
    if !rest.len().is_multiple_of(2) {
        return Err(I18nError::InvalidEventPayload {
            command: "resolve".to_string(),
            message: "resolve argument lines must come in key/value pairs".to_string(),
        });
    }
    let (pairs, _) = rest.as_chunks::<2>();
    let mut args = Vec::with_capacity(pairs.len());
    for [raw_key, raw_val] in pairs {
        let (name, typed_val) = parse_typed_arg_pair(raw_key, raw_val);
        args.push((name, typed_val));
    }
    Ok((None, key.to_string(), args))
}

fn parse_typed_arg_pair(raw_key: &str, raw_val: &str) -> (String, FormatValue) {
    let trimmed = raw_val.trim();
    if let Some((name, hint)) = raw_key.rsplit_once(':')
        && !name.is_empty()
    {
        match hint {
            "str" => return (name.to_string(), FormatValue::Str(raw_val.to_string())),
            "int" => {
                let val = trimmed
                    .parse::<i64>()
                    .map(FormatValue::Int)
                    .unwrap_or_else(|_| FormatValue::Str(raw_val.to_string()));
                return (name.to_string(), val);
            }
            "num" | "float" => {
                let val = trimmed
                    .parse::<i64>()
                    .map(FormatValue::Int)
                    .ok()
                    .or_else(|| {
                        trimmed
                            .parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .map(FormatValue::Float)
                    })
                    .unwrap_or_else(|| FormatValue::Str(raw_val.to_string()));
                return (name.to_string(), val);
            }
            "bool" => {
                let val = match trimmed {
                    "true" => FormatValue::Bool(true),
                    "false" => FormatValue::Bool(false),
                    _ => FormatValue::Str(raw_val.to_string()),
                };
                return (name.to_string(), val);
            }
            _ => {}
        }
    }
    let inferred = trimmed
        .parse::<i64>()
        .map(FormatValue::Int)
        .ok()
        .or_else(|| {
            trimmed
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(FormatValue::Float)
        })
        .unwrap_or_else(|| match trimmed {
            "true" => FormatValue::Bool(true),
            "false" => FormatValue::Bool(false),
            _ => FormatValue::Str(raw_val.to_string()),
        });
    (raw_key.to_string(), inferred)
}

fn parse_json_typed_arg_pair(raw_key: &str, val: &Value) -> (String, FormatValue) {
    if let Some((name, hint)) = raw_key.rsplit_once(':')
        && !name.is_empty()
    {
        match hint {
            "str" => {
                let s = match val {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                return (name.to_string(), FormatValue::Str(s));
            }
            "int" => {
                let parsed = match val {
                    Value::Number(n) => n
                        .as_i64()
                        .map(FormatValue::Int)
                        .unwrap_or_else(|| json_to_format_value(val)),
                    Value::String(s) => parse_typed_arg_pair(raw_key, s).1,
                    _ => json_to_format_value(val),
                };
                return (name.to_string(), parsed);
            }
            "num" | "float" => {
                let parsed = match val {
                    Value::Number(_) => json_to_format_value(val),
                    Value::String(s) => parse_typed_arg_pair(raw_key, s).1,
                    _ => json_to_format_value(val),
                };
                return (name.to_string(), parsed);
            }
            "bool" => {
                let parsed = match val {
                    Value::Bool(b) => FormatValue::Bool(*b),
                    Value::String(s) => parse_typed_arg_pair(raw_key, s).1,
                    _ => json_to_format_value(val),
                };
                return (name.to_string(), parsed);
            }
            _ => {}
        }
    }
    (raw_key.to_string(), json_to_format_value(val))
}

fn json_to_format_value(v: &Value) -> FormatValue {
    match v {
        Value::String(s) => FormatValue::Str(s.clone()),
        Value::Bool(b) => FormatValue::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                FormatValue::Int(i)
            } else if let Some(f) = n.as_f64() {
                FormatValue::Float(f)
            } else {
                FormatValue::Str(n.to_string())
            }
        }
        other => FormatValue::Str(other.to_string()),
    }
}

fn parse_json_object(
    command: &str,
    raw: &str,
) -> Result<serde_json::Map<String, Value>, I18nError> {
    let val: Value = serde_json::from_str(raw).map_err(|err| I18nError::InvalidEventPayload {
        command: command.to_string(),
        message: err.to_string(),
    })?;
    match val {
        Value::Object(map) => Ok(map),
        _ => Err(I18nError::InvalidEventPayload {
            command: command.to_string(),
            message: "expected JSON object payload".to_string(),
        }),
    }
}

fn require_json_str(
    command: &str,
    obj: &serde_json::Map<String, Value>,
    field: &str,
) -> Result<String, I18nError> {
    obj.get(field)
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| I18nError::InvalidEventPayload {
            command: command.to_string(),
            message: format!("JSON payload missing string field `{field}`"),
        })
}
