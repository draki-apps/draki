export interface EngineSpec {
  id: 'gpui' | 'iced';
  name: string;
  badge: string;
  npmPackage: string;
  companionCrate: string;
  summary: string;
  runtimeHighlight: string;
  targets: string[];
  bundles: string[];
  wasmSupport: boolean;
  rawWindowHandle: boolean;
  cfgFlag: string;
  emittedRust: string;
}

export interface EngineeringHighlight {
  eyebrow: string;
  metric: string;
  metricNote: string;
  title: string;
  summary: string;
  tags: string[];
  docPath: string;
  docLabel: string;
}

export const ENGINEERING_HIGHLIGHTS: EngineeringHighlight[] = [
  {
    eyebrow: '120HZ NATIVE & ACTIVE DEVTOOLS',
    metric: '< 31 µs',
    metricNote: 'per frame @ 800 nodes · 0 steady-state allocs',
    title: 'Zero-Allocation Frame Tracking & Secret Redaction',
    summary:
      'Active DevTools tracks 800 live nodes in under 31 µs/frame with 0 steady-state heap allocations, drops Iced to 0 Hz polling when idle, and redacts <Input secure> secrets across RPC snapshots and session recorders.',
    tags: ['0 allocs/frame', 'Iced 0 Hz idle', '<Input secure> redaction'],
    docPath: '/docs/develop/debugging-and-devtools/',
    docLabel: 'DevTools Architecture →',
  },
  {
    eyebrow: 'GPUI 0.3 WASM OPTIMIZATION',
    metric: '-49.3%',
    metricNote: 'raw (-31.6% gzip) · 77.4 MB → 39.2 MB',
    title: 'Compact Single-Threaded WebGPU / WebGL2 Bundles',
    summary:
      'Dedicated wasm-release LTO/opt-level="z" builds paired with wasm-opt -Oz shrink all 3 interactive GPUI browser demos from 77.4 MB to 39.2 MB while running on static hosts with zero COOP/COEP headers.',
    tags: ['wasm-release + -Oz', '39.2 MB (3 demos)', 'Zero COOP/COEP'],
    docPath: '/docs/distribute/wasm-deployment/',
    docLabel: 'WASM Deployment →',
  },
  {
    eyebrow: 'FIRST-CLASS EXTERNAL I18N',
    metric: 'locales/*',
    metricNote: 'JSON · YAML · TOML · compile-time parity',
    title: 'Type-Safe External Catalogs, BCP-47/POSIX & RTL',
    summary:
      'Load standalone locales/ catalogs via defineI18n and include_locales!, validate cross-locale key and ICU placeholder parity at compile time, negotiate BCP-47/POSIX tags, and bind reactive RTL auto-direction.',
    tags: ['defineI18n & include_locales!', 'BCP-47 / POSIX', 'RTL auto-dir'],
    docPath: '/docs/develop/shortcuts-and-a11y/',
    docLabel: 'i18n Guide →',
  },
  {
    eyebrow: 'UPDATER 0.8.1 · VIRTUAL · PLUGINS',
    metric: '120 Hz',
    metricNote: 'gpui::uniform_list + FastCDC delta updates',
    title: 'Streaming Native Installer & Hardened 3-OS Runtime',
    summary:
      'updater-plus 0.8.1 FastCDC delta reconstruction streams into symlink-hardened NativeUpdateInstaller, VirtualList dispatches to O(visible) gpui::uniform_list, and all 19 plugins run behind poison-safe locks, panic isolation, and ClosePolicy.',
    tags: ['NativeUpdateInstaller', 'gpui::uniform_list', 'Poison-safe & ClosePolicy'],
    docPath: '/docs/distribute/desktop-bundles/',
    docLabel: 'Updater & Runtime →',
  },
];

export const ENGINE_SPECS: EngineSpec[] = [
  {
    id: 'gpui',
    name: 'GPUI 0.3',
    badge: 'Desktop + WebGPU/WebGL2',
    npmPackage: '@draki/gpui-core',
    companionCrate: 'draki-gpui-core',
    summary:
      'GPU-accelerated retained/immediate hybrid engine powered by Zed GPUI 0.3 and gpui-component 1.1. Compiles to native Metal/Vulkan/DX11 desktop apps with 120Hz gpui::uniform_list fast-path virtualization and size-optimized (-49.3% raw / -31.6% gzip) browser WebAssembly.',
    runtimeHighlight: '120Hz gpui::uniform_list · < 31 µs DevTools',
    targets: ['macOS', 'Linux', 'Windows', 'WASM'],
    bundles: ['app', 'app.tar.gz', 'dmg', 'deb', 'rpm', 'appimage', 'zip', 'nsis', 'msi', 'wasm'],
    wasmSupport: true,
    rawWindowHandle: true,
    cfgFlag: '#[cfg(engine = "gpui")]',
    emittedRust: `let __draki_c0 = draki_ops::filter_ref(&self.data.items, |it| {
    draki_ops::str_contains_ci(it, self.ui.query.trim())
});
gpui::div()
  .flex().flex_col().gap(gpui::px(12.0))
  .bg(draki_gpui_core::rgb_u8(20, 22, 29))
  .child(format!("{} matches", draki_ops::len(&__draki_c0)))`,
  },
  {
    id: 'iced',
    name: 'Iced 0.14',
    badge: 'Elm Architecture Native',
    npmPackage: '@draki/iced-core',
    companionCrate: 'draki-iced-core',
    summary:
      'Pure-Rust Elm-inspired GUI runtime with wgpu & tiny-skia rendering, 0 Hz idle subscription polling when DevTools/recorders are dormant, built-in F12 Comet debugging, time-travel support, and full desktop + WASM packaging.',
    runtimeHighlight: '0 Hz idle polling · < 31 µs DevTools',
    targets: ['macOS', 'Linux', 'Windows', 'WASM'],
    bundles: ['app', 'app.tar.gz', 'dmg', 'deb', 'rpm', 'appimage', 'zip', 'nsis', 'msi', 'wasm'],
    wasmSupport: true,
    rawWindowHandle: true,
    cfgFlag: '#[cfg(engine = "iced")]',
    emittedRust: `let __draki_c0 = draki_ops::filter_ref(&self.data.items, |it| {
    draki_ops::str_contains_ci(it, self.ui.query.trim())
});
iced::widget::column![
  iced::widget::text(format!("{} matches", draki_ops::len(&__draki_c0))),
  iced::widget::button("+").on_press(Message::Data(page_msg::Message::Increment)),
].spacing(12)`,
  },
];

