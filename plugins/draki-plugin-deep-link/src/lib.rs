//! Custom URL scheme registration, parsing, and deep-link dispatch plugin for Draki.

use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, AppHandle, BootContext, DrakiPlugin, EngineKind,
    PluginBundleMetadata, PluginError, SystemEvent, TargetPlatform,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

/// Canonical plugin name registered in [`draki_runtime::AppLifecycle`].
pub const PLUGIN_NAME: &str = "deep-link";

/// [`draki_runtime::PluginEvent::kind`] emitted when a registered deep-link URL is opened.
pub const EVENT_OPENED: &str = "opened";

const SINGLE_INSTANCE_PLUGIN: &str = "single-instance";
const SINGLE_INSTANCE_SECOND_INSTANCE_KIND: &str = "second-instance";
const SIMULATE_OPEN_KIND: &str = "simulate_open";

/// Errors produced while registering schemes or parsing incoming deep-link URLs.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DeepLinkError {
    #[error("invalid URL scheme `{scheme}`: {reason}")]
    InvalidScheme { scheme: String, reason: String },

    #[error("at least one URL scheme must be registered")]
    EmptySchemes,

    #[error("URL scheme `{scheme}` is not registered")]
    UnregisteredScheme { scheme: String },

    #[error("invalid deep-link URL `{raw}`: {message}")]
    InvalidUrl { raw: String, message: String },
}

/// Parsed representation of a validated deep-link URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepLinkUrl {
    pub raw: String,
    pub scheme: String,
    pub host: Option<String>,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub fragment: Option<String>,
}

/// Alias for [`DeepLinkUrl`] representing a parsed deep-link event payload.
pub type DeepLinkEvent = DeepLinkUrl;

impl DeepLinkUrl {
    /// Returns the first query parameter value matching `key`, if present.
    pub fn query_param(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

fn deep_link_from_url(raw: &str, parsed: &Url) -> DeepLinkEvent {
    let query = parsed
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    DeepLinkUrl {
        raw: raw.to_string(),
        scheme: parsed.scheme().to_string(),
        host: parsed.host_str().map(ToString::to_string),
        path: parsed.path().to_string(),
        query,
        fragment: parsed.fragment().map(ToString::to_string),
    }
}

fn has_ascii_control(raw: &str) -> bool {
    raw.bytes().any(|b| b <= 0x1f || b == 0x7f)
}

fn contains_encoded_control_or_backslash(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            let decoded = (hi << 4) | lo;
            if decoded <= 0x1f || decoded == 0x7f || decoded == b'\\' {
                return true;
            }
            i += 3;
            continue;
        }
        i += 1;
    }
    false
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

const SYNTHETIC_RELATIVE_SCHEME: &str = "draki-rel";

fn parse_safe_relative_web_route(
    primary_scheme: &str,
    raw_for_event: &str,
    candidate: &str,
) -> Option<DeepLinkEvent> {
    if !candidate.starts_with('/')
        || candidate.starts_with("//")
        || candidate.starts_with("/\\")
        || candidate.contains('\\')
        || has_ascii_control(candidate)
        || contains_encoded_control_or_backslash(candidate)
    {
        return None;
    }
    // Parse against a non-special synthetic scheme so WHATWG URL special-scheme rules do not
    // reinterpret leading path segments as authority hosts when `primary_scheme` is `http` or `https`.
    let synthetic = format!("{SYNTHETIC_RELATIVE_SCHEME}://{candidate}");
    let inner = Url::parse(&synthetic).ok()?;
    if inner.host_str().is_some()
        || !inner.path().starts_with('/')
        || inner.path().starts_with("//")
    {
        return None;
    }
    let mut event = deep_link_from_url(raw_for_event, &inner);
    event.scheme = primary_scheme.to_string();
    Some(event)
}

/// Parses a browser location `href` into a [`DeepLinkEvent`] against `allowed_schemes`.
///
/// Supports:
/// 1. Direct URLs whose scheme matches `allowed_schemes`.
/// 2. Web (`http`/`https`) URLs carrying a `?deep_link=<url-or-path>` query parameter.
/// 3. Web (`http`/`https`) hash routes of the form `#/<route>` mapped onto the primary allowed scheme.
pub fn parse_web_location(href: &str, allowed_schemes: &[String]) -> Option<DeepLinkEvent> {
    if allowed_schemes.is_empty() || has_ascii_control(href) {
        return None;
    }

    let trimmed_href = href.trim();
    if trimmed_href.starts_with('/') {
        let primary_scheme = validate_scheme(&allowed_schemes[0], true).ok()?;
        return parse_safe_relative_web_route(&primary_scheme, trimmed_href, trimmed_href);
    }

    let parsed = Url::parse(href).ok()?;
    let is_web_scheme = matches!(parsed.scheme(), "http" | "https");
    let scheme_is_allowed = allowed_schemes
        .iter()
        .any(|s| s.eq_ignore_ascii_case(parsed.scheme()));

    if !is_web_scheme {
        return scheme_is_allowed.then(|| deep_link_from_url(href, &parsed));
    }

    let primary_scheme = validate_scheme(&allowed_schemes[0], true).ok()?;

    for (key, value) in parsed.query_pairs() {
        if key != "deep_link" {
            continue;
        }
        if has_ascii_control(&value) {
            return None;
        }
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Ok(inner) = Url::parse(trimmed) {
            if allowed_schemes
                .iter()
                .any(|s| s.eq_ignore_ascii_case(inner.scheme()))
            {
                return Some(deep_link_from_url(trimmed, &inner));
            }
            return None;
        }
        return parse_safe_relative_web_route(&primary_scheme, trimmed, trimmed);
    }

    if let Some(fragment) = parsed.fragment()
        && fragment.starts_with('/')
    {
        return parse_safe_relative_web_route(&primary_scheme, href, fragment);
    }

    scheme_is_allowed.then(|| deep_link_from_url(href, &parsed))
}

/// Reads `window.location.href` on `wasm32`, returning `None` on non-WASM targets.
pub fn read_browser_location_href() -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()?.location().href().ok()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

/// Observer invoked whenever a validated deep-link URL is dispatched.
pub trait DeepLinkListener: Send + Sync {
    fn on_deep_link(&self, url: &DeepLinkUrl);
}

impl<L: DeepLinkListener + ?Sized> DeepLinkListener for Box<L> {
    fn on_deep_link(&self, url: &DeepLinkUrl) {
        (**self).on_deep_link(url);
    }
}

/// Null Object implementation of [`DeepLinkListener`] that discards all notifications.
#[derive(Debug, Clone, Copy, Default)]
pub struct DummyDeepLinkListener;

impl DeepLinkListener for DummyDeepLinkListener {
    fn on_deep_link(&self, _url: &DeepLinkUrl) {}
}

/// Maps a parsed [`DeepLinkUrl`] to an internal application route passed to [`AppHandle::navigate`].
pub trait DeepLinkRouteMapper: Send + Sync {
    fn map_route(&self, url: &DeepLinkUrl) -> Option<String>;
}

/// Null Object implementation of [`DeepLinkRouteMapper`] that never triggers navigation.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopRouteMapper;

impl DeepLinkRouteMapper for NoopRouteMapper {
    fn map_route(&self, _url: &DeepLinkUrl) -> Option<String> {
        None
    }
}

impl<F> DeepLinkRouteMapper for F
where
    F: Fn(&DeepLinkUrl) -> Option<String> + Send + Sync,
{
    fn map_route(&self, url: &DeepLinkUrl) -> Option<String> {
        self(url)
    }
}

/// Validates and normalizes an RFC 3986 URL scheme (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`).
///
/// `http` and `https` are rejected unless `allow_http` is `true`.
pub fn validate_scheme(raw: &str, allow_http: bool) -> Result<String, DeepLinkError> {
    if raw.is_empty() {
        return Err(DeepLinkError::InvalidScheme {
            scheme: raw.to_string(),
            reason: "scheme must not be empty".to_string(),
        });
    }

    let bytes = raw.as_bytes();
    if !bytes[0].is_ascii_alphabetic() {
        return Err(DeepLinkError::InvalidScheme {
            scheme: raw.to_string(),
            reason: "scheme must start with an ASCII letter".to_string(),
        });
    }

    if !bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return Err(DeepLinkError::InvalidScheme {
            scheme: raw.to_string(),
            reason: "scheme may only contain ASCII letters, digits, `+`, `-`, or `.`".to_string(),
        });
    }

