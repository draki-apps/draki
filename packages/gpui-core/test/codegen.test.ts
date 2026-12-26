import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  Container,
  Divider,
  For,
  Grid,
  Input,
  Link,
  Markdown,
  Modal,
  MouseArea,
  PaneGrid,
  Progress,
  Radio,
  Row,
  ScrollArea,
  Select,
  Show,
  Slider,
  Spacer,
  Stack,
  StaticEvalError,
  Svg,
  Switch,
  Table,
  Text,
  TextEditor,
  Tooltip,
  batch,
  createContractAction,
  createContractModelProxy,
  dialog,
  notify,
  opener,
  pluginEffect,
  runWithEvalContext,
  screenshot,
  useMarkdown,
  useParams,
  useRoute,
  useTextEditor,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  type AppIrTree,
  type RustContractSpec,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { generateGpuiAppRs, gpui, gpuiTarget } from "../src/index.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
    return;
  }
  assert.equal(
    res.status,
    0,
    `Generated Rust failed rustfmt syntax check:\n${res.stderr}`,
  );
}

describe("@draki/gpui-core GPUI 0.3 codegen", () => {
  test("generates compiling GPUI 0.3 router, pure-TSX useUiState, batch(), theme, Link, Show, For, and data-* styles", () => {
    const homeEval = runWithEvalContext({}, (ctx) => {
      const [count, setCount] = useUiState(0, "count");
      const [query, setQuery] = useUiState("", "query");
      const [items, setItems] = useUiState(["alpha.md", "beta.md"], "items");
      const [showModal, setShowModal] = useUiState(false, "showModal");
      const theme = useTheme();
      const route = useRoute();
      useWindowTitle("Draki GPUI — ", count);

      const filtered = items.filter((item) => item.containsCi(query));

      const raw = jsxs(Stack, {
        class: "w-full h-full",
        children: [
          jsx(Container, {
            class: "w-full h-full p-6 bg-white dark:bg-zinc-950",
            children: jsxs(Column, {
              class: "w-full h-full gap-4",
              children: [
              jsxs(Row, {
                class: "w-full items-center gap-2",
                children: [
                  jsx(Text, {
                    class: "text-xl font-bold text-zinc-900 dark:text-zinc-50",
                    children: ["Notes (", filtered.len(), ")"],
                  }),
                  jsx(Spacer, {}),
                  jsx(Button, {
                    onClick: batch(setCount.inc(1), setItems.push(query), setQuery.clear),
                    class:
                      "px-4 py-2 rounded-lg bg-blue-600 hover:bg-blue-500 active:bg-blue-700 text-white",
                    children: "Add Note",
                  }),
                  jsx(Button, {
                    onClick: theme.toggle,
                    "data-dark": theme.isDark,
                    class:
                      "px-3 py-2 rounded-lg bg-zinc-100 text-zinc-900 dark:bg-zinc-800 dark:text-zinc-100",
                    children: theme.current,
                  }),
                  jsx(Link, {
                    href: "/settings",
                    "data-active": route.is("/settings"),
                    class:
                      "px-3 py-2 rounded-lg text-zinc-600 data-[active]:bg-zinc-900 data-[active]:text-white",
                    children: "Settings",
                  }),
                ],
              }),
              jsx(Input, {
                id: "note-search",
                value: query,
                onChange: setQuery,
                placeholder: "Search notes...",
                class: "w-full px-3 py-2 rounded-lg border border-zinc-200 dark:border-zinc-800",
              }),
              jsx(Divider, {}),
              jsx(ScrollArea, {
                class: "w-full h-full",
                children: jsx(Show, {
                  when: filtered.len().gt(0),
                  fallback: jsx(Text, {
                    class: "text-sm text-zinc-500",
                    children: "No matching notes",
                  }),
                  children: jsx(For, {
                    each: filtered,
                    children: (item, idx) =>
                      jsxs(Row, {
                        class: "w-full p-2 items-center gap-2",
                        children: [
                          jsx(Text, { children: [idx, ": ", item] }),
                          jsx(Spacer, {}),
                          jsx(Button, {
                            onClick: setItems.removeAt(idx),
                            class: "px-2 py-1 text-xs bg-red-600 text-white rounded",
                            children: "Remove",
                          }),
                        ],
                      }),
                  }),
                }),
              }),
            ],
          }),
          }),
          jsx(Modal, {
            open: showModal,
            onClose: setShowModal(false),
            children: jsx(Text, { children: "Modal Body" }),
          }),
        ],
      });

      const root = validateAndLowerNode(raw);
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        window_title: ctx.localStates.windowTitle,
        root,
      };
    });

    const settingsEval = runWithEvalContext({}, (ctx) => {
      const editor = useTextEditor("# Draft", "editor");
      const preview = useMarkdown("# Draft", "preview");
      const [dirty] = useUiState(false, "dirty");
      const [enabled, setEnabled] = useUiState(true, "enabled");
      const [fontSize, setFontSize] = useUiState(15, "fontSize");
      const [themeName, setThemeName] = useUiState("Paper", "themeName");

      const raw = jsxs(Column, {
        class: "w-full h-full p-4 gap-3",
        children: [
          jsx(Switch, { label: "Auto-save", checked: enabled, onToggle: setEnabled }),
          jsx(Slider, { min: 12, max: 24, value: fontSize, onChange: setFontSize }),
          jsx(Progress, { min: 12, max: 24, value: fontSize }),
          jsx(Select, { options: ["Paper", "Obsidian"], value: themeName, onChange: setThemeName }),
          jsx(Radio, { label: "Paper", value: "Paper", selected: themeName, onSelect: setThemeName }),
          jsx(Tooltip, {
            content: "Editor canvas",
            children: jsx(MouseArea, {
              cursor: "pointer",
              onClick: setEnabled.toggle,
              children: jsx(Svg, {
                content: `<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/></svg>`,
                width: 16,
                height: 16,
              }),
            }),
          }),
          jsx(Grid, {
            columns: 2,
            spacing: 12,
            children: [
              jsx(TextEditor, { content: editor, syncPreview: preview, dirtyFlag: dirty }),
              jsx(Markdown, { items: preview }),
            ],
          }),
          jsx(PaneGrid, {
            axis: "vertical",
            panes: [
              { title: "Left", content: jsx(Container, { children: jsx(Text, { children: "A" }) }) },
              { title: "Right", content: jsx(Container, { children: jsx(Text, { children: "B" }) }) },
            ],
          }),
          jsx(Table, {
            rows: ["Row 1", "Row 2"],
            columns: [
              {
                header: "Name",
                render: (row) => jsx(Text, { children: row }),
              },
            ],
          }),
        ],
      });

      const root = validateAndLowerNode(raw);
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/settings/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const tree: AppIrTree = {
      appDir: "/tmp/draki-gpui-test/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/draki-gpui-test/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: homeEval,
        },
        {
          segments: [{ kind: "static", name: "settings" }],
          tsxPath: "/tmp/draki-gpui-test/app/settings/page.tsx",
          variantName: "Settings",
          moduleName: "page_settings",
          appMsgVariant: "PageSettings",
          viewFnName: "view_page_settings",
          params: [],
          layoutIndices: [],
          ir: settingsEval,
        },
      ],
    };

    const rawCode = generateGpuiAppRs(tree, "/tmp/draki-gpui-test/src/generated", {
      defaultTheme: "dark",
    });
    assertValidRustSyntax(rawCode);

    // Core GPUI 0.3 + gpui-component 1.1 structure checks
    assert.ok(rawCode.includes("impl gpui::Render for App"));
    assert.ok(rawCode.includes("pub struct AppState"));
    assert.ok(rawCode.includes("draki_gpui_core::run_app(config, App::new)"));
    assert.ok(rawCode.includes("draki_gpui_core::apply_theme"));
    assert.ok(rawCode.includes("draki_gpui_core::TextBuffer"));
    assert.ok(rawCode.includes("draki_gpui_core::render_markdown"));
    assert.ok(rawCode.includes("gpui_component::input::Input::new"));
    assert.ok(rawCode.includes("gpui_component::input::Textarea::new"));
    assert.ok(rawCode.includes("gpui_component::switch::Switch::new"));
    assert.ok(rawCode.includes("gpui_component::progress::Progress::new"));
    assert.ok(rawCode.includes("gpui_component::separator::Separator::horizontal()"));
    assert.ok(rawCode.includes("gpui_component::h_resizable("));
    assert.ok(rawCode.includes("gpui::svg().data("));

    // Semantic verification of widgets, routing, batch actions, and draki_ops
    assert.ok(rawCode.includes("draki_ops::filter("));
    assert.ok(rawCode.includes("self.count += 1;"));
    assert.ok(rawCode.includes("self.query.clear();"));
    assert.ok(rawCode.includes('RouterMessage::Push(Location::parse("/settings"))'));
    assert.ok(rawCode.includes('router.pathname() == "/settings"'));
    assert.ok(rawCode.includes('"No matching notes"'));
    assert.ok(rawCode.includes("self.items.remove(v)"));
    assert.ok(rawCode.includes("absolute().inset_0()"));
    assert.ok(rawCode.includes('"Modal Body"'));
    assert.ok(rawCode.includes("gpui_component::tooltip::Tooltip::new("));
    assert.ok(rawCode.includes(".grid().grid_cols(2u16)"));
    assert.ok(rawCode.includes("self.preview = self.editor.text().to_string();"));
    assert.ok(rawCode.includes("self.dirty = true;"));
    assert.ok(rawCode.includes("theme_mode.is_dark()"));
    assert.ok(rawCode.includes("Route::Home"));
    assert.ok(rawCode.includes("Route::Settings"));
    assert.ok(rawCode.includes('format!("Draki GPUI — {}", state.count)'));
  });

  test("emits Rust contract #[draki_model] + #[draki_enum] + combined State { data, ui } cleanly", () => {
    const contract: RustContractSpec = {
      rsPath: "/tmp/draki-gpui-test/app/page.rs",
      genTsPath: "/tmp/draki-gpui-test/app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [
        {
          name: "ViewMode",
          variants: [
            { name: "Write", value: "write" },
            { name: "Split", value: "split" },
            { name: "Preview", value: "preview" },
          ],
        },
      ],
      fields: [
        { name: "mode", rustType: "ViewMode", tsType: "string", autoSet: true, autoToggle: false, enumName: "ViewMode" },
        { name: "sidebar_open", rustType: "bool", tsType: "boolean", autoSet: false, autoToggle: true },
        { name: "body", rustType: "String", tsType: "string", autoSet: true, autoToggle: false },
      ],
      methods: [
        { name: "load_workspace", kind: "action", params: [], onMount: true },
        { name: "word_count", kind: "getter", params: [], returnRustType: "usize", returnTsType: "number" },
      ],
    };

    const pageIr = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<{
        mode: string;
        sidebar_open: boolean;
        body: string;
        word_count(): number;
      }>({ getters: { word_count: {} } });
      const setMode = createContractAction<[string]>("SetMode", { enumType: "ViewMode" });
      const toggleSidebar = createContractAction("ToggleSidebarOpen");
      const [searchOpen, setSearchOpen] = useUiState(false, "searchOpen");

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full h-full gap-2",
          children: [
            jsxs(Row, {
              class: "gap-2",
              children: [
                jsx(Button, {
                  onClick: setMode("split"),
                  "data-mode": model.mode,
                  class: "px-3 py-1 rounded data-[mode=split]:bg-blue-600 data-[mode=split]:text-white",
                  children: "Split",
                }),
                jsx(Button, {
                  onClick: batch(toggleSidebar, setSearchOpen.toggle),
                  children: "Toggle",
                }),
              ],
            }),
            jsx(Show, {
              when: searchOpen,
              children: jsx(Text, { children: ["Words: ", model.word_count()] }),
            }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const target = gpui({ outDir: "./src/generated", defaultTheme: "light", format: false });
    assert.equal(target.name, "gpui");
    assert.equal(gpuiTarget, gpui);

    const files = target.emitAppRouter(
      {
        appDir: "/tmp/draki-gpui-test/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-test/app/page.tsx",
            rsPath: contract.rsPath,
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            contract,
            ir: pageIr,
          },
        ],
      },
      { projectDir: "/tmp/draki-gpui-test" },
    );

    assert.equal(files.length, 1);
    const code = String(files[0]!.content);
    assert.ok(code.includes("impl AsRef<str> for page_home::ViewMode"));
    assert.ok(code.includes("pub mod page_home_msg"));
    assert.ok(code.includes("pub mod page_home_ui"));
    assert.ok(code.includes("pub mod page_home_combined"));
    assert.ok(code.includes("pub data: super::page_home::State"));
    assert.ok(code.includes("pub ui: super::page_home_ui::UiState"));
    assert.ok(code.includes("Message::Batch(vec!["));
    assert.ok(code.includes("page_home::ViewMode::Split"));
    assert.ok(code.includes("pub fn on_mount(&mut self)"));
    assert.ok(code.includes("ThemePreference::Light"));
  });

  test("emits layouts with {children} and parallel slots plus dynamic [slug] route params", () => {
    const layoutRoot = validateAndLowerNode(
      jsxs(Row, {
        class: "w-full h-full",
        children: [
          jsx(Container, {
            class: "w-64 h-full",
            children: {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "sidebar" },
              rawChildren: [],
            },
          }),
          jsx(Container, {
            class: "w-full h-full",
            children: {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "children" },
              rawChildren: [],
            },
          }),
        ],
      }),
      { allowSlot: true, expectedSlots: ["children", "sidebar"] },
    );

    const docRoot = runWithEvalContext({ allowedParams: ["slug"] }, () => {
      const params = useParams<{ slug: string }>();
      return validateAndLowerNode(
        jsx(Column, {
          class: "p-6 gap-2",
          children: jsx(Text, { children: ["Document: ", params.slug] }),
        }),
      );
    });

    const slotFallbackRoot = validateAndLowerNode(
      jsx(Text, { children: "Default sidebar" }),
    );

    const rawCode = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-slots/app",
        layouts: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-slots/app/layout.tsx",
            moduleName: "layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            viewFnName: "view_layout_root",
            params: [],
            slotNames: ["sidebar"],
            parallelSlotIndices: [0],
            ir: {
              version: 1,
              kind: "layout",
              source: "app/layout.tsx",
              root: layoutRoot,
            },
          },
        ],
        parallelSlots: [
          {
            name: "sidebar",
            layoutIndex: 0,
            baseSegments: [],
            pascalId: "RootSidebar",
            fieldName: "root_sidebar",
            pages: [],
            fallback: {
              tsxPath: "/tmp/draki-gpui-slots/app/@sidebar/default.tsx",
              moduleName: "slot_root_sidebar_default",
              appMsgVariant: "SlotRootSidebarDefault",
              viewFnName: "view_slot_root_sidebar_default",
              ir: {
                version: 1,
                kind: "page",
                source: "app/@sidebar/default.tsx",
                root: slotFallbackRoot,
              },
            },
          },
        ],
        pages: [
          {
            segments: [
              { kind: "static", name: "docs" },
              { kind: "dynamic", name: "slug" },
            ],
            tsxPath: "/tmp/draki-gpui-slots/app/docs/[slug]/page.tsx",
            variantName: "DocsSlug",
            moduleName: "page_docs_slug",
            appMsgVariant: "PageDocsSlug",
            viewFnName: "view_page_docs_slug",
            params: ["slug"],
            layoutIndices: [0],
            ir: {
              version: 1,
              kind: "page",
              source: "app/docs/[slug]/page.tsx",
              root: docRoot,
            },
          },
        ],
      },
      "/tmp/draki-gpui-slots/src/generated",
      { defaultTheme: "system" },
    );
    assertValidRustSyntax(rawCode);

    assert.ok(rawCode.includes("pub struct DocsSlugParams<'a>"));
    assert.ok(rawCode.includes("Route::DocsSlug { slug }"));
    assert.ok(rawCode.includes('format!("Document: {}", params.slug)'));
    assert.ok(rawCode.includes("ThemePreference::System"));
    assert.ok(rawCode.includes("pub enum RootSidebarSlotState"));
    assert.ok(rawCode.includes("fn view_layout_root("));
    assert.ok(rawCode.includes("sidebar: gpui::AnyElement"));
    // Verify page + parallel slot elements are bound sequentially before view_layout_root
    // so Rust never borrows &mut inputs/window/cx simultaneously across nested arguments.
    assert.ok(rawCode.includes("let __el = view_page_docs_slug("));
    assert.ok(rawCode.includes("let __slot_0 = render_slot_root_sidebar("));
    assert.ok(
      rawCode.includes(
        "view_layout_root(router, theme_ctx, inputs, window, cx, __el, __slot_0)",
      ),
    );
  });

  test("rejects invalid route links and missing Rust contract metadata with StaticEvalError", () => {
    const brokenLinkRoot = validateAndLowerNode(
      jsx(Link, { href: "/does-not-exist", children: "Broken" }),
    );
    assert.throws(
      () =>
        generateGpuiAppRs(
          {
            appDir: "/tmp/err/app",
            layouts: [],
            parallelSlots: [],
            pages: [
              {
                segments: [],
                tsxPath: "/tmp/err/app/page.tsx",
                variantName: "Home",
                moduleName: "page_home",
                appMsgVariant: "PageHome",
                viewFnName: "view_page_home",
                params: [],
                layoutIndices: [],
                ir: {
                  version: 1,
                  kind: "page",
                  source: "app/page.tsx",
                  root: brokenLinkRoot,
                },
              },
            ],
          },
          "/tmp/err/src/generated",
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "Link" &&
        /does not match any route/.test(err.message),
    );

    const plainRoot = validateAndLowerNode(jsx(Text, { children: "Hi" }));
    assert.throws(
      () =>
        generateGpuiAppRs(
          {
            appDir: "/tmp/err/app",
            layouts: [],
            parallelSlots: [],
            pages: [
              {
                segments: [],
                tsxPath: "/tmp/err/app/page.tsx",
                rsPath: "/tmp/err/app/page.rs",
                variantName: "Home",
                moduleName: "page_home",
                appMsgVariant: "PageHome",
                viewFnName: "view_page_home",
                params: [],
                layoutIndices: [],
                ir: {
                  version: 1,
                  kind: "page",
                  source: "app/page.tsx",
                  root: plainRoot,
                },
              },
            ],
          },
          "/tmp/err/src/generated",
        ),
      (err) => err instanceof StaticEvalError && /#\[draki_model\]/.test(err.message),
    );
  });

  test("emits GPUI App::builder(), AppBuilder, AppMessage::HostCommand, and declarative plugin_effect handling", () => {
    const effectsPage = runWithEvalContext({}, (ctx) => {
      const [filePath, setFilePath] = useUiState("", "filePath");
      const [shotPath, setShotPath] = useUiState("", "shotPath");
      const [customOut, setCustomOut] = useUiState("", "customOut");

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full h-full gap-2",
          children: [
            jsx(Button, { onClick: opener.openUrl("https://draki.dev"), children: "Docs" }),
            jsx(Button, { onClick: opener.openPath(filePath), children: "Reveal" }),
            jsx(Button, { onClick: notify("Saved", "Synced to disk"), children: "Notify" }),
            jsx(Button, { onClick: dialog.openFile(setFilePath), children: "Open" }),
            jsx(Button, { onClick: screenshot.capturePrimary(setShotPath), children: "Capture" }),
            jsx(Button, {
              onClick: pluginEffect("custom", "ping", [123, true], setCustomOut),
              children: "Ping",
            }),
            jsx(Text, { children: [filePath, shotPath, customOut] }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const rawCode = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-effects/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-effects/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: effectsPage,
          },
        ],
      },
      "/tmp/draki-gpui-effects/src/generated",
    );
    assertValidRustSyntax(rawCode);
    const code = rawCode;

    // GPUI AppBuilder fluent API & lifecycle wiring
    assert.ok(code.includes("pub struct AppBuilder"));
    assert.ok(code.includes("pub fn builder() -> AppBuilder"));
    assert.ok(code.includes("pub fn window_size(mut self, width: f32, height: f32) -> Self"));
    assert.ok(
      code.includes("pub fn plugin<P: DrakiPlugin>(self, plugin: P) -> Result<Self, PluginError>"),
    );
    assert.ok(code.includes("pub fn on_boot<F>(self, hook: F) -> Self"));
    assert.ok(code.includes("pub fn on_window_ready<F>(self, hook: F) -> Self"));
    assert.ok(code.includes("pub fn on_event<F>(self, hook: F) -> Self"));
    assert.ok(code.includes("pub fn on_shutdown<F>(self, hook: F) -> Self"));
    assert.ok(code.includes("pub fn handle(&self) -> AppHandle"));
    assert.ok(code.includes("draki_gpui_core::run_app_with_shared_lifecycle("));
    assert.ok(code.includes("HostCommand(AppCommand)"));
    assert.ok(code.includes("pub fn handle_host_command("));
    assert.ok(code.includes("SystemEvent::RouteChanged"));
    assert.ok(code.includes("SystemEvent::ThemeChanged"));
    // Backwards-compatible entry points preserved
    assert.ok(code.includes("draki_gpui_core::run_app(config, App::new)"));
    assert.ok(code.includes("pub fn new() -> (Self, GpuiEffect<AppMessage>)"));

    // Declarative plugin_effect emission
    assert.ok(code.includes("GpuiEffect::PluginEffect {"));
    assert.match(code, /draki_gpui_core::PluginEvent::new\(\s*"opener",\s*"open_url"/);
    assert.ok(code.includes("PluginResultFilePath(Option<String>)"));
    assert.ok(code.includes("PluginResultShotPath(Option<String>)"));
    assert.ok(code.includes("PluginResultCustomOut(Option<String>)"));
    assert.ok(code.includes("self.notify_lifecycle_event(&SystemEvent::Plugin(event))"));

    // Stateless page with plugin_effect still emits valid Rust auto-state module
    const statelessRaw = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-stateless/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-stateless/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: {
              version: 1,
              kind: "page",
              source: "app/page.tsx",
              root: validateAndLowerNode(
                jsx(Button, { onClick: opener.openUrl("https://draki.dev"), children: "Open" }),
              ),
            },
          },
        ],
      },
      "/tmp/draki-gpui-stateless/src/generated",
    );
    assertValidRustSyntax(statelessRaw);
    assert.match(statelessRaw, /pub struct State \{\s*\}/);
    assert.ok(statelessRaw.includes("PluginOpenerOpenUrl"));
  });
});
