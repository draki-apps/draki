//! End-to-end headless Ratatui `TestBackend`, focus, routing, modal, plugin, and RAII tests for `draki-tui-core`.

use std::borrow::Cow;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use draki_tui_core::crossterm::event::{KeyCode, KeyModifiers};
use draki_tui_core::{
    AppCommand, AppLifecycle, BootContext, DrakiPlugin, DrakiRoute, EngineKind, HostWindowConfig,
    Location, MAX_CONCURRENT_SPAWNS, MAX_MESSAGES_PER_PUMP, MAX_PENDING_PLUGIN_RESULTS,
    PluginError, PluginEvent, RawModeGuard, Router, RouterMessage, SystemEvent, TargetPlatform,
    TerminalLifecycleOps, ThemeMessage, ThemeMode, TuiAlign, TuiAppBuilder, TuiAppConfig,
    TuiApplication, TuiBorder, TuiChartKind, TuiColor, TuiEffect, TuiError, TuiEvent,
    TuiEventListener, TuiLength, TuiNode, TuiPadding, TuiSpan, TuiStyle, TuiTestDriver, button,
    chart, checkbox, column, container, divider, empty, grid, input, markdown, mouse_area,
    normalized_ratio, opaque, progress, radio, rich_text, row, sanitize_terminal_text, scroll_area,
    select, slider, spacer, stack, switch, table, text, text_editor, tooltip, tui_box, tui_gauge,
    tui_list, tui_sparkline, tui_status_bar,
};

fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::yield_now();
        std::thread::sleep(Duration::from_millis(2));
    }
    cond()
}

#[derive(Debug, Default)]
struct RecordingTerminalOps {
    log: Arc<Mutex<Vec<&'static str>>>,
    fail_on: Option<&'static str>,
}

impl RecordingTerminalOps {
    fn maybe_fail(&self, step: &'static str) -> io::Result<()> {
        self.log.lock().unwrap().push(step);
        if self.fail_on == Some(step) {
            return Err(io::Error::other(format!("{step} failed")));
        }
        Ok(())
    }
}

impl TerminalLifecycleOps for RecordingTerminalOps {
    fn enter_raw_mode(&mut self) -> io::Result<()> {
        self.maybe_fail("enter_raw")
    }

    fn leave_raw_mode(&mut self) -> io::Result<()> {
        self.maybe_fail("leave_raw")
    }

    fn enter_alternate_screen(&mut self) -> io::Result<()> {
        self.maybe_fail("enter_alt")
    }

    fn leave_alternate_screen(&mut self) -> io::Result<()> {
        self.maybe_fail("leave_alt")
    }

    fn enable_mouse_capture(&mut self) -> io::Result<()> {
        self.maybe_fail("enable_mouse")
    }

    fn disable_mouse_capture(&mut self) -> io::Result<()> {
        self.maybe_fail("disable_mouse")
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.maybe_fail("hide_cursor")
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.maybe_fail("show_cursor")
    }
}

#[test]
fn raii_terminal_guard_restores_in_reverse_order_on_drop_and_is_idempotent() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let ops = RecordingTerminalOps {
        log: Arc::clone(&log),
        fail_on: None,
    };
    {
        let mut guard = RawModeGuard::enter(ops, true).expect("enter succeeds");
        assert!(guard.mouse_capture_enabled());
        assert!(!guard.is_restored());
        guard.restore().expect("first restore succeeds");
        assert!(guard.is_restored());
        guard.restore().expect("second restore is idempotent");
    }

    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "enter_raw",
            "enter_alt",
            "enable_mouse",
            "hide_cursor",
            "show_cursor",
            "disable_mouse",
            "leave_alt",
            "leave_raw",
        ]
    );
}

#[test]
fn raii_terminal_guard_skips_mouse_capture_when_disabled() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let ops = RecordingTerminalOps {
        log: Arc::clone(&log),
        fail_on: None,
    };
    {
        let guard = RawModeGuard::enter(ops, false).expect("enter without mouse succeeds");
        assert!(!guard.mouse_capture_enabled());
    }

    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "enter_raw",
            "enter_alt",
            "hide_cursor",
            "show_cursor",
            "leave_alt",
            "leave_raw",
        ]
    );
}

#[test]
fn raii_terminal_guard_restores_even_during_panic_unwind() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let ops = RecordingTerminalOps {
        log: Arc::clone(&log),
        fail_on: None,
    };

    let res = catch_unwind(AssertUnwindSafe(|| {
        let _guard = RawModeGuard::enter(ops, true).expect("enter succeeds");
        panic!("simulated TUI panic");
    }));
    assert!(res.is_err());

    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "enter_raw",
            "enter_alt",
            "enable_mouse",
            "hide_cursor",
            "show_cursor",
            "disable_mouse",
            "leave_alt",
            "leave_raw",
        ]
    );
}

