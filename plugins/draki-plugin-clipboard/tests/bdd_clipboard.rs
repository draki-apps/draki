//! Executable Gherkin BDD runner for `tests/bdd/specs/plugin_clipboard.feature`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_clipboard::{
    ClipboardBackend, ClipboardError, ClipboardImage, ClipboardListener, ClipboardPlugin,
    ClipboardWatcher, DummyClipboardListener, InMemoryClipboard, WebClipboard,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError, EngineKind, PluginError,
    PluginEvent, TargetPlatform,
};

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

#[derive(Default)]
struct ClipboardWorld {
    backend: Option<Arc<dyn ClipboardBackend>>,
    observing: Option<Arc<ObservingClipboard>>,
    poll_rx: Option<flume::Receiver<PollSnapshot>>,
    listener: Option<Arc<ChannelListener>>,
    seen_rx: Option<flume::Receiver<String>>,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
    watcher: Option<ClipboardWatcher>,
    in_mem_arc: Option<Arc<InMemoryClipboard>>,
    pending_plugin: Option<ClipboardPlugin<InMemoryClipboard, DummyClipboardListener>>,
    expected_image: Option<ClipboardImage>,
    last_err: Option<ClipboardError>,
    last_teardown: Option<Duration>,
    invalid_images_verified: bool,
    last_register_result: Option<Result<(), PluginError>>,
}

impl ClipboardWorld {
    fn drain_polls(&self) {
        if let Some(rx) = &self.poll_rx {
            while rx.try_recv().is_ok() {}
        }
    }

    fn wait_for_polls(&self, expected: PollSnapshot, required: usize) {
        let rx = self.poll_rx.as_ref().expect("poll_rx must exist");
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut matched = 0usize;
        while matched < required {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or_else(|| {
                    panic!(
                        "timed out waiting for {required} polls of {expected:?} (matched {matched})"
                    )
                });
            match rx.recv_timeout(remaining) {
                Ok(snap) if snap == expected => matched += 1,
                Ok(_) => {}
                Err(err) => panic!("poll wait failed for {expected:?}: {err}"),
            }
        }
    }
}

fn parse_engine(raw: &str) -> EngineKind {
    match raw {
        "Iced" => EngineKind::Iced,
        "Gpui" => EngineKind::Gpui,
        "Web" => EngineKind::Web,
        "Tui" => EngineKind::Tui,
        other => panic!("unknown engine `{other}`"),
    }
}

fn parse_target(raw: &str) -> TargetPlatform {
    match raw {
        "Macos" => TargetPlatform::Macos,
        "Linux" => TargetPlatform::Linux,
        "Windows" => TargetPlatform::Windows,
        "Wasm" => TargetPlatform::Wasm,
        other => panic!("unknown target `{other}`"),
    }
}

fn parse_quoted_two<'a>(
    text: &'a str,
    prefix: &str,
    mid: &str,
    suffix: &str,
) -> Option<(&'a str, &'a str)> {
    let rest = text.strip_prefix(prefix)?;
    let (first, rest) = rest.split_once(mid)?;
    let second = rest.strip_suffix(suffix)?;
    Some((first, second))
}

fn error_variant(err: &ClipboardError) -> &'static str {
    match err {
        ClipboardError::Empty => "Empty",
        ClipboardError::Occupied => "Occupied",
        ClipboardError::ZeroImageDimensions { .. } => "ZeroImageDimensions",
        ClipboardError::InvalidImageBuffer { .. } => "InvalidImageBuffer",
        ClipboardError::ImageSizeOverflow { .. } => "ImageSizeOverflow",
        ClipboardError::InvalidPollInterval => "InvalidPollInterval",
        ClipboardError::Backend(_) => "Backend",
        ClipboardError::Unsupported(_) => "Unsupported",
        ClipboardError::ThreadSpawn(_) => "ThreadSpawn",
        ClipboardError::EventDispatch(_) => "EventDispatch",
    }
}