    let normalized = raw.to_ascii_lowercase();
    if !allow_http && matches!(normalized.as_str(), "http" | "https") {
        return Err(DeepLinkError::InvalidScheme {
            scheme: raw.to_string(),
            reason: "standard web schemes `http`/`https` require explicit opt-in".to_string(),
        });
    }

    Ok(normalized)
}

/// Validated scheme configuration for [`DeepLinkPlugin`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepLinkConfig {
    schemes: Vec<String>,
}

impl DeepLinkConfig {
    /// Builds a configuration from custom URL schemes (disallowing `http`/`https`).
    pub fn new<I, S>(schemes: I) -> Result<Self, DeepLinkError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self::with_http_policy(schemes, false)
    }

    /// Builds a configuration with explicit control over whether `http`/`https` are accepted.
    pub fn with_http_policy<I, S>(schemes: I, allow_http: bool) -> Result<Self, DeepLinkError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut normalized = Vec::new();
        for raw in schemes {
            let scheme = validate_scheme(raw.as_ref(), allow_http)?;
            if !normalized.contains(&scheme) {
                normalized.push(scheme);
            }
        }
        if normalized.is_empty() {
            return Err(DeepLinkError::EmptySchemes);
        }
        Ok(Self {
            schemes: normalized,
        })
    }

    pub fn schemes(&self) -> &[String] {
        &self.schemes
    }
}

#[derive(Deserialize)]
struct SingleInstanceArgsEnvelope {
    args: Vec<String>,
}

/// Cross-platform plugin registering custom URL schemes and dispatching incoming deep links.
pub struct DeepLinkPlugin {
    schemes: Vec<String>,
    initial_args: Vec<String>,
    web_location_override: Option<String>,
    listener: Box<dyn DeepLinkListener>,
    route_mapper: Box<dyn DeepLinkRouteMapper>,
}