#[test]
fn raii_terminal_guard_rolls_back_all_partial_init_failures_and_continues_on_restore_error() {
    // Failure at step 1 (`enter_raw`) must NOT invoke `leave_raw`.
    let log_raw = Arc::new(Mutex::new(Vec::new()));
    let err_raw = RawModeGuard::enter(
        RecordingTerminalOps {
            log: Arc::clone(&log_raw),
            fail_on: Some("enter_raw"),
        },
        true,
    )
    .expect_err("enter_raw should fail");
    assert!(
        matches!(&err_raw, TuiError::Io(e) if e.to_string().contains("enter_raw failed")),
        "unexpected error: {err_raw:?}"
    );
    assert_eq!(*log_raw.lock().unwrap(), vec!["enter_raw"]);

    // Failure at step 2 (`enter_alt`) rolls back raw mode cleanly.
    let log_alt = Arc::new(Mutex::new(Vec::new()));
    let err_alt = RawModeGuard::enter(
        RecordingTerminalOps {
            log: Arc::clone(&log_alt),
            fail_on: Some("enter_alt"),
        },
        true,
    )
    .expect_err("enter_alt should fail");
    assert!(
        matches!(&err_alt, TuiError::Io(e) if e.to_string().contains("enter_alt failed")),
        "unexpected error: {err_alt:?}"
    );
    assert_eq!(
        *log_alt.lock().unwrap(),
        vec!["enter_raw", "enter_alt", "leave_raw"]
    );

    // Failure at step 3 (`enable_mouse`) rolls back alt screen + raw mode.
    let log_mouse = Arc::new(Mutex::new(Vec::new()));
    let err_mouse = RawModeGuard::enter(
        RecordingTerminalOps {
            log: Arc::clone(&log_mouse),
            fail_on: Some("enable_mouse"),
        },
        true,
    )
    .expect_err("enable_mouse should fail");
    assert!(
        matches!(&err_mouse, TuiError::Io(e) if e.to_string().contains("enable_mouse failed")),
        "unexpected error: {err_mouse:?}"
    );
    assert_eq!(
        *log_mouse.lock().unwrap(),
        vec![
            "enter_raw",
            "enter_alt",
            "enable_mouse",
            "leave_alt",
            "leave_raw"
        ]
    );

    // Failure at step 4 (`hide_cursor`) rolls back mouse + alt screen + raw mode.
    let log_cursor = Arc::new(Mutex::new(Vec::new()));
    let err_cursor = RawModeGuard::enter(
        RecordingTerminalOps {
            log: Arc::clone(&log_cursor),
            fail_on: Some("hide_cursor"),
        },
        true,
    )
    .expect_err("hide_cursor should fail");
    assert!(
        matches!(&err_cursor, TuiError::Io(e) if e.to_string().contains("hide_cursor failed")),
        "unexpected error: {err_cursor:?}"
    );
    assert_eq!(
        *log_cursor.lock().unwrap(),
        vec![
            "enter_raw",
            "enter_alt",
            "enable_mouse",
            "hide_cursor",
            "disable_mouse",
            "leave_alt",
            "leave_raw",
        ]
    );

    // Failure during `restore()` (`show_cursor`) must STILL run every remaining cleanup step
    // and return the first encountered I/O error.
    let log_restore = Arc::new(Mutex::new(Vec::new()));
    let mut guard = RawModeGuard::enter(
        RecordingTerminalOps {
            log: Arc::clone(&log_restore),
            fail_on: Some("show_cursor"),
        },
        true,
    )
    .expect("enter succeeds");
    let err_restore = guard
        .restore()
        .expect_err("show_cursor failure must be returned");
    assert!(
        matches!(&err_restore, TuiError::Io(e) if e.to_string().contains("show_cursor failed")),
        "unexpected restore error: {err_restore:?}"
    );
    drop(guard);
    assert_eq!(
        *log_restore.lock().unwrap(),
        vec![
            "enter_raw",
            "enter_alt",
            "enable_mouse",
            "hide_cursor",
            "show_cursor",
            "disable_mouse",
            "leave_alt",
            "leave_raw",
        ]
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DemoRoute {
    Home,
    Item(String),
    Controls,
}

impl DrakiRoute for DemoRoute {
    fn match_pathname(pathname: &str) -> Option<Self> {
        let trimmed = pathname.trim_matches('/');
        if trimmed.is_empty() {
            return Some(Self::Home);
        }
        if trimmed == "controls" {
            return Some(Self::Controls);
        }
        let parts: Vec<&str> = trimmed.split('/').collect();
        if parts.len() == 2 && parts[0] == "items" {
            return Some(Self::Item(parts[1].to_string()));
        }
        None
    }

    fn to_pathname(&self) -> String {
        match self {
            Self::Home => "/".to_string(),
            Self::Item(id) => format!("/items/{id}"),
            Self::Controls => "/controls".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
enum DemoMsg {
    BatchAdd,
    SetQuery(String),
    SubmitQuery,
    ToggleChecked(bool),
    ToggleSwitch(bool),
    SetSlider(f32),
    SetSelect(String),
    SetRadio(String),
    SelectListItem(String),
    SetEditor(String),
    OpenModal,
    CloseModal,
    ToggleTheme,
    Navigate(RouterMessage),
    TriggerPlugin,
    PluginReplied(Option<String>),
    RunAsync,
    AsyncFinished(String),
    CopyAndPaste,
    Pasted(Option<String>),
}

struct DemoApp {
    router: Router,
    theme: ThemeMode,
    count: i32,
    query: String,
    submitted: Vec<String>,
    checked: bool,
    enabled: bool,
    volume: f32,
    choice: String,
    radio_val: String,
    selected_item: String,
    editor_text: String,
    modal_open: bool,
    plugin_reply: String,
    async_status: String,
    pasted: String,
    mount_count: usize,
}

impl Default for DemoApp {
    fn default() -> Self {
        Self {
            router: Router::new(Location::parse("/")),
            theme: ThemeMode::Dark,
            count: 0,
            query: String::new(),
            submitted: Vec::new(),
            checked: false,
            enabled: true,
            volume: 50.0,
            choice: "Rust".to_string(),
            radio_val: "dark".to_string(),
            selected_item: "alpha".to_string(),
            editor_text: "hello".to_string(),
            modal_open: false,
            plugin_reply: String::new(),
            async_status: "idle".to_string(),
            pasted: String::new(),
            mount_count: 0,
        }
    }
}

impl TuiApplication for DemoApp {
    type Message = DemoMsg;

    fn title(&self) -> String {
        format!("Demo ({})", self.router.pathname())
    }

    fn theme_mode(&self) -> ThemeMode {
        self.theme
    }

    fn pathname(&self) -> Option<&str> {
        Some(self.router.pathname())
    }

    fn on_mount(&mut self) -> TuiEffect<DemoMsg> {
        self.mount_count += 1;
        TuiEffect::None
    }

    fn update(&mut self, msg: DemoMsg) -> TuiEffect<DemoMsg> {
        match msg {
            DemoMsg::BatchAdd => {
                self.count += 1;
                if !self.query.is_empty() {
                    self.submitted.push(self.query.clone());
                    self.query.clear();
                }
                TuiEffect::None
            }
            DemoMsg::SetQuery(v) => {
                self.query = v;
                TuiEffect::None
            }
            DemoMsg::SubmitQuery => {
                self.submitted.push(self.query.clone());
                TuiEffect::None
            }
            DemoMsg::ToggleChecked(v) => {
                self.checked = v;
                TuiEffect::None
            }
            DemoMsg::ToggleSwitch(v) => {
                self.enabled = v;
                TuiEffect::None
            }
            DemoMsg::SetSlider(v) => {
                self.volume = v;
                TuiEffect::None
            }
            DemoMsg::SetSelect(v) => {
                self.choice = v;
                TuiEffect::None
            }
            DemoMsg::SetRadio(v) => {
                self.radio_val = v;
                TuiEffect::None
            }
            DemoMsg::SelectListItem(v) => {
                self.selected_item = v;
                TuiEffect::None
            }
            DemoMsg::SetEditor(v) => {
                self.editor_text = v;
                TuiEffect::None
            }
            DemoMsg::OpenModal => {
                self.modal_open = true;
                TuiEffect::None
            }
            DemoMsg::CloseModal => {
                self.modal_open = false;
                TuiEffect::None
            }
            DemoMsg::ToggleTheme => {
                self.theme.toggle();
                TuiEffect::None
            }
            DemoMsg::Navigate(rm) => {
                match rm {
                    RouterMessage::Push(loc) => {
                        self.router.push(loc);
                    }
                    RouterMessage::Replace(loc) => {
                        self.router.replace(loc);
                    }
                    RouterMessage::Back => {
                        self.router.back();
                    }
                    RouterMessage::Forward => {
                        self.router.forward();
                    }
                    RouterMessage::Jump(idx) => {
                        self.router.jump_to(idx);
                    }
                    RouterMessage::SetLoading(loading) => {
                        self.router.set_loading(loading);
                    }
                    RouterMessage::SetError(err) => {
                        self.router.set_error(err);
                    }
                    RouterMessage::ClearError => {
                        self.router.clear_error();
                    }
                }
                TuiEffect::None
            }
            DemoMsg::TriggerPlugin => TuiEffect::PluginEffect {
                event: PluginEvent::new("dialog", "pick", "{}"),
                on_result: Some(Box::new(DemoMsg::PluginReplied)),
            },
            DemoMsg::PluginReplied(val) => {
                self.plugin_reply = val.unwrap_or_default();
                TuiEffect::None
            }
            DemoMsg::RunAsync => TuiEffect::Spawn(Box::pin(async {
                DemoMsg::AsyncFinished("done".to_string())
            })),
            DemoMsg::AsyncFinished(s) => {
                self.async_status = s;
                TuiEffect::None
            }
            DemoMsg::CopyAndPaste => TuiEffect::Batch(vec![
                TuiEffect::ClipboardWrite("draki-clip".to_string()),
                TuiEffect::ClipboardRead(Box::new(DemoMsg::Pasted)),
            ]),
            DemoMsg::Pasted(val) => {
                self.pasted = val.unwrap_or_default();
                TuiEffect::None
            }
        }
    }

    fn on_host_command(&mut self, cmd: AppCommand) -> TuiEffect<DemoMsg> {
        match cmd {
            AppCommand::Navigate(loc) => self.update(DemoMsg::Navigate(RouterMessage::Push(loc))),
            AppCommand::Back => self.update(DemoMsg::Navigate(RouterMessage::Back)),
            AppCommand::Forward => self.update(DemoMsg::Navigate(RouterMessage::Forward)),
            AppCommand::Theme(ThemeMessage::Toggle) => self.update(DemoMsg::ToggleTheme),
            AppCommand::Theme(ThemeMessage::SetLight) => {
                self.theme = ThemeMode::Light;
                TuiEffect::None
            }
            AppCommand::Theme(ThemeMessage::SetDark) => {
                self.theme = ThemeMode::Dark;
                TuiEffect::None
            }
            _ => TuiEffect::None,
        }
    }

    fn view(&self) -> TuiNode<DemoMsg> {
        let route = self
            .router
            .current_route::<DemoRoute>()
            .unwrap_or(DemoRoute::Home);
        let body = match route {
            DemoRoute::Home => column(vec![
                row(vec![
                    text(format!(
                        "Count: {} | Theme: {}",
                        self.count,
                        self.theme.as_str()
                    ))
                    .bold(true)
                    .fg(TuiColor::Cyan),
                    spacer(),
                    button("Add", Some(DemoMsg::BatchAdd)),
                    button("Theme", Some(DemoMsg::ToggleTheme)),
                    button("Modal", Some(DemoMsg::OpenModal)),
                    button(
                        "Item 42",
                        Some(DemoMsg::Navigate(RouterMessage::Push(Location::parse(
                            "/items/42",
                        )))),
                    ),
                ]),
                input(
                    "search",
                    self.query.clone(),
                    "Type query...",
                    Some(Arc::new(DemoMsg::SetQuery)),
                    Some(DemoMsg::SubmitQuery),
                ),
                divider(false),
                tui_box(
                    Some("Telemetry".to_string()),
                    TuiBorder::Rounded,
                    column(vec![
                        tui_gauge(0.75, Some("CPU 75%".to_string())),
                        tui_sparkline(Some("Load".to_string()), vec![1, 3, 7, 4, 9, 6]),
                        tui_list(
                            vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()],
                            None,
                            Some(Arc::new(DemoMsg::SelectListItem)),
                        )
                        .selected_value(self.selected_item.clone())
                        .title("Items"),
                    ]),
                ),
                tui_status_bar("NORMAL", self.router.pathname(), "q: quit"),
            ]),
            DemoRoute::Item(id) => column(vec![
                text(format!("Item Detail #{id}")).bold(true),
                row(vec![
                    button("Back", Some(DemoMsg::Navigate(RouterMessage::Back))),
                    button("Forward", Some(DemoMsg::Navigate(RouterMessage::Forward))),
                ]),
                table(
                    vec!["Key".to_string(), "Value".to_string()],
                    vec![
                        vec!["ID".to_string(), id],
                        vec!["Async".to_string(), self.async_status.clone()],
                    ],
                ),
                markdown("# Notes\n- Item ready"),
            ]),
            DemoRoute::Controls => column(vec![
                checkbox(
                    "Accept",
                    self.checked,
                    Some(Arc::new(DemoMsg::ToggleChecked)),
                ),
                switch(
                    "Live Sync",
                    self.enabled,
                    Some(Arc::new(DemoMsg::ToggleSwitch)),
                ),
                slider(
                    self.volume,
                    0.0,
                    100.0,
                    10.0,
                    Some(Arc::new(DemoMsg::SetSlider)),
                ),
                progress(self.volume, 0.0, 100.0),
                select(
                    vec!["Rust".to_string(), "TS".to_string(), "Zig".to_string()],
                    Some(self.choice.clone()),
                    Some(Arc::new(DemoMsg::SetSelect)),
                ),
                radio(
                    "Light Mode",
                    "light",
                    self.radio_val == "light",
                    Some(Arc::new(DemoMsg::SetRadio)),
                ),
                tooltip(
                    rich_text(vec![
                        TuiSpan::new("Status: "),
                        TuiSpan::new("OK").bold(true).fg(TuiColor::Green),
                    ]),
                    "All systems healthy",
                ),
                chart(
                    Some("Latency".to_string()),
                    TuiChartKind::Bar,
                    vec!["P50".to_string(), "P99".to_string()],
                    vec![12, 48],
                ),
                text_editor(
                    "notes",
                    self.editor_text.clone(),
                    Some(Arc::new(DemoMsg::SetEditor)),
                ),
                grid(
                    2,
                    vec![
                        text("Cell A"),
                        text("Cell B"),
                        text("Cell C"),
                        text("Cell D"),
                    ],
                ),
                scroll_area("logs", vec![text("L1"), text("L2"), text("L3"), text("L4")]),
            ]),
        };

        let modal_layer = if self.modal_open {
            opaque(mouse_area(
                container(opaque(
                    container(column(vec![
                        text("Confirm Dialog").bold(true),
                        button("Close Modal", Some(DemoMsg::CloseModal)),
                    ]))
                    .border(TuiBorder::Rounded)
                    .bg(TuiColor::Black)
                    .padding(TuiPadding::all(1))
                    .max_width(36)
                    .max_height(8),
                ))
                .bg(TuiColor::rgba(0, 0, 0, 0.6))
                .align_x(TuiAlign::Center)
                .align_y(TuiAlign::Center)
                .width(TuiLength::Fill)
                .height(TuiLength::Fill),
                Some(DemoMsg::CloseModal),
            ))
        } else {
            empty()
        };

        stack(vec![body, modal_layer])
    }
}

#[test]
fn renders_tui_primitives_focus_cycling_batch_and_input_editing() {
    let mut driver = TuiTestDriver::new(DemoApp::default());
    driver.render(80, 24).unwrap();
    assert_eq!(
        driver.app().mount_count,
        1,
        "on_mount must run once on first render"
    );

    let initial = driver.buffer_text();
    assert!(initial.contains("Count: 0 | Theme: dark"));
    assert!(initial.contains("Telemetry"));
    assert!(initial.contains("CPU 75%"));
    assert!(initial.contains("Load"));
    assert!(initial.contains("alpha"));
    assert!(initial.contains("NORMAL"));
    assert!(initial.contains("q: quit"));

    // Tab 1 -> "Add" button (0), Enter activates it
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.focused_index(), Some(0));
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().count, 1);
    assert!(driver.buffer_text().contains("Count: 1"));

    // Tab -> Theme (1), Enter toggles theme
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.focused_index(), Some(1));
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().theme, ThemeMode::Light);
    assert!(driver.buffer_text().contains("Theme: light"));

    // Shift+Tab cycles backward to 0, then Shift+Tab wraps to last focusable (5)
    driver
        .send_key(KeyCode::BackTab, KeyModifiers::SHIFT)
        .unwrap();
    assert_eq!(driver.focused_index(), Some(0));
    driver
        .send_key(KeyCode::BackTab, KeyModifiers::SHIFT)
        .unwrap();
    assert_eq!(driver.focused_index(), Some(5));
    // Tab wraps back to 0
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.focused_index(), Some(0));

    // Focus Input (index 4), type "query" (must NOT exit on 'q'), Backspace, '!', Enter
    for _ in 0..4 {
        driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    }
    assert_eq!(driver.focused_index(), Some(4));
    driver.send_text("query").unwrap();
    assert!(!driver.is_exited(), "typing 'q' inside Input must not exit");
    assert_eq!(driver.app().query, "query");
    driver
        .send_key(KeyCode::Backspace, KeyModifiers::NONE)
        .unwrap();
    driver
        .send_key(KeyCode::Char('!'), KeyModifiers::NONE)
        .unwrap();
    assert_eq!(driver.app().query, "quer!");
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().submitted, vec!["quer!".to_string()]);

    // Tab to TuiList (index 5), Down moves alpha -> beta -> gamma and clamps at last item
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.focused_index(), Some(5));
    driver.send_key(KeyCode::Down, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().selected_item, "beta");
    driver.send_key(KeyCode::Down, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().selected_item, "gamma");
    driver.send_key(KeyCode::Down, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().selected_item, "gamma");
    driver.send_key(KeyCode::Up, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().selected_item, "beta");

    // Esc blurs focus; pressing 'q' when unfocused exits cleanly
    driver.send_key(KeyCode::Esc, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.focused_index(), None);
    driver
        .send_key(KeyCode::Char('q'), KeyModifiers::NONE)
        .unwrap();
    assert!(driver.is_exited());
}

