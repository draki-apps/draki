//! Cross-platform clipboard read/write and RAII change-watcher plugin for Draki.

mod backend;
mod error;
mod watcher;

use std::sync::Arc;
use std::time::Duration;

use draki_runtime::{
    BootContext, DrakiPlugin, EngineKind, PluginError, SystemEvent, TargetPlatform,
    extract_plugin_correlation_id, json_escape_string,
};

pub use backend::{
    ClipboardBackend, ClipboardImage, InMemoryClipboard, MockIoClipboardBackend, SystemClipboard,
    WebClipboard,
};
pub use error::ClipboardError;
pub use watcher::{ClipboardListener, ClipboardWatcher, DummyClipboardListener};

/// Default polling interval used when clipboard watching is enabled.
pub const DEFAULT_WATCH_INTERVAL: Duration = Duration::from_millis(250);

/// Maximum UTF-8 byte length permitted for clipboard text payloads (16 MiB).
pub const MAX_CLIPBOARD_TEXT_BYTES: usize = 16 * 1024 * 1024;

/// Maximum RGBA8 buffer byte length permitted for clipboard images (128 MiB).
pub const MAX_CLIPBOARD_IMAGE_BYTES: usize = 128 * 1024 * 1024;

/// Maximum raw JSON payload byte length accepted for `clipboard` plugin events.
pub const MAX_CLIPBOARD_EVENT_PAYLOAD_BYTES: usize = MAX_CLIPBOARD_TEXT_BYTES + 4096;

/// Cross-platform clipboard plugin with optional background change watching managed via RAII.
pub struct ClipboardPlugin<B = SystemClipboard, L = DummyClipboardListener>
where
    B: ClipboardBackend + ?Sized + 'static,
    L: ClipboardListener + ?Sized + 'static,
{
    backend: Arc<B>,
    listener: Arc<L>,
    watch_interval: Option<Duration>,
    watcher: Option<ClipboardWatcher>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: draki_runtime::PluginTaskWorker,
}

impl ClipboardPlugin<SystemClipboard, DummyClipboardListener> {
    /// Creates a clipboard plugin backed by [`SystemClipboard`].
    ///
    /// When `draki_runtime::mock_io::global_hub()` is active (e.g. `DRAKI_MOCK_IO=1`), the
    /// backend is a [`MockIoClipboardBackend`] and the OS pasteboard is never touched.
    pub fn system() -> Result<Self, ClipboardError> {
        Ok(Self::new(Arc::new(SystemClipboard::new()?)))
    }
}

impl ClipboardPlugin<WebClipboard, DummyClipboardListener> {
    /// Creates a clipboard plugin backed by [`WebClipboard`] for Web/DOM targets.
    pub fn web() -> Self {
        Self::new(Arc::new(WebClipboard::new()))
    }
}

impl<B> ClipboardPlugin<B, DummyClipboardListener>
where
    B: ClipboardBackend + ?Sized + 'static,
{
    pub fn new(backend: Arc<B>) -> Self {
        Self {
            backend,
            listener: Arc::new(DummyClipboardListener),
            watch_interval: None,
            watcher: None,
            #[cfg(not(target_arch = "wasm32"))]
            worker: draki_runtime::PluginTaskWorker::new("clipboard"),
        }
    }
}

impl<B, L> ClipboardPlugin<B, L>
where
    B: ClipboardBackend + ?Sized + 'static,
    L: ClipboardListener + ?Sized + 'static,
{
    pub fn with_listener<NewL>(self, listener: Arc<NewL>) -> ClipboardPlugin<B, NewL>
    where
        NewL: ClipboardListener + ?Sized + 'static,
    {
        ClipboardPlugin {
            backend: self.backend,
            listener,
            watch_interval: self.watch_interval,
            watcher: self.watcher,
            #[cfg(not(target_arch = "wasm32"))]
            worker: self.worker,
        }
    }

    pub fn with_watching(mut self, interval: Duration) -> Result<Self, ClipboardError> {
        if interval.is_zero() {
            return Err(ClipboardError::InvalidPollInterval);
        }
        self.watch_interval = Some(interval);
        Ok(self)
    }

    pub fn with_default_watching(mut self) -> Self {
        self.watch_interval = Some(DEFAULT_WATCH_INTERVAL);
        self
    }

    pub fn without_watching(mut self) -> Self {
        self.watch_interval = None;
        self
    }

    pub fn backend(&self) -> &Arc<B> {
        &self.backend
    }

    pub fn is_watching(&self) -> bool {
        self.watcher.is_some()
    }

    pub fn read_text(&self) -> Result<String, ClipboardError> {
        let text = self.backend.read_text()?;
        backend::validate_clipboard_text_len(&text)?;
        Ok(text)
    }

    pub fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        backend::validate_clipboard_text_len(text)?;
        self.backend.write_text(text)
    }

    pub fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        let image = self.backend.read_image()?;
        image.validate()?;
        Ok(image)
    }

    pub fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        image.validate()?;
        self.backend.write_image(image)
    }

    pub fn clear(&self) -> Result<(), ClipboardError> {
        self.backend.clear()
    }
}

