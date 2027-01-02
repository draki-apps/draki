export interface EngineSpec {
  id: 'gpui' | 'iced';
  name: string;
  badge: string;
  npmPackage: string;
  companionCrate: string;
  summary: string;
  targets: string[];
  bundles: string[];
  wasmSupport: boolean;
  rawWindowHandle: boolean;
  cfgFlag: string;
  emittedRust: string;
}

export const ENGINE_SPECS: EngineSpec[] = [
  {
    id: 'gpui',
    name: 'GPUI 0.3',
    badge: 'Desktop + WebGPU/WebGL2',
    npmPackage: '@draki/gpui-core',
    companionCrate: 'draki-gpui-core',
    summary:
      'GPU-accelerated retained/immediate hybrid engine powered by Zed GPUI 0.3 and gpui-component 1.1. Compiles to native Metal/Vulkan/DX11 desktop apps and single-threaded browser WebAssembly.',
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
      'Pure-Rust Elm-inspired GUI runtime with wgpu & tiny-skia rendering, built-in F12 Comet debugging, time-travel support, and full desktop + WASM packaging.',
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
      { name: 'draki-plugin-multi-window', desc: 'Named secondary windows with independent routes' },
      { name: 'draki-plugin-tray', desc: 'System tray icons & dynamic context menus' },
      { name: 'draki-plugin-menu', desc: 'Native OS menubar & context popups' },
      { name: 'draki-plugin-global-hotkey', desc: 'System-wide keyboard shortcuts' },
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
      { name: 'draki-plugin-updater', desc: 'Streaming FastCDC differential updates & signed manifests' },
    ],
  },
  {
    category: 'UI & Compile-Time Kits',
    items: [
      { name: '@draki/virtual', desc: 'TanStack-style virtual lists, grids & masonry' },
      { name: '@draki/dnd', desc: 'Cross-engine drag-and-drop compiler plugin' },
      { name: '@draki/a11y', desc: 'AccessKit tree, focus traps & WCAG auditor' },
      { name: '@draki/i18n', desc: 'External locale files (.json/.yml/.toml) & runtime i18n' },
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
    question: 'How do the live GPUI demos on this site run without COOP/COEP headers?',
    answer:
      'draki-gpui-core compiles against gpui_platform::single_threaded_web() on wasm32-unknown-unknown, using browser WebGPU with an automatic WebGL2 fallback — zero SharedArrayBuffer headers required on GitHub Pages.',
  },
  {
    question: 'Can I inspect production Release builds without shipping source maps inside the binary?',
    answer:
      'Yes. Release binaries embed only a 64-bit buildId and keep DevTools dormant behind a single relaxed atomic load until DRAKI_DEVTOOLS=1 is set. Component locations live in an external .draki-codemap.json sidecar symbolized offline via draki inspect tree --codemap.',
  },
  {
    question: 'Can I switch rendering engines without rewriting my business logic?',
    answer:
      'Yes. Your #[draki_model] and #[draki_actions] modules stay 100% GUI-free Rust, and MockIoHub tests all 19 official plugins deterministically across both GPUI and Iced.',
  },
];