#[test]
fn ctrl_c_exits_cleanly_even_when_input_is_focused() {
    let mut driver = TuiTestDriver::new(DemoApp::default());
    driver.render(80, 24).unwrap();
    for _ in 0..5 {
        driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    }
    assert_eq!(driver.focused_index(), Some(4));
    driver
        .send_key(KeyCode::Char('c'), KeyModifiers::CONTROL)
        .unwrap();
    assert!(driver.is_exited());
}

#[test]
fn router_navigation_via_click_and_back_forward_and_table_markdown() {
    let mut driver = TuiTestDriver::new(DemoApp::default());
    driver.render(80, 24).unwrap();

    let item_btn_rect = driver.focusable_rect(3).expect("Item 42 button rect");
    driver.click(item_btn_rect.x + 1, item_btn_rect.y).unwrap();
    assert_eq!(driver.app().router.pathname(), "/items/42");

    let detail_buf = driver.buffer_text();
    assert!(detail_buf.contains("Item Detail #42"));
    assert!(detail_buf.contains("Key") && detail_buf.contains("Value"));
    assert!(detail_buf.contains("ID") && detail_buf.contains("42"));
    assert!(detail_buf.contains("Async") && detail_buf.contains("idle"));
    assert!(
        detail_buf.contains("Notes") && !detail_buf.contains("# Notes"),
        "markdown heading must strip raw '#' prefix:\n{detail_buf}"
    );
    assert!(
        detail_buf.contains("• Item ready"),
        "markdown bullet must render with bullet glyph:\n{detail_buf}"
    );

    let back_rect = driver.focusable_rect(0).expect("Back button rect");
    driver.click(back_rect.x + 1, back_rect.y).unwrap();
    assert_eq!(driver.app().router.pathname(), "/");

    driver.dispatch_host_command(AppCommand::Forward).unwrap();
    assert_eq!(driver.app().router.pathname(), "/items/42");
}

