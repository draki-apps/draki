//! Embedded HTTP + WebSocket DevTools server and single-file Web UI for Draki applications.

pub mod hub;
pub mod protocol;
pub mod server;
pub mod ws;

use std::io;
use std::sync::Arc;

pub use hub::{COMMAND_CHANNEL_CAPACITY, DevToolsHub, MAX_ACTION_LOG_ENTRIES};
pub use protocol::{
    ActionLogEntry, DevToolsCommand, DevToolsSnapshot, PerfSummary, RouterSnapshot, StyleOverride,
    ThemeSnapshot, parse_hex_rgba,
};
pub use server::DevToolsServer;

const DEFAULT_DEVTOOLS_PORT: u16 = 9229;
const PORT_FALLBACK_SPAN: u16 = 10;

/// Active DevTools server session owned by the running Draki application shell.
pub struct DevToolsSession {
    server: DevToolsServer,
}

impl DevToolsSession {
    /// Starts a DevTools session when `DRAKI_DEVTOOLS` is truthy (`1`/`true`/`yes`) or
    /// `DRAKI_DEVTOOLS_PORT` is set. Falls back through ports `9229..=9239` and finally an
    /// ephemeral port if the default port is already in use.
    pub fn start_from_env(engine: &str, app_title: &str, manifest_json: &str) -> Option<Self> {
        let port_env = std::env::var("DRAKI_DEVTOOLS_PORT")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let flag_enabled = std::env::var("DRAKI_DEVTOOLS")
            .ok()
            .map(|v| v.trim().to_ascii_lowercase())
            .is_some_and(|v| matches!(v.as_str(), "1" | "true" | "yes"));

        if !flag_enabled && port_env.is_none() {
            return None;
        }

        let preferred_port = port_env
            .as_deref()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(DEFAULT_DEVTOOLS_PORT);

        let hub = DevToolsHub::new(engine, app_title, manifest_json);
        let server = bind_with_fallback(preferred_port, hub).ok()?;
        eprintln!(
            "[draki-devtools] DevTools ready at http://127.0.0.1:{}",
            server.port()
        );
        Some(Self { server })
    }

    pub fn start_on_port(
        port: u16,
        engine: &str,
        app_title: &str,
        manifest_json: &str,
    ) -> io::Result<Self> {
        let hub = DevToolsHub::new(engine, app_title, manifest_json);
        let server = DevToolsServer::start(port, hub)?;
        Ok(Self { server })
    }

    pub fn hub(&self) -> &Arc<DevToolsHub> {
        self.server.hub()
    }

    pub fn port(&self) -> u16 {
        self.server.port()
    }

    pub fn url(&self) -> String {
        self.server.url()
    }
}

fn bind_with_fallback(preferred_port: u16, hub: Arc<DevToolsHub>) -> io::Result<DevToolsServer> {
    if preferred_port == 0 {
        return DevToolsServer::start(0, hub);
    }

    let end_port = preferred_port.saturating_add(PORT_FALLBACK_SPAN);
    let mut last_err = None;
    for candidate in preferred_port..=end_port {
        match DevToolsServer::start(candidate, Arc::clone(&hub)) {
            Ok(server) => return Ok(server),
            Err(err) => last_err = Some(err),
        }
    }

    DevToolsServer::start(0, hub).map_err(|err| last_err.unwrap_or(err))
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard};

    static GLOBAL_RUNTIME_DEBUG_LOCK: Mutex<()> = Mutex::new(());

    /// Serializes tests mutating global `draki_runtime::{anim_debug, chart_debug}` state
    /// and resets both registries on lock acquisition and drop.
    pub(crate) struct RuntimeDebugGuard {
        _lock: MutexGuard<'static, ()>,
    }

    impl RuntimeDebugGuard {
        pub(crate) fn lock() -> Self {
            let lock = GLOBAL_RUNTIME_DEBUG_LOCK
                .lock()
                .expect("runtime debug test lock poisoned");
            reset_all();
            Self { _lock: lock }
        }
    }

    impl Drop for RuntimeDebugGuard {
        fn drop(&mut self) {
            reset_all();
        }
    }

    fn reset_all() {
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_starts_on_ephemeral_port_and_exposes_url_and_hub() {
        let session = DevToolsSession::start_on_port(0, "iced", "Session Test", "{}")
            .expect("start session");
        assert_ne!(session.port(), 0);
        assert_eq!(session.url(), format!("http://127.0.0.1:{}", session.port()));
        assert_eq!(session.hub().snapshot().app_title, "Session Test");
    }
}