impl<B, L> DrakiPlugin for ClipboardPlugin<B, L>
where
    B: ClipboardBackend + ?Sized + 'static,
    L: ClipboardListener + ?Sized + 'static,
{
    fn name(&self) -> &'static str {
        "clipboard"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.backend.supported_engines()
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        let Some(interval) = self.watch_interval else {
            return Ok(());
        };
        if !ctx.target().is_desktop() {
            return Ok(());
        }
        self.watcher.take();
        let watcher = ClipboardWatcher::start(
            Arc::clone(&self.backend),
            Arc::clone(&self.listener),
            ctx.handle().clone(),
            interval,
        )
        .map_err(|err| PluginError::InitFailed {
            plugin: self.name(),
            message: err.to_string(),
        })?;
        self.watcher = Some(watcher);
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != self.name() {
            return;
        }
        if !matches!(
            plugin_event.kind.as_str(),
            "read_text" | "write_text" | "clear"
        ) {
            return;
        }
        if plugin_event.payload.len() > MAX_CLIPBOARD_EVENT_PAYLOAD_BYTES {
            let err_payload = format!(
                "{{\"kind\":\"{}\",\"error\":\"clipboard event payload exceeds maximum allowed size ({MAX_CLIPBOARD_EVENT_PAYLOAD_BYTES} bytes)\"}}",
                json_escape_string(&plugin_event.kind)
            );
            #[cfg(not(target_arch = "wasm32"))]
            {
                let handle = ctx.handle().clone();
                if let Err(submit_err) = self.worker.submit(move || {
                    let _ = handle.emit_plugin_event("clipboard", "error", err_payload);
                }) {
                    let fallback =
                        draki_runtime::StructuredPluginError::new(submit_err.to_string())
                            .with_kind(&plugin_event.kind)
                            .to_json_string();
                    let _ = ctx
                        .handle()
                        .emit_plugin_event("clipboard", "error", fallback);
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = ctx
                    .handle()
                    .emit_plugin_event("clipboard", "error", err_payload);
            }
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let backend = Arc::clone(&self.backend);
            let kind = plugin_event.kind.clone();
            let raw = plugin_event.payload.clone();
            let handle = ctx.handle().clone();
            if let Err(err) = self.worker.submit(move || {
                dispatch_clipboard_command(&*backend, &kind, &raw, &handle);
            }) {
                let err_payload = draki_runtime::StructuredPluginError::new(err.to_string())
                    .with_kind(&plugin_event.kind)
                    .with_correlation_from_payload(&plugin_event.payload)
                    .to_json_string();
                let _ = ctx
                    .handle()
                    .emit_plugin_event("clipboard", "error", err_payload);
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            dispatch_clipboard_command(
                &*self.backend,
                &plugin_event.kind,
                &plugin_event.payload,
                ctx.handle(),
            );
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.watcher.take();
        #[cfg(not(target_arch = "wasm32"))]
        self.worker.stop();
    }
}

fn dispatch_clipboard_command<B: ClipboardBackend + ?Sized>(
    backend: &B,
    kind: &str,
    raw: &str,
    handle: &draki_runtime::AppHandle,
) {
    let outcome: Result<String, ClipboardError> = match kind {
        "read_text" => match backend.read_text() {
            Ok(text) => backend::validate_clipboard_text_len(&text)
                .map(|()| format!("\"text\":\"{}\"", json_escape_string(&text))),
            Err(ClipboardError::Empty) => Ok("\"text\":null".to_string()),
            Err(err) => Err(err),
        },
        "write_text" => parse_write_text_payload(raw)
            .and_then(|text| {
                backend::validate_clipboard_text_len(&text)?;
                backend.write_text(&text)
            })
            .map(|()| "\"ok\":true".to_string()),
        "clear" => backend.clear().map(|()| "\"ok\":true".to_string()),
        _ => return,
    };

    let (result_kind, body) = match outcome {
        Ok(body) => (format!("{kind}_result"), body),
        Err(err) => (
            "error".to_string(),
            format!(
                "\"kind\":\"{kind}\",\"error\":\"{}\"",
                json_escape_string(&err.to_string())
            ),
        ),
    };
    let mut payload = format!("{{{body}");
    if raw.len() <= MAX_CLIPBOARD_EVENT_PAYLOAD_BYTES
        && let Some(correlation_id) = extract_plugin_correlation_id(raw)
    {
        payload.push_str(",\"correlationId\":\"");
        payload.push_str(&json_escape_string(&correlation_id));
        payload.push('"');
    }
    payload.push('}');
    let _ = handle.emit_plugin_event("clipboard", result_kind, payload);
}

/// Extracts the text from a `write_text` payload: a JSON string, or an object with a string
/// `text` field (alongside an optional `correlationId`).
fn parse_write_text_payload(raw: &str) -> Result<String, ClipboardError> {
    if raw.len() > MAX_CLIPBOARD_EVENT_PAYLOAD_BYTES {
        return Err(ClipboardError::Backend(format!(
            "clipboard event payload exceeds maximum allowed size ({MAX_CLIPBOARD_EVENT_PAYLOAD_BYTES} bytes)"
        )));
    }
    let invalid = || {
        ClipboardError::Backend(
            "invalid `write_text` payload (expected a JSON string or {\"text\": string})"
                .to_string(),
        )
    };
    match serde_json::from_str::<serde_json::Value>(raw).map_err(|_| invalid())? {
        serde_json::Value::String(text) => Ok(text),
        serde_json::Value::Object(map) => match map.get("text") {
            Some(serde_json::Value::String(text)) => Ok(text.clone()),
            _ => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use draki_runtime::{
        ALL_ENGINES, ALL_TARGETS, AppCommand, AppLifecycle, CommandTryRecvError, DESKTOP_ENGINES,
        DESKTOP_TARGETS, EngineKind, PluginEvent,
    };

    use super::*;

    struct ChannelListener {
        tx: flume::Sender<String>,
    }

    impl ClipboardListener for ChannelListener {
        fn on_change(&self, text: &str) {
            let _ = self.tx.try_send(text.to_string());
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum PollSnapshot {
        Text(String),
        Empty,
        Occupied,
    }

    struct ObservingClipboard {
        inner: InMemoryClipboard,
        occupied: AtomicBool,
        poll_tx: flume::Sender<PollSnapshot>,
    }

    impl ObservingClipboard {
        fn with_text(text: &str, poll_tx: flume::Sender<PollSnapshot>) -> Self {
            Self {
                inner: InMemoryClipboard::with_text(text),
                occupied: AtomicBool::new(false),
                poll_tx,
            }
        }

        fn set_occupied(&self, occupied: bool) {
            self.occupied.store(occupied, Ordering::SeqCst);
        }
    }

    impl ClipboardBackend for ObservingClipboard {
        fn read_text(&self) -> Result<String, ClipboardError> {
            if self.occupied.load(Ordering::SeqCst) {
                let _ = self.poll_tx.try_send(PollSnapshot::Occupied);
                return Err(ClipboardError::Occupied);
            }
            let res = self.inner.read_text();
            let snapshot = match &res {
                Ok(text) => PollSnapshot::Text(text.clone()),
                Err(ClipboardError::Empty) => PollSnapshot::Empty,
                Err(_) => PollSnapshot::Occupied,
            };
            let _ = self.poll_tx.try_send(snapshot);
            res
        }

        fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
            self.inner.write_text(text)
        }

        fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
            self.inner.read_image()
        }

        fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
            self.inner.write_image(image)
        }

        fn clear(&self) -> Result<(), ClipboardError> {
            self.inner.clear()
        }
    }

    struct FailingClipboard {
        error_kind: Mutex<u8>,
    }

    impl FailingClipboard {
        fn new(kind: u8) -> Self {
            Self {
                error_kind: Mutex::new(kind),
            }
        }

        fn err(&self) -> ClipboardError {
            let kind = *draki_runtime::lock_or_recover(&self.error_kind);
            match kind {
                0 => ClipboardError::Occupied,
                1 => ClipboardError::Unsupported("headless test".to_string()),
                _ => ClipboardError::Backend("os pasteboard failed".to_string()),
            }
        }
    }

    impl ClipboardBackend for FailingClipboard {
        fn read_text(&self) -> Result<String, ClipboardError> {
            Err(self.err())
        }

        fn write_text(&self, _text: &str) -> Result<(), ClipboardError> {
            Err(self.err())
        }

        fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
            Err(self.err())
        }

        fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
            image.validate()?;
            Err(self.err())
        }

        fn clear(&self) -> Result<(), ClipboardError> {
            Err(self.err())
        }
    }

    #[test]
    fn in_memory_clipboard_handles_text_image_overwrite_and_clear() {
        let clipboard = InMemoryClipboard::new();

        assert!(matches!(clipboard.read_text(), Err(ClipboardError::Empty)));
        assert!(matches!(clipboard.read_image(), Err(ClipboardError::Empty)));

        clipboard.write_text("hello draki").expect("write text");
        assert_eq!(clipboard.read_text().expect("read text"), "hello draki");
        assert!(matches!(clipboard.read_image(), Err(ClipboardError::Empty)));

        let pixels = vec![255, 0, 0, 255, 0, 255, 0, 255];
        let img = ClipboardImage::new(2, 1, pixels).expect("valid 2x1 RGBA image");
        clipboard.write_image(&img).expect("write image");
        assert_eq!(clipboard.read_image().expect("read image"), img);
        assert!(matches!(clipboard.read_text(), Err(ClipboardError::Empty)));

        // Overwriting an image with text replaces the image slot cleanly.
        clipboard
            .write_text("back to text")
            .expect("overwrite image with text");
        assert_eq!(clipboard.read_text().expect("read text"), "back to text");
        assert!(matches!(clipboard.read_image(), Err(ClipboardError::Empty)));

        clipboard.clear().expect("clear clipboard");
        assert!(matches!(clipboard.read_text(), Err(ClipboardError::Empty)));
    }

    #[test]
    fn clipboard_enforces_max_text_image_and_event_payload_bounds() {
        let clipboard = Arc::new(InMemoryClipboard::with_text("preserved"));
        let plugin = ClipboardPlugin::new(Arc::clone(&clipboard));

        let oversized_text = "x".repeat(MAX_CLIPBOARD_TEXT_BYTES + 1);
        assert!(matches!(
            plugin.write_text(&oversized_text),
            Err(ClipboardError::Backend(ref msg)) if msg.contains("exceeds maximum allowed size")
        ));
        assert_eq!(plugin.read_text().unwrap(), "preserved");

        // Image exceeding MAX_CLIPBOARD_IMAGE_BYTES (e.g. 8192 x 4097 x 4 = 134_250_496 > 128 MiB)
        // is rejected before allocating or storing.
        assert!(matches!(
            ClipboardImage::new(8192, 4097, Vec::new()),
            Err(ClipboardError::ImageSizeOverflow {
                width: 8192,
                height: 4097
            })
        ));

        let oversized_event = format!("\"{}\"", "y".repeat(MAX_CLIPBOARD_EVENT_PAYLOAD_BYTES));
        assert!(matches!(
            parse_write_text_payload(&oversized_event),
            Err(ClipboardError::Backend(ref msg)) if msg.contains("exceeds maximum allowed size")
        ));
    }

    #[test]
    fn clipboard_image_rejects_invalid_dimensions_buffers_and_preserves_existing_content() {
        assert!(matches!(
            ClipboardImage::new(0, 4, Vec::new()),
            Err(ClipboardError::ZeroImageDimensions {
                width: 0,
                height: 4
            })
        ));
        assert!(matches!(
            ClipboardImage::new(4, 0, Vec::new()),
            Err(ClipboardError::ZeroImageDimensions {
                width: 4,
                height: 0
            })
        ));
        assert!(matches!(
            ClipboardImage::new(2, 2, vec![0; 12]),
            Err(ClipboardError::InvalidImageBuffer {
                width: 2,
                height: 2,
                actual_bytes: 12,
                expected_bytes: 16,
            })
        ));
        assert!(matches!(
            ClipboardImage::new(2, 2, vec![0; 20]),
            Err(ClipboardError::InvalidImageBuffer {
                width: 2,
                height: 2,
                actual_bytes: 20,
                expected_bytes: 16,
            })
        ));
        assert!(matches!(
            ClipboardImage::new(usize::MAX, 2, Vec::new()),
            Err(ClipboardError::ImageSizeOverflow {
                width: usize::MAX,
                height: 2
            })
        ));
        assert!(matches!(
            ClipboardImage::new(usize::MAX / 2, 1, Vec::new()),
            Err(ClipboardError::ImageSizeOverflow {
                width,
                height: 1
            }) if width == usize::MAX / 2
        ));

        // Direct struct literal bypasses `new()`; `write_image` rejects it without clobbering state.
        let clipboard = InMemoryClipboard::with_text("keep-me");
        let raw_bad = ClipboardImage {
            width: 0,
            height: 2,
            rgba: Vec::new(),
        };
        assert!(matches!(
            clipboard.write_image(&raw_bad),
            Err(ClipboardError::ZeroImageDimensions {
                width: 0,
                height: 2
            })
        ));
        assert_eq!(clipboard.read_text().expect("prior text intact"), "keep-me");
    }

    #[test]
    fn clipboard_watcher_deduplicates_handles_clear_and_occupied_and_wakes_immediately() {
        let host = AppLifecycle::with_target_and_capacity(
            "ClipboardTest",
            "dev.draki.clip",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        let (poll_tx, poll_rx) = flume::bounded(32);
        let backend = Arc::new(ObservingClipboard::with_text("initial", poll_tx));
        let (seen_tx, seen_rx) = flume::bounded(8);
        let listener = Arc::new(ChannelListener { tx: seen_tx });

        let err = ClipboardWatcher::start(
            Arc::clone(&backend),
            Arc::clone(&listener),
            host.handle(),
            Duration::ZERO,
        )
        .err()
        .expect("zero poll interval must be rejected");
        assert!(matches!(err, ClipboardError::InvalidPollInterval));

        let watcher = ClipboardWatcher::start(
            Arc::clone(&backend),
            Arc::clone(&listener),
            host.handle(),
            Duration::from_millis(5),
        )
        .expect("start clipboard watcher");
        // Drain the synchronous baseline poll performed during `start()`.
        assert_eq!(
            poll_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("baseline poll recorded"),
            PollSnapshot::Text("initial".to_string())
        );

        backend.write_text("copied-1").expect("write copied-1");
        assert_eq!(
            seen_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("watcher notifies listener on first change"),
            "copied-1"
        );
        assert_eq!(
            cmd_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("watcher emits PluginEvent to AppHandle"),
            AppCommand::Plugin(PluginEvent::new("clipboard", "changed", "copied-1"))
        );

        let drain_polls = || {
            while poll_rx.try_recv().is_ok() {}
        };
        let wait_for_polls = |expected: PollSnapshot, required: usize| {
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut matched = 0;
            let mut observed = 0;
            while matched < required {
                let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                    panic!(
                        "timed out waiting for {required} polls of {expected:?}: \
                         matched {matched}/{required} across {observed} observed polls"
                    );
                };
                match poll_rx.recv_timeout(remaining) {
                    Ok(snapshot) => {
                        observed += 1;
                        if snapshot == expected {
                            matched += 1;
                        }
                    }
                    Err(err) => {
                        panic!(
                            "failed waiting for {required} polls of {expected:?} ({err}): \
                             matched {matched}/{required} across {observed} observed polls"
                        );
                    }
                }
            }
        };

        // Drain stale polls and wait for 2 post-transition polls matching "copied-1", proving the
        // 1st poll completely finished its match arm without emitting duplicates.
        drain_polls();
        wait_for_polls(PollSnapshot::Text("copied-1".to_string()), 2);
        assert_eq!(seen_rx.try_recv(), Err(flume::TryRecvError::Empty));
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));

        // Transient ClipboardError::Occupied must NOT reset `last_seen` or re-emit "copied-1".
        drain_polls();
        backend.set_occupied(true);
        wait_for_polls(PollSnapshot::Occupied, 2);

        drain_polls();
        backend.set_occupied(false);
        wait_for_polls(PollSnapshot::Text("copied-1".to_string()), 2);
        assert_eq!(seen_rx.try_recv(), Err(flume::TryRecvError::Empty));
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));

        // Clear clipboard, wait for 2 post-clear `Empty` polls (proving `last_seen = None`
        // completed), then re-copy the SAME text.
        drain_polls();
        backend.clear().expect("clear clipboard");
        wait_for_polls(PollSnapshot::Empty, 2);
        assert_eq!(seen_rx.try_recv(), Err(flume::TryRecvError::Empty));
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));

        backend
            .write_text("copied-1")
            .expect("re-write same text after clear");
        assert_eq!(
            seen_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("same text re-emits after clear"),
            "copied-1"
        );
        assert_eq!(
            cmd_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("AppHandle receives re-emitted event"),
            AppCommand::Plugin(PluginEvent::new("clipboard", "changed", "copied-1"))
        );

        drop(watcher);

        // Verify immediate wakeup on Drop even when poll_interval is 60 seconds.
        let long_watcher = ClipboardWatcher::start(
            Arc::clone(&backend),
            Arc::new(DummyClipboardListener),
            host.handle(),
            Duration::from_secs(60),
        )
        .expect("start long-interval watcher");

        let start = Instant::now();
        drop(long_watcher);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "watcher Drop must interrupt recv_timeout immediately without waiting out 60s interval"
        );
    }

    #[test]
    fn clipboard_plugin_integrates_with_lifecycle_stops_thread_and_propagates_errors() {
        let backend = Arc::new(InMemoryClipboard::new());
        let (seen_tx, seen_rx) = flume::bounded(8);
        let listener = Arc::new(ChannelListener { tx: seen_tx });

        // Reject zero watch interval and verify direct plugin read/write delegation.
        let err = ClipboardPlugin::new(Arc::clone(&backend))
            .with_watching(Duration::ZERO)
            .err()
            .expect("zero interval rejected");
        assert!(matches!(err, ClipboardError::InvalidPollInterval));

        let plugin = ClipboardPlugin::new(Arc::clone(&backend))
            .with_listener(Arc::clone(&listener))
            .without_watching()
            .with_watching(Duration::from_millis(5))
            .expect("configure watch interval");
        assert!(!plugin.is_watching());
        plugin.write_text("direct").expect("direct write");
        assert_eq!(plugin.read_text().expect("direct read"), "direct");
        let pixel = ClipboardImage::new(1, 1, vec![1, 2, 3, 255]).expect("1x1 image");
        plugin.write_image(&pixel).expect("direct image write");
        assert_eq!(plugin.read_image().expect("direct image read"), pixel);
        plugin.clear().expect("direct clear");

        let mut host = AppLifecycle::with_target_and_capacity(
            "ClipApp",
            "dev.draki.clipapp",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            16,
        );
        let cmd_rx = host.command_receiver();

        assert_eq!(Arc::strong_count(&backend), 2);
        assert_eq!(Arc::strong_count(&listener), 2);
        host.register_plugin(plugin)
            .expect("register clipboard plugin");
        host.boot().expect("boot starts watcher");

        // Strong counts rise to 3 while worker thread owns its clones.
        assert_eq!(Arc::strong_count(&backend), 3);
        assert_eq!(Arc::strong_count(&listener), 3);

        backend.write_text("lifecycle-paste").expect("write text");
        assert_eq!(
            seen_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("listener receives lifecycle paste"),
            "lifecycle-paste"
        );
        assert_eq!(
            cmd_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("AppHandle receives clipboard event"),
            AppCommand::Plugin(PluginEvent::new("clipboard", "changed", "lifecycle-paste"))
        );

        host.shutdown();
        // Joining the worker thread drops its Arc clones deterministically back to 2.
        assert_eq!(Arc::strong_count(&backend), 2);
        assert_eq!(Arc::strong_count(&listener), 2);

        backend.write_text("after-shutdown").expect("write text");
        assert_eq!(seen_rx.try_recv(), Err(flume::TryRecvError::Empty));
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));

        drop(host);
        drop(listener);
        assert_eq!(seen_rx.try_recv(), Err(flume::TryRecvError::Disconnected));

        // Verify immediate shutdown interruption on a 60s ClipboardPlugin watcher.
        let slow_backend = Arc::new(InMemoryClipboard::new());
        let mut slow_host = AppLifecycle::with_target_and_capacity(
            "SlowClip",
            "dev.draki.slowclip",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let slow_plugin = ClipboardPlugin::new(Arc::clone(&slow_backend))
            .with_watching(Duration::from_secs(60))
            .expect("60s interval");
        slow_host
            .register_plugin(slow_plugin)
            .expect("register slow watcher");
        slow_host.boot().expect("boot slow watcher");
        assert_eq!(Arc::strong_count(&slow_backend), 3);
        let shutdown_start = Instant::now();
        slow_host.shutdown();
        assert!(shutdown_start.elapsed() < Duration::from_secs(5));
        assert_eq!(Arc::strong_count(&slow_backend), 2);

        // Verify WASM target skips spawning a background watcher thread (strong_count stays 2).
        let wasm_backend = Arc::new(InMemoryClipboard::new());
        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WasmClip",
            "dev.draki.wasmclip",
            EngineKind::Iced,
            TargetPlatform::Wasm,
            8,
        );
        let wasm_plugin = ClipboardPlugin::new(Arc::clone(&wasm_backend)).with_default_watching();
        assert_eq!(Arc::strong_count(&wasm_backend), 2);
        wasm_host
            .register_plugin(wasm_plugin)
            .expect("clipboard supports WASM");
        wasm_host.boot().expect("wasm boot skips thread watcher");
        assert_eq!(Arc::strong_count(&wasm_backend), 2);

        // Verify backend errors propagate cleanly without swallowing causes.
        let occupied = ClipboardPlugin::new(Arc::new(FailingClipboard::new(0)));
        assert!(matches!(
            occupied.read_text(),
            Err(ClipboardError::Occupied)
        ));
        let unsupported = ClipboardPlugin::new(Arc::new(FailingClipboard::new(1)));
        assert!(matches!(
            unsupported.write_text("x"),
            Err(ClipboardError::Unsupported(ref msg)) if msg == "headless test"
        ));
        let backend_err = ClipboardPlugin::new(Arc::new(FailingClipboard::new(2)));
        assert!(matches!(
            backend_err.clear(),
            Err(ClipboardError::Backend(ref msg)) if msg == "os pasteboard failed"
        ));
    }

    #[test]
    fn web_clipboard_supports_all_engines_and_synchronized_buffer_operations() {
        let plugin = ClipboardPlugin::web();
        assert_eq!(plugin.supported_engines(), ALL_ENGINES);
        assert!(plugin.metadata().supports_engine(EngineKind::Gpui));
        assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

        assert!(matches!(plugin.read_text(), Err(ClipboardError::Empty)));
        plugin.write_text("copied on web").unwrap();
        assert_eq!(plugin.read_text().unwrap(), "copied on web");

        let img = ClipboardImage::new(1, 1, vec![10, 20, 30, 255]).unwrap();
        plugin.write_image(&img).unwrap();
        assert_eq!(plugin.read_image().unwrap(), img);

        plugin.clear().unwrap();
        assert!(matches!(plugin.read_text(), Err(ClipboardError::Empty)));

        let mut host = AppLifecycle::with_target_and_capacity(
            "WebClipboardApp",
            "dev.draki.webclip",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        let web_plugin = ClipboardPlugin::web().with_default_watching();
        host.register_plugin(web_plugin)
            .expect("clipboard plugin must register on EngineKind::Gpui + TargetPlatform::Wasm");
        host.boot()
            .expect("web clipboard boot skips OS watcher thread cleanly");
    }

    #[test]
    fn clipboard_plugin_targets_and_engines_are_backend_driven() {
        struct DesktopOnlyClipboard;
        impl ClipboardBackend for DesktopOnlyClipboard {
            fn read_text(&self) -> Result<String, ClipboardError> {
                Err(ClipboardError::Empty)
            }
            fn write_text(&self, _text: &str) -> Result<(), ClipboardError> {
                Ok(())
            }
            fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
                Err(ClipboardError::Empty)
            }
            fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
                image.validate()
            }
            fn clear(&self) -> Result<(), ClipboardError> {
                Ok(())
            }
            fn supported_targets(&self) -> &'static [TargetPlatform] {
                DESKTOP_TARGETS
            }
            fn supported_engines(&self) -> &'static [EngineKind] {
                DESKTOP_ENGINES
            }
        }

        let in_mem = ClipboardPlugin::new(Arc::new(InMemoryClipboard::new()));
        assert_eq!(in_mem.supported_targets(), ALL_TARGETS);
        assert_eq!(in_mem.supported_engines(), ALL_ENGINES);

        let web = ClipboardPlugin::web();
        assert_eq!(web.supported_targets(), ALL_TARGETS);
        assert_eq!(web.supported_engines(), ALL_ENGINES);

        // Unconditionally prove ClipboardPlugin forwards desktop-only backend capabilities and
        // rejects Web/Wasm even on headless hosts where arboard has no display server.
        let desktop_only = ClipboardPlugin::new(Arc::new(DesktopOnlyClipboard));
        assert_eq!(desktop_only.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(desktop_only.supported_engines(), DESKTOP_ENGINES);
        assert!(
            !desktop_only
                .metadata()
                .supports_target(TargetPlatform::Wasm)
        );
        assert!(desktop_only.metadata().supports_engine(EngineKind::Iced));
        assert!(desktop_only.metadata().supports_engine(EngineKind::Gpui));

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebClipRejectStub",
            "dev.draki.webcliprejectstub",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            4,
        );
        assert!(matches!(
            wasm_host.register_plugin(desktop_only),
            Err(PluginError::UnsupportedPlatform {
                plugin: "clipboard",
                target: TargetPlatform::Wasm,
            })
        ));

        // Verify SystemClipboard's declared capabilities deterministically without touching live OS I/O.
        assert_eq!(SystemClipboard::SUPPORTED_TARGETS, DESKTOP_TARGETS);
        assert_eq!(SystemClipboard::SUPPORTED_ENGINES, DESKTOP_ENGINES);
    }

    #[test]
    fn on_event_offloads_blocking_pasteboard_io_without_stalling_caller_thread() {
        struct GatedClipboardBackend {
            entered_tx: std::sync::mpsc::SyncSender<()>,
            release_rx: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
        }

        impl ClipboardBackend for GatedClipboardBackend {
            fn read_text(&self) -> Result<String, ClipboardError> {
                let _ = self.entered_tx.send(());
                let _ = draki_runtime::lock_or_recover(&self.release_rx).recv();
                Ok("offloaded-clip".to_string())
            }

            fn write_text(&self, _text: &str) -> Result<(), ClipboardError> {
                Ok(())
            }

            fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
                Err(ClipboardError::Empty)
            }

            fn write_image(&self, _image: &ClipboardImage) -> Result<(), ClipboardError> {
                Ok(())
            }

            fn clear(&self) -> Result<(), ClipboardError> {
                Ok(())
            }
        }

        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
        let backend = Arc::new(GatedClipboardBackend {
            entered_tx,
            release_rx: std::sync::Mutex::new(release_rx),
        });

        let mut host = AppLifecycle::new("ClipOffload", "dev.draki.clip.offload", EngineKind::Gpui);
        let rx = host.command_receiver();
        host.register_plugin(ClipboardPlugin::new(backend)).unwrap();
        host.boot().unwrap();

        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "clipboard",
            "read_text",
            r#"{"correlationId":"c-async"}"#,
        )));

        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("worker entered read_text without blocking caller");
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

        release_tx.send(()).unwrap();
        match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
            AppCommand::Plugin(ev) => {
                assert_eq!(ev.plugin, "clipboard");
                assert_eq!(ev.kind, "read_text_result");
                assert_eq!(
                    ev.payload,
                    r#"{"text":"offloaded-clip","correlationId":"c-async"}"#
                );
            }
            other => panic!("unexpected command: {other:?}"),
        }
        host.shutdown();
    }
}