#[test]
fn modal_overlay_clears_background_centers_card_and_respects_opaque_hit_barrier() {
    let mut driver = TuiTestDriver::new(DemoApp::default());
    driver.render(80, 24).unwrap();

    let add_rect = driver.focusable_rect(0).expect("Add button rect");
    let modal_btn = driver.focusable_rect(2).expect("Modal button rect");
    driver.click(modal_btn.x + 1, modal_btn.y).unwrap();
    assert!(driver.app().modal_open);

    // Modal overlay traps keyboard focus strictly inside the active modal layer.
    assert_eq!(driver.focusable_count(), 1);
    let close_rect = driver.focusable_rect(0).expect("Close Modal rect");
    assert!(
        close_rect.x >= 20 && close_rect.x + close_rect.width <= 60,
        "modal card (max_width=36) should be centered horizontally in 80-col viewport, got {close_rect:?}"
    );

    // Translucent rgba(0, 0, 0, 0.6) backdrop must NOT wipe unrelated background text outside the card.
    assert!(
        driver.buffer_text().contains("Count: 0"),
        "translucent modal backdrop should preserve background outside modal card"
    );

    let title_row: String = (close_rect.x..close_rect.x + close_rect.width)
        .filter_map(|x| {
            driver
                .raw_buffer()
                .cell((x, close_rect.y.saturating_sub(1)))
        })
        .map(|c| c.symbol())
        .collect();
    assert!(
        title_row.contains("Confirm Dialog"),
        "title_row={title_row:?}"
    );
    assert!(
        !title_row.contains("Telemetry") && !title_row.contains("CPU"),
        "modal Clear must remove underlying background text:\n{title_row}"
    );

    // Pressing Tab while modal is open only cycles within the modal, never activating background Add.
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.focused_index(), Some(0));

    // Clicking title line inside the opaque modal card must NOT dismiss via backdrop.
    driver
        .click(close_rect.x, close_rect.y.saturating_sub(1))
        .unwrap();
    assert!(driver.app().modal_open);

    // Clicking immediately outside the right edge of the centered 36-col card hits the backdrop.
    let outside_x = (close_rect.x + close_rect.width + 6).min(79);
    driver.click(outside_x, close_rect.y).unwrap();
    assert!(!driver.app().modal_open);
    assert_eq!(driver.app().count, 0);

    // Reopen modal and verify clicking directly over the underlying "Add" button dismisses modal
    // WITHOUT activating "Add".
    driver.click(modal_btn.x + 1, modal_btn.y).unwrap();
    assert!(driver.app().modal_open);
    driver.click(add_rect.x + 1, add_rect.y).unwrap();
    assert!(!driver.app().modal_open);
    assert_eq!(
        driver.app().count,
        0,
        "backdrop click must not pass through to underlying Add button"
    );
}

#[test]
fn controls_screen_exercises_all_controls_clamping_wrapping_editor_and_scroll() {
    let mut driver = TuiTestDriver::new(DemoApp::default());
    driver.render(80, 34).unwrap();
    driver
        .dispatch_host_command(AppCommand::Navigate(Location::parse("/controls")))
        .unwrap();

    let buf = driver.buffer_text();
    assert!(buf.contains("[ ] Accept"));
    assert!(buf.contains("[ON] Live Sync"));
    assert!(buf.contains("▾ Rust"));
    assert!(buf.contains("( ) Light Mode"));
    assert!(buf.contains("Status: OK"));
    assert!(buf.contains("All systems healthy"));
    assert!(buf.contains("Latency"));
    assert!(buf.contains("Cell A"));
    assert!(buf.contains("L1"));

    // Focus 0: Checkbox -> Space toggles
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver
        .send_key(KeyCode::Char(' '), KeyModifiers::NONE)
        .unwrap();
    assert!(driver.app().checked);
    assert!(driver.buffer_text().contains("[x] Accept"));

    // Focus 1: Switch -> Enter toggles
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert!(!driver.app().enabled);
    assert!(driver.buffer_text().contains("[OFF] Live Sync"));

    // Focus 2: Slider -> Right/Left steps + clamps cleanly at max=100 and min=0
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    for _ in 0..7 {
        driver.send_key(KeyCode::Right, KeyModifiers::NONE).unwrap();
    }
    assert!((driver.app().volume - 100.0).abs() < f32::EPSILON);
    for _ in 0..12 {
        driver.send_key(KeyCode::Left, KeyModifiers::NONE).unwrap();
    }
    assert!((driver.app().volume - 0.0).abs() < f32::EPSILON);

    // Focus 3: Select -> Enter cycles forward & wraps; Left cycles backward
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().choice, "TS");
    driver.send_key(KeyCode::Right, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().choice, "Zig");
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().choice, "Rust");
    driver.send_key(KeyCode::Left, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().choice, "Zig");

    // Focus 4: Radio -> Enter selects "light"
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app().radio_val, "light");
    assert!(driver.buffer_text().contains("(•) Light Mode"));

    // Focus 5: TextEditor -> UTF-8 / CJK / emoji typing, Enter newline, Backspace
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    driver.send_text("q你好🚀").unwrap();
    assert!(
        !driver.is_exited(),
        "typing 'q' in TextEditor must not exit"
    );
    driver
        .send_key(KeyCode::Backspace, KeyModifiers::NONE)
        .unwrap();
    assert_eq!(driver.app().editor_text, "hello\nq你好");

    // Scroll clamps upper bound at max_scroll so scrolling up immediately moves upward (no freeze).
    driver.scroll(50).unwrap();
    assert_eq!(driver.scroll_offset(), 3);
    driver.scroll(-1).unwrap();
    assert_eq!(driver.scroll_offset(), 2);
    let scrolled = driver.buffer_text();
    assert!(!scrolled.contains("L1") && !scrolled.contains("L2"));
    assert!(scrolled.contains("L3") && scrolled.contains("L4"));
    driver.scroll(-10).unwrap();
    assert_eq!(driver.scroll_offset(), 0);
    assert!(driver.buffer_text().contains("L1"));
}