impl DeepLinkPlugin {
    /// Creates a plugin for the given custom URL schemes (disallowing `http`/`https`).
    pub fn new<I, S>(schemes: I) -> Result<Self, DeepLinkError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let config = DeepLinkConfig::new(schemes)?;
        Ok(Self::from_config(config))
    }

    /// Creates a plugin from a validated [`DeepLinkConfig`].
    pub fn from_config(config: DeepLinkConfig) -> Self {
        Self {
            schemes: config.schemes,
            initial_args: Vec::new(),
            web_location_override: None,
            listener: Box::new(DummyDeepLinkListener),
            route_mapper: Box::new(NoopRouteMapper),
        }
    }

    pub fn with_initial_args(mut self, args: Vec<String>) -> Self {
        self.initial_args = args;
        self
    }

    /// Supplies an explicit browser location `href` to inspect during web/WASM boot (useful for
    /// SSR and deterministic tests without a live browser `window.location`).
    pub fn with_web_location(mut self, href: impl Into<String>) -> Self {
        self.web_location_override = Some(href.into());
        self
    }

    pub fn with_listener<L: DeepLinkListener + 'static>(mut self, listener: L) -> Self {
        self.listener = Box::new(listener);
        self
    }

    pub fn with_route_mapper<M: DeepLinkRouteMapper + 'static>(mut self, mapper: M) -> Self {
        self.route_mapper = Box::new(mapper);
        self
    }

    pub fn schemes(&self) -> &[String] {
        &self.schemes
    }

    /// Parses and validates `raw` against the plugin's registered URL schemes.
    pub fn parse_url(&self, raw: &str) -> Result<DeepLinkUrl, DeepLinkError> {
        let parsed = Url::parse(raw).map_err(|err| DeepLinkError::InvalidUrl {
            raw: raw.to_string(),
            message: err.to_string(),
        })?;

        let scheme = parsed.scheme().to_string();
        if !self.schemes.iter().any(|registered| registered == &scheme) {
            return Err(DeepLinkError::UnregisteredScheme { scheme });
        }

        let query = parsed
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();

        Ok(DeepLinkUrl {
            raw: raw.to_string(),
            scheme,
            host: parsed.host_str().map(ToString::to_string),
            path: parsed.path().to_string(),
            query,
            fragment: parsed.fragment().map(ToString::to_string),
        })
    }

    /// Extracts all arguments in `args` that parse as deep links matching a registered scheme.
    pub fn extract_from_args(&self, args: &[String]) -> Vec<DeepLinkUrl> {
        args.iter()
            .filter_map(|arg| self.parse_url(arg).ok())
            .collect()
    }

    /// Validates `raw`, emits a `"deep-link"` `"opened"` event, navigates if mapped, and notifies
    /// the configured [`DeepLinkListener`].
    pub fn handle_url(&self, raw: &str, handle: &AppHandle) -> Result<DeepLinkUrl, DeepLinkError> {
        let parsed = self.parse_url(raw)?;
        self.dispatch_parsed(&parsed, handle);
        Ok(parsed)
    }

    fn dispatch_parsed(&self, parsed: &DeepLinkUrl, handle: &AppHandle) {
        let route = self.route_mapper.map_route(parsed);
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            hub.record_journal(
                PLUGIN_NAME,
                EVENT_OPENED,
                serde_json::json!({
                    "raw": parsed.raw,
                    "scheme": parsed.scheme,
                    "host": parsed.host,
                    "path": parsed.path,
                }),
                serde_json::json!({
                    "ok": true,
                    "route": route,
                }),
            );
        }
        if let Ok(json) = serde_json::to_string(parsed) {
            let _ = handle.emit_plugin_event(PLUGIN_NAME, EVENT_OPENED, json);
        }
        if let Some(route) = route {
            let _ = handle.navigate(&route);
        }
        self.listener.on_deep_link(parsed);
    }
}

impl DrakiPlugin for DeepLinkPlugin {
    fn name(&self) -> &'static str {
        PLUGIN_NAME
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }

    fn bundle_metadata(&self) -> PluginBundleMetadata {
        PluginBundleMetadata {
            macos_url_schemes: self.schemes.clone(),
            linux_mime_types: self
                .schemes
                .iter()
                .map(|scheme| format!("x-scheme-handler/{scheme}"))
                .collect(),
            windows_url_schemes: self.schemes.clone(),
            ..PluginBundleMetadata::default()
        }
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        let mut all_args = self.initial_args.clone();
        if let Some(hub) = draki_runtime::mock_io::global_hub() {
            all_args.extend(hub.deep_link_take_initial_urls());
        }
        if !all_args.is_empty() {
            let urls = self.extract_from_args(&all_args);
            for url in &urls {
                self.dispatch_parsed(url, ctx.handle());
            }
        }
        if !ctx.target().is_desktop() {
            let href = self
                .web_location_override
                .clone()
                .or_else(read_browser_location_href);
            if let Some(href) = href
                && let Some(parsed) = parse_web_location(&href, &self.schemes)
            {
                self.dispatch_parsed(&parsed, ctx.handle());
            }
        }
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin == PLUGIN_NAME && plugin_event.kind == SIMULATE_OPEN_KIND {
            if draki_runtime::mock_io::global_hub().is_none() {
                return;
            }
            if let Some(url) = parse_simulate_open_url(&plugin_event.payload) {
                let _ = self.handle_url(&url, ctx.handle());
            }
            return;
        }
        if plugin_event.plugin != SINGLE_INSTANCE_PLUGIN
            || plugin_event.kind != SINGLE_INSTANCE_SECOND_INSTANCE_KIND
        {
            return;
        }
        let Ok(envelope) =
            serde_json::from_str::<SingleInstanceArgsEnvelope>(&plugin_event.payload)
        else {
            return;
        };
        for url in self.extract_from_args(&envelope.args) {
            self.dispatch_parsed(&url, ctx.handle());
        }
    }
}

