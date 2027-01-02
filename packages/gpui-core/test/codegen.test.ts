import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import {
  Button,
  Column,
  ComboBox,
  Container,
  Divider,
  For,
  Grid,
  Image,
  Input,
  Link,
  Lottie,
  Markdown,
  Modal,
  Motion,
  MouseArea,
  PaneGrid,
  Progress,
  QrCode,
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
  resolveCodeMapOutputPath,
  TextEditor,
  Tooltip,
  batch,
  blur,
  clipboard,
  createContractAction,
  createContractModelProxy,
  dialog,
  focus,
  focusNext,
  focusPrevious,
  localLottie,
  navigate,
  notify,
  opener,
  pluginEffect,
  runWithEvalContext,
  screenshot,
  setActiveStylePlugin,
  snapToEnd,
  structSchema,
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
  type BoolExpr,
  type ListExpr,
  type NumExpr,
  type RustContractSpec,
  type StrExpr,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { clearRegisteredLotties } from "../../core/src/lottie/bake.ts";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { GpuiMarkdown, generateGpuiAppRs, gpui, gpuiTarget } from "../src/index.ts";
import { emitIrExpr } from "../src/emit/expr.ts";
import { estimateIrNodeWeight, shouldBoxStateUnit } from "../src/emit/outline.ts";
import { AutoMessageCollector } from "../src/state_emit.ts";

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

function sliceRustSection(code: string, startMarker: string, endMarker: string): string {
  const start = code.indexOf(startMarker);
  assert.ok(start >= 0, `Missing start marker: ${JSON.stringify(startMarker)}`);
  const end = code.indexOf(endMarker, start + startMarker.length);
  assert.ok(
    end > start,
    `Missing end marker ${JSON.stringify(endMarker)} after ${JSON.stringify(startMarker)}`,
  );
  return code.slice(start, end);
}

function sliceRustFrom(code: string, startMarker: string): string {
  const start = code.indexOf(startMarker);
  assert.ok(start >= 0, `Missing start marker: ${JSON.stringify(startMarker)}`);
  return code.slice(start);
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
    assert.match(rawCode, /pub fn run\(\)\s*\{\s*Self::builder\(\)\.run\(\);\s*\}/);
    assert.ok(!rawCode.includes("draki_gpui_core::run_app("));
    assert.ok(rawCode.includes("draki_gpui_core::apply_theme"));
    assert.ok(rawCode.includes("draki_gpui_core::TextBuffer"));
    assert.ok(rawCode.includes("draki_gpui_core::render_markdown"));
    assert.ok(rawCode.includes("gpui_component::input::Input::new"));
    assert.ok(rawCode.includes("gpui_component::input::Textarea::new"));
    assert.ok(rawCode.includes("gpui_component::switch::Switch::new"));
    assert.ok(rawCode.includes("gpui_component::progress::Progress::new"));
    assert.ok(rawCode.includes("gpui_component::separator::Separator::horizontal()"));
    assert.ok(rawCode.includes("gpui_component::h_resizable("));
    assert.ok(rawCode.includes("draki_gpui_core::static_svg("));
    assert.ok(
      rawCode.includes(
        ".flex_shrink_0().text_color(gpui_component::ActiveTheme::theme(&**cx).foreground)",
      ),
    );

    // Semantic verification of widgets, routing, batch actions, and draki_ops
    assert.ok(rawCode.includes("draki_ops::filter_ref("));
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
    assert.ok(code.includes("self.dispatch_inner(msg, None, cx);"));
    assert.ok(
      code.includes("draki_gpui_core::sync_system_theme(window.as_deref_mut(), cx)"),
    );
    assert.ok(code.includes("draki_gpui_core::current_theme_preference()"));
    assert.ok(code.includes("draki_gpui_core::set_current_theme_preference(self.theme_pref);"));
    // Backwards-compatible entry points preserved; App::run delegates cleanly to AppBuilder::run
    assert.match(code, /pub fn run\(\)\s*\{\s*Self::builder\(\)\.run\(\);\s*\}/);
    assert.ok(!code.includes("draki_gpui_core::run_app("));
    assert.ok(code.includes("pub fn new() -> (Self, GpuiEffect<AppMessage>)"));

    // All 6 declarative plugin_effect emissions & correlation-ID result matching (no `let _ = on_result;`)
    assert.ok(code.includes("GpuiEffect::PluginEffect {"));
    assert.ok(!code.includes("let _ = on_result;"));
    assert.ok(code.includes("static __DRAKI_NEXT_PLUGIN_REQUEST_ID: std::sync::atomic::AtomicU64"));
    assert.ok(code.includes("struct __DrakiPendingPluginResult"));

    const extractCorrBody = sliceRustSection(
      code,
      "fn __draki_extract_plugin_correlation_id(payload: &str) -> Option<String>",
      "fn __draki_match_pending_plugin_result(",
    );
    assert.ok(extractCorrBody.includes("draki_runtime::extract_plugin_correlation_id(payload)"));

    const matchPendingBody = sliceRustSection(
      code,
      "fn __draki_match_pending_plugin_result(",
      "fn __draki_json_string(",
    );
    assert.match(
      matchPendingBody,
      /if let Some\(req_id\) = __draki_extract_plugin_correlation_id\(&reply\.payload\)\s*\{\s*return pending\s*\.iter\(\)\s*\.position\(\|entry\| entry\.id == req_id && entry\.plugin == reply\.plugin\);\s*\}/,
    );
    assert.ok(
      matchPendingBody.includes(
        "draki_runtime::plugin_event_matches_command(&reply.kind, &entry.command)",
      ),
    );

    const handleCmdBody = sliceRustSection(code, "pub fn handle_host_command(", "pub fn dispatch(");
    assert.match(
      handleCmdBody,
      /if __draki_is_plugin_result_kind\(&reply\.kind\)\s*\{\s*__draki_match_pending_plugin_result\(&self\.pending_plugin_results, &reply\)\.map\(\|idx\|\s*\{\s*let entry = self\.pending_plugin_results\.remove\(idx\);\s*\(entry\.callback\)\(__draki_parse_plugin_result_payload\(&reply\.payload\)\)\s*\}\)\s*\}\s*else if __draki_is_plugin_error_kind\(&reply\.kind\)\s*\{\s*if let Some\(idx\) = __draki_match_pending_plugin_result\(&self\.pending_plugin_results, &reply\)\s*\{\s*let _ = self\.pending_plugin_results\.remove\(idx\);\s*\}\s*None\s*\}/,
    );

    const newInnerBody = sliceRustSection(code, "fn new_inner(", "pub fn window_label(");
    assert.ok(newInnerBody.includes("pending_plugin_results: Vec::new(),"));

    const runEffectBody = sliceRustSection(code, "fn run_effect(", "pub fn run()");
    assert.match(
      runEffectBody,
      /let req_id = draki_runtime::extract_plugin_correlation_id\(&event\.payload\)\s*\.unwrap_or_else\(__draki_next_plugin_request_id\);/,
    );
    assert.match(
      runEffectBody,
      /if self\.pending_plugin_results\.len\(\) >= __DRAKI_MAX_PENDING_PLUGIN_RESULTS\s*\{\s*self\.pending_plugin_results\.remove\(0\);\s*\}/,
    );
    assert.match(
      runEffectBody,
      /self\.pending_plugin_results\.push\(__DrakiPendingPluginResult\s*\{\s*id:\s*req_id,\s*plugin:\s*event\.plugin\.clone\(\),\s*command:\s*event\.kind\.clone\(\),\s*callback:\s*cb,?\s*\}\);/,
    );
    assert.ok(runEffectBody.includes("self.notify_lifecycle_event(&SystemEvent::Plugin(event))"));
    assert.ok(code.includes("fn __draki_is_plugin_error_kind(kind: &str) -> bool"));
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
      /draki_gpui_core::PluginEvent::new\(\s*"custom",\s*"ping",\s*format!\("\{\}\\n\{\}",\s*"123",\s*"true"\),?\s*\)/,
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
    assert.ok(punctuatedAndExhaustiveRaw.includes("&self.md"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("&self.qr"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.ed.text()"));
    assert.ok(punctuatedAndExhaustiveRaw.includes('self.tags.join(",")'));
    assert.ok(punctuatedAndExhaustiveRaw.includes('self.opts.join(",")'));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.ratio"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.flag"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.num"));
    assert.ok(punctuatedAndExhaustiveRaw.includes("self.flt"));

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
    assert.ok(!code.includes("DRAKI_DEVTOOLS_BUILD_ID"));
    assert.ok(!code.includes("DRAKI_DEVTOOLS_MANIFEST_JSON"));
    assert.ok(!code.includes("GpuiDevTools"));
    assert.ok(!code.includes("apply_devtools_style"));
    assert.ok(!code.includes("track_node_if_active"));
    assert.ok(!code.includes("devtools_hub"));
    assert.ok(!code.includes("start_devtools_poller"));
    assert.ok(!code.includes("wrap_root_with_recorder"));
    assert.ok(!code.includes("sync_recorder"));
  });

  test("devtools: true instruments build_id, sidecar CodeMap, dormant gates, GpuiDevTools bridge, command poller, action log, and loop-safe numeric IDs", () => {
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

    const prevIncludeAbs = process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
    delete process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
    let files: ReturnType<ReturnType<typeof gpui>["emitAppRouter"]>;
    try {
      const target = gpui({ outDir: "./src/generated", format: false });
      files = target.emitAppRouter(tree, {
        projectDir: "/tmp/draki-gpui-dt",
        devtools: true,
      });
    } finally {
      if (prevIncludeAbs !== undefined) {
        process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS = prevIncludeAbs;
      }
    }
    assert.equal(files.length, 2);
    const code = String(files[0]!.content);
    const codemapFile = files[1]!;
    assert.equal(codemapFile.path, resolveCodeMapOutputPath("/tmp/draki-gpui-dt", "gpui"));
    assertValidRustSyntax(code);

    // Compact build_id constant embedded; full manifest JSON is stripped from binary into sidecar CodeMap.
    assert.ok(!code.includes("DRAKI_DEVTOOLS_MANIFEST_JSON"));
    const buildIdMatch = code.match(/const DRAKI_DEVTOOLS_BUILD_ID: u64 = 0x([0-9a-f]{16})_u64;/);
    assert.ok(buildIdMatch, "expected deterministic 64-bit hex DRAKI_DEVTOOLS_BUILD_ID literal");
    const codemapJson = String(codemapFile.content);
    assert.ok(!codemapJson.includes('"absFile"'), "sidecar CodeMap must strip host absFile paths by default");
    const parsedCodeMap = JSON.parse(codemapJson);
    assert.equal(parsedCodeMap.version, 1);
    assert.equal(parsedCodeMap.engine, "gpui");
    assert.equal(parsedCodeMap.buildId, buildIdMatch[1]);
    assert.equal(parsedCodeMap.routes.length, 1);
    assert.equal(parsedCodeMap.routes[0].source, "app/page.tsx");
    assert.deepEqual(parsedCodeMap.routes[0].layoutIds, ["Root"]);
    assert.ok(parsedCodeMap.nodes.some((el: { id: string; uid: number }) => el.id === "page:Home#0" && el.uid >= 1));
    assert.ok(parsedCodeMap.nodes.some((el: { id: string; uid: number }) => el.id === "layout:Root#0" && el.uid >= 1));
    const scrollNode = parsedCodeMap.nodes.find((el: { tag: string }) => el.tag === "ScrollArea");
    assert.ok(scrollNode?.clipChildren === true, "ScrollArea must mark clipChildren: true in CodeMap");
    assert.match(
      code,
      new RegExp(
        `__draki_dt_node\\(\\s*devtools_active,[\\s\\S]*?,\\s*${scrollNode.uid},\\s*None,\\s*"ScrollArea",\\s*true,\\s*devtools_hub\\s*\\)`,
      ),
    );
    assert.ok(
      parsedCodeMap.nodes.every((el: { source?: { absFile?: string } }) => el.source?.absFile === undefined),
      "sidecar CodeMap must strip host source.absFile paths by default",
    );

    // gpui({ devtools: false }) overrides ctx.devtools: true and omits CodeMap + build_id.
    const disabledFiles = gpui({
      outDir: "./src/generated",
      format: false,
      devtools: false,
    }).emitAppRouter(tree, {
      projectDir: "/tmp/draki-gpui-dt",
      devtools: true,
    });
    assert.equal(disabledFiles.length, 1);
    assert.ok(!String(disabledFiles[0]!.content).includes("DRAKI_DEVTOOLS_BUILD_ID"));

    // Runtime bridge, poller, dormant sync/dispatch guards, and action recording (attached on ALL windows)
    assert.ok(code.includes("devtools: draki_gpui_core::devtools::GpuiDevTools,"));
    assert.ok(
      code.includes(
        "draki_gpui_core::devtools::GpuiDevTools::with_build_id(&last_title, DRAKI_DEVTOOLS_BUILD_ID)",
      ),
    );
    assert.ok(
      code.includes(
        "draki_gpui_core::devtools::GpuiDevTools::attach_shared_with_build_id(&last_title, DRAKI_DEVTOOLS_BUILD_ID)",
      ),
    );
    assert.ok(code.includes("fn sync_devtools(&self)"));
    assert.ok(code.includes("fn sync_devtools_window(&self, window: &gpui::Window)"));
    assert.ok(code.includes("if !self.devtools_hub.is_active() {"));
    assert.ok(code.includes("fn start_devtools_poller("));
    assert.ok(code.includes("std::time::Duration::from_millis(50)"));
    assert.ok(code.includes("app.devtools_hub.drain_commands_for_window(&app.window_label)"));
    assert.ok(code.includes("self.devtools_hub.register_live_poller()"));
    assert.ok(code.includes("app.start_devtools_poller(window, cx);"));
    assert.ok(!code.includes("if app.devtools.is_some()"));
    assert.ok(
      code.includes(
        "app.devtools.sync_recorder_for_window(window, &app.window_label, &app.last_title)",
      ),
    );
    assert.ok(
      code.includes(
        "app.devtools.capture_gpu_frame_for_window_if_due(window, &app.window_label)",
      ),
    );
    assert.ok(
      code.includes(
        "app.devtools.fulfill_screenshot_requests(window, &app.window_label, &app.last_title)",
      ),
    );
    assert.ok(code.includes("draki_gpui_core::devtools::map_command(cmd)"));
    assert.ok(code.includes("draki_gpui_core::recorder::inject_input(window, cx, input_ev)"));
    assert.ok(code.includes("draki_gpui_core::recorder::inject_click_node("));
    assert.ok(code.includes("draki_gpui_core::recorder::inject_type_into_node("));
    assert.ok(code.includes("GpuiDevToolsAction::FocusWindow"));
    assert.ok(code.includes("GpuiDevToolsAction::CloseWindow"));
    assert.ok(code.includes("GpuiDevToolsAction::FocusInput(id)"));
    assert.ok(
      code.includes(
        "draki_gpui_core::recorder::wrap_root_with_recorder_for_window(",
      ),
    );
    assert.ok(code.includes("std::time::Instant::now()"));
    assert.ok(code.includes("self.devtools.hub().record_action("));
    assert.ok(code.includes("self.devtools_hub.upsert_window_info("));
    assert.ok(code.includes("self.devtools_hub.update_router("));
    assert.ok(code.includes("self.devtools_hub.update_theme("));
    assert.ok(code.includes("self.devtools_hub.update_state("));
    assert.ok(
      code.includes("RouterMessage::Jump(index) => self.router.jump_to_checked(index).did_navigate()"),
    );

    // View instrumentation: single frame-entry devtools_active gate, apply_devtools_style_uid,
    // full-tree track_node_if_active, and zero-alloc numeric debug element IDs.
    assert.ok(
      code.includes("devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub"),
    );
    assert.ok(code.includes("let devtools_active = devtools_hub.is_active();"));
    assert.ok(code.includes("apply_devtools_style_uid as __dt_sty"));
    assert.ok(code.includes("track_node_if_active as __dt_track_dyn"));
    assert.ok(code.includes("__dt_sty(") || code.includes("__dt_sty_mut("));
    assert.match(code, /__dt_id\(\d+\)/);
    // Inside <For>, sibling Row/Button IDs and loop keys carry the runtime loop index.
    assert.match(code, /__dt_lid\(\d+,\s*index\)/);
    assert.match(code, /\|\| Some\(format!\("\{\}", index\)\)/);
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
      code.includes('gpui::StyledText::new("中文 Home").with_highlights([(7usize..11usize,'),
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
    assert.match(code, /let mut __draki_txt = String::with_capacity\(\d+usize\);/);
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
    assert.match(code, /\.accessory\(false\)/);
    assert.match(code, /pub fn run\(\)\s*\{\s*Self::builder\(\)\.run\(\);\s*\}/);
    const bwcBody = sliceRustSection(code, "pub fn build_window_config(&self)", "pub fn run(self)");
    assert.ok(!bwcBody.includes("AppState::"));
    assert.ok(!bwcBody.includes("on_mount"));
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
    assert.match(code, /\.with_debug_id\("u:2"\)/);
    assert.match(code, /\.with_debug_id\("u:3"\)/);
    assert.doesNotMatch(code, /page:Home#/);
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
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"close",\s*format!\(\s*"\{\{\\"label\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),?\s*\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"close_all",\s*String::new\(\),?\s*\),\s*on_result:\s*Some\(Box::new\(Message::PluginResultStatus\)\)/,
    );
    assert.match(
      code,
      /event:\s*draki_gpui_core::PluginEvent::new\(\s*"multi-window",\s*"focus",\s*format!\(\s*"\{\{\\"label\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),?\s*\),?\s*\),\s*on_result:\s*None/,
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
    const renderNotFoundBlock = sliceRustSection(code, "fn render_not_found(", "\n}\n");
    const docsNotFoundIdx = renderNotFoundBlock.indexOf("view_not_found_docs(");
    const fallback404Idx = renderNotFoundBlock.indexOf("404 — Page Not Found");
    assert.ok(docsNotFoundIdx > 0 && fallback404Idx > docsNotFoundIdx);
    assert.match(renderNotFoundBlock, /!__draki_segments\.is_empty\(\)\s*&&\s*__draki_segments\[0\] == "docs"/);

    // Dashboard (inside (app) group) gets group layout + group error > loading precedence
    const renderBlock = sliceRustSection(code, "impl gpui::Render for App", "fn render_not_found(");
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
      /RouterMessage::SetLoading\(loading\)\s*=>\s*\{\s*if self\.router\.is_loading\(\) != loading \{\s*self\.router\.set_loading\(loading\);\s*__draki_mark_dirty\(\);\s*\}\s*false\s*\}/,
    );
    assert.match(
      code,
      /RouterMessage::SetError\(err\)\s*=>\s*\{\s*if self\.router\.error\(\) != err\.as_deref\(\) \{\s*self\.router\.set_error\(err\);\s*__draki_mark_dirty\(\);\s*\}\s*false\s*\}/,
    );
    assert.match(
      code,
      /RouterMessage::ClearError\s*=>\s*\{\s*if self\.router\.error\(\)\.is_some\(\) \{\s*self\.router\.clear_error\(\);\s*__draki_mark_dirty\(\);\s*\}\s*false\s*\}/,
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

    const nfBlock = sliceRustSection(code, "fn render_not_found(", "\n}\n");
    assert.match(nfBlock, /let __draki_param_org = __draki_segments\[1\];/);
    assert.ok(nfBlock.includes("NotFoundOrgsOrgParams { org: __draki_param_org }"));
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

    const nfBlock = sliceRustSection(code, "fn render_not_found(", "\n}\n");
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

    // Negative control: app without shortcuts does not register intercept_keystrokes or match_shortcut,
    // yet STILL runs InputHost frame begin/end pruning on every render frame.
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
    assert.ok(!plainCode.includes("_shortcut_activation_sub"));
    assert.ok(!plainCode.includes("_shortcut_focus_sub"));
    assert.ok(!plainCode.includes("_shortcut_focus_out_sub"));
    assert.ok(!plainCode.includes("shortcut_focus"));
    assert.ok(!plainCode.includes("held_shortcut_keys"));
    assert.ok(!plainCode.includes("shortcut_consumed_keydown"));
    assert.ok(!plainCode.includes("intercept_keystrokes"));
    assert.ok(!plainCode.includes("capture_key_down"));
    assert.ok(!plainCode.includes("capture_key_up"));
    assert.ok(!plainCode.includes("on_modifiers_changed"));
    assert.ok(!plainCode.includes("match_shortcut"));
    assert.ok(plainCode.includes("self.inputs.begin_frame();"));
    assert.ok(plainCode.includes("let _ = self.inputs.end_frame();"));
  });

  test("hardens GPUI shortcut repeat tracking, capture-phase consumption, window/focus resets, and outermost recorder ordering", () => {
    const pageEval = runWithEvalContext({}, (ctx) => {
      const [hits, setHits] = useUiState(0, "hits");
      useShortcut("CmdOrCtrl+K", setHits.inc(1));
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: hits })),
      };
    });

    const shortcutTree: AppIrTree = {
      appDir: "/tmp/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: pageEval,
        },
      ],
    };

    const code = generateGpuiAppRs(shortcutTree, "/tmp/src/generated", { devtools: true });
    assertValidRustSyntax(code);

    // Exact shortcut fields on struct App
    const appStructBlock = sliceRustSection(code, "pub struct App {", "impl App {");
    assert.ok(appStructBlock.includes("shortcut_focus: gpui::FocusHandle,"));
    assert.ok(
      appStructBlock.includes(
        "held_shortcut_keys: std::collections::HashMap<draki_gpui_core::KeyCode, draki_gpui_core::ShortcutModifiers>,",
      ),
    );
    assert.ok(appStructBlock.includes("shortcut_consumed_keydown: bool,"));
    assert.ok(appStructBlock.includes("pending_bubble_shortcut: Option<AppMessage>,"));
    assert.ok(appStructBlock.includes("_shortcut_sub: gpui::Subscription,"));
    assert.ok(appStructBlock.includes("_shortcut_bubble_sub: gpui::Subscription,"));
    assert.ok(appStructBlock.includes("_shortcut_activation_sub: gpui::Subscription,"));
    assert.ok(appStructBlock.includes("_shortcut_focus_sub: gpui::Subscription,"));
    assert.ok(appStructBlock.includes("_shortcut_focus_out_sub: gpui::Subscription,"));

    // Accurate (KeyCode, ShortcutModifiers) repeat tracking, capture vs bubble split, and safe focus restoration in App::new_inner
    const newInnerBlock = sliceRustSection(code, "fn new_inner(", "pub fn window_label(");
    assert.match(
      newInnerBlock,
      /let shortcut_focus = cx\.focus_handle\(\)\.tab_stop\(false\);\s*window\.focus\(&shortcut_focus, cx\);/,
    );
    const interceptBlock = sliceRustSection(
      newInnerBlock,
      "cx.intercept_keystrokes(",
      "let _shortcut_bubble_sub =",
    );
    assert.match(
      interceptBlock,
      /let Some\(mut key_event\) = draki_gpui_core::shortcut::keystroke_to_shortcut_event\(&ev\.keystroke, false\) else \{\s*let needs_reset = \{\s*let app = entity\.read\(cx\);\s*app\.shortcut_consumed_keydown \|\| app\.pending_bubble_shortcut\.is_some\(\)\s*\};\s*if needs_reset \{\s*entity\.update\(cx, \|app, _cx\| \{\s*app\.shortcut_consumed_keydown = false;\s*app\.pending_bubble_shortcut = None;\s*\}\);\s*\}\s*return;\s*\};\s*if !__draki_is_declared_shortcut\(key_event\.shortcut\) \{\s*let needs_reset = \{\s*let app = entity\.read\(cx\);\s*app\.shortcut_consumed_keydown \|\| app\.pending_bubble_shortcut\.is_some\(\)\s*\};\s*if needs_reset \{\s*entity\.update\(cx, \|app, _cx\| \{\s*app\.shortcut_consumed_keydown = false;\s*app\.pending_bubble_shortcut = None;\s*\}\);\s*\}\s*return;\s*\}\s*let \(matched, should_capture\) = entity\.update\(/,
    );
    assert.match(
      interceptBlock,
      /let prev_mods = app\s*\.held_shortcut_keys\s*\.insert\(key_event\.shortcut\.key\(\), key_event\.shortcut\.modifiers\(\)\);\s*let is_repeat = prev_mods == Some\(key_event\.shortcut\.modifiers\(\)\);\s*key_event\.repeat = is_repeat;\s*let input_focused = app\.inputs\.has_focused_input\(window, cx\);\s*let matched = app\.state\.match_shortcut\(key_event, input_focused\);\s*let should_capture = matched\.is_some\(\)\s*&& app\.state\.should_capture_shortcut\(key_event, input_focused\);\s*app\.shortcut_consumed_keydown = should_capture;/,
    );
    assert.match(
      interceptBlock,
      /if let Some\(msg\) = matched \{\s*if should_capture \{\s*cx\.stop_propagation\(\);[\s\S]*?\} else \{\s*entity\.update\(cx, \|app, _cx\| \{\s*app\.pending_bubble_shortcut = Some\(msg\);\s*\}\);\s*\}\s*\}/,
    );
    assert.match(
      newInnerBlock,
      /let _shortcut_bubble_sub = cx\.observe_keystrokes\(move \|this, ev, window, cx\| \{\s*if window\.window_handle\(\)\.window_id\(\) != __shortcut_window_id \{\s*return;\s*\}\s*if let Some\(msg\) = this\.pending_bubble_shortcut\.take\(\)\s*&& ev\.action\.is_none\(\)/,
    );

    // Window deactivation clears held keys; focus_lost preserves held keys across transient focus loss; focus_out only clears on external portal focus
    assert.match(
      newInnerBlock,
      /cx\.observe_window_activation\(window,\s*\|this,\s*window,\s*_cx\|\s*\{\s*if !window\.is_window_active\(\)\s*\{\s*this\.held_shortcut_keys\.clear\(\);\s*this\.shortcut_consumed_keydown = false;\s*this\.pending_bubble_shortcut = None;\s*\}\s*\}\)/,
    );
    const focusLostBlock = sliceRustSection(
      newInnerBlock,
      "cx.on_focus_lost(",
      "let _shortcut_focus_out_sub =",
    );
    assert.match(
      focusLostBlock,
      /this\.shortcut_consumed_keydown = false;\s*this\.pending_bubble_shortcut = None;\s*if window\.focused\(cx\)\.is_none\(\)\s*&& let Some\(target\) = window\.focus_lost_restore_target\(cx\)\s*&& this\.shortcut_focus\.contains\(&target, window\)\s*\{\s*window\.focus\(&target, cx\);\s*window\.defer\(cx, \|window, _\| window\.refresh\(\)\);\s*\}/,
    );
    assert.ok(!focusLostBlock.includes("this.held_shortcut_keys.clear()"));
    assert.ok(!focusLostBlock.includes("window.focus(&this.shortcut_focus, cx)"));
    assert.match(
      newInnerBlock,
      /cx\.on_focus_out\(&shortcut_focus,\s*window,\s*\|this,\s*_ev,\s*window,\s*cx\|\s*\{\s*this\.shortcut_consumed_keydown = false;\s*this\.pending_bubble_shortcut = None;\s*if window\.focused\(cx\)\.is_some\(\) && !this\.shortcut_focus\.contains_focused\(window, cx\)\s*\{\s*this\.held_shortcut_keys\.clear\(\);\s*\}\s*\}\)/,
    );

    // DevTools enabled: focus handle sits INSIDE the per-window recorder while capture handlers sit OUTSIDE it.
    const renderBlock = sliceRustSection(code, "impl gpui::Render for App", "fn render_not_found(");
    const endFrameIdx = renderBlock.indexOf("let _ = self.inputs.end_frame();");
    const trackFocusIdx = renderBlock.indexOf(".track_focus(&self.shortcut_focus)");
    const recorderIdx = renderBlock.indexOf("wrap_root_with_recorder_for_window(");
    const captureDownIdx = renderBlock.indexOf(".capture_key_down(");
    const captureUpIdx = renderBlock.indexOf(".capture_key_up(");
    const modsChangedIdx = renderBlock.indexOf(".on_modifiers_changed(");
    assert.ok(
      endFrameIdx > 0 &&
        trackFocusIdx > endFrameIdx &&
        recorderIdx > trackFocusIdx &&
        captureDownIdx > recorderIdx,
    );
    assert.ok(captureUpIdx > captureDownIdx && modsChangedIdx > captureUpIdx);

    const captureDownBlock = sliceRustSection(renderBlock, ".capture_key_down(", ".capture_key_up(");
    assert.match(
      captureDownBlock,
      /if this\.shortcut_consumed_keydown\s*\{\s*this\.shortcut_consumed_keydown = false;\s*cx\.stop_propagation\(\);\s*window\.prevent_default\(\);\s*\}/,
    );
    const captureUpBlock = sliceRustSection(renderBlock, ".capture_key_up(", ".on_modifiers_changed(");
    assert.match(
      captureUpBlock,
      /draki_gpui_core::shortcut::keystroke_shortcut_key\(&ev\.keystroke\)[\s\S]*?this\.held_shortcut_keys\.remove\(&code\);/,
    );
    const modsChangedBlock = sliceRustSection(renderBlock, ".on_modifiers_changed(", ".child(root_el)");
    assert.match(
      modsChangedBlock,
      /this\.held_shortcut_keys\s*\.retain\(\|_, held_mods\| active_mods\.contains\(\*held_mods\)\);/,
    );

    // DevTools disabled: single .track_focus on outer div right before .capture_key_down, no wrap_root_with_recorder
    const noDtCode = generateGpuiAppRs(shortcutTree, "/tmp/src/generated", { devtools: false });
    assertValidRustSyntax(noDtCode);
    const noDtRender = sliceRustSection(noDtCode, "impl gpui::Render for App", "fn render_not_found(");
    assert.ok(!noDtRender.includes("wrap_root_with_recorder"));
    const trackFocusMatches = noDtRender.match(/\.track_focus\(&self\.shortcut_focus\)/g) ?? [];
    assert.equal(trackFocusMatches.length, 1);
    const noDtTrackIdx = noDtRender.indexOf(".track_focus(&self.shortcut_focus)");
    const noDtCaptureDownIdx = noDtRender.indexOf(".capture_key_down(");
    assert.ok(noDtTrackIdx > 0 && noDtCaptureDownIdx > noDtTrackIdx);
  });

  test("emits dynamic layout useParams() in useShortcut, route-aware LayoutStates (incl. Default-only, static route & sibling group isolation), and route param hygiene", () => {
    const orgLayoutEval = runWithEvalContext({ allowedParams: ["org"] }, (ctx) => {
      const params = useParams<{ org: string }>();
      const [pinned, setPinned] = useUiState(false, "pinned");
      const [expected] = useUiState("acme", "expected");
      useShortcut("CmdOrCtrl+O", setPinned.toggle, { when: expected.eq(params.org) });
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Button, { onClick: clipboard.write(params.org), children: "Copy" }),
            jsx(Text, { children: pinned.select("yes", "no") }),
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "children" },
              rawChildren: [],
            },
          ],
        }),
        { allowSlot: true, expectedSlots: ["children"] },
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/(admin)/orgs/[org]/layout.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root,
      };
    });

    const publicOrgLayoutEval = runWithEvalContext({ allowedParams: ["org"] }, (ctx) => {
      const params = useParams<{ org: string }>();
      const [expanded, setExpanded] = useUiState(false, "expanded");
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Button, { onClick: setExpanded.toggle, children: params.org }),
            jsx(Text, { children: expanded.select("open", "closed") }),
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "children" },
              rawChildren: [],
            },
          ],
        }),
        { allowSlot: true, expectedSlots: ["children"] },
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/(public)/orgs/[org]/layout.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const orgContract: RustContractSpec = {
      rsPath: "/tmp/app/(admin)/orgs/[org]/layout.rs",
      genTsPath: "/tmp/app/(admin)/orgs/[org]/layout.gen.ts",
      structName: "OrgLayoutData",
      messageName: "Message",
      hasNewConstructor: true,
      fields: [
        { name: "title", rustType: "String", tsType: "string", autoToggle: false, autoSet: false },
      ],
      methods: [{ name: "load", kind: "action", params: [], onMount: true }],
      enums: [],
    };

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [
          {
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            fsSegments: [
              { kind: "group", name: "admin" },
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            tsxPath: "/tmp/app/(admin)/orgs/[org]/layout.tsx",
            rsPath: "/tmp/app/(admin)/orgs/[org]/layout.rs",
            contract: orgContract,
            moduleName: "layout_orgs_org",
            fieldName: "orgs_org",
            appMsgVariant: "LayoutOrgsOrg",
            viewFnName: "view_layout_orgs_org",
            params: ["org"],
            slotNames: [],
            parallelSlotIndices: [],
            ir: orgLayoutEval,
          },
          {
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            fsSegments: [
              { kind: "group", name: "public" },
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            tsxPath: "/tmp/app/(public)/orgs/[org]/layout.tsx",
            moduleName: "layout_public_orgs_org",
            fieldName: "public_orgs_org",
            appMsgVariant: "LayoutPublicOrgsOrg",
            viewFnName: "view_layout_public_orgs_org",
            params: ["org"],
            slotNames: [],
            parallelSlotIndices: [],
            ir: publicOrgLayoutEval,
          },
        ],
        parallelSlots: [],
        notFoundEntries: [
          {
            kind: "not_found",
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "static", name: "special" },
            ],
            fsSegments: [
              { kind: "static", name: "orgs" },
              { kind: "static", name: "special" },
            ],
            tsxPath: "/tmp/app/orgs/special/not-found.tsx",
            moduleName: "not_found_orgs_special",
            fieldName: "not_found_orgs_special",
            appMsgVariant: "NotFoundOrgsSpecial",
            viewFnName: "view_not_found_orgs_special",
            params: [],
            layoutIndices: [],
            ir: {
              version: 1,
              kind: "page",
              source: "app/orgs/special/not-found.tsx",
              root: validateAndLowerNode(jsx(Text, { children: "Special Org 404" })),
            },
          },
          {
            kind: "not_found",
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            fsSegments: [
              { kind: "group", name: "admin" },
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            tsxPath: "/tmp/app/(admin)/orgs/[org]/not-found.tsx",
            moduleName: "not_found_orgs_org",
            fieldName: "not_found_orgs_org",
            appMsgVariant: "NotFoundOrgsOrg",
            viewFnName: "view_not_found_orgs_org",
            params: ["org"],
            layoutIndices: [0],
            ir: {
              version: 1,
              kind: "page",
              source: "app/(admin)/orgs/[org]/not-found.tsx",
              root: validateAndLowerNode(jsx(Text, { children: "Org 404" })),
            },
          },
        ],
        pages: [
          {
            segments: [{ kind: "static", name: "about" }],
            fsSegments: [{ kind: "static", name: "about" }],
            tsxPath: "/tmp/app/about/page.tsx",
            variantName: "About",
            moduleName: "page_about",
            appMsgVariant: "PageAbout",
            viewFnName: "view_page_about",
            params: [],
            layoutIndices: [],
            ir: {
              version: 1,
              kind: "page",
              source: "app/about/page.tsx",
              root: validateAndLowerNode(jsx(Text, { children: "About" })),
            },
          },
          {
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
              { kind: "static", name: "settings" },
            ],
            fsSegments: [
              { kind: "group", name: "admin" },
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
              { kind: "static", name: "settings" },
            ],
            tsxPath: "/tmp/app/(admin)/orgs/[org]/settings/page.tsx",
            variantName: "OrgsOrgSettings",
            moduleName: "page_orgs_org_settings",
            appMsgVariant: "PageOrgsOrgSettings",
            viewFnName: "view_page_orgs_org_settings",
            params: ["org"],
            layoutIndices: [0],
            ir: {
              version: 1,
              kind: "page",
              source: "app/(admin)/orgs/[org]/settings/page.tsx",
              root: validateAndLowerNode(jsx(Text, { children: "Settings" })),
            },
          },
          {
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
              { kind: "static", name: "public" },
            ],
            fsSegments: [
              { kind: "group", name: "public" },
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
              { kind: "static", name: "public" },
            ],
            tsxPath: "/tmp/app/(public)/orgs/[org]/public/page.tsx",
            variantName: "OrgsOrgPublic",
            moduleName: "page_orgs_org_public",
            appMsgVariant: "PageOrgsOrgPublic",
            viewFnName: "view_page_orgs_org_public",
            params: ["org"],
            layoutIndices: [1],
            ir: {
              version: 1,
              kind: "page",
              source: "app/(public)/orgs/[org]/public/page.tsx",
              root: validateAndLowerNode(jsx(Text, { children: "Public" })),
            },
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(code);

    // 1. Dynamic layout shortcut helper takes params: LayoutOrgsOrgParams<'_>, unwraps Option state, and reads params.org
    const helperBlock = sliceRustSection(
      code,
      "fn match_layout_orgs_org_shortcut(",
      "fn match_not_found_shortcut(",
    );
    assert.match(
      helperBlock,
      /fn match_layout_orgs_org_shortcut\(\s*&self,\s*params: LayoutOrgsOrgParams<'_>,\s*event: draki_runtime::shortcut::ShortcutKeyEvent,\s*input_focused: bool,?\s*\) -> Option<AppMessage>/,
    );
    assert.match(
      helperBlock,
      /let Some\(__layout_entry\) = &self\.layouts\.orgs_org else \{\s*return None;\s*\};\s*let state = &__layout_entry\.state;/,
    );
    assert.ok(helperBlock.includes("params.org"));

    // 2. match_shortcut binds __param_org for OrgsOrgSettings, and EXCLUDES unrelated /about & sibling group /orgs/[org]/public!
    const matchBlock = sliceRustSection(code, "pub fn match_shortcut(", "pub fn title(&self)");
    assert.match(
      matchBlock,
      /PageState::OrgsOrgSettings\s*\{\s*__param_org:\s*__draki_param_org\s*\}\s*=>\s*\{\s*if let Some\(msg\) = self\.match_layout_orgs_org_shortcut\(LayoutOrgsOrgParams\s*\{\s*org:\s*__draki_param_org\.as_str\(\)\s*\},\s*event,\s*input_focused\)/,
    );
    assert.ok(!matchBlock.includes("PageState::About"));
    assert.ok(!matchBlock.includes("PageState::OrgsOrgPublic"));

    // 3. Dynamic LayoutStates resolvers are strictly route-aware (no spurious mounting on /about or sibling route groups),
    //    support both ::new(...) and Default-only (::default()) layouts, preserve on same param, recreate+remount on change, and clear to None on leave.
    const layoutStatesImpl = sliceRustSection(code, "impl LayoutStates {", "pub struct ParallelSlotStates");
    const resolveOrgBlock = sliceRustSection(
      layoutStatesImpl,
      "fn __resolve_orgs_org_params(",
      "fn __resolve_public_orgs_org_params(",
    );
    assert.ok(resolveOrgBlock.includes("Route::OrgsOrgSettings { org: __draki_param_org } => Some(__draki_param_org.clone())"));
    assert.ok(!resolveOrgBlock.includes("Route::About"));
    assert.ok(!resolveOrgBlock.includes("Route::OrgsOrgPublic"));
    // More-specific /orgs/special 404 does not belong to orgs_org layout -> returns None BEFORE falling through to /orgs/[org] 404!
    assert.match(
      resolveOrgBlock,
      /if __draki_segments\.len\(\) >= 2 && __draki_segments\[0\] == "orgs" && __draki_segments\[1\] == "special"\s*\{\s*return None;\s*\}\s*if __draki_segments\.len\(\) >= 2 && __draki_segments\[0\] == "orgs" && !__draki_segments\[1\]\.is_empty\(\)\s*\{\s*let __draki_param_org = __draki_segments\[1\];\s*return Some\(__draki_param_org\.to_string\(\)\);\s*\}/,
    );

    const resolvePublicBlock = sliceRustSection(
      layoutStatesImpl,
      "fn __resolve_public_orgs_org_params(",
      "pub fn from_pathname(",
    );
    assert.ok(resolvePublicBlock.includes("Route::OrgsOrgPublic { org: __draki_param_org } => Some(__draki_param_org.clone())"));
    assert.ok(!resolvePublicBlock.includes("Route::OrgsOrgSettings"));
    assert.ok(!resolvePublicBlock.includes("Route::About"));

    const fromPathBlock = sliceRustSection(layoutStatesImpl, "pub fn from_pathname(", "pub fn on_mount(");
    assert.ok(fromPathBlock.includes("let __draki_route = Route::match_pathname(pathname);"));
    assert.ok(fromPathBlock.includes("Self::__resolve_orgs_org_params(__draki_route.as_ref(), pathname)"));
    assert.ok(fromPathBlock.includes("layout_orgs_org_combined::State::new(__draki_param_org.clone())"));
    assert.ok(fromPathBlock.includes("Self::__resolve_public_orgs_org_params(__draki_route.as_ref(), pathname)"));
    assert.ok(fromPathBlock.includes("layout_public_orgs_org::State::default()"));

    const layoutOnMountBlock = sliceRustSection(layoutStatesImpl, "pub fn on_mount(", "pub fn sync_for_pathname(");
    assert.ok(
      layoutOnMountBlock.includes(
        "if let Some(__entry) = &mut self.orgs_org { __entry.state.on_mount().into_gpui_effect(AppMessage::LayoutOrgsOrg) } else { GpuiEffect::None }",
      ),
    );

    const layoutSyncBlock = sliceRustFrom(layoutStatesImpl, "pub fn sync_for_pathname(");
    assert.ok(layoutSyncBlock.includes("let __draki_route = Route::match_pathname(pathname);"));
    assert.match(
      layoutSyncBlock,
      /if let Some\(__draki_param_org\) = Self::__resolve_orgs_org_params\(__draki_route\.as_ref\(\), pathname\)\s*\{\s*let __same_params = matches!\(&self\.orgs_org, Some\(__cur\) if __cur\.__param_org == __draki_param_org\);\s*if !__same_params\s*\{\s*self\.orgs_org = Some\(LayoutOrgsOrgState\s*\{\s*state:\s*layout_orgs_org_combined::State::new\(__draki_param_org\.clone\(\)\),\s*__param_org:\s*__draki_param_org\s*\}\);\s*if let Some\(__entry\) = &mut self\.orgs_org\s*\{\s*__fx\.push\(__entry\.state\.on_mount\(\)\.into_gpui_effect\(AppMessage::LayoutOrgsOrg\)\);\s*\}\s*\}\s*\}\s*else\s*\{\s*self\.orgs_org = None;\s*\}/,
    );
    assert.match(
      layoutSyncBlock,
      /if let Some\(__draki_param_org\) = Self::__resolve_public_orgs_org_params\(__draki_route\.as_ref\(\), pathname\)\s*\{\s*let __same_params = matches!\(&self\.public_orgs_org, Some\(__cur\) if __cur\.__param_org == __draki_param_org\);\s*if !__same_params\s*\{\s*self\.public_orgs_org = Some\(LayoutPublicOrgsOrgState\s*\{\s*state:\s*layout_public_orgs_org::State::default\(\),\s*__param_org:\s*__draki_param_org\s*\}\);\s*\}\s*\}\s*else\s*\{\s*self\.public_orgs_org = None;\s*\}/,
    );

    // 4. sync_route returns GpuiEffect::Batch combining layout_fx, slot_fx, and page_fx
    const syncRouteBlock = sliceRustSection(
      code,
      "fn sync_route(&mut self, prev_route: Option<Route>)",
      "pub fn apply(&mut self",
    );
    assert.ok(syncRouteBlock.includes("let layout_fx = self.layouts.sync_for_pathname(&pathname);"));
    assert.ok(syncRouteBlock.includes("GpuiEffect::Batch(vec![layout_fx, slot_fx, page_fx])"));

    // 5. AppState::apply forwards __entry.__param_org.as_str() directly without shadowing msg
    const applyBlock = sliceRustSection(code, "pub fn apply(&mut self", "fn __draki_extract_plugin_correlation_id(");
    assert.match(
      applyBlock,
      /AppMessage::LayoutOrgsOrg\(msg\)\s*=>\s*\{\s*if let Some\(__entry\) = &mut self\.layouts\.orgs_org\s*\{\s*__entry\.state\.update\(msg, __entry\.__param_org\.as_str\(\)\)/,
    );

    // 6. App::render unwraps &layouts.orgs_org and &layouts.public_orgs_org cleanly per route arm
    const appRenderBlock = sliceRustSection(code, "impl gpui::Render for App", "fn render_not_found(");
    assert.ok(
      appRenderBlock.includes(
        "if let Some(__layout_entry) = &layouts.orgs_org { view_layout_orgs_org(&__layout_entry.state, LayoutOrgsOrgParams { org: __draki_param_org.as_str() }",
      ),
    );
    assert.ok(
      appRenderBlock.includes(
        "if let Some(__layout_entry) = &layouts.public_orgs_org { view_layout_public_orgs_org(&__layout_entry.state, LayoutPublicOrgsOrgParams { org: __draki_param_org.as_str() }",
      ),
    );

    // 7. Route param hygiene: params named `state`, `event`, `msg`, `segments` compile cleanly without shadowing;
    //    Rust keywords like `type` are rejected with StaticEvalError.
    const hygieneLayoutEval = runWithEvalContext({ allowedParams: ["state", "event"] }, (ctx) => {
      const params = useParams<{ state: string; event: string }>();
      const [hits, setHits] = useUiState(0, "hits");
      const [want] = useUiState("ok", "want");
      useShortcut("CmdOrCtrl+H", setHits.inc(1), { when: want.eq(params.event) });
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/[state]/[event]/layout.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Button, { onClick: clipboard.write(params.state), children: params.event }),
              jsx(Text, { children: hits }),
              {
                [Symbol.for("draki.hnode")]: true,
                tag: "Slot",
                spec: { tag: "Slot", allowedProps: new Set(["name"]) },
                rawProps: { name: "children" },
                rawChildren: [],
              },
            ],
          }),
          { allowSlot: true, expectedSlots: ["children"] },
        ),
      };
    });
    const hygienePageEval = runWithEvalContext(
      { allowedParams: ["state", "event", "msg", "segments"] },
      (ctx) => {
        const params = useParams<{ state: string; event: string; msg: string; segments: string }>();
        const [saved, setSaved] = useUiState("", "saved");
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/[state]/[event]/[msg]/[segments]/page.tsx",
          local_states: ctx.localStates.decls,
          root: validateAndLowerNode(
            jsxs(Column, {
              children: [
                jsx(Button, { onClick: clipboard.write(params.msg), children: params.segments }),
                jsx(Text, { children: saved }),
                jsx(Input, { value: saved, onChange: setSaved }),
              ],
            }),
          ),
        };
      },
    );
    const hygieneNotFoundEval = runWithEvalContext({ allowedParams: ["state", "event"] }, (ctx) => {
      const params = useParams<{ state: string; event: string }>();
      const [want] = useUiState("ok", "want");
      const route = useRoute();
      useShortcut("G", route.push("/"), { when: want.eq(params.state) });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/[state]/[event]/not-found.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: params.event })),
      };
    });
    const hygieneCode = generateGpuiAppRs(
      {
        appDir: "/tmp/hygiene",
        layouts: [
          {
            segments: [
              { kind: "dynamic", name: "state" },
              { kind: "dynamic", name: "event" },
            ],
            fsSegments: [
              { kind: "dynamic", name: "state" },
              { kind: "dynamic", name: "event" },
            ],
            tsxPath: "/tmp/hygiene/[state]/[event]/layout.tsx",
            moduleName: "layout_state_event",
            fieldName: "state_event",
            appMsgVariant: "LayoutStateEvent",
            viewFnName: "view_layout_state_event",
            params: ["state", "event"],
            slotNames: [],
            parallelSlotIndices: [],
            ir: hygieneLayoutEval,
          },
        ],
        parallelSlots: [],
        notFoundEntries: [
          {
            kind: "not_found",
            segments: [
              { kind: "dynamic", name: "state" },
              { kind: "dynamic", name: "event" },
            ],
            fsSegments: [
              { kind: "dynamic", name: "state" },
              { kind: "dynamic", name: "event" },
            ],
            tsxPath: "/tmp/hygiene/[state]/[event]/not-found.tsx",
            moduleName: "not_found_state_event",
            fieldName: "not_found_state_event",
            appMsgVariant: "NotFoundStateEvent",
            viewFnName: "view_not_found_state_event",
            params: ["state", "event"],
            layoutIndices: [0],
            ir: hygieneNotFoundEval,
          },
        ],
        pages: [
          {
            segments: [
              { kind: "dynamic", name: "state" },
              { kind: "dynamic", name: "event" },
              { kind: "dynamic", name: "msg" },
              { kind: "dynamic", name: "segments" },
            ],
            fsSegments: [
              { kind: "dynamic", name: "state" },
              { kind: "dynamic", name: "event" },
              { kind: "dynamic", name: "msg" },
              { kind: "dynamic", name: "segments" },
            ],
            tsxPath: "/tmp/hygiene/[state]/[event]/[msg]/[segments]/page.tsx",
            variantName: "HygienePage",
            moduleName: "page_hygiene",
            appMsgVariant: "PageHygiene",
            viewFnName: "view_page_hygiene",
            params: ["state", "event", "msg", "segments"],
            layoutIndices: [0],
            ir: hygienePageEval,
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(hygieneCode);
    const hygieneLayoutStruct = sliceRustSection(hygieneCode, "pub struct LayoutStateEventState", "pub struct LayoutStates");
    assert.ok(hygieneLayoutStruct.includes("pub __param_state: String,"));
    assert.ok(hygieneLayoutStruct.includes("pub __param_event: String,"));
    const hygienePageEnum = sliceRustSection(hygieneCode, "pub enum PageState {", "impl PageState {");
    assert.ok(
      hygienePageEnum.includes(
        "HygienePage { state: page_hygiene::State, __param_state: String, __param_event: String, __param_msg: String, __param_segments: String },",
      ),
    );
    const hygieneApply = sliceRustSection(
      hygieneCode,
      "pub fn apply(&mut self",
      "fn __draki_extract_plugin_correlation_id(",
    );
    assert.match(
      hygieneApply,
      /AppMessage::PageHygiene\(msg\)\s*=>\s*\{\s*let PageState::HygienePage\s*\{\s*state,\s*__param_msg:\s*__draki_param_msg,\s*\.\.\s*\}\s*=\s*&mut self\.page;\s*state\.update\(msg, __draki_param_msg\.as_str\(\)\)\.into_gpui_effect\(AppMessage::PageHygiene\)\s*\}/,
    );
    assert.match(
      hygieneApply,
      /AppMessage::LayoutStateEvent\(msg\)\s*=>\s*\{\s*if let Some\(__entry\) = &mut self\.layouts\.state_event\s*\{\s*__entry\.state\.update\(msg, __entry\.__param_state\.as_str\(\)\)\.into_gpui_effect\(AppMessage::LayoutStateEvent\)/,
    );
    const hygieneMatchShortcut = sliceRustSection(
      hygieneCode,
      "pub fn match_shortcut(",
      "pub fn title(&self)",
    );
    assert.match(
      hygieneMatchShortcut,
      /PageState::HygienePage\s*\{\s*state,\s*__param_state:\s*__draki_param_state,\s*__param_event:\s*__draki_param_event,\s*__param_msg:\s*__draki_param_msg,\s*__param_segments:\s*__draki_param_segments\s*\}\s*=>\s*\{\s*if let Some\(msg\) = self\.match_layout_state_event_shortcut\(LayoutStateEventParams\s*\{\s*state:\s*__draki_param_state\.as_str\(\),\s*event:\s*__draki_param_event\.as_str\(\)\s*\},\s*event,\s*input_focused\)/,
    );
    const hygieneNfShortcut = sliceRustSection(hygieneCode, "fn match_not_found_shortcut(", "pub fn match_shortcut(");
    assert.ok(hygieneNfShortcut.includes("let __draki_param_state = __draki_segments[0];"));
    assert.ok(hygieneNfShortcut.includes("let __draki_param_event = __draki_segments[1];"));
    assert.ok(!hygieneNfShortcut.includes("let state ="));
    assert.ok(!hygieneNfShortcut.includes("let event ="));

    assert.throws(
      () =>
        generateGpuiAppRs(
          {
            appDir: "/tmp/bad-param",
            layouts: [],
            parallelSlots: [],
            pages: [
              {
                segments: [{ kind: "dynamic", name: "type" }],
                tsxPath: "/tmp/bad-param/[type]/page.tsx",
                variantName: "BadType",
                moduleName: "page_bad_type",
                appMsgVariant: "PageBadType",
                viewFnName: "view_page_bad_type",
                params: ["type"],
                layoutIndices: [],
                ir: {
                  version: 1,
                  kind: "page",
                  source: "app/[type]/page.tsx",
                  root: validateAndLowerNode(jsx(Text, { children: "Bad" })),
                },
              },
            ],
          },
          "/tmp/src/generated",
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /reserved Rust 2024 keyword/.test(err.message) &&
        /"type"/.test(err.message),
    );
  });

  test("scopes InputHost keys per unit (auto, explicit, TextEditor, and braced For IDs) and always pairs begin_frame with end_frame", () => {
    const makeInputUnit = (
      source: string,
      kind: "page" | "layout",
      opts: { includeEditor?: boolean; includeSlot?: boolean; includeForBraces?: boolean } = {},
    ) =>
      runWithEvalContext({}, (ctx) => {
        const [a, setA] = useUiState("", "a");
        const [b, setB] = useUiState("", "b");
        const [c, setC] = useUiState("", "c");
        const [rows] = useUiState(["r1", "r2"], "rows");
        const children: unknown[] = [
          jsx(Input, { value: a, onChange: setA, placeholder: "Auto" }),
          jsx(Input, { id: "search", value: b, onChange: setB, placeholder: "Explicit" }),
        ];
        if (opts.includeEditor) {
          children.push(jsx(TextEditor, { content: b, onAction: setB, placeholder: "Body" }));
        }
        if (opts.includeForBraces) {
          children.push(
            jsx(For, {
              each: rows,
              children: () => jsx(Input, { id: "row{x}", value: a, onChange: setA }),
            }),
          );
        }
        if (opts.includeSlot) {
          children.push(
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "drawer" },
              rawChildren: [],
            },
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "children" },
              rawChildren: [],
            },
          );
        }
        const root = validateAndLowerNode(
          jsxs(Column, { children }),
          opts.includeSlot ? { allowSlot: true, expectedSlots: ["children", "drawer"] } : undefined,
        );
        if (opts.includeEditor) {
          root.children.push({
            kind: "node",
            node: {
              tag: "TextEditor",
              props: {
                id: { kind: "string", value: "notes" },
                content: { kind: "state", path: ["c"] },
                placeholder: { kind: "string", value: "Notes" },
              },
              children: [],
            },
          });
        }
        return {
          version: 1 as const,
          kind,
          source,
          local_states: ctx.localStates.decls,
          root,
        };
      });

    const inputTree: AppIrTree = {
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
          slotNames: ["drawer"],
          parallelSlotIndices: [0],
          ir: makeInputUnit("app/layout.tsx", "layout", { includeSlot: true }),
        },
      ],
      parallelSlots: [
        {
          name: "drawer",
          layoutIndex: 0,
          baseSegments: [],
          pascalId: "Drawer",
          fieldName: "drawer",
          pages: [],
          fallback: {
            tsxPath: "app/@drawer/default.tsx",
            moduleName: "slot_drawer_0",
            appMsgVariant: "SlotDrawer0",
            viewFnName: "view_slot_drawer_0",
            ir: makeInputUnit("app/@drawer/default.tsx", "page"),
          },
        },
      ],
      errorEntries: [
        {
          kind: "error",
          segments: [],
          tsxPath: "app/error.tsx",
          moduleName: "error_root",
          fieldName: "error_root",
          appMsgVariant: "ErrorRoot",
          viewFnName: "view_error_root",
          params: [],
          layoutIndices: [0],
          ir: makeInputUnit("app/error.tsx", "page"),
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
          ir: makeInputUnit("app/page.tsx", "page", { includeEditor: true, includeForBraces: true }),
        },
      ],
    };

    const code = generateGpuiAppRs(inputTree, "/tmp/src/generated", { devtools: false });
    assertValidRustSyntax(code);

    // Scope InputHost key checks to each individual view_* function
    const viewLayoutRoot = sliceRustSection(code, "fn view_layout_root(", "\n}\n");
    assert.ok(viewLayoutRoot.includes('inputs.ensure_input("layout_root_draki_input_0"'));
    assert.ok(viewLayoutRoot.includes('inputs.ensure_input("layout_root_search"'));

    const viewPageHome = sliceRustSection(code, "fn view_page_home(", "\n}\n");
    assert.ok(viewPageHome.includes('inputs.ensure_input("page_home_draki_input_0"'));
    assert.ok(viewPageHome.includes('inputs.ensure_input("page_home_search"'));
    assert.ok(viewPageHome.includes('inputs.ensure_textarea("page_home_draki_textarea_1"'));
    assert.ok(viewPageHome.includes('inputs.ensure_textarea("page_home_notes"'));
    assert.ok(viewPageHome.includes('&format!("page_home_row{{x}}_{}", index)'));

    const viewSlotDrawer = sliceRustSection(code, "fn view_slot_drawer_0(", "\n}\n");
    assert.ok(viewSlotDrawer.includes('inputs.ensure_input("slot_drawer_0_draki_input_0"'));
    assert.ok(viewSlotDrawer.includes('inputs.ensure_input("slot_drawer_0_search"'));

    const viewErrorRoot = sliceRustSection(code, "fn view_error_root(", "\n}\n");
    assert.ok(viewErrorRoot.includes('inputs.ensure_input("error_root_draki_input_0"'));
    assert.ok(viewErrorRoot.includes('inputs.ensure_input("error_root_search"'));

    // No unscoped keys anywhere
    assert.ok(!code.includes('inputs.ensure_input("draki_input_0"'));
    assert.ok(!code.includes('inputs.ensure_input("search"'));
    assert.ok(!code.includes('inputs.ensure_textarea("draki_textarea_'));
    assert.ok(!code.includes('inputs.ensure_textarea("notes"'));

    // App::render always pairs begin_frame < render_not_found < match &self.state.page < end_frame with NO return in between
    const assertPairedFrame = (generated: string) => {
      const renderBlock = sliceRustSection(generated, "impl gpui::Render for App", "fn render_not_found(");
      const beginIdx = renderBlock.indexOf("self.inputs.begin_frame();");
      const nfIdx = renderBlock.indexOf("render_not_found(");
      const pageMatchIdx = renderBlock.indexOf("match &self.state.page");
      const endIdx = renderBlock.indexOf("let _ = self.inputs.end_frame();");
      assert.ok(beginIdx > 0 && nfIdx > beginIdx && pageMatchIdx > nfIdx && endIdx > pageMatchIdx);
      assert.ok(!/\breturn\b/.test(renderBlock.slice(beginIdx, endIdx)));
    };
    assertPairedFrame(code);

    // Same begin_frame/end_frame pairing guarantee when devtools: true
    const dtCode = generateGpuiAppRs(inputTree, "/tmp/src/generated", { devtools: true });
    assertValidRustSyntax(dtCode);
    assertPairedFrame(dtCode);
  });

  test("mirrors 404, error, and loading boundary precedence in match_shortcut without leaking hidden page shortcuts", () => {
    const rootLayoutEval = runWithEvalContext({}, (ctx) => {
      const [open, setOpen] = useUiState(false, "open");
      useShortcut("CmdOrCtrl+B", setOpen.toggle);
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/layout.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Text, { children: open.select("on", "off") }),
              {
                [Symbol.for("draki.hnode")]: true,
                tag: "Slot",
                spec: { tag: "Slot", allowedProps: new Set(["name"]) },
                rawProps: { name: "sidebar" },
                rawChildren: [],
              },
              {
                [Symbol.for("draki.hnode")]: true,
                tag: "Slot",
                spec: { tag: "Slot", allowedProps: new Set(["name"]) },
                rawProps: { name: "children" },
                rawChildren: [],
              },
            ],
          }),
          { allowSlot: true, expectedSlots: ["children", "sidebar"] },
        ),
      };
    });

    const sidebarEval = runWithEvalContext({}, (ctx) => {
      const [pinned, setPinned] = useUiState(false, "pinned");
      useShortcut("CmdOrCtrl+Shift+S", setPinned.toggle);
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/@sidebar/default.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: pinned.select("pin", "unpin") })),
      };
    });

    const dashEval = runWithEvalContext({}, (ctx) => {
      const [hits, setHits] = useUiState(0, "hits");
      useShortcut("P", setHits.inc(1));
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/dash/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: hits })),
      };
    });

    const jobsEval = runWithEvalContext({}, (ctx) => {
      const [runs, setRuns] = useUiState(0, "runs");
      useShortcut("J", setRuns.inc(1));
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/jobs/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: runs })),
      };
    });

    const errorEval = runWithEvalContext({}, (ctx) => {
      const [retries, setRetries] = useUiState(0, "retries");
      useShortcut("R", setRetries.inc(1));
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/dash/error.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: retries })),
      };
    });

    const loadingSilentEval = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/dash/loading.tsx",
      root: validateAndLowerNode(jsx(Text, { children: "Loading" })),
    }));

    const loadingCancelEval = runWithEvalContext({}, (ctx) => {
      const [cancelled, setCancelled] = useUiState(false, "cancelled");
      useShortcut("Escape", setCancelled(true));
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/jobs/loading.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: cancelled.select("stop", "wait") })),
      };
    });

    const scopedNotFoundEval = runWithEvalContext({ allowedParams: ["org"] }, (ctx) => {
      const params = useParams<{ org: string }>();
      const [target] = useUiState("acme", "target");
      const route = useRoute();
      useShortcut("G", route.push("/dash"), { when: target.eq(params.org) });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/orgs/[org]/not-found.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: params.org })),
      };
    });

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [
          {
            segments: [],
            fsSegments: [],
            tsxPath: "app/layout.tsx",
            moduleName: "layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            viewFnName: "view_layout_root",
            params: [],
            slotNames: ["sidebar"],
            parallelSlotIndices: [0],
            ir: rootLayoutEval,
          },
        ],
        parallelSlots: [
          {
            name: "sidebar",
            layoutIndex: 0,
            baseSegments: [],
            pascalId: "Sidebar",
            fieldName: "sidebar",
            pages: [],
            fallback: {
              tsxPath: "app/@sidebar/default.tsx",
              moduleName: "slot_sidebar_default",
              appMsgVariant: "SlotSidebarDefault",
              viewFnName: "view_slot_sidebar_default",
              ir: sidebarEval,
            },
          },
        ],
        notFoundEntries: [
          {
            kind: "not_found",
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            fsSegments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            tsxPath: "app/orgs/[org]/not-found.tsx",
            moduleName: "not_found_orgs_org",
            fieldName: "not_found_orgs_org",
            appMsgVariant: "NotFoundOrgsOrg",
            viewFnName: "view_not_found_orgs_org",
            params: ["org"],
            layoutIndices: [0],
            ir: scopedNotFoundEval,
          },
        ],
        errorEntries: [
          {
            kind: "error",
            segments: [{ kind: "static", name: "dash" }],
            fsSegments: [{ kind: "static", name: "dash" }],
            tsxPath: "app/dash/error.tsx",
            moduleName: "error_dash",
            fieldName: "error_dash",
            appMsgVariant: "ErrorDash",
            viewFnName: "view_error_dash",
            params: [],
            layoutIndices: [0],
            ir: errorEval,
          },
        ],
        loadingEntries: [
          {
            kind: "loading",
            segments: [{ kind: "static", name: "dash" }],
            fsSegments: [{ kind: "static", name: "dash" }],
            tsxPath: "app/dash/loading.tsx",
            moduleName: "loading_dash",
            fieldName: "loading_dash",
            appMsgVariant: "LoadingDash",
            viewFnName: "view_loading_dash",
            params: [],
            layoutIndices: [0],
            ir: loadingSilentEval,
          },
          {
            kind: "loading",
            segments: [{ kind: "static", name: "jobs" }],
            fsSegments: [{ kind: "static", name: "jobs" }],
            tsxPath: "app/jobs/loading.tsx",
            moduleName: "loading_jobs",
            fieldName: "loading_jobs",
            appMsgVariant: "LoadingJobs",
            viewFnName: "view_loading_jobs",
            params: [],
            layoutIndices: [0],
            ir: loadingCancelEval,
          },
        ],
        pages: [
          {
            segments: [{ kind: "static", name: "dash" }],
            fsSegments: [{ kind: "static", name: "dash" }],
            tsxPath: "app/dash/page.tsx",
            variantName: "Dash",
            moduleName: "page_dash",
            appMsgVariant: "PageDash",
            viewFnName: "view_page_dash",
            params: [],
            layoutIndices: [0],
            ir: dashEval,
          },
          {
            segments: [{ kind: "static", name: "jobs" }],
            fsSegments: [{ kind: "static", name: "jobs" }],
            tsxPath: "app/jobs/page.tsx",
            variantName: "Jobs",
            moduleName: "page_jobs",
            appMsgVariant: "PageJobs",
            viewFnName: "view_page_jobs",
            params: [],
            layoutIndices: [0],
            ir: jobsEval,
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(code);

    // 1. Boundary shortcut helper bodies are emitted with exact keycodes, state bindings, and params
    const nfHelperBlock = sliceRustSection(
      code,
      "fn match_boundary_not_found_orgs_org_shortcut(",
      "fn match_boundary_loading_jobs_shortcut(",
    );
    assert.match(nfHelperBlock, /params: NotFoundOrgsOrgParams<'_>/);
    assert.ok(nfHelperBlock.includes("KeyCode::KeyG"));
    assert.ok(nfHelperBlock.includes("params.org"));
    assert.ok(nfHelperBlock.includes("self.boundaries.not_found_orgs_org"));

    const loadingHelperBlock = sliceRustSection(
      code,
      "fn match_boundary_loading_jobs_shortcut(",
      "fn match_boundary_error_dash_shortcut(",
    );
    assert.ok(loadingHelperBlock.includes("KeyCode::Escape"));
    assert.ok(loadingHelperBlock.includes("self.boundaries.loading_jobs"));

    const errorHelperBlock = sliceRustSection(
      code,
      "fn match_boundary_error_dash_shortcut(",
      "fn match_layout_root_shortcut(",
    );
    assert.ok(errorHelperBlock.includes("KeyCode::KeyR"));
    assert.ok(errorHelperBlock.includes("self.boundaries.error_dash"));

    // 2. On matched routes:
    //    - /dash has both error + silent loading -> error > loading (empty block blocks hidden page P!) > page P -> slot -> layout
    //    - /jobs has single loading boundary with Escape shortcut -> loading Escape blocks hidden page J -> slot -> layout
    const matchBlock = sliceRustSection(code, "pub fn match_shortcut(", "pub fn title(&self)");
    assert.match(
      matchBlock,
      /PageState::Dash\(state\)\s*=>\s*\{\s*if router\.error\(\)\.is_some\(\)\s*\{\s*if let Some\(msg\) = self\.match_boundary_error_dash_shortcut\(event, input_focused\)[\s\S]*?\}\s*else if router\.is_loading\(\)\s*\{\s*\}\s*else\s*\{[\s\S]*?KeyCode::KeyP[\s\S]*?\}\s*if let Some\(msg\) = match_slot_sidebar_shortcut\([\s\S]*?if let Some\(msg\) = self\.match_layout_root_shortcut\(/,
    );
    assert.match(
      matchBlock,
      /PageState::Jobs\(state\)\s*=>\s*\{\s*if router\.is_loading\(\)\s*\{\s*if let Some\(msg\) = self\.match_boundary_loading_jobs_shortcut\(event, input_focused\)[\s\S]*?\}\s*else\s*\{[\s\S]*?KeyCode::KeyJ[\s\S]*?\}\s*if let Some\(msg\) = match_slot_sidebar_shortcut\([\s\S]*?if let Some\(msg\) = self\.match_layout_root_shortcut\(/,
    );
    assert.match(
      matchBlock,
      /\}\s*else if let Some\(msg\) = self\.match_not_found_shortcut\(event, input_focused\)\s*\{\s*return Some\(msg\);\s*\}/,
    );

    // 3. 404 matcher evaluates BOTH scoped not-found (with hygienic __draki_param_org) -> slot -> layout -> return None
    //    AND built-in 404 fallback after it still evaluating root slot & root layout shortcuts!
    const nfBlock = sliceRustSection(code, "fn match_not_found_shortcut(", "pub fn match_shortcut(");
    const scopedNfMatch = nfBlock.match(
      /if __draki_segments\.len\(\) >= 2 && __draki_segments\[0\] == "orgs" && !__draki_segments\[1\]\.is_empty\(\)\s*\{\s*let __draki_param_org = __draki_segments\[1\];\s*if let Some\(msg\) = self\.match_boundary_not_found_orgs_org_shortcut\(NotFoundOrgsOrgParams\s*\{\s*org:\s*__draki_param_org\s*\},\s*event,\s*input_focused\)[\s\S]*?match_slot_sidebar_shortcut\([\s\S]*?self\.match_layout_root_shortcut\([\s\S]*?return None;\s*\}/,
    );
    if (!scopedNfMatch || scopedNfMatch.index === undefined) {
      assert.fail("expected scoped orgs/[org] 404 shortcut branch");
      return;
    }
    const builtIn404Tail = nfBlock.slice(scopedNfMatch.index + scopedNfMatch[0].length);
    const fallbackSlotIdx = builtIn404Tail.indexOf("match_slot_sidebar_shortcut(");
    const fallbackLayoutIdx = builtIn404Tail.indexOf("self.match_layout_root_shortcut(");
    assert.ok(fallbackSlotIdx >= 0 && fallbackLayoutIdx > fallbackSlotIdx);

    // 4. notFound-only shortcuts enable full shortcut pipeline and wire match_boundary_not_found_root_shortcut
    const plainHomePage = {
      segments: [] as AppIrTree["pages"][number]["segments"],
      tsxPath: "app/page.tsx",
      variantName: "Home",
      moduleName: "page_home",
      appMsgVariant: "PageHome",
      viewFnName: "view_page_home",
      params: [] as string[],
      layoutIndices: [] as number[],
      ir: {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        root: validateAndLowerNode(jsx(Text, { children: "Plain" })),
      },
    };
    const boundaryOnlyCode = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
        notFoundEntries: [
          {
            kind: "not_found",
            segments: [],
            tsxPath: "app/not-found.tsx",
            moduleName: "not_found_root",
            fieldName: "not_found_root",
            appMsgVariant: "NotFoundRoot",
            viewFnName: "view_not_found_root",
            params: [],
            layoutIndices: [],
            ir: errorEval,
          },
        ],
        pages: [plainHomePage],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(boundaryOnlyCode);
    assert.ok(boundaryOnlyCode.includes("cx.intercept_keystrokes("));
    assert.ok(boundaryOnlyCode.includes("fn match_boundary_not_found_root_shortcut("));
    const boundaryOnlyNf = sliceRustSection(
      boundaryOnlyCode,
      "fn match_not_found_shortcut(",
      "pub fn match_shortcut(",
    );
    assert.ok(boundaryOnlyNf.includes("self.match_boundary_not_found_root_shortcut(event, input_focused)"));

    // 5. errorEntries-only shortcuts (single error boundary, zero other shortcuts) also activate full shortcut pipeline
    const errorOnlyCode = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
        errorEntries: [
          {
            kind: "error",
            segments: [],
            tsxPath: "app/error.tsx",
            moduleName: "error_root",
            fieldName: "error_root",
            appMsgVariant: "ErrorRoot",
            viewFnName: "view_error_root",
            params: [],
            layoutIndices: [],
            ir: errorEval,
          },
        ],
        pages: [plainHomePage],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(errorOnlyCode);
    assert.ok(errorOnlyCode.includes("cx.intercept_keystrokes("));
    assert.ok(errorOnlyCode.includes("fn match_boundary_error_root_shortcut("));
    const errorOnlyMatch = sliceRustSection(errorOnlyCode, "pub fn match_shortcut(", "pub fn title(&self)");
    assert.match(
      errorOnlyMatch,
      /PageState::Home\s*=>\s*\{\s*if router\.error\(\)\.is_some\(\)\s*\{\s*if let Some\(msg\) = self\.match_boundary_error_root_shortcut\(event, input_focused\)/,
    );
  });

  test("preserves PageState on query/hash nav, wires exhaustive slot fallback on_mount, avoids AppState in build_window_config, and formats devtools metadata", () => {
    const drawerContract: RustContractSpec = {
      rsPath: "/tmp/app/@drawer/default.rs",
      genTsPath: "/tmp/app/@drawer/default.gen.ts",
      structName: "DrawerState",
      messageName: "Message",
      hasNewConstructor: false,
      fields: [],
      methods: [{ name: "load", kind: "action", params: [], onMount: true }],
      enums: [],
    };

    const rootLayoutIr = {
      version: 1 as const,
      kind: "layout" as const,
      source: "app/layout.tsx",
      root: validateAndLowerNode(
        jsxs(Column, {
          children: [
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "drawer" },
              rawChildren: [],
            },
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "children" },
              rawChildren: [],
            },
          ],
        }),
        { allowSlot: true, expectedSlots: ["children", "drawer"] },
      ),
    };

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [
          {
            segments: [],
            fsSegments: [],
            tsxPath: "/tmp/app/layout.tsx",
            moduleName: "layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            viewFnName: "view_layout_root",
            params: [],
            slotNames: ["drawer"],
            parallelSlotIndices: [0],
            ir: rootLayoutIr,
          },
        ],
        parallelSlots: [
          {
            name: "drawer",
            layoutIndex: 0,
            baseSegments: [],
            pascalId: "Drawer",
            fieldName: "drawer",
            pages: [],
            fallback: {
              tsxPath: "/tmp/app/@drawer/default.tsx",
              rsPath: "/tmp/app/@drawer/default.rs",
              contract: drawerContract,
              moduleName: "slot_drawer_default",
              appMsgVariant: "SlotDrawerDefault",
              viewFnName: "view_slot_drawer_default",
              ir: {
                version: 1,
                kind: "page",
                source: "app/@drawer/default.tsx",
                root: validateAndLowerNode(jsx(Text, { children: "Drawer" })),
              },
            },
          },
        ],
        pages: [
          {
            segments: [],
            fsSegments: [],
            tsxPath: "/tmp/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [0],
            ir: {
              version: 1,
              kind: "page",
              source: "app/page.tsx",
              window_title: [{ kind: "text", value: "Static Home Title" }],
              root: validateAndLowerNode(jsx(Text, { children: "Home" })),
            },
          },
          {
            segments: [
              { kind: "static", name: "docs" },
              { kind: "dynamic", name: "slug" },
            ],
            fsSegments: [
              { kind: "static", name: "docs" },
              { kind: "dynamic", name: "slug" },
            ],
            tsxPath: "/tmp/app/docs/[slug]/page.tsx",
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
              root: validateAndLowerNode(jsx(Text, { children: "Docs" })),
            },
          },
        ],
      },
      "/tmp/src/generated",
      { devtools: true },
    );
    assertValidRustSyntax(code);

    // 1. Exhaustive DrawerSlotState::on_mount wires Self::Default without unreachable wildcard, and sync_for_pathname re-mounts on route_key change
    const slotImpl = sliceRustSection(code, "impl DrawerSlotState", "pub struct ParallelSlotStates");
    const slotOnMount = sliceRustSection(slotImpl, "pub fn on_mount(", "pub fn sync_for_pathname(");
    assert.ok(
      slotOnMount.includes("Self::Default(state) => state.on_mount().into_gpui_effect(AppMessage::SlotDrawerDefault),"),
    );
    assert.ok(!slotOnMount.includes("_ => GpuiEffect::None"), "exhaustive slot on_mount must omit unreachable wildcard");
    const slotSync = sliceRustFrom(slotImpl, "pub fn sync_for_pathname(");
    assert.match(
      slotSync,
      /if self\.route_key\(\) != next\.route_key\(\)\s*\{\s*\*self = next;\s*self\.on_mount\(pathname\)\s*\}\s*else\s*\{\s*GpuiEffect::None\s*\}/,
    );
    const slotApplyArm = sliceRustSection(
      code,
      "AppMessage::SlotDrawerDefault(msg) =>",
      "fn __draki_extract_plugin_correlation_id(",
    );
    assert.ok(slotApplyArm.includes("let DrawerSlotState::Default(state) = &mut self.slots.drawer;"));
    assert.ok(!slotApplyArm.includes("if let DrawerSlotState::Default(state)"));

    // 2. Static initial title skips AppState:: entirely; dynamic initial title computes unmounted title ONLY when
    //    window.title is None (zero on_mount()) and reuses the prebuilt AppState in AppBuilder::run (zero double construction!)
    const bwcBody = sliceRustSection(code, "pub fn build_window_config(&self)", "pub fn run(self)");
    assert.ok(bwcBody.includes('WindowConfig::from_host_config(&self.window, "Static Home Title")'));
    assert.ok(!bwcBody.includes("AppState::"));
    assert.ok(!bwcBody.includes("on_mount"));

    const dynamicTitleCode = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [{ kind: "dynamic", name: "slug" }],
            tsxPath: "/tmp/app/[slug]/page.tsx",
            variantName: "Slug",
            moduleName: "page_slug",
            appMsgVariant: "PageSlug",
            viewFnName: "view_page_slug",
            params: ["slug"],
            layoutIndices: [],
            ir: {
              version: 1,
              kind: "page",
              source: "app/[slug]/page.tsx",
              window_title: [
                { kind: "text", value: "Doc: " },
                { kind: "param", name: "slug" },
              ],
              root: validateAndLowerNode(jsx(Text, { children: "Doc" })),
            },
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(dynamicTitleCode);
    const dynBwcBody = sliceRustSection(
      dynamicTitleCode,
      "pub fn build_window_config(&self)",
      "pub fn run(self)",
    );
    assert.match(
      dynBwcBody,
      /let fallback = if self\.window\.title\.is_some\(\)\s*\{\s*String::new\(\)\s*\}\s*else\s*\{\s*AppState::new_unmounted_with_url\("\/default"\)\.title\(\)\s*\};\s*self\.build_window_config_with_fallback\(&fallback\)/,
    );
    assert.ok(!dynBwcBody.includes("AppState::default()"));
    assert.ok(!dynBwcBody.includes("on_mount"));

    const dynRunBody = sliceRustSection(dynamicTitleCode, "pub fn run(self)", "pub struct App {");
    assert.match(
      dynRunBody,
      /let primary_initial_state = if self\.window\.title\.is_none\(\)\s*\{\s*Some\(AppState::new_unmounted_with_url\("\/default"\)\)\s*\}\s*else\s*\{\s*None\s*\};/,
    );
    assert.ok(dynRunBody.includes("self.build_window_config_with_fallback(&fallback_title)"));
    assert.ok(dynRunBody.includes("primary_initial_state.borrow_mut().take()"));
    assert.ok(dynRunBody.includes("prebuilt_state,"));

    const dynNewInnerBody = sliceRustSection(
      dynamicTitleCode,
      "fn new_inner(",
      "pub fn window_label(",
    );
    assert.match(
      dynNewInnerBody,
      /let mut state = if let Some\(prebuilt\) = prebuilt_state\s*\{\s*prebuilt\s*\}\s*else\s*\{\s*AppState::new_unmounted_with_url\(initial_route\.unwrap_or\("\/default"\)\)\s*\};\s*for guard in route_guards\s*\{\s*state\.router\.add_guard\(std::sync::Arc::clone\(guard\)\);\s*\}\s*let effect = state\.mount\(\);/,
    );

    // 3. sync_route preserves PageState on query/hash/trailing-slash nav (with else branch) and AppState::apply captures pre-mutation prev_route
    const syncBody = sliceRustSection(
      code,
      "fn sync_route(&mut self, prev_route: Option<Route>)",
      "pub fn apply(&mut self",
    );
    assert.match(
      syncBody,
      /let next_route = self\.router\.current_route::<Route>\(\);\s*let page_fx = if next_route != prev_route\s*\{[\s\S]*?self\.page = PageState::from_route\(&route\);[\s\S]*?self\.page\.on_mount\(&pathname\)[\s\S]*?\}\s*else\s*\{\s*GpuiEffect::None\s*\};/,
    );
    const applyBody = sliceRustSection(
      code,
      "pub fn apply(&mut self",
      "AppMessage::Theme(theme_msg) =>",
    );
    const prevRouteIdx = applyBody.indexOf("let prev_route = self.router.current_route::<Route>();");
    const routerMatchIdx = applyBody.indexOf("let changed = match router_msg");
    const syncCallIdx = applyBody.indexOf("self.sync_route(prev_route)");
    assert.ok(prevRouteIdx > 0 && routerMatchIdx > prevRouteIdx && syncCallIdx > routerMatchIdx);
    assert.match(
      applyBody,
      /if changed && \(self\.router\.pathname\(\) != prev_pathname \|\| self\.router\.current_route::<Route>\(\) != prev_route\)\s*\{\s*self\.sync_route\(prev_route\)\s*\}\s*else\s*\{\s*GpuiEffect::None\s*\}/,
    );

    // 4. DevTools sync_devtools reports clean route patterns, active_slots, 404 None branch, and calls update_router
    const dtBody = sliceRustSection(code, "fn sync_devtools(&self)", "fn start_devtools_poller(");
    assert.ok(!dtBody.includes('format!("{r:?}")'));
    assert.ok(dtBody.includes('PageState::Home => (Some("/".to_string())'));
    assert.ok(dtBody.includes('PageState::DocsSlug { .. } => (Some("/docs/[slug]".to_string())'));
    assert.ok(dtBody.includes('format!("{}={}", "drawer", self.state.slots.drawer.route_key())'));
    assert.match(dtBody, /\}\s*else\s*\{\s*\(None, Vec::new\(\), Vec::new\(\)\)\s*\};/);
    assert.ok(
      dtBody.includes(
        "self.devtools_hub.update_router(&self.state.router, matched, active_layouts, active_slots);",
      ),
    );
    assert.ok(dtBody.includes("self.devtools_hub.upsert_window_info("));
  });

  test("handles static Table local actions across rows, rejects parameterized boundary constructors, and simplifies orphan dynamic layout resolvers", () => {
    // (a) Stateless <Table> (local_states omitted so irHasLocalActions MUST run!) with >= 2 static rows
    //     where row index 1 has a local_action must NOT pass array index as `shortcuts` to irHasLocalActions
    const tableEval = runWithEvalContext({}, () => {
      const row1Btn = validateAndLowerNode(
        jsx(Button, { onClick: opener.openUrl("https://draki.dev"), children: "Act" }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/table/page.tsx",
        root: {
          tag: "Table" as const,
          props: {
            table_spec: {
              kind: "table_spec" as const,
              static_row_count: 2,
              columns: [
                {
                  header_text: "Action",
                  static_cells: [
                    validateAndLowerNode(jsx(Text, { children: "Row 0" })),
                    row1Btn,
                  ],
                },
              ],
            },
          },
          children: [],
        },
      };
    });
    const tableCode = generateGpuiAppRs(
      {
        appDir: "/tmp/table-app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/table-app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: tableEval,
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(tableCode);
    assert.match(tableCode, /pub struct State \{\s*\}/);
    const tableViewBody = sliceRustFrom(tableCode, "fn view_page_home(");
    assert.match(tableViewBody, /AppMessage::PageHome\(page_home::Message::[A-Za-z0-9_]+\)/);

    // (b) Parameterized boundary contract with hasNewConstructor: true + params.length > 0 must throw StaticEvalError
    const badBoundaryContract: RustContractSpec = {
      rsPath: "/tmp/app/orgs/[org]/not-found.rs",
      genTsPath: "/tmp/app/orgs/[org]/not-found.gen.ts",
      structName: "OrgNotFoundData",
      messageName: "Message",
      hasNewConstructor: true,
      fields: [{ name: "org", rustType: "String", tsType: "string", autoToggle: false, autoSet: false }],
      methods: [],
      enums: [],
    };
    assert.throws(
      () =>
        generateGpuiAppRs(
          {
            appDir: "/tmp/app",
            layouts: [],
            parallelSlots: [],
            notFoundEntries: [
              {
                kind: "not_found",
                segments: [
                  { kind: "static", name: "orgs" },
                  { kind: "dynamic", name: "org" },
                ],
                tsxPath: "/tmp/app/orgs/[org]/not-found.tsx",
                rsPath: "/tmp/app/orgs/[org]/not-found.rs",
                contract: badBoundaryContract,
                moduleName: "not_found_orgs_org",
                fieldName: "not_found_orgs_org",
                appMsgVariant: "NotFoundOrgsOrg",
                viewFnName: "view_not_found_orgs_org",
                params: ["org"],
                layoutIndices: [],
                ir: {
                  version: 1,
                  kind: "page",
                  source: "app/orgs/[org]/not-found.tsx",
                  root: validateAndLowerNode(jsx(Text, { children: "404" })),
                },
              },
            ],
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
                  root: validateAndLowerNode(jsx(Text, { children: "Home" })),
                },
              },
            ],
          },
          "/tmp/src/generated",
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /cannot define a parameterized constructor new\(\.\.\.\)/.test(err.message),
    );

    // (c) Orphan dynamic layout (0 descendant pages & 0 scoped not-founds) emits plain `None` without `if let ... { None } else { None }`
    const orphanLayoutEval = runWithEvalContext({ allowedParams: ["org"] }, (ctx) => {
      const [open, setOpen] = useUiState(false, "open");
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/orgs/[org]/layout.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Button, { onClick: setOpen.toggle, children: open.select("on", "off") }),
              {
                [Symbol.for("draki.hnode")]: true,
                tag: "Slot",
                spec: { tag: "Slot", allowedProps: new Set(["name"]) },
                rawProps: { name: "children" },
                rawChildren: [],
              },
            ],
          }),
          { allowSlot: true, expectedSlots: ["children"] },
        ),
      };
    });
    const orphanCode = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [
          {
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            tsxPath: "/tmp/app/orgs/[org]/layout.tsx",
            moduleName: "layout_orgs_org",
            fieldName: "orgs_org",
            appMsgVariant: "LayoutOrgsOrg",
            viewFnName: "view_layout_orgs_org",
            params: ["org"],
            slotNames: [],
            parallelSlotIndices: [],
            ir: orphanLayoutEval,
          },
        ],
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
              root: validateAndLowerNode(jsx(Text, { children: "Home" })),
            },
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(orphanCode);
    const orphanResolver = sliceRustSection(
      orphanCode,
      "fn __resolve_orgs_org_params(",
      "pub fn from_pathname(",
    );
    assert.match(
      orphanResolver,
      /fn __resolve_orgs_org_params\(route: Option<&Route>, pathname: &str\) -> Option<String>\s*\{\s*None\s*\}/,
    );
    assert.ok(!orphanResolver.includes("if let Some(__draki_route)"));
  });

  test("emits full-tree track_node_if_active with lazy live text under devtools (tagged & untagged)", () => {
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
    assert.ok(code.includes("let devtools_active = devtools_hub.is_active();"));
    // Tagged nodes carry test_id + interned static tag + compact / lazy text tracking.
    assert.match(
      code,
      /__draki_dt_text\(\s*devtools_active,[\s\S]*?Some\("submit-btn"\),\s*"Button",\s*false,\s*"Save",\s*devtools_hub\s*\)/,
    );
    assert.match(
      code,
      /__draki_dt_text\(\s*devtools_active,[\s\S]*?Some\("status-label"\),\s*"Text",\s*false,\s*"Ready",\s*devtools_hub\s*\)/,
    );
    assert.match(
      code,
      /__dt_track_dyn\(\s*devtools_active,[\s\S]*?test_id:\s*Some\("name-input"\),\s*tag:\s*"Input",\s*clip_children:\s*false[\s\S]*?\|\|\s*Some\(\(AsRef::<str>::as_ref\(&state\.name\)\)\.to_string\(\)\)/,
    );
    assert.match(
      code,
      /__draki_dt_node\(\s*devtools_active,[\s\S]*?Some\("panel-box"\),\s*"Container",\s*false,\s*devtools_hub\s*\)/,
    );
    // Untagged nodes (Column + inner untagged Text) are ALSO tracked for full-tree inspection.
    assert.match(
      code,
      /__dt_s\(\s*devtools_active,[\s\S]*?"Text",\s*"Untagged",\s*devtools_hub\s*\)/,
    );
    // At least 6 tracked widgets (Column, Button, Text, Input, Container, untagged Text)
    const trackedCount = (
      code.match(/\b(?:__dt_n|__dt_s|__draki_dt_node|__draki_dt_text|__dt_track_dyn)\(\s*devtools_active\b/g) ??
      []
    ).length;
    assert.ok(trackedCount >= 6, `expected full-tree tracking (>=6 widgets), got ${trackedCount}`);

    const prodCode = generateGpuiAppRs(tree, "/tmp/src/generated", { devtools: false });
    assertValidRustSyntax(prodCode);
    assert.doesNotMatch(prodCode, /track_node_if_active\(|__dt_n\(|__draki_dt_node\(/);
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

  test("emits real native GPUI Slider, Select, ComboBox, Radio, DrakiQrCode, custom Tooltip + delay, Markdown size + onLinkClick, ScrollArea track_scroll, focus aliases, and Focus/SnapToEnd effects", () => {
    const pageEval = runWithEvalContext({}, (ctx) => {
      const [email, setEmail] = useUiState("", "email");
      const [volume, setVolume] = useUiState(42, "volume");
      const [themeChoice, setThemeChoice] = useUiState("Paper", "themeChoice");
      const [lang, setLang] = useUiState("Rust", "lang");
      const [clickedUrl, setClickedUrl] = useUiState("", "clickedUrl");
      const [showDetails] = useUiState(true, "showDetails");
      const preview = useMarkdown("# Welcome\n\n[Docs](https://draki.dev)", "preview");

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full h-full p-4 gap-3",
          children: [
            jsx(Input, {
              id: "email-field",
              value: email,
              placeholder: "you@example.com",
              onChange: setEmail,
            }),
            jsx(Slider, {
              min: 0,
              max: 100,
              step: 5,
              value: volume,
              onChange: setVolume,
              class: "w-full",
            }),
            jsx(Select, {
              options: ["Paper", "Obsidian", "Nord"],
              value: themeChoice,
              placeholder: "Choose theme",
              onChange: setThemeChoice,
            }),
            jsx(ComboBox, {
              options: ["Rust", "TypeScript", "Zig"],
              value: lang,
              placeholder: "Search language...",
              onSelect: setLang,
            }),
            jsx(Radio, {
              label: "Paper",
              value: "Paper",
              selected: themeChoice,
              onSelect: setThemeChoice,
            }),
            jsx(QrCode, {
              value: "https://draki.dev",
              cellSize: 6,
            }),
            jsx(QrCode, {
              value: email,
              totalSize: 200,
            }),
            jsx(Tooltip, {
              content: "Plain tip",
              delay: 300,
              children: jsx(Text, { children: "Hover plain" }),
            }),
            jsx(Tooltip, {
              delay: 150,
              content: jsxs(Column, {
                class: "p-2 gap-1",
                children: [
                  jsx(Text, { class: "font-mono text-xs", children: ["Email: ", email] }),
                  jsx(Show, {
                    when: showDetails,
                    children: jsx(Text, { children: "Verified" }),
                  }),
                ],
              }),
              children: jsx(Text, { children: "Hover custom" }),
            }),
            jsx(Markdown, {
              items: preview,
              onLinkClick: setClickedUrl,
              style: { fontSize: 16 },
            }),
            jsx(GpuiMarkdown, {
              id: "gpui-md",
              source: "# Inline",
              onLinkClick: setClickedUrl,
              style: { fontSize: 15 },
            }),
            jsx(ScrollArea, {
              id: "chat-feed",
              class: "w-full h-48",
              children: jsx(Text, { children: clickedUrl }),
            }),
            jsxs(Row, {
              class: "gap-2",
              children: [
                jsx(Button, { onClick: focus("email-field"), children: "Focus Email" }),
                jsx(Button, { onClick: focusNext(), children: "Next" }),
                jsx(Button, { onClick: focusPrevious(), children: "Prev" }),
                jsx(Button, { onClick: snapToEnd("chat-feed"), children: "Bottom" }),
              ],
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
        appDir: "/tmp/draki-gpui-native/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-native/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: pageEval,
          },
        ],
      },
      "/tmp/draki-gpui-native/src/generated",
    );

    assertValidRustSyntax(code);

    // Real native widgets (no fake stubs)
    assert.ok(code.includes("inputs.ensure_slider("));
    assert.ok(code.includes("gpui_component::slider::Slider::new(&__draki_slider_state)"));
    assert.ok(!code.includes("slider_dec"));
    assert.ok(!code.includes("slider_inc"));

    assert.ok(code.includes("inputs.ensure_select("));
    assert.ok(code.includes("gpui_component::select::Select::new(&__draki_select_state)"));
    assert.match(
      code,
      /inputs\.ensure_select\([^;]+,\s*false,\s*window,\s*cx,[^;]+\);[\s\S]*?\.placeholder\("Choose theme"\)/,
    );
    assert.match(
      code,
      /inputs\.ensure_select\([^;]+,\s*true,\s*window,\s*cx,[^;]+\);[\s\S]*?\.placeholder\("Search language\.\.\."\)/,
    );

    assert.ok(code.includes("gpui_component::radio::Radio::new("));
    assert.ok(code.includes('.label(gpui::SharedString::new_static("Paper"))'));

    assert.ok(code.includes("draki_gpui_core::DrakiQrCode::new("));
    assert.ok(code.includes(".cell_size(6.0_f32)"));
    assert.ok(code.includes(".total_size(200.0_f32)"));
    assert.ok(!code.includes('format!("QR: {}"'));

    // String + custom element Tooltip + delay
    assert.ok(
      code.includes(
        'gpui_component::tooltip::Tooltip::new(gpui::SharedString::new_static("Plain tip")).build(window, cx)',
      ),
    );
    assert.ok(code.includes("draki_gpui_core::element_tooltip(move |window, cx|"));
    assert.ok(code.includes(".tooltip_show_delay(std::time::Duration::from_millis(300u64))"));
    assert.ok(code.includes(".tooltip_show_delay(std::time::Duration::from_millis(150u64))"));
    assert.ok(code.includes("gpui_component::ActiveTheme::theme(cx).mono_font_family.clone()"));

    // Markdown size + on_link_click anchored directly to render_markdown_with_size calls
    assert.match(
      code,
      /draki_gpui_core::render_markdown_with_size\([^,]+,\s*[^,]+,\s*16\.0_f32\)/,
    );
    assert.match(
      code,
      /draki_gpui_core::render_markdown_with_size\([^,]+,\s*gpui::SharedString::new_static\("# Inline"\),\s*15\.0_f32\)/,
    );
    assert.ok(code.includes(".on_link_click("));

    // Focus alias on explicit Input id + ScrollArea track_scroll
    assert.ok(code.includes('inputs.register_focus_alias("email-field", "page_home_email-field")'));
    assert.ok(
      code.includes('inputs.ensure_scroll_handle("page_home_chat-feed", Some("chat-feed"))'),
    );
    assert.ok(code.includes(".track_scroll(&__draki_scroll_handle)"));

    // GpuiEffect focus / snap_to_end anchored to page_home update arms + runtime handlers
    const pageStart = code.indexOf("mod page_home {");
    const routeStart = code.indexOf("pub enum Route {");
    assert.ok(pageStart !== -1 && routeStart > pageStart, "expected mod page_home section");
    const pageMod = code.slice(pageStart, routeStart);
    assert.ok(pageMod.includes('super::GpuiEffect::Focus("email-field".to_string())'));
    assert.ok(pageMod.includes("super::GpuiEffect::FocusNext"));
    assert.ok(pageMod.includes("super::GpuiEffect::FocusPrevious"));
    assert.ok(pageMod.includes('super::GpuiEffect::SnapToEnd("chat-feed".to_string())'));
    assert.ok(code.includes("self.inputs.focus_by_id(&id, win, cx);"));
    assert.ok(code.includes("draki_gpui_core::InputHost::focus_next(win, cx);"));
    assert.ok(code.includes("draki_gpui_core::InputHost::focus_previous(win, cx);"));
    assert.ok(code.includes("self.inputs.snap_to_end(&id);"));
  });

  test("emits nested <For> (item_1/index_1 + loop_item each), Vec<Struct>, per-item HashMap useUiState, dynamic set_expr, composable AppMessage::Batch, and NumExpr arithmetic", () => {
    const contract: RustContractSpec = {
      rsPath: "/tmp/draki-gpui-reusability/app/page.rs",
      genTsPath: "/tmp/draki-gpui-reusability/app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      structs: [
        {
          name: "Meta",
          fields: [{ name: "owner", rustType: "String", tsType: "string" }],
        },
        {
          name: "Project",
          fields: [
            { name: "id", rustType: "usize", tsType: "number" },
            { name: "title", rustType: "String", tsType: "string" },
            { name: "active", rustType: "bool", tsType: "boolean" },
            { name: "tags", rustType: "Vec<String>", tsType: "readonly string[]" },
            { name: "meta", rustType: "Meta", tsType: "Meta" },
          ],
        },
      ],
      fields: [
        { name: "projects", rustType: "Vec<Project>", tsType: "readonly Project[]", autoSet: false, autoToggle: false },
        { name: "limit", rustType: "i32", tsType: "number", autoSet: false, autoToggle: false },
        { name: "name", rustType: "String", tsType: "string", autoSet: false, autoToggle: false },
      ],
      methods: [{ name: "save", kind: "action", params: [] }],
    };

    interface MetaExpr {
      readonly owner: StrExpr;
    }
    interface ProjectExpr {
      readonly id: NumExpr;
      readonly title: StrExpr;
      readonly active: BoolExpr;
      readonly tags: ListExpr<string>;
      readonly meta: MetaExpr;
    }
    interface Model {
      readonly projects: ListExpr<ProjectExpr>;
      readonly limit: NumExpr;
      readonly name: StrExpr;
    }

    const pageEval = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<Model>({
        structs: {
          Meta: { owner: "str" },
          Project: {
            id: "num",
            title: "str",
            active: "bool",
            tags: "list_str",
            meta: { struct: "Meta" },
          },
        },
        fields: {
          projects: { listStruct: "Project" },
          limit: "num",
          name: "str",
        },
      });
      const save = createContractAction<[]>("Save");
      const route = useRoute();
      const theme = useTheme();
      const [open, setOpen] = useUiState(false, "open");
      const [count, setCount] = useUiState(1, "count");
      const [title, setTitle] = useUiState("", "title");

      const scoreExpr = count.add(model.limit).mul(2).sub(1).div(3).rem(5);

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full p-4 gap-3",
          children: [
            jsx(Text, { children: ["Score: ", scoreExpr] }),
            jsxs(Row, {
              class: "gap-2",
              children: [
                jsx(Button, { onClick: setOpen(open.not()), children: "Flip" }),
                jsx(Button, { onClick: setCount(count.add(model.limit)), children: "Sum" }),
                jsx(Button, { onClick: setTitle(model.name), children: "CopyName" }),
                jsx(Button, {
                  onClick: batch(
                    undefined,
                    false,
                    setOpen(false),
                    setTitle.clear,
                    save,
                    route.push("/settings"),
                    route.clearError,
                    theme.toggle,
                  ),
                  children: "ComposableBatch",
                }),
              ],
            }),
            model.projects.each((p, idx) => {
              const [expanded, setExpanded] = useUiState(false, "expanded");
              const [note, setNote] = useUiState("", "note");
              const [rowScore, setRowScore] = useUiState(0, "rowScore");
              const [rowTags, setRowTags] = useUiState(["init"] as const, "rowTags");
              return jsx(Container, {
                "data-expanded": expanded,
                class: "p-2 data-[expanded]:bg-zinc-100",
                children: jsxs(Column, {
                  class: "gap-1",
                  children: [
                    jsxs(Row, {
                      class: "gap-2",
                      children: [
                        jsx(Text, { children: [idx, ": ", p.title, " by ", p.meta.owner] }),
                        jsx(Button, { onClick: setExpanded.toggle, children: "ToggleRow" }),
                        jsx(Button, { onClick: setRowScore.inc(2), children: "IncRow" }),
                        jsx(Button, { onClick: setNote(p.title), children: "CopyTitle" }),
                        jsx(Button, {
                          onClick: batch(setTitle(p.title), setCount(idx)),
                          children: "SelectRow",
                        }),
                        jsx(Button, {
                          onClick: batch(
                            setRowTags.push(note),
                            setRowTags.removeAt(0),
                            setRowTags.clear,
                          ),
                          children: "MutateRowTags",
                        }),
                      ],
                    }),
                    jsx(Input, { value: note, onChange: setNote, placeholder: "Row note" }),
                    jsx(Show, {
                      when: expanded,
                      children: jsxs(Column, {
                        children: [
                          jsx(Text, { children: ["Score: ", rowScore, " Note: ", note] }),
                          p.tags.each((tag, tagIdx) => {
                            const [tagSelected, setTagSelected] = useUiState(false, "tagSelected");
                            return jsxs(Row, {
                              children: [
                                jsx(Button, {
                                  onClick: setTagSelected.toggle,
                                  "data-selected": tagSelected,
                                  class: "px-2 py-1 data-[selected]:bg-blue-600",
                                  children: [tagIdx, ":", tag],
                                }),
                              ],
                            });
                          }),
                        ],
                      }),
                    }),
                  ],
                }),
              });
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

    const settingsRoot = validateAndLowerNode(jsx(Text, { children: "Settings" }));

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-reusability/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-reusability/app/page.tsx",
            rsPath: contract.rsPath,
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            contract,
            ir: pageEval,
          },
          {
            segments: [{ kind: "static", name: "settings" }],
            tsxPath: "/tmp/draki-gpui-reusability/app/settings/page.tsx",
            variantName: "Settings",
            moduleName: "page_settings",
            appMsgVariant: "PageSettings",
            viewFnName: "view_page_settings",
            params: [],
            layoutIndices: [],
            ir: {
              version: 1,
              kind: "page",
              source: "app/settings/page.tsx",
              root: settingsRoot,
            },
          },
        ],
      },
      "/tmp/draki-gpui-reusability/src/generated",
    );

    assertValidRustSyntax(code);

    // NumExpr arithmetic ops
    assert.ok(code.includes("draki_ops::num_add("));
    assert.ok(code.includes("draki_ops::num_sub("));
    assert.ok(code.includes("draki_ops::num_mul("));
    assert.ok(code.includes("draki_ops::num_div("));
    assert.ok(code.includes("draki_ops::num_rem("));

    // Loop-scoped per-item HashMap state declarations + reads + mutations
    assert.ok(code.includes("pub expanded: std::collections::HashMap<usize, bool>,"));
    assert.ok(code.includes("pub note: std::collections::HashMap<usize, String>,"));
    assert.ok(code.includes("pub row_score: std::collections::HashMap<usize, i32>,"));
    assert.ok(code.includes("pub row_tags: std::collections::HashMap<usize, Vec<String>>,"));
    assert.ok(code.includes("pub tag_selected: std::collections::HashMap<String, bool>,"));
    assert.ok(code.includes("state.ui.expanded.get(&index).copied().unwrap_or(false)"));
    assert.ok(code.includes('state.ui.note.get(&index).map(|s| s.as_str()).unwrap_or("")'));
    assert.ok(
      code.includes(
        'state.ui.tag_selected.get(&draki_ops::str_concat(draki_ops::str_concat(draki_ops::str_fmt("", index, ""), "\\u{1f}"), draki_ops::str_fmt("", index_1, ""))).copied().unwrap_or(false)',
      ),
    );
    assert.ok(code.includes("self.expanded.entry(v).or_insert(false)"));
    assert.ok(code.includes("self.note.insert(v0, v1);"));

    // Nested <For> unique loop variables & loop_item iteration
    assert.ok(code.includes("let __draki_iter = (state.data.projects.iter()).enumerate(); let mut __draki_items: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index, item) in __draki_iter"));
    assert.ok(code.includes("let __draki_iter = (item.tags.iter()).enumerate(); let mut __draki_items: Vec<gpui::AnyElement> = Vec::with_capacity(__draki_iter.size_hint().0); #[allow(unused_variables)] for (index_1, item_1) in __draki_iter"));
    assert.ok(code.includes("item.title"));
    assert.ok(code.includes("item.meta.owner"));

    // Dynamic set_expr variants + call sites
    assert.ok(code.includes("SetOpen(bool)"));
    assert.ok(code.includes("SetCount(i32)"));
    assert.ok(code.includes("SetTitle(String)"));
    assert.ok(code.includes("BatchTitle(String, i32)"));

    // Composable AppMessage::Batch with route + router + theme + local + contract actions
    assert.ok(code.includes("Batch(Vec<AppMessage>),"));
    assert.ok(code.includes("fn contains_theme_msg(&self) -> bool"));
    assert.ok(code.includes("AppMessage::Batch(msgs) => {"));
    assert.ok(code.includes("AppMessage::Batch(vec!["));
    assert.ok(code.includes('RouterMessage::Push(Location::parse("/settings"))'));
    assert.ok(code.includes("RouterMessage::ClearError"));
    assert.ok(code.includes("ThemeMessage::Toggle"));
  });

  test("emits native GPUI <Lottie> with baked DrakiLottieSpec constants, deduplication, and dynamic playing", () => {
    const spinnerJson = {
      v: "5.7.0",
      fr: 30,
      ip: 0,
      op: 10,
      w: 120,
      h: 120,
      layers: [
        {
          ty: 4,
          ip: 0,
          op: 10,
          ks: {
            o: { a: 0, k: 100 },
            r: { a: 0, k: 0 },
            p: { a: 0, k: [60, 60] },
            a: { a: 0, k: [0, 0] },
            s: { a: 0, k: [100, 100] },
          },
          shapes: [
            {
              ty: "rc",
              p: { a: 0, k: [0, 0] },
              s: { a: 0, k: [40, 40] },
              r: { a: 0, k: 6 },
            },
            {
              ty: "fl",
              c: { a: 0, k: [0.23, 0.51, 0.96, 1] },
              o: { a: 0, k: 90 },
            },
            {
              ty: "st",
              c: { a: 0, k: [0.06, 0.09, 0.16, 1] },
              o: { a: 0, k: 100 },
              w: { a: 0, k: 2 },
              lc: 2,
              lj: 2,
            },
          ],
        },
      ],
    };

    const badgeJson = {
      ...spinnerJson,
      w: 64,
      h: 64,
      fr: 24,
    };

    const pageEval = (() => {
      // keep try/finally wrapping registration & emission below
      return null;
    })();
    void pageEval;
    try {
      const lottiePageEval = runWithEvalContext({}, (ctx) => {
        const [playing, setPlaying] = useUiState(true, "playing");
        const spinner = localLottie(spinnerJson);
        const badge = localLottie(badgeJson);

        const root = validateAndLowerNode(
          jsxs(Column, {
            class: "gap-4 p-4",
            children: [
              jsx(Lottie, {
                src: spinner,
                speed: 1.5,
                loop: false,
                playing,
                class: "w-24 h-24",
              }),
              // Reusing the same baked asset should intern to the same LOTTIE_ASSET_0 constant
              jsx(Lottie, {
                src: spinner,
                class: "w-12 h-12",
              }),
              jsx(Lottie, {
                src: badge,
                speed: 0.75,
                loop: true,
                playing: false,
              }),
              jsx(Button, { onClick: setPlaying.toggle, children: "Toggle" }),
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
          appDir: "/tmp/draki-gpui-lottie/app",
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              segments: [],
              tsxPath: "/tmp/draki-gpui-lottie/app/page.tsx",
              variantName: "Home",
              moduleName: "page_home",
              appMsgVariant: "PageHome",
              viewFnName: "view_page_home",
              params: [],
              layoutIndices: [],
              ir: lottiePageEval,
            },
          ],
        },
        "/tmp/draki-gpui-lottie/src/generated",
      );

      assertValidRustSyntax(code);
      assert.match(
        code,
        /const LOTTIE_ASSET_0: draki_gpui_core::lottie::DrakiLottieSpec = draki_gpui_core::lottie::DrakiLottieSpec \{ width: 120\.0_f32, height: 120\.0_f32, fps: 30\.0_f32, ops: &\[\d+/,
      );
      assert.match(
        code,
        /const LOTTIE_ASSET_1: draki_gpui_core::lottie::DrakiLottieSpec = draki_gpui_core::lottie::DrakiLottieSpec \{ width: 64\.0_f32, height: 64\.0_f32, fps: 24\.0_f32, ops: &\[\d+/,
      );
      assert.ok(!code.includes("LOTTIE_ASSET_2"));
      assert.ok(code.includes("draki_gpui_core::lottie::DrakiLottieShape {"));
      assert.ok(code.includes("draki_gpui_core::lottie::rgba8("));
      assert.equal((code.match(/&LOTTIE_ASSET_0\b/g) ?? []).length, 2);
      assert.equal((code.match(/&LOTTIE_ASSET_1\b/g) ?? []).length, 1);
      assert.match(
        code,
        /draki_gpui_core::DrakiLottie::new\([^,]+,\s*&LOTTIE_ASSET_0\)\.speed\(1\.5_f32\)\.looping\(false\)\.playing\(state\.playing\)\.w\(gpui::px\(96\.0_f32\)\)\.h\(gpui::px\(96\.0_f32\)\)/,
      );
      assert.match(
        code,
        /draki_gpui_core::DrakiLottie::new\([^,]+,\s*&LOTTIE_ASSET_0\)\.speed\(1\.0_f32\)\.looping\(true\)\.playing\(true\)\.w\(gpui::px\(48\.0_f32\)\)\.h\(gpui::px\(48\.0_f32\)\)/,
      );
      assert.match(
        code,
        /draki_gpui_core::DrakiLottie::new\([^,]+,\s*&LOTTIE_ASSET_1\)\.speed\(0\.75_f32\)\.looping\(true\)\.playing\(false\)/,
      );
    } finally {
      clearRegisteredLotties();
    }
  });

  test("emits stable keyed <For key={...}> and scoped_by_key HashMap<String, T> state, setters, and actions", () => {
    const pageEval = runWithEvalContext({}, (ctx) => {
      const [rows] = useUiState(
        [
          { id: "row-a", label: "Alpha" },
          { id: "row-b", label: "Beta" },
        ],
        "rows",
      );
      const [targetIdx] = useUiState(0, "targetIdx");

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "gap-2 p-4",
          children: [
            jsx(For, {
              each: rows,
              key: (item) => item.id,
              children: (item) => {
                const [expanded, setExpanded] = useUiState(false, "expanded");
                const [note, setNote] = useUiState("", "note");
                const [clicks, setClicks] = useUiState(0, "clicks");
                const [score, setScore] = useUiState(10, "score");
                const [rating, setRating] = useUiState(0.5, "rating");
                const [prio, setPrio] = useUiState("low", "prio");
                const [tags, setTags] = useUiState(["base"] as const, "tags");
                const [meta, setMeta] = useUiState(
                  { pinned: false, alias: "default" },
                  "meta",
                );

                return jsxs(Column, {
                  class: "gap-1 p-2",
                  children: [
                    jsxs(Row, {
                      class: "gap-2 items-center",
                      children: [
                        jsx(Text, {
                          children: [item.id, ":", item.label, " (", clicks, "/", score, "/", rating, "/", prio, "/", meta.alias, ")"],
                        }),
                        jsx(Switch, {
                          checked: expanded,
                          onToggle: setExpanded,
                          label: "Open",
                        }),
                        jsx(Slider, {
                          min: 0,
                          max: 100,
                          value: score,
                          onChange: setScore,
                        }),
                        jsx(Button, {
                          onClick: batch(
                            setExpanded.toggle,
                            setClicks.inc(1),
                            setScore.inc(1),
                            setRating.dec(0.1),
                            setPrio.cycle(["low", "med", "high"]),
                            setTags.push(note),
                            setTags.removeAt(targetIdx),
                            setMeta.toggleField("pinned"),
                          ),
                          children: "UpdateKeyed",
                        }),
                        jsx(Button, {
                          onClick: batch(setTags.clear, setNote.clear, setMeta.reset),
                          children: "ResetKeyed",
                        }),
                        jsx(Tooltip, {
                          content: jsx(Button, { children: "Tip" }),
                          children: jsx(Text, { children: "Info" }),
                        }),
                      ],
                    }),
                    jsx(Input, {
                      value: note,
                      onChange: setNote,
                      placeholder: "Per-key note...",
                    }),
                    jsx(Show, {
                      when: meta.pinned,
                      children: jsx(Text, { children: "Pinned!" }),
                    }),
                  ],
                });
              },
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
        appDir: "/tmp/draki-gpui-keyed/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-keyed/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: pageEval,
          },
        ],
      },
      "/tmp/draki-gpui-keyed/src/generated",
    );

    assertValidRustSyntax(code);

    // HashMap<String, T> declarations for all scoped_by_key state kinds
    assert.ok(code.includes("pub expanded: std::collections::HashMap<String, bool>,"));
    assert.ok(code.includes("pub note: std::collections::HashMap<String, String>,"));
    assert.ok(code.includes("pub clicks: std::collections::HashMap<String, i32>,"));
    assert.ok(code.includes("pub score: std::collections::HashMap<String, f32>,"));
    assert.ok(code.includes("pub rating: std::collections::HashMap<String, f32>,"));
    assert.ok(code.includes("pub prio: std::collections::HashMap<String, String>,"));
    assert.ok(code.includes("pub tags: std::collections::HashMap<String, Vec<String>>,"));
    assert.ok(code.includes("pub meta: std::collections::HashMap<String, UiMeta>,"));

    // Stable key reads with initial fallbacks
    assert.ok(code.includes("state.expanded.get(AsRef::<str>::as_ref(&item.id)).copied().unwrap_or(false)"));
    assert.ok(code.includes('state.note.get(AsRef::<str>::as_ref(&item.id)).map(|s| s.as_str()).unwrap_or("")'));
    assert.ok(code.includes('state.meta.get(AsRef::<str>::as_ref(&item.id)).map(|s| s.alias.as_str()).unwrap_or("default")'));
    assert.ok(code.includes("state.meta.get(AsRef::<str>::as_ref(&item.id)).map(|s| s.pinned).unwrap_or(false)"));

    // Keyed setters pre-bind String key outside `'static` closures and clone inside
    assert.ok(code.includes("SetExpanded(String, bool)"));
    assert.ok(code.includes("SetScore(String, f32)"));
    assert.ok(code.includes("SetNote(String, String)"));
    assert.ok(code.includes("let __draki_scope_key = item.id.to_string();"));
    assert.ok(code.includes("__draki_scope_key.clone()"));

    // Batched multi-op keyed action shares one String key param and clones before final move
    assert.ok(code.includes("BatchExpanded(String, usize)"));
    assert.ok(code.includes("self.expanded.entry(v0.clone()).or_insert(false)"));
    assert.ok(code.includes("let __entry = self.meta.entry(v0).or_insert_with(||"));

    // Unique loop-safe keyed ElementId & InputHost keys anchored to __draki_key_0 (zero-format ElementId)
    assert.ok(code.includes("let __draki_key_0 = gpui::SharedString::new(&item.id);"));
    assert.match(code, /\(__draki_key_0\.clone\(\), \d+usize\)/);
    assert.ok(!/gpui::SharedString::from\(format!\("page_home_draki_[^"]+",\s*__draki_key_0\)\)/.test(code));
    assert.match(code, /&format!\("page_home_draki_input_[^"]+",\s*__draki_key_0\)/);
  });

  test("emits pure-TSX struct & struct_list useUiState with all 7 ops, literal_string_list, and list derivations", () => {
    const pageEval = runWithEvalContext({}, (ctx) => {
      const [draftTitle, setDraftTitle] = useUiState("Ship GPUI", "draftTitle");
      const [selectedIdx] = useUiState(1, "selectedIdx");
      const [profile, setProfile] = useUiState(
        {
          displayName: "Ada",
          active: true,
          level: 3,
          rating: 4.5,
          tags: ["rust", "gpui"],
        },
        "profile",
      );
      const [tasks, setTasks] = useUiState(
        [
          { id: "t1", title: "Lottie", done: false, weight: 1, progress: 0.25, labels: ["p0"] },
          { id: "t2", title: "Structs", done: true, weight: 2, progress: 1.0, labels: [] as string[] },
        ],
        "tasks",
      );

      const pending = tasks.filter((t) => t.done.not());
      const titles = tasks.map((t) => t.title);
      const weights = tasks.map((t) => t.weight);
      const doneCount = tasks.count((t) => t.done);
      const anyDone = tasks.any((t) => t.done);
      const allDone = tasks.all((t) => t.done);
      const firstDone = tasks.find((t) => t.done);
      const firstItem = tasks.get(0);

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "gap-3 p-4",
          children: [
            jsx(Text, {
              children: [
                profile.displayName,
                " lvl=",
                profile.level,
                " rating=",
                profile.rating,
                " done=",
                doneCount,
                " total=",
                tasks.len(),
                " weights=",
                weights.len(),
              ],
            }),
            jsx(Show, {
              when: profile.active.and(anyDone).and(allDone.not()).and(firstDone.isSome()).and(firstItem.isSome()),
              children: jsx(Text, { children: "Active workspace" }),
            }),
            jsx(Input, { value: draftTitle, onChange: setDraftTitle }),
            jsxs(Row, {
              class: "gap-2",
              children: [
                // 1. set_struct_field (static literals + literal_string_list + dynamic expr)
                jsx(Button, {
                  onClick: batch(
                    setProfile.setField("displayName", draftTitle),
                    setProfile.setField("level", 4),
                    setProfile.setField("rating", 4.9),
                    setProfile.setField("tags", ["gpui", "native"]),
                  ),
                  children: "UpdateProfile",
                }),
                // 2. toggle_struct_field
                jsx(Button, {
                  onClick: setProfile.toggleField("active"),
                  children: "ToggleProfileActive",
                }),
                // 3. reset_struct
                jsx(Button, {
                  onClick: setProfile.reset,
                  children: "ResetProfile",
                }),
                // 4. push_struct (mix of static literals + dynamic expr + literal_string_list)
                jsx(Button, {
                  onClick: setTasks.push({
                    id: "t3",
                    title: draftTitle,
                    done: false,
                    weight: 3,
                    progress: 0.0,
                    labels: ["new", "gpui"],
                  }),
                  children: "PushTask",
                }),
                // 5. update_struct_at (dynamic index + dynamic/static patch fields)
                jsx(Button, {
                  onClick: setTasks.updateAt(selectedIdx, {
                    title: draftTitle,
                    done: true,
                    labels: profile.tags,
                  }),
                  children: "UpdateSelectedTask",
                }),
                // 6. toggle_struct_at (literal index)
                jsx(Button, {
                  onClick: setTasks.toggleAt(0, "done"),
                  children: "ToggleFirst",
                }),
                // 7. reset_struct_list + clear_list + remove_at(dynamic index)
                jsx(Button, {
                  onClick: setTasks.reset,
                  children: "ResetTasks",
                }),
                jsx(Button, {
                  onClick: setTasks.clear,
                  children: "ClearTasks",
                }),
                jsx(Button, {
                  onClick: setTasks.removeAt(selectedIdx),
                  children: "RemoveSelected",
                }),
              ],
            }),
            pending.each(
              (task, idx) =>
                jsxs(Row, {
                  class: "gap-2",
                  children: [
                    jsx(Text, { children: [idx, ": ", task.title, " (", task.weight, ")"] }),
                    jsx(Button, {
                      onClick: setTasks.toggleAt(idx, "done"),
                      children: "Toggle",
                    }),
                    jsx(Button, {
                      onClick: setTasks.updateAt(idx, { title: "Edited", progress: 0.8 }),
                      children: "Rename",
                    }),
                    jsx(Button, {
                      onClick: setTasks.removeAt(idx),
                      children: "Delete",
                    }),
                  ],
                }),
              { key: (t) => t.id },
            ),
            titles.each((title) => jsx(Text, { children: title })),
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
        appDir: "/tmp/draki-gpui-structs/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-structs/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: pageEval,
          },
        ],
      },
      "/tmp/draki-gpui-structs/src/generated",
    );

    assertValidRustSyntax(code);

    // Generated structs & fields
    assert.ok(code.includes("#[derive(Debug, Clone, PartialEq)]"));
    assert.ok(code.includes("pub struct UiProfile {"));
    assert.ok(code.includes("pub display_name: String,"));
    assert.ok(code.includes("pub active: bool,"));
    assert.ok(code.includes("pub level: i32,"));
    assert.ok(code.includes("pub rating: f32,"));
    assert.ok(code.includes("pub tags: Vec<String>,"));
    assert.ok(code.includes("pub struct UiTasksItem {"));
    assert.ok(code.includes("pub profile: UiProfile,"));
    assert.ok(code.includes("pub tasks: Vec<UiTasksItem>,"));
    assert.ok(code.includes("impl Default for State"));

    // All 7 new LocalStateOp mutations + clear_list + remove_at
    assert.ok(
      code.includes(
        "if self.profile.display_name != v { self.profile.display_name = v; __mark_dirty(); }",
      ),
    );
    assert.ok(
      code.includes("if self.profile.level != 4 { self.profile.level = 4; __mark_dirty(); }"),
    );
    assert.ok(
      code.includes(
        "if self.profile.rating != 4.9_f32 { self.profile.rating = 4.9_f32; __mark_dirty(); }",
      ),
    );
    assert.ok(
      code.includes(
        'if self.profile.tags.as_slice() != ["gpui", "native"] { self.profile.tags = vec!["gpui".to_string(), "native".to_string()]; __mark_dirty(); }',
      ),
    );
    assert.ok(code.includes("self.profile.active = !self.profile.active;"));
    assert.ok(code.includes("self.profile = UiProfile {"));
    assert.ok(code.includes("self.tasks.push(UiTasksItem {"));
    assert.match(
      code,
      /if let Some\(__item\) = self\.tasks\.get_mut\(v0\) \{[\s\S]*?__item\.title = v1;[\s\S]*?__item\.done = true;[\s\S]*?__item\.labels = v2;/,
    );
    assert.match(
      code,
      /if let Some\(__item\) = self\.tasks\.get_mut\(v\) \{[\s\S]*?__item\.title = "Edited"\.to_string\(\);[\s\S]*?__item\.progress = 0\.8_f32;/,
    );
    assert.ok(code.includes("__item.done = !__item.done;"));
    assert.match(
      code,
      /\{\s*let __next = vec!\[UiTasksItem \{[^;]+\];\s*if self\.tasks != __next \{ self\.tasks = __next; __mark_dirty\(\); \}\s*\}/,
    );
    assert.ok(code.includes("if !self.tasks.is_empty() { self.tasks.clear(); __mark_dirty(); }"));
    assert.match(
      code,
      /if v < self\.tasks\.len\(\) \{\s*self\.tasks\.remove\(v\);\s*__mark_dirty\(\);\s*\}/,
    );

    // List derivations (.filter -> filter_ref on read-only <For>, .map with non-Copy clone & Copy direct, .count, .any, .all, .find, .get, .len)
    assert.ok(code.includes("draki_ops::filter_ref(&state.tasks, |"));
    assert.ok(code.includes(".title.clone())"));
    assert.match(code, /draki_ops::map\(&state\.tasks, \|(__u\d+)\| \1\.weight\)/);
    assert.ok(code.includes("draki_ops::count(&state.tasks, |"));
    assert.ok(code.includes("draki_ops::any(&state.tasks, |"));
    assert.ok(code.includes("draki_ops::all(&state.tasks, |"));
    assert.ok(code.includes("draki_ops::find(&state.tasks, |"));
    assert.ok(code.includes("draki_ops::get(&state.tasks, 0)"));
    assert.ok(code.includes("draki_ops::len(&state.tasks)"));
  });

  test("emits GPUI dynamic inline styles for numeric and color props and omits hex parser when unused", () => {
    // 1. Numeric-only dynamic styles -> must NOT emit __draki_parse_hex_color
    const numericOnlyEval = runWithEvalContext({}, (ctx) => {
      const [w] = useUiState(240, "w");
      const [h] = useUiState(120, "h");
      const [alpha] = useUiState(0.75, "alpha");
      const [radius] = useUiState(12, "radius");
      const [pad] = useUiState(16, "pad");
      const [gap] = useUiState(8, "gap");
      const [fontSize] = useUiState(18, "fontSize");

      const root = validateAndLowerNode(
        jsx(Column, {
          style: {
            width: w,
            height: h,
            minWidth: w.sub(40),
            maxWidth: w.add(100),
            minHeight: h.sub(20),
            maxHeight: h.add(80),
            opacity: alpha,
            borderRadius: radius,
            borderWidth: gap,
            padding: pad,
            gap,
          },
          children: jsx(Text, {
            style: { fontSize },
            children: "Sized",
          }),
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

    const numericCode = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-dyn-num/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-dyn-num/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: numericOnlyEval,
          },
        ],
      },
      "/tmp/draki-gpui-dyn-num/src/generated",
    );

    assertValidRustSyntax(numericCode);
    assert.ok(!numericCode.includes("fn __draki_parse_hex_color("));
    assert.ok(numericCode.includes(".w(gpui::px(((state.w) as f32).max(0.0_f32)))"));
    assert.ok(numericCode.includes(".h(gpui::px(((state.h) as f32).max(0.0_f32)))"));
    assert.ok(numericCode.includes(".min_w(gpui::px("));
    assert.ok(numericCode.includes(".max_w(gpui::px("));
    assert.ok(numericCode.includes(".min_h(gpui::px("));
    assert.ok(numericCode.includes(".max_h(gpui::px("));
    assert.ok(numericCode.includes(".opacity(((state.alpha) as f32).clamp(0.0_f32, 1.0_f32))"));
    assert.ok(numericCode.includes(".rounded(gpui::px(((state.radius) as f32).max(0.0_f32)))"));
    assert.ok(numericCode.includes(".border(gpui::px(((state.gap) as f32).max(0.0_f32)))"));
    assert.ok(numericCode.includes(".p(gpui::px(((state.pad) as f32).max(0.0_f32)))"));
    assert.ok(numericCode.includes(".gap(gpui::px(((state.gap) as f32).max(0.0_f32)))"));
    assert.ok(numericCode.includes(".text_size(gpui::px(((state.font_size) as f32).max(1.0_f32)))"));

    // 2. Dynamic color styles -> emits __draki_parse_hex_color and applies bg/text_color/border_color safely
    const colorEval = runWithEvalContext({}, (ctx) => {
      const [bgHex] = useUiState("#2563eb", "bgHex");
      const [active] = useUiState(true, "active");
      const [borderHex] = useUiState("#1e40af", "borderHex");
      const textHex = active.select("#ffffff", "#cbd5e1");

      const root = validateAndLowerNode(
        jsx(Container, {
          class: "p-4 rounded-lg",
          style: {
            backgroundColor: bgHex,
            borderColor: borderHex,
          },
          children: jsx(Text, {
            style: { color: textHex },
            children: "Themed",
          }),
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

    const colorCode = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-dyn-color/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-dyn-color/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: colorEval,
          },
        ],
      },
      "/tmp/draki-gpui-dyn-color/src/generated",
    );

    assertValidRustSyntax(colorCode);
    assert.ok(colorCode.includes("fn __draki_parse_hex_color(raw: &str) -> Option<gpui::Hsla>"));
    assert.ok(
      colorCode.includes(
        "if let Some(__c) = __draki_parse_hex_color(AsRef::<str>::as_ref(&state.bg_hex)) { __el = __el.bg(__c); }",
      ),
    );
    assert.ok(
      colorCode.includes(
        "if let Some(__c) = __draki_parse_hex_color(AsRef::<str>::as_ref(&state.border_hex)) { __el = __el.border_color(__c); }",
      ),
    );
    assert.ok(
      colorCode.includes(
        'if let Some(__c) = __draki_parse_hex_color(AsRef::<str>::as_ref(&draki_ops::select_str(state.active, "#ffffff", "#cbd5e1"))) { __el = __el.text_color(__c); }',
      ),
    );
  });

  test("emits GPUI <ScrollArea onScroll> with non-deprecated .on_scroll, window.defer, threshold guard, payload setters, unit actions, and keyed setters", () => {
    const onContractScroll = createContractAction<[number]>("OnScroll", { payload: true });
    const onContractScrolledUnit = createContractAction("ScrolledUnit");

    const contract: RustContractSpec = {
      rsPath: "/tmp/draki-gpui-scroll/app/page.rs",
      structName: "ScrollContract",
      messageName: "Message",
      hasNewConstructor: false,
      fields: [],
      enums: [],
      methods: [
        {
          kind: "action",
          name: "on_scroll",
          params: [{ name: "y", rustType: "f32" }],
          onMount: false,
        },
        {
          kind: "action",
          name: "scrolled_unit",
          params: [],
          onMount: false,
        },
      ],
    };

    const pageEval = runWithEvalContext({}, (ctx) => {
      const [scrollY, setScrollY] = useUiState(0.5, "scrollY");
      const [scrollPx, setScrollPx] = useUiState(0, "scrollPx");
      const [scrollText, setScrollText] = useUiState("", "scrollText");
      const [didScroll, setDidScroll] = useUiState(false, "didScroll");
      const [panes] = useUiState([{ id: "left" }, { id: "right" }], "panes");

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "w-full h-full gap-2",
          children: [
            jsx(Text, { children: [scrollY, " / ", scrollPx, " / ", scrollText, " / ", didScroll] }),
            jsx(ScrollArea, {
              id: "float-feed",
              onScroll: setScrollY,
              children: jsx(Text, { children: "Float feed" }),
            }),
            jsx(ScrollArea, {
              id: "int-feed",
              onScroll: setScrollPx,
              children: jsx(Text, { children: "Int feed" }),
            }),
            jsx(ScrollArea, {
              id: "str-feed",
              onScroll: setScrollText.format("Y={}"),
              children: jsx(Text, { children: "String feed" }),
            }),
            jsx(ScrollArea, {
              id: "unit-local-feed",
              onScroll: setDidScroll(true),
              children: jsx(Text, { children: "Unit local" }),
            }),
            jsx(ScrollArea, {
              id: "contract-payload-feed",
              onScroll: onContractScroll,
              children: jsx(Text, { children: "Contract payload" }),
            }),
            jsx(ScrollArea, {
              id: "contract-unit-feed",
              onScroll: onContractScrolledUnit,
              children: jsx(Text, { children: "Contract unit" }),
            }),
            jsx(For, {
              each: panes,
              key: (p) => p.id,
              children: (p) => {
                const [paneY, setPaneY] = useUiState(0.5, "paneY");
                return jsx(ScrollArea, {
                  onScroll: setPaneY,
                  children: jsx(Text, { children: [p.id, ":", paneY] }),
                });
              },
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
        appDir: "/tmp/draki-gpui-scroll/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-scroll/app/page.tsx",
            rsPath: contract.rsPath,
            contract,
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: pageEval,
          },
        ],
      },
      "/tmp/draki-gpui-scroll/src/generated",
    );

    assertValidRustSyntax(code);
    // Must use GPUI 0.3's non-deprecated `.on_scroll`, never deprecated `.on_scroll_wheel`.
    assert.ok(code.includes(".on_scroll({"));
    assert.ok(!code.includes(".on_scroll_wheel("));
    assert.ok(code.includes("window.defer(cx, move |window, cx|"));
    assert.ok(code.includes("(-f32::from(__draki_scroll_h_d.offset().y)).max(0.0_f32)"));
    assert.ok(code.includes("(__draki_scroll_y - __draki_scroll_last_d.get()).abs() >= 0.5_f32"));
    assert.ok(code.includes("__draki_scroll_last_d.set(__draki_scroll_y);"));

    // Payload setter variants (float f32, int i32, formatted String, contract f32)
    assert.ok(code.includes("UiMessage::SetScrollY(__draki_scroll_y)"));
    assert.ok(code.includes("UiMessage::SetScrollPx(__draki_scroll_y.round() as i32)"));
    assert.ok(code.includes("UiMessage::FormatScrollText(__draki_scroll_y.to_string())"));
    assert.ok(code.includes("page_home_msg::Message::OnScroll(__draki_scroll_y)"));

    // Unit actions (both local and contract)
    assert.ok(code.includes("UiMessage::SetDidScroll"));
    assert.ok(code.includes("page_home_msg::Message::ScrolledUnit"));

    // Keyed <For> scoped ScrollArea setter pre-binds and clones __draki_scope_key for defer
    assert.ok(code.includes("SetPaneY(String, f32)"));
    assert.ok(code.includes("let __draki_scope_key = item.id.to_string();"));
    assert.ok(code.includes("let __draki_scope_key = __draki_scope_key.clone();"));
    assert.ok(code.includes("UiMessage::SetPaneY(__draki_scope_key.clone(), __draki_scroll_y)"));
  });

  test("emits GPUI nested structs (depth-first deduplicated), empty schema-backed struct lists, set_struct, literal_struct, literal_struct_list, and nested field paths", () => {
    const taskSchema = structSchema({
      id: "string",
      title: "string",
      done: "bool",
      score: "float",
      meta: {
        author: "string",
        views: "int",
        verified: "bool",
      },
      subtasks: [{ label: "string", done: "bool" }],
    });

    const pageEval = runWithEvalContext({}, (ctx) => {
      const [otherUser] = useUiState(
        {
          name: "Grace",
          profile: {
            fullBio: "Compiler pioneer",
            level: 9,
            verified: true,
            address: { city: "NYC", zipCode: 10001 },
          },
          badges: [{ id: 1, title: "Legend" }],
        },
        "otherUser",
      );

      const [user, setUser] = useUiState(
        {
          name: "Ada",
          profile: {
            fullBio: "Rust dev",
            level: 3,
            verified: false,
            address: { city: "London", zipCode: 20002 },
          },
          badges: [{ id: 1, title: "Core" }],
        },
        "user",
      );

      const [tasks, setTasks] = useUiState([], { name: "tasks", schema: taskSchema });

      const [metrics, setMetrics] = useUiState(
        { label: "CPU", usage: 0, samples: [] },
        {
          name: "metrics",
          schema: { label: "string", usage: "float", samples: [{ ts: "int", val: "float" }] },
        },
      );

      const [boards] = useUiState([{ id: "b1", title: "Board 1" }], "boards");
      const topAuthors = tasks.map((t) => t.meta.author);
      const topViews = tasks.map((t) => t.meta.views);

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "gap-2 p-4",
          children: [
            jsx(Text, {
              children: [
                user.profile.fullBio,
                " @ ",
                user.profile.address.city,
                " cpu=",
                metrics.usage,
                " authors=",
                topAuthors.len(),
                " views=",
                topViews.len(),
              ],
            }),
            jsx(Button, {
              onClick: setUser.setField("profile.fullBio", "Systems dev"),
              children: "SetBio",
            }),
            jsx(Button, {
              onClick: setUser.setField("profile.address.zipCode", 30303),
              children: "SetZip",
            }),
            jsx(Button, {
              onClick: setUser.setField("profile", {
                fullBio: "Updated",
                level: user.profile.level.add(1),
                verified: true,
                address: { city: "Paris", zipCode: 75001 },
              }),
              children: "SetWholeProfile",
            }),
            jsx(Button, {
              onClick: setUser.setField("profile", otherUser.profile),
              children: "CopyProfile",
            }),
            jsx(Button, {
              onClick: setUser.toggleField("profile.verified"),
              children: "ToggleVerified",
            }),
            jsx(Button, {
              onClick: setUser.setField("badges", [{ id: 2, title: "Lead" }]),
              children: "SetBadges",
            }),
            jsx(Button, {
              onClick: setUser.setField("badges", otherUser.badges),
              children: "CopyBadges",
            }),
            jsx(Button, {
              onClick: setUser.set(otherUser),
              children: "CopyUser",
            }),
            jsx(Button, {
              onClick: setUser.set({
                name: "Linus",
                profile: {
                  fullBio: "Kernel",
                  level: 10,
                  verified: true,
                  address: { city: "Helsinki", zipCode: 100 },
                },
                badges: [],
              }),
              children: "SetLiteralUser",
            }),
            jsx(Button, {
              onClick: setMetrics.setField("samples", [{ ts: 1, val: 0.75 }]),
              children: "AddSample",
            }),
            jsx(Button, {
              onClick: setTasks.push({
                id: "t1",
                title: "Ship Wave 2",
                done: false,
                score: 9.5,
                meta: { author: user.name, views: 1, verified: false },
                subtasks: [{ label: "GPUI", done: true }],
              }),
              children: "PushTask",
            }),
            jsx(Button, {
              onClick: setTasks.updateAt(0, { title: "Done", "meta.views": 42 }),
              children: "UpdateTaskNested",
            }),
            jsx(Button, {
              onClick: setTasks.setFieldAt(0, "meta.author", user.profile.fullBio),
              children: "SetTaskAuthor",
            }),
            jsx(Button, {
              onClick: setTasks.toggleAt(0, "meta.verified"),
              children: "ToggleTaskVerified",
            }),
            jsx(For, {
              each: boards,
              key: (b) => b.id,
              children: (b) => {
                const [cfg, setCfg] = useUiState(
                  { info: { label: "Init", pinned: false } },
                  "cfg",
                );
                return jsxs(Row, {
                  children: [
                    jsx(Text, { children: [b.title, ":", cfg.info.label] }),
                    jsx(Button, {
                      onClick: setCfg.toggleField("info.pinned"),
                      children: "PinBoard",
                    }),
                    jsx(Button, {
                      onClick: setCfg.setField("info.label", "Updated"),
                      children: "RenameBoard",
                    }),
                  ],
                });
              },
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
        appDir: "/tmp/draki-gpui-nested/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-nested/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: pageEval,
          },
        ],
      },
      "/tmp/draki-gpui-nested/src/generated",
    );

    assertValidRustSyntax(code);

    // Depth-first struct emission: Address before Profile before User; Meta & SubtasksItem before TasksItem
    const addrIdx = code.indexOf("pub struct UiUserProfileAddress {");
    const profIdx = code.indexOf("pub struct UiUserProfile {");
    const userIdx = code.indexOf("pub struct UiUser {");
    assert.ok(addrIdx > 0 && profIdx > addrIdx && userIdx > profIdx);

    const metaIdx = code.indexOf("pub struct UiTasksItemMeta {");
    const subIdx = code.indexOf("pub struct UiTasksItemSubtasksItem {");
    const taskIdx = code.indexOf("pub struct UiTasksItem {");
    assert.ok(metaIdx > 0 && subIdx > 0 && taskIdx > metaIdx && taskIdx > subIdx);

    // Empty schema-backed struct_list & empty nested struct_list use Vec::new()
    assert.ok(code.includes("pub tasks: Vec<UiTasksItem>,"));
    assert.ok(code.includes("tasks: Vec::new(),"));
    assert.ok(code.includes("samples: Vec::new()"));

    // Nested field paths in set_struct_field, toggle_struct_field, update_struct_at, toggle_struct_at
    assert.ok(
      code.includes(
        'if self.user.profile.full_bio != "Systems dev" { self.user.profile.full_bio = "Systems dev".to_string(); __mark_dirty(); }',
      ),
    );
    assert.ok(
      code.includes(
        "if self.user.profile.address.zip_code != 30303 { self.user.profile.address.zip_code = 30303; __mark_dirty(); }",
      ),
    );
    assert.ok(code.includes("self.user.profile.verified = !self.user.profile.verified;"));
    assert.match(
      code,
      /\{\s*let __next = UiUserProfile \{[^;]+\};\s*if self\.user\.profile != __next \{ self\.user\.profile = __next; __mark_dirty\(\); \}\s*\}/,
    );
    assert.ok(code.includes("self.user.badges = vec![UiUserBadgesItem {"));
    assert.ok(code.includes("self.user = UiUser {"));
    assert.ok(code.includes("if self.user != v { self.user = v; __mark_dirty(); }"));
    assert.ok(code.includes("self.tasks.push(UiTasksItem {"));
    assert.ok(code.includes("__item.meta.views = 42;"));
    assert.ok(code.includes("__item.meta.author = v;"));
    assert.ok(code.includes("__item.meta.verified = !__item.meta.verified;"));

    // Cross-struct nominal conversion for CopyUser / CopyProfile / CopyBadges
    assert.ok(code.includes("let __draki_src = &state.other_user;"));
    assert.ok(code.includes("page_home::UiUser {"));
    assert.ok(code.includes("page_home::UiUserProfile {"));
    assert.ok(code.includes("page_home::UiUserBadgesItem {"));

    // Copy nested field in .map does not emit .clone(), while String nested field does
    assert.match(code, /draki_ops::map\(&state\.tasks, \|(__u\d+)\| \1\.meta\.author\.clone\(\)\)/);
    assert.match(code, /draki_ops::map\(&state\.tasks, \|(__u\d+)\| \1\.meta\.views\)/);

    // Scoped nested struct read and mutation
    assert.ok(code.includes('state.cfg.get(AsRef::<str>::as_ref(&item.id)).map(|s| s.info.label.as_str()).unwrap_or("Init")'));
    assert.ok(code.includes("__entry.info.pinned = !__entry.info.pinned;"));
    assert.ok(code.includes('.info.label = "Updated".to_string();'));

    // Direct emitIrExpr coverage for literal_struct and literal_struct_list (including empty)
    const collector = new AutoMessageCollector(pageEval.local_states ?? []);
    const exprCtx = {
      mode: { kind: "routed_page" as const, pages: [] },
      uiStateModPath: "page_home",
      autoMessages: collector,
    };
    const litStructRust = emitIrExpr(
      {
        kind: "literal_struct",
        struct_name: "UiUserProfileAddress",
        fields: {
          city: { kind: "literal_string", value: "Tokyo" },
          zip_code: { kind: "literal_number", value: 1000001 },
        },
      },
      exprCtx,
    );
    assert.equal(
      litStructRust,
      'page_home::UiUserProfileAddress { city: "Tokyo".to_string(), zip_code: 1000001 }',
    );
    const emptyListRust = emitIrExpr(
      { kind: "literal_struct_list", struct_name: "UiTasksItem", items: [] },
      exprCtx,
    );
    assert.equal(emptyListRust, "Vec::<page_home::UiTasksItem>::new()");
    const nonEmptyListRust = emitIrExpr(
      {
        kind: "literal_struct_list",
        struct_name: "UiUserBadgesItem",
        items: [
          { id: { kind: "literal_number", value: 7 }, title: { kind: "literal_string", value: "Star" } },
        ],
      },
      exprCtx,
    );
    assert.equal(
      nonEmptyListRust,
      'vec![page_home::UiUserBadgesItem { id: 7, title: "Star".to_string() }]',
    );
  });

  test("emits GPUI dynamic_dark_styles, dynamic_states.hovered (pre-evaluated Copy bindings), and all 7 dynamic transform keys", () => {
    // 1. Without `transform` string -> must NOT emit __draki_parse_css_translate
    const noTransformStrEval = runWithEvalContext({}, (ctx) => {
      const [tx] = useUiState(12, "tx");
      const [ty] = useUiState(-4, "ty");
      const [s] = useUiState(1.1, "s");
      const [sx] = useUiState(1.2, "sx");
      const [sy] = useUiState(0.9, "sy");
      const [deg] = useUiState(15, "deg");
      const [hoverBg] = useUiState("#2563eb", "hoverBg");
      const [darkBg] = useUiState("#0f172a", "darkBg");
      const [darkFg] = useUiState("#f8fafc", "darkFg");

      const root = validateAndLowerNode(
        jsxs(Column, {
          class: "gap-3 p-4",
          children: [
            jsx(Container, {
              class: "w-40 h-20 bg-blue-600 dark:bg-neutral-800",
              style: {
                translateX: tx,
                translateY: ty,
                scale: s,
                scaleX: sx,
                scaleY: sy,
                rotate: deg,
              },
              hoverStyle: {
                backgroundColor: "#1d4ed8",
                borderColor: hoverBg,
                translateY: ty,
                scale: 1.05,
              },
              darkStyle: {
                backgroundColor: darkBg,
                color: darkFg,
                opacity: sy,
              },
              children: jsx(Text, {
                darkStyle: { color: darkFg },
                children: "Card",
              }),
            }),
            jsx(Button, {
              class: "bg-blue-600 hover:bg-blue-500",
              hoverStyle: { backgroundColor: hoverBg, translateX: tx, translateY: ty },
              darkStyle: { backgroundColor: darkBg },
              children: "Action",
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

    const code1 = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-dyn-states/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-dyn-states/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: noTransformStrEval,
          },
        ],
      },
      "/tmp/draki-gpui-dyn-states/src/generated",
    );

    assertValidRustSyntax(code1);
    assert.ok(!code1.includes("fn __draki_parse_css_translate("));
    assert.ok(code1.includes("fn __draki_parse_hex_color("));
    // translateX & translateY -> .relative().left(gpui::px(...)).top(gpui::px(...))
    assert.ok(code1.includes(".relative().left(gpui::px((state.tx) as f32)).top(gpui::px((state.ty) as f32))"));
    // Fixed-size container scales width & height cleanly with GPUI Styled methods
    assert.ok(code1.includes("let __draki_sc: f32 = ((state.s) as f32).max(0.0_f32);"));
    assert.ok(code1.includes("__el = __el.w(gpui::px(160.0_f32 * __draki_sc));"));
    assert.ok(code1.includes("__el = __el.h(gpui::px(80.0_f32 * __draki_sc));"));
    assert.ok(code1.includes("__el = __el.w(gpui::px(160.0_f32 * ((state.sx) as f32).max(0.0_f32)));"));
    assert.ok(code1.includes("__el = __el.h(gpui::px(80.0_f32 * ((state.sy) as f32).max(0.0_f32)));"));
    assert.ok(code1.includes("let _ = (state.deg) as f32;"));
    // Text darkStyle conditioned on __draki_dark
    assert.match(
      code1,
      /let mut __el = gpui::div\(\)\.child\("Card"\);\s*if __draki_dark && let Some\(__c\) = __draki_parse_hex_color\(AsRef::<str>::as_ref\(&state\.dark_fg\)\) \{ __el = __el\.text_color\(__c\); \}/,
    );
    // Container dynamic_dark_styles conditioned on __draki_dark
    assert.match(
      code1,
      /if __draki_dark \{[\s\S]*?__el = __el\.opacity\(\(\(state\.sy\) as f32\)\.clamp\(0\.0_f32, 1\.0_f32\)\);[\s\S]*?__draki_parse_hex_color\(AsRef::<str>::as_ref\(&state\.dark_bg\)\)/,
    );
    // Container dynamic_states.hovered pre-evaluates Copy local bindings and merges into single .hover(move |mut s| ...)
    assert.ok(
      code1.includes("let __draki_hov_0: Option<gpui::Hsla> = __draki_parse_hex_color(AsRef::<str>::as_ref(&state.hover_bg));"),
    );
    assert.ok(code1.includes("let __draki_hov_1: gpui::Pixels = gpui::px((state.ty) as f32);"));
    assert.ok(code1.includes("let __draki_hov_2: f32 = 1.05_f32.max(0.0_f32);"));
    assert.ok(code1.includes("if let Some(__c) = __draki_hov_0 { s = s.border_color(__c); }"));
    assert.ok(code1.includes("s = s.relative().top(__draki_hov_1);"));
    assert.ok(code1.includes("s = s.w(gpui::px(160.0_f32 * __draki_hov_2));"));
    // Button merges static `hover:bg-blue-500` + dynamic hoverStyle (bg, translateX, translateY) in one .hover(...) plus darkStyle
    assert.match(
      code1,
      /let __draki_hov_0: Option<gpui::Hsla> = __draki_parse_hex_color\(AsRef::<str>::as_ref\(&state\.hover_bg\)\);\s*let __draki_hov_1: gpui::Pixels = gpui::px\(\(state\.tx\) as f32\);\s*let __draki_hov_2: gpui::Pixels = gpui::px\(\(state\.ty\) as f32\);[\s\S]*?\.child\("Action"\)\.bg\(draki_gpui_core::rgb_u8\(21, 93, 252\)\);\s*if __draki_dark && let Some\(__c\) = __draki_parse_hex_color\(AsRef::<str>::as_ref\(&state\.dark_bg\)\) \{ __el = __el\.bg\(__c\); \}\s*__el = __el\.hover\(move \|mut s\| \{\s*s = s\.bg\(draki_gpui_core::rgb_u8\(43, 127, 255\)\);\s*if let Some\(__c\) = __draki_hov_0 \{ s = s\.bg\(__c\); \}\s*s = s\.relative\(\)\.left\(__draki_hov_1\);\s*s = s\.relative\(\)\.top\(__draki_hov_2\);\s*s\s*\}\);/,
    );
    assert.equal(code1.match(/\.hover\(/g)?.length, 2, "expected exactly 2 .hover( calls (Container + Button)");
    assert.ok(!/\}\s*\)\s*\.hover\(/.test(code1), "must never emit chained .hover().hover()");

    // 2. With dynamic `transform` string (both base and hoverStyle) -> emits __draki_parse_css_translate
    const transformStrEval = runWithEvalContext({}, (ctx) => {
      const [tf] = useUiState("translateX(12px) translateY(-6px)", "tf");
      const [hoverTf] = useUiState("translate(4px, -2px)", "hoverTf");
      const [darkTf] = useUiState("translateX(0px)", "darkTf");

      const root = validateAndLowerNode(
        jsx(Container, {
          style: { transform: tf },
          hoverStyle: { transform: hoverTf },
          darkStyle: { transform: darkTf },
          children: jsx(Text, { children: "Transformed" }),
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

    const code2 = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-dyn-tf/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-dyn-tf/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: transformStrEval,
          },
        ],
      },
      "/tmp/draki-gpui-dyn-tf/src/generated",
    );

    assertValidRustSyntax(code2);
    assert.ok(code2.includes("fn __draki_parse_css_translate(raw: &str) -> (Option<f32>, Option<f32>)"));
    assert.ok(
      code2.includes(
        "let (__draki_tx, __draki_ty) = __draki_parse_css_translate(AsRef::<str>::as_ref(&state.tf));",
      ),
    );
    assert.ok(
      code2.includes(
        "let __draki_hov_0: (Option<f32>, Option<f32>) = __draki_parse_css_translate(AsRef::<str>::as_ref(&state.hover_tf));",
      ),
    );
    assert.ok(code2.includes("if let Some(__tx) = __draki_hov_0.0 { s = s.relative().left(gpui::px(__tx)); }"));
    assert.ok(code2.includes("if let Some(__ty) = __draki_hov_0.1 { s = s.relative().top(gpui::px(__ty)); }"));
  });

  test("emits loop-scoped clipboard.read & pluginEffect inside <For> and avoids hoisting <Show>-only expressions", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [rows] = useUiState(["alpha", "beta"] as const, "rows");
      const [showDetail] = useUiState(false, "showDetail");
      const [query] = useUiState("hello", "query");
      const upperQuery = query.toUpper();
      const lowerQuery = query.toLower();
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Text, { children: lowerQuery }),
            jsx(Text, { children: lowerQuery }),
            jsx(Show, {
              when: showDetail,
              children: jsx(Row, {
                children: [
                  jsx(Text, { children: upperQuery }),
                  jsx(Text, { children: upperQuery }),
                ],
              }),
            }),
            jsx(For, {
              each: rows,
              key: (r: StrExpr) => r,
              children: () => {
                const [clip, setClip] = useUiState("", "clip");
                const [picked, setPicked] = useUiState("", "picked");
                return jsx(Row, {
                  children: [
                    jsx(Button, { onClick: clipboard.read(setClip), children: "Paste" }),
                    jsx(Button, { onClick: dialog.openFile(setPicked), children: "Pick" }),
                    jsx(Text, { children: [clip, picked] }),
                  ],
                });
              },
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
        appDir: "/tmp/draki-gpui-scoped-eff/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-scoped-eff/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: evalRes,
          },
        ],
      },
      "/tmp/draki-gpui-scoped-eff/src/generated",
    );

    assertValidRustSyntax(code);
    assert.match(code, /ClipboardClip\(String,\s*Option<String>\)/);
    assert.match(code, /self\.clip\.insert\(v0,\s*text\)/);
    assert.match(code, /PluginResultPicked\(String,\s*Option<String>\)/);
    assert.match(code, /self\.picked\.insert\(v0,\s*value\)/);
    assert.match(code, /ClipboardReadClip\([^)]+\)/);
    assert.match(code, /Box::new\(move \|v\| Message::ClipboardClip\(v_?0?,\s*v\)\)|Box::new\(move \|v\| Message::ClipboardClip\(v,\s*v\)\)/);
    assert.match(code, /Some\(Box::new\(move \|v\| Message::PluginResultPicked\(/);
    assert.match(code, /let __draki_c\d+ = draki_ops::str_to_lower/);
    assert.doesNotMatch(code, /let __draki_c\d+ = draki_ops::str_to_upper/);
    assert.match(code, /if state\.show_detail[\s\S]*draki_ops::str_to_upper/);
  });

  test("emits Image filePath, ScrollArea padding and gap, accessory startup, and blur()", () => {
    const pageEval = runWithEvalContext({}, (ctx) => {
      const [iconPath] = useUiState("", "iconPath");
      const [paths] = useUiState(["/tmp/a.png"], "paths");
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Image, { filePath: "/Applications/Notes.app/Contents/Resources/AppIcon.icns" }),
            jsx(Image, { filePath: iconPath }),
            jsx(For, {
              each: paths,
              children: (path) =>
                jsxs(Row, {
                  children: [jsx(Image, { filePath: path }), jsx(Image, { handle: path })],
                }),
            }),
            jsx(ScrollArea, {
              id: "results",
              class: "px-2.5 py-2 gap-1",
              children: jsx(Text, { children: iconPath }),
            }),
            jsx(Button, { onClick: blur(), children: "Blur" }),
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
        appDir: "/tmp/draki-gpui-launcher/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-launcher/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: pageEval,
          },
        ],
      },
      "/tmp/draki-gpui-launcher/src/generated",
      { window: { accessory: true, title: "Spark" } },
    );

    assertValidRustSyntax(code);
    assert.ok(
      code.includes(
        'gpui::img(std::path::PathBuf::from("/Applications/Notes.app/Contents/Resources/AppIcon.icns"))',
      ),
    );
    assert.ok(
      code.includes(
        "std::path::PathBuf::from(AsRef::<str>::as_ref(&state.icon_path))",
      ),
    );
    assert.ok(
      code.includes("std::path::PathBuf::from(AsRef::<str>::as_ref(&item))"),
    );
    assert.ok(!code.includes(".to_string().clone()"));
    assert.ok(code.includes("gpui::img(item.clone())"));
    assert.ok(code.includes(".py(gpui::px(8.0_f32)).px(gpui::px(10.0_f32))"));
    assert.ok(code.includes(".gap(gpui::px(4.0_f32))"));
    assert.ok(code.includes('inputs.ensure_scroll_handle("page_home_results", Some("results"))'));
    assert.ok(code.includes("super::GpuiEffect::Blur"));
    assert.ok(code.includes("win.focus(&self.shortcut_focus, cx);"));
    assert.ok(code.includes("shortcut_focus: gpui::FocusHandle,"));
    assert.ok(code.includes(".track_focus(&self.shortcut_focus)"));
    assert.ok(!code.includes("intercept_keystrokes"));
    assert.match(code, /\.accessory\(true\)/);
  });

  test("dispatches on_plugin_event only for the visible page and focuses named inputs", () => {
    const pageEval = (label: string) =>
      runWithEvalContext({}, (ctx) => {
        const [ready, setReady] = useUiState(false, label);
        const root = validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Button, { onClick: setReady.toggle, children: label }),
              jsx(Show, { when: ready, children: jsx(Text, { children: "yes" }) }),
            ],
          }),
        );
        return { root, localStates: ctx.localStates.decls };
      });
    const homeEval = pageEval("homeReady");
    const settingsEval = pageEval("settingsReady");
    const homeContract: RustContractSpec = {
      rsPath: "/tmp/draki-gpui-plugin-events/app/page.rs",
      genTsPath: "/tmp/draki-gpui-plugin-events/app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [],
      methods: [
        {
          name: "refresh_summon",
          kind: "async_action",
          params: [],
          thenMethod: "on_refreshed",
          onPluginEvent: { plugin: "spark-host", kind: "refresh-summon" },
        },
        { name: "on_refreshed", kind: "callback", params: [] },
        {
          name: "apply_locale",
          kind: "action",
          params: [{ name: "payload", rustType: "String", tsType: "string" }],
          onPluginEvent: { plugin: "spark-host", kind: "locale-changed" },
        },
      ],
    };
    const settingsContract: RustContractSpec = {
      rsPath: "/tmp/draki-gpui-plugin-events/app/settings/page.rs",
      genTsPath: "/tmp/draki-gpui-plugin-events/app/settings/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [],
      methods: [
        {
          name: "note_progress",
          kind: "action",
          params: [{ name: "payload", rustType: "String", tsType: "string" }],
          onPluginEvent: { plugin: "updater", kind: "progress" },
        },
      ],
    };

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-plugin-events/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-plugin-events/app/page.tsx",
            rsPath: homeContract.rsPath,
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            contract: homeContract,
            ir: {
              version: 1,
              kind: "page",
              source: "app/page.tsx",
              local_states: homeEval.localStates,
              root: homeEval.root,
            },
          },
          {
            segments: [{ kind: "static", name: "settings" }],
            tsxPath: "/tmp/draki-gpui-plugin-events/app/settings/page.tsx",
            rsPath: settingsContract.rsPath,
            variantName: "Settings",
            moduleName: "page_settings",
            appMsgVariant: "PageSettings",
            viewFnName: "view_page_settings",
            params: [],
            layoutIndices: [],
            contract: settingsContract,
            ir: {
              version: 1,
              kind: "page",
              source: "app/settings/page.tsx",
              local_states: settingsEval.localStates,
              root: settingsEval.root,
            },
          },
        ],
      },
      "/tmp/draki-gpui-plugin-events/src/generated",
    );
    assertValidRustSyntax(code);

    const handleCmdBody = sliceRustSection(code, "pub fn handle_host_command(", "pub fn dispatch(");
    assert.match(handleCmdBody, /WindowCommand::FocusInput \{ id \}/);
    assert.match(
      handleCmdBody,
      /AppCommand::Window\(WindowCommand::FocusInput \{ id \}\) => \{\s*self\.inputs\.focus_by_id\(&id, window, cx\);\s*cx\.notify\(\);/,
    );
    assert.match(
      handleCmdBody,
      /AppCommand::Window\(WindowCommand::Target \{ label, command \}\)\s*if label == self\.window_label\s*&& matches!\(command\.as_ref\(\), WindowCommand::FocusInput \{ \.\. \}\)/,
    );
    assert.match(handleCmdBody, /if let WindowCommand::FocusInput \{ id \} = \*command/);
    assert.match(
      handleCmdBody,
      /match \(&self\.state\.page, reply\.plugin\.as_str\(\), reply\.kind\.as_str\(\)\)/,
    );
    assert.match(
      handleCmdBody,
      /\(PageState::Home\(_\), "spark-host", "refresh-summon"\) => \{\s*self\.dispatch\(\s*AppMessage::PageHome\(page_home_combined::Message::Data\(page_home_msg::Message::RefreshSummon\)\),/,
    );
    assert.match(
      handleCmdBody,
      /\(PageState::Home\(_\), "spark-host", "locale-changed"\) => \{\s*self\.dispatch\(\s*AppMessage::PageHome\(page_home_combined::Message::Data\(page_home_msg::Message::ApplyLocale\(reply\.payload\.clone\(\)\)\)\),/,
    );
    assert.match(
      handleCmdBody,
      /\(PageState::Settings\(_\), "updater", "progress"\) => \{\s*self\.dispatch\(\s*AppMessage::PageSettings\(page_settings_combined::Message::Data\(page_settings_msg::Message::NoteProgress\(reply\.payload\.clone\(\)\)\)\),/,
    );
    assert.ok(!handleCmdBody.includes("PageState::Settings(_), \"spark-host\""));
    assert.match(
      handleCmdBody,
      /draki_gpui_core::dispatch_plugin_event_hooks\(&reply\.plugin, &reply\.kind, &reply\.payload\)/,
    );
  });

  test("emits GPUI Styled methods for truncate, shrink-0, shrink, flex-1, min-w-0, and min-h-0 from Tailwind classes and inline styles", () => {
    const pageRoot = runWithEvalContext({ target: "macos", engine: "gpui" }, () =>
      validateAndLowerNode(
        jsxs(Column, {
          class: "h-full min-h-0",
          children: [
            jsxs(Row, {
              class: "h-[56px] shrink-0 min-w-0 gap-2",
              children: [
                jsx(Container, { class: "w-9 h-9 shrink-0" }),
                jsxs(Column, {
                  class: "flex-1 min-w-0",
                  children: [
                    jsx(Text, {
                      class: "truncate",
                      children: "Long Spark launcher title that must truncate cleanly",
                    }),
                    jsx(Text, {
                      style: {
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      },
                      children: "Inline ellipsis subtitle",
                    }),
                  ],
                }),
                jsx(Container, {
                  class: "shrink",
                  style: { minWidth: 24, minHeight: 16 },
                }),
              ],
            }),
            jsx(ScrollArea, {
              class: "flex-1 min-h-0",
              children: jsx(Column, {
                style: {
                  flex: 1,
                  flexShrink: 0,
                  minWidth: 0,
                  minHeight: 0,
                },
                children: jsx(Text, {
                  style: { flexShrink: 1 },
                  children: "Body row",
                }),
              }),
            }),
          ],
        }),
      ),
    );

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-spark-layout/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-spark-layout/app/page.tsx",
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
              root: pageRoot,
            },
          },
        ],
      },
      "/tmp/draki-gpui-spark-layout/src/generated",
    );

    assertValidRustSyntax(code);
    const viewSection = sliceRustFrom(code, "fn view_page_home(");
    assert.match(viewSection, /\.h_full\(\)\.min_h_0\(\)/);
    assert.match(viewSection, /\.h\(gpui::px\(56\.0_f32\)\)\.min_w_0\(\)\.flex_shrink_0\(\)/);
    assert.match(
      viewSection,
      /\.w\(gpui::px\(36\.0_f32\)\)\.h\(gpui::px\(36\.0_f32\)\)\.flex_shrink_0\(\)/,
    );
    assert.match(viewSection, /\.min_w_0\(\)\.flex_1\(\)/);
    assert.match(
      viewSection,
      /Long Spark launcher title that must truncate cleanly[\s\S]*?\.truncate\(\)/,
    );
    assert.match(viewSection, /Inline ellipsis subtitle[\s\S]*?\.truncate\(\)/);
    assert.doesNotMatch(viewSection, /\.whitespace_nowrap\(\)/);
    assert.match(
      viewSection,
      /\.min_w\(gpui::px\(24\.0_f32\)\)\.min_h\(gpui::px\(16\.0_f32\)\)\.flex_shrink\(\)/,
    );
    assert.match(viewSection, /\.min_h_0\(\)\.flex_1\(\)/);
    assert.match(viewSection, /\.min_w_0\(\)\.min_h_0\(\)\.flex_1\(\)\.flex_shrink_0\(\)/);
    assert.match(viewSection, /Body row[\s\S]*?\.flex_shrink\(\)/);
  });

  test("emits #[inline(never)] on view functions and avoids clippy::clone_on_copy on Copy scalar action arguments", () => {
    const contract: RustContractSpec = {
      rsPath: "/tmp/draki-gpui-clippy/app/page.rs",
      genTsPath: "/tmp/draki-gpui-clippy/app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      structs: [
        {
          name: "HitItem",
          fields: [
            { name: "id", rustType: "usize", tsType: "number" },
            { name: "pinned", rustType: "bool", tsType: "boolean" },
            { name: "score", rustType: "f64", tsType: "number" },
            { name: "title", rustType: "String", tsType: "string" },
          ],
        },
      ],
      fields: [
        { name: "active", rustType: "bool", tsType: "boolean", autoSet: true, autoToggle: false },
        { name: "selected_idx", rustType: "usize", tsType: "number", autoSet: true, autoToggle: false },
        { name: "offset", rustType: "isize", tsType: "number", autoSet: false, autoToggle: false },
        { name: "count_i32", rustType: "i32", tsType: "number", autoSet: false, autoToggle: false },
        { name: "count_u32", rustType: "u32", tsType: "number", autoSet: false, autoToggle: false },
        { name: "ts_i64", rustType: "i64", tsType: "number", autoSet: false, autoToggle: false },
        { name: "seq_u64", rustType: "u64", tsType: "number", autoSet: false, autoToggle: false },
        { name: "ratio_f32", rustType: "f32", tsType: "number", autoSet: false, autoToggle: false },
        { name: "ratio_f64", rustType: "f64", tsType: "number", autoSet: false, autoToggle: false },
        { name: "query", rustType: "String", tsType: "string", autoSet: false, autoToggle: false },
        { name: "hits", rustType: "Vec<HitItem>", tsType: "readonly HitItem[]", autoSet: false, autoToggle: false },
        { name: "recent_ids", rustType: "Vec<usize>", tsType: "readonly number[]", autoSet: false, autoToggle: false },
      ],
      methods: [
        {
          name: "activate_hit",
          kind: "action",
          params: [
            { name: "idx", rustType: "usize", tsType: "number" },
            { name: "pinned", rustType: "bool", tsType: "boolean" },
            { name: "title", rustType: "String", tsType: "string" },
          ],
        },
        {
          name: "record_scalars",
          kind: "action",
          params: [
            { name: "off", rustType: "isize", tsType: "number" },
            { name: "ci", rustType: "i32", tsType: "number" },
            { name: "cu", rustType: "u32", tsType: "number" },
            { name: "ti", rustType: "i64", tsType: "number" },
            { name: "su", rustType: "u64", tsType: "number" },
            { name: "rf", rustType: "f32", tsType: "number" },
            { name: "rd", rustType: "f64", tsType: "number" },
          ],
        },
        {
          name: "select_id",
          kind: "action",
          params: [{ name: "id", rustType: "usize", tsType: "number" }],
        },
        {
          name: "total_hits",
          kind: "getter",
          params: [],
          returnRustType: "usize",
          returnTsType: "number",
        },
      ],
    };

    interface HitItemExpr {
      readonly id: NumExpr;
      readonly pinned: BoolExpr;
      readonly score: NumExpr;
      readonly title: StrExpr;
    }

    const pageIr = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<{
        readonly active: BoolExpr;
        readonly selected_idx: NumExpr;
        readonly offset: NumExpr;
        readonly count_i32: NumExpr;
        readonly count_u32: NumExpr;
        readonly ts_i64: NumExpr;
        readonly seq_u64: NumExpr;
        readonly ratio_f32: NumExpr;
        readonly ratio_f64: NumExpr;
        readonly query: StrExpr;
        readonly hits: ListExpr<HitItemExpr>;
        readonly recent_ids: ListExpr<number>;
        total_hits(): NumExpr;
      }>({
        structs: {
          HitItem: { id: "num", pinned: "bool", score: "num", title: "str" },
        },
        fields: {
          active: "bool",
          selected_idx: "num",
          offset: "num",
          count_i32: "num",
          count_u32: "num",
          ts_i64: "num",
          seq_u64: "num",
          ratio_f32: "num",
          ratio_f64: "num",
          query: "str",
          hits: { listStruct: "HitItem" },
          recent_ids: "list_num",
        },
        getters: {
          total_hits: { kind: "num" },
        },
      });

      const setActive = createContractAction<[BoolExpr]>("SetActive");
      const setSelectedIdx = createContractAction<[NumExpr]>("SetSelectedIdx");
      const activateHit = createContractAction<[NumExpr, BoolExpr, StrExpr]>("ActivateHit");
      const recordScalars = createContractAction<
        [NumExpr, NumExpr, NumExpr, NumExpr, NumExpr, NumExpr, NumExpr]
      >("RecordScalars");
      const selectId = createContractAction<[NumExpr]>("SelectId");

      const [uiFlag] = useUiState(true, "uiFlag");
      const total = model.total_hits();

      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            // Call total_hits() twice so CSE hoists it into `let __draki_c0 = state.data.total_hits();`
            jsx(Text, { children: ["Total: ", total] }),
            jsx(Button, { onClick: setActive(model.active), children: "EchoActive" }),
            jsx(Button, { onClick: setActive(uiFlag), children: "UiActive" }),
            jsx(Button, { onClick: setSelectedIdx(model.selected_idx), children: "EchoIdx" }),
            jsx(Button, { onClick: setSelectedIdx(total), children: "SelectHoistedTotal" }),
            jsx(Button, {
              onClick: recordScalars(
                model.offset,
                model.count_i32,
                model.count_u32,
                model.ts_i64,
                model.seq_u64,
                model.ratio_f32,
                model.ratio_f64,
              ),
              children: "RecordAllScalars",
            }),
            model.hits.each((hit, idx) =>
              jsxs(Row, {
                children: [
                  jsx(Button, {
                    onClick: activateHit(hit.id, hit.pinned, hit.title),
                    children: hit.title,
                  }),
                  jsx(Button, {
                    onClick: activateHit(idx, model.active, model.query),
                    children: "ByLoopIndex",
                  }),
                ],
              }),
            ),
            model.recent_ids.each((recentId) =>
              jsx(Button, {
                onClick: selectId(recentId),
                children: "RecentId",
              }),
            ),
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

    const layoutRoot = validateAndLowerNode(
      jsx(Container, {
        children: {
          [Symbol.for("draki.hnode")]: true,
          tag: "Slot",
          spec: { tag: "Slot", allowedProps: new Set(["name"]) },
          rawProps: { name: "children" },
          rawChildren: [],
        },
      }),
      { allowSlot: true, expectedSlots: ["children"] },
    );

    const settingsRoot = validateAndLowerNode(jsx(Text, { children: "Settings" }));

    const code = generateGpuiAppRs(
      {
        appDir: "/tmp/draki-gpui-clippy/app",
        layouts: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-clippy/app/layout.tsx",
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
              source: "app/layout.tsx",
              root: layoutRoot,
            },
          },
        ],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-clippy/app/page.tsx",
            rsPath: contract.rsPath,
            contract,
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [0],
            ir: pageIr,
          },
          {
            segments: [{ kind: "static", name: "settings" }],
            tsxPath: "/tmp/draki-gpui-clippy/app/settings/page.tsx",
            variantName: "Settings",
            moduleName: "page_settings",
            appMsgVariant: "PageSettings",
            viewFnName: "view_page_settings",
            params: [],
            layoutIndices: [0],
            ir: {
              version: 1,
              kind: "page",
              source: "app/settings/page.tsx",
              root: settingsRoot,
            },
          },
        ],
      },
      "/tmp/draki-gpui-clippy/src/generated",
    );

    assertValidRustSyntax(code);
    assert.match(code, /^#!\[allow\([^\]]*clippy::clone_on_copy\b/m);

    // Every generated page & layout view function carries #[inline(never)] for stack-safety
    assert.match(code, /#\[inline\(never\)\]\s*#\[allow\([^\]]+\)\]\s*fn view_layout_root\(/);
    assert.match(code, /#\[inline\(never\)\]\s*#\[allow\([^\]]+\)\]\s*fn view_page_home\(/);
    assert.match(code, /#\[inline\(never\)\]\s*#\[allow\([^\]]+\)\]\s*fn view_page_settings\(/);

    const viewHome = sliceRustSection(code, "fn view_page_home(", "fn view_page_settings(");
    // Zero `.clone()` on bool, usize, isize, i32, u32, i64, u64, f32, f64 state fields, loop fields, borrowed scalar loop items, or hoisted Copy getters
    assert.ok(viewHome.includes("SetActive(state.data.active)"));
    assert.ok(viewHome.includes("SetActive(state.ui.ui_flag)"));
    assert.ok(viewHome.includes("SetSelectedIdx(state.data.selected_idx)"));
    assert.match(viewHome, /let (__draki_c\d+) = state\.data\.total_hits\(\);[\s\S]*?SetSelectedIdx\(\1\)/);
    assert.ok(
      viewHome.includes(
        "RecordScalars(state.data.offset, state.data.count_i32, state.data.count_u32, state.data.ts_i64, state.data.seq_u64, state.data.ratio_f32, state.data.ratio_f64)",
      ),
    );
    // Struct loop fields: Copy scalars (`item.id`, `item.pinned`) have zero `.clone()` in lazy capture & closure, while `String` (`item.title.clone()`) clones!
    assert.ok(
      viewHome.includes(
        "let __draki_cap_0 = item.id; let __draki_cap_1 = item.pinned; let __draki_cap_2 = item.title.clone();",
      ),
    );
    assert.ok(viewHome.includes("ActivateHit(__draki_cap_0, __draki_cap_1, __draki_cap_2.clone())"));
    assert.ok(
      viewHome.includes(
        "let __draki_cap_0 = state.data.active; let __draki_cap_1 = state.data.query.clone();",
      ),
    );
    assert.ok(viewHome.includes("ActivateHit(index, __draki_cap_0, __draki_cap_1.clone())"));
    // Borrowed scalar loop item (`&usize` from `Vec<usize>::iter()`) dereferences `*item` instead of `item.clone()`
    assert.ok(viewHome.includes("let __draki_cap_0 = *item;"));
    assert.ok(viewHome.includes("SelectId(__draki_cap_0)"));
    assert.doesNotMatch(viewHome, /\bactive\.clone\(\)/);
    assert.doesNotMatch(viewHome, /\bselected_idx\.clone\(\)/);
    assert.doesNotMatch(viewHome, /\bitem\.id\.clone\(\)/);
    assert.doesNotMatch(viewHome, /\bitem\.pinned\.clone\(\)/);
    assert.doesNotMatch(viewHome, /\bitem\.clone\(\)/);
  });

  test("emits GPUI .window_control_area(gpui::WindowControlArea::*) for windowControlArea, windowDrag, and data-window-drag on Container, Row, and Column", () => {
    const pageRoot = validateAndLowerNode(
      jsxs(Column, {
        windowControlArea: "drag",
        class: "w-full h-full",
        children: [
          jsxs(Row, {
            windowDrag: true,
            class: "w-full h-10 items-center px-3",
            children: [
              jsx(Container, {
                "data-window-drag": true,
                class: "flex-1 bg-white dark:bg-zinc-950",
                children: jsx(Text, { children: "Borderless CSD Header" }),
              }),
              jsx(Container, { windowControlArea: "min", class: "w-6 h-6" }),
              jsx(Container, { windowControlArea: "max", class: "w-6 h-6" }),
              jsx(Container, { windowControlArea: "close", class: "w-6 h-6" }),
            ],
          }),
          jsx(Row, {
            windowDrag: false,
            children: jsx(Text, { children: "Client body" }),
          }),
        ],
      }),
    );

    const tree: AppIrTree = {
      appDir: "/tmp/draki-gpui-csd/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/draki-gpui-csd/app/page.tsx",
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
            root: pageRoot,
          },
        },
      ],
    };

    for (const devtools of [false, true]) {
      const code = generateGpuiAppRs(tree, "/tmp/draki-gpui-csd/src/generated", {
        devtools,
        window: { decorations: false, transparentTitlebar: false },
      });
      assertValidRustSyntax(code);
      const viewSection = sliceRustFrom(code, "fn view_page_home(");
      assert.equal(
        (viewSection.match(/\.window_control_area\(gpui::WindowControlArea::Drag\)/g) ?? []).length,
        3,
      );
      assert.equal(
        (viewSection.match(/\.window_control_area\(gpui::WindowControlArea::Min\)/g) ?? []).length,
        1,
      );
      assert.equal(
        (viewSection.match(/\.window_control_area\(gpui::WindowControlArea::Max\)/g) ?? []).length,
        1,
      );
      assert.equal(
        (viewSection.match(/\.window_control_area\(gpui::WindowControlArea::Close\)/g) ?? []).length,
        1,
      );
    }
  });

  test("emits flat Option chains for nested .branch(), unmountOnExit Motion omission, data-[...] typography, container font_family, Input onFocus/onBlur, and ScrollArea scrollToIndex/disabled", () => {
    const pageIr = runWithEvalContext({}, (ctx) => {
      const [a] = useUiState(false, "a");
      const [b] = useUiState(false, "b");
      const [c] = useUiState(false, "c");
      const [showDrawer] = useUiState(false, "showDrawer");
      const [active] = useUiState(false, "active");
      const [query, setQuery] = useUiState("", "query");
      const [_focused, setFocused] = useUiState(false, "focused");
      const [selectedIdx] = useUiState(0, "selectedIdx");
      const [wheelLocked] = useUiState(false, "wheelLocked");

      const root = validateAndLowerNode(
        jsxs(Container, {
          style: { fontFamily: "Geist" },
          class: "w-full h-full",
          children: [
            jsxs(Column, {
              style: { fontFamily: "Inter" },
              class: "gap-2",
              children: [
                // Nested .branch() with empty innermost fallback -> flat Option else-if chain (no phantom div)
                a.branch(
                  jsx(Text, { children: "Branch A" }),
                  b.branch(
                    jsx(Text, { children: "Branch B" }),
                    c.branch(jsx(Text, { children: "Branch C" })),
                  ),
                ),
                // Full-fallback branch stays .child(if ... else ...)
                a.branch(
                  jsx(Text, { children: "Full True" }),
                  jsx(Text, { children: "Full False" }),
                ),
                // <Motion unmountOnExit when={...}> emits via .children(...) + should_mount_unmount_on_exit
                jsx(Motion, {
                  when: showDrawer,
                  initial: { opacity: 0, height: 0 },
                  animate: { opacity: 1, height: 80 },
                  exit: { opacity: 0, height: 0 },
                  unmountOnExit: true,
                  children: jsx(Text, { children: "Drawer Body" }),
                }),
                // Container Row with monospace font_family + typography in data-[active]:
                jsxs(Row, {
                  class: "font-mono gap-2",
                  children: [
                    jsx(Text, {
                      "data-active": active,
                      class:
                        "text-xs data-[active]:font-semibold data-[active]:italic data-[active]:underline data-[active]:line-through data-[active]:text-sm",
                      children: "Active Label",
                    }),
                    jsx(Button, {
                      "data-active": active,
                      class:
                        "px-2 py-1 data-[active]:font-bold data-[active]:underline data-[active]:text-base",
                      children: "Action",
                    }),
                  ],
                }),
                // Input with onFocus / onBlur -> ensure_input_with_events
                jsx(Input, {
                  id: "spark-search",
                  value: query,
                  onChange: setQuery,
                  onFocus: setFocused(true),
                  onBlur: setFocused(false),
                }),
                // Reactive ScrollArea with scrollToIndex + disabled wheel-lock
                jsx(ScrollArea, {
                  id: "spark-results",
                  scrollToIndex: selectedIdx,
                  disabled: wheelLocked,
                  children: jsx(Text, { children: "Result 0" }),
                }),
                // Static disabled ScrollArea
                jsx(ScrollArea, {
                  id: "locked-results",
                  disabled: true,
                  children: jsx(Text, { children: "Locked" }),
                }),
              ],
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
        appDir: "/tmp/draki-gpui-wave1/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-wave1/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: pageIr,
          },
        ],
      },
      "/tmp/draki-gpui-wave1/src/generated",
    );

    assertValidRustSyntax(code);
    const viewSection = sliceRustFrom(code, "fn view_page_home(");

    // A14: Nested .branch() flattened to Option else-if chain without phantom empty div
    assert.match(
      viewSection,
      /\.children\(if state\.a \{\s*Some\([\s\S]*?"Branch A"[\s\S]*?\)\s*\} else if state\.b \{\s*Some\([\s\S]*?"Branch B"[\s\S]*?\)\s*\} else if state\.c \{\s*Some\([\s\S]*?"Branch C"[\s\S]*?\)\s*\} else \{\s*None\s*\}\)/,
    );
    // Full fallback branch remains `.child(if state.a { ... } else { ... })`
    assert.match(
      viewSection,
      /\.child\(if state\.a \{[\s\S]*?"Full True"[\s\S]*?\} else \{[\s\S]*?"Full False"[\s\S]*?\}\)/,
    );
    // A14: <Motion unmountOnExit> emits `.children(...)` gated by `should_mount_unmount_on_exit`
    assert.ok(
      viewSection.includes("draki_gpui_core::motion::should_mount_unmount_on_exit(&__draki_motion_id, __draki_motion_when, window)"),
    );
    assert.match(
      viewSection,
      /\.children\(\{\s*let __draki_motion_id = gpui::ElementId::from\(/,
    );

    // A16: Typography props emitted inside data-[active]: conditionals
    assert.ok(viewSection.includes(".font_weight(gpui::FontWeight::SEMIBOLD)"));
    assert.ok(viewSection.includes(".font_weight(gpui::FontWeight::BOLD)"));
    assert.ok(viewSection.includes(".italic()"));
    assert.ok(viewSection.includes(".underline()"));
    assert.ok(viewSection.includes(".line_through()"));
    assert.ok(viewSection.includes(".text_size(gpui::px(14.0_f32))"));
    assert.ok(viewSection.includes(".text_size(gpui::px(16.0_f32))"));

    // A18: font_family emitted directly on Container, Column, and Row
    assert.ok(viewSection.includes('.font_family("Geist")'));
    assert.ok(viewSection.includes('.font_family("Inter")'));
    assert.ok(viewSection.includes("mono_font_family.clone()"));

    // A19: Input with onFocus/onBlur uses ensure_input_with_events + raw_id alias
    assert.ok(
      viewSection.includes(
        'inputs.ensure_input_with_events("page_home_spark-search", Some("spark-search")',
      ),
    );

    // A6: ScrollArea emits sync_scroll_to_index and disabled wheel-lock
    assert.ok(viewSection.includes('inputs.sync_scroll_to_index("page_home_spark-results", __draki_idx)'));
    assert.ok(viewSection.includes("let __draki_scroll_disabled: bool = state.wheel_locked;"));
    assert.ok(viewSection.includes(".when(!__draki_scroll_disabled, |d| d.overflow_y_scroll())"));
    assert.ok(viewSection.includes(".when(__draki_scroll_disabled, |d| d.overflow_hidden())"));
    assert.ok(viewSection.includes(".on_scroll(|_ev, _window, cx| cx.stop_propagation())"));
  });

  test("emits borrowed draki_ops::filter_ref on read-only chains and preserves owned filter on owned/temp consumers", () => {
    const contract: RustContractSpec = {
      rsPath: "/tmp/draki-gpui-filter-ref/app/page.rs",
      genTsPath: "/tmp/draki-gpui-filter-ref/app/.draki/page.gen.ts",
      structName: "FilterModel",
      messageName: "FilterMsg",
      hasNewConstructor: false,
      fields: [
        { name: "items", rustType: "Vec<String>", tsType: "string[]", autoSet: false, autoToggle: false },
        { name: "flags", rustType: "Vec<bool>", tsType: "boolean[]", autoSet: false, autoToggle: false },
        { name: "groups", rustType: "Vec<Group>", tsType: "Group[]", autoSet: false, autoToggle: false },
      ],
      methods: [
        {
          name: "get_temp_for",
          kind: "getter",
          params: [],
          returnRustType: "Vec<String>",
          returnTsType: "string[]",
          onMount: false,
        },
        {
          name: "get_temp_len",
          kind: "getter",
          params: [],
          returnRustType: "Vec<String>",
          returnTsType: "string[]",
          onMount: false,
        },
        {
          name: "get_hoisted_items",
          kind: "getter",
          params: [],
          returnRustType: "Vec<String>",
          returnTsType: "string[]",
          onMount: false,
        },
        {
          name: "save_list",
          kind: "action",
          params: [{ name: "items", rustType: "Vec<String>", tsType: "string[]" }],
          onMount: false,
        },
      ],
      enums: [],
    };

    const pageIr = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<any>({
        structs: { Group: { items: "list_str" } },
        fields: { items: "list_str", flags: "list_bool", groups: { listStruct: "Group" } },
        getters: {
          get_temp_for: { kind: "list_str" },
          get_temp_len: { kind: "list_str" },
          get_hoisted_items: { kind: "list_str" },
        },
      });
      const saveList = createContractAction<any>("SaveList");
      const [localItems, setLocalItems] = useUiState(["alpha", "beta", "gamma"], "localItems");
      const [query] = useUiState("a", "query");

      // 1. Unhoisted read-only <For> on state
      const unhoistedFor = model.flags.filter((f: any) => f);
      // 2. Unhoisted .len() and .isEmpty()
      const unhoistedLen = localItems.filter((s) => s.contains("b")).len();
      const unhoistedEmpty = localItems.filter((s) => s.contains("z")).isEmpty();
      // 3. CSE hoisted read-only filter shared across .len(), .isEmpty(), <Show when={...}>, and <For>
      const sharedReadOnly = localItems.filter((s) => s.containsCi(query));
      // 4. Mixed read-only + owned usage -> MUST stay owned `draki_ops::filter`
      const mixedOwned = model.items.filter((s: any) => s.contains("keep"));
      // 5a. Unhoisted temp source (method_call) in <For> -> falls back to owned `draki_ops::filter`,
      //     while immediate scalar .len() uses `draki_ops::filter_ref(&(...), ...)`
      const tempFor = model.get_temp_for().filter((s: any) => s.contains("x"));
      const tempLen = model.get_temp_len().filter((s: any) => s.contains("y")).len();
      // 5b. Hoisted method_call (`local_ref`) filtered in <For> -> uses `filter_ref(&__draki_cN, ...)`
      const hoistedSrc = model.get_hoisted_items();
      const localRefFor = hoistedSrc.filter((s: any) => s.contains("h"));
      // 6a. Hoisted base: chained .filter().filter() and .filter().any/.all/.count
      const baseA = localItems.filter((s) => s.contains("a"));
      const chainedLen = baseA.filter((s) => s.contains("l")).len();
      const filterAny = baseA.any((s) => s.eq("alpha"));
      const filterAll = baseA.all((s) => s.contains("a"));
      const filterCount = baseA.count((s) => s.contains("g"));
      // 6b. Unhoisted base: chained .filter().filter() and .filter().any/.all/.count
      const unhoistedChainedLen = localItems
        .filter((s) => s.contains("p"))
        .filter((s) => s.contains("h"))
        .len();
      const unhoistedAny = localItems.filter((s) => s.contains("m")).any((s) => s.eq("gamma"));
      const unhoistedAll = localItems.filter((s) => s.contains("e")).all((s) => s.contains("t"));
      const unhoistedCount = localItems.filter((s) => s.contains("t")).count((s) => s.eq("beta"));

      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Text, {
              children: [
                unhoistedLen,
                "|",
                unhoistedEmpty,
                "|",
                sharedReadOnly.len(),
                "|",
                sharedReadOnly.isEmpty(),
                "|",
                mixedOwned.len(),
                "|",
                tempLen,
                "|",
                hoistedSrc.len(),
                "|",
                chainedLen,
                "|",
                filterAny,
                "|",
                filterAll,
                "|",
                filterCount,
                "|",
                unhoistedChainedLen,
                "|",
                unhoistedAny,
                "|",
                unhoistedAll,
                "|",
                unhoistedCount,
              ],
            }),
            jsx(Container, {
              "data-active": sharedReadOnly,
              class: "data-[active]:bg-blue-600",
              children: jsx(Show, {
                when: model.flags.any((f: any) => f).and(sharedReadOnly),
                children: jsx(Text, { children: "FlagAndShared" }),
              }),
            }),
            jsx(Show, {
              when: sharedReadOnly,
              children: jsx(For, {
                each: sharedReadOnly,
                children: (item: any) => jsx(Text, { children: item }),
              }),
            }),
            // 7. Nested `loop_item` and `op_var` filter sources
            jsx(For, {
              each: model.groups,
              children: (g: any) =>
                jsx(Text, { children: g.items.filter((s: any) => s.contains("a")).len() }),
            }),
            jsx(Show, {
              when: model.groups.any((g: any) => g.items.filter((s: any) => s.contains("b")).len().gt(0)),
              children: jsx(Text, { children: "GroupHasB" }),
            }),
            // 8. Scoped local state: empty-initial slice (no extra `&`) vs seeded temp (`&(...)` in .len(), owned `filter` in <For>)
            jsx(For, {
              each: localItems,
              children: () => {
                const [emptyScoped] = useUiState([] as string[], "emptyScoped");
                const [seededScoped] = useUiState(["seed-a", "seed-b"], "seededScoped");
                return jsxs(Column, {
                  children: [
                    jsx(Text, { children: emptyScoped.filter((s) => s.contains("a")).len() }),
                    jsx(Text, { children: seededScoped.filter((s) => s.contains("a")).len() }),
                    jsx(For, {
                      each: seededScoped.filter((s) => s.contains("b")),
                      children: (x: any) => jsx(Text, { children: x }),
                    }),
                  ],
                });
              },
            }),
            jsx(For, {
              each: unhoistedFor,
              children: (flag: any) =>
                jsx(Show, { when: flag, children: jsx(Text, { children: "On" }) }),
            }),
            jsx(For, {
              each: tempFor,
              children: (item: any) => jsx(Text, { children: item }),
            }),
            jsx(For, {
              each: localRefFor,
              children: (item: any) => jsx(Text, { children: item }),
            }),
            jsx(Button, {
              onClick: saveList(mixedOwned),
              children: "SaveMixed",
            }),
            jsx(Button, {
              onClick: setLocalItems.clear,
              children: "Reset",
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
        appDir: "/tmp/draki-gpui-filter-ref/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-gpui-filter-ref/app/page.tsx",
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
      "/tmp/draki-gpui-filter-ref/src/generated",
    );

    assertValidRustSyntax(code);
    const viewSection = sliceRustFrom(code, "fn view_page_home(");

    // 1. Unhoisted <For each={model.flags.filter(...)}> uses filter_ref(...).into_iter() with borrowed `*item`
    assert.match(
      viewSection,
      /let __draki_iter = \(draki_ops::filter_ref\(&state\.data\.flags, \|(__u\d+)\| \*\1\)\.into_iter\(\)\)\.enumerate\(\); let mut __draki_items: Vec<gpui::AnyElement> = Vec::with_capacity\(__draki_iter\.size_hint\(\)\.0\); #\[allow\(unused_variables\)\] for \(index, item\) in __draki_iter \{ __draki_items\.push\(\(if \*item \{/,
    );
    // 2. Unhoisted .len() and .isEmpty() use filter_ref
    assert.match(
      viewSection,
      /draki_ops::len\(draki_ops::filter_ref\(&state\.ui\.local_items, \|(__u\d+)\| draki_ops::str_contains\(\1, "b"\)\)\)/,
    );
    assert.match(
      viewSection,
      /draki_ops::is_empty\(draki_ops::filter_ref\(&state\.ui\.local_items, \|(__u\d+)\| draki_ops::str_contains\(\1, "z"\)\)\)/,
    );
    // 3. CSE hoisted read-only filter shared across .len(), .isEmpty(), <Show>, and <For>
    const hoistedRefMatch = viewSection.match(
      /let (__draki_c\d+) = draki_ops::filter_ref\(&state\.ui\.local_items, \|(__u\d+)\| draki_ops::str_contains_ci\(\2, &state\.ui\.query\)\);/,
    );
    assert.ok(hoistedRefMatch, `expected hoisted filter_ref binding:\n${viewSection}`);
    const refIdent = hoistedRefMatch![1]!;
    assert.ok(viewSection.includes(`draki_ops::len(&${refIdent})`));
    assert.ok(viewSection.includes(`draki_ops::is_empty(&${refIdent})`));
    assert.ok(viewSection.includes(`if !${refIdent}.is_empty()`));
    assert.ok(viewSection.includes(`(${refIdent}.iter().copied()).enumerate()`));
    // 4. Mixed read-only + owned usage stays owned `draki_ops::filter`
    assert.match(
      viewSection,
      /let (__draki_c\d+) = draki_ops::filter\(&state\.data\.items, \|(__u\d+)\| draki_ops::str_contains\(\2, "keep"\)\);/,
    );
    // 5a. Unhoisted temp source in <For> falls back to owned `draki_ops::filter`, while .len() uses `filter_ref(&(...))`
    assert.match(
      viewSection,
      /draki_ops::filter\(state\.data\.get_temp_for\(\), \|(__u\d+)\| draki_ops::str_contains\(\1, "x"\)\)\.into_iter\(\)/,
    );
    assert.match(
      viewSection,
      /draki_ops::len\(draki_ops::filter_ref\(&\(state\.data\.get_temp_len\(\)\), \|(__u\d+)\| draki_ops::str_contains\(\1, "y"\)\)\)/,
    );
    // 5b. Hoisted method_call (`local_ref`) uses `filter_ref(&__draki_cN, ...)`
    const hoistedSrcMatch = viewSection.match(/let (__draki_c\d+) = state\.data\.get_hoisted_items\(\);/);
    assert.ok(hoistedSrcMatch, `expected hoisted get_hoisted_items:\n${viewSection}`);
    assert.match(
      viewSection,
      new RegExp(
        `draki_ops::filter_ref\\(&${hoistedSrcMatch![1]!}, \\|(__u\\d+)\\| draki_ops::str_contains\\(\\1, "h"\\)\\)\\.into_iter\\(\\)`,
      ),
    );
    // 6a. Hoisted base: chained .filter().filter() and .filter().any/.all/.count
    const chainedBaseMatch = viewSection.match(
      /let (__draki_c\d+) = draki_ops::filter_ref\(&state\.ui\.local_items, \|(__u\d+)\| draki_ops::str_contains\(\2, "a"\)\);/,
    );
    assert.ok(chainedBaseMatch, `expected hoisted base filter_ref:\n${viewSection}`);
    const baseIdent = chainedBaseMatch![1]!;
    assert.match(
      viewSection,
      new RegExp(
        `draki_ops::len\\(${baseIdent}\\.iter\\(\\)\\.copied\\(\\)\\.filter\\(\\|&(__u\\d+)\\| draki_ops::str_contains\\(\\1, "l"\\)\\)\\.collect::<Vec<_>>\\(\\)\\)`,
      ),
    );
    assert.match(
      viewSection,
      new RegExp(`${baseIdent}\\.iter\\(\\)\\.copied\\(\\)\\.any\\(\\|(__u\\d+)\\| draki_ops::str_eq\\(\\1, "alpha"\\)\\)`),
    );
    assert.match(
      viewSection,
      new RegExp(`${baseIdent}\\.iter\\(\\)\\.copied\\(\\)\\.all\\(\\|(__u\\d+)\\| draki_ops::str_contains\\(\\1, "a"\\)\\)`),
    );
    assert.match(
      viewSection,
      new RegExp(
        `${baseIdent}\\.iter\\(\\)\\.copied\\(\\)\\.filter\\(\\|&(__u\\d+)\\| draki_ops::str_contains\\(\\1, "g"\\)\\)\\.count\\(\\)`,
      ),
    );
    // 6b. Unhoisted base: chained .filter().filter() and .filter().any/.all/.count
    assert.match(
      viewSection,
      /draki_ops::len\(draki_ops::filter_ref\(&state\.ui\.local_items, \|(__u\d+)\| draki_ops::str_contains\(\1, "p"\)\)\.into_iter\(\)\.filter\(\|&(__u\d+)\| draki_ops::str_contains\(\2, "h"\)\)\.collect::<Vec<_>>\(\)\)/,
    );
    assert.match(
      viewSection,
      /draki_ops::filter_ref\(&state\.ui\.local_items, \|(__u\d+)\| draki_ops::str_contains\(\1, "m"\)\)\.into_iter\(\)\.any\(\|(__u\d+)\| draki_ops::str_eq\(\2, "gamma"\)\)/,
    );
    assert.match(
      viewSection,
      /draki_ops::filter_ref\(&state\.ui\.local_items, \|(__u\d+)\| draki_ops::str_contains\(\1, "e"\)\)\.into_iter\(\)\.all\(\|(__u\d+)\| draki_ops::str_contains\(\2, "t"\)\)/,
    );
    assert.match(
      viewSection,
      /draki_ops::filter_ref\(&state\.ui\.local_items, \|(__u\d+)\| draki_ops::str_contains\(\1, "t"\)\)\.into_iter\(\)\.filter\(\|&(__u\d+)\| draki_ops::str_eq\(\2, "beta"\)\)\.count\(\)/,
    );
    // 7. data_styles + BOOL_ARG_OPS keep sharedReadOnly hoisted as `filter_ref`
    assert.match(viewSection, new RegExp(`let __draki_d\\d+: bool = !${refIdent}\\.is_empty\\(\\);`));
    assert.match(viewSection, new RegExp(`draki_ops::and\\([^;]+, !${refIdent}\\.is_empty\\(\\)\\)`));
    // 8. Nested `loop_item` and `op_var` filter sources borrow via `filter_ref`
    assert.match(viewSection, /draki_ops::filter_ref\(&item\.items, \|(__u\d+)\| draki_ops::str_contains\(\1, "a"\)\)/);
    assert.match(viewSection, /draki_ops::filter_ref\(&(__u\d+)\.items, \|(__u\d+)\| draki_ops::str_contains\(\2, "b"\)\)/);
    // 9. Scoped local state: empty-initial slice has no extra `&`, while seeded temp borrows `&(...)` in `.len()` and falls back to owned `filter` in `<For>`
    assert.match(
      viewSection,
      /draki_ops::len\(draki_ops::filter_ref\(state\.ui\.empty_scoped\.get\(&index\)\.map\(\|v\| v\.as_slice\(\)\)\.unwrap_or\(&\[\]\), \|(__u\d+)\| draki_ops::str_contains\(\1, "a"\)\)\)/,
    );
    assert.match(
      viewSection,
      /draki_ops::len\(draki_ops::filter_ref\(&\(state\.ui\.seeded_scoped\.get\(&index\)\.cloned\(\)\.unwrap_or_else\([\s\S]*?\)\), \|(__u\d+)\| draki_ops::str_contains\(\1, "a"\)\)\)/,
    );
    assert.match(
      viewSection,
      /draki_ops::filter\(&state\.ui\.seeded_scoped\.get\(&index\)\.cloned\(\)\.unwrap_or_else\([\s\S]*?\), \|(__u\d+)\| draki_ops::str_contains\(\1, "b"\)\)\.into_iter\(\)/,
    );
  });

  test("automatically outlines large multi-branch <Show>, MDX linear <Column>, heavy <For>, layout non-slot chrome, and 20+ shortcuts into #[inline(never)] helpers while keeping small views inline", () => {
    const smallDoc = runWithEvalContext({}, (ctx) => {
      const [count, setCount] = useUiState(0, "count");
      // 5 shortcuts (< SHORTCUT_OUTLINE_THRESHOLD = 16) must stay inline in match_shortcut
      for (let i = 0; i < 5; i++) {
        useShortcut(`Alt+${i + 1}`, setCount.inc(1));
      }
      const raw = jsxs(Column, {
        children: [
          jsx(Text, { children: count }),
          jsx(Button, { onClick: setCount.inc(1), children: "Inc" }),
        ],
      });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        root: validateAndLowerNode(raw),
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
      };
    });

    const settingsDoc = runWithEvalContext({}, (ctx) => {
      const [activeTab, setActiveTab] = useUiState("tab_0", "active_tab");
      const [locale] = useUiState("en", "locale");
      const [showModal, setShowModal] = useUiState(false, "show_modal");
      const [items] = useUiState(["alpha", "beta", "gamma"], "items");
      const isZh = locale.eq("zh-CN");

      // Register 20 distinct shortcuts (>= 16) -> must split into exactly 2 chunks (12 + 8)
      for (let i = 0; i < 20; i++) {
        useShortcut(`Alt+${String.fromCharCode(65 + i)}`, setActiveTab(`tab_${i}`));
      }

      const tabs = Array.from({ length: 16 }, (_, i) =>
        jsx(Show, {
          when: activeTab.eq(`tab_${i}`),
          children: jsxs(Container, {
            class: "w-full p-4 bg-white dark:bg-zinc-900 rounded-xl border border-zinc-200 dark:border-zinc-800",
            children: [
              jsx(Svg, {
                content: `<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>`,
                class: "w-4 h-4 shrink-0 text-zinc-500 dark:text-zinc-300",
              }),
              ...(i === 0
                ? [
                    jsx(Image, {
                      filePath: "/tmp/draki-icon.png",
                      class: "w-5 h-5",
                    }),
                  ]
                : []),
              jsx(Text, {
                class: "text-sm font-semibold text-zinc-900 dark:text-zinc-100",
                children: isZh.select(`面板 ${i}`, `Panel ${i}`),
              }),
              jsx(Text, {
                class: "text-xs text-zinc-500 dark:text-zinc-400",
                children: isZh.select(`说明 ${i}`, `Description ${i}`),
              }),
              jsx(Button, {
                class: "px-3 py-1 rounded bg-blue-600 text-white hover:bg-blue-700",
                onClick: setShowModal(true),
                children: `Open Modal ${i}`,
              }),
              jsx(Button, {
                class: "px-3 py-1 rounded bg-zinc-200 dark:bg-zinc-700",
                onClick: setActiveTab(`tab_${(i + 1) % 16}`),
                children: `Next ${i}`,
              }),
            ],
          }),
        }),
      );

      // Heavy <For> with an inner 10-branch <Show> chain to exercise closure outlining inside loops
      const buildIconChain = (): any => {
        let chain: any = jsx(Text, { class: "text-xs dark:text-zinc-200", children: "default" });
        for (let k = 9; k >= 0; k--) {
          const nextFallback = chain;
          chain = jsx(Show, {
            when: activeTab.eq(`icon_${k}`),
            fallback: nextFallback,
            children: jsx(Container, {
              class: "p-1 rounded bg-zinc-100 dark:bg-zinc-800",
              children: jsx(Text, { class: "text-xs dark:text-white", children: `Icon ${k}` }),
            }),
          });
        }
        return chain;
      };

      const heavyFor = jsx(For, {
        each: items,
        children: (item: StrExpr) =>
          jsx(Container, {
            class: "w-full p-2 bg-white dark:bg-zinc-900 rounded",
            children: jsxs(Row, {
              class: "w-full gap-2 items-center",
              children: [
                buildIconChain(),
                jsx(Text, { class: "text-sm dark:text-zinc-100", children: item }),
                jsx(Button, {
                  class: "px-2 py-1 rounded bg-blue-500 hover:bg-blue-600",
                  onClick: setActiveTab("tab_0"),
                  children: "Select",
                }),
              ],
            }),
          }),
      });

      const modal = jsx(Modal, {
        open: showModal,
        onClose: setShowModal(false),
        children: jsxs(Column, {
          class: "gap-3 p-4",
          children: [
            jsx(Text, { class: "text-base font-bold dark:text-white", children: "Confirm Action" }),
            jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Modal body details" }),
            jsx(Button, {
              class: "px-3 py-2 rounded bg-blue-600 text-white",
              onClick: setShowModal(false),
              children: "Done",
            }),
          ],
        }),
      });

      const raw = jsxs(Stack, {
        class: "w-full h-full",
        children: [
          jsx(ScrollArea, {
            class: "w-full h-full",
            children: jsxs(Column, { class: "w-full gap-4 p-4", children: [...tabs, heavyFor] }),
          }),
          modal,
        ],
      });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/settings/page.tsx",
        root: validateAndLowerNode(raw),
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
      };
    });

    // MDX-style linear document with 0 <Show> and 0 <For>
    const mdxDoc = runWithEvalContext({}, () => {
      const blocks = Array.from({ length: 40 }, (_, i) =>
        jsxs(Container, {
          class: "w-full p-3 bg-white dark:bg-zinc-900 border border-zinc-200 dark:border-zinc-800 rounded-lg",
          children: [
            jsx(Text, {
              class: "text-sm font-semibold text-zinc-900 dark:text-zinc-100",
              children: `Section Heading ${i}`,
            }),
            jsx(Text, {
              class: "text-xs text-zinc-600 dark:text-zinc-400",
              children: `Body paragraph content for section ${i}.`,
            }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/docs/page.tsx",
        root: validateAndLowerNode(jsxs(Column, { class: "w-full gap-3 p-6", children: blocks })),
      };
    });

    // Layout with heavy sidebar chrome AND a heavy (>= 14 weight) <Slot /> wrapper so `irNodeContainsSlot` is exercised
    const layoutDoc = runWithEvalContext({}, () => {
      const navButtons = Array.from({ length: 12 }, (_, i) =>
        jsxs(Container, {
          class: "w-full px-3 py-2 rounded bg-zinc-100 dark:bg-zinc-800",
          children: [
            jsx(Text, { class: "text-sm font-medium dark:text-white", children: `Nav Item ${i}` }),
            jsx(Text, { class: "text-xs text-zinc-500 dark:text-zinc-400", children: `Sub ${i}` }),
          ],
        }),
      );
      const slotPaneHeader = Array.from({ length: 6 }, (_, i) =>
        jsx(Text, { class: "text-xs dark:text-zinc-300", children: `Pane Header ${i}` }),
      );
      const raw = jsxs(Row, {
        class: "w-full h-full",
        children: [
          jsx(Container, {
            class: "w-48 h-full p-3 bg-zinc-50 dark:bg-zinc-950",
            children: jsxs(Column, { class: "w-full gap-2", children: navButtons }),
          }),
          jsxs(Container, {
            class: "flex-1 h-full p-4 bg-white dark:bg-zinc-950",
            children: [
              ...slotPaneHeader,
              {
                [Symbol.for("draki.hnode")]: true,
                tag: "Slot",
                spec: { tag: "Slot", allowedProps: new Set(["name"]) },
                rawProps: { name: "children" },
                rawChildren: [],
              } as any,
            ],
          }),
        ],
      });
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/layout.tsx",
        root: validateAndLowerNode(raw, { allowSlot: true }),
      };
    });

    const tree: AppIrTree = {
      appDir: "/tmp/draki-gpui-outline-test/app",
      layouts: [
        {
          tsxPath: "app/layout.tsx",
          segments: [],
          params: [],
          moduleName: "layout_root",
          viewFnName: "view_layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          slotNames: [],
          parallelSlotIndices: [],
          ir: layoutDoc,
        },
      ],
      parallelSlots: [],
      pages: [
        {
          tsxPath: "app/page.tsx",
          segments: [],
          params: [],
          variantName: "Home",
          moduleName: "page_home",
          viewFnName: "view_page_home",
          appMsgVariant: "PageHome",
          layoutIndices: [0],
          ir: smallDoc,
        },
        {
          tsxPath: "app/settings/page.tsx",
          segments: [{ kind: "static", name: "settings" }],
          params: [],
          variantName: "Settings",
          moduleName: "page_settings",
          viewFnName: "view_page_settings",
          appMsgVariant: "PageSettings",
          layoutIndices: [0],
          ir: settingsDoc,
        },
        {
          tsxPath: "app/docs/page.tsx",
          segments: [{ kind: "static", name: "docs" }],
          params: [],
          variantName: "Docs",
          moduleName: "page_docs",
          viewFnName: "view_page_docs",
          appMsgVariant: "PageDocs",
          layoutIndices: [0],
          ir: mdxDoc,
        },
      ],
    };

    const code = generateGpuiAppRs(tree, "/tmp/out", { devtools: true });
    assertValidRustSyntax(code);

    const extractBalancedBlock = (src: string, openIdx: number, openCh: "{" | "(" = "{"): string => {
      const closeCh = openCh === "{" ? "}" : ")";
      assert.equal(src[openIdx], openCh);
      let depth = 0;
      let inString = false;
      let escaped = false;
      for (let i = openIdx; i < src.length; i++) {
        const ch = src[i]!;
        if (inString) {
          if (escaped) escaped = false;
          else if (ch === "\\") escaped = true;
          else if (ch === '"') inString = false;
          continue;
        }
        if (ch === '"') {
          inString = true;
        } else if (ch === openCh) {
          depth++;
        } else if (ch === closeCh) {
          depth--;
          if (depth === 0) return src.slice(openIdx, i + 1);
        }
      }
      throw new Error(`unbalanced ${openCh}${closeCh} in generated Rust`);
    };

    const extractHelpers = (prefix: string) => {
      const re = new RegExp(
        `#\\[inline\\(never\\)\\]\\n(?:#\\[allow\\([^\\]]*\\)\\]\\n)*fn (${prefix}\\d+)\\(([^)]*)\\) -> ([^{]+)\\{`,
        "g",
      );
      return Array.from(code.matchAll(re), (m) => {
        const openBrace = m.index! + m[0]!.length - 1;
        const body = extractBalancedBlock(code, openBrace, "{");
        return {
          name: m[1]!,
          params: m[2]!,
          ret: m[3]!.trim(),
          full: code.slice(m.index!, openBrace) + body,
        };
      });
    };

    const extractFnBody = (src: string, fnHeader: string): string => {
      const start = src.indexOf(fnHeader);
      assert.ok(start >= 0, `expected ${fnHeader} in generated code`);
      const openBrace = src.indexOf("{", start);
      assert.ok(openBrace > start, `expected opening brace for ${fnHeader}`);
      return src.slice(start, openBrace) + extractBalancedBlock(src, openBrace, "{");
    };

    // 1. Small page stays inline (zero outlined view helpers); when total app shortcuts >= 16,
    //    even smaller shortcut pages outline into per-page #[inline(never)] match_page_*_shortcut_0 helpers
    assert.ok(!code.includes("fn __draki_view_sub_page_home_"));
    assert.ok(code.includes("fn match_page_page_home_shortcut_0("));
    // Below-threshold standalone app (< 16 total shortcuts) keeps match_shortcut inline
    const smallOnlyCode = generateGpuiAppRs(
      {
        ...tree,
        pages: [tree.pages[0]!],
      },
      "/tmp/out",
      { devtools: false },
    );
    assertValidRustSyntax(smallOnlyCode);
    assert.ok(!smallOnlyCode.includes("fn match_page_page_home_shortcut_"));

    // Threshold Box<State>: small 1-field Home stays unboxed; 4-field Settings is Box<State>
    const pageStateEnum = sliceRustSection(code, "pub enum PageState {", "impl PageState {");
    assert.ok(pageStateEnum.includes("Home(page_home::State),"));
    assert.ok(pageStateEnum.includes("Settings(Box<page_settings::State>),"));
    assert.ok(code.includes("Self::Settings(Box::default())"));

    // Compact #[inline(never)] Svg & Img builders with exact dark/light/dimension/devtools args,
    // in-place DevTools styling, and outlined poll_devtools_tick
    assert.match(
      code,
      /draki_gpui_core::render_svg_icon_devtools\("__draki_svg_[0-9a-f]{8}", SVG_ICON_[0-9A-F]{8}, if (?:__draki_dark|theme_mode\.is_dark\(\)) \{ [^}]+ \} else \{ [^}]+ \}, Some\(gpui::Length::from\(gpui::px\(16\.0_f32\)\)\), Some\(gpui::Length::from\(gpui::px\(16\.0_f32\)\)\), None, \d+u32, devtools_active, devtools_hub\)/,
    );
    assert.ok(!code.includes("gpui::svg().data("));
    assert.match(
      code,
      /draki_gpui_core::render_img_compact_devtools\(\(std::path::PathBuf::from\("\/tmp\/draki-icon\.png"\)\)\.into\(\), None, Some\(gpui::Length::from\(gpui::px\(20\.0_f32\)\)\), Some\(gpui::Length::from\(gpui::px\(20\.0_f32\)\)\), None, None, \d+u32, devtools_active, devtools_hub\)/,
    );
    assert.ok(
      code.includes("__dt_sty_mut(&mut __el,"),
      "mutable style blocks must apply DevTools style overrides in-place via __dt_sty_mut",
    );
    assert.match(code, /#\[inline\(never\)\]\n\s*fn poll_devtools_tick\(/);

    // 2. Large multi-branch <Show> settings page outlines coalesced tab chunks & <Modal> into #[inline(never)] helpers
    const settingsHelpers = extractHelpers("__draki_view_sub_page_settings_");
    assert.ok(
      settingsHelpers.length >= 5,
      `expected >= 5 coalesced outlined helpers for settings page, got ${settingsHelpers.length}`,
    );
    const settingsViewBody = extractFnBody(code, "fn view_page_settings(");
    assert.ok(
      !settingsViewBody.includes("Confirm Action"),
      "expected <Modal> body to be outlined out of view_page_settings",
    );
    assert.ok(
      settingsHelpers.some((h) => h.full.includes("Confirm Action")),
      "expected outlined settings helper to contain <Modal> body",
    );
    assert.ok(
      settingsViewBody.includes("__draki_view_sub_page_settings_0("),
      "view_page_settings must call its outlined helpers",
    );
    assert.ok(
      !settingsViewBody.includes("Panel 0"),
      "tab branch must not remain inline inside view_page_settings",
    );

    // 3. Heavy <For> inner 10-branch <Show> chain tail-chunks via #[inline(never)] fn __draki_outline
    assert.match(
      code,
      /#\[inline\(never\)\]\n#\[allow\(dead_code\)\]\nfn __draki_outline<R>\(f: impl FnOnce\(\) -> R\) -> R/,
    );
    const closureOutlines = code.match(/__draki_outline\(\|\| -> gpui::AnyElement \{/g) ?? [];
    assert.ok(
      closureOutlines.length >= 1,
      `expected >= 1 tail-chunked __draki_outline call inside <For>, got ${closureOutlines.length}`,
    );

    // 4. MDX-style linear <Column> (0 <Show>, 0 <For>) outlines sibling chunks into Vec helpers & calls them
    const docsHelpers = extractHelpers("__draki_view_sub_page_docs_");
    const docsVecHelpers = docsHelpers.filter((h) => h.ret === "Vec<gpui::AnyElement>");
    assert.ok(
      docsVecHelpers.length >= 4,
      `expected >= 4 chunked Vec helpers for 40-section MDX page, got ${docsVecHelpers.length}`,
    );
    const docsViewBody = extractFnBody(code, "fn view_page_docs(");
    assert.ok(!docsViewBody.includes("Section Heading 0"), "MDX blocks must be outlined out of view_page_docs");
    for (const h of docsVecHelpers) {
      assert.ok(docsViewBody.includes(`${h.name}(`), `view_page_docs must call ${h.name}`);
    }

    // 5. Layout outlines heavy sidebar chrome while keeping the heavy <Slot> container inline (never moving `children`)
    const layoutHelpers = extractHelpers("__draki_view_sub_layout_root_");
    assert.ok(layoutHelpers.length >= 1, "expected layout chrome to be outlined");
    assert.ok(
      layoutHelpers.some((h) => h.full.includes("Nav Item 11")),
      "brace-balanced helper extraction must inspect full layout helper through Nav Item 11",
    );
    for (const h of layoutHelpers) {
      assert.ok(!h.params.includes("children: gpui::AnyElement"));
      assert.ok(
        !/\.child\(\s*children\s*\)/.test(h.full),
        `layout helper must not move owned slot variable into helper body:\n${h.full}`,
      );
    }
    const layoutViewBody = extractFnBody(code, "fn view_layout_root(");
    assert.ok(layoutViewBody.includes("__draki_view_sub_layout_root_0("));
    assert.match(layoutViewBody, /\.child\(\s*children\s*\)/);

    // 6. 20 shortcuts (>= 16) chunk into exactly 2 #[inline(never)] helpers (12 + 8) in strict LIFO order
    const shortcutRe =
      /#\[inline\(never\)\]\n\s*#\[allow\([^\]]*\)\]\n\s*fn (match_page_page_settings_shortcut_\d+)\([^{]+\{/g;
    const shortcutHelpers = Array.from(code.matchAll(shortcutRe), (m) => {
      const openBrace = m.index! + m[0]!.length - 1;
      return {
        name: m[1]!,
        full: code.slice(m.index!, openBrace) + extractBalancedBlock(code, openBrace, "{"),
      };
    });
    assert.equal(
      shortcutHelpers.length,
      2,
      `expected exactly 2 shortcut chunks for 20 shortcuts, got ${shortcutHelpers.length}`,
    );
    const [chunk0, chunk1] = shortcutHelpers;
    assert.equal(
      (chunk0!.full.match(/KeyCode::Key[A-T]\b/g) ?? []).length,
      12,
      "chunk 0 must hold first 12 LIFO shortcuts (KeyT..KeyI)",
    );
    assert.equal(
      (chunk1!.full.match(/KeyCode::Key[A-T]\b/g) ?? []).length,
      8,
      "chunk 1 must hold remaining 8 LIFO shortcuts (KeyH..KeyA)",
    );
    assert.ok(chunk0!.full.includes("KeyCode::KeyT") && chunk0!.full.includes("KeyCode::KeyI"));
    assert.ok(chunk1!.full.includes("KeyCode::KeyH") && chunk1!.full.includes("KeyCode::KeyA"));
    assert.ok(
      chunk0!.full.indexOf("KeyCode::KeyT") < chunk0!.full.indexOf("KeyCode::KeyI"),
      "chunk 0 must preserve LIFO declaration order",
    );
    const matchShortcutBody = extractFnBody(code, "pub fn match_shortcut(");
    const call0Idx = matchShortcutBody.indexOf("self.match_page_page_settings_shortcut_0(");
    const call1Idx = matchShortcutBody.indexOf("self.match_page_page_settings_shortcut_1(");
    assert.ok(call0Idx > 0 && call1Idx > call0Idx, "match_shortcut must invoke shortcut_0 before shortcut_1");

    // 7. EVERY outlined helper that emits tracked nodes receives DevTools parameters when devtools: true
    const allHelpers = extractHelpers("__draki_view_sub_[a-z0-9_]+_");
    assert.ok(allHelpers.length >= 12, `expected >= 12 outlined helpers, got ${allHelpers.length}`);
    for (const h of allHelpers) {
      assert.ok(
        h.params.includes("devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub") &&
          h.params.includes("devtools_active: bool"),
        `outlined helper ${h.name} missing DevTools params:\n${h.params}`,
      );
    }
  });

  test("enforces GPUI outlining boundaries: root weight 48 vs 49, shortcut 15 vs 16, Box<State> boundaries, compact Svg/Img fallbacks, CSE hoist isolation, Tooltip inAppCx guard, Table inLocalScope, deep wrapper chains, and devtools:false + dynamic [id] params", () => {
    const extractBalancedBlock = (src: string, openIdx: number, openCh: "{" | "(" = "{"): string => {
      const closeCh = openCh === "{" ? "}" : ")";
      assert.equal(src[openIdx], openCh);
      let depth = 0;
      let inString = false;
      let escaped = false;
      for (let i = openIdx; i < src.length; i++) {
        const ch = src[i]!;
        if (inString) {
          if (escaped) escaped = false;
          else if (ch === "\\") escaped = true;
          else if (ch === '"') inString = false;
          continue;
        }
        if (ch === '"') {
          inString = true;
        } else if (ch === openCh) {
          depth++;
        } else if (ch === closeCh) {
          depth--;
          if (depth === 0) return src.slice(openIdx, i + 1);
        }
      }
      throw new Error(`unbalanced ${openCh}${closeCh} in generated Rust`);
    };

    const buildExactWeightDoc = (targetWeight: number) =>
      runWithEvalContext({}, () => {
        // root Column (1) + heavy container (dark Container 2 + 10 plain Texts 10 = 12) = base weight 13
        const extraPlainTexts = targetWeight - 13;
        assert.ok(extraPlainTexts >= 0);
        const children: any[] = [
          ...Array.from({ length: extraPlainTexts }, (_, i) => jsx(Text, { children: `T${i}` })),
          jsxs(Container, {
            class: "bg-white dark:bg-zinc-900",
            children: Array.from({ length: 10 }, (_, j) => jsx(Text, { children: `H${j}` })),
          }),
        ];
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/boundary/page.tsx",
          root: validateAndLowerNode(jsxs(Column, { children })),
        };
      });

    // Exact boundary: 48 (<= OUTLINE_ROOT_THRESHOLD -> inline) vs 49 (> OUTLINE_ROOT_THRESHOLD -> outlined)
    const atThresholdDoc = buildExactWeightDoc(48);
    const overThresholdDoc = buildExactWeightDoc(49);
    assert.equal(estimateIrNodeWeight(atThresholdDoc.root), 48);
    assert.equal(estimateIrNodeWeight(overThresholdDoc.root), 49);

    // Exact shortcut boundary: 15 (inline) vs 16 (outlined)
    const buildShortcutCountDoc = (n: number) =>
      runWithEvalContext({}, (ctx) => {
        const [hits, setHits] = useUiState(0, "hits");
        for (let i = 0; i < n; i++) {
          useShortcut(`Alt+${String.fromCharCode(65 + i)}`, setHits.inc(1));
        }
        return {
          version: 1 as const,
          kind: "page" as const,
          source: `app/sc${n}/page.tsx`,
          root: validateAndLowerNode(jsx(Text, { children: hits })),
          local_states: ctx.localStates.decls,
          shortcuts: ctx.localStates.shortcuts,
        };
      });
    const sc15Code = generateGpuiAppRs(
      {
        appDir: "/tmp/sc15",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            tsxPath: "app/page.tsx",
            segments: [],
            params: [],
            variantName: "Home",
            moduleName: "page_home",
            viewFnName: "view_page_home",
            appMsgVariant: "PageHome",
            layoutIndices: [],
            ir: buildShortcutCountDoc(15),
          },
        ],
      },
      "/tmp/out",
      { devtools: false },
    );
    assertValidRustSyntax(sc15Code);
    assert.ok(!sc15Code.includes("fn match_page_page_home_shortcut_0("), "15 shortcuts must stay inline");

    const sc16Code = generateGpuiAppRs(
      {
        appDir: "/tmp/sc16",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            tsxPath: "app/page.tsx",
            segments: [],
            params: [],
            variantName: "Home",
            moduleName: "page_home",
            viewFnName: "view_page_home",
            appMsgVariant: "PageHome",
            layoutIndices: [],
            ir: buildShortcutCountDoc(16),
          },
        ],
      },
      "/tmp/out",
      { devtools: false },
    );
    assertValidRustSyntax(sc16Code);
    assert.ok(sc16Code.includes("fn match_page_page_home_shortcut_0("), "16 shortcuts must outline into chunks");
    assert.ok(sc16Code.includes("fn match_page_page_home_shortcut_1("), "16 shortcuts must split into 12 + 4");

    // Exact shouldBoxStateUnit boundaries: 3 vs 4 scalar fields, contract fields/structs, heavy kinds incl. markdown_items
    const docWithScalars = (count: number) =>
      runWithEvalContext({}, (ctx) => {
        for (let i = 0; i < count; i++) {
          useUiState(i, `f_${i}`);
        }
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/scalars/page.tsx",
          root: validateAndLowerNode(jsx(Text, { children: "ok" })),
          local_states: ctx.localStates.decls,
        };
      });
    const docWithEditor = runWithEvalContext({}, (ctx) => {
      useTextEditor("init", "ed");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/ed/page.tsx",
        root: validateAndLowerNode(jsx(Text, { children: "ed" })),
        local_states: ctx.localStates.decls,
      };
    });
    const docWithMarkdown = runWithEvalContext({}, (ctx) => {
      useMarkdown("# Hello", "md");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/md/page.tsx",
        root: validateAndLowerNode(jsx(Text, { children: "md" })),
        local_states: ctx.localStates.decls,
      };
    });
    assert.equal(shouldBoxStateUnit(docWithScalars(3)), false, "3 scalar fields must stay unboxed");
    assert.equal(shouldBoxStateUnit(docWithScalars(4)), true, "4 scalar fields must box");
    assert.equal(
      shouldBoxStateUnit(docWithScalars(2), {
        rsPath: "page.rs",
        genTsPath: "page.gen.ts",
        structName: "PageModel",
        messageName: "Message",
        enums: [],
        fields: [
          { name: "a", ty: "i32" },
          { name: "b", ty: "i32" },
        ],
        methods: [],
      }),
      true,
      "2 local + 2 contract fields (= 4) must box",
    );
    assert.equal(
      shouldBoxStateUnit(docWithScalars(0), {
        rsPath: "page.rs",
        genTsPath: "page.gen.ts",
        structName: "PageModel",
        messageName: "Message",
        enums: [],
        structs: [{ name: "Row", fields: [{ name: "id", ty: "i32" }] }],
        fields: [],
        methods: [],
      }),
      true,
      "contract with structs must box",
    );
    assert.equal(shouldBoxStateUnit(docWithEditor), true, "single text_editor state must box");
    assert.equal(shouldBoxStateUnit(docWithMarkdown), true, "single useMarkdown (markdown_items) state must box");

    const edgeDoc = runWithEvalContext({}, (ctx) => {
      const params = useParams<{ id: StrExpr }>();
      const [tab, setTab] = useUiState("a", "tab");
      const [items] = useUiState(["alpha", "apricot", "beta"], "items");
      const [_f2] = useUiState(0, "f2");
      const [_f3] = useUiState(false, "f3");

      // 18 shortcuts on a dynamic [id] route to verify params flow into shortcut chunk helpers
      for (let i = 0; i < 18; i++) {
        useShortcut(`Alt+${String.fromCharCode(65 + i)}`, setTab(params.id));
      }

      // Repeated CSE filter used twice inside the SAME outlined branch AND in a sibling branch
      const filteredA = items.filter((s) => s.contains("a"));

      const branchA = jsx(Show, {
        when: tab.eq("a"),
        children: jsxs(Container, {
          class: "p-4 bg-white dark:bg-zinc-900 rounded-lg border border-zinc-200 dark:border-zinc-800",
          children: [
            // Compact Svg & Img (devtools: false) + unsupported-prop inline fallbacks (`shrink` / `min-w-4`)
            jsx(Svg, {
              content: `<svg viewBox="0 0 16 16"><path d="M2 2h12v12H2z"/></svg>`,
              class: "w-4 h-4 shrink-0 text-zinc-700 dark:text-zinc-200",
            }),
            jsx(Svg, {
              content: `<svg viewBox="0 0 16 16"><rect width="12" height="12"/></svg>`,
              class: "w-4 h-4 shrink text-zinc-700",
            }),
            jsx(Image, {
              filePath: "/tmp/compact-no-dt.png",
              class: "w-6 h-6 opacity-90",
            }),
            jsx(Image, {
              filePath: "/tmp/fallback-minw-img.png",
              class: "w-6 h-6 min-w-4",
            }),
            jsx(Text, { class: "text-sm dark:text-white", children: ["Count1: ", filteredA.len()] }),
            jsx(Text, { class: "text-sm dark:text-white", children: ["Count2: ", filteredA.len()] }),
            jsx(Text, { class: "text-xs dark:text-zinc-400", children: ["Route: ", params.id] }),
            jsx(Button, { class: "px-2 py-1 rounded bg-blue-600", onClick: setTab("b"), children: "B" }),
            jsx(Button, { class: "px-2 py-1 rounded bg-zinc-200", onClick: setTab("a"), children: "A" }),
          ],
        }),
      });

      const branchB = jsx(Show, {
        when: tab.eq("b"),
        children: jsxs(Container, {
          class: "p-4 bg-white dark:bg-zinc-900 rounded-lg border border-zinc-200 dark:border-zinc-800",
          children: [
            jsx(Text, { class: "text-sm dark:text-white", children: ["OtherCount: ", filteredA.len()] }),
            jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Branch B details" }),
            jsx(Button, { class: "px-2 py-1 rounded bg-blue-600", onClick: setTab("a"), children: "Back" }),
            jsx(Button, { class: "px-2 py-1 rounded bg-zinc-200", onClick: setTab("b"), children: "Stay" }),
          ],
        }),
      });

      // Heavy <Tooltip content={...}> (weight >= 14): MUST stay inline inside tooltip closure (inAppCx / tooltipCaptures)
      const heavyTooltip = jsx(Tooltip, {
        content: jsxs(Column, {
          class: "p-2 gap-1",
          children: Array.from({ length: 8 }, (_, i) =>
            jsx(Text, { class: "text-xs dark:text-zinc-200", children: `Tooltip Line ${i}` }),
          ),
        }),
        children: jsx(Text, { children: "Hover me" }),
      });

      // Dynamic <Table rows={items}> with heavy cell (weight >= 12): MUST use __draki_outline, NOT top-level fn
      const dynamicTable = jsx(Table, {
        rows: items,
        columns: [
          {
            header: "Item",
            render: (row: StrExpr) =>
              jsxs(Container, {
                class: "p-2 bg-white dark:bg-zinc-900 rounded border border-zinc-200 dark:border-zinc-800",
                children: [
                  jsx(Text, { class: "text-sm font-semibold dark:text-white", children: row }),
                  jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 1" }),
                  jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 2" }),
                  jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 3" }),
                  jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 4" }),
                  jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 5" }),
                ],
              }),
          },
        ],
      });

      // 9 nested single-child <Container> wrappers (> OUTLINE_SINGLE_WRAPPER_MAX_DEPTH = 6)
      let deepChain: any = jsxs(Container, {
        class: "p-2 bg-white dark:bg-zinc-900",
        children: [
          jsx(Text, { children: "Deep Leaf 1" }),
          jsx(Text, { children: "Deep Leaf 2" }),
          jsx(Text, { children: "Deep Leaf 3" }),
        ],
      });
      for (let d = 0; d < 9; d++) {
        deepChain = jsx(Container, { class: "p-1", children: deepChain });
      }

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/items/[id]/page.tsx",
        root: validateAndLowerNode(
          jsxs(Column, {
            class: "w-full gap-4 p-4",
            children: [branchA, branchB, heavyTooltip, dynamicTable, deepChain],
          }),
        ),
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
      };
    });

    // Boxed static layout (4 fields), boxed dynamic layout (4 fields), and boxed error boundary (markdown_items)
    const makeBoxedLayoutDoc = (source: string) =>
      runWithEvalContext({}, (ctx) => {
        for (let i = 0; i < 4; i++) useUiState(i, `lf_${i}`);
        return {
          version: 1 as const,
          kind: "layout" as const,
          source,
          local_states: ctx.localStates.decls,
          root: validateAndLowerNode(
            jsx(Container, {
              children: {
                [Symbol.for("draki.hnode")]: true,
                tag: "Slot",
                spec: { tag: "Slot", allowedProps: new Set(["name"]) },
                rawProps: { name: "children" },
                rawChildren: [],
              } as any,
            }),
            { allowSlot: true },
          ),
        };
      });

    const tree: AppIrTree = {
      appDir: "/tmp/draki-gpui-edge-test/app",
      layouts: [
        {
          tsxPath: "app/layout.tsx",
          segments: [],
          params: [],
          moduleName: "layout_root",
          viewFnName: "view_layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          slotNames: [],
          parallelSlotIndices: [],
          ir: makeBoxedLayoutDoc("app/layout.tsx"),
        },
        {
          tsxPath: "app/items/[id]/layout.tsx",
          segments: [
            { kind: "static", name: "items" },
            { kind: "dynamic", name: "id" },
          ],
          params: ["id"],
          moduleName: "layout_items_id",
          viewFnName: "view_layout_items_id",
          fieldName: "items_id",
          appMsgVariant: "LayoutItemsId",
          slotNames: [],
          parallelSlotIndices: [],
          ir: makeBoxedLayoutDoc("app/items/[id]/layout.tsx"),
        },
      ],
      parallelSlots: [],
      errorEntries: [
        {
          kind: "error",
          segments: [],
          tsxPath: "app/error.tsx",
          moduleName: "error_root",
          fieldName: "error_root",
          appMsgVariant: "ErrorRoot",
          viewFnName: "view_error_root",
          params: [],
          layoutIndices: [0],
          ir: docWithMarkdown,
        },
      ],
      pages: [
        {
          tsxPath: "app/under/page.tsx",
          segments: [{ kind: "static", name: "under" }],
          params: [],
          variantName: "Under",
          moduleName: "page_under",
          viewFnName: "view_page_under",
          appMsgVariant: "PageUnder",
          layoutIndices: [0],
          ir: atThresholdDoc,
        },
        {
          tsxPath: "app/over/page.tsx",
          segments: [{ kind: "static", name: "over" }],
          params: [],
          variantName: "Over",
          moduleName: "page_over",
          viewFnName: "view_page_over",
          appMsgVariant: "PageOver",
          layoutIndices: [0],
          ir: overThresholdDoc,
        },
        {
          tsxPath: "app/items/[id]/page.tsx",
          segments: [
            { kind: "static", name: "items" },
            { kind: "dynamic", name: "id" },
          ],
          params: ["id"],
          variantName: "ItemDetail",
          moduleName: "page_item_detail",
          viewFnName: "view_page_item_detail",
          appMsgVariant: "PageItemDetail",
          layoutIndices: [0, 1],
          ir: edgeDoc,
        },
      ],
    };

    const code = generateGpuiAppRs(tree, "/tmp/out", { devtools: false });
    assertValidRustSyntax(code);

    // 1. Exact root threshold boundary: weight 48 (<= 48) stays inline; weight 49 (> 48) emits outlined helper
    assert.ok(!code.includes("fn __draki_view_sub_page_under_"));
    assert.ok(code.includes("fn __draki_view_sub_page_over_0("));

    // Box<State> in dynamic PageState, static + dynamic LayoutStates, and markdown BoundaryStates
    const pageStateEnum = sliceRustSection(code, "pub enum PageState {", "impl PageState {");
    assert.ok(
      pageStateEnum.includes("ItemDetail { state: Box<page_item_detail::State>, __param_id: String },"),
      "dynamic 4-field page must box PageState.state",
    );
    const layoutStatesStruct = sliceRustSection(code, "pub struct LayoutStates {", "impl LayoutStates {");
    assert.ok(layoutStatesStruct.includes("pub root: Box<layout_root::State>,"));
    assert.ok(layoutStatesStruct.includes("pub items_id: Option<Box<LayoutItemsIdState>>,"));
    const boundaryStart = code.indexOf("pub struct BoundaryStates {");
    assert.ok(boundaryStart >= 0, "expected pub struct BoundaryStates");
    const boundaryStatesStruct = extractBalancedBlock(
      code,
      code.indexOf("{", boundaryStart),
      "{",
    );
    assert.ok(boundaryStatesStruct.includes("pub error_root: Box<error_root::State>,"));

    // Compact Svg/Img (devtools: false) AND unsupported-prop inline fallback (`shrink` on Svg -> static_svg, `min-w-4` on Image -> gpui::img)
    assert.match(
      code,
      /draki_gpui_core::render_svg_icon\("__draki_svg_[0-9a-f]{8}", SVG_ICON_[0-9A-F]{8}, if (?:__draki_dark|theme_mode\.is_dark\(\)) \{ [^}]+ \} else \{ [^}]+ \}, Some\(gpui::Length::from\(gpui::px\(16\.0_f32\)\)\), Some\(gpui::Length::from\(gpui::px\(16\.0_f32\)\)\), None\)/,
    );
    assert.ok(!code.includes("render_svg_icon_devtools("));
    assert.ok(
      code.includes('draki_gpui_core::static_svg(gpui::SharedString::new_static("__draki_svg_'),
      "Svg with flex_shrink != 0 must fall back to inline draki_gpui_core::static_svg(...)",
    );
    assert.match(
      code,
      /draki_gpui_core::render_img_compact\(\(std::path::PathBuf::from\("\/tmp\/compact-no-dt\.png"\)\)\.into\(\), None, Some\(gpui::Length::from\(gpui::px\(24\.0_f32\)\)\), Some\(gpui::Length::from\(gpui::px\(24\.0_f32\)\)\), None, Some\(0\.9_f32\)\)/,
    );
    assert.ok(!code.includes("render_img_compact_devtools("));
    assert.ok(
      code.includes("gpui::img(") && code.includes("fallback-minw-img.png"),
      "Image with min-w-4 must fall back to inline gpui::img()",
    );

    const extractEdgeHelpers = () => {
      const re =
        /#\[inline\(never\)\]\n(?:#\[allow\([^\]]*\)\]\n)*fn (__draki_view_sub_page_item_detail_\d+)\(([^)]*)\) -> ([^{]+)\{/g;
      return Array.from(code.matchAll(re), (m) => {
        const openBrace = m.index! + m[0]!.length - 1;
        return {
          name: m[1]!,
          params: m[2]!,
          ret: m[3]!.trim(),
          full: code.slice(m.index!, openBrace) + extractBalancedBlock(code, openBrace, "{"),
        };
      });
    };
    const edgeHelpers = extractEdgeHelpers();
    assert.ok(edgeHelpers.length >= 2, `expected >= 2 coalesced edge helpers, got ${edgeHelpers.length}`);

    // 2. CSE hoist isolation: brace-balanced scan verifies Count1 AND Count2 AND Route inside branchAHelper
    const branchAHelper = edgeHelpers.find((h) => h.full.includes("Count1:"));
    assert.ok(branchAHelper, "expected branchA to be outlined into its own helper");
    assert.ok(branchAHelper!.full.includes("Count2:"), "brace-balanced extractor must reach Count2:");
    assert.ok(branchAHelper!.full.includes("Route:"), "brace-balanced extractor must reach Route:");
    assert.match(branchAHelper!.full, /let __draki_c0 = draki_ops::filter_ref\(/);
    for (const h of edgeHelpers) {
      const refs = new Set(h.full.match(/\b__draki_c\d+\b/g) ?? []);
      for (const ident of refs) {
        assert.ok(
          h.full.includes(`let ${ident} =`),
          `outlined helper ${h.name} references parent CSE binding ${ident} without defining it locally:\n${h.full}`,
        );
      }
    }

    // 3. Heavy <Tooltip content={...}> (inAppCx / tooltipCaptures): mandatory hit across ALL 8 lines
    const tipIdx = code.indexOf(".tooltip(");
    assert.ok(tipIdx >= 0, "expected generated .tooltip( closure for heavyTooltip");
    const tipCall = extractBalancedBlock(code, tipIdx + ".tooltip".length, "(");
    for (let i = 0; i < 8; i++) {
      assert.ok(tipCall.includes(`Tooltip Line ${i}`), `missing Tooltip Line ${i} inside tooltip closure`);
    }
    assert.ok(!tipCall.includes("__draki_view_sub_"), "tooltip closure must not call top-level outlined helper");
    assert.ok(!tipCall.includes("__draki_outline("), "tooltip closure must not call __draki_outline");

    // 4. Dynamic <Table> cell (`inLocalScope`): verify __draki_outline wraps Cell Meta 1..5 inside the `for (index, row)` loop
    const tableHelper = edgeHelpers.find((h) => h.full.includes("Cell Meta 1"));
    assert.ok(tableHelper, "expected dynamic <Table> to reside in an outlined helper");
    const forRowIdx = tableHelper!.full.indexOf("for (index, row) in");
    const outlineIdx = tableHelper!.full.indexOf("__draki_outline(|| -> gpui::AnyElement {", forRowIdx);
    const meta1Idx = tableHelper!.full.indexOf("Cell Meta 1", outlineIdx);
    const meta5Idx = tableHelper!.full.indexOf("Cell Meta 5", meta1Idx);
    assert.ok(
      forRowIdx >= 0 && outlineIdx > forRowIdx && meta1Idx > outlineIdx && meta5Idx > meta1Idx,
      `expected for (index, row) -> __draki_outline -> Cell Meta 1..5 inside ${tableHelper!.name}`,
    );

    // 5. Deep single-child wrapper chain (> 6) breaks MID-CHAIN into an outlined helper
    const deepLeafHelper = edgeHelpers.find((h) => h.full.includes("Deep Leaf 1"));
    assert.ok(deepLeafHelper, "expected 9-deep wrapper chain leaf to be outlined");
    const leafDivCount = (deepLeafHelper!.full.match(/gpui::div\(\)\.flex\(\)\.flex_col\(\)/g) ?? []).length;
    assert.ok(
      leafDivCount >= 2 && leafDivCount <= 6,
      `expected 9-deep single-child chain to break mid-chain (got ${leafDivCount} containers inside ${deepLeafHelper!.name})`,
    );
    assert.ok(
      code.indexOf(`${deepLeafHelper!.name}(`) !== code.indexOf(`fn ${deepLeafHelper!.name}(`) + 3,
      `expected ${deepLeafHelper!.name} to be invoked by outer mid-chain wrapper`,
    );

    // 6. devtools: false omits DevTools params; dynamic `[id]` params flow into helpers that reference `params` (and elide where unused)
    assert.ok(!code.includes("devtools_hub:"));
    assert.ok(!code.includes("devtools_active: bool"));
    assert.ok(
      branchAHelper!.params.includes("params: ItemDetailParams<'_>"),
      `branchAHelper missing dynamic route params:\n${branchAHelper!.params}`,
    );
    assert.ok(
      !deepLeafHelper!.params.includes("params:"),
      `deepLeafHelper must elide unused dynamic route params:\n${deepLeafHelper!.params}`,
    );
    assert.match(
      code,
      /fn match_page_page_item_detail_shortcut_0\([^)]*params: ItemDetailParams<'_>/,
    );
  });
});