#[test]
fn boundary_cases_disabled_masked_quit_on_q_false_clipboard_batch_and_tiny_viewport() {
    struct EdgeApp {
        secret: String,
        clicks: usize,
        pasted: String,
    }
    impl TuiApplication for EdgeApp {
        type Message = DemoMsg;
        fn title(&self) -> String {
            "Edge".to_string()
        }
        fn view(&self) -> TuiNode<DemoMsg> {
            column(vec![
                button("Disabled", Some(DemoMsg::BatchAdd)).disabled(true),
                input(
                    "pwd",
                    self.secret.clone(),
                    "Password",
                    Some(Arc::new(DemoMsg::SetQuery)),
                    None,
                )
                .masked(true),
                select(Vec::new(), None, Some(Arc::new(DemoMsg::SetSelect))),
                tui_list(Vec::new(), None, Some(Arc::new(DemoMsg::SelectListItem))),
                button("Clip", Some(DemoMsg::CopyAndPaste)),
            ])
        }
        fn update(&mut self, msg: DemoMsg) -> TuiEffect<DemoMsg> {
            match msg {
                DemoMsg::BatchAdd => {
                    self.clicks += 1;
                    TuiEffect::None
                }
                DemoMsg::SetQuery(v) => {
                    self.secret = v;
                    TuiEffect::None
                }
                DemoMsg::CopyAndPaste => TuiEffect::Batch(vec![
                    TuiEffect::ClipboardWrite("secret-copy".to_string()),
                    TuiEffect::ClipboardRead(Box::new(DemoMsg::Pasted)),
                ]),
                DemoMsg::Pasted(v) => {
                    self.pasted = v.unwrap_or_default();
                    TuiEffect::None
                }
                _ => TuiEffect::None,
            }
        }
    }

    let mut driver = TuiAppBuilder::default()
        .quit_on_q(false)
        .test_driver(
            EdgeApp {
                secret: String::new(),
                clicks: 0,
                pasted: String::new(),
            },
            60,
            12,
        )
        .unwrap();

    // Tiny/zero viewport renders safely without panic
    driver.render(0, 0).unwrap();
    driver.render(4, 2).unwrap();
    driver.render(60, 12).unwrap();

    // Disabled button is excluded from focus ring (only Input, empty Select, empty List, Clip button = 4)
    assert_eq!(driver.focusable_count(), 4);
    driver.click(2, 0).unwrap();
    assert_eq!(driver.app().clicks, 0);

    // Masked input renders bullets and handles Backspace on empty string safely
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver
        .send_key(KeyCode::Backspace, KeyModifiers::NONE)
        .unwrap();
    assert_eq!(driver.app().secret, "");
    driver.send_text("abc").unwrap();
    let masked_buf = driver.buffer_text();
    assert!(masked_buf.contains("•••"));
    assert!(!masked_buf.contains("abc"));

    // Empty select & empty list handle Enter/Down without panicking
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Down, KeyModifiers::NONE).unwrap();

    // Clip button exercises TuiEffect::Batch + ClipboardWrite + ClipboardRead
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.clipboard(), Some("secret-copy"));
    assert_eq!(driver.app().pasted, "secret-copy");

    // quit_on_q(false) ignores 'q' even when unfocused
    driver.send_key(KeyCode::Esc, KeyModifiers::NONE).unwrap();
    driver
        .send_key(KeyCode::Char('q'), KeyModifiers::NONE)
        .unwrap();
    assert!(!driver.is_exited());
}

struct EchoDialogPlugin {
    events: Arc<Mutex<Vec<String>>>,
    reply_kind: &'static str,
    reply_payload: &'static str,
}

impl DrakiPlugin for EchoDialogPlugin {
    fn name(&self) -> &'static str {
        "dialog"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        draki_runtime::ALL_TARGETS
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        self.events
            .lock()
            .unwrap()
            .push(format!("boot:{}", ctx.app_id()));
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        match event {
            SystemEvent::RouteChanged { pathname } => {
                self.events
                    .lock()
                    .unwrap()
                    .push(format!("route:{pathname}"));
            }
            SystemEvent::ThemeChanged(mode) => {
                self.events
                    .lock()
                    .unwrap()
                    .push(format!("theme:{}", mode.as_str()));
            }
            SystemEvent::Plugin(ev) if ev.plugin == "dialog" && ev.kind == "pick" => {
                self.events.lock().unwrap().push("plugin:pick".to_string());
                let _ =
                    ctx.handle()
                        .emit_plugin_event("dialog", self.reply_kind, self.reply_payload);
            }
            _ => {}
        }
    }
}

struct WasmOnlyPlugin;

impl DrakiPlugin for WasmOnlyPlugin {
    fn name(&self) -> &'static str {
        "wasm-only"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        &[TargetPlatform::Wasm]
    }
}

struct RecordingTuiListener(Arc<Mutex<Vec<TuiEvent>>>);

impl TuiEventListener for RecordingTuiListener {
    fn on_tui_event(&self, event: &TuiEvent) {
        self.0.lock().unwrap().push(event.clone());
    }
}

