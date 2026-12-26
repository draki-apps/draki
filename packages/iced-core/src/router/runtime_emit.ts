export interface RouterRuntimeEmitParams {
  routeVariants: string[];
  routeMatchBlocks: string[];
  routeToPathArms: string[];
  appMsgVariants: string[];
  devtools?: boolean;
  hasAnyShortcuts?: boolean;
  trackShortcutInputs?: boolean;
}

/**
 * Emits target-agnostic `draki_runtime` re-exports, thin Iced theme conversion glue,
 * the app-specific `Route` enum (`impl DrakiRoute`), and `AppMessage`.
 */
export function emitRouterAndThemeRuntime({
  routeVariants,
  routeMatchBlocks,
  routeToPathArms,
  appMsgVariants,
  devtools = false,
  hasAnyShortcuts = false,
  trackShortcutInputs = false,
}: RouterRuntimeEmitParams): string[] {
  return [
    "#[allow(unused_imports)]",
    "pub use draki_runtime::{",
    "    AnimClock, AppCommand, AppHandle, AppLifecycle, BootContext, DEFAULT_MAX_REDIRECT_HOPS,",
    "    DrakiPlugin, DrakiRoute, DummySystemEventListener, EngineKind, GuardDecision,",
    "    HostWindowConfig, Location, NavigationResult, PRIMARY_WINDOW_LABEL, PluginError, PluginEvent,",
    "    RouteEvent, RouteGuard, Router, RouterMessage, SystemEvent, SystemEventListener,",
    "    TargetPlatform, ThemeContext, ThemeMessage, ThemeMode, ThemePreference, WindowCommand,",
    "    WindowHandleRef, WindowOpenOptions,",
    "};",
    "",
    "#[allow(dead_code)]",
    "fn to_iced_theme(mode: ThemeMode) -> iced::Theme {",
    "    match mode {",
    "        ThemeMode::Light => iced::Theme::Light,",
    "        ThemeMode::Dark => iced::Theme::Dark,",
    "    }",
    "}",
    "",
    "#[derive(Debug, Clone, PartialEq, Eq)]",
    "pub enum Route {",
    ...routeVariants,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl Route {",
    "    pub fn match_pathname(pathname: &str) -> Option<Self> {",
    "        let trimmed = pathname.trim_matches('/');",
    "        let segments: Vec<&str> = if trimmed.is_empty() {",
    "            Vec::new()",
    "        } else {",
    "            trimmed.split('/').collect()",
    "        };",
    ...routeMatchBlocks,
    "        None",
    "    }",
    "",
    "    pub fn to_pathname(&self) -> String {",
    "        match self {",
    ...routeToPathArms,
    "        }",
    "    }",
    "}",
    "",
    "impl DrakiRoute for Route {",
    "    fn match_pathname(pathname: &str) -> Option<Self> {",
    "        Self::match_pathname(pathname)",
    "    }",
    "",
    "    fn to_pathname(&self) -> String {",
    "        Self::to_pathname(self)",
    "    }",
    "}",
    "",
    "#[derive(Debug, Clone)]",
    "#[allow(dead_code)]",
    "pub enum AppMessage {",
    "    Router(RouterMessage),",
    "    Theme(ThemeMessage),",
    "    SystemThemeChanged(iced::theme::Mode),",
    "    Tick(iced::time::Instant),",
    "    HostCommand(AppCommand),",
    "    WindowOpened(iced::window::Id),",
    "    WindowClosed(iced::window::Id),",
    "    WindowFocused(iced::window::Id),",
    "    WindowCloseRequested(iced::window::Id),",
    "    WindowMessage(iced::window::Id, Box<AppMessage>),",
    "    Noop,",
    ...(hasAnyShortcuts
      ? [
          "    ShortcutKey(iced::window::Id, draki_runtime::shortcut::ShortcutKeyEvent),",
          ...(trackShortcutInputs
            ? [
                "    ShortcutFocusResolved(iced::window::Id, draki_runtime::shortcut::ShortcutKeyEvent, bool),",
              ]
            : []),
        ]
      : []),
    ...(devtools
      ? [
          "    DevToolsPoll,",
          "    DevToolsInput(iced::Event),",
          "    DevToolsFrame(iced::window::Screenshot),",
        ]
      : []),
    ...appMsgVariants,
    "}",
  ];
}
