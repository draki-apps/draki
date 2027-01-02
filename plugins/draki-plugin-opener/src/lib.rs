//! Cross-platform URL and local path opener plugin with scheme allowlist protection for Draki.

mod backend;
mod error;
mod policy;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use draki_runtime::{BootContext, DrakiPlugin, EngineKind, SystemEvent, TargetPlatform};

pub use backend::{
    DEFAULT_WEB_OPENED_URLS_CAPACITY, MockIoOpenerBackend, OpenerBackend, RecordedOpenerAction,
    RecordingOpenerBackend, SystemOpener, WebOpener,
};
pub use error::OpenerError;
pub use policy::{
    AllowedSchemes, BLOCKED_EXECUTABLE_EXTENSIONS, DEFAULT_ALLOWED_SCHEMES,
    HARD_DENIED_URL_SCHEMES, MAX_PATH_BYTES, MAX_URL_BYTES, PathPolicy,
};

/// Cross-platform opener plugin enforcing URL scheme allowlists and local path existence checks.
pub struct OpenerPlugin<B: OpenerBackend = SystemOpener> {
    backend: Arc<B>,
    allowed_schemes: AllowedSchemes,
    path_policy: PathPolicy,
    #[cfg(not(target_arch = "wasm32"))]
    worker: draki_runtime::PluginTaskWorker,
}

impl OpenerPlugin<SystemOpener> {
    /// Creates an opener plugin backed by [`SystemOpener`].
    ///
    /// When `draki_runtime::mock_io::global_hub()` is active (e.g. `DRAKI_MOCK_IO=1`), the
    /// system backend routes launches and path metadata queries through
    /// [`MockIoOpenerBackend`], so nothing is launched and the host filesystem is not touched.
    pub fn system() -> Self {
        Self::new(SystemOpener::new())
    }
}

impl OpenerPlugin<WebOpener> {
    /// Creates an opener plugin backed by [`WebOpener`] for Web/DOM targets.
    pub fn web() -> Self {
        Self::new(WebOpener::new())
    }
}

impl<B: OpenerBackend> OpenerPlugin<B> {
    pub fn new(backend: B) -> Self {
        let allowed_schemes = backend.initial_allowed_schemes().unwrap_or_default();
        Self {
            backend: Arc::new(backend),
            allowed_schemes,
            path_policy: PathPolicy::default(),
            #[cfg(not(target_arch = "wasm32"))]
            worker: draki_runtime::PluginTaskWorker::new("opener"),
        }
    }

    /// Replaces the local path policy used by [`Self::open_path`] and [`Self::reveal_path`].
    pub fn with_path_policy(mut self, path_policy: PathPolicy) -> Self {
        self.path_policy = path_policy;
        self
    }

    /// Opts in to opening executable and script paths. Blocked by default.
    pub fn allow_executable_paths(mut self, allow: bool) -> Self {
        self.path_policy = self.path_policy.allow_executables(allow);
        self
    }

    /// Enables fail-closed root sandboxing and restricts local opens and reveals to `roots`
    /// after canonicalization. Passing an empty list denies all local paths.
    pub fn with_allowed_roots(
        mut self,
        roots: impl IntoIterator<Item = impl Into<PathBuf>>,
    ) -> Self {
        self.path_policy = self.path_policy.with_allowed_roots(roots);
        self
    }

    pub fn path_policy(&self) -> &PathPolicy {
        &self.path_policy
    }

    pub fn with_allowed_schemes(mut self, allowed_schemes: AllowedSchemes) -> Self {
        self.allowed_schemes = allowed_schemes;
        if let Some(backend) = Arc::get_mut(&mut self.backend) {
            backend.sync_allowed_schemes(&self.allowed_schemes);
        }
        self
    }

    pub fn allow_scheme(mut self, scheme: impl AsRef<str>) -> Self {
        self.allowed_schemes = self.allowed_schemes.allow(scheme);
        if let Some(backend) = Arc::get_mut(&mut self.backend) {
            backend.sync_allowed_schemes(&self.allowed_schemes);
        }
        self
    }