#[test]
fn lifecycle_plugins_listeners_host_commands_errors_and_async_effects_work_end_to_end() {
    let fallback_cfg = TuiAppConfig::from_host_config(&HostWindowConfig::default(), "Fallback");
    assert_eq!(fallback_cfg.title.as_deref(), Some("Fallback"));
    let custom_cfg = TuiAppConfig::from_host_config(
        &HostWindowConfig {
            title: Some("Custom".to_string()),
            ..HostWindowConfig::default()
        },
        "Fallback",
    );
    assert_eq!(custom_cfg.title.as_deref(), Some("Custom"));

    // Builder rejects duplicate plugins and unsupported platforms, while plugin_if_supported skips cleanly.
    let dup_err = TuiAppBuilder::default()
        .plugin(EchoDialogPlugin {
            events: Arc::new(Mutex::new(Vec::new())),
            reply_kind: "picked",
            reply_payload: "\"a\"",
        })
        .unwrap()
        .plugin(EchoDialogPlugin {
            events: Arc::new(Mutex::new(Vec::new())),
            reply_kind: "picked",
            reply_payload: "\"b\"",
        })
        .err()
        .expect("duplicate plugin must fail");
    assert!(matches!(
        dup_err,
        PluginError::DuplicatePlugin { name: "dialog" }
    ));

    if TargetPlatform::current() != TargetPlatform::Wasm {
        let plat_err = TuiAppBuilder::default()
            .plugin(WasmOnlyPlugin)
            .err()
            .expect("wasm-only plugin must fail on desktop");
        assert!(matches!(
            plat_err,
            PluginError::UnsupportedPlatform {
                plugin: "wasm-only",
                ..
            }
        ));
        let _ = TuiAppBuilder::default()
            .plugin_if_supported(WasmOnlyPlugin)
            .expect("plugin_if_supported skips unsupported plugin");
    }

    let demo_plugin_events = Arc::new(Mutex::new(Vec::new()));
    let tui_events = Arc::new(Mutex::new(Vec::new()));
    let builder = TuiAppBuilder::default()
        .app_name("TuiDemo")
        .app_id("dev.draki.tui.demo")
        .tick_rate(Duration::from_millis(20))
        .plugin(EchoDialogPlugin {
            events: Arc::clone(&demo_plugin_events),
            reply_kind: "picked",
            reply_payload: "\"/tmp/doc.md\"",
        })
        .unwrap()
        .add_tui_listener(Arc::new(RecordingTuiListener(Arc::clone(&tui_events))));

    let handle = builder.handle();
    let mut driver = builder.test_driver(DemoApp::default(), 80, 24).unwrap();
    driver.render(90, 26).unwrap();
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.click(0, 0).unwrap();

    handle.navigate("/items/99").unwrap();
    handle.set_theme(ThemeMessage::SetLight).unwrap();
    driver.pump().unwrap();

    assert_eq!(driver.app().router.pathname(), "/items/99");
    assert_eq!(driver.app().theme, ThemeMode::Light);

    driver
        .dispatch_host_command(AppCommand::Theme(ThemeMessage::SetDark))
        .unwrap();
    assert_eq!(driver.app().theme, ThemeMode::Dark);

    driver.dispatch_host_command(AppCommand::Exit).unwrap();
    assert!(driver.is_exited());

    assert_eq!(
        *demo_plugin_events.lock().unwrap(),
        vec![
            "boot:dev.draki.tui.demo",
            "route:/items/99",
            "theme:light",
            "theme:dark",
        ]
    );
    let recorded = tui_events.lock().unwrap().clone();
    assert_eq!(recorded.len(), 9);
    assert_eq!(recorded[0], TuiEvent::Resize(90, 26));
    assert!(matches!(recorded[1], TuiEvent::Key(k) if k.code == KeyCode::Tab));
    assert_eq!(recorded[2], TuiEvent::FocusChanged(Some(0)));
    assert!(matches!(recorded[3], TuiEvent::Mouse(_)));
    assert_eq!(
        recorded[4],
        TuiEvent::HostCommand(AppCommand::Navigate(Location::parse("/items/99")))
    );
    assert_eq!(recorded[5], TuiEvent::FocusChanged(None));
    assert_eq!(
        recorded[6],
        TuiEvent::HostCommand(AppCommand::Theme(ThemeMessage::SetLight))
    );
    assert_eq!(
        recorded[7],
        TuiEvent::HostCommand(AppCommand::Theme(ThemeMessage::SetDark))
    );
    assert_eq!(recorded[8], TuiEvent::HostCommand(AppCommand::Exit));

    // Empty TuiList with on_select_index must NOT fire callback on click or Enter.
    struct EmptyListApp {
        selected_calls: usize,
    }
    impl TuiApplication for EmptyListApp {
        type Message = usize;
        fn title(&self) -> String {
            "EmptyList".to_string()
        }
        fn update(&mut self, _msg: usize) -> TuiEffect<usize> {
            self.selected_calls += 1;
            TuiEffect::None
        }
        fn view(&self) -> TuiNode<usize> {
            tui_list(Vec::<String>::new(), None, None).on_select_index(|idx| idx)
        }
    }
    let mut empty_list_driver = TuiTestDriver::new(EmptyListApp { selected_calls: 0 });
    empty_list_driver.render(40, 10).unwrap();
    empty_list_driver
        .send_key(KeyCode::Tab, KeyModifiers::NONE)
        .unwrap();
    empty_list_driver
        .send_key(KeyCode::Enter, KeyModifiers::NONE)
        .unwrap();
    empty_list_driver.click(2, 2).unwrap();
    assert_eq!(empty_list_driver.app().selected_calls, 0);

    // Exercise async TuiEffect::Spawn + TuiEffect::PluginEffect reply + error reply via real UI dispatch.
    struct AsyncTestApp {
        status: String,
    }
    impl TuiApplication for AsyncTestApp {
        type Message = DemoMsg;
        fn title(&self) -> String {
            "Async".to_string()
        }
        fn view(&self) -> TuiNode<DemoMsg> {
            column(vec![
                text(format!("Status: {}", self.status)),
                button("Fetch", Some(DemoMsg::RunAsync)),
                button("Pick", Some(DemoMsg::TriggerPlugin)),
            ])
        }
        fn update(&mut self, msg: DemoMsg) -> TuiEffect<DemoMsg> {
            match msg {
                DemoMsg::RunAsync => TuiEffect::Spawn(Box::pin(async {
                    DemoMsg::AsyncFinished("loaded".to_string())
                })),
                DemoMsg::AsyncFinished(s) => {
                    self.status = s;
                    TuiEffect::None
                }
                DemoMsg::TriggerPlugin => TuiEffect::PluginEffect {
                    event: PluginEvent::new("dialog", "pick", "{}"),
                    on_result: Some(Box::new(DemoMsg::PluginReplied)),
                },
                DemoMsg::PluginReplied(v) => {
                    self.status = v.unwrap_or_default();
                    TuiEffect::None
                }
                _ => TuiEffect::None,
            }
        }
    }

    let async_plugin_events = Arc::new(Mutex::new(Vec::new()));
    let mut ad = TuiAppBuilder::default()
        .app_id("dev.draki.async")
        .plugin(EchoDialogPlugin {
            events: Arc::clone(&async_plugin_events),
            reply_kind: "picked",
            reply_payload: "\"/tmp/doc.md\"",
        })
        .unwrap()
        .test_driver(
            AsyncTestApp {
                status: "init".to_string(),
            },
            60,
            10,
        )
        .unwrap();
    ad.render(60, 10).unwrap();

    ad.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    ad.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert!(
        wait_until(Duration::from_secs(2), || {
            ad.pump().unwrap();
            ad.app().status == "loaded"
        }),
        "async spawn effect did not deliver within 2s"
    );
    assert!(
        wait_until(Duration::from_secs(2), || ad.active_spawns() == 0),
        "completed async spawn must decrement active_spawns back to 0"
    );

    ad.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    ad.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    ad.pump().unwrap();
    assert_eq!(ad.app().status, "/tmp/doc.md");
    assert_eq!(
        *async_plugin_events.lock().unwrap(),
        vec!["boot:dev.draki.async", "plugin:pick"]
    );

    // Plugin error reply clears pending callback cleanly without overwriting state.
    let err_events = Arc::new(Mutex::new(Vec::new()));
    let mut err_driver = TuiAppBuilder::default()
        .app_id("dev.draki.err")
        .plugin(EchoDialogPlugin {
            events: Arc::clone(&err_events),
            reply_kind: "error",
            reply_payload: "\"cancelled\"",
        })
        .unwrap()
        .test_driver(
            AsyncTestApp {
                status: "keep".to_string(),
            },
            60,
            10,
        )
        .unwrap();
    err_driver.render(60, 10).unwrap();
    err_driver
        .send_key(KeyCode::Tab, KeyModifiers::NONE)
        .unwrap();
    err_driver
        .send_key(KeyCode::Tab, KeyModifiers::NONE)
        .unwrap();
    err_driver
        .send_key(KeyCode::Enter, KeyModifiers::NONE)
        .unwrap();
    err_driver.pump().unwrap();
    assert_eq!(err_driver.app().status, "keep");
    assert_eq!(
        err_driver.pending_plugin_results(),
        0,
        "plugin error reply must evict pending result callback"
    );
}

#[test]
fn non_finite_and_inverted_bounds_on_gauge_progress_and_slider_never_panic() {
    assert_eq!(normalized_ratio(f32::NAN, 0.0, 100.0), 0.0);
    assert_eq!(normalized_ratio(50.0, f32::NAN, 100.0), 0.0);
    assert_eq!(normalized_ratio(50.0, 0.0, f32::NAN), 0.0);
    assert_eq!(normalized_ratio(f32::INFINITY, 0.0, 100.0), 0.0);
    assert_eq!(normalized_ratio(f32::NEG_INFINITY, 0.0, 100.0), 0.0);
    assert_eq!(normalized_ratio(50.0, 100.0, 0.0), 0.0);
    assert_eq!(normalized_ratio(50.0, 50.0, 50.0), 0.0);
    assert_eq!(normalized_ratio(0.0, -f32::MAX, f32::MAX), 0.5);

    struct NumericEdgeApp {
        slider_b_val: f32,
        slider_c_val: f32,
        last_slider_a: Option<f32>,
        last_slider_b: Option<f32>,
        last_slider_c: Option<f32>,
    }

    #[derive(Debug, Clone)]
    enum NumMsg {
        SliderA(f32),
        SliderB(f32),
        SliderC(f32),
    }

    impl TuiApplication for NumericEdgeApp {
        type Message = NumMsg;
        fn title(&self) -> String {
            "NumericEdge".to_string()
        }
        fn update(&mut self, msg: NumMsg) -> TuiEffect<NumMsg> {
            match msg {
                NumMsg::SliderA(v) => self.last_slider_a = Some(v),
                NumMsg::SliderB(v) => {
                    self.slider_b_val = v;
                    self.last_slider_b = Some(v);
                }
                NumMsg::SliderC(v) => {
                    self.slider_c_val = v;
                    self.last_slider_c = Some(v);
                }
            }
            TuiEffect::None
        }
        fn view(&self) -> TuiNode<NumMsg> {
            column(vec![
                tui_gauge(f64::NAN, None),
                tui_gauge(f64::INFINITY, None),
                tui_gauge(f64::NEG_INFINITY, None),
                progress(f32::NAN, 0.0, 100.0),
                progress(50.0, 100.0, 0.0),
                slider(
                    f32::NAN,
                    100.0,
                    0.0,
                    f32::NAN,
                    Some(Arc::new(NumMsg::SliderA)),
                ),
                // Direct enum variant bypassing slider() constructor with inverted/NaN bounds
                TuiNode::Slider {
                    value: self.slider_b_val,
                    min: 50.0,
                    max: 10.0,
                    step: -5.0,
                    on_change: Some(Arc::new(NumMsg::SliderB)),
                    style: TuiStyle::default(),
                },
                // Overflow guard: f32::MAX + f32::MAX must clamp to f32::MAX, not Inf/NaN
                slider(
                    self.slider_c_val,
                    0.0,
                    f32::MAX,
                    f32::MAX,
                    Some(Arc::new(NumMsg::SliderC)),
                ),
            ])
        }
    }

    let mut driver = TuiTestDriver::new(NumericEdgeApp {
        slider_b_val: f32::NAN,
        slider_c_val: f32::MAX,
        last_slider_a: None,
        last_slider_b: None,
        last_slider_c: None,
    });
    driver.render(80, 20).unwrap();
    let buf = driver.buffer_text();
    assert_eq!(
        buf.matches("0%").count(),
        5,
        "all 5 non-finite/inverted gauges & progress bars must render 0%:\n{buf}"
    );
    assert!(
        !buf.contains("NaN") && !buf.contains("inf") && !buf.contains("Inf"),
        "buffer must never contain NaN or Inf:\n{buf}"
    );

    // Focus slider A (index 0): sanitized (value=0, lo=0, hi=100, step=1) -> Right emits 1.0
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.app_mut().last_slider_a.take();
    driver.send_key(KeyCode::Right, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app_mut().last_slider_a.take(), Some(1.0));

    // Focus raw inverted/NaN slider B (index 1): sanitized (value=10, lo=10, hi=50, step=1)
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.app_mut().last_slider_b.take();
    driver.send_key(KeyCode::Right, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app_mut().last_slider_b.take(), Some(11.0));
    driver.send_key(KeyCode::Left, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app_mut().last_slider_b.take(), Some(10.0));

    // Focus overflow slider C (index 2): f32::MAX + f32::MAX clamps to f32::MAX; Left steps to 0.0
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.app_mut().last_slider_c.take();
    driver.send_key(KeyCode::Right, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app_mut().last_slider_c.take(), Some(f32::MAX));
    driver.send_key(KeyCode::Left, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.app_mut().last_slider_c.take(), Some(0.0));
}

