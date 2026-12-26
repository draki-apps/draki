import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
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
  navigate,
  notify,
  opener,
  pluginEffect,
  runWithEvalContext,
  screenshot,
  setActiveStylePlugin,
  useMarkdown,
  useParams,
  useRoute,
  useShortcut,
  useShortcuts,
  useTextEditor,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  windows,
  type AppIrTree,
  type RustContractSpec,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { registerTailwindStylePlugin } from "@draki/tailwind";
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
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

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
              class: "cursor-pointer",
              onClick: setEnabled.toggle,
              children: jsx(Svg, {
                content: `<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/></svg>`,
                style: { width: 16, height: 16 },
              }),
            }),
          }),
          jsx(Grid, {
            columns: 2,
            style: { gap: 12 },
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
    assertValidRustSyntax(code);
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
    assert.ok(code.includes('AppBuilder::app_name() must be called before handle()'));
    assert.ok(code.includes('AppBuilder::app_id() must be called before handle()'));
    assert.ok(!code.includes("drop(pending);"));
    assert.ok(code.includes("pub fn window_size(mut self, width: f32, height: f32) -> Self"));
    assert.ok(
      code.includes("pub fn plugin<P: DrakiPlugin>(self, plugin: P) -> Result<Self, PluginError>"),
    );
    assert.ok(code.includes("pub fn on_boot<F>(self, hook: F) -> Self"));
    assert.ok(code.includes("pub fn on_window_ready<F>(self, hook: F) -> Self"));
    assert.ok(code.includes("pub fn on_event<F>(self, hook: F) -> Self"));
    assert.ok(code.includes("pub fn on_shutdown<F>(self, hook: F) -> Self"));
    assert.ok(code.includes("pub fn handle(&self) -> AppHandle"));
    assert.ok(code.includes("draki_gpui_core::run_multi_window_app("));
    assert.ok(code.includes("HostCommand(AppCommand)"));
    assert.ok(code.includes("pub fn handle_host_command("));
    assert.ok(code.includes("SystemEvent::RouteChanged"));
    assert.ok(code.includes("SystemEvent::ThemeChanged"));
    assert.ok(code.includes("draki_gpui_core::sync_system_theme(None, cx)"));
    // Backwards-compatible entry points preserved
    assert.ok(code.includes("draki_gpui_core::run_app(config, App::new)"));
    assert.ok(code.includes("pub fn new() -> (Self, GpuiEffect<AppMessage>)"));

    // All 6 declarative plugin_effect emissions & real result correlation (no `let _ = on_result;`)
    assert.ok(code.includes("GpuiEffect::PluginEffect {"));
    assert.ok(!code.includes("let _ = on_result;"));
    assert.ok(code.includes("self.pending_plugin_results.push((event.plugin.clone(), cb));"));
    assert.ok(code.includes("__draki_is_plugin_result_kind(&reply.kind)"));
    assert.ok(code.includes("fn __draki_is_plugin_error_kind(kind: &str) -> bool"));
    assert.ok(code.includes("__draki_is_plugin_error_kind(&reply.kind)"));
    assert.ok(code.includes("__draki_parse_plugin_result_payload(&reply.payload)"));
    assert.match(
      code,
      /draki_gpui_core::PluginEvent::new\(\s*"opener",\s*"open_url",\s*"https:\/\/draki\.dev"\.to_string\(\),?\s*\)/,
    );
    assert.match(
      code,
      /draki_gpui_core::PluginEvent::new\(\s*"opener",\s*"open_path",\s*self\.file_path\.clone\(\),?\s*\)/,
    );
    assert.match(
      code,
      /draki_gpui_core::PluginEvent::new\(\s*"notification",\s*"send",\s*format!\(\s*"\{\{\\"title\\":\{\},\\"body\\":\{\}\}\}",\s*super::__draki_json_string\("Saved"\),\s*super::__draki_json_string\("Synced to disk"\),?\s*\),?\s*\)/,
    );
    assert.match(
      code,
      /draki_gpui_core::PluginEvent::new\(\s*"dialog",\s*"pick_file",\s*"\{\}"\.to_string\(\),?\s*\)/,
    );
    assert.match(
      code,
      /draki_gpui_core::PluginEvent::new\(\s*"screenshot",\s*"capture_primary",\s*String::new\(\),?\s*\)/,
    );
    assert.match(
      code,
      /draki_gpui_core::PluginEvent::new\(\s*"custom",\s*"ping",\s*format!\("\{\}\\n\{\}",\s*"123"\.to_string\(\),\s*"true"\.to_string\(\)\),?\s*\)/,
    );
    assert.ok(code.includes("PluginResultFilePath(Option<String>)"));
    assert.ok(code.includes("PluginResultShotPath(Option<String>)"));
    assert.ok(code.includes("PluginResultCustomOut(Option<String>)"));
    assert.ok(code.includes("self.notify_lifecycle_event(&SystemEvent::Plugin(event))"));

    // Punctuated plugin commands and exhaustive GPUI LocalStateDecl kinds in plugin_effect
    const punctuatedAndExhaustiveRaw = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-punct/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-punct/app/page.tsx",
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
              local_states: [
                { id: "md", kind: "markdown_items", source: "# hi" },
                { id: "qr", kind: "qr_data", payload: "https://draki.dev" },
                { id: "ed", kind: "text_editor", initial: "draft" },
                { id: "tags", kind: "string_list", initial: ["a", "b"] },
                { id: "opts", kind: "combo_box", options: ["x", "y"] },
                { id: "ratio", kind: "pane_grid", axis: "vertical", ratio: 0.5, paneCount: 2 },
                { id: "flag", kind: "bool", initial: true },
                { id: "num", kind: "int", initial: 7 },
                { id: "flt", kind: "float", initial: 1.5 },
              ],
              root: {
                tag: "Column",
                props: {},
                children: [
                  {
                    kind: "node",
                    node: {
                      tag: "Button",
                      props: {
                        on_press: {
                          kind: "local_action",
                          ops: [
                            {
                              op: "plugin_effect",
                              plugin: "fs",
                              command: "file.read",
                              args: [
                                { kind: "state", field: "md" },
                                { kind: "state", field: "qr" },
                                { kind: "state", field: "ed" },
                                { kind: "state", field: "tags" },
                                { kind: "state", field: "opts" },
                                { kind: "state", field: "ratio" },
                                { kind: "state", field: "flag" },
                                { kind: "state", field: "num" },
                                { kind: "state", field: "flt" },
                              ],
                            },
                          ],
                        },
                      },
                      children: [{ kind: "text", value: "Send All" }],
                    },
                  },
                  {
                    kind: "node",
                    node: {
                      tag: "Button",
                      props: {
                        on_press: {
                          kind: "local_action",
                          ops: [
                            {
                              op: "plugin_effect",
                              plugin: "rpc",
                              command: "ns:call",
                              args: [],
                            },
                          ],
                        },
                      },
                      children: [{ kind: "text", value: "Call" }],
                    },
                  },
                ],
              },
            },
          },
        ],
      },
      "/tmp/draki-gpui-punct/src/generated",
    );
    assertValidRustSyntax(punctuatedAndExhaustiveRaw);
    assert.ok(punctuatedAndExhaustiveRaw.includes("PluginFsFileRead"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("PluginRpcNsCall"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.md.clone()"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.qr.clone()"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.ed.text().to_string()"));
    assert.ok(punctuatedAndExhaustiveRaw.includes('self.tags.join(",")'));
    assert.ok(punctuatedAndExhaustiveRaw.includes('self.opts.join(",")'));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.ratio.to_string()"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.flag.to_string()"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.num.to_string()"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.flt.to_string()"));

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

  test("default devtools: false emits RouterMessage::Jump with zero DevTools overhead", () => {
    const pageRoot = validateAndLowerNode(
      jsxs(Column, {
        class: "w-full h-full p-4 gap-2",
        children: [
          jsx(Text, { children: "Clean build" }),
          jsx(Link, { href: "/about", children: "About" }),
        ],
      }),
    );
    const aboutRoot = validateAndLowerNode(jsx(Text, { children: "About" }));

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-clean/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-clean/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: { version: 1, kind: "page", source: "app/page.tsx", root: pageRoot },
          },
          {
            segments: [{ kind: "static", name: "about" }],
            tsxPath: "/tmp/draki-gpui-clean/app/about/page.tsx",
            variantName: "About",
            moduleName: "page_about",
            appMsgVariant: "PageAbout",
            viewFnName: "view_page_about",
            params: [],
            layoutIndices: [],
            ir: { version: 1, kind: "page", source: "app/about/page.tsx", root: aboutRoot },
          },
        ],
      },
      "/tmp/draki-gpui-clean/src/generated",
    );

    assertValidRustSyntax(code);
    assert.ok(
      code.includes("RouterMessage::Jump(index) => self.router.jump_to_checked(index).did_navigate()"),
    );
    assert.ok(!code.includes("DRAKI_DEVTOOLS_MANIFEST_JSON"));
    assert.ok(!code.includes("GpuiDevTools"));
    assert.ok(!code.includes("apply_devtools_style"));
    assert.ok(!code.includes("devtools_hub"));
    assert.ok(!code.includes("start_devtools_poller"));
    assert.ok(!code.includes("wrap_root_with_recorder"));
    assert.ok(!code.includes("sync_recorder"));
  });

  test("devtools: true instruments manifest, GpuiDevTools bridge, command poller, action log, and loop-safe node IDs", () => {
    const layoutRoot = validateAndLowerNode(
      jsxs(Row, {
        class: "w-full h-full",
        children: [
          jsx(Container, {
            class: "w-56",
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

    const homeEval = runWithEvalContext({}, (ctx) => {
      const [items, setItems] = useUiState(["alpha", "beta"], "items");
      const raw = jsx(Container, {
        class: "w-full h-full p-6 bg-white dark:bg-zinc-950",
        children: jsxs(Column, {
          class: "w-full h-full gap-3",
          children: [
            jsx(Text, { class: "text-lg font-bold", children: "DevTools Demo" }),
            jsx(ScrollArea, {
              class: "w-full h-full",
              children: jsx(For, {
                each: items,
                children: (item, idx) =>
                  jsxs(Row, {
                    class: "w-full items-center gap-2",
                    children: [
                      jsx(Text, { children: item }),
                      jsx(Button, {
                        onClick: setItems.removeAt(idx),
                        class: "px-2 py-1 rounded bg-red-600 text-white",
                        children: "Delete",
                      }),
                    ],
                  }),
              }),
            }),
          ],
        }),
      });
      const root = validateAndLowerNode(raw);
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const slotFallbackRoot = validateAndLowerNode(jsx(Text, { children: "Sidebar" }));

    const tree: AppIrTree = {
      appDir: "/tmp/draki-gpui-dt/app",
      layouts: [
        {
          segments: [],
          tsxPath: "/tmp/draki-gpui-dt/app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["sidebar"],
          parallelSlotIndices: [0],
          ir: { version: 1, kind: "layout", source: "app/layout.tsx", root: layoutRoot },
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
            tsxPath: "/tmp/draki-gpui-dt/app/@sidebar/default.tsx",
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
          segments: [],
          tsxPath: "/tmp/draki-gpui-dt/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [0],
          ir: homeEval,
        },
      ],
    };

    const target = gpui({ outDir: "./src/generated", format: false });
    const files = target.emitAppRouter(tree, {
      projectDir: "/tmp/draki-gpui-dt",
      devtools: true,
    });
    assert.equal(files.length, 1);
    const code = String(files[0]!.content);
    assertValidRustSyntax(code);

    // Manifest constant + JSON payload check (raw string auto-bumps # delimiters for hex colors like "#ffffff")
    assert.ok(code.includes("const DRAKI_DEVTOOLS_MANIFEST_JSON: &str = r#"));
    const manifestMatch = code.match(/const DRAKI_DEVTOOLS_MANIFEST_JSON: &str = r(#+)"(.*)"\1;/);
    assert.ok(manifestMatch, "expected raw string manifest JSON");
    const parsedManifest = JSON.parse(manifestMatch[2]!);
    assert.equal(parsedManifest.engine, "gpui");
    assert.equal(parsedManifest.routes.length, 1);
    assert.equal(parsedManifest.routes[0].source, "app/page.tsx");
    assert.deepEqual(parsedManifest.routes[0].layoutIds, ["Root"]);
    assert.ok(parsedManifest.elements.some((el: { id: string }) => el.id === "page:Home#0"));
    assert.ok(parsedManifest.elements.some((el: { id: string }) => el.id === "layout:Root#0"));

    // Runtime bridge, poller, sync, and action recording
    assert.ok(code.includes("devtools: Option<draki_gpui_core::devtools::GpuiDevTools>,"));
    assert.ok(
      code.includes(
        "draki_gpui_core::devtools::GpuiDevTools::new(&last_title, DRAKI_DEVTOOLS_MANIFEST_JSON)",
      ),
    );
    assert.ok(code.includes("fn sync_devtools(&self)"));
    assert.ok(code.includes("fn start_devtools_poller("));
    assert.ok(code.includes("std::time::Duration::from_millis(50)"));
    assert.ok(code.includes("devtools.hub().drain_commands()"));
    assert.ok(code.includes("devtools.sync_recorder(&app.last_title)"));
    assert.ok(code.includes("draki_gpui_core::devtools::map_command(cmd)"));
    assert.ok(
      code.includes(
        "draki_gpui_core::recorder::wrap_root_with_recorder(root_el, std::sync::Arc::clone(devtools.hub()))",
      ),
    );
    assert.ok(code.includes("std::time::Instant::now()"));
    assert.ok(code.includes("devtools.hub().record_action("));
    assert.ok(code.includes("devtools.hub().update_router("));
    assert.ok(code.includes("devtools.hub().update_theme("));
    assert.ok(code.includes("devtools.hub().update_state("));
    assert.ok(
      code.includes("RouterMessage::Jump(index) => self.router.jump_to_checked(index).did_navigate()"),
    );

    // View instrumentation: devtools_hub param, apply_devtools_style, and loop-safe IDs
    assert.ok(
      code.includes("devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub"),
    );
    assert.ok(code.includes("draki_gpui_core::devtools::apply_devtools_style("));
    assert.ok(code.includes('gpui::SharedString::from("page:Home#0")'));
    // Inside <For>, sibling Row and Button IDs include the loop index tuple (nodeId, index)
    assert.match(code, /\.id\(\("page:Home#\d+", index\)\)/);
    // Never double-calls .id(...).id(...) on any single element
    assert.ok(!/\.id\([^)]*\)\.id\(/.test(code));
  });

  test("emits GPUI 0.3 StyledText, InteractiveText, HighlightStyle, mono_font_family, and per-side borders", () => {
    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/app/page.tsx",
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
              local_states: [{ id: "count", kind: "int", initial: 2 }],
              root: {
                tag: "Column",
                props: {},
                children: [
                  {
                    kind: "node",
                    node: {
                      tag: "Container",
                      props: {
                        border_left: { kind: "number", value: 4 },
                        border_bottom: { kind: "number", value: 1 },
                        border_color: { kind: "color", r: 212, g: 212, b: 216 },
                      },
                      children: [
                        {
                          kind: "node",
                          node: {
                            tag: "RichText",
                            props: {
                              font_family: { kind: "string", value: "__monospace__" },
                            },
                            children: [
                              { kind: "text", value: "中文 " },
                              {
                                kind: "node",
                                node: {
                                  tag: "Span",
                                  props: {
                                    weight: { kind: "string", value: "bold" },
                                    font_style: { kind: "string", value: "italic" },
                                    color: { kind: "color", r: 37, g: 99, b: 235 },
                                    underline: { kind: "boolean", value: true },
                                    href: { kind: "string", value: "/" },
                                  },
                                  dark: {
                                    props: {
                                      color: { kind: "color", r: 96, g: 165, b: 250 },
                                    },
                                  },
                                  children: [{ kind: "text", value: "Home" }],
                                },
                              },
                            ],
                          },
                        },
                        {
                          kind: "node",
                          node: {
                            tag: "RichText",
                            props: {},
                            children: [
                              { kind: "text", value: "Dynamic: " },
                              {
                                kind: "node",
                                node: {
                                  tag: "Span",
                                  props: { strikethrough: { kind: "boolean", value: true } },
                                  children: [{ kind: "state", path: ["count"], source: "ui" }],
                                },
                              },
                            ],
                          },
                        },
                      ],
                    },
                  },
                ],
              },
            },
          },
        ],
      },
      "/tmp/src/generated",
    );

    assertValidRustSyntax(code);
    assert.ok(code.includes(".border_l(gpui::px(4.0_f32))"));
    assert.ok(code.includes(".border_b(gpui::px(1.0_f32))"));
    assert.ok(code.includes(".border_color(draki_gpui_core::rgb_u8(212, 212, 216))"));
    assert.ok(code.includes("gpui_component::ActiveTheme::theme(&**cx).mono_font_family.clone()"));
    // "中文 " is 7 UTF-8 bytes (3 + 3 + 1), so "Home" occupies bytes 7..11.
    assert.ok(
      code.includes('gpui::StyledText::new("中文 Home").with_highlights(vec![(7usize..11usize,'),
      "GPUI static byte offsets must use UTF-8 byte lengths",
    );
    assert.ok(
      code.includes(
        "if __draki_dark { draki_gpui_core::rgb_u8(96, 165, 250) } else { draki_gpui_core::rgb_u8(37, 99, 235) }",
      ),
    );
    assert.ok(code.includes("font_weight: Some(gpui::FontWeight::BOLD)"));
    assert.ok(code.includes("font_style: Some(gpui::FontStyle::Italic)"));
    assert.ok(code.includes("underline: Some(gpui::UnderlineStyle"));
    assert.ok(code.includes('AppMessage::Router(RouterMessage::Push(Location::parse("/")))'));
    assert.ok(code.includes(".on_click(std::iter::once(7usize..11usize).collect(),"));
    assert.ok(code.includes("let mut __draki_txt = String::new();"));
    assert.ok(code.includes("state.count"));
    assert.ok(
      code.includes(
        "__draki_hl.push((__s..__e, gpui::HighlightStyle { strikethrough: Some(gpui::StrikethroughStyle",
      ),
    );
  });

  test("rejects broken GPUI <Span href> and keeps dynamic clickable spans aligned with runtime ranges", () => {
    const makeTree = (root: IrNode): AppIrTree => ({
      appDir: "/tmp/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/app/page.tsx",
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
            local_states: [{ id: "label", kind: "string", initial: "" }],
            root,
          },
        },
      ],
    });

    assert.throws(
      () =>
        generateGpuiAppRs(
          makeTree({
            tag: "RichText",
            props: {},
            children: [
              {
                kind: "node",
                node: {
                  tag: "Span",
                  props: { href: { kind: "string", value: "/missing" } },
                  children: [{ kind: "text", value: "Dead" }],
                },
              },
            ],
          }),
          "/tmp/out",
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "Span" &&
        err.prop === "href" &&
        /does not match any route/.test(err.message),
    );

    const code = generateGpuiAppRs(
      makeTree({
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "RichText",
              props: {},
              children: [
                { kind: "text", value: "🚀 " },
                {
                  kind: "node",
                  node: {
                    tag: "Span",
                    props: { underline: { kind: "boolean", value: true } },
                    children: [{ kind: "text", value: "" }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Span",
                    props: { bg: { kind: "color", r: 245, g: 245, b: 245 } },
                    dark: {
                      props: {
                        color: { kind: "color", r: 255, g: 255, b: 255 },
                        bg: { kind: "color", r: 38, g: 38, b: 38 },
                      },
                    },
                    children: [{ kind: "text", value: "Go" }],
                  },
                },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "RichText",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Span",
                    props: { href: { kind: "string", value: "/" } },
                    children: [{ kind: "state", path: ["label"], source: "ui" }],
                  },
                },
              ],
            },
          },
        ],
      }),
      "/tmp/out",
    );

    assertValidRustSyntax(code);
    assert.ok(code.includes("(5usize..7usize, gpui::HighlightStyle"));
    assert.ok(
      code.includes(
        "color: if __draki_dark { Some(draki_gpui_core::rgb_u8(255, 255, 255)) } else { None }",
      ),
    );
    assert.ok(
      code.includes(
        "background_color: Some(if __draki_dark { draki_gpui_core::rgb_u8(38, 38, 38) } else { draki_gpui_core::rgb_u8(245, 245, 245) })",
      ),
    );
    assert.match(
      code,
      /if __e > __s \{\s*__draki_links\.push\(__s\.\.__e\);\s*__draki_msgs\.push\(AppMessage::Router\(RouterMessage::Push\(Location::parse\("\/"\)\)\)\);\s*\}/,
    );
  });

  test("emits declarative draki.json window config into GPUI AppBuilder::default and App::run", () => {
    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/app/page.tsx",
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
              root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Hi" }] },
            },
          },
        ],
      },
      "/tmp/src/generated",
      {
        defaultTheme: "light",
        window: {
          title: "Custom Title",
          width: 1400,
          height: 900,
          minWidth: 720,
          minHeight: 480,
          decorations: false,
          resizable: false,
          alwaysOnTop: true,
          transparentTitlebar: true,
          blurredBackground: false,
        },
      },
    );

    assertValidRustSyntax(code);
    assert.match(code, /title: Some\("Custom Title"\.to_string\(\)\)/);
    assert.match(code, /width: 1400\.0_f32/);
    assert.match(code, /height: 900\.0_f32/);
    assert.match(code, /min_size: Some\(\(720\.0_f32, 480\.0_f32\)\)/);
    assert.match(code, /decorations: false/);
    assert.match(code, /resizable: false/);
    assert.match(code, /always_on_top: true/);
    assert.match(code, /transparent_titlebar: true/);
    assert.match(code, /blurred_background: false/);
    assert.match(code, /Self::builder\(\)\.build_window_config\(\)/);
  });

  test("emits real GPUI DrakiMotion element with spring physics, layout width/height, fill_height, and deduplicated curves", () => {
    const linearCurve = Array.from({ length: 65 }, (_, i) => i / 64);
    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/app/page.tsx",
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
              root: {
                tag: "Row",
                props: {
                  width: { kind: "length", mode: "fill" },
                  height: { kind: "length", mode: "fill" },
                },
                children: [
                  {
                    kind: "node",
                    node: {
                      tag: "Motion",
                      props: {
                        motion: {
                          kind: "motion",
                          initial: { x: 0, y: 0, scale: 1, width: 48 },
                          animate: { x: 0, y: 0, scale: 1, width: 224 },
                          duration: 0.35,
                          delay: 0,
                          repeat: 0,
                          repeat_type: "loop",
                          curve: linearCurve,
                          spring: { stiffness: 380, damping: 36, mass: 1 },
                          clip: true,
                        },
                      },
                      children: [
                        {
                          kind: "node",
                          node: {
                            tag: "Container",
                            props: {
                              width: { kind: "length", mode: "fill" },
                              height: { kind: "length", mode: "fill" },
                            },
                            children: [{ kind: "text", value: "Sidebar" }],
                          },
                        },
                      ],
                    },
                  },
                  {
                    kind: "node",
                    node: {
                      tag: "Motion",
                      props: {
                        motion: {
                          kind: "motion",
                          initial: { x: 0, y: 12, scale: 1, opacity: 0 },
                          animate: { x: 0, y: 0, scale: 1, opacity: 1 },
                          duration: 0.3,
                          delay: 0,
                          repeat: 0,
                          repeat_type: "loop",
                          curve: linearCurve,
                        },
                      },
                      children: [
                        {
                          kind: "node",
                          node: {
                            tag: "Text",
                            props: {},
                            children: [{ kind: "text", value: "Content" }],
                          },
                        },
                      ],
                    },
                  },
                  {
                    kind: "node",
                    node: {
                      tag: "Motion",
                      props: {
                        motion: {
                          kind: "motion",
                          initial: { x: 0, y: 0, scale: 1, opacity: 0, height: 0 },
                          animate: { x: 0, y: 0, scale: 1, opacity: 1, height: 120 },
                          exit: { x: 0, y: 0, scale: 1, opacity: 0, height: 0 },
                          duration: 0.25,
                          delay: 0,
                          repeat: 0,
                          repeat_type: "loop",
                          curve: linearCurve,
                          clip: true,
                          unmount_on_exit: true,
                          layout_id: "drawer-bar",
                        },
                      },
                      children: [
                        {
                          kind: "node",
                          node: {
                            tag: "Container",
                            props: {
                              width: { kind: "length", mode: "fill" },
                            },
                            children: [{ kind: "text", value: "Drawer" }],
                          },
                        },
                      ],
                    },
                  },
                ],
              },
            },
          },
        ],
      },
      "/tmp/src/generated",
    );

    assertValidRustSyntax(code);
    assert.match(code, /const MOTION_CURVE_0: \[f32; 65\]/);
    assert.doesNotMatch(code, /MOTION_CURVE_1/, "identical tween curves must be deduplicated");
    assert.equal((code.match(/draki_gpui_core::motion::DrakiMotion::new\(/g) ?? []).length, 3);
    assert.equal((code.match(/curve:\s*&MOTION_CURVE_0/g) ?? []).length, 2);
    assert.match(code, /draki_gpui_core::motion::TransitionDriver::Spring\(/);
    assert.match(code, /SpringParams::new\(380\.0_f32,\s*36\.0_f32,\s*1\.0_f32\)/);
    assert.match(code, /width:\s*Some\(48\.0_f32\)/);
    assert.match(code, /width:\s*Some\(224\.0_f32\)/);
    assert.match(code, /height:\s*Some\(120\.0_f32\)/);
    assert.match(code, /clip:\s*true/);
    assert.match(code, /unmount_on_exit:\s*true/);
    assert.match(code, /layout_id:\s*Some\("drawer-bar"\)/);
    assert.match(code, /\.fill_height\(true\)/);
    assert.match(code, /\.fill_width\(true\)/);
    assert.match(code, /draki_gpui_core::motion::TransitionDriver::Tween/);
  });

  test("emits engine-agnostic GPUI DrakiChart with full ChartSpec, click handlers, DevTools ID, and CSE hoisting", () => {
    const sharedLabelsExpr = {
      kind: "op_call" as const,
      op: "filter",
      args: [
        { kind: "state" as const, path: ["labels"] },
        {
          kind: "op_lambda" as const,
          params: ["l"],
          body: {
            kind: "op_call" as const,
            op: "not",
            args: [
              {
                kind: "op_call" as const,
                op: "str_is_empty",
                args: [{ kind: "op_var" as const, name: "l" }],
              },
            ],
          },
        },
      ],
    };

    const chartTree: AppIrTree = {
      appDir: "/tmp/draki-gpui-chart/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/draki-gpui-chart/app/page.tsx",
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
            local_states: [
              { id: "selected", kind: "string", initial: "" },
              { id: "selected_idx", kind: "int", initial: 0 },
              { id: "labels", kind: "string_list", initial: ["Q1", "Q2", "Q3"] },
            ],
            root: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Chart",
                    props: {
                      width: { kind: "length", mode: "fixed", value: 480 },
                      height: { kind: "length", mode: "fixed", value: 240 },
                      on_point_click: {
                        kind: "local_setter",
                        field: "selected",
                        valueKind: "string",
                      },
                      chart_spec: {
                        kind: "chart_spec",
                        chart_type: "combo",
                        labels_expr: sharedLabelsExpr,
                        series: [
                          {
                            label: "Revenue",
                            values: [120, 180, 210],
                            color: { r: 59, g: 130, b: 246 },
                            series_type: "bar",
                            y_axis: "left",
                          },
                          {
                            label: "Margin",
                            values: [18, null, 29],
                            color: { r: 16, g: 185, b: 129 },
                            series_type: "line",
                            y_axis: "right",
                            dashed: true,
                            show_points: true,
                          },
                        ],
                        zoomable: true,
                        show_grid: true,
                        show_axes: true,
                        show_legend: true,
                        legend_position: "bottom",
                        show_tooltip: true,
                        animate: true,
                        y_axis_right: {
                          title: "Margin %",
                          format: { notation: "percent", decimals: 0 },
                        },
                        reference_lines: [
                          {
                            value: 150,
                            axis: "y",
                            label: "Target",
                            color: { r: 245, g: 158, b: 11 },
                            dashed: true,
                          },
                        ],
                        reference_bands: [
                          {
                            from: 100,
                            to: 160,
                            axis: "y",
                            label: "Goal",
                            color: { r: 16, g: 185, b: 129 },
                          },
                        ],
                        empty_text: "No metrics",
                      },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Chart",
                    props: {
                      on_point_click: {
                        kind: "local_setter",
                        field: "selected_idx",
                        valueKind: "number",
                      },
                      chart_spec: {
                        kind: "chart_spec",
                        chart_type: "radar",
                        labels_expr: sharedLabelsExpr,
                        series: [
                          {
                            label: "Draki",
                            values: [95, 98, 90],
                            color: { r: 99, g: 102, b: 241 },
                          },
                        ],
                        show_grid: true,
                        show_axes: true,
                        show_legend: true,
                        show_tooltip: true,
                        animate: true,
                      },
                    },
                    children: [],
                  },
                },
              ],
            },
          },
        },
      ],
    };

    const files = gpui({ outDir: "./src/generated", format: false }).emitAppRouter(chartTree, {
      projectDir: "/tmp/draki-gpui-chart",
      devtools: true,
    });
    const code = String(files[0]!.content);
    assertValidRustSyntax(code);
    assert.equal((code.match(/draki_gpui_core::chart::DrakiChart::new\(/g) ?? []).length, 2);
    assert.match(code, /let __draki_c0 = draki_ops::filter\(/);
    assert.equal((code.match(/labels:\s*__draki_c0\.clone\(\)/g) ?? []).length, 2);
    assert.match(code, /draki_gpui_core::chart::ChartKind::Combo/);
    assert.match(code, /draki_gpui_core::chart::ChartKind::Radar/);
    assert.match(code, /draki_gpui_core::chart::AxisSide::Right/);
    assert.match(code, /f32::NAN/);
    assert.match(code, /dashed:\s*true,\s*show_points:\s*true/);
    assert.match(code, /zoomable:\s*true/);
    assert.match(code, /LegendPosition::Bottom/);
    assert.match(
      code,
      /y_axis_right:\s*Some\(draki_gpui_core::chart::AxisSpec\s*\{[^}]*title:\s*Some\("Margin %"\.to_string\(\)\)[^}]*ValueNotation::Percent[^}]*decimals:\s*Some\(0u8\)/,
    );
    assert.match(
      code,
      /reference_lines:\s*vec!\[draki_gpui_core::chart::ReferenceLine\s*\{[^}]*value:\s*150\.0_f32[^}]*label:\s*Some\("Target"\.to_string\(\)\)[^}]*dashed:\s*true/,
    );
    assert.match(
      code,
      /reference_bands:\s*vec!\[draki_gpui_core::chart::ReferenceBand\s*\{[^}]*from:\s*100\.0_f32,\s*to:\s*160\.0_f32/,
    );
    assert.match(code, /empty_text:\s*Some\("No metrics"\.to_string\(\)\)/);
    assert.match(code, /\.width\(gpui::px\(480\.0_f32\)\)/);
    assert.match(code, /\.height\(gpui::px\(240\.0_f32\)\)/);
    assert.match(code, /\.height\(gpui::px\(220\.0_f32\)\)/);
    assert.match(code, /\.with_debug_id\("page:Home#1"\)/);
    assert.match(code, /\.with_debug_id\("page:Home#2"\)/);
    assert.match(
      code,
      /AppMessage::PageHome\(page_home::Message::SetSelected\(__ev\.label\)\)/,
    );
    assert.match(
      code,
      /AppMessage::PageHome\(page_home::Message::SetSelectedIdx\(__ev\.point_index as i32\)\)/,
    );

    // When devtools is disabled, `.with_debug_id` must not be emitted.
    const cleanFiles = gpui({ outDir: "./src/generated", format: false }).emitAppRouter(
      chartTree,
      { projectDir: "/tmp/draki-gpui-chart", devtools: false },
    );
    assert.doesNotMatch(String(cleanFiles[0]!.content), /\.with_debug_id\(/);
  });

  test("emits GPUI multi-window App::new_for_window, AppState::new_with_url, and all windows.* plugin JSON payloads", () => {
    const mwPage = runWithEvalContext({}, (ctx) => {
      const [status, setStatus] = useUiState("", "status");
      const [targetLabel] = useUiState("inspector", "targetLabel");
      const [winWidth] = useUiState(720, "winWidth");
      const [winHeight] = useUiState(480, "winHeight");
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Button, {
              onClick: windows.open(
                {
                  label: targetLabel,
                  route: "/inspector",
                  title: "Inspector",
                  width: 520,
                  height: 440,
                  focusIfExists: true,
                },
                setStatus,
              ),
              children: "Open",
            }),
            jsx(Button, {
              onClick: windows.navigate(targetLabel, "/settings", setStatus),
              children: "Navigate",
            }),
            jsx(Button, {
              onClick: windows.setTitle(targetLabel, "Tools", setStatus),
              children: "Rename",
            }),
            jsx(Button, {
              onClick: windows.setSize(targetLabel, winWidth, winHeight, setStatus),
              children: "Resize",
            }),
            jsx(Button, {
              onClick: windows.broadcast("sync", "ready"),
              children: "Broadcast",
            }),
            jsx(Button, {
              onClick: windows.send(targetLabel, "ping", status),
              children: "Send",
            }),
            jsx(Button, {
              onClick: windows.close(targetLabel, setStatus),
              children: "Close",
            }),
            jsx(Button, {
              onClick: windows.closeAll(setStatus),
              children: "CloseAll",
            }),
            jsx(Button, {
              onClick: windows.focus(targetLabel),
              children: "Focus",
            }),
            jsx(Button, {
              onClick: windows.list(setStatus),
              children: "List",
            }),
            jsx(Button, {
              onClick: windows.count(setStatus),
              children: "Count",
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

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-mw/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-mw/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: mwPage,
          },
        ],
      },
      "/tmp/draki-gpui-mw/src/generated",
    );
    assertValidRustSyntax(code);
    assert.ok(code.includes("pub fn new_with_url(initial_url: &str)"));
    assert.ok(code.includes("fn new_for_window("));
    assert.ok(code.includes("draki_gpui_core::run_multi_window_app("));

    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"open",\s*format!\(\s*"\{\{\\"label\\":\{\},\\"route\\":\{\},\\"title\\":\{\},\\"width\\":\{\},\\"height\\":\{\},\\"decorations\\":\{\},\\"resizable\\":\{\},\\"alwaysOnTop\\":\{\},\\"focusIfExists\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),\s*super::__draki_json_string\("\/inspector"\),\s*super::__draki_json_string\("Inspector"\),\s*520,\s*440,\s*true,\s*true,\s*false,\s*true,?\s*\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"navigate",\s*format!\(\s*"\{\{\\"label\\":\{\},\\"route\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),\s*super::__draki_json_string\("\/settings"\),?\s*\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"set_title",\s*format!\(\s*"\{\{\\"label\\":\{\},\\"title\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),\s*super::__draki_json_string\("Tools"\),?\s*\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"set_size",\s*format!\(\s*"\{\{\\"label\\":\{\},\\"width\\":\{\},\\"height\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),\s*self\.win_width\.to_string\(\),\s*self\.win_height\.to_string\(\),?\s*\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"broadcast",\s*format!\(\s*"\{\{\\"from\\":\{\},\\"topic\\":\{\},\\"payload\\":\{\}\}\}",\s*super::__draki_json_string\("main"\),\s*super::__draki_json_string\("sync"\),\s*super::__draki_json_string\("ready"\),?\s*\),?\s*\),\s*on_result:\s*None/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"send_message",\s*format!\(\s*"\{\{\\"from\\":\{\},\\"to\\":\{\},\\"topic\\":\{\},\\"payload\\":\{\}\}\}",\s*super::__draki_json_string\("main"\),\s*super::__draki_json_string\(&self\.target_label\),\s*super::__draki_json_string\("ping"\),\s*super::__draki_json_string\(&self\.status\),?\s*\),?\s*\),\s*on_result:\s*None/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"close",\s*self\.target_label\.clone\(\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"close_all",\s*String::new\(\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"focus",\s*self\.target_label\.clone\(\),?\s*\),\s*on_result:\s*None/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"list",\s*String::new\(\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"count",\s*String::new\(\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
  });

  test("emits GPUI catch-all, optional catch-all, route groups, boundary files, useRoute boundary controls, and guarded navigation", () => {
    const tree: AppIrTree = {
      appDir: "/tmp/gpui-adv",
      layouts: [
        {
          segments: [],
          fsSegments: [],
          tsxPath: "/tmp/gpui-adv/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: [],
          parallelSlotIndices: [],
          ir: {
            version: 1,
            kind: "layout",
            source: "/tmp/gpui-adv/layout.tsx",
            root: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Slot",
                    props: { name: { kind: "string", value: "children" } },
                    children: [],
                  },
                },
              ],
            },
          },
        },
        {
          segments: [],
          fsSegments: [{ kind: "group", name: "app" }],
          tsxPath: "/tmp/gpui-adv/(app)/layout.tsx",
          moduleName: "layout_group_app",
          fieldName: "group_app",
          appMsgVariant: "LayoutGroupApp",
          viewFnName: "view_layout_group_app",
          params: [],
          slotNames: [],
          parallelSlotIndices: [],
          ir: {
            version: 1,
            kind: "layout",
            source: "/tmp/gpui-adv/(app)/layout.tsx",
            root: {
              tag: "Container",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Slot",
                    props: { name: { kind: "string", value: "children" } },
                    children: [],
                  },
                },
              ],
            },
          },
        },
      ],
      parallelSlots: [],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [{ kind: "static", name: "docs" }],
          fsSegments: [{ kind: "static", name: "docs" }],
          tsxPath: "/tmp/gpui-adv/docs/not-found.tsx",
          moduleName: "not_found_docs",
          fieldName: "not_found_docs",
          appMsgVariant: "NotFoundDocs",
          viewFnName: "view_not_found_docs",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-adv/docs/not-found.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Docs Not Found" }] },
          },
        },
      ],
      loadingEntries: [
        {
          kind: "loading",
          segments: [],
          fsSegments: [{ kind: "group", name: "app" }],
          tsxPath: "/tmp/gpui-adv/(app)/loading.tsx",
          moduleName: "loading_group_app",
          fieldName: "loading_group_app",
          appMsgVariant: "LoadingGroupApp",
          viewFnName: "view_loading_group_app",
          params: [],
          layoutIndices: [0, 1],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-adv/(app)/loading.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Loading App..." }] },
          },
        },
      ],
      errorEntries: [
        {
          kind: "error",
          segments: [],
          fsSegments: [{ kind: "group", name: "app" }],
          tsxPath: "/tmp/gpui-adv/(app)/error.tsx",
          moduleName: "error_group_app",
          fieldName: "error_group_app",
          appMsgVariant: "ErrorGroupApp",
          viewFnName: "view_error_group_app",
          params: [],
          layoutIndices: [0, 1],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-adv/(app)/error.tsx",
            local_states: [{ id: "ack", kind: "bool", initial: false }],
            root: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {},
                    children: [{ kind: "route_error_message" }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: { on_press: { kind: "router_action", action: "clear_error" } },
                    children: [{ kind: "text", value: "Dismiss" }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: { on_press: { kind: "local_action", ops: [{ op: "toggle", field: "ack" }] } },
                    children: [{ kind: "text", value: "Ack" }],
                  },
                },
              ],
            },
          },
        },
      ],
      pages: [
        {
          segments: [{ kind: "static", name: "dashboard" }],
          fsSegments: [
            { kind: "group", name: "app" },
            { kind: "static", name: "dashboard" },
          ],
          tsxPath: "/tmp/gpui-adv/(app)/dashboard/page.tsx",
          variantName: "Dashboard",
          moduleName: "page_dashboard",
          appMsgVariant: "PageDashboard",
          viewFnName: "view_page_dashboard",
          params: [],
          layoutIndices: [0, 1],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-adv/(app)/dashboard/page.tsx",
            root: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Show",
                    props: { when: { kind: "route_has_error" } },
                    children: [{ kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: "Err" }] } }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: { on_press: { kind: "router_action", action: "set_loading", value: false } },
                    children: [{ kind: "text", value: "Stop" }],
                  },
                },
              ],
            },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "optional_catch_all", name: "slug" },
          ],
          fsSegments: [
            { kind: "static", name: "docs" },
            { kind: "optional_catch_all", name: "slug" },
          ],
          tsxPath: "/tmp/gpui-adv/docs/[[...slug]]/page.tsx",
          variantName: "DocsOptionalCatchAllSlug",
          moduleName: "page_docs_optional_catch_all_slug",
          appMsgVariant: "PageDocsOptionalCatchAllSlug",
          viewFnName: "view_page_docs_optional_catch_all_slug",
          params: ["slug"],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-adv/docs/[[...slug]]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "slug" }] },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "catch_all", name: "slug" },
          ],
          fsSegments: [
            { kind: "static", name: "docs" },
            { kind: "catch_all", name: "slug" },
          ],
          tsxPath: "/tmp/gpui-adv/docs/[...slug]/page.tsx",
          variantName: "DocsCatchAllSlug",
          moduleName: "page_docs_catch_all_slug",
          appMsgVariant: "PageDocsCatchAllSlug",
          viewFnName: "view_page_docs_catch_all_slug",
          params: ["slug"],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-adv/docs/[...slug]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "slug" }] },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "static", name: "intro" },
          ],
          fsSegments: [
            { kind: "static", name: "docs" },
            { kind: "static", name: "intro" },
          ],
          tsxPath: "/tmp/gpui-adv/docs/intro/page.tsx",
          variantName: "DocsIntro",
          moduleName: "page_docs_intro",
          appMsgVariant: "PageDocsIntro",
          viewFnName: "view_page_docs_intro",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-adv/docs/intro/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Intro" }] },
          },
        },
      ],
    };

    const code = generateGpuiAppRs(tree, "/tmp/gpui-out", { devtools: true });
    assertValidRustSyntax(code);

    // Precedence order: static > catch_all > optional_catch_all
    const idxIntro = code.indexOf("return Some(Route::DocsIntro)");
    const idxCatchAll = code.indexOf("return Some(Route::DocsCatchAllSlug");
    const idxOptCatchAll = code.indexOf("return Some(Route::DocsOptionalCatchAllSlug");
    assert.ok(idxIntro > 0 && idxCatchAll > idxIntro && idxOptCatchAll > idxCatchAll);

    // Exact catch-all vs optional catch-all match predicates
    assert.match(
      code,
      /if segments\.len\(\) > 1\s*&&\s*segments\[0\] == "docs"[\s\S]*?return Some\(Route::DocsCatchAllSlug\s*\{\s*slug:\s*segments\[1\.\.\]\.join\("\/"\),?\s*\}\)/,
    );
    assert.match(
      code,
      /if !segments\.is_empty\(\)\s*&&\s*segments\[0\] == "docs"[\s\S]*?return Some\(Route::DocsOptionalCatchAllSlug\s*\{\s*slug:\s*segments\[1\.\.\]\.join\("\/"\),?\s*\}\)/,
    );

    // Optional catch-all omits trailing slash when empty (whitespace-tolerant)
    assert.match(code, /if __draki_rest\.is_empty\(\)\s*\{\s*"\/docs"\.to_string\(\)\s*\}/);

    // render_not_found checks scoped docs boundary before built-in 404 fallback
    const nfStart = code.indexOf("fn render_not_found(");
    const renderNotFoundBlock = code.slice(nfStart, code.indexOf("\n}\n", nfStart) + 3);
    const docsNotFoundIdx = renderNotFoundBlock.indexOf("view_not_found_docs(");
    const fallback404Idx = renderNotFoundBlock.indexOf("404 — Page Not Found");
    assert.ok(docsNotFoundIdx > 0 && fallback404Idx > docsNotFoundIdx);
    assert.match(renderNotFoundBlock, /!segments\.is_empty\(\)\s*&&\s*segments\[0\] == "docs"/);

    // Dashboard (inside (app) group) gets group layout + group error > loading precedence
    const renderBlock = code.slice(code.indexOf("impl gpui::Render for App"), nfStart);
    const dashboardArm = renderBlock.match(/PageState::Dashboard\s*=>[\s\S]*?view_layout_root\([\s\S]*?\)\s*\},/);
    assert.ok(dashboardArm, "expected PageState::Dashboard view arm");
    assert.match(
      dashboardArm[0],
      /if router\.error\(\)\.is_some\(\)\s*\{\s*view_error_group_app\([\s\S]*?\}\s*else if router\.is_loading\(\)\s*\{\s*view_loading_group_app\(/,
    );
    assert.ok(dashboardArm[0].includes("view_layout_group_app("));

    // DocsIntro (outside (app) group) must NOT use group layout or group boundaries
    const docsIntroArm = renderBlock.match(/PageState::DocsIntro\s*=>[\s\S]*?view_layout_root\([\s\S]*?\)\s*\},/);
    assert.ok(docsIntroArm, "expected PageState::DocsIntro view arm");
    assert.ok(!docsIntroArm[0].includes("view_layout_group_app("));
    assert.ok(!docsIntroArm[0].includes("view_error_group_app("));
    assert.ok(!docsIntroArm[0].includes("view_loading_group_app("));

    // Boundary local state update, guard-checked navigation (including history ops), RouterMessage bodies, & guard re-exports
    assert.ok(code.includes("pub boundaries: BoundaryStates"));
    assert.ok(code.includes("self.boundaries.error_group_app.update("));
    assert.ok(code.includes("self.router.navigate_checked(loc).did_navigate()"));
    assert.ok(code.includes("self.router.replace_checked(loc).did_navigate()"));
    assert.ok(code.includes("self.router.back_checked().did_navigate()"));
    assert.ok(code.includes("self.router.forward_checked().did_navigate()"));
    assert.ok(code.includes("self.router.jump_to_checked(index).did_navigate()"));
    assert.match(
      code,
      /RouterMessage::SetLoading\(loading\)\s*=>\s*\{\s*self\.router\.set_loading\(loading\);\s*false\s*\}/,
    );
    assert.match(
      code,
      /RouterMessage::SetError\(err\)\s*=>\s*\{\s*self\.router\.set_error\(err\);\s*false\s*\}/,
    );
    assert.match(
      code,
      /RouterMessage::ClearError\s*=>\s*\{\s*self\.router\.clear_error\(\);\s*false\s*\}/,
    );
    assert.match(
      code,
      /pub use draki_gpui_core::\{[\s\S]*\bGuardDecision\b[\s\S]*\bNavigationResult\b[\s\S]*\bRouteGuard\b[\s\S]*\};/,
    );
    assert.ok(!code.includes("pub use draki_runtime::"));
    assert.ok(code.includes("AppMessage::Router(RouterMessage::ClearError)"));
    assert.ok(code.includes("AppMessage::Router(RouterMessage::SetLoading(false))"));
    assert.ok(code.includes('router.error().unwrap_or("")'));
    assert.ok(code.includes("router.error().is_some()"));
  });

  test("emits GPUI root optional catch-all, dynamic-prefix catch-all, parameterized & root not-found, SetError, and omits BoundaryStates when stateless", () => {
    const tree: AppIrTree = {
      appDir: "/tmp/gpui-edge",
      layouts: [],
      parallelSlots: [],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [],
          tsxPath: "/tmp/gpui-edge/not-found.tsx",
          moduleName: "not_found_root",
          fieldName: "not_found_root",
          appMsgVariant: "NotFoundRoot",
          viewFnName: "view_not_found_root",
          params: [],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-edge/not-found.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Custom GPUI 404" }] },
          },
        },
        {
          kind: "not_found",
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "/tmp/gpui-edge/orgs/[org]/not-found.tsx",
          moduleName: "not_found_orgs_org",
          fieldName: "not_found_orgs_org",
          appMsgVariant: "NotFoundOrgsOrg",
          viewFnName: "view_not_found_orgs_org",
          params: ["org"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-edge/orgs/[org]/not-found.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "org" }] },
          },
        },
      ],
      pages: [
        {
          segments: [{ kind: "optional_catch_all", name: "slug" }],
          tsxPath: "/tmp/gpui-edge/[[...slug]]/page.tsx",
          variantName: "OptionalCatchAllSlug",
          moduleName: "page_optional_catch_all_slug",
          appMsgVariant: "PageOptionalCatchAllSlug",
          viewFnName: "view_page_optional_catch_all_slug",
          params: ["slug"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-edge/[[...slug]]/page.tsx",
            root: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: { on_press: { kind: "router_action", action: "set_error", message: "Oops" } },
                    children: [{ kind: "text", value: "Fail" }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: { on_press: { kind: "router_action", action: "set_error", message: null } },
                    children: [{ kind: "text", value: "Clear" }],
                  },
                },
              ],
            },
          },
        },
        {
          segments: [
            { kind: "dynamic", name: "org" },
            { kind: "catch_all", name: "path" },
          ],
          tsxPath: "/tmp/gpui-edge/[org]/[...path]/page.tsx",
          variantName: "OrgCatchAllPath",
          moduleName: "page_org_catch_all_path",
          appMsgVariant: "PageOrgCatchAllPath",
          viewFnName: "view_page_org_catch_all_path",
          params: ["org", "path"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-edge/[org]/[...path]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "path" }] },
          },
        },
      ],
    };

    const code = generateGpuiAppRs(tree, "/tmp/gpui-out-edge", { devtools: false });
    assertValidRustSyntax(code);
    assert.ok(!code.includes("struct BoundaryStates"));
    assert.match(code, /if __draki_rest\.is_empty\(\)\s*\{\s*"\/"\.to_string\(\)\s*\}/);
    assert.match(code, /format!\("\/\{\}\/\{\}", org, __draki_rest\)/);
    assert.ok(code.includes('AppMessage::Router(RouterMessage::SetError(Some("Oops".to_string())))'));
    assert.ok(code.includes("AppMessage::Router(RouterMessage::SetError(None))"));

    const nfStart = code.indexOf("fn render_not_found(");
    const nfBlock = code.slice(nfStart, code.indexOf("\n}\n", nfStart) + 3);
    assert.match(nfBlock, /let org = segments\[1\];/);
    assert.ok(nfBlock.includes("NotFoundOrgsOrgParams { org }"));
    const orgIdx = nfBlock.indexOf("view_not_found_orgs_org(");
    const rootIdx = nfBlock.indexOf("view_not_found_root(");
    assert.ok(orgIdx > 0 && rootIdx > orgIdx);
    assert.ok(!nfBlock.includes("404 — Page Not Found"));
  });

  test("enforces GPUI 4-way route precedence, static-over-dynamic not-found specificity, and zero-not-found fallback", () => {
    const tree: AppIrTree = {
      appDir: "/tmp/gpui-spec",
      layouts: [],
      parallelSlots: [],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [
            { kind: "dynamic", name: "org" },
            { kind: "dynamic", name: "repo" },
          ],
          tsxPath: "/tmp/gpui-spec/[org]/[repo]/not-found.tsx",
          moduleName: "not_found_org_repo",
          fieldName: "not_found_org_repo",
          appMsgVariant: "NotFoundOrgRepo",
          viewFnName: "view_not_found_org_repo",
          params: ["org", "repo"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-spec/[org]/[repo]/not-found.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "org" }] },
          },
        },
        {
          kind: "not_found",
          segments: [{ kind: "static", name: "docs" }],
          tsxPath: "/tmp/gpui-spec/docs/not-found.tsx",
          moduleName: "not_found_docs",
          fieldName: "not_found_docs",
          appMsgVariant: "NotFoundDocs",
          viewFnName: "view_not_found_docs",
          params: [],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-spec/docs/not-found.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Docs 404" }] },
          },
        },
      ],
      pages: [
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "optional_catch_all", name: "slug" },
          ],
          tsxPath: "/tmp/gpui-spec/docs/[[...slug]]/page.tsx",
          variantName: "DocsOptionalCatchAllSlug",
          moduleName: "page_docs_optional_catch_all_slug",
          appMsgVariant: "PageDocsOptionalCatchAllSlug",
          viewFnName: "view_page_docs_optional_catch_all_slug",
          params: ["slug"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-spec/docs/[[...slug]]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "slug" }] },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "catch_all", name: "slug" },
          ],
          tsxPath: "/tmp/gpui-spec/docs/[...slug]/page.tsx",
          variantName: "DocsCatchAllSlug",
          moduleName: "page_docs_catch_all_slug",
          appMsgVariant: "PageDocsCatchAllSlug",
          viewFnName: "view_page_docs_catch_all_slug",
          params: ["slug"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-spec/docs/[...slug]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "slug" }] },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "dynamic", name: "slug" },
          ],
          tsxPath: "/tmp/gpui-spec/docs/[slug]/page.tsx",
          variantName: "DocsSlug",
          moduleName: "page_docs_slug",
          appMsgVariant: "PageDocsSlug",
          viewFnName: "view_page_docs_slug",
          params: ["slug"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-spec/docs/[slug]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "slug" }] },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "static", name: "intro" },
          ],
          tsxPath: "/tmp/gpui-spec/docs/intro/page.tsx",
          variantName: "DocsIntro",
          moduleName: "page_docs_intro",
          appMsgVariant: "PageDocsIntro",
          viewFnName: "view_page_docs_intro",
          params: [],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/gpui-spec/docs/intro/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Intro" }] },
          },
        },
      ],
    };

    const code = generateGpuiAppRs(tree, "/tmp/gpui-out-spec", { devtools: false });
    assertValidRustSyntax(code);
    const idxIntro = code.indexOf("return Some(Route::DocsIntro)");
    const idxDyn = code.indexOf("return Some(Route::DocsSlug");
    const idxCatch = code.indexOf("return Some(Route::DocsCatchAllSlug");
    const idxOpt = code.indexOf("return Some(Route::DocsOptionalCatchAllSlug");
    assert.ok(idxIntro > 0 && idxDyn > idxIntro && idxCatch > idxDyn && idxOpt > idxCatch);

    const nfStart = code.indexOf("fn render_not_found(");
    const nfBlock = code.slice(nfStart, code.indexOf("\n}\n", nfStart) + 3);
    const docsIdx = nfBlock.indexOf("view_not_found_docs(");
    const orgRepoIdx = nfBlock.indexOf("view_not_found_org_repo(");
    assert.ok(docsIdx > 0 && orgRepoIdx > docsIdx, "static docs not-found must precede [org]/[repo] not-found");

    const emptyNfCode = generateGpuiAppRs({ ...tree, notFoundEntries: [] }, "/tmp/gpui-out-empty", {
      devtools: false,
    });
    assertValidRustSyntax(emptyNfCode);
    assert.ok(emptyNfCode.includes("404 — Page Not Found"));
  });

  test("emits GPUI in-app shortcuts via AppState::match_shortcut and cx.intercept_keystrokes with input focus guard", () => {
    const layoutEval = runWithEvalContext({}, (ctx) => {
      const [sidebarOpen, setSidebarOpen] = useUiState(true, "sidebarOpen");
      const theme = useTheme();
      const route = useRoute();
      useShortcuts({
        "CmdOrCtrl+B": setSidebarOpen.toggle,
        "CmdOrCtrl+Shift+D": theme.toggle,
        "Alt+2": route.push("/settings"),
      });
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [jsx(Text, { children: sidebarOpen.select("open", "closed") })],
        }),
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/layout.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root,
      };
    });

    const homeEval = runWithEvalContext({}, (ctx) => {
      const [count, setCount] = useUiState(0, "count");
      const [modalOpen, setModalOpen] = useUiState(false, "modalOpen");
      const [query, setQuery] = useUiState("", "query");

      useShortcut("Escape", setQuery.clear, { when: query.isEmpty().not() });
      useShortcut("Escape", setModalOpen(false), { when: modalOpen, allowInInput: true });
      useShortcut("CmdOrCtrl+K", batch(setCount.inc(1), setModalOpen.toggle));
      useShortcut("Alt+1", navigate("/"));

      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Input, { value: query, onChange: setQuery, placeholder: "Search" }),
            jsx(Text, { children: count }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root,
      };
    });

    const settingsEval = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/settings/page.tsx",
      root: validateAndLowerNode(jsx(Text, { children: "Settings" })),
    }));

    const inspectorEval = runWithEvalContext({}, (ctx) => {
      const [pinned, setPinned] = useUiState(false, "pinned");
      useShortcut("CmdOrCtrl+Shift+I", setPinned.toggle, { repeat: true });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/@inspector/default.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: pinned.select("pinned", "free") })),
      };
    });

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [
          {
            segments: [],
            tsxPath: "app/layout.tsx",
            moduleName: "layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            viewFnName: "view_layout_root",
            params: [],
            slotNames: ["inspector"],
            parallelSlotIndices: [0],
            ir: layoutEval,
          },
        ],
        parallelSlots: [
          {
            name: "inspector",
            fieldName: "inspector",
            pascalId: "Inspector",
            pages: [],
            fallback: {
              tsxPath: "app/@inspector/default.tsx",
              moduleName: "slot_inspector_default",
              appMsgVariant: "SlotInspectorDefault",
              viewFnName: "view_slot_inspector_default",
              ir: inspectorEval,
            },
          },
        ],
        pages: [
          {
            segments: [],
            tsxPath: "app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [0],
            ir: homeEval,
          },
          {
            segments: [{ kind: "static", name: "settings" }],
            tsxPath: "app/settings/page.tsx",
            variantName: "Settings",
            moduleName: "page_settings",
            appMsgVariant: "PageSettings",
            viewFnName: "view_page_settings",
            params: [],
            layoutIndices: [0],
            ir: settingsEval,
          },
        ],
      },
      "/tmp/src/generated",
      { devtools: true },
    );

    assertValidRustSyntax(code);
    assert.ok(code.includes("_shortcut_sub: gpui::Subscription"));
    assert.ok(code.includes("self.inputs.begin_frame();"));
    assert.ok(code.includes("fn match_slot_inspector_shortcut("));

    // Verify intercept_keystrokes wires conversion, focus guard, propagation stop, prevent_default, and dispatch.
    assert.match(
      code,
      /cx\.intercept_keystrokes\([\s\S]*?keystroke_to_shortcut_event\(&ev\.keystroke,\s*false\)[\s\S]*?app\.inputs\.has_focused_input\(window,\s*cx\)[\s\S]*?app\.state\.match_shortcut\(key_event,\s*input_focused\)[\s\S]*?cx\.stop_propagation\(\);[\s\S]*?window\.prevent_default\(\);[\s\S]*?app\.dispatch\(msg,\s*window,\s*cx\);/,
    );

    // Verify layout shortcuts (CmdOrCtrl+B, CmdOrCtrl+Shift+D, Alt+2).
    const layoutStart = code.indexOf("fn match_layout_root_shortcut(");
    const matchStart = code.indexOf("pub fn match_shortcut(");
    const titleStart = code.indexOf("pub fn title(&self)", matchStart);
    assert.ok(layoutStart > 0 && matchStart > layoutStart && titleStart > matchStart);

    const layoutBody = code.slice(layoutStart, matchStart);
    assert.match(
      layoutBody,
      /ShortcutBinding::new\(draki_runtime::shortcut::ShortcutModifiers::NONE,\s*true,\s*draki_runtime::shortcut::KeyCode::KeyB,\s*false,\s*false\)[\s\S]*?AppMessage::LayoutRoot\(/,
    );
    assert.match(
      layoutBody,
      /ShortcutBinding::new\(draki_runtime::shortcut::ShortcutModifiers::SHIFT,\s*true,\s*draki_runtime::shortcut::KeyCode::KeyD,\s*false,\s*false\)[\s\S]*?AppMessage::Theme\(ThemeMessage::Toggle\)/,
    );
    assert.match(
      layoutBody,
      /ShortcutBinding::new\(draki_runtime::shortcut::ShortcutModifiers::ALT,\s*false,\s*draki_runtime::shortcut::KeyCode::Digit2,\s*false,\s*false\)[\s\S]*?AppMessage::Router\(RouterMessage::Push\(Location::parse\("\/settings"\)\)\)/,
    );

    // Verify slot repeat flag.
    assert.match(
      code,
      /ShortcutBinding::new\(draki_runtime::shortcut::ShortcutModifiers::SHIFT,\s*true,\s*draki_runtime::shortcut::KeyCode::KeyI,\s*false,\s*true\)/,
    );

    // Verify LIFO precedence, when guards, CmdOrCtrl+K, and page-before-slot-before-layout delegation inside match_shortcut.
    const matchBody = code.slice(matchStart, titleStart);
    assert.match(
      matchBody,
      /ShortcutBinding::new\(draki_runtime::shortcut::ShortcutModifiers::NONE,\s*true,\s*draki_runtime::shortcut::KeyCode::KeyK,\s*false,\s*false\)[\s\S]*?AppMessage::PageHome\(/,
    );
    const modalEscIdx = matchBody.search(
      /KeyCode::Escape,\s*true,\s*false\)\.matches_event\(event,\s*input_focused\)\s*&&\s*\(state\.modal_open\)/,
    );
    const queryEscIdx = matchBody.search(
      /KeyCode::Escape,\s*false,\s*false\)\.matches_event\(event,\s*input_focused\)\s*&&\s*\(draki_ops::not\(draki_ops::str_is_empty\(&state\.query\)\)\)/,
    );
    const slotIdx = matchBody.indexOf("match_slot_inspector_shortcut(&self.slots.inspector");
    const layoutIdx = matchBody.indexOf("self.match_layout_root_shortcut(event, input_focused)");
    assert.ok(modalEscIdx > 0 && queryEscIdx > 0 && modalEscIdx < queryEscIdx);
    assert.ok(slotIdx > queryEscIdx && layoutIdx > slotIdx);
    assert.match(
      matchBody,
      /PageState::Settings => \{\s*if let Some\(msg\) = match_slot_inspector_shortcut\([\s\S]*?if let Some\(msg\) = self\.match_layout_root_shortcut/,
    );

    // Negative control: app without shortcuts does not register intercept_keystrokes or match_shortcut.
    const plainCode = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "app/settings/page.tsx",
            variantName: "Settings",
            moduleName: "page_settings",
            appMsgVariant: "PageSettings",
            viewFnName: "view_page_settings",
            params: [],
            layoutIndices: [],
            ir: settingsEval,
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(plainCode);
    assert.ok(!plainCode.includes("_shortcut_sub"));
    assert.ok(!plainCode.includes("intercept_keystrokes"));
    assert.ok(!plainCode.includes("match_shortcut"));
  });

  test("emits track_node_bounds with live text when data-testid is present under devtools", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [name, setName] = useUiState("", "name");
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Button, { "data-testid": "submit-btn", children: "Save" }),
            jsx(Text, { "data-testid": "status-label", children: "Ready" }),
            jsx(Input, { "data-testid": "name-input", value: name, onChange: setName }),
            jsx(Container, { "data-testid": "panel-box", children: jsx(Text, { children: "Untagged" }) }),
          ],
        }),
      );
      return { root, ctx };
    });
    const tree = {
      appDir: "/tmp/draki-gpui-bounds/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          tsxPath: "app/page.tsx",
          ir: {
            version: 1 as const,
            kind: "page" as const,
            source: "app/page.tsx",
            root: evalRes.root,
            local_states: evalRes.ctx.localStates.decls,
          },
        },
      ],
    };
    const code = generateGpuiAppRs(tree, "/tmp/src/generated", { devtools: true });
    assertValidRustSyntax(code);
    assert.doesNotMatch(code, /\bfn undefined\b/);
    assert.match(
      code,
      /track_node_bounds\([\s\S]*?Some\("submit-btn"\),\s*"Button",\s*Some\(\("Save"\)\.to_string\(\)\)\)/,
    );
    assert.match(
      code,
      /track_node_bounds\([\s\S]*?Some\("status-label"\),\s*"Text",\s*Some\(\("Ready"\)\.to_string\(\)\)\)/,
    );
    assert.match(
      code,
      /track_node_bounds\([\s\S]*?Some\("name-input"\),\s*"Input",\s*Some\(\(AsRef::<str>::as_ref\(&state\.name\)\)\.to_string\(\)\)\)/,
    );
    assert.match(
      code,
      /track_node_bounds\([\s\S]*?Some\("panel-box"\),\s*"Container",\s*None\)/,
    );

    const prodCode = generateGpuiAppRs(tree, "/tmp/src/generated", { devtools: false });
    assertValidRustSyntax(prodCode);
    assert.doesNotMatch(prodCode, /track_node_bounds\(/);
  });

  test("binds router/theme_mode in layout-only title() and clones Input onSubmit messages outside Box::new", () => {
    const layoutEval = runWithEvalContext({}, (ctx) => {
      const route = useRoute();
      const theme = useTheme();
      useWindowTitle("Showcase · ", route.pathname, " (", theme.current, ")");
      const root = validateAndLowerNode(
        jsx(Container, { children: jsx(Container, { children: "slot-host" }) }),
      );
      return { root, ctx };
    });
    const pageEval = runWithEvalContext({}, (ctx) => {
      const [draft, setDraft] = useUiState("", "draft");
      const [, setItems] = useUiState(["seed"], "items");
      const root = validateAndLowerNode(
        jsx(Column, {
          children: jsx(Input, {
            value: draft,
            onChange: setDraft,
            onSubmit: batch(setItems.push(draft), setDraft.clear),
          }),
        }),
      );
      return { root, ctx };
    });

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-regression/app",
        layouts: [
          {
            segments: [],
            moduleName: "layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            viewFnName: "view_layout_root",
            params: [],
            slotNames: [],
            parallelSlotIndices: [],
            tsxPath: "app/layout.tsx",
            ir: {
              version: 1,
              kind: "layout",
              source: "app/layout.tsx",
              root: {
                tag: "Container",
                props: {},
                children: [{ kind: "node", node: { tag: "Slot", props: { name: { kind: "string", value: "children" } }, children: [] } }],
              },
              window_title: layoutEval.ctx.localStates.windowTitle,
            },
          },
        ],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [0],
            tsxPath: "app/page.tsx",
            ir: {
              version: 1,
              kind: "page",
              source: "app/page.tsx",
              root: pageEval.root,
              local_states: pageEval.ctx.localStates.decls,
            },
          },
        ],
      },
      "/tmp/src/generated",
    );

    assertValidRustSyntax(code);
    assert.match(
      code,
      /pub fn title\(&self\) -> String \{\s*let router = &self\.router;\s*let theme_mode = self\.theme_context\(\);\s*format!\("Showcase · \{\} \(\{\}\)", router\.pathname\(\), theme_mode\.as_str\(\)\)/,
    );
    assert.match(code, /let __draki_submit_msg = [\s\S]*?Some\(Box::new\(move \|app: &mut App/);
    assert.match(code, /app\.dispatch\(__draki_submit_msg\.clone\(\), window, cx\)/);
  });

  test("scopes auto-generated GPUI InputHost keys per route so sibling pages never collide", () => {
    const homeEval = runWithEvalContext({}, (ctx) => {
      const [draft, setDraft] = useUiState("", "draft");
      const root = validateAndLowerNode(
        jsx(Input, { value: draft, placeholder: "Home draft", onChange: setDraft }),
      );
      return { root, ctx };
    });
    const formsEval = runWithEvalContext({}, (ctx) => {
      const [name, setName] = useUiState("", "name");
      const root = validateAndLowerNode(
        jsx(Input, { value: name, placeholder: "Form name", onChange: setName }),
      );
      return { root, ctx };
    });

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-keys/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            tsxPath: "app/page.tsx",
            ir: {
              version: 1,
              kind: "page",
              source: "app/page.tsx",
              root: homeEval.root,
              local_states: homeEval.ctx.localStates.decls,
            },
          },
          {
            segments: [{ kind: "static", name: "forms" }],
            variantName: "Forms",
            moduleName: "page_forms",
            appMsgVariant: "PageForms",
            viewFnName: "view_page_forms",
            params: [],
            layoutIndices: [],
            tsxPath: "app/forms/page.tsx",
            ir: {
              version: 1,
              kind: "page",
              source: "app/forms/page.tsx",
              root: formsEval.root,
              local_states: formsEval.ctx.localStates.decls,
            },
          },
        ],
      },
      "/tmp/src/generated",
    );

    assertValidRustSyntax(code);
    const keys = [...code.matchAll(/inputs\.ensure_input\("([^"]+)"/g)].map((m) => m[1]);
    assert.equal(keys.length, 2);
    assert.notEqual(keys[0], keys[1], `expected distinct InputHost keys across routes, got ${JSON.stringify(keys)}`);
    assert.ok(keys[0]!.includes("page_home"));
    assert.ok(keys[1]!.includes("page_forms"));
  });
});