export const PLUGIN_GROUPS = [
  {
    category: 'Window & Desktop',
    items: [
      { name: 'draki-plugin-window', desc: 'Native title, size, visibility, focus & decorations' },
      { name: 'draki-plugin-multi-window', desc: 'Named secondary windows, independent routes & ClosePolicy' },
      { name: 'draki-plugin-tray', desc: 'System tray icons, dynamic menus & KeepRunningOnLastWindow' },
      { name: 'draki-plugin-menu', desc: 'Native OS menubar & context popups' },
      { name: 'draki-plugin-global-hotkey', desc: 'System-wide keyboard shortcuts & conflict policies' },
      { name: 'draki-plugin-single-instance', desc: 'Single-process lock & arg forwarding' },
      { name: 'draki-plugin-autostart', desc: 'Launch at OS login across desktop targets' },
    ],
  },
  {
    category: 'OS I/O & Distribution',
    items: [
      { name: 'draki-plugin-clipboard', desc: 'Cross-platform text clipboard read/write' },
      { name: 'draki-plugin-dialog', desc: 'Native open/save file & message dialogs' },
      { name: 'draki-plugin-opener', desc: 'Safe external URL & file reveal launcher' },
      { name: 'draki-plugin-deep-link', desc: 'Custom URL schemes merged into OS bundles' },
      { name: 'draki-plugin-notification', desc: 'OS desktop & browser notifications' },
      { name: 'draki-plugin-screenshot', desc: 'Desktop xcap & browser canvas capture' },
      { name: 'draki-plugin-secret-store', desc: 'Zeroized OS keychain & credential vault' },
      { name: 'draki-plugin-updater', desc: 'updater-plus 0.8.1 FastCDC delta updates & streaming NativeUpdateInstaller' },
    ],
  },
  {
    category: 'UI & Compile-Time Kits',
    items: [
      { name: '@draki/virtual', desc: '120Hz gpui::uniform_list fast path + auto-measured virtual lists & grids' },
      { name: '@draki/dnd', desc: 'Cross-engine drag-and-drop compiler plugin' },
      { name: '@draki/a11y', desc: 'AccessKit tree, focus traps & WCAG auditor' },
      { name: '@draki/i18n', desc: 'External locales/ (defineI18n, include_locales!), BCP-47/POSIX, RTL & parity validation' },
      { name: '@draki/mdx', desc: 'Compile-time MDX with Shiki & Prose lowering' },
      { name: '@draki/chart', desc: '12 GPU/SVG chart types with interactive legends' },
      { name: '@draki/motion', desc: 'Analytical springs, decay, FLIP & Collapsible' },
    ],
  },
];

export const FAQ_ITEMS = [
  {
    question: 'Does Draki embed V8, QuickJS, or a WebView inside my app?',
    answer:
      'No. TypeScript and JSX execute strictly at compile time inside the partial evaluator. The generated src/generated/mod.rs is 100% pure Rust compiled directly against GPUI 0.3 or Iced 0.14 across native desktop and WebAssembly.',
  },
  {
    question: 'How do the live GPUI demos on this site stay compact and run without COOP/COEP headers?',
    answer:
      'draki-gpui-core targets gpui_platform::single_threaded_web() on wasm32-unknown-unknown (WebGPU with WebGL2 fallback, zero SharedArrayBuffer headers). Building with the wasm-release profile and wasm-opt -Oz shrinks all 3 live demo bundles by 49.3% raw (31.6% gzip), from 77.4 MB down to 39.2 MB total.',
  },
  {
    question: 'What is the runtime cost and security posture of Release DevTools?',
    answer:
      'Dormant Release builds gate DevTools behind a single relaxed atomic load (0 Hz idle polling on Iced) and store component paths outside the binary in a sidecar .draki-codemap.json. Even while actively inspecting 800 live nodes, tracking takes < 31 µs/frame with 0 steady-state heap allocations, while <Input secure> fields automatically redact secrets across DevTools and trace/video recorders.',
  },
  {
    question: 'Can I switch rendering engines without rewriting business logic or OS plugins?',
    answer:
      'Yes. Your #[draki_model] and #[draki_actions] modules stay 100% GUI-free Rust, external locales/ catalogs compile identically via defineI18n and include_locales!, and all 19 official plugins share poison-safe locks, catch_unwind panic isolation, ClosePolicy, and deterministic MockIoHub testing across GPUI and Iced.',
  },
];