#[test]
fn terminal_escape_injection_is_stripped_across_all_widgets_and_input_rejects_controls() {
    // Fast-path clean text (including compound ZWJ + variation-selector emoji) stays borrowed.
    assert!(matches!(
        sanitize_terminal_text("Clean UTF-8 世界 🚀 👨‍👩‍👧‍👦 ⚠️", false),
        Cow::Borrowed("Clean UTF-8 世界 🚀 👨‍👩‍👧‍👦 ⚠️")
    ));
    assert!(matches!(
        sanitize_terminal_text("Line 1\nLine 2", true),
        Cow::Borrowed("Line 1\nLine 2")
    ));

    // Strip OSC 52 (BEL, 7-bit ST, 8-bit ST), 8-bit OSC, 7-bit & 8-bit CSI, DCS/APC/PM/SOS, 2-byte ESC, C0, DEL, C1.
    assert_eq!(
        sanitize_terminal_text("A\x1b]52;c;ZXZpbA==\x07B", false),
        "AB"
    );
    assert_eq!(
        sanitize_terminal_text("A\x1b]52;c;ZXZpbA==\x1b\\B", false),
        "AB"
    );
    assert_eq!(
        sanitize_terminal_text("A\x1b]0;title\u{009c}B", false),
        "AB"
    );
    assert_eq!(
        sanitize_terminal_text("A\u{009d}52;c;ZXZpbA==\x07B", false),
        "AB"
    );
    assert_eq!(
        sanitize_terminal_text("\x1b[2J\x1b[31;1mSafe\x1b[0m\u{009b}32mText", false),
        "SafeText"
    );
    assert_eq!(
        sanitize_terminal_text(
            "1\x1bPdcs\x1b\\2\x1b_Gapc\x1b\\3\x1b^pm\x1b\\4\x1bXsos\x1b\\5\x1bc6\x1b(B7",
            false
        ),
        "1234567"
    );
    assert_eq!(
        sanitize_terminal_text("ok\0\x07\x08\r\x7f\u{0085}done", false),
        "okdone"
    );
    assert_eq!(
        sanitize_terminal_text("row1\r\nrow2\tcol", true),
        "row1\nrow2    col"
    );
    assert_eq!(sanitize_terminal_text("row1\r\nrow2", false), "row1 row2");

    // Unicode BiDi overrides/isolates/marks, invisible format chars, and U+2028/U+2029 line/paragraph separators.
    assert_eq!(
        sanitize_terminal_text(
            "A\u{061c}B\u{200e}C\u{200f}D\u{202a}\u{202e}E\u{2066}\u{2069}F\u{200b}G\u{2060}H\u{feff}I",
            false
        ),
        "ABCDEFGHI"
    );
    assert_eq!(
        sanitize_terminal_text("p1\u{2028}p2\u{2029}p3", true),
        "p1\np2\np3"
    );
    assert_eq!(
        sanitize_terminal_text("p1\u{2028}p2\u{2029}p3", false),
        "p1 p2 p3"
    );

    // CAN (\x18) / SUB (\x1a) abort control strings & CSI; unterminated OSC recovers on \x1b[31m and \u{009b}31m; lone trailing ESC.
    assert_eq!(
        sanitize_terminal_text("X\x1b]0;aborted\x18Y\x1b[31\x1aZ", false),
        "XYZ"
    );
    assert_eq!(
        sanitize_terminal_text("\x1b]0;unterminated\x1b[31mvisible", false),
        "visible"
    );
    assert_eq!(
        sanitize_terminal_text("\x1b]0;unterminated\u{009b}31mvisible", false),
        "visible"
    );
    assert_eq!(sanitize_terminal_text("trailing\x1b", false), "trailing");

    // Masked TuiNode::Input::plain_text() must never leak secret plaintext.
    let masked_node = input::<()>("pwd", "s3cr3t", "Password", None, None).masked(true);
    let plain = masked_node.plain_text();
    assert_eq!(plain, "••••••");
    assert!(!plain.contains("s3cr3t"));

    struct EscapeApp {
        input_val: String,
    }
    #[derive(Debug, Clone)]
    enum EscMsg {
        SetInput(String),
        Noop,
    }
    impl TuiApplication for EscapeApp {
        type Message = EscMsg;
        fn title(&self) -> String {
            "EscapeTest".to_string()
        }
        fn update(&mut self, msg: EscMsg) -> TuiEffect<EscMsg> {
            if let EscMsg::SetInput(v) = msg {
                self.input_val = v;
            }
            TuiEffect::None
        }
        fn view(&self) -> TuiNode<EscMsg> {
            let osc = "\x1b]52;c;ZXZpbA==\x07";
            let csi = "\x1b[31m";
            let c1 = "\u{009b}2J";
            column(vec![
                text(format!("{osc}TextSafe{csi}")),
                rich_text(vec![TuiSpan::new(format!("{csi}SpanSafe{osc}"))]),
                button(format!("{osc}BtnSafe{c1}"), Some(EscMsg::Noop)),
                input(
                    "in",
                    self.input_val.clone(),
                    format!("{osc}PlaceSafe"),
                    Some(Arc::new(EscMsg::SetInput)),
                    None,
                ),
                checkbox(format!("{osc}ChkSafe"), true, None),
                switch(format!("{csi}SwSafe"), false, None),
                select(
                    vec![format!("{osc}OptSafe")],
                    Some(format!("{osc}OptSafe")),
                    None,
                ),
                radio(format!("{c1}RadSafe"), "v", true, None),
                table(
                    vec![format!("{osc}HdrSafe")],
                    vec![vec![format!("{csi}CellSafe")]],
                )
                .height(TuiLength::Fixed(3)),
                markdown(format!(
                    "# {osc}MdHead\n- {csi}MdBullet\n```\n{osc}MdCode\n```"
                ))
                .height(TuiLength::Fixed(4)),
                text_editor("ed", format!("{osc}EdValSafe{csi}"), None)
                    .title(format!("{csi}EdTitle"))
                    .height(TuiLength::Fixed(3)),
                tooltip(text("TipChild"), format!("{osc}TipSafe")),
                chart(
                    Some(format!("{osc}ChartTitle")),
                    TuiChartKind::Bar,
                    vec![format!("{csi}B1A")],
                    vec![5],
                )
                .height(TuiLength::Fixed(5)),
                tui_box(
                    Some(format!("{osc}BoxTitle")),
                    TuiBorder::Plain,
                    tui_gauge(0.5, Some(format!("{csi}GaugeLbl")))
                        .title(format!("{osc}GaugeTitle")),
                )
                .height(TuiLength::Fixed(5)),
                tui_list(vec![format!("{osc}ListItem")], Some(0), None)
                    .title(format!("{csi}ListTitle"))
                    .highlight_symbol(format!("{osc}> "))
                    .height(TuiLength::Fixed(3)),
                tui_sparkline(Some(format!("{osc}SparkTitle")), vec![1, 4, 2])
                    .height(TuiLength::Fixed(4)),
                tui_status_bar(
                    format!("{osc}LeftSafe"),
                    format!("{csi}MidSafe"),
                    format!("{c1}RightSafe"),
                ),
            ])
        }
    }

    let mut driver = TuiTestDriver::new(EscapeApp {
        input_val: String::new(),
    });
    driver.render(100, 56).unwrap();

    // Verify no raw control or escape characters leaked into any cell of the terminal buffer.
    let raw = driver.raw_buffer();
    for y in raw.area.y..raw.area.y + raw.area.height {
        for x in raw.area.x..raw.area.x + raw.area.width {
            if let Some(cell) = raw.cell((x, y)) {
                for ch in cell.symbol().chars() {
                    assert!(
                        !ch.is_control(),
                        "control char {ch:?} leaked into cell ({x}, {y})"
                    );
                }
            }
        }
    }
    let rendered = driver.buffer_text();
    for forbidden in ["ZXZpbA==", "[31m", "2J", "]52;"] {
        assert!(
            !rendered.contains(forbidden),
            "escape residue {forbidden:?} must be completely stripped:\n{rendered}"
        );
    }
    for expected in [
        "TextSafe",
        "SpanSafe",
        "BtnSafe",
        "PlaceSafe",
        "ChkSafe",
        "SwSafe",
        "OptSafe",
        "RadSafe",
        "HdrSafe",
        "CellSafe",
        "MdHead",
        "MdBullet",
        "MdCode",
        "EdValSafe",
        "EdTitle",
        "TipSafe",
        "ChartTitle",
        "B1A",
        "BoxTitle",
        "GaugeTitle",
        "GaugeLbl",
        "ListTitle",
        "ListItem",
        "SparkTitle",
        "LeftSafe",
        "MidSafe",
        "RightSafe",
    ] {
        assert!(
            rendered.contains(expected),
            "expected sanitized text {expected:?} in buffer:\n{rendered}"
        );
    }

    // Focus Input (index 1) and attempt to type ESC / BEL / NUL / C1 control characters -> rejected.
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_text("ok").unwrap();
    for ctrl in ['\x1b', '\x07', '\0', '\r', '\u{009b}'] {
        driver
            .send_key(KeyCode::Char(ctrl), KeyModifiers::NONE)
            .unwrap();
    }
    assert_eq!(driver.app().input_val, "ok");
}