fn execute_step(world: &mut ClipboardWorld, step: &Step) {
    let text = step.text.as_str();

    if let Some(kind) = text
        .strip_prefix("a fresh \"")
        .and_then(|s| s.strip_suffix("\" clipboard backend"))
    {
        let backend: Arc<dyn ClipboardBackend> = match kind {
            "InMemory" => Arc::new(InMemoryClipboard::new()),
            "Web" => Arc::new(WebClipboard::new()),
            other => panic!("unknown clipboard backend `{other}`"),
        };
        world.backend = Some(backend);
        return;
    }

    if let Some((kind, seed)) = parse_quoted_two(
        text,
        "a fresh \"",
        "\" clipboard backend seeded with text \"",
        "\"",
    ) {
        let backend: Arc<dyn ClipboardBackend> = match kind {
            "InMemory" => Arc::new(InMemoryClipboard::with_text(seed)),
            "Web" => Arc::new(WebClipboard::with_text(seed)),
            other => panic!("unknown clipboard backend `{other}`"),
        };
        world.backend = Some(backend);
        return;
    }

    if let Some(variant) = text
        .strip_prefix("reading clipboard text fails with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let err = world
            .backend
            .as_ref()
            .expect("backend must exist")
            .read_text()
            .expect_err("read_text must fail");
        assert_eq!(error_variant(&err), variant);
        return;
    }

    if let Some(variant) = text
        .strip_prefix("reading clipboard image fails with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let err = world
            .backend
            .as_ref()
            .expect("backend must exist")
            .read_image()
            .expect_err("read_image must fail");
        assert_eq!(error_variant(&err), variant);
        return;
    }

    if let Some(val) = text
        .strip_prefix("I write clipboard text \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        world
            .backend
            .as_ref()
            .expect("backend must exist")
            .write_text(val)
            .expect("write text");
        return;
    }

    if let Some(expected) = text
        .strip_prefix("reading clipboard text returns \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let actual = world
            .backend
            .as_ref()
            .expect("backend must exist")
            .read_text()
            .expect("read text");
        assert_eq!(actual, expected);
        return;
    }

    if let Some(expected) = text
        .strip_prefix("reading clipboard text still returns \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let actual = world
            .backend
            .as_ref()
            .expect("backend must exist")
            .read_text()
            .expect("read preserved text");
        assert_eq!(actual, expected);
        return;
    }

    if text == "I write a valid 2x1 RGBA clipboard image" {
        let img = ClipboardImage::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255])
            .expect("valid 2x1 RGBA image");
        world
            .backend
            .as_ref()
            .expect("backend must exist")
            .write_image(&img)
            .expect("write image");
        world.expected_image = Some(img);
        return;
    }

    if text == "reading clipboard image returns the 2x1 RGBA image" {
        let actual = world
            .backend
            .as_ref()
            .expect("backend must exist")
            .read_image()
            .expect("read image");
        assert_eq!(
            actual,
            world.expected_image.clone().expect("expected image")
        );
        return;
    }

    if text == "I clear the clipboard" {
        world
            .backend
            .as_ref()
            .expect("backend must exist")
            .clear()
            .expect("clear clipboard");
        return;
    }

    if text == "I validate invalid clipboard images:" {
        for row in step.table_maps() {
            let err = match row["case"].as_str() {
                "zero_width" => ClipboardImage::new(0, 4, Vec::new()),
                "zero_height" => ClipboardImage::new(4, 0, Vec::new()),
                "short_buffer" => ClipboardImage::new(2, 2, vec![0; 12]),
                "oversized_buffer" => ClipboardImage::new(2, 2, vec![0; 20]),
                "dimension_overflow" => ClipboardImage::new(usize::MAX, 2, Vec::new()),
                other => panic!("unknown invalid image case `{other}`"),
            }
            .expect_err("invalid clipboard image must fail");
            assert_eq!(error_variant(&err), row["expected_error"].as_str());
        }
        world.invalid_images_verified = true;
        return;
    }

    if text == "every invalid image check matched its expected error" {
        assert!(world.invalid_images_verified);
        return;
    }

    if text == "I write an unvalidated zero-dimension ClipboardImage directly to the backend" {
        let raw_bad = ClipboardImage {
            width: 0,
            height: 2,
            rgba: Vec::new(),
        };
        let err = world
            .backend
            .as_ref()
            .expect("backend must exist")
            .write_image(&raw_bad)
            .expect_err("unvalidated image must fail");
        world.last_err = Some(err);
        return;
    }

    if let Some(variant) = text
        .strip_prefix("the direct image write fails with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let err = world.last_err.as_ref().expect("expected error");
        assert_eq!(error_variant(err), variant);
        return;
    }

    if let Some(seed) = text
        .strip_prefix("an observing clipboard seeded with text \"")
        .and_then(|s| s.strip_suffix("\" and a started watcher polling every 5ms"))
    {
        let host = AppLifecycle::with_target_and_capacity(
            "BddWatcher",
            "dev.draki.bdd.clip",
            EngineKind::Iced,
            TargetPlatform::Macos,
            16,
        );
        let cmd_rx = host.command_receiver();
        let (poll_tx, poll_rx) = flume::bounded(64);
        let observing = Arc::new(ObservingClipboard::with_text(seed, poll_tx));
        let (seen_tx, seen_rx) = flume::bounded(16);
        let listener = Arc::new(ChannelListener { tx: seen_tx });
        let watcher = ClipboardWatcher::start(
            Arc::clone(&observing),
            Arc::clone(&listener),
            host.handle(),
            Duration::from_millis(5),
        )
        .expect("start clipboard watcher");
        assert_eq!(
            poll_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("baseline poll"),
            PollSnapshot::Text(seed.to_string())
        );
        world.host = Some(host);
        world.cmd_rx = Some(cmd_rx);
        world.observing = Some(observing);
        world.poll_rx = Some(poll_rx);
        world.listener = Some(listener);
        world.seen_rx = Some(seen_rx);
        world.watcher = Some(watcher);
        return;
    }

    if let Some(variant) = text
        .strip_prefix("starting a watcher with zero poll interval fails with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let observing = Arc::clone(world.observing.as_ref().expect("observing"));
        let listener = Arc::clone(world.listener.as_ref().expect("listener"));
        let handle = world.host.as_ref().expect("host").handle();
        let err = ClipboardWatcher::start(observing, listener, handle, Duration::ZERO)
            .err()
            .expect("zero interval must fail");
        assert_eq!(error_variant(&err), variant);
        return;
    }

    if let Some(val) = text
        .strip_prefix("the clipboard text changes to \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        world
            .observing
            .as_ref()
            .expect("observing")
            .write_text(val)
            .expect("write new text");
        return;
    }

    if let Some(rest) = text.strip_prefix("the watcher notifies listener with \"") {
        let (expected_listener, tail) = rest
            .split_once("\" and emits plugin event \"")
            .expect("listener and plugin event");
        let (plugin_name, tail) = tail.split_once("\" / \"").expect("plugin / kind");
        let (kind, expected_payload) = tail
            .strip_suffix('"')
            .and_then(|s| s.split_once("\" with \""))
            .expect("kind with payload");
        let seen = world
            .seen_rx
            .as_ref()
            .expect("seen_rx")
            .recv_timeout(Duration::from_secs(2))
            .expect("listener change");
        assert_eq!(seen, expected_listener);
        let cmd = world
            .cmd_rx
            .as_ref()
            .expect("cmd_rx")
            .recv_timeout(Duration::from_secs(2))
            .expect("AppHandle clipboard event");
        assert_eq!(
            cmd,
            AppCommand::Plugin(PluginEvent::new(plugin_name, kind, expected_payload))
        );
        return;
    }

    if let Some(val) = text
        .strip_prefix("2 unchanged polls of \"")
        .and_then(|s| s.strip_suffix("\" complete"))
    {
        world.drain_polls();
        world.wait_for_polls(PollSnapshot::Text(val.to_string()), 2);
        return;
    }

    if text == "no duplicate watcher events are emitted" {
        assert_eq!(
            world.seen_rx.as_ref().expect("seen_rx").try_recv(),
            Err(flume::TryRecvError::Empty)
        );
        assert_eq!(
            world.cmd_rx.as_ref().expect("cmd_rx").try_recv(),
            Err(CommandTryRecvError::Empty)
        );
        return;
    }

    if let Some(val) = text
        .strip_prefix("the clipboard reports transient Occupied for 2 polls and then recovers with \"")
        .and_then(|s| s.strip_suffix('"'))
    {
        let obs = world.observing.as_ref().expect("observing");
        world.drain_polls();
        obs.set_occupied(true);
        world.wait_for_polls(PollSnapshot::Occupied, 2);
        world.drain_polls();
        obs.set_occupied(false);
        world.wait_for_polls(PollSnapshot::Text(val.to_string()), 2);
        return;
    }

    if text == "the clipboard is cleared and 2 Empty polls complete" {
        world.drain_polls();
        world
            .observing
            .as_ref()
            .expect("observing")
            .clear()
            .expect("clear clipboard");
        world.wait_for_polls(PollSnapshot::Empty, 2);
        return;
    }

    if text == "a clipboard watcher running with a 60 second poll interval" {
        let host = AppLifecycle::with_target_and_capacity(
            "LongWatcher",
            "dev.draki.longwatch",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let backend = Arc::new(InMemoryClipboard::new());
        let watcher = ClipboardWatcher::start(
            backend,
            Arc::new(DummyClipboardListener),
            host.handle(),
            Duration::from_secs(60),
        )
        .expect("start 60s watcher");
        world.host = Some(host);
        world.watcher = Some(watcher);
        return;
    }

    if text == "the watcher is dropped" {
        let watcher = world.watcher.take().expect("watcher must exist");
        let start = Instant::now();
        drop(watcher);
        world.last_teardown = Some(start.elapsed());
        return;
    }

    if text == "teardown finishes in under 5 seconds" {
        let elapsed = world.last_teardown.expect("teardown elapsed");
        assert!(
            elapsed < Duration::from_secs(5),
            "expected immediate teardown, took {elapsed:?}"
        );
        return;
    }

    if text == "a desktop ClipboardPlugin host with a 60 second watch interval" {
        let backend = Arc::new(InMemoryClipboard::new());
        let plugin = ClipboardPlugin::new(Arc::clone(&backend))
            .with_watching(Duration::from_secs(60))
            .expect("60s interval");
        let mut host = AppLifecycle::with_target_and_capacity(
            "SlowClipPlugin",
            "dev.draki.slowclip",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            8,
        );
        host.register_plugin(plugin)
            .expect("register clipboard plugin");
        world.in_mem_arc = Some(backend);
        world.host = Some(host);
        return;
    }

    if text == "the plugin host boots and then shuts down" {
        let host = world.host.as_mut().expect("host must exist");
        host.boot().expect("boot slow clipboard plugin");
        let backend = world.in_mem_arc.as_ref().expect("backend arc");
        assert_eq!(Arc::strong_count(backend), 3);
        let start = Instant::now();
        host.shutdown();
        world.last_teardown = Some(start.elapsed());
        return;
    }

    if text == "teardown finishes in under 5 seconds and backend strong count returns to 2" {
        let elapsed = world.last_teardown.expect("teardown elapsed");
        assert!(elapsed < Duration::from_secs(5));
        let backend = world.in_mem_arc.as_ref().expect("backend arc");
        assert_eq!(Arc::strong_count(backend), 2);
        return;
    }

    if text == "an in-memory clipboard backend wrapped in ClipboardPlugin with default watching" {
        let backend = Arc::new(InMemoryClipboard::new());
        let plugin = ClipboardPlugin::new(Arc::clone(&backend)).with_default_watching();
        assert_eq!(Arc::strong_count(&backend), 2);
        world.in_mem_arc = Some(backend);
        world.pending_plugin = Some(plugin);
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "the clipboard plugin boots on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let plugin = world.pending_plugin.take().expect("pending plugin");
        let mut host = AppLifecycle::with_target_and_capacity(
            "WebClipHost",
            "dev.draki.webclip",
            parse_engine(engine),
            parse_target(target),
            8,
        );
        host.register_plugin(plugin)
            .expect("register clipboard plugin");
        host.boot().expect("boot clipboard plugin");
        world.host = Some(host);
        return;
    }

    if text == "no background watcher thread is spawned and backend strong count remains 2" {
        let backend = world.in_mem_arc.as_ref().expect("backend arc");
        assert_eq!(Arc::strong_count(backend), 2);
        return;
    }

    if let Some((engine, target)) = parse_quoted_two(
        text,
        "I register ClipboardPlugin on engine \"",
        "\" and target \"",
        "\"",
    ) {
        let mut host = AppLifecycle::with_target_and_capacity(
            "EngineClip",
            "dev.draki.clip.engine",
            parse_engine(engine),
            parse_target(target),
            8,
        );
        world.last_register_result = Some(
            host.register_plugin(ClipboardPlugin::new(Arc::new(InMemoryClipboard::new())))
                .map(|_| ()),
        );
        return;
    }

    if text == "clipboard plugin registration result is \"ok\"" {
        world
            .last_register_result
            .take()
            .expect("register result")
            .expect("clipboard plugin supports ALL_ENGINES");
        return;
    }

    panic!("unrecognized BDD step at line {}: {}", step.line, step.text);
}

#[test]
fn bdd_plugin_clipboard_feature() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_clipboard.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<ClipboardWorld>(&feature, execute_step);
    assert_eq!(executed, 11);
}