fn parse_simulate_open_url(payload: &str) -> Option<String> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{') {
        let value: serde_json::Value = serde_json::from_str(trimmed).ok()?;
        return value
            .get("url")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
    }
    if trimmed.starts_with('"') {
        let raw: String = serde_json::from_str(trimmed).ok()?;
        let s = raw.trim();
        return (!s.is_empty()).then(|| s.to_string());
    }
    Some(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use draki_runtime::{AppCommand, AppLifecycle, EngineKind, Location, PluginEvent};

    use super::*;

    #[derive(Clone)]
    struct RecordingListener {
        received: Arc<Mutex<Vec<DeepLinkUrl>>>,
    }

    impl RecordingListener {
        fn new() -> Self {
            Self {
                received: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn snapshot(&self) -> Vec<DeepLinkUrl> {
            self.received
                .lock()
                .expect("recording listener mutex poisoned")
                .clone()
        }
    }

    impl DeepLinkListener for RecordingListener {
        fn on_deep_link(&self, url: &DeepLinkUrl) {
            self.received
                .lock()
                .expect("recording listener mutex poisoned")
                .push(url.clone());
        }
    }

    #[test]
    fn validates_and_normalizes_schemes_per_rfc3986() {
        assert_eq!(validate_scheme("Draki", false).unwrap(), "draki");
        assert_eq!(validate_scheme("my+App-2.0", false).unwrap(), "my+app-2.0");
        assert_eq!(
            validate_scheme("http-custom", false).unwrap(),
            "http-custom"
        );
        assert_eq!(validate_scheme("HTTPS", true).unwrap(), "https");

        for invalid in [
            "", " ", " draki", "draki ", "my app", "1app", "-app", "+app", ".app", "my_app",
            "app:name", "app/path", "http", "HTTPS",
        ] {
            let err = validate_scheme(invalid, false)
                .expect_err("invalid or disallowed scheme must fail");
            assert!(
                matches!(err, DeepLinkError::InvalidScheme { ref scheme, .. } if scheme == invalid),
                "unexpected error for `{invalid}`: {err:?}"
            );
        }

        let empty_err = DeepLinkPlugin::new(Vec::<String>::new())
            .err()
            .expect("empty scheme list must fail");
        assert_eq!(empty_err, DeepLinkError::EmptySchemes);

        // Duplicates are normalized and deduplicated while preserving order.
        let cfg = DeepLinkConfig::new(["Draki", "drakimark", "DRAKI"]).unwrap();
        assert_eq!(cfg.schemes(), &["draki", "drakimark"]);

        // Explicit opt-in allows standard http/https schemes.
        let web_cfg = DeepLinkConfig::with_http_policy(["HTTPS", "draki"], true).unwrap();
        let web_plugin = DeepLinkPlugin::from_config(web_cfg);
        let parsed_web = web_plugin
            .parse_url("https://draki.dev/docs/getting-started?v=2#install")
            .expect("explicitly allowed https scheme must parse");
        assert_eq!(parsed_web.scheme, "https");
        assert_eq!(parsed_web.host.as_deref(), Some("draki.dev"));
        assert_eq!(parsed_web.path, "/docs/getting-started");
        assert_eq!(parsed_web.query_param("v"), Some("2"));
        assert_eq!(parsed_web.fragment.as_deref(), Some("install"));
    }

    #[test]
    fn parses_deep_link_components_and_rejects_unregistered_or_malformed_urls() {
        let plugin = DeepLinkPlugin::new(["draki", "drakimark"]).unwrap();

        let parsed = plugin
            .parse_url("DRAKI://notes/42?tab=edit&tag=rust%20lang&tag=ui#heading-1")
            .expect("valid registered deep link must parse");
        assert_eq!(parsed.scheme, "draki");
        assert_eq!(parsed.host.as_deref(), Some("notes"));
        assert_eq!(parsed.path, "/42");
        assert_eq!(
            parsed.query,
            vec![
                ("tab".to_string(), "edit".to_string()),
                ("tag".to_string(), "rust lang".to_string()),
                ("tag".to_string(), "ui".to_string()),
            ]
        );
        assert_eq!(parsed.query_param("tab"), Some("edit"));
        assert_eq!(
            parsed.query_param("tag"),
            Some("rust lang"),
            "query_param must return the first value for duplicate keys"
        );
        assert_eq!(parsed.query_param("missing"), None);
        assert_eq!(parsed.fragment.as_deref(), Some("heading-1"));

        // Hostless triple-slash URL and opaque URL without authority (`//`).
        let hostless = plugin.parse_url("drakimark:///workspace/doc").unwrap();
        assert_eq!(hostless.host, None);
        assert_eq!(hostless.path, "/workspace/doc");

        let opaque = plugin.parse_url("draki:notes/42?flag=1").unwrap();
        assert_eq!(opaque.host, None);
        assert_eq!(opaque.path, "notes/42");
        assert_eq!(opaque.query_param("flag"), Some("1"));

        let unregistered = plugin
            .parse_url("unknown://notes/1")
            .expect_err("unregistered scheme must fail");
        assert_eq!(
            unregistered,
            DeepLinkError::UnregisteredScheme {
                scheme: "unknown".to_string()
            }
        );

        for bad_raw in ["not a url", ""] {
            let malformed = plugin
                .parse_url(bad_raw)
                .expect_err("malformed URL must fail");
            assert!(matches!(
                malformed,
                DeepLinkError::InvalidUrl { ref raw, ref message }
                    if raw == bad_raw && !message.is_empty()
            ));
        }
    }

    #[test]
    fn produces_exact_platform_bundle_metadata_and_extracts_argv() {
        let plugin = DeepLinkPlugin::new(["Draki", "draki-mark"]).unwrap();
        let meta = plugin.bundle_metadata();

        assert_eq!(meta.macos_url_schemes, vec!["draki", "draki-mark"]);
        assert_eq!(
            meta.linux_mime_types,
            vec!["x-scheme-handler/draki", "x-scheme-handler/draki-mark"]
        );
        assert_eq!(meta.windows_url_schemes, vec!["draki", "draki-mark"]);
        assert!(meta.macos_info_plist.is_empty());
        assert!(meta.entitlements.is_empty());

        let argv = vec![
            "/Applications/Draki.app/Contents/MacOS/draki".to_string(),
            "--verbose".to_string(),
            "https://example.com/ignored".to_string(),
            "draki://open/welcome?first=1".to_string(),
            "not-a-link".to_string(),
            "draki-mark://settings/theme#dark".to_string(),
        ];
        let extracted = plugin.extract_from_args(&argv);
        assert_eq!(extracted.len(), 2);
        assert_eq!(extracted[0].scheme, "draki");
        assert_eq!(extracted[0].host.as_deref(), Some("open"));
        assert_eq!(extracted[0].path, "/welcome");
        assert_eq!(extracted[1].scheme, "draki-mark");
        assert_eq!(extracted[1].fragment.as_deref(), Some("dark"));
    }

    #[test]
    fn lifecycle_pipes_single_instance_event_and_cold_start_args_into_deep_link_dispatch() {
        let listener = RecordingListener::new();
        let mut host = AppLifecycle::with_target_and_capacity(
            "DrakiMark",
            "dev.draki.mark",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();

        let plugin = DeepLinkPlugin::new(["draki"])
            .unwrap()
            .with_initial_args(vec!["draki".to_string(), "draki://docs/intro".to_string()])
            .with_listener(listener.clone())
            .with_route_mapper(|url: &DeepLinkUrl| {
                let host_seg = url.host.as_deref().unwrap_or("");
                Some(format!("/{host_seg}{}", url.path))
            });

        host.register_plugin(plugin)
            .expect("register deep-link plugin");
        host.boot().expect("boot lifecycle");

        // Cold-start arg should emit PluginEvent and Navigate command.
        let boot_ev = cmd_rx.try_recv().expect("boot deep-link event");
        match boot_ev {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_OPENED);
                let decoded: DeepLinkUrl = serde_json::from_str(&payload).unwrap();
                assert_eq!(decoded.raw, "draki://docs/intro");
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
        assert_eq!(
            cmd_rx.try_recv().expect("boot navigate command"),
            AppCommand::Navigate(Location::parse("/docs/intro"))
        );

        // Pipe a single-instance forwarded event carrying multiple deep links into AppLifecycle.
        let forwarded_json = serde_json::json!({
            "args": [
                "/usr/bin/draki",
                "draki://notes/99?mode=preview",
                "other://skip",
                "draki://projects/alpha"
            ],
            "cwd": "/tmp"
        })
        .to_string();
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            SINGLE_INSTANCE_PLUGIN,
            SINGLE_INSTANCE_SECOND_INSTANCE_KIND,
            forwarded_json,
        )));

        // Unrelated, wrong-kind, or malformed events are safely ignored.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            SINGLE_INSTANCE_PLUGIN,
            SINGLE_INSTANCE_SECOND_INSTANCE_KIND,
            "not-json",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            SINGLE_INSTANCE_PLUGIN,
            "other-kind",
            r#"{"args":["draki://ignored-kind"]}"#,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "unrelated",
            "second-instance",
            r#"{"args":["draki://ignored"]}"#,
        )));

        let second_ev = cmd_rx.try_recv().expect("second-instance deep-link event");
        match second_ev {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_OPENED);
                let decoded: DeepLinkUrl = serde_json::from_str(&payload).unwrap();
                assert_eq!(decoded.host.as_deref(), Some("notes"));
                assert_eq!(decoded.path, "/99");
                assert_eq!(decoded.query_param("mode"), Some("preview"));
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
        assert_eq!(
            cmd_rx.try_recv().expect("second-instance navigate command"),
            AppCommand::Navigate(Location::parse("/notes/99"))
        );

        let third_ev = cmd_rx
            .try_recv()
            .expect("second deep-link in same single-instance event");
        match third_ev {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_OPENED);
                let decoded: DeepLinkUrl = serde_json::from_str(&payload).unwrap();
                assert_eq!(decoded.raw, "draki://projects/alpha");
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
        assert_eq!(
            cmd_rx.try_recv().expect("third navigate command"),
            AppCommand::Navigate(Location::parse("/projects/alpha"))
        );
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty),
            "no extra commands should be emitted"
        );

        let observed = listener.snapshot();
        assert_eq!(observed.len(), 3);
        assert_eq!(observed[0].raw, "draki://docs/intro");
        assert_eq!(observed[1].raw, "draki://notes/99?mode=preview");
        assert_eq!(observed[2].raw, "draki://projects/alpha");

        // Verify handle_url directly rejects unregistered schemes without emitting commands,
        // and succeeds with default NoopRouteMapper (emits EVENT_OPENED, no Navigate).
        let direct_listener = RecordingListener::new();
        let direct = DeepLinkPlugin::new(["draki"])
            .unwrap()
            .with_listener(Box::new(direct_listener.clone()) as Box<dyn DeepLinkListener>);
        let err = direct
            .handle_url("mailto:test@example.com", &host.handle())
            .expect_err("unregistered scheme must fail");
        assert_eq!(
            err,
            DeepLinkError::UnregisteredScheme {
                scheme: "mailto".to_string()
            }
        );
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );

        let handled = direct
            .handle_url("draki://settings/profile?section=keys", &host.handle())
            .expect("registered scheme must succeed via handle_url");
        assert_eq!(handled.host.as_deref(), Some("settings"));
        assert_eq!(handled.path, "/profile");
        assert_eq!(handled.query_param("section"), Some("keys"));
        match cmd_rx
            .try_recv()
            .expect("handle_url must emit EVENT_OPENED")
        {
            AppCommand::Plugin(PluginEvent {
                plugin,
                kind,
                payload,
            }) => {
                assert_eq!(plugin, PLUGIN_NAME);
                assert_eq!(kind, EVENT_OPENED);
                let decoded: DeepLinkUrl = serde_json::from_str(&payload).unwrap();
                assert_eq!(decoded, handled);
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty),
            "default NoopRouteMapper must not emit AppCommand::Navigate"
        );
        assert_eq!(direct_listener.snapshot(), vec![handled]);

        // Cross-platform deep-link plugin now supports ALL_TARGETS and ALL_ENGINES including Web/WASM.
        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebApp",
            "dev.draki.web",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let wasm_plugin = DeepLinkPlugin::new(["draki"]).unwrap();
        assert_eq!(wasm_plugin.supported_targets(), ALL_TARGETS);
        assert_eq!(wasm_plugin.supported_engines(), ALL_ENGINES);
        assert!(wasm_plugin.metadata().supports_engine(EngineKind::Gpui));
        assert!(wasm_plugin.metadata().supports_target(TargetPlatform::Wasm));
        wasm_host
            .register_plugin(wasm_plugin)
            .expect("deep-link plugin must register on EngineKind::Gpui + TargetPlatform::Wasm");
        wasm_host.boot().unwrap();
    }

    #[test]
    fn parses_web_locations_for_custom_schemes_query_params_and_hash_routes() {
        let schemes = vec!["draki".to_string(), "drakimark".to_string()];

        assert_eq!(read_browser_location_href(), None);

        // 1. Direct custom scheme URL.
        let direct = parse_web_location("draki://docs/guide?v=1#top", &schemes).unwrap();
        assert_eq!(direct.scheme, "draki");
        assert_eq!(direct.host.as_deref(), Some("docs"));
        assert_eq!(direct.path, "/guide");
        assert_eq!(direct.query_param("v"), Some("1"));
        assert_eq!(direct.fragment.as_deref(), Some("top"));

        // 2. Web URL carrying `?deep_link=<custom-scheme-url>`.
        let from_query = parse_web_location(
            "https://app.draki.dev/?deep_link=drakimark%3A%2F%2Fnotes%2F42%3Ftab%3Dedit",
            &schemes,
        )
        .unwrap();
        assert_eq!(from_query.scheme, "drakimark");
        assert_eq!(from_query.host.as_deref(), Some("notes"));
        assert_eq!(from_query.path, "/42");
        assert_eq!(from_query.query_param("tab"), Some("edit"));

        // 3. Web URL carrying `?deep_link=/relative/path`.
        let from_rel_query = parse_web_location(
            "https://app.draki.dev/?deep_link=%2Fsettings%2Fkeys%3Fp%3D1",
            &schemes,
        )
        .unwrap();
        assert_eq!(from_rel_query.scheme, "draki");
        assert_eq!(from_rel_query.path, "/settings/keys");
        assert_eq!(from_rel_query.query_param("p"), Some("1"));

        // 4. Web URL carrying `#/...` hash route.
        let from_hash = parse_web_location(
            "https://app.draki.dev/index.html#/projects/alpha?view=board",
            &schemes,
        )
        .unwrap();
        assert_eq!(from_hash.scheme, "draki");
        assert_eq!(from_hash.path, "/projects/alpha");
        assert_eq!(from_hash.query_param("view"), Some("board"));

        // 5. Disallowed schemes, non-route fragments, and plain web pages return None.
        assert_eq!(
            parse_web_location(
                "https://app.draki.dev/?deep_link=javascript%3Aalert(1)",
                &schemes
            ),
            None
        );
        assert_eq!(
            parse_web_location(
                "https://app.draki.dev/?deep_link=evil%3A%2F%2Fbad",
                &schemes
            ),
            None
        );
        assert_eq!(
            parse_web_location("https://app.draki.dev/index.html#section-1", &schemes),
            None
        );
        assert_eq!(
            parse_web_location("https://app.draki.dev/index.html", &schemes),
            None
        );
        assert_eq!(parse_web_location("draki://docs/1", &[]), None);

        // 6. Verify on_boot dispatches web location on TargetPlatform::Wasm.
        let listener = RecordingListener::new();
        let mut host = AppLifecycle::with_target_and_capacity(
            "WebDeepLink",
            "dev.draki.webdeeplink",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let cmd_rx = host.command_receiver();
        let plugin = DeepLinkPlugin::new(["draki"])
            .unwrap()
            .with_web_location("https://app.draki.dev/#/workspace/42?mode=split")
            .with_listener(listener.clone())
            .with_route_mapper(|url: &DeepLinkUrl| Some(url.path.clone()));
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        match cmd_rx.try_recv().expect("web boot emits opened event") {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, EVENT_OPENED);
                let decoded: DeepLinkUrl = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(decoded.path, "/workspace/42");
                assert_eq!(decoded.query_param("mode"), Some("split"));
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
        assert_eq!(
            cmd_rx.try_recv().expect("web boot navigates mapped route"),
            AppCommand::Navigate(Location::parse("/workspace/42"))
        );
        assert_eq!(listener.snapshot().len(), 1);
    }

    #[test]
    fn parse_web_location_rejects_protocol_relative_backslash_and_control_char_routes() {
        let schemes = vec!["draki".to_string()];

        for bad_href in [
            "https://app.draki.dev/?deep_link=%2F%2Fevil.com%2Fphish",
            "https://app.draki.dev/?deep_link=%2F%5Cevil.com",
            "https://app.draki.dev/?deep_link=%2Fsettings%5Csecret",
            "https://app.draki.dev/?deep_link=%2Fsettings%0Aevil",
            "https://app.draki.dev/?deep_link=%2Fsettings%0Devil",
            "https://app.draki.dev/?deep_link=%2Fsettings%09evil",
            "https://app.draki.dev/?deep_link=%2Fsettings%00evil",
            "https://app.draki.dev/?deep_link=%2Fsettings%7Fevil",
            "https://app.draki.dev/?deep_link=%0A%2Fsettings",
            "https://app.draki.dev/#//evil.com/phish",
            "https://app.draki.dev/#/\\evil.com",
            "https://app.draki.dev/#/settings\\secret",
            "https://app.draki.dev/#/settings\x00evil",
            "https://app.draki.dev/#/settings\x1fevil",
            "https://app.draki.dev/#/settings\x7fevil",
            "https://app.draki.dev/#/settings\nevil",
            "https://app.draki.dev/#/settings%00evil",
            "https://app.draki.dev/#/settings%0Aevil",
            "https://app.draki.dev/#/settings%0aevil",
            "https://app.draki.dev/#/%5Cevil.com",
            "https://app.draki.dev/#/%5cevil.com",
            // Invalid ?deep_link= must reject without falling through to a valid #fragment.
            "https://app.draki.dev/?deep_link=%2F%2Fevil.com#/ok",
        ] {
            assert_eq!(
                parse_web_location(bad_href, &schemes),
                None,
                "unsafe web deep-link location must be rejected: `{bad_href:?}`"
            );
        }

        // Safe single-slash relative query and fragment routes still parse with host == None.
        let safe_query = parse_web_location(
            "https://app.draki.dev/?deep_link=%2Fnotes%2F42%3Ftab%3D1",
            &schemes,
        )
        .expect("safe relative query route must parse");
        assert_eq!(safe_query.host, None);
        assert_eq!(safe_query.path, "/notes/42");
        assert_eq!(safe_query.query_param("tab"), Some("1"));

        let safe_fragment = parse_web_location(
            concat!("htt", "ps://app.draki.dev/#/notes/42?tab=2"),
            &schemes,
        )
        .expect("safe relative fragment route must parse");
        assert_eq!(safe_fragment.host, None);
        assert_eq!(safe_fragment.path, "/notes/42");
        assert_eq!(safe_fragment.query_param("tab"), Some("2"));
    }

    #[test]
    fn parse_web_location_resolves_relative_routes_when_primary_scheme_is_http_or_https() {
        let origin = concat!("htt", "ps://app.draki.dev");
        for primary in ["https", "http", "HTTPS"] {
            let schemes = vec![primary.to_string(), "draki".to_string()];
            let expected_scheme = primary.to_ascii_lowercase();

            // 1. `?deep_link=/relative/path` resolves cleanly without misparsing path segment as host.
            let rel_query_href = format!("{origin}/?deep_link=%2Fsettings%2Fkeys%3Fp%3D1%23api");
            let rel_query = parse_web_location(&rel_query_href, &schemes)
                .expect("relative ?deep_link= must resolve under http/https primary scheme");
            assert_eq!(rel_query.scheme, expected_scheme);
            assert_eq!(rel_query.host, None);
            assert_eq!(rel_query.path, "/settings/keys");
            assert_eq!(rel_query.query_param("p"), Some("1"));
            assert_eq!(rel_query.fragment.as_deref(), Some("api"));

            // 2. `#/...` hash route resolves cleanly even when outer href scheme is in allowed_schemes.
            let hash_href = format!("{origin}/index.html#/projects/alpha?view=board");
            let hash_route = parse_web_location(&hash_href, &schemes)
                .expect("hash route must resolve under http/https primary scheme");
            assert_eq!(hash_route.scheme, expected_scheme);
            assert_eq!(hash_route.host, None);
            assert_eq!(hash_route.path, "/projects/alpha");
            assert_eq!(hash_route.query_param("view"), Some("board"));

            // 3. Direct relative route `/path?query#frag` resolves cleanly.
            let direct_rel = parse_web_location("/notes/99?mode=edit#top", &schemes)
                .expect("direct relative href must resolve under http/https primary scheme");
            assert_eq!(direct_rel.scheme, expected_scheme);
            assert_eq!(direct_rel.host, None);
            assert_eq!(direct_rel.path, "/notes/99");
            assert_eq!(direct_rel.query_param("mode"), Some("edit"));
            assert_eq!(direct_rel.fragment.as_deref(), Some("top"));

            // 4. Unsafe relative routes remain rejected under http/https primary schemes.
            for unsafe_href in [
                format!("{origin}/?deep_link=%2F%2Fbad-host%2Fphish"),
                format!("{origin}/#//bad-host/phish"),
                format!("{origin}/?deep_link=%2F%5Cbad-host"),
                "//bad-host/phish".to_string(),
                "/\\bad-host".to_string(),
            ] {
                assert_eq!(
                    parse_web_location(&unsafe_href, &schemes),
                    None,
                    "unsafe relative route must be rejected for primary `{primary}`: {unsafe_href}"
                );
            }
        }

        // Direct web URL without `?deep_link=` or `#/...` still resolves when `https` is allowed.
        let https_schemes = vec!["https".to_string()];
        let direct_web_href = format!("{origin}/docs/intro?v=2#section-1");
        let direct_https = parse_web_location(&direct_web_href, &https_schemes)
            .expect("direct web URL must resolve when https is allowed");
        assert_eq!(direct_https.scheme, "https");
        assert_eq!(direct_https.host.as_deref(), Some("app.draki.dev"));
        assert_eq!(direct_https.path, "/docs/intro");
        assert_eq!(direct_https.query_param("v"), Some("2"));
        assert_eq!(direct_https.fragment.as_deref(), Some("section-1"));
    }

    #[test]
    fn mock_io_ingests_initial_urls_journals_opened_and_gates_simulate_open() {
        use draki_runtime::mock_io::{MockIoHub, install_scoped};

        let hub = Arc::new(MockIoHub::new());
        hub.deep_link_push_url("draki://docs/mock-start?src=seed");

        let _guard = install_scoped(Arc::clone(&hub));
        let mut host = AppLifecycle::with_target_and_capacity(
            "MockDeepLink",
            "dev.draki.mockdeeplink",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        let plugin = DeepLinkPlugin::new(["draki"])
            .unwrap()
            .with_initial_args(vec!["draki://docs/cli-arg".to_string()])
            .with_route_mapper(|url: &DeepLinkUrl| {
                Some(format!(
                    "/{}{}",
                    url.host.as_deref().unwrap_or(""),
                    url.path
                ))
            });
        host.register_plugin(plugin).unwrap();
        host.boot().unwrap();

        // Boot dispatches both initial_args and MockIoHub initial_urls.
        let mut opened_raws = Vec::new();
        while let Ok(cmd) = cmd_rx.try_recv() {
            if let AppCommand::Plugin(pe) = cmd
                && pe.plugin == PLUGIN_NAME
                && pe.kind == EVENT_OPENED
            {
                let decoded: DeepLinkUrl = serde_json::from_str(&pe.payload).unwrap();
                opened_raws.push(decoded.raw);
            }
        }
        assert_eq!(
            opened_raws,
            vec!["draki://docs/cli-arg", "draki://docs/mock-start?src=seed"]
        );

        // simulate_open runs through the exact same parser, route mapper, event, and journal path.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SIMULATE_OPEN_KIND,
            r#"{"url":"draki://notes/77?tab=preview"}"#,
        )));
        match cmd_rx.try_recv().expect("simulate_open plugin event") {
            AppCommand::Plugin(pe) => {
                assert_eq!(pe.plugin, PLUGIN_NAME);
                assert_eq!(pe.kind, EVENT_OPENED);
                let decoded: DeepLinkUrl = serde_json::from_str(&pe.payload).unwrap();
                assert_eq!(decoded.raw, "draki://notes/77?tab=preview");
            }
            other => panic!("expected PluginEvent, got {other:?}"),
        }
        assert_eq!(
            cmd_rx.try_recv().expect("simulate_open navigate command"),
            AppCommand::Navigate(Location::parse("/notes/77"))
        );

        let journal = hub.journal();
        assert!(
            journal.iter().all(|e| e.plugin == PLUGIN_NAME),
            "all deep-link journal entries must use canonical `deep-link` key: {journal:?}"
        );
        assert!(
            journal
                .iter()
                .any(|e| e.plugin == PLUGIN_NAME && e.op == "take_initial_urls")
        );
        let opened_journal: Vec<_> = journal
            .iter()
            .filter(|e| e.plugin == PLUGIN_NAME && e.op == EVENT_OPENED)
            .collect();
        assert_eq!(opened_journal.len(), 3);
        assert_eq!(opened_journal[2].response["route"], "/notes/77");

        // Verify sequence numbers are strictly monotonic.
        for pair in journal.windows(2) {
            assert!(pair[0].seq < pair[1].seq);
        }

        // Dropping scope guard disables simulate_open.
        drop(_guard);
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            PLUGIN_NAME,
            SIMULATE_OPEN_KIND,
            r#"{"url":"draki://notes/88"}"#,
        )));
        assert_eq!(
            cmd_rx.try_recv(),
            Err(draki_runtime::CommandTryRecvError::Empty)
        );
    }
}