#[test]
fn bounded_pending_plugin_results_pump_channels_and_spawn_concurrency_with_shutdown_cleanup() {
    // 1. Bounded pending_plugin_results: 300 unanswered effects -> capped at MAX_PENDING_PLUGIN_RESULTS (256),
    //    evicting the oldest 44 so the next reply delivers callback #44.
    struct QueueBoundApp {
        next_id: usize,
        replied_ids: Vec<usize>,
        host_cmd_count: usize,
        spawn_drop_counter: Arc<AtomicUsize>,
    }

    #[derive(Debug, Clone)]
    enum BoundMsg {
        FirePlugins(usize),
        PluginReply(usize),
        SpawnPending(usize),
    }

    struct DropCounterFuture(Arc<AtomicUsize>);
    impl Drop for DropCounterFuture {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }
    impl std::future::Future for DropCounterFuture {
        type Output = BoundMsg;
        fn poll(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Self::Output> {
            std::task::Poll::Pending
        }
    }

    impl TuiApplication for QueueBoundApp {
        type Message = BoundMsg;
        fn title(&self) -> String {
            "Bound".to_string()
        }
        fn view(&self) -> TuiNode<BoundMsg> {
            column(vec![
                button("FirePlugins", Some(BoundMsg::FirePlugins(300))),
                button("SpawnPending", Some(BoundMsg::SpawnPending(80))),
            ])
        }
        fn update(&mut self, msg: BoundMsg) -> TuiEffect<BoundMsg> {
            match msg {
                BoundMsg::FirePlugins(n) => {
                    let mut effects = Vec::with_capacity(n);
                    for _ in 0..n {
                        let id = self.next_id;
                        self.next_id += 1;
                        effects.push(TuiEffect::PluginEffect {
                            event: PluginEvent::new("slow-plugin", "req", "{}"),
                            on_result: Some(Box::new(move |_| BoundMsg::PluginReply(id))),
                        });
                    }
                    TuiEffect::Batch(effects)
                }
                BoundMsg::PluginReply(id) => {
                    self.replied_ids.push(id);
                    TuiEffect::None
                }
                BoundMsg::SpawnPending(n) => {
                    let mut effects = Vec::with_capacity(n);
                    for _ in 0..n {
                        effects.push(TuiEffect::Spawn(Box::pin(DropCounterFuture(Arc::clone(
                            &self.spawn_drop_counter,
                        )))));
                    }
                    TuiEffect::Batch(effects)
                }
            }
        }
        fn on_host_command(&mut self, cmd: AppCommand) -> TuiEffect<BoundMsg> {
            if matches!(cmd, AppCommand::Theme(_)) {
                self.host_cmd_count += 1;
            }
            TuiEffect::None
        }
    }

    let mut lifecycle = AppLifecycle::with_target_and_capacity(
        "BoundApp",
        "dev.draki.bound",
        EngineKind::Tui,
        TargetPlatform::current(),
        512,
    );
    lifecycle.boot().unwrap();
    let handle = lifecycle.handle();
    let shared_lc = Arc::new(Mutex::new(lifecycle));
    let dropped_futures = Arc::new(AtomicUsize::new(0));

    let mut driver = TuiTestDriver::with_config_and_lifecycle(
        QueueBoundApp {
            next_id: 0,
            replied_ids: Vec::new(),
            host_cmd_count: 0,
            spawn_drop_counter: Arc::clone(&dropped_futures),
        },
        TuiAppConfig::default(),
        Some(shared_lc),
        Vec::new(),
        60,
        10,
    );
    driver.render(60, 10).unwrap();

    // Trigger 300 unanswered PluginEffects via button 0.
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.pending_plugin_results(), MAX_PENDING_PLUGIN_RESULTS);

    // Send 1 reply -> oldest surviving callback (#44, since 0..44 were evicted) runs.
    driver
        .dispatch_host_command(AppCommand::Plugin(PluginEvent::new(
            "slow-plugin",
            "result",
            "\"ok\"",
        )))
        .unwrap();
    assert_eq!(
        driver.app().replied_ids,
        vec![300 - MAX_PENDING_PLUGIN_RESULTS]
    );
    assert_eq!(
        driver.pending_plugin_results(),
        MAX_PENDING_PLUGIN_RESULTS - 1
    );

    // 2. Bounded pump_channels: enqueue 350 host commands -> one pump() drains strictly MAX_MESSAGES_PER_PUMP (256),
    //    remaining 94 drain on the next pump().
    for _ in 0..350 {
        handle.set_theme(ThemeMessage::Toggle).unwrap();
    }
    driver.pump().unwrap();
    assert_eq!(driver.app().host_cmd_count, MAX_MESSAGES_PER_PUMP);
    driver.pump().unwrap();
    assert_eq!(driver.app().host_cmd_count, 350);

    // 3. Bounded TuiEffect::Spawn concurrency: requesting 80 pending futures caps active_spawns at 64
    //    (and drops the 16 excess futures immediately); dispatching AppCommand::Exit signals shutdown
    //    so all 64 workers exit cleanly while driver remains inspectable.
    driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
    driver.send_key(KeyCode::Enter, KeyModifiers::NONE).unwrap();
    assert_eq!(driver.active_spawns(), MAX_CONCURRENT_SPAWNS);
    assert_eq!(
        dropped_futures.load(Ordering::Acquire),
        80 - MAX_CONCURRENT_SPAWNS
    );

    driver.dispatch_host_command(AppCommand::Exit).unwrap();
    assert!(driver.is_exited());
    assert!(
        wait_until(Duration::from_secs(2), || {
            dropped_futures.load(Ordering::Acquire) == 80 && driver.active_spawns() == 0
        }),
        "all 64 spawned worker threads must observe shutdown, drop futures, and decrement active_spawns (dropped={}, active={})",
        dropped_futures.load(Ordering::Acquire),
        driver.active_spawns()
    );
}
