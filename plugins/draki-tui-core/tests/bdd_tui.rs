//! Executable Gherkin BDD runner for `tests/bdd/features/14_tui_engine.feature` (`@rust`).

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_tui_core::crossterm::event::{KeyCode, KeyModifiers};
use draki_tui_core::{
    AppCommand, AppHandle, BootContext, DrakiPlugin, DrakiRoute, Location, PluginError,
    PluginEvent, RawModeGuard, Router, RouterMessage, SystemEvent, TargetPlatform,
    TerminalLifecycleOps, ThemeMessage, ThemeMode, TuiAlign, TuiAppBuilder, TuiApplication,
    TuiBorder, TuiChartKind, TuiColor, TuiEffect, TuiEvent, TuiEventListener, TuiLength, TuiNode,
    TuiPadding, TuiSpan, TuiTestDriver, button, chart, column, container, empty, input, markdown,
    mouse_area, opaque, rich_text, row, stack, table, text, text_editor, tui_box, tui_gauge,
    tui_list, tui_sparkline, tui_status_bar,
};

#[derive(Debug, Default)]
struct RecordingTerminalOps {
    log: Arc<Mutex<Vec<&'static str>>>,
}

impl TerminalLifecycleOps for RecordingTerminalOps {
    fn enter_raw_mode(&mut self) -> io::Result<()> {
        self.log.lock().expect("log mutex").push("enter_raw");
        Ok(())
    }
    fn leave_raw_mode(&mut self) -> io::Result<()> {
        self.log.lock().expect("log mutex").push("leave_raw");
        Ok(())
    }
    fn enter_alternate_screen(&mut self) -> io::Result<()> {
        self.log.lock().expect("log mutex").push("enter_alt");
        Ok(())
    }
    fn leave_alternate_screen(&mut self) -> io::Result<()> {
        self.log.lock().expect("log mutex").push("leave_alt");
        Ok(())
    }
    fn enable_mouse_capture(&mut self) -> io::Result<()> {
        self.log.lock().expect("log mutex").push("enable_mouse");
        Ok(())
    }
    fn disable_mouse_capture(&mut self) -> io::Result<()> {
        self.log.lock().expect("log mutex").push("disable_mouse");
        Ok(())
    }
    fn hide_cursor(&mut self) -> io::Result<()> {
        self.log.lock().expect("log mutex").push("hide_cursor");
        Ok(())
    }
    fn show_cursor(&mut self) -> io::Result<()> {
        self.log.lock().expect("log mutex").push("show_cursor");
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BddRoute {
    Home,
    Item(String),
}

impl DrakiRoute for BddRoute {
    fn match_pathname(pathname: &str) -> Option<Self> {
        let trimmed = pathname.trim_matches('/');
        if trimmed.is_empty() {
            return Some(Self::Home);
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
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScreenMode {
    Gallery,
    FocusBatch,
    InputEdit,
    Routed,
    ModalOverlay,
    ThemeView,
    TuiPrimitives,
    PluginIntegration,
}

#[derive(Debug, Clone)]
enum BddMsg {
    BatchAction,
    SecondaryAction,
    SetQuery(String),
    SubmitQuery,
    SetEditor(String),
    Navigate(RouterMessage),
    OpenModal,
    CloseModal,
    ToggleTheme,
    SelectService(String),
    DispatchPlugin,
    PluginReplied(Option<String>),
}

struct BddTuiApp {
    mode: ScreenMode,
    count: i32,
    status: String,
    secondary_clicks: usize,
    query: String,
    submitted: Vec<String>,
    editor_text: String,
    router: Router,
    show_modal: bool,
    base_clicks: usize,
    theme: ThemeMode,
    selected_service: String,
    plugin_reply: String,
}

impl BddTuiApp {
    fn new(mode: ScreenMode) -> Self {
        Self {
            mode,
            count: 0,
            status: "idle".to_string(),
            secondary_clicks: 0,
            query: String::new(),
            submitted: Vec::new(),
            editor_text: "draft".to_string(),
            router: Router::new(Location::parse("/")),
            show_modal: false,
            base_clicks: 0,
            theme: ThemeMode::Dark,
            selected_service: "api".to_string(),
            plugin_reply: String::new(),
        }
    }
}

impl TuiApplication for BddTuiApp {
    type Message = BddMsg;

    fn title(&self) -> String {
        format!("TUI BDD ({})", self.router.pathname())
    }

    fn theme_mode(&self) -> ThemeMode {
        self.theme
    }

    fn pathname(&self) -> Option<&str> {
        Some(self.router.pathname())
    }

    fn update(&mut self, msg: BddMsg) -> TuiEffect<BddMsg> {
        match msg {
            BddMsg::BatchAction => {
                self.count += 1;
                self.status = format!("batched-{}", self.count);
                self.base_clicks += 1;
                TuiEffect::None
            }
            BddMsg::SecondaryAction => {
                self.secondary_clicks += 1;
                TuiEffect::None
            }
            BddMsg::SetQuery(v) => {
                self.query = v;
                TuiEffect::None
            }
            BddMsg::SubmitQuery => {
                self.submitted.push(self.query.clone());
                TuiEffect::None
            }
            BddMsg::SetEditor(v) => {
                self.editor_text = v;
                TuiEffect::None
            }
            BddMsg::Navigate(rm) => {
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
                    RouterMessage::SetLoading(l) => {
                        self.router.set_loading(l);
                    }
                    RouterMessage::SetError(e) => {
                        self.router.set_error(e);
                    }
                    RouterMessage::ClearError => {
                        self.router.clear_error();
                    }
                }
                TuiEffect::None
            }
            BddMsg::OpenModal => {
                self.show_modal = true;
                TuiEffect::None
            }
            BddMsg::CloseModal => {
                self.show_modal = false;
                TuiEffect::None
            }
            BddMsg::ToggleTheme => {
                self.theme.toggle();
                TuiEffect::None
            }
            BddMsg::SelectService(v) => {
                self.selected_service = v;
                TuiEffect::None
            }
            BddMsg::DispatchPlugin => TuiEffect::PluginEffect {
                event: PluginEvent::new("echo", "ping", "hello"),
                on_result: Some(Box::new(BddMsg::PluginReplied)),
            },
            BddMsg::PluginReplied(val) => {
                self.plugin_reply = val.unwrap_or_default();
                TuiEffect::None
            }
        }
    }

    fn on_host_command(&mut self, cmd: AppCommand) -> TuiEffect<BddMsg> {
        match cmd {
            AppCommand::Navigate(loc) => self.update(BddMsg::Navigate(RouterMessage::Push(loc))),
            AppCommand::Back => self.update(BddMsg::Navigate(RouterMessage::Back)),
            AppCommand::Forward => self.update(BddMsg::Navigate(RouterMessage::Forward)),
            AppCommand::Theme(ThemeMessage::Toggle) => self.update(BddMsg::ToggleTheme),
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

    fn view(&self) -> TuiNode<BddMsg> {
        match self.mode {
            ScreenMode::Gallery => container(column(vec![
                row(vec![
                    text("Dashboard Heading").bold(true).fg(TuiColor::Cyan),
                    rich_text(vec![
                        TuiSpan::new("Status: "),
                        TuiSpan::new("Healthy").bold(true).fg(TuiColor::Green),
                    ]),
                ]),
                row(vec![
                    container(table(
                        vec!["Service".to_string(), "State".to_string()],
                        vec![
                            vec!["api".to_string(), "running".to_string()],
                            vec!["worker".to_string(), "ready".to_string()],
                        ],
                    ))
                    .border(TuiBorder::Rounded),
                    container(column(vec![
                        markdown("# Release Notes\n- Zero TTY required"),
                        chart(
                            Some("Throughput".to_string()),
                            TuiChartKind::Bar,
                            vec!["Q1".to_string(), "Q2".to_string()],
                            vec![20, 45],
                        ),
                    ]))
                    .border(TuiBorder::Plain),
                ]),
            ]))
            .border(TuiBorder::Rounded),

            ScreenMode::FocusBatch => column(vec![
                text(format!("Count={} Status={}", self.count, self.status)),
                row(vec![
                    button("Apply Batch", Some(BddMsg::BatchAction)),
                    button("Secondary", Some(BddMsg::SecondaryAction)),
                ]),
            ]),

            ScreenMode::InputEdit => column(vec![
                text(format!("Query={} Editor={}", self.query, self.editor_text)),
                input(
                    "search",
                    self.query.clone(),
                    "Type query...",
                    Some(Arc::new(BddMsg::SetQuery)),
                    Some(BddMsg::SubmitQuery),
                ),
                text_editor(
                    "notes",
                    self.editor_text.clone(),
                    Some(Arc::new(BddMsg::SetEditor)),
                ),
            ]),

            ScreenMode::Routed => {
                let route = self
                    .router
                    .current_route::<BddRoute>()
                    .unwrap_or(BddRoute::Home);
                let sidebar = match &route {
                    BddRoute::Home => text("@sidebar: Home Nav"),
                    BddRoute::Item(id) => text(format!("@sidebar: Item #{id}")),
                };
                let content = match &route {
                    BddRoute::Home => column(vec![
                        text("Home Page"),
                        button(
                            "Go Item 42",
                            Some(BddMsg::Navigate(RouterMessage::Push(Location::parse(
                                "/items/42",
                            )))),
                        ),
                    ]),
                    BddRoute::Item(id) => column(vec![
                        text(format!("Item Route params.id={id}")),
                        row(vec![
                            button("Back", Some(BddMsg::Navigate(RouterMessage::Back))),
                            button("Forward", Some(BddMsg::Navigate(RouterMessage::Forward))),
                        ]),
                    ]),
                };
                container(column(vec![
                    text(format!("Layout Shell ({})", self.router.pathname())).bold(true),
                    row(vec![
                        container(sidebar).border(TuiBorder::Plain),
                        container(content).border(TuiBorder::Plain),
                    ]),
                ]))
                .border(TuiBorder::Rounded)
            }

            ScreenMode::ModalOverlay => {
                let base = column(vec![
                    text("UNDERLYING_BASE_TEXT_SHOULD_NOT_BLEED"),
                    button("Base Action", Some(BddMsg::BatchAction)),
                    button("Open Modal", Some(BddMsg::OpenModal)),
                ]);
                let modal_layer = if self.show_modal {
                    opaque(mouse_area(
                        container(opaque(
                            container(column(vec![
                                text("Modal Card Title").bold(true),
                                button("Dismiss", Some(BddMsg::CloseModal)),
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
                        Some(BddMsg::CloseModal),
                    ))
                } else {
                    empty()
                };
                stack(vec![base, modal_layer])
            }

            ScreenMode::ThemeView => {
                let fg = match self.theme {
                    ThemeMode::Dark => TuiColor::White,
                    ThemeMode::Light => TuiColor::Black,
                };
                column(vec![
                    text(format!("Theme: {}", self.theme.as_str())).fg(fg),
                    button("Toggle Theme", Some(BddMsg::ToggleTheme)),
                ])
            }

            ScreenMode::TuiPrimitives => column(vec![
                tui_box(
                    Some("Cluster Panel".to_string()),
                    TuiBorder::Rounded,
                    column(vec![
                        tui_gauge(0.75, Some("CPU 75%".to_string())),
                        tui_sparkline(Some("Traffic".to_string()), vec![1, 3, 7, 5, 9, 4]),
                        tui_list(
                            vec!["api".to_string(), "worker".to_string(), "cron".to_string()],
                            None,
                            Some(Arc::new(BddMsg::SelectService)),
                        )
                        .selected_value(self.selected_service.clone())
                        .highlight_symbol("> ")
                        .title("Services"),
                    ]),
                ),
                tui_status_bar("NORMAL", "cluster-1", "q: quit"),
            ]),

            ScreenMode::PluginIntegration => column(vec![
                text(format!(
                    "Route={} Reply={}",
                    self.router.pathname(),
                    self.plugin_reply
                )),
                button("Ping Plugin", Some(BddMsg::DispatchPlugin)),
            ]),
        }
    }
}

struct RecordingPlugin {
    log: Arc<Mutex<Vec<String>>>,
}

impl DrakiPlugin for RecordingPlugin {
    fn name(&self) -> &'static str {
        "echo"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        draki_runtime::ALL_TARGETS
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        self.log
            .lock()
            .expect("plugin log mutex")
            .push(format!("boot:{}", ctx.app_id()));
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        match event {
            SystemEvent::ThemeChanged(mode) => {
                self.log
                    .lock()
                    .expect("plugin log mutex")
                    .push(format!("theme:{}", mode.as_str()));
            }
            SystemEvent::RouteChanged { pathname } => {
                self.log
                    .lock()
                    .expect("plugin log mutex")
                    .push(format!("route:{pathname}"));
            }
            SystemEvent::Plugin(ev) if ev.plugin == "echo" && ev.kind == "ping" => {
                self.log
                    .lock()
                    .expect("plugin log mutex")
                    .push(format!("plugin:{}", ev.payload));
                let _ = ctx
                    .handle()
                    .emit_plugin_event("echo", "ping_result", "\"pong-ok\"");
            }
            _ => {}
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        self.log
            .lock()
            .expect("plugin log mutex")
            .push("shutdown".to_string());
    }
}

struct RecordingTuiListener(Arc<Mutex<Vec<TuiEvent>>>);

impl TuiEventListener for RecordingTuiListener {
    fn on_tui_event(&self, event: &TuiEvent) {
        self.0
            .lock()
            .expect("tui listener mutex")
            .push(event.clone());
    }
}

#[derive(Default)]
struct TuiWorld {
    driver: Option<TuiTestDriver<BddTuiApp>>,
    app_handle: Option<AppHandle>,
    plugin_log: Option<Arc<Mutex<Vec<String>>>>,
    tui_events: Option<Arc<Mutex<Vec<TuiEvent>>>>,
    normal_guard_log: Arc<Mutex<Vec<&'static str>>>,
    panic_guard_log: Arc<Mutex<Vec<&'static str>>>,
    guard_prepared: bool,
    modal_close_rect: Option<(u16, u16, u16, u16)>,
}

impl TuiWorld {
    fn driver(&self) -> &TuiTestDriver<BddTuiApp> {
        self.driver
            .as_ref()
            .expect("TuiTestDriver must be initialized by Given step")
    }

    fn driver_mut(&mut self) -> &mut TuiTestDriver<BddTuiApp> {
        self.driver
            .as_mut()
            .expect("TuiTestDriver must be initialized by Given step")
    }
}

fn execute_step(world: &mut TuiWorld, step: &Step) {
    match step.text.as_str() {
        "a TUI application rendered via `TuiTestDriver` at 80x24" => {
            world.driver = Some(TuiTestDriver::with_size(
                BddTuiApp::new(ScreenMode::Gallery),
                80,
                24,
            ));
        }
        "the frame renders containers, columns, rows, borders, text, rich text, table, markdown, and charts" =>
        {
            world.driver_mut().render(80, 24).expect("render 80x24");
        }
        "`buffer_text()` contains the rendered box borders, headings, labels, table headers, and rows without requiring a real TTY" =>
        {
            let buf = world.driver().buffer_text();
            assert!(
                buf.contains('╭') || buf.contains('┌'),
                "expected box border in buffer:\n{buf}"
            );
            assert!(buf.contains("Dashboard Heading"), "missing heading:\n{buf}");
            assert!(buf.contains("Status: Healthy"), "missing rich text:\n{buf}");
            assert!(
                buf.contains("Service") && buf.contains("State"),
                "missing table headers:\n{buf}"
            );
            assert!(
                buf.contains("api") && buf.contains("running") && buf.contains("worker"),
                "missing table rows:\n{buf}"
            );
            assert!(
                buf.contains("Release Notes") && buf.contains("Zero TTY required"),
                "missing markdown:\n{buf}"
            );
            assert!(buf.contains("Throughput"), "missing chart title:\n{buf}");
        }
        "a TUI screen with focusable buttons wired to `useUiState` and `batch()` updates" => {
            let mut driver = TuiTestDriver::new(BddTuiApp::new(ScreenMode::FocusBatch));
            driver.render(80, 24).expect("render focus screen");
            world.driver = Some(driver);
        }
        "I send `Tab` to focus the action button and press `Enter`" => {
            let driver = world.driver_mut();
            driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("Tab");
            assert_eq!(driver.focused_index(), Some(0));
            driver
                .send_key(KeyCode::Enter, KeyModifiers::NONE)
                .expect("Enter");
        }
        "the button activates and applies the batched state mutations atomically" => {
            let driver = world.driver();
            assert_eq!(driver.app().count, 1);
            assert_eq!(driver.app().status, "batched-1");
            assert!(driver.buffer_text().contains("Count=1 Status=batched-1"));
        }
        "pressing `Shift+Tab` moves focus backward cleanly through the focus ring" => {
            let driver = world.driver_mut();
            // Advance to index 1, then Shift+Tab back to index 0, then Shift+Tab wraps to index 1.
            driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("Tab to secondary");
            assert_eq!(driver.focused_index(), Some(1));
            driver
                .send_key(KeyCode::BackTab, KeyModifiers::SHIFT)
                .expect("Shift+Tab to 0");
            assert_eq!(driver.focused_index(), Some(0));
            driver
                .send_key(KeyCode::BackTab, KeyModifiers::SHIFT)
                .expect("Shift+Tab wrap to 1");
            assert_eq!(driver.focused_index(), Some(1));
        }
        "a TUI screen with an editable `<Input>` and a submit handler" => {
            let mut driver = TuiTestDriver::new(BddTuiApp::new(ScreenMode::InputEdit));
            driver.render(80, 24).expect("render input screen");
            world.driver = Some(driver);
        }
        r#"I focus the input, type "query", press `Backspace`, type "!" and press `Enter`"# => {
            let driver = world.driver_mut();
            driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("focus Input");
            assert_eq!(driver.focused_index(), Some(0));
            driver.send_text("query").expect("type query");
            assert!(!driver.is_exited(), "typing 'q' inside Input must not quit");
            driver
                .send_key(KeyCode::Backspace, KeyModifiers::NONE)
                .expect("Backspace");
            driver
                .send_key(KeyCode::Char('!'), KeyModifiers::NONE)
                .expect("type !");
            driver
                .send_key(KeyCode::Enter, KeyModifiers::NONE)
                .expect("Enter submit");
        }
        r#"the input value updates to "quer!" even though the character "q" was typed"# => {
            let driver = world.driver();
            assert_eq!(driver.app().query, "quer!");
            assert!(!driver.is_exited());
            // Also verify TextEditor accepts 'q' without triggering quit.
            let mut editor_driver = TuiTestDriver::new(BddTuiApp::new(ScreenMode::InputEdit));
            editor_driver.render(80, 24).expect("render editor");
            editor_driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("tab 1");
            editor_driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("tab 2 -> TextEditor");
            editor_driver.send_text("q").expect("type q in editor");
            assert!(!editor_driver.is_exited());
            assert_eq!(editor_driver.app().editor_text, "draftq");
        }
        "pressing `Enter` dispatches the input's `onSubmit` handler" => {
            assert_eq!(world.driver().app().submitted, vec!["quer!".to_string()]);
        }
        "pressing `q` after blurring focus or pressing `Ctrl+C` exits cleanly" => {
            // Case 1: Esc blurs focus, then 'q' exits.
            let driver = world.driver_mut();
            driver
                .send_key(KeyCode::Esc, KeyModifiers::NONE)
                .expect("Esc blur");
            assert_eq!(driver.focused_index(), None);
            driver
                .send_key(KeyCode::Char('q'), KeyModifiers::NONE)
                .expect("q exit");
            assert!(driver.is_exited());

            // Case 2: Ctrl+C exits even while Input is focused.
            let mut ctrl_c_driver = TuiTestDriver::new(BddTuiApp::new(ScreenMode::InputEdit));
            ctrl_c_driver.render(80, 24).expect("render");
            ctrl_c_driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("focus Input");
            ctrl_c_driver
                .send_key(KeyCode::Char('c'), KeyModifiers::CONTROL)
                .expect("Ctrl+C");
            assert!(ctrl_c_driver.is_exited());
        }
        "a routed TUI application with home `/`, dynamic `/items/[id]`, nested layout, and `@sidebar` slot" =>
        {
            let mut driver = TuiTestDriver::new(BddTuiApp::new(ScreenMode::Routed));
            driver.render(80, 24).expect("render routed home");
            let buf = driver.buffer_text();
            assert!(buf.contains("Layout Shell (/)"));
            assert!(buf.contains("@sidebar: Home Nav"));
            assert!(buf.contains("Home Page"));
            world.driver = Some(driver);
        }
        r#"I activate `<Link href="/items/42">`"# => {
            let driver = world.driver_mut();
            driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("focus link");
            driver
                .send_key(KeyCode::Enter, KeyModifiers::NONE)
                .expect("activate link");
        }
        r#"the router transitions to `/items/42` with `params.id == "42"` and updates the layout and slot views"# =>
        {
            let driver = world.driver();
            assert_eq!(driver.app().router.pathname(), "/items/42");
            assert_eq!(
                driver.app().router.current_route::<BddRoute>(),
                Some(BddRoute::Item("42".to_string()))
            );
            let buf = driver.buffer_text();
            assert!(buf.contains("Layout Shell (/items/42)"), "buf:\n{buf}");
            assert!(buf.contains("@sidebar: Item #42"), "buf:\n{buf}");
            assert!(buf.contains("Item Route params.id=42"), "buf:\n{buf}");
        }
        "I activate `<Link back>` and then `<Link forward>`" => {
            let driver = world.driver_mut();
            // Focus and activate Back button (index 0 on Item view)
            let back_rect = driver.focusable_rect(0).expect("Back button rect");
            driver
                .click(back_rect.x + 1, back_rect.y)
                .expect("click Back");
            assert_eq!(driver.app().router.pathname(), "/");
            // Restore forward via host command / router forward
            driver
                .dispatch_host_command(AppCommand::Forward)
                .expect("Forward");
        }
        "the router restores `/` and moves forward to `/items/42`" => {
            assert_eq!(world.driver().app().router.pathname(), "/items/42");
            let buf = world.driver().buffer_text();
            assert!(buf.contains("@sidebar: Item #42"));
        }
        "a `<Stack>` containing a base view and a `<Modal open={showModal} onClose={close}>`" => {
            let mut driver = TuiTestDriver::new(BddTuiApp::new(ScreenMode::ModalOverlay));
            driver.render(80, 24).expect("render base stack");
            assert!(!driver.app().show_modal);
            world.driver = Some(driver);
        }
        "`showModal` becomes true and the frame renders" => {
            let driver = world.driver_mut();
            let open_rect = driver.focusable_rect(1).expect("Open Modal button rect");
            driver
                .click(open_rect.x + 1, open_rect.y)
                .expect("click Open Modal");
            assert!(driver.app().show_modal);
            let close_rect = driver.focusable_rect(0).expect("Modal Dismiss rect");
            world.modal_close_rect =
                Some((close_rect.x, close_rect.y, close_rect.width, close_rect.height));
        }
        "the modal card renders centered over a cleared region so base text does not bleed through" =>
        {
            let (cx, cy, cw, _) = world.modal_close_rect.expect("modal rect");
            assert!(
                cx >= 20 && cx + cw <= 60,
                "modal card must be centered horizontally in 80-col terminal, got x={cx}, w={cw}"
            );
            let title_row: String = (cx..cx + cw)
                .filter_map(|x| world.driver().raw_buffer().cell((x, cy.saturating_sub(1))))
                .map(|c| c.symbol())
                .collect();
            assert!(
                title_row.contains("Modal Card Title"),
                "missing modal title in cleared card: {title_row:?}"
            );
            assert!(
                !title_row.contains("UNDERLYING_BASE_TEXT"),
                "base text bled through cleared modal card: {title_row:?}"
            );
        }
        "clicking inside the modal card does not dismiss the modal" => {
            let (cx, cy, _, _) = world.modal_close_rect.expect("modal rect");
            world
                .driver_mut()
                .click(cx, cy.saturating_sub(1))
                .expect("click modal title");
            assert!(
                world.driver().app().show_modal,
                "clicking inside modal card must not dismiss modal"
            );
        }
        "clicking the backdrop outside the card dispatches `onClose`" => {
            let (cx, cy, cw, _) = world.modal_close_rect.expect("modal rect");
            let outside_x = (cx + cw + 8).min(79);
            world
                .driver_mut()
                .click(outside_x, cy)
                .expect("click backdrop");
            assert!(
                !world.driver().app().show_modal,
                "clicking backdrop must dispatch onClose"
            );
            assert_eq!(world.driver().app().base_clicks, 0);
        }
        "a TUI view using `useTheme()` with `dark:` and `data-*` conditional styles" => {
            let log = Arc::new(Mutex::new(Vec::new()));
            let builder = TuiAppBuilder::default()
                .app_id("dev.draki.tui.theme.bdd")
                .plugin(RecordingPlugin {
                    log: Arc::clone(&log),
                })
                .expect("register plugin");
            let mut driver = builder
                .test_driver(BddTuiApp::new(ScreenMode::ThemeView), 80, 24)
                .expect("create driver");
            driver.render(80, 24).expect("render theme view");
            assert_eq!(driver.app().theme, ThemeMode::Dark);
            world.driver = Some(driver);
            world.plugin_log = Some(log);
        }
        "the user activates the theme toggle button" => {
            let driver = world.driver_mut();
            driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("focus toggle");
            driver
                .send_key(KeyCode::Enter, KeyModifiers::NONE)
                .expect("activate toggle");
        }
        "`theme_mode` toggles between Dark and Light and `SystemEvent::ThemeChanged` is emitted to registered plugins" =>
        {
            assert_eq!(world.driver().app().theme, ThemeMode::Light);
            assert!(world.driver().buffer_text().contains("Theme: light"));
            // Toggle back to Dark as well.
            world
                .driver_mut()
                .send_key(KeyCode::Enter, KeyModifiers::NONE)
                .expect("toggle back to Dark");
            assert_eq!(world.driver().app().theme, ThemeMode::Dark);
            let log = world
                .plugin_log
                .as_ref()
                .expect("plugin log")
                .lock()
                .expect("log mutex")
                .clone();
            assert!(
                log.contains(&"theme:light".to_string())
                    && log.contains(&"theme:dark".to_string()),
                "expected ThemeChanged events in plugin log: {log:?}"
            );
        }
        "a screen composed of `<TuiBox>`, `<TuiList>`, `<TuiGauge>`, `<TuiSparkline>`, and `<TuiStatusBar>`" =>
        {
            world.driver = Some(TuiTestDriver::new(BddTuiApp::new(ScreenMode::TuiPrimitives)));
        }
        "rendered in `TuiTestDriver`" => {
            world
                .driver_mut()
                .render(80, 24)
                .expect("render TUI primitives");
        }
        "the buffer displays the titled border box, selectable list items with highlight symbol, labeled gauge ratio, sparkline blocks, and three-column status bar" =>
        {
            let buf = world.driver().buffer_text();
            assert!(buf.contains("Cluster Panel"), "missing TuiBox title:\n{buf}");
            assert!(buf.contains('╭') || buf.contains('┌'), "missing border:\n{buf}");
            assert!(
                buf.contains("> api") && buf.contains("worker") && buf.contains("cron"),
                "missing TuiList items or highlight symbol:\n{buf}"
            );
            assert!(buf.contains("CPU 75%"), "missing TuiGauge label:\n{buf}");
            assert!(buf.contains("Traffic"), "missing TuiSparkline title:\n{buf}");
            assert!(
                buf.chars().any(|c| ('▁'..='█').contains(&c)),
                "missing sparkline blocks:\n{buf}"
            );
            assert!(
                buf.contains("NORMAL") && buf.contains("cluster-1") && buf.contains("q: quit"),
                "missing 3-column TuiStatusBar:\n{buf}"
            );
        }
        "pressing `Down` on the focused `TuiList` advances the selection" => {
            let driver = world.driver_mut();
            driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("focus TuiList");
            assert_eq!(driver.app().selected_service, "api");
            driver
                .send_key(KeyCode::Down, KeyModifiers::NONE)
                .expect("Down");
            assert_eq!(driver.app().selected_service, "worker");
            assert!(driver.buffer_text().contains("> worker"));
        }
        "a `RawModeGuard` entering raw mode, alternate screen, mouse capture, and hidden cursor" =>
        {
            world.guard_prepared = true;
        }
        "the guard drops normally or unwinds during a panic" => {
            assert!(world.guard_prepared);
            // Normal drop
            {
                let ops = RecordingTerminalOps {
                    log: Arc::clone(&world.normal_guard_log),
                };
                let mut guard = RawModeGuard::enter(ops, true).expect("enter guard");
                guard.restore().expect("first restore");
                guard.restore().expect("second restore is idempotent");
            }
            // Panic unwind drop
            let panic_log = Arc::clone(&world.panic_guard_log);
            let res = catch_unwind(AssertUnwindSafe(move || {
                let ops = RecordingTerminalOps { log: panic_log };
                let _guard = RawModeGuard::enter(ops, true).expect("enter guard");
                panic!("simulated panic");
            }));
            assert!(res.is_err());
        }
        "cursor visibility, mouse capture, alternate screen, and raw mode are restored in exact reverse order exactly once" =>
        {
            let expected = vec![
                "enter_raw",
                "enter_alt",
                "enable_mouse",
                "hide_cursor",
                "show_cursor",
                "disable_mouse",
                "leave_alt",
                "leave_raw",
            ];
            assert_eq!(
                *world.normal_guard_log.lock().expect("normal log"),
                expected
            );
            assert_eq!(*world.panic_guard_log.lock().expect("panic log"), expected);
        }
        "a `TuiAppBuilder` with a `DrakiPlugin`, `TuiEventListener`, and `AppHandle`" => {
            let plugin_log = Arc::new(Mutex::new(Vec::new()));
            let tui_events = Arc::new(Mutex::new(Vec::new()));
            let builder = TuiAppBuilder::default()
                .app_id("dev.draki.tui.plugin.bdd")
                .plugin(RecordingPlugin {
                    log: Arc::clone(&plugin_log),
                })
                .expect("register plugin")
                .add_tui_listener(Arc::new(RecordingTuiListener(Arc::clone(&tui_events))));
            let handle = builder.handle();
            let mut driver = builder
                .test_driver(BddTuiApp::new(ScreenMode::PluginIntegration), 80, 24)
                .expect("create driver");
            driver.render(80, 24).expect("initial render");
            world.driver = Some(driver);
            world.app_handle = Some(handle);
            world.plugin_log = Some(plugin_log);
            world.tui_events = Some(tui_events);
        }
        "a host `AppCommand` or `pluginEffect` is dispatched through `TuiTestDriver`" => {
            let handle = world.app_handle.as_ref().expect("AppHandle");
            handle.navigate("/items/77").expect("host navigate");
            let driver = world.driver_mut();
            driver.pump().expect("pump host command");
            assert_eq!(driver.app().router.pathname(), "/items/77");

            // Focus and activate Ping Plugin button to trigger TuiEffect::PluginEffect + reply callback.
            driver
                .send_key(KeyCode::Tab, KeyModifiers::NONE)
                .expect("focus ping button");
            driver
                .send_key(KeyCode::Enter, KeyModifiers::NONE)
                .expect("trigger pluginEffect");
            driver.pump().expect("pump plugin reply");
        }
        "lifecycle boot/event/shutdown hooks and plugin result callbacks execute cleanly without deadlocks" =>
        {
            assert_eq!(world.driver().app().plugin_reply, "pong-ok");
            assert!(
                world
                    .tui_events
                    .as_ref()
                    .expect("tui_events")
                    .lock()
                    .expect("tui_events mutex")
                    .iter()
                    .any(|e| matches!(e, TuiEvent::HostCommand(AppCommand::Navigate(_))))
            );

            // Drop driver + handle to trigger AppLifecycle RAII shutdown cleanly.
            let _ = world.driver.take();
            let _ = world.app_handle.take();

            let log = world
                .plugin_log
                .as_ref()
                .expect("plugin log")
                .lock()
                .expect("log mutex")
                .clone();
            assert_eq!(
                log,
                vec![
                    "boot:dev.draki.tui.plugin.bdd",
                    "route:/items/77",
                    "plugin:hello",
                    "shutdown",
                ]
            );
        }
        other => panic!("Unmatched Rust BDD step on line {}: {:?}", step.line, other),
    }
}

#[test]
fn bdd_tui_engine_rust_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/features/14_tui_engine.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<TuiWorld>(&feature, "rust", execute_step);
    assert_eq!(
        executed, 9,
        "expected all 9 @rust scenarios in 14_tui_engine.feature"
    );
}