    pub fn allowed_schemes(&self) -> &AllowedSchemes {
        &self.allowed_schemes
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Validates `raw_url` against [`AllowedSchemes`] before delegating to the backend.
    ///
    /// `javascript:`, `vbscript:`, and `data:` are unconditionally rejected. `file://` URLs are
    /// rejected by default (`BlockedScheme`), always rejected on web backends, and—when `file` is
    /// explicitly allowed on a desktop backend—converted to a local path and validated through
    /// [`PathPolicy`] before opening via `open_path`.
    pub fn open_url(&self, raw_url: &str) -> Result<(), OpenerError> {
        open_url_with(
            &*self.backend,
            &self.allowed_schemes,
            &self.path_policy,
            raw_url,
        )
    }

    /// Verifies that `path` passes hygiene, existence, and [`PathPolicy`] checks before
    /// delegating to the backend.
    pub fn open_path(&self, path: impl AsRef<Path>) -> Result<(), OpenerError> {
        open_path_with(&*self.backend, &self.path_policy, path.as_ref())
    }

    /// Verifies that `path` passes hygiene, existence, and [`PathPolicy`] checks before
    /// revealing it in the OS file manager.
    pub fn reveal_path(&self, path: impl AsRef<Path>) -> Result<(), OpenerError> {
        reveal_path_with(&*self.backend, &self.path_policy, path.as_ref())
    }
}

fn open_url_with<B: OpenerBackend>(
    backend: &B,
    allowed_schemes: &AllowedSchemes,
    path_policy: &PathPolicy,
    raw_url: &str,
) -> Result<(), OpenerError> {
    let parsed = allowed_schemes.validate_url(raw_url)?;
    if parsed.scheme().eq_ignore_ascii_case("file") {
        if !backend.supports_local_paths() {
            return Err(OpenerError::BlockedScheme {
                scheme: "file".to_string(),
                url: raw_url.to_string(),
            });
        }
        let file_path = extract_validated_file_url_path(&parsed, raw_url)?;
        return open_path_with(backend, path_policy, &file_path);
    }
    backend.open_url_validated(&parsed)
}

fn extract_validated_file_url_path(
    parsed: &url::Url,
    raw_url: &str,
) -> Result<PathBuf, OpenerError> {
    // Reject remote UNC/SMB authority (`file://attacker.example/share/payload`) so `file://`
    // cannot coerce outbound network authentication or bypass local `PathPolicy` roots.
    if let Some(host) = parsed.host_str()
        && !host.is_empty()
        && !host.eq_ignore_ascii_case("localhost")
    {
        return Err(OpenerError::InvalidUrl {
            url: raw_url.to_string(),
            source: url::ParseError::InvalidDomainCharacter,
        });
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(OpenerError::InvalidUrl {
            url: raw_url.to_string(),
            source: url::ParseError::InvalidDomainCharacter,
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        parsed.to_file_path().map_err(|()| OpenerError::InvalidUrl {
            url: raw_url.to_string(),
            source: url::ParseError::InvalidDomainCharacter,
        })
    }

    #[cfg(target_arch = "wasm32")]
    {
        Err(OpenerError::BlockedScheme {
            scheme: "file".to_string(),
            url: raw_url.to_string(),
        })
    }
}

fn prepare_local_path_with<B: OpenerBackend>(
    backend: &B,
    path_policy: &PathPolicy,
    path: &Path,
) -> Result<(), OpenerError> {
    if !backend.supports_local_paths() {
        return Ok(());
    }
    policy::validate_local_path_hygiene(path)?;
    if path.as_os_str().is_empty() || !backend.path_exists(path) {
        return Err(OpenerError::PathNotFound {
            path: path.to_path_buf(),
        });
    }
    path_policy.validate_with_backend(path, backend)
}

fn open_path_with<B: OpenerBackend>(
    backend: &B,
    path_policy: &PathPolicy,
    path: &Path,
) -> Result<(), OpenerError> {
    prepare_local_path_with(backend, path_policy, path)?;
    backend.open_path(path)
}

fn reveal_path_with<B: OpenerBackend>(
    backend: &B,
    path_policy: &PathPolicy,
    path: &Path,
) -> Result<(), OpenerError> {
    prepare_local_path_with(backend, path_policy, path)?;
    backend.reveal_in_file_manager(path)
}

fn execute_opener_command<B: OpenerBackend>(
    backend: &B,
    allowed_schemes: &AllowedSchemes,
    path_policy: &PathPolicy,
    success_kind: &'static str,
    kind: &str,
    payload: &str,
    handle: &draki_runtime::AppHandle,
) {
    let result = match kind {
        "open_url" => open_url_with(backend, allowed_schemes, path_policy, payload),
        "open_path" => open_path_with(backend, path_policy, Path::new(payload)),
        "reveal_path" => reveal_path_with(backend, path_policy, Path::new(payload)),
        _ => return,
    };

    match result {
        Ok(()) => {
            let _ = handle.emit_plugin_event("opener", success_kind, payload);
        }
        Err(err) => {
            let _ = handle.emit_plugin_event("opener", "error", err.to_string());
        }
    }
}

impl<B: OpenerBackend + 'static> DrakiPlugin for OpenerPlugin<B> {
    fn name(&self) -> &'static str {
        "opener"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.backend.supported_engines()
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        #[cfg(not(target_arch = "wasm32"))]
        self.worker.stop();
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != self.name() {
            return;
        }

        let success_kind = match plugin_event.kind.as_str() {
            "open_url" | "open_path" => "opened",
            "reveal_path" => "revealed",
            _ => return,
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            let backend = Arc::clone(&self.backend);
            let allowed_schemes = self.allowed_schemes.clone();
            let path_policy = self.path_policy.clone();
            let kind = plugin_event.kind.clone();
            let payload = plugin_event.payload.clone();
            let handle = ctx.handle().clone();
            if let Err(err) = self.worker.submit(move || {
                execute_opener_command(
                    &*backend,
                    &allowed_schemes,
                    &path_policy,
                    success_kind,
                    &kind,
                    &payload,
                    &handle,
                );
            }) {
                let _ = ctx
                    .handle()
                    .emit_plugin_event("opener", "error", err.to_string());
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            execute_opener_command(
                &*self.backend,
                &self.allowed_schemes,
                &self.path_policy,
                success_kind,
                &plugin_event.kind,
                &plugin_event.payload,
                ctx.handle(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use draki_runtime::{
        ALL_ENGINES, ALL_TARGETS, AppCommand, AppLifecycle, DESKTOP_ENGINES, DESKTOP_TARGETS,
        EngineKind, PluginEvent,
    };
    use tempfile::TempDir;
    use url::Url;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum RecordedAction {
        Url(String),
        Path(PathBuf),
        Reveal(PathBuf),
    }

    #[derive(Default)]
    struct MockOpenerBackend {
        actions: Mutex<Vec<RecordedAction>>,
        next_error: Mutex<Option<String>>,
    }

    impl MockOpenerBackend {
        fn actions(&self) -> Vec<RecordedAction> {
            draki_runtime::lock_or_recover(&self.actions).clone()
        }

        fn set_next_error(&self, error: Option<&str>) {
            *draki_runtime::lock_or_recover(&self.next_error) = error.map(str::to_string);
        }

        fn check_error(&self, target: String) -> Result<(), OpenerError> {
            let maybe_err = draki_runtime::lock_or_recover(&self.next_error).clone();
            if let Some(message) = maybe_err {
                return Err(OpenerError::ExecutionFailed { target, message });
            }
            Ok(())
        }
    }

    impl OpenerBackend for MockOpenerBackend {
        fn open_url(&self, url: &Url) -> Result<(), OpenerError> {
            self.check_error(url.to_string())?;
            draki_runtime::lock_or_recover(&self.actions)
                .push(RecordedAction::Url(url.to_string()));
            Ok(())
        }

        fn open_path(&self, path: &Path) -> Result<(), OpenerError> {
            self.check_error(path.display().to_string())?;
            draki_runtime::lock_or_recover(&self.actions)
                .push(RecordedAction::Path(path.to_path_buf()));
            Ok(())
        }

        fn reveal_in_file_manager(&self, path: &Path) -> Result<(), OpenerError> {
            self.check_error(path.display().to_string())?;
            draki_runtime::lock_or_recover(&self.actions)
                .push(RecordedAction::Reveal(path.to_path_buf()));
            Ok(())
        }
    }

    #[test]
    fn scheme_allowlist_blocks_unsafe_and_malformed_urls_and_enforces_custom_policies() {
        let mock = Arc::new(MockOpenerBackend::default());
        let plugin = OpenerPlugin::new(Arc::clone(&mock))
            .allow_scheme("  DRAKI: ")
            .allow_scheme("")
            .allow_scheme(":");

        for (raw, blocked_scheme) in [
            ("javascript:alert(1)", "javascript"),
            ("JAVASCRIPT:alert(1)", "javascript"),
            ("file:///etc/passwd", "file"),
            ("FILE:///etc/passwd", "file"),
            ("data:text/html,<h1>x</h1>", "data"),
        ] {
            assert!(
                matches!(
                    plugin.open_url(raw),
                    Err(OpenerError::BlockedScheme { ref scheme, ref url })
                        if scheme == blocked_scheme && url == raw
                ),
                "expected BlockedScheme for `{raw}`"
            );
        }

        for malformed in ["", "not a valid url", "/etc/passwd"] {
            assert!(
                matches!(
                    plugin.open_url(malformed),
                    Err(OpenerError::InvalidUrl { ref url, .. }) if url == malformed
                ),
                "expected InvalidUrl for `{malformed}`"
            );
        }
        assert!(
            mock.actions().is_empty(),
            "blocked or invalid URLs must never reach backend"
        );

        plugin
            .open_url("http://draki.dev")
            .expect("http is allowed by default");
        plugin
            .open_url("https://draki.dev/docs")
            .expect("https is allowed by default");
        plugin
            .open_url("mailto:support@draki.dev")
            .expect("mailto is allowed by default");
        plugin
            .open_url("draki://workspace/open")
            .expect("custom normalized scheme succeeds");

        assert_eq!(
            mock.actions(),
            vec![
                RecordedAction::Url("http://draki.dev/".to_string()),
                RecordedAction::Url("https://draki.dev/docs".to_string()),
                RecordedAction::Url("mailto:support@draki.dev".to_string()),
                RecordedAction::Url("draki://workspace/open".to_string()),
            ]
        );

        // Verify AllowedSchemes::empty(), disallow(), and from_schemes() policies.
        let empty_policy = AllowedSchemes::empty();
        assert!(matches!(
            empty_policy.validate_url("https://draki.dev"),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "https"
        ));

        let https_only = AllowedSchemes::default().disallow("HTTP:");
        assert!(matches!(
            https_only.validate_url("http://draki.dev"),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "http"
        ));
        assert!(https_only.validate_url("https://draki.dev").is_ok());

        let custom_plugin = OpenerPlugin::new(Arc::clone(&mock))
            .with_allowed_schemes(AllowedSchemes::from_schemes(["HTTPS:"]));
        assert!(matches!(
            custom_plugin.open_url("mailto:a@b.com"),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "mailto"
        ));
    }

    #[test]
    fn file_url_requires_opt_in_and_enforces_full_path_policy_validation() {
        let allowed_dir = TempDir::new().expect("allowed temp dir");
        let outside_dir = TempDir::new().expect("outside temp dir");
        let safe_doc = allowed_dir.path().join("guide.txt");
        let evil_script = allowed_dir.path().join("payload.sh");
        let outside_doc = outside_dir.path().join("secret.txt");
        fs::write(&safe_doc, "safe").unwrap();
        fs::write(&evil_script, "#!/bin/sh\n").unwrap();
        fs::write(&outside_doc, "secret").unwrap();

        let safe_url = Url::from_file_path(&safe_doc).unwrap().to_string();
        let script_url = Url::from_file_path(&evil_script).unwrap().to_string();
        let outside_url = Url::from_file_path(&outside_doc).unwrap().to_string();

        let mock = Arc::new(MockOpenerBackend::default());

        // 1. Default policy rejects file:// URLs with BlockedScheme.
        let default_plugin = OpenerPlugin::new(Arc::clone(&mock));
        assert!(matches!(
            default_plugin.open_url(&safe_url),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "file"
        ));

        // 2. Desktop opt-in routes file:// through PathPolicy + open_path, blocking scripts,
        //    outside-root files, remote SMB hosts, and query/fragment smuggling.
        let desktop_file_plugin = OpenerPlugin::new(Arc::clone(&mock))
            .allow_scheme("file")
            .with_allowed_roots([allowed_dir.path()]);

        assert!(matches!(
            desktop_file_plugin.open_url(&script_url),
            Err(OpenerError::BlockedExecutable { .. })
        ));
        assert!(matches!(
            desktop_file_plugin.open_url(&outside_url),
            Err(OpenerError::OutsideAllowedRoot { .. })
        ));
        assert!(matches!(
            desktop_file_plugin.open_url("file://attacker.example/share/note.txt"),
            Err(OpenerError::InvalidUrl { .. })
        ));
        assert!(matches!(
            desktop_file_plugin.open_url(&format!("{safe_url}? launch=1")),
            Err(OpenerError::InvalidUrl { .. })
        ));
        assert!(mock.actions().is_empty());

        desktop_file_plugin
            .open_url(&safe_url)
            .expect("path-validated file:// inside allowed root must open cleanly");
        assert_eq!(mock.actions(), vec![RecordedAction::Path(safe_doc)]);

        // 3. Hard-denied schemes remain blocked on desktop even if caller calls allow_scheme.
        let desktop_unsafe_attempt = OpenerPlugin::new(Arc::clone(&mock))
            .allow_scheme("javascript")
            .allow_scheme("data")
            .allow_scheme("vbscript");
        for (raw, scheme_name) in [
            ("javascript:alert(1)", "javascript"),
            ("data:text/html,<h1>x</h1>", "data"),
            ("vbscript:msgbox(1)", "vbscript"),
        ] {
            assert!(matches!(
                desktop_unsafe_attempt.open_url(raw),
                Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == scheme_name
            ));
        }
    }

    #[test]
    fn open_path_and_reveal_path_reject_option_injection_and_control_chars_even_if_file_exists() {
        let dir = TempDir::new().expect("tempdir");
        let dash_file = Path::new("-rf");
        let mock = Arc::new(MockOpenerBackend::default());
        let plugin = OpenerPlugin::new(Arc::clone(&mock));

        for bad in [
            dash_file,
            Path::new("--help"),
            Path::new("/tmp/bad\0path.txt"),
            Path::new("/tmp/bad\npath.txt"),
            Path::new("/select,C:\\Windows\\System32\\calc.exe"),
        ] {
            assert!(
                matches!(
                    plugin.open_path(bad),
                    Err(OpenerError::ExecutionFailed { .. })
                ),
                "open_path must reject {bad:?}"
            );
            assert!(
                matches!(
                    plugin.reveal_path(bad),
                    Err(OpenerError::ExecutionFailed { .. })
                ),
                "reveal_path must reject {bad:?}"
            );
        }

        // A file inside an existing directory whose filename starts with `-` is safe when
        // addressed via its full path (starts with `/`, not `-`).
        let nested_dash = dir.path().join("-notes.txt");
        fs::write(&nested_dash, "ok").unwrap();
        plugin
            .open_path(&nested_dash)
            .expect("absolute path to dash-named file inside dir is safe");
        assert_eq!(mock.actions(), vec![RecordedAction::Path(nested_dash)]);
    }

    #[test]
    fn opener_validates_paths_supports_directories_and_propagates_backend_errors() {
        let dir = TempDir::new().expect("create temp dir");
        let existing = dir.path().join("report.txt");
        let missing = dir.path().join("does-not-exist.txt");
        fs::write(&existing, "hello").expect("create temp file");

        let mock = Arc::new(MockOpenerBackend::default());
        let plugin = OpenerPlugin::new(Arc::clone(&mock));

        assert!(matches!(
            plugin.open_path(&missing),
            Err(OpenerError::PathNotFound { ref path }) if path == &missing
        ));
        assert!(matches!(
            plugin.reveal_path(&missing),
            Err(OpenerError::PathNotFound { ref path }) if path == &missing
        ));
        assert!(matches!(
            plugin.open_path(Path::new("")),
            Err(OpenerError::PathNotFound { ref path }) if path == Path::new("")
        ));
        assert!(mock.actions().is_empty());

        plugin.open_path(&existing).expect("open existing file");
        plugin.reveal_path(&existing).expect("reveal existing file");
        plugin
            .open_path(dir.path())
            .expect("open existing directory");
        plugin
            .reveal_path(dir.path())
            .expect("reveal existing directory");

        assert_eq!(
            mock.actions(),
            vec![
                RecordedAction::Path(existing.clone()),
                RecordedAction::Reveal(existing.clone()),
                RecordedAction::Path(dir.path().to_path_buf()),
                RecordedAction::Reveal(dir.path().to_path_buf()),
            ]
        );

        // Backend execution errors must propagate with exact target and cause.
        mock.set_next_error(Some("xdg-open exited with status 1"));
        assert!(matches!(
            plugin.open_url("https://draki.dev"),
            Err(OpenerError::ExecutionFailed {
                ref target,
                ref message,
            }) if target == "https://draki.dev/" && message == "xdg-open exited with status 1"
        ));
        assert!(matches!(
            plugin.open_path(&existing),
            Err(OpenerError::ExecutionFailed {
                ref target,
                ref message,
            }) if target == &existing.display().to_string()
                && message == "xdg-open exited with status 1"
        ));
    }

    #[test]
    fn opener_plugin_handles_system_events_through_app_lifecycle() {
        let dir = TempDir::new().expect("create temp dir");
        let file_path = dir.path().join("notes.md");
        let missing_path = dir.path().join("missing.md");
        fs::write(&file_path, "# Notes").expect("write notes fixture");

        let mock = Arc::new(MockOpenerBackend::default());
        let mut host = AppLifecycle::with_target_and_capacity(
            "DrakiBrowser",
            "dev.draki.browser",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(OpenerPlugin::new(Arc::clone(&mock)))
            .expect("opener supports ALL_TARGETS");
        host.boot().expect("boot opener plugin");

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "opener",
            "open_url",
            "https://example.com",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "opener",
            "open_url",
            "javascript:void(0)",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "opener",
            "open_path",
            file_path.to_string_lossy().as_ref(),
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "opener",
            "reveal_path",
            file_path.to_string_lossy().as_ref(),
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "opener",
            "reveal_path",
            missing_path.to_string_lossy().as_ref(),
        )));

        let mut events = Vec::with_capacity(6);
        for _ in 0..5 {
            if let AppCommand::Plugin(ev) = rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("expected opener reply before error injection")
            {
                events.push(ev);
            }
        }

        mock.set_next_error(Some("launcher crashed"));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "opener",
            "open_url",
            "https://failing.example",
        )));

        // Foreign plugin events and unknown/result kinds must be ignored without feedback loops.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "other",
            "open_url",
            "https://ignored.example",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "opener",
            "opened",
            "https://example.com",
        )));

        if let AppCommand::Plugin(ev) = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected 6th opener reply")
        {
            events.push(ev);
        }
        assert!(rx.try_recv().is_err());

        assert_eq!(events.len(), 6);
        assert!(events.iter().all(|ev| ev.plugin == "opener"));
        assert_eq!(
            events[0],
            PluginEvent::new("opener", "opened", "https://example.com")
        );
        assert_eq!(events[1].kind, "error");
        assert!(events[1].payload.contains("javascript"));
        assert_eq!(
            events[2],
            PluginEvent::new("opener", "opened", file_path.to_string_lossy().as_ref())
        );
        assert_eq!(
            events[3],
            PluginEvent::new("opener", "revealed", file_path.to_string_lossy().as_ref())
        );
        assert_eq!(events[4].kind, "error");
        assert!(events[4].payload.contains("does not exist"));
        assert_eq!(events[5].kind, "error");
        assert!(events[5].payload.contains("launcher crashed"));

        assert_eq!(
            mock.actions(),
            vec![
                RecordedAction::Url("https://example.com/".to_string()),
                RecordedAction::Path(file_path.clone()),
                RecordedAction::Reveal(file_path),
            ]
        );
    }

    #[test]
    fn web_opener_enforces_schemes_records_urls_and_rejects_local_paths() {
        let dir = TempDir::new().expect("create temp dir");
        let existing = dir.path().join("demo.txt");
        fs::write(&existing, "hi").expect("write temp file");

        let plugin = OpenerPlugin::web();
        assert_eq!(plugin.supported_engines(), ALL_ENGINES);
        assert!(plugin.metadata().supports_engine(EngineKind::Gpui));
        assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

        plugin.open_url("https://draki.dev/web").unwrap();
        assert_eq!(
            plugin.backend().opened_urls(),
            vec!["https://draki.dev/web".to_string()]
        );

        assert!(matches!(
            plugin.open_url("javascript:alert(1)"),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "javascript"
        ));
        assert!(matches!(
            plugin
                .backend()
                .open_url(&Url::parse("file:///etc/passwd").unwrap()),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "file"
        ));
        assert!(matches!(
            plugin.open_path(&existing),
            Err(OpenerError::Unsupported(_))
        ));
        assert!(matches!(
            plugin.reveal_path(&existing),
            Err(OpenerError::Unsupported(_))
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "WebOpenerApp",
            "dev.draki.webopener",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        host.register_plugin(plugin)
            .expect("opener plugin must support EngineKind::Gpui + TargetPlatform::Wasm");
        host.boot().unwrap();
    }

    #[test]
    fn web_opener_syncs_allowed_schemes_enforces_hard_denylist_bounds_urls_and_skips_exists_check()
    {
        // 1. Single source of truth: OpenerPlugin::web().allow_scheme("draki") works end-to-end.
        let custom_web = OpenerPlugin::web().allow_scheme("draki");
        assert!(custom_web.backend().allowed_schemes().is_allowed("draki"));
        custom_web
            .open_url("draki://open/workspace")
            .expect("custom allowed scheme must succeed through WebOpener");
        assert_eq!(
            custom_web.backend().opened_urls(),
            vec!["draki://open/workspace".to_string()]
        );

        // Shared Arc<WebOpener> also respects OpenerPlugin::allow_scheme.
        let shared_web = Arc::new(WebOpener::new());
        let arc_plugin = OpenerPlugin::new(Arc::clone(&shared_web)).allow_scheme("draki");
        arc_plugin
            .open_url("draki://from-arc")
            .expect("Arc<WebOpener> must honor plugin allow_scheme");
        assert_eq!(
            shared_web.opened_urls(),
            vec!["draki://from-arc".to_string()]
        );

        // Pre-configured WebOpener::with_allowed_schemes is inherited (not unioned with defaults).
        let preconfigured = OpenerPlugin::new(WebOpener::with_allowed_schemes(
            AllowedSchemes::from_schemes(["draki"]),
        ));
        preconfigured
            .open_url("draki://inherited")
            .expect("OpenerPlugin::new must inherit backend's initial allowed schemes");
        assert!(matches!(
            preconfigured.open_url("https://example.com"),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "https"
        ));

        // with_allowed_schemes on OpenerPlugin::web() syncs into WebOpener and replaces defaults.
        let replaced_policy =
            OpenerPlugin::web().with_allowed_schemes(AllowedSchemes::from_schemes(["draki"]));
        assert!(
            replaced_policy
                .backend()
                .allowed_schemes()
                .is_allowed("draki")
        );
        assert!(
            !replaced_policy
                .backend()
                .allowed_schemes()
                .is_allowed("https")
        );
        replaced_policy
            .open_url("draki://synced")
            .expect("synced custom scheme must succeed");
        assert!(matches!(
            replaced_policy.open_url("https://example.com"),
            Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == "https"
        ));

        // Hard browser unsafe-scheme denylist still blocks dangerous schemes even if allow_scheme is called.
        let unsafe_attempt = OpenerPlugin::web()
            .allow_scheme("javascript")
            .allow_scheme("vbscript")
            .allow_scheme("data")
            .allow_scheme("file");
        for (raw, expected_scheme) in [
            ("javascript:alert(1)", "javascript"),
            ("vbscript:msgbox(1)", "vbscript"),
            ("data:text/html,<h1>x</h1>", "data"),
            ("file:///etc/passwd", "file"),
        ] {
            assert!(
                matches!(
                    unsafe_attempt.open_url(raw),
                    Err(OpenerError::BlockedScheme { ref scheme, .. }) if scheme == expected_scheme
                ),
                "WebOpener must always reject `{raw}`"
            );
        }
        assert!(
            unsafe_attempt.backend().opened_urls().is_empty(),
            "rejected unsafe schemes must never enter opened_urls"
        );

        // 2. Non-existent local paths return Unsupported (NOT PathNotFound) through WebOpener.
        let dir = TempDir::new().expect("create temp dir");
        let nonexistent = dir.path().join("does-not-exist.txt");
        assert!(matches!(
            custom_web.open_path(&nonexistent),
            Err(OpenerError::Unsupported(_))
        ));
        assert!(matches!(
            custom_web.reveal_path(&nonexistent),
            Err(OpenerError::Unsupported(_))
        ));

        // 3. Opened URLs ring buffer enforces FIFO eviction and clamps capacity 0 -> 1.
        let bounded = OpenerPlugin::new(WebOpener::new().with_max_opened_urls(2));
        for idx in 1..=4 {
            bounded
                .open_url(&format!("https://draki.dev/{idx}"))
                .unwrap();
        }
        assert_eq!(
            bounded.backend().opened_urls(),
            vec![
                "https://draki.dev/3".to_string(),
                "https://draki.dev/4".to_string(),
            ]
        );

        let cap_zero = OpenerPlugin::new(WebOpener::new().with_max_opened_urls(0));
        cap_zero.open_url("https://draki.dev/first").unwrap();
        cap_zero.open_url("https://draki.dev/second").unwrap();
        assert_eq!(
            cap_zero.backend().opened_urls(),
            vec!["https://draki.dev/second".to_string()]
        );

        // 4. Backend-driven targets/engines: SystemOpener is desktop-only, WebOpener is all.
        assert_eq!(custom_web.supported_targets(), ALL_TARGETS);
        assert_eq!(custom_web.supported_engines(), ALL_ENGINES);
        let sys = OpenerPlugin::system();
        assert_eq!(sys.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(sys.supported_engines(), DESKTOP_ENGINES);
        assert!(!sys.metadata().supports_target(TargetPlatform::Wasm));
        assert!(sys.metadata().supports_engine(EngineKind::Iced));
        assert!(sys.metadata().supports_engine(EngineKind::Gpui));

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebSysOpenerReject",
            "dev.draki.websysopenerreject",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            4,
        );
        assert!(matches!(
            wasm_host.register_plugin(sys),
            Err(draki_runtime::PluginError::UnsupportedPlatform {
                plugin: "opener",
                target: TargetPlatform::Wasm,
            })
        ));
    }

    #[test]
    fn path_policy_blocks_executables_unless_opted_in_and_enforces_allowed_roots() {
        let dir = TempDir::new().expect("create temp dir");
        let other = TempDir::new().expect("create outside dir");
        let notes = dir.path().join("notes.md");
        let script = dir.path().join("run.sh");
        let bundle = dir.path().join("Helper.app");
        let outside = other.path().join("notes.md");
        fs::write(&notes, "ok").unwrap();
        fs::write(&script, "#!/bin/sh\n").unwrap();
        fs::create_dir(&bundle).unwrap();
        fs::write(&outside, "no").unwrap();

        let mock = Arc::new(MockOpenerBackend::default());
        let plugin = OpenerPlugin::new(Arc::clone(&mock)).with_allowed_roots([dir.path()]);

        plugin.open_path(&notes).expect("markdown inside root");
        plugin
            .reveal_path(&notes)
            .expect("reveal markdown inside root");
        for blocked in [&script, &bundle] {
            assert!(
                matches!(
                    plugin.open_path(blocked),
                    Err(OpenerError::BlockedExecutable { ref path }) if path == blocked
                ),
                "open_path must block {blocked:?}"
            );
            assert!(
                matches!(
                    plugin.reveal_path(blocked),
                    Err(OpenerError::BlockedExecutable { ref path }) if path == blocked
                ),
                "reveal_path must block {blocked:?}"
            );
        }
        assert!(matches!(
            plugin.open_path(&outside),
            Err(OpenerError::OutsideAllowedRoot { ref path }) if path == &outside
        ));
        assert!(mock.actions().iter().all(|action| matches!(
            action,
            RecordedAction::Path(path) | RecordedAction::Reveal(path) if path == &notes
        )));

        let opted_in = OpenerPlugin::new(Arc::clone(&mock)).allow_executable_paths(true);
        opted_in
            .open_path(&script)
            .expect("explicit opt-in allows scripts");
        assert!(mock.actions().iter().any(|action| matches!(
            action,
            RecordedAction::Path(path) if path == &script
        )));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.path().join("escape-link");
            symlink(other.path(), &link).expect("symlink");
            let via_link = link.join("notes.md");
            assert!(
                matches!(
                    plugin.open_path(&via_link),
                    Err(OpenerError::OutsideAllowedRoot { .. })
                ),
                "symlink escaping the allowed root must be rejected"
            );
        }
    }

    #[test]
    fn empty_or_blank_allowed_roots_fail_closed_on_real_and_mock_backends() {
        let dir = TempDir::new().expect("tempdir");
        let note = dir.path().join("note.txt");
        fs::write(&note, "hello").expect("write note");

        let mock = Arc::new(RecordingOpenerBackend::new());
        let empty_roots_plugin =
            OpenerPlugin::new(Arc::clone(&mock)).with_allowed_roots(Vec::<PathBuf>::new());
        assert!(empty_roots_plugin.path_policy().is_root_restricted());
        assert!(matches!(
            empty_roots_plugin.open_path(&note),
            Err(OpenerError::OutsideAllowedRoot { .. })
        ));
        assert!(matches!(
            empty_roots_plugin.reveal_path(&note),
            Err(OpenerError::OutsideAllowedRoot { .. })
        ));

        let blank_root_plugin = OpenerPlugin::new(Arc::clone(&mock)).with_allowed_roots([""]);
        assert!(matches!(
            blank_root_plugin.open_path(&note),
            Err(OpenerError::OutsideAllowedRoot { .. })
        ));
        assert!(mock.actions().is_empty());

        let unrestricted = OpenerPlugin::new(Arc::clone(&mock)).with_path_policy(
            PathPolicy::new()
                .deny_all_roots()
                .without_root_restriction(),
        );
        assert!(!unrestricted.path_policy().is_root_restricted());
        unrestricted
            .open_path(&note)
            .expect("explicit without_root_restriction restores non-root-sandboxed mode");
    }

    #[test]
    fn on_event_offloads_blocking_os_launch_without_stalling_caller_thread() {
        struct GatedOpenerBackend {
            entered_tx: std::sync::mpsc::SyncSender<()>,
            release_rx: Mutex<std::sync::mpsc::Receiver<()>>,
        }

        impl OpenerBackend for GatedOpenerBackend {
            fn open_url(&self, _url: &Url) -> Result<(), OpenerError> {
                let _ = self.entered_tx.send(());
                let _ = draki_runtime::lock_or_recover(&self.release_rx).recv();
                Ok(())
            }

            fn open_path(&self, _path: &Path) -> Result<(), OpenerError> {
                Ok(())
            }

            fn reveal_in_file_manager(&self, _path: &Path) -> Result<(), OpenerError> {
                Ok(())
            }
        }

        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
        let backend = GatedOpenerBackend {
            entered_tx,
            release_rx: Mutex::new(release_rx),
        };

        let mut host = AppLifecycle::new(
            "OpenerOffload",
            "dev.draki.opener.offload",
            EngineKind::Gpui,
        );
        let rx = host.command_receiver();
        host.register_plugin(OpenerPlugin::new(backend)).unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "opener",
            "open_url",
            "https://draki.dev",
        )));

        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("worker must enter backend without blocking caller");
        assert!(rx.try_recv().is_err());

        release_tx.send(()).expect("release worker");
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
            AppCommand::Plugin(PluginEvent::new("opener", "opened", "https://draki.dev"))
        );
        host.shutdown();
    }
}
