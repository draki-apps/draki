/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, before, describe, test } from "node:test";
import {
  Button,
  Chart,
  Checkbox,
  Column,
  Container,
  Divider,
  For,
  Grid,
  Image,
  Input,
  Link,
  Markdown,
  Modal,
  Motion,
  MouseArea,
  PaneGrid,
  Progress,
  QrCode,
  Radio,
  RichText,
  Row,
  ScrollArea,
  Select,
  Show,
  Slider,
  Spacer,
  Span,
  Stack,
  StaticEvalError,
  Svg,
  Switch,
  Table,
  Text,
  TextEditor,
  Tooltip,
  batch,
  clipboard,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  definePrimitive,
  dialog,
  localImage,
  notify,
  pluginEffect,
  runWithEvalContext,
  setActiveStylePlugin,
  useMarkdown,
  useParams,
  usePathname,
  useRoute,
  useSearchParams,
  useShortcut,
  useTextEditor,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  windows,
  withCompilerPlugins,
  type AppIrTree,
  type CompilerPlugin,
  type RustContractSpec,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import {
  ViewIdCounter,
  WebAnchor,
  WebCanvas,
  WebHtml,
  WebPortal,
  emitWebNode,
  formatRustCode,
  generateWebAppRs,
  web,
  webTarget,
} from "../src/index.ts";
import {
  assertIdent,
  escapeRustString,
  formatF64,
  formatFloat,
} from "../src/emit/primitives.ts";
import { allocWidgetIdExpr } from "../src/emit/context.ts";
import { emitWebShortcutBindingConst } from "../src/shortcuts_emit.ts";
import { clearRegisteredImages } from "../../core/src/images.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(
      `rustfmt failed to spawn (${res.error.message}); install rustfmt to run syntax checks`,
    );
  }
  assert.equal(
    res.status,
    0,
    `Generated Rust failed rustfmt syntax check:\n${res.stderr}`,
  );
}

/**
 * Compiles and executes a generated Web Rust module in an isolated temp crate
 * with `#![deny(warnings)]` against `draki-web-core` and `draki-ops`.
 */
function runIsolatedCargoProbe(opts: {
  probeName: string;
  generatedRs: string;
  extraFiles?: Record<string, string>;
  testBodyRs: string;
}): void {
  const repoRoot = resolve(import.meta.dirname, "../../..");
  const webCratePath = join(repoRoot, "crates/draki-web-core");
  const opsCratePath = join(repoRoot, "crates/draki-ops");
  const lockfile = join(repoRoot, "Cargo.lock");

  const scratch = mkdtempSync(join(tmpdir(), `draki-web-${opts.probeName}-`));
  try {
    mkdirSync(join(scratch, "src/generated"), { recursive: true });
    if (existsSync(lockfile)) {
      copyFileSync(lockfile, join(scratch, "Cargo.lock"));
    }
    writeFileSync(
      join(scratch, "Cargo.toml"),
      [
        "[package]",
        `name = ${JSON.stringify(`draki-web-${opts.probeName}`)}`,
        'version = "0.1.0"',
        'edition = "2024"',
        "",
        "[dependencies]",
        `draki-web-core = { path = ${JSON.stringify(webCratePath)} }`,
        `draki-ops = { path = ${JSON.stringify(opsCratePath)} }`,
        "",
      ].join("\n"),
    );
    writeFileSync(join(scratch, "src/generated/mod.rs"), opts.generatedRs);
    if (opts.extraFiles) {
      for (const [relPath, content] of Object.entries(opts.extraFiles)) {
        const abs = join(scratch, relPath);
        mkdirSync(resolve(abs, ".."), { recursive: true });
        writeFileSync(abs, content);
      }
    }
    writeFileSync(
      join(scratch, "src/lib.rs"),
      `#![deny(warnings)]\npub mod generated;\n\n${opts.testBodyRs}\n`,
    );

    const cargoArgs = existsSync(lockfile)
      ? ["test", "--offline", "--quiet"]
      : ["test", "--quiet"];
    const cargoRes = spawnSync("cargo", cargoArgs, {
      cwd: scratch,
      env: {
        ...process.env,
        CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR ?? join(scratch, "target"),
      },
      encoding: "utf8",
    });
    if (cargoRes.error) {
      assert.fail(`Failed to spawn cargo: ${cargoRes.error.message}`);
    }
    assert.equal(
      cargoRes.status,
      0,
      `Generated Web Rust probe (${opts.probeName}) failed cargo test:\nSTDOUT:\n${cargoRes.stdout}\nSTDERR:\n${cargoRes.stderr}`,
    );
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

describe("@draki/web-core Web primitives, styles, plugins, and codegen", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("validates, lowers, and emits all 4 Web primitives, ARIA/data attrs, and rejects invalid usage", () => {
    const state = createStateProxy<{
      href: string;
      status: string;
      active: boolean;
    }>();
    const onDown = createContractAction("PointerDown");
    const onMove = createContractAction("PointerMove", { payload: true });
    const onUp = createContractAction("PointerUp");

    const raw = (
      <WebHtml
        tag="main"
        id="app-main"
        testId="main-region"
        role="main"
        ariaLabel="Primary Workspace"
        aria-live="polite"
        data-section="hero"
        data-active={state.active}
        class="w-full h-full p-4 bg-white dark:bg-zinc-950 hover:bg-zinc-100 active:bg-zinc-200 data-[active]:border-blue-500"
      >
        <WebAnchor
          href={state.href}
          target="_blank"
          rel="noopener noreferrer"
          id="docs-link"
          testId="ext-link"
          ariaLabel="Open documentation"
          class="text-blue-600 underline"
        >
          Read Docs
        </WebAnchor>
        <WebCanvas
          width={640}
          height={360}
          id="stage"
          testId="draw-canvas"
          role="img"
          ariaLabel="Interactive stage"
          onPointerDown={onDown}
          onPointerMove={onMove}
          onPointerUp={onUp}
          class="rounded-lg border border-zinc-300 dark:border-zinc-700"
        />
        <WebPortal target="#modal-root" id="portal-host" testId="modal-portal">
          <Text>Portal Content: {state.status}</Text>
        </WebPortal>
      </WebHtml>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.tag, "WebHtml");

    const rust = emitWebNode(ir, {
      mode: {
        kind: "routed_page",
        pages: [{ segments: [], variantName: "Home" }],
        msgPath: "page_home_msg::Message",
        appMsgVariant: "PageHome",
      },
      idCounter: new ViewIdCounter(),
    });
    assertValidRustSyntax(`fn _check() { let _ = ${rust}; }`);

    assert.ok(rust.includes('draki_web_core::web_html("main"'));
    assert.ok(rust.includes('.id("app-main")'));
    assert.ok(rust.includes('.test_id("main-region")'));
    assert.ok(rust.includes('.role("main")'));
    assert.ok(rust.includes('.aria("aria-label", "Primary Workspace")'));
    assert.ok(rust.includes('.aria("aria-live", "polite")'));
    assert.ok(rust.includes('.data("data-section", "hero")'));
    assert.ok(rust.includes('.data("data-active"'));
    assert.ok(rust.includes("state.active"));
    assert.ok(rust.includes(".hover_style("));
    assert.ok(rust.includes(".active_style("));
    assert.ok(rust.includes("draki_web_core::web_anchor("));
    assert.ok(rust.includes('.attr("target", "_blank")'));
    assert.ok(rust.includes('.attr("rel", "noopener noreferrer")'));
    assert.ok(rust.includes("draki_web_core::web_canvas(Some(640u32), Some(360u32))"));
    assert.ok(rust.includes(".on_pointer_down("));
    assert.ok(rust.includes(".on_pointer_move(move |__ev: draki_web_core::WebPointerEvent|"));
    assert.ok(rust.includes(".on_pointer_up("));
    assert.ok(rust.includes('draki_web_core::web_portal("#modal-root"'));

    // Also verify focus_style emission when focused state exists on IR node
    const focusRust = emitWebNode(
      {
        tag: "Button",
        props: {
          id: { kind: "string", value: "focus-btn" },
          test_id: { kind: "string", value: "focus-tid" },
          "aria-pressed": { kind: "boolean", value: true },
        },
        states: {
          hovered: { bg: { kind: "color", r: 37, g: 99, b: 235 } },
          pressed: { bg: { kind: "color", r: 29, g: 78, b: 216 } },
          focused: { border_color: { kind: "color", r: 59, g: 130, b: 246 } },
        } as never,
        children: [{ kind: "text", value: "Focus Me" }],
      },
      { mode: { kind: "routed_page", pages: [] } },
    );
    assertValidRustSyntax(`fn _check() { let _ = ${focusRust}; }`);
    assert.ok(focusRust.includes(".focus_style("));
    assert.ok(focusRust.includes('.aria("aria-pressed", "true")'));
    assert.ok(focusRust.includes('.test_id("focus-tid")'));

    // Validation errors
    assert.throws(
      () => validateAndLowerNode(<WebHtml tag="123bad" />),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "WebHtml",
    );
    assert.throws(
      () => validateAndLowerNode(<WebAnchor href="" />),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "WebAnchor",
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          <WebCanvas width={100} height={100}>
            <Text>Invalid</Text>
          </WebCanvas>,
        ),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "WebCanvas",
    );
    assert.throws(
      () =>
        emitWebNode(
          { tag: "UnknownWebWidget", props: {}, children: [] },
          { mode: { kind: "routed_page", pages: [] } },
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "UnknownWebWidget" &&
        /not supported by @draki\/web-core/i.test(err.message),
    );
  });

  test("emits <Motion> (tween + spring + keyframes) and <Chart> targeting draki_motion and draki_chart", () => {
    const state = createStateProxy<{ open: boolean; metrics: number[] }>();
    const raw = (
      <Column class="gap-4">
        <Motion
          when={state.open}
          initial={{ opacity: 0, y: 12, scale: 0.96 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          whileHover={{ scale: 1.02 }}
          whileTap={{ scale: 0.98 }}
          transition={{ type: "spring", stiffness: 320, damping: 28, mass: 1 }}
          {...({ exit: { opacity: 0, y: -8 }, unmountOnExit: true } as Record<string, unknown>)}
        >
          <Text>Spring Card</Text>
        </Motion>
        <Motion
          initial={{ opacity: 0 }}
          animate={{ opacity: [0, 0.7, 1], y: [8, -2, 0] }}
          transition={{ duration: 0.3, ease: "easeOut" }}
        >
          <Text>Keyframe Card</Text>
        </Motion>
        <Chart
          chartType="bar"
          labels={["Jan", "Feb", "Mar"]}
          series={[
            { label: "Revenue", values: [120, 180, 240] },
            { label: "Live", values: state.metrics, yAxis: "right" },
          ]}
          yAxis={{ title: "USD", format: { notation: "compact", prefix: "$" } }}
          yAxisRight={{ title: "Units" }}
          referenceLines={[{ value: 150, label: "Target", color: "#22c55e" }]}
          referenceBands={[{ from: 100, to: 200, label: "Band", color: "#3b82f6" }]}
          grid
          axes
          legend
          style={{ width: 520, height: 260 }}
        />
      </Column>
    );

    const ir = validateAndLowerNode(raw);
    const rust = emitWebNode(ir, {
      mode: { kind: "routed_page", pages: [{ segments: [], variantName: "Home" }] },
      idCounter: new ViewIdCounter(),
    });
    assertValidRustSyntax(`fn _check() { let _ = ${rust}; }`);

    const motionCurves = new Map<string, string>();
    const motionTracks = new Map<string, string>();
    const pooled = emitWebNode(ir, {
      mode: { kind: "routed_page", pages: [{ segments: [], variantName: "Home" }] },
      motionCurves,
      motionTracks,
      idCounter: new ViewIdCounter(),
    });
    assertValidRustSyntax(`fn _check() { let _ = ${pooled}; }`);
    assert.ok(pooled.includes("draki_web_core::motion("));
    assert.ok(pooled.includes("draki_web_core::WebMotionSpec::new("));
    assert.ok(pooled.includes("draki_web_core::draki_motion::TransitionDriver::Spring("));
    assert.ok(pooled.includes("draki_web_core::draki_motion::TransitionDriver::Tween"));
    assert.ok(pooled.includes("unmount_on_exit: true"));
    assert.equal(motionCurves.size, 1);
    assert.equal(motionTracks.size, 1);
    assert.ok(pooled.includes("draki_web_core::chart("));
    assert.ok(pooled.includes("draki_web_core::draki_chart::ChartSpec"));
    assert.ok(pooled.includes("draki_web_core::draki_chart::ChartKind::Bar"));
    assert.ok(pooled.includes("draki_web_core::draki_chart::ReferenceLine"));
    assert.ok(pooled.includes("draki_web_core::draki_chart::ReferenceBand"));
    assert.ok(pooled.includes("520.0_f32, 260.0_f32"));

    // Also compile & execute a spring + keyframe Motion + full Chart app in Rust
    const runnable = runWithEvalContext({}, (ctx) => {
      const [open, setOpen] = useUiState(true, "open");
      const root = validateAndLowerNode(
        <Column class="gap-3">
          <Button onClick={setOpen.toggle}>Toggle Motion</Button>
          <Motion
            when={open}
            initial={{ opacity: 0, y: 12 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ type: "spring", stiffness: 320, damping: 28, mass: 1 }}
            {...({ exit: { opacity: 0, y: -8 }, unmountOnExit: true } as Record<string, unknown>)}
          >
            <Text>Spring Visible</Text>
          </Motion>
          <Motion
            initial={{ opacity: 0 }}
            animate={{ opacity: [0, 0.5, 1] }}
            transition={{ duration: 0.2, ease: "easeOut" }}
          >
            <Text>Keyframe Visible</Text>
          </Motion>
          <Chart
            chartType="bar"
            labels={["Q1", "Q2"]}
            series={[{ label: "Sales", values: [50, 90] }]}
            referenceLines={[{ value: 70, label: "Goal", color: "#22c55e" }]}
            referenceBands={[{ from: 40, to: 80, label: "Zone", color: "#3b82f6" }]}
            grid
            axes
            legend
            style={{ width: 420, height: 220 }}
          />
        </Column>,
      );
      return { root, decls: ctx.localStates.decls };
    });

    const generated = generateWebAppRs(
      {
        appDir: "/tmp/motion-chart/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/motion-chart/app/page.tsx",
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
              local_states: runnable.decls,
              root: runnable.root,
            },
          },
        ],
      },
      "/tmp/motion-chart/src/generated",
    );

    assertValidRustSyntax(generated);
    assert.ok(generated.includes("const MOTION_CURVE_0: [f32; 65]"));
    assert.ok(generated.includes("const MOTION_TRACK_0: [draki_web_core::draki_motion::MotionPose; 65]"));

    runIsolatedCargoProbe({
      probeName: "motion-chart",
      generatedRs: generated,
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use crate::generated::{App, AppMessage, page_home};",
        "",
        "    #[test]",
        "    fn motion_and_chart_compile_and_animate_cleanly() {",
        "        let mut driver = App::into_driver().unwrap();",
        '        assert!(driver.text_content().contains("Spring Visible"));',
        '        assert!(driver.text_content().contains("Keyframe Visible"));',
        '        assert!(driver.html().contains("data-draki-chart=\\"true\\""));',
        "        for _ in 0..30 { driver.tick(1.0 / 60.0); }",
        "        driver.dispatch(AppMessage::PageHome(page_home::Message::ToggleOpen));",
        "        for _ in 0..120 { driver.tick(1.0 / 60.0); }",
        '        assert!(!driver.text_content().contains("Spring Visible"), "unmountOnExit should unmount after exit settles");',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("resolves external CompilerPlugin for 'web' engine with exact Fn(Event) -> M callbacks", () => {
    const CustomDndBox = definePrimitive<{
      id: string;
      onDragStart?: unknown;
      onDragCancel?: unknown;
      children?: unknown;
    }>({
      tag: "CustomDndBox",
      allowedProps: new Set(["id", "on_drag_start", "on_drag_cancel"]),
      lowerProps(rawProps, props, ctx) {
        const consumed = new Set<string>();
        if (rawProps.id !== undefined) {
          props.id = ctx.lowerValue("id", rawProps.id);
          consumed.add("id");
        }
        if (rawProps.onDragStart !== undefined) {
          props.on_drag_start = ctx.lowerEventHandler("onDragStart", rawProps.onDragStart);
          consumed.add("onDragStart");
        }
        if (rawProps.onDragCancel !== undefined) {
          props.on_drag_cancel = ctx.lowerEventHandler("onDragCancel", rawProps.onDragCancel);
          consumed.add("onDragCancel");
        }
        return consumed;
      },
    });

    const mockDndPlugin: CompilerPlugin = {
      name: "@mock/web-dnd",
      emitters: {
        web(node, helpers) {
          if (node.tag !== "CustomDndBox") return undefined;
          assert.equal(helpers.engine, "web");
          const id = helpers.emitOwnedStringExpr(node.props.id, `"default"`);
          const child = helpers.emitSingleChild(node.children, "CustomDndBox");
          let expr = `draki_plugin_dnd::web::DndContext::new(${id}, ${child})`;
          if (node.props.on_drag_start) {
            expr += `.on_drag_start(${helpers.emitEventCallback({
              val: node.props.on_drag_start,
              tag: node.tag,
              propName: "onDragStart",
              eventParam: "__dnd_ev",
              eventType: "draki_plugin_dnd::DragStartEvent",
              payloadExpr: "__dnd_ev.active_id.clone()",
            })})`;
          }
          if (node.props.on_drag_cancel) {
            expr += `.on_drag_cancel(${helpers.emitEventCallback({
              val: node.props.on_drag_cancel,
              tag: node.tag,
              propName: "onDragCancel",
              eventParam: "__dnd_ev",
              eventType: "draki_plugin_dnd::DragCancelEvent",
              payloadExpr: "__dnd_ev",
            })})`;
          }
          return `${expr}.into_web_node()`;
        },
      },
    };

    const evaluated = runWithEvalContext({}, (ctx) => {
      const [activeId, setActiveId] = useUiState("", "activeId");
      const [cancels, setCancels] = useUiState(0, "cancels");
      const root = validateAndLowerNode(
        <CustomDndBox
          id="board"
          onDragStart={setActiveId}
          onDragCancel={batch(setActiveId.clear, setCancels.inc(1))}
        >
          <Text>
            Dragging: {activeId} ({cancels})
          </Text>
        </CustomDndBox>,
      );
      return { root, decls: ctx.localStates.decls };
    });

    const generated = withCompilerPlugins([mockDndPlugin], () =>
      generateWebAppRs(
        {
          appDir: "/tmp/dnd-web/app",
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              segments: [],
              tsxPath: "/tmp/dnd-web/app/page.tsx",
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
                local_states: evaluated.decls,
                root: evaluated.root,
              },
            },
          ],
        },
        "/tmp/dnd-web/src/generated",
      ),
    );

    assertValidRustSyntax(generated);
    assert.ok(generated.includes('draki_plugin_dnd::web::DndContext::new("board".to_string()'));
    assert.ok(
      generated.includes(
        "move |__dnd_ev: draki_plugin_dnd::DragStartEvent| AppMessage::PageHome(page_home::Message::SetActiveId(__dnd_ev.active_id.clone()))",
      ),
    );
    assert.ok(
      generated.includes(
        "move |_: draki_plugin_dnd::DragCancelEvent| __draki_msg.clone()",
      ),
    );
    assert.ok(generated.includes(".into_web_node()"));
  });

  test("emits AND compiles contract + combined state + App Router (dynamic, catch-all, groups, layouts, slots, boundaries, guards) on WebTestDriver", async () => {
    const projectDir = "/tmp/draki-web-contract-probe";
    const contract: RustContractSpec = {
      rsPath: `${projectDir}/app/items/[id]/page.rs`,
      genTsPath: `${projectDir}/app/items/[id]/.draki/page.gen.ts`,
      structName: "ItemModel",
      messageName: "Message",
      hasNewConstructor: true,
      enums: [
        {
          name: "FilterKind",
          variants: [
            { name: "All", value: "all" },
            { name: "Open", value: "open" },
          ],
        },
      ],
      fields: [
        { name: "title", rustType: "String", tsType: "string", autoSet: true, autoToggle: false },
        { name: "archived", rustType: "bool", tsType: "boolean", autoSet: false, autoToggle: true },
        { name: "filter", rustType: "FilterKind", tsType: "string", autoSet: true, autoToggle: false },
      ],
      methods: [
        { name: "summary", kind: "getter", params: [], returnTsType: "string", onMount: false },
        { name: "reload", kind: "action", params: [], onMount: true },
        {
          name: "fetch_remote",
          kind: "async_action",
          params: [],
          thenMethod: "on_remote_loaded",
          thenPayloadRustType: "String",
          onMount: false,
        },
        {
          name: "on_remote_loaded",
          kind: "action",
          params: [{ name: "payload", rustType: "String", tsType: "string" }],
          onMount: false,
        },
      ],
    };

    const itemPageIr = runWithEvalContext({}, (ctx) => {
      const params = useParams<{ id: string }>();
      const search = useSearchParams();
      const pathname = usePathname();
      const route = useRoute();
      const model = createContractModelProxy<any>({
        fields: { title: "str", archived: "bool", filter: "str" },
        getters: { summary: { kind: "str" } },
      });
      const toggleArchived = createContractAction("ToggleArchived");
      const setFilter = createContractAction<[string]>("SetFilter", { enumType: "FilterKind" });
      const fetchRemote = createContractAction("FetchRemote");
      const [picked, setPicked] = useUiState("", "picked");
      const [showHelp, setShowHelp] = useUiState(false, "showHelp");

      const root = validateAndLowerNode(
        <WebHtml tag="section" id="item-page" testId="item-section" class="w-full p-4">
          <Column class="gap-2">
            <Text>
              Item #{params.id} ({search.get("tab")}) @ {pathname}: {model.summary()} /{" "}
              {model.summary()}
            </Text>
            <WebHtml tag="div" testId="toggle-wrap">
              <Button onClick={batch(toggleArchived, setShowHelp.toggle)}>Toggle</Button>
            </WebHtml>
            <Button onClick={setFilter("open")}>Open Only</Button>
            <Button onClick={fetchRemote}>Fetch</Button>
            <Button onClick={dialog.openFile(setPicked)}>Pick</Button>
            <Button onClick={notify("Saved", params.id)}>Notify</Button>
            <Button onClick={pluginEffect("custom", "ping", ["ok"])}>Ping</Button>
            <Button onClick={route.setLoading(true)}>Start Loading</Button>
            <Button onClick={route.setError("Boom")}>Trigger Error</Button>
            <Show when={showHelp}>
              <Text>Picked: {picked}</Text>
            </Show>
          </Column>
        </WebHtml>,
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/items/[id]/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const docsCatchAllIr = runWithEvalContext({ allowedParams: ["slug"] }, () => {
      const params = useParams<{ slug: string }>();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/(marketing)/docs/[...slug]/page.tsx",
        local_states: [],
        root: validateAndLowerNode(
          <WebHtml tag="article" testId="docs-article">
            <Text>Docs Slug: {params.slug}</Text>
          </WebHtml>,
        ),
      };
    });

    const loginIr = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/login/page.tsx",
      local_states: [],
      root: validateAndLowerNode(<Text>Login Required</Text>),
    }));

    const adminIr = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/admin/page.tsx",
      local_states: [],
      root: validateAndLowerNode(<Text>Admin Console</Text>),
    }));

    const loadingIr = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/loading.tsx",
      local_states: [],
      root: validateAndLowerNode(<Text>Loading Route...</Text>),
    }));

    const errorIr = runWithEvalContext({}, () => {
      const route = useRoute();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/error.tsx",
        local_states: [],
        root: validateAndLowerNode(
          <Column>
            <Text>Route Error: {route.errorMessage}</Text>
            <Button onClick={route.clearError}>Clear Error</Button>
          </Column>,
        ),
      };
    });

    const notFoundIr = runWithEvalContext({}, () => {
      const pathname = usePathname();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/not-found.tsx",
        local_states: [],
        root: validateAndLowerNode(<Text>Custom 404 for {pathname}</Text>),
      };
    });

    const sidebarDefaultIr = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/@sidebar/default.tsx",
      local_states: [],
      root: validateAndLowerNode(<Text>Default Sidebar</Text>),
    }));

    const homeIr = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: [],
      root: validateAndLowerNode(
        <Column>
          <Link href="/items/42?tab=info">Go to item 42</Link>
          <Link href="/docs/guides/wasm">Go to docs</Link>
          <Link back>Back</Link>
          <Link forward>Forward</Link>
        </Column>,
      ),
    }));

    const rootLayoutIr = {
      version: 1 as const,
      kind: "layout" as const,
      source: "app/layout.tsx",
      local_states: [],
      root: {
        tag: "Row",
        props: {},
        children: [
          {
            kind: "node" as const,
            node: {
              tag: "Slot",
              props: { name: { kind: "string" as const, value: "sidebar" } },
              children: [],
            },
          },
          {
            kind: "node" as const,
            node: {
              tag: "Slot",
              props: { name: { kind: "string" as const, value: "children" } },
              children: [],
            },
          },
        ],
      },
    };

    const tree: AppIrTree = {
      appDir: `${projectDir}/app`,
      layouts: [
        {
          segments: [],
          fsSegments: [],
          tsxPath: `${projectDir}/app/layout.tsx`,
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["sidebar"],
          parallelSlotIndices: [0],
          ir: rootLayoutIr,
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
            tsxPath: `${projectDir}/app/@sidebar/default.tsx`,
            moduleName: "slot_root_sidebar_default",
            appMsgVariant: "SlotRootSidebarDefault",
            viewFnName: "view_slot_root_sidebar_default",
            ir: sidebarDefaultIr,
          },
        },
      ],
      loadingEntries: [
        {
          kind: "loading",
          segments: [],
          fsSegments: [],
          tsxPath: `${projectDir}/app/loading.tsx`,
          moduleName: "loading_root",
          fieldName: "loading_root",
          appMsgVariant: "LoadingRoot",
          viewFnName: "view_loading_root",
          params: [],
          layoutIndices: [0],
          ir: loadingIr,
        },
      ],
      errorEntries: [
        {
          kind: "error",
          segments: [],
          fsSegments: [],
          tsxPath: `${projectDir}/app/error.tsx`,
          moduleName: "error_root",
          fieldName: "error_root",
          appMsgVariant: "ErrorRoot",
          viewFnName: "view_error_root",
          params: [],
          layoutIndices: [0],
          ir: errorIr,
        },
      ],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [],
          fsSegments: [],
          tsxPath: `${projectDir}/app/not-found.tsx`,
          moduleName: "not_found_root",
          fieldName: "not_found_root",
          appMsgVariant: "NotFoundRoot",
          viewFnName: "view_not_found_root",
          params: [],
          layoutIndices: [0],
          ir: notFoundIr,
        },
      ],
      pages: [
        {
          segments: [],
          fsSegments: [],
          tsxPath: `${projectDir}/app/page.tsx`,
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [0],
          ir: homeIr,
        },
        {
          segments: [
            { kind: "static", name: "items" },
            { kind: "dynamic", name: "id" },
          ],
          fsSegments: [
            { kind: "static", name: "items" },
            { kind: "dynamic", name: "id" },
          ],
          tsxPath: `${projectDir}/app/items/[id]/page.tsx`,
          rsPath: contract.rsPath,
          contract,
          variantName: "ItemsId",
          moduleName: "page_items_id",
          appMsgVariant: "PageItemsId",
          viewFnName: "view_page_items_id",
          params: ["id"],
          layoutIndices: [0],
          ir: itemPageIr,
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "catch_all", name: "slug" },
          ],
          fsSegments: [
            { kind: "group", name: "marketing" },
            { kind: "static", name: "docs" },
            { kind: "catch_all", name: "slug" },
          ],
          tsxPath: `${projectDir}/app/(marketing)/docs/[...slug]/page.tsx`,
          variantName: "DocsSlug",
          moduleName: "page_docs_slug",
          appMsgVariant: "PageDocsSlug",
          viewFnName: "view_page_docs_slug",
          params: ["slug"],
          layoutIndices: [0],
          ir: docsCatchAllIr,
        },
        {
          segments: [{ kind: "static", name: "login" }],
          fsSegments: [{ kind: "static", name: "login" }],
          tsxPath: `${projectDir}/app/login/page.tsx`,
          variantName: "Login",
          moduleName: "page_login",
          appMsgVariant: "PageLogin",
          viewFnName: "view_page_login",
          params: [],
          layoutIndices: [0],
          ir: loginIr,
        },
        {
          segments: [{ kind: "static", name: "admin" }],
          fsSegments: [{ kind: "static", name: "admin" }],
          tsxPath: `${projectDir}/app/admin/page.tsx`,
          variantName: "Admin",
          moduleName: "page_admin",
          appMsgVariant: "PageAdmin",
          viewFnName: "view_page_admin",
          params: [],
          layoutIndices: [0],
          ir: adminIr,
        },
      ],
    };

    const target = web({ outDir: "./src/generated", format: true });
    assert.equal(target.name, "web");
    assert.equal(webTarget, web);

    const files = await target.emitAppRouter(tree, { projectDir });
    assert.equal(files.length, 1);
    const code = String(files[0]!.content);
    assertValidRustSyntax(code);

    const hoistMatch = code.match(/let (__draki_c\d+) = state\.data\.summary\(\);/);
    assert.ok(hoistMatch, "expected CSE hoisting for repeated state.data.summary() call");
    assert.match(code, /PluginEvent::new\(\s*"dialog",\s*"pick_file"/);
    assert.match(code, /PluginEvent::new\(\s*"notification",\s*"send"/);
    assert.ok(code.includes("pub struct BoundaryStates"));
    assert.ok(code.includes("pub enum RootSidebarSlotState"));
    assert.ok(code.includes("draki_web_core::WebEffect::Spawn("));

    runIsolatedCargoProbe({
      probeName: "contract-router",
      generatedRs: code,
      extraFiles: {
        "app/items/[id]/page.rs": [
          "#[derive(Debug, Clone, PartialEq, Eq, Default)]",
          "pub enum FilterKind { #[default] All, Open }",
          "",
          "#[derive(Debug, Default)]",
          "pub struct ItemModel {",
          "    pub id: String,",
          "    pub title: String,",
          "    pub archived: bool,",
          "    pub filter: FilterKind,",
          "    pub reload_count: usize,",
          "}",
          "",
          "impl ItemModel {",
          "    pub fn new(id: String) -> Self {",
          "        Self { id: id.clone(), title: format!(\"Item-{id}\"), ..Self::default() }",
          "    }",
          "    pub fn summary(&self) -> String {",
          "        format!(\"{}:{}:{}\", self.title, self.archived, self.reload_count)",
          "    }",
          "    pub fn reload(&mut self) { self.reload_count += 1; }",
          "    pub fn fetch_remote(&self) -> impl std::future::Future<Output = String> + Send + 'static {",
          '        async { "remote-ok".to_string() }',
          "    }",
          "    pub fn on_remote_loaded(&mut self, payload: String) { self.title = payload; }",
          "}",
        ].join("\n"),
      },
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use crate::generated::{",
        "        App, AppCommand, AppMessage, GuardDecision, Location, PluginEvent, RouteGuard,",
        "        RouterMessage, page_items_id_combined, page_items_id_msg,",
        "    };",
        "",
        "    struct AdminRedirectGuard;",
        "    impl RouteGuard for AdminRedirectGuard {",
        "        fn before_navigate(&self, _from: &Location, to: &Location) -> GuardDecision {",
        '            if to.pathname() == "/admin" {',
        '                GuardDecision::Redirect(Location::parse("/login"))',
        "            } else {",
        "                GuardDecision::Allow",
        "            }",
        "        }",
        "    }",
        "",
        "    #[test]",
        "    fn contract_router_boundaries_guards_async_and_plugins_execute() {",
        "        let mut driver = App::builder()",
        "            .guard(AdminRedirectGuard)",
        "            .into_driver()",
        "            .unwrap();",
        "",
        '        assert!(driver.text_content().contains("Default Sidebar"));',
        "",
        "        // Route guard redirects /admin -> /login",
        '        driver.navigate("/admin");',
        '        assert_eq!(driver.app().state.router.pathname(), "/login");',
        '        assert!(driver.text_content().contains("Login Required"));',
        "",
        "        // Catch-all route inside route group (marketing)/docs/[...slug]",
        '        driver.navigate("/docs/guides/wasm");',
        '        assert!(driver.find_by_test_id("docs-article").is_some());',
        '        assert!(driver.text_content().contains("Docs Slug: guides/wasm"));',
        "",
        "        // Custom not-found boundary",
        '        driver.navigate("/missing/page");',
        '        assert!(driver.text_content().contains("Custom 404 for /missing/page"));',
        "",
        "        // Dynamic [id] route with #[draki_model]::new(id) + on_mount reload() + CSE summary",
        '        driver.navigate("/items/42?tab=info");',
        '        assert!(driver.find_by_test_id("item-section").is_some());',
        "        let txt = driver.text_content();",
        '        assert!(txt.contains("Item #42 (info) @ /items/42: Item-42:false:1 / Item-42:false:1"), "txt={txt}");',
        "",
        "        // Loading and Error boundaries",
        "        driver.dispatch(AppMessage::Router(RouterMessage::SetLoading(true)));",
        '        assert!(driver.text_content().contains("Loading Route..."));',
        "        driver.dispatch(AppMessage::Router(RouterMessage::SetLoading(false)));",
        '        driver.dispatch(AppMessage::Router(RouterMessage::SetError(Some("Boom".to_string()))));',
        '        assert!(driver.text_content().contains("Route Error: Boom"));',
        "        driver.dispatch(AppMessage::Router(RouterMessage::ClearError));",
        '        assert!(driver.text_content().contains("Item-42:false:1"));',
        "",
        "        // Async Spawn action updates model deterministically via reactive channel wait",
        "        driver.dispatch(AppMessage::PageItemsId(",
        "            page_items_id_combined::Message::Data(page_items_id_msg::Message::FetchRemote),",
        "        ));",
        "        assert!(driver.wait_for_async(std::time::Duration::from_secs(2)));",
        '        assert!(driver.text_content().contains("remote-ok:false:1"));',
        "",
        "        // Plugin effect with on_result receives reply via AppHandle",
        "        driver.dispatch(AppMessage::PageItemsId(",
        "            page_items_id_combined::Message::Ui(crate::generated::page_items_id_ui::UiMessage::PluginDialogPickFile),",
        "        ));",
        "        let handle = driver.handle().unwrap();",
        '        handle.send(AppCommand::Plugin(PluginEvent::new("dialog", "result", "/tmp/report.md"))).unwrap();',
        "        driver.pump();",
        "        // Execute combined batch(toggleArchived, showHelp.toggle) verifying both contract & UI state mutate",
        "        driver.dispatch(AppMessage::PageItemsId(",
        "            page_items_id_combined::Message::Batch(vec![",
        "                page_items_id_combined::Message::Data(page_items_id_msg::Message::ToggleArchived),",
        "                page_items_id_combined::Message::Ui(crate::generated::page_items_id_ui::UiMessage::ToggleShowHelp),",
        "            ]),",
        "        ));",
        '        assert!(driver.text_content().contains("remote-ok:true:1"));',
        '        assert!(driver.text_content().contains("Picked: /tmp/report.md"));',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("generated full-featured Web application compiles cleanly and executes end-to-end on WebTestDriver", () => {
    const homeEval = runWithEvalContext({}, (ctx) => {
      const [count, setCount] = useUiState(0, "count");
      const [query, setQuery] = useUiState("", "query");
      const [items, setItems] = useUiState(["alpha.md", "beta.md"], "items");
      const [showModal, setShowModal] = useUiState(false, "showModal");
      const [copied, setCopied] = useUiState("", "copied");
      const [lastPoint, setLastPoint] = useUiState("", "lastPoint");
      const [checked, setChecked] = useUiState(false, "checked");
      const [enabled, setEnabled] = useUiState(true, "enabled");
      const [level, setLevel] = useUiState(40, "level");
      const [mode, setMode] = useUiState("Paper", "mode");
      const [tableRows] = useUiState(["RowAlpha", "RowBeta"], "tableRows");
      const editor = useTextEditor("draft", "editor");
      const preview = useMarkdown("# Web Preview", "preview");
      const theme = useTheme();
      const route = useRoute();
      useWindowTitle("Draki Web — ", count);

      const filtered = items.filter((item) => item.containsCi(query));

      const raw = (
        <Stack class="w-full h-full">
          <WebHtml
            tag="main"
            id="workspace"
            testId="workspace-root"
            role="main"
            ariaLabel="Draki Web Demo"
            class="w-full h-full p-4 bg-white dark:bg-zinc-950"
          >
            <Column class="w-full gap-3">
              <Row class="w-full items-center gap-2">
                <Text class="font-bold text-zinc-900 dark:text-zinc-50">
                  Notes ({filtered.len()}) Count={count}
                </Text>
                <Spacer />
                <WebHtml tag="span" testId="add-btn-wrap">
                  <Button
                    onClick={batch(setCount.inc(1), setItems.push(query), setQuery.clear)}
                    class="px-3 py-1 rounded-md bg-blue-600 hover:bg-blue-500 active:bg-blue-700 text-white"
                  >
                    Add
                  </Button>
                </WebHtml>
                <Button
                  onClick={theme.toggle}
                  data-dark={theme.isDark}
                  class="bg-zinc-200 dark:bg-zinc-800 data-[dark]:text-white"
                >
                  {theme.current}
                </Button>
                <Button onClick={clipboard.write("hello-web")}>Copy</Button>
                <Button onClick={clipboard.read(setCopied)}>Paste</Button>
                <Button onClick={setShowModal(true)}>Modal</Button>
                <WebAnchor
                  href="https://draki.dev"
                  target="_blank"
                  rel="noopener"
                  testId="brand-link"
                >
                  Draki Docs
                </WebAnchor>
              </Row>

              <Input id="search-input" value={query} onChange={setQuery} placeholder="Search..." />
              <Divider />

              <Checkbox label="Confirm" checked={checked} onToggle={setChecked} />
              <Switch label="Autosave" checked={enabled} onToggle={setEnabled} />
              <Slider min={0} max={100} step={10} value={level} onChange={setLevel} />
              <Progress min={0} max={100} value={level} />
              <Select options={["Paper", "Obsidian"]} value={mode} onChange={setMode} />
              <Radio label="Obsidian" value="Obsidian" selected={mode} onSelect={setMode} />

              <WebCanvas
                width={320}
                height={180}
                id="draw-stage"
                testId="draw-stage"
                onPointerDown={setLastPoint}
              />
              <Text>
                Point: {lastPoint} | Copied: {copied} | Route: {route.pathname}
              </Text>

              <Tooltip content="Hover tip">
                <MouseArea onClick={setEnabled.toggle}>
                  <Text>Interactive Area</Text>
                </MouseArea>
              </Tooltip>

              <Svg content='<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>' />

              <Chart
                chartType="line"
                labels={["Mon", "Tue", "Wed"]}
                series={[{ label: "Visits", values: [12, 34, 28] }]}
                style={{ width: 400, height: 200 }}
              />

              <Table
                rows={tableRows}
                columns={[{ header: "Item", render: (r) => <Text>{r}</Text> }]}
              />

              <Grid columns={2}>
                <TextEditor content={editor} syncPreview={preview} />
                <Markdown items={preview} />
              </Grid>

              <PaneGrid
                axis="vertical"
                panes={[
                  { title: "Left", content: <Text>Pane L</Text> },
                  { title: "Right", content: <Text>Pane R</Text> },
                ]}
              />

              <QrCode value="https://draki.dev" />

              <RichText>
                Status: <Span class="font-bold text-emerald-500">Live</Span>
              </RichText>

              <Motion
                initial={{ opacity: 0, y: 10 }}
                animate={{ opacity: 1, y: 0 }}
                transition={{ duration: 0.25, ease: "easeOut" }}
              >
                <ScrollArea id="notes-scroll" class="w-full">
                  <Show
                    when={filtered.len().gt(0)}
                    fallback={<Text>No matching notes</Text>}
                  >
                    <For each={filtered}>
                      {(item, idx) => (
                        <Row class="w-full gap-2">
                          <Text>
                            {idx}: {item}
                          </Text>
                          <Button onClick={setItems.removeAt(idx)}>Del</Button>
                        </Row>
                      )}
                    </For>
                  </Show>
                </ScrollArea>
              </Motion>

              <WebPortal target="#toast-root" testId="toast-portal">
                <Text>Portal Ready</Text>
              </WebPortal>
            </Column>
          </WebHtml>

          <Modal open={showModal} onClose={setShowModal(false)}>
            <Column class="gap-2">
              <Text class="font-bold">Confirm Action</Text>
              <Button onClick={setShowModal(false)}>Dismiss</Button>
            </Column>
          </Modal>
        </Stack>
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        window_title: ctx.localStates.windowTitle,
        root: validateAndLowerNode(raw),
      };
    });

    const tree: AppIrTree = {
      appDir: "/tmp/draki-web-e2e/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/draki-web-e2e/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: homeEval,
        },
      ],
    };

    const generatedRs = generateWebAppRs(tree, "/tmp/draki-web-e2e/src/generated", {
      defaultTheme: "dark",
    });
    assertValidRustSyntax(generatedRs);
    assert.ok(/let __draki_c\d+ = draki_ops::filter\(/.test(generatedRs));

    runIsolatedCargoProbe({
      probeName: "full-e2e",
      generatedRs,
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use draki_web_core::WebPointerEvent;",
        "    use crate::generated::{App, AppMessage, ThemeMessage, ThemeMode, page_home};",
        "",
        "    #[test]",
        "    fn generated_web_app_runs_end_to_end_on_test_driver() {",
        "        let mut driver = App::into_driver().unwrap();",
        '        assert_eq!(driver.title(), "Draki Web — 0");',
        '        assert!(driver.find_by_id("workspace").is_some());',
        '        assert!(driver.find_by_test_id("workspace-root").is_some());',
        '        assert_eq!(driver.find_by_role("main").len(), 1);',
        '        assert!(driver.html().contains("data-draki-chart=\\"true\\""));',
        '        assert!(driver.html().contains("<svg"));',
        '        assert!(driver.html().contains("data-draki-portal=\\"#toast-root\\""));',
        '        assert!(driver.scoped_css().contains(":hover"));',
        '        assert!(driver.scoped_css().contains(":active"));',
        '        assert!(driver.document_html().contains("<!doctype html>"));',
        "",
        "        // Advance <Motion> animation cleanly",
        "        driver.tick(0.3);",
        "",
        "        // Type into #search-input -> live CSE filter updates to fallback",
        '        assert!(driver.input("search-input", "gamma.md"));',
        '        assert!(driver.text_content().contains("No matching notes"));',
        "",
        "        // Dispatch batch(inc count, push query, clear query)",
        "        driver.dispatch(AppMessage::PageHome(page_home::Message::BatchCount));",
        '        assert_eq!(driver.title(), "Draki Web — 1");',
        '        assert!(driver.text_content().contains("Notes (3) Count=1"));',
        '        assert!(driver.text_content().contains("gamma.md"));',
        "",
        "        // Pointer down on <WebCanvas id=\"draw-stage\"> updates coordinates",
        '        assert!(driver.pointer_down("draw-stage", WebPointerEvent { x: 42.5, y: 19.0, button: 0 }));',
        '        assert!(driver.text_content().contains("Point: 42.5,19.0"));',
        "",
        "        // Clipboard write + read round-trip",
        "        driver.dispatch(AppMessage::PageHome(page_home::Message::ClipboardWrite));",
        "        driver.dispatch(AppMessage::PageHome(page_home::Message::ClipboardReadCopied));",
        '        assert!(driver.text_content().contains("Copied: hello-web"));',
        "",
        "        // Theme toggle switches dark -> light",
        "        driver.dispatch(AppMessage::Theme(ThemeMessage::Toggle));",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Light);",
        "",
        "        // Reactive <Table> rows render",
        '        assert!(driver.text_content().contains("RowAlpha"));',
        '        assert!(driver.text_content().contains("RowBeta"));',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("honors web() target options and rejects invalid router/contract inputs", async () => {
    const simplePage = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: [],
      root: validateAndLowerNode(<Text>Hello Web</Text>),
    }));

    const baseTree: AppIrTree = {
      appDir: "/tmp/opts/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/opts/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: simplePage,
        },
      ],
    };

    const customFiles = await web({
      outDir: "./custom",
      fileName: "web_app.rs",
      format: false,
      defaultTheme: "light",
      mountSelector: "#root",
      useHashRouting: true,
      syncBrowserHistory: false,
      syncSystemTheme: false,
      window: { title: "Custom Web" },
    }).emitAppRouter(baseTree, { projectDir: "/tmp/opts" });

    assert.equal(customFiles.length, 1);
    assert.ok(customFiles[0]!.path.endsWith("/custom/web_app.rs"));
    const rs = String(customFiles[0]!.content);
    assertValidRustSyntax(rs);
    assert.ok(rs.includes("ThemeMode::Light"));
    assert.ok(rs.includes('mount_selector: "#root".to_string()'));
    assert.ok(rs.includes("use_hash_routing: true"));
    assert.ok(rs.includes("sync_browser_history: false"));
    assert.ok(rs.includes("sync_system_theme: false"));
    assert.ok(rs.includes('"Custom Web"'));

    assert.throws(
      () => generateWebAppRs({ ...baseTree, pages: [] }, "/tmp/opts/src/generated"),
      (err: unknown) => err instanceof StaticEvalError && /no pages/i.test(err.message),
    );

    assert.throws(
      () =>
        generateWebAppRs(
          {
            ...baseTree,
            pages: [{ ...baseTree.pages[0]!, rsPath: "/tmp/opts/app/page.rs" }],
          },
          "/tmp/opts/src/generated",
        ),
      (err: unknown) => err instanceof StaticEvalError && /#\[draki_model\]/.test(err.message),
    );

    const badLinkNode = validateAndLowerNode(<Link href="/missing">Broken</Link>);
    assert.throws(
      () =>
        emitWebNode(badLinkNode, {
          mode: { kind: "routed_page", pages: [{ segments: [], variantName: "Home" }] },
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "Link" &&
        /does not match any route/i.test(err.message),
    );

    assert.throws(
      () =>
        emitWebNode(
          { tag: "Slot", props: { name: { kind: "string", value: "children" } }, children: [] },
          { mode: { kind: "routed_page", pages: [] } },
        ),
      (err: unknown) => err instanceof StaticEvalError && /layout\.tsx/.test(err.message),
    );
  });

  test("rejects static XSS vectors in WebAnchor href, WebHtml tags, srcdoc, and on* attrs", () => {
    const unsafeHrefs: Array<{ href: string; reasonRe: RegExp }> = [
      { href: "javascript:alert(1)", reasonRe: /disallowed URL scheme "javascript:"/i },
      { href: "  JaVaScRiPt:alert(1)", reasonRe: /disallowed URL scheme "javascript:"/i },
      { href: "java\tscript:alert(1)", reasonRe: /disallowed URL scheme "javascript:"/i },
      { href: "java\nscript:alert(1)", reasonRe: /disallowed URL scheme "javascript:"/i },
      { href: "\x01javascript:alert(1)", reasonRe: /disallowed URL scheme "javascript:"/i },
      { href: "vbscript:msgbox(1)", reasonRe: /disallowed URL scheme "vbscript:"/i },
      {
        href: "data:text/html,<script>alert(1)</script>",
        reasonRe: /disallowed URL scheme "data:"/i,
      },
      { href: "//evil.example/phish", reasonRe: /disallowed protocol-relative/i },
      { href: "/\\evil.example/phish", reasonRe: /disallowed protocol-relative/i },
      { href: "\\evil.example/phish", reasonRe: /disallowed protocol-relative/i },
      { href: "file:///etc/passwd", reasonRe: /disallowed URL scheme "file:"/i },
    ];
    for (const { href, reasonRe } of unsafeHrefs) {
      assert.throws(
        () => validateAndLowerNode(<WebAnchor href={href}>Bad</WebAnchor>),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.tag === "WebAnchor" &&
          err.prop === "href" &&
          reasonRe.test(err.message),
        `Expected <WebAnchor href=${JSON.stringify(href)}> to be rejected with ${reasonRe}`,
      );
      assert.throws(
        () =>
          emitWebNode(
            {
              tag: "WebAnchor",
              props: { href: { kind: "string", value: href } },
              children: [{ kind: "text", value: "Bad" }],
            },
            { mode: { kind: "routed_page", pages: [] } },
          ),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.tag === "WebAnchor" &&
          err.prop === "href" &&
          reasonRe.test(err.message),
      );
    }

    for (const safeHref of [
      "/docs/getting-started",
      "../guide",
      "#section-1",
      "?tab=overview",
      "https://draki.dev/docs",
      "http://localhost:8080/preview",
      "mailto:security@draki.dev",
      "tel:+15551234567",
    ]) {
      const ir = validateAndLowerNode(<WebAnchor href={safeHref}>Safe</WebAnchor>);
      assert.equal(ir.tag, "WebAnchor");
      assert.deepEqual(ir.props.href, { kind: "string", value: safeHref });
      const emitted = emitWebNode(ir, { mode: { kind: "routed_page", pages: [] } });
      assert.ok(emitted.includes(`draki_web_core::web_anchor(${escapeRustString(safeHref)}`));
    }

    const blockedTags = [
      "script",
      "SCRIPT",
      "style",
      "iframe",
      "Iframe",
      "object",
      "embed",
      "applet",
      "base",
      "meta",
      "link",
      "template",
      "noscript",
      "svg",
      "math",
      "foreignobject",
      "foreignObject",
    ];
    for (const tag of blockedTags) {
      assert.throws(
        () => validateAndLowerNode(<WebHtml tag={tag} />),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.tag === "WebHtml" &&
          err.prop === "tag" &&
          /blocked for XSS safety/i.test(err.message),
        `Expected <WebHtml tag=${JSON.stringify(tag)}> to be rejected for XSS safety`,
      );
      assert.throws(
        () =>
          emitWebNode(
            { tag: "WebHtml", props: { html_tag: { kind: "string", value: tag } }, children: [] },
            { mode: { kind: "routed_page", pages: [] } },
          ),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.tag === "WebHtml" &&
          err.prop === "tag" &&
          /blocked for XSS safety/i.test(err.message),
      );
    }

    const badAttrCases: Array<{ propKey: string; attrs: Record<string, unknown>; reasonRe: RegExp }> =
      [
        { propKey: "srcdoc", attrs: { srcdoc: "<script>alert(1)</script>" }, reasonRe: /blocked for XSS safety.*"srcdoc"/i },
        { propKey: "srcDoc", attrs: { srcDoc: "<p>injected</p>" }, reasonRe: /blocked for XSS safety.*"srcdoc"/i },
        { propKey: "SRCDOC", attrs: { SRCDOC: "x" }, reasonRe: /blocked for XSS safety.*"srcdoc"/i },
        { propKey: "onclick", attrs: { onclick: "alert(1)" }, reasonRe: /blocked for XSS safety.*event attributes/i },
        { propKey: "onClick", attrs: { onClick: "alert(1)" }, reasonRe: /blocked for XSS safety.*event attributes/i },
        { propKey: "onError", attrs: { onError: "alert(1)" }, reasonRe: /blocked for XSS safety.*event attributes/i },
        { propKey: "onmouseover", attrs: { onmouseover: "alert(1)" }, reasonRe: /blocked for XSS safety.*event attributes/i },
      ];
    for (const { propKey, attrs, reasonRe } of badAttrCases) {
      assert.throws(
        () => validateAndLowerNode(<WebHtml tag="div" {...attrs} />),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.tag === "WebHtml" &&
          err.prop === propKey &&
          reasonRe.test(err.message),
        `Expected <WebHtml> with ${propKey} to be rejected by XSS guard`,
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <WebAnchor href="/ok" {...attrs}>
              Link
            </WebAnchor>,
          ),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.tag === "WebAnchor" &&
          err.prop === propKey &&
          reasonRe.test(err.message),
        `Expected <WebAnchor> with ${propKey} to be rejected by XSS guard`,
      );
    }
  });

  test("escapes Rust strings/floats/keywords safely and propagates rustfmt errors", () => {
    const tricky = "a\b\f\x1b\x01\x7f\0\t\n\r\u202e\ud800🚀";
    const escaped = escapeRustString(tricky);
    assert.ok(!escaped.includes("\\b"), `must not emit \\b: ${escaped}`);
    assert.ok(!escaped.includes("\\f"), `must not emit \\f: ${escaped}`);
    assert.ok(escaped.includes("\\u{0008}"), `expected \\u{0008} in ${escaped}`);
    assert.ok(escaped.includes("\\u{000c}"), `expected \\u{000c} in ${escaped}`);
    assert.ok(escaped.includes("\\u{001b}"), `expected \\u{001b} in ${escaped}`);
    assert.ok(escaped.includes("\\u{0001}"), `expected \\u{0001} in ${escaped}`);
    assert.ok(escaped.includes("\\u{007f}"), `expected \\u{007f} in ${escaped}`);
    assert.ok(escaped.includes("\\u{202e}"), `expected \\u{202e} in ${escaped}`);
    assert.ok(escaped.includes("\\u{fffd}"), `expected \\u{fffd} for lone surrogate in ${escaped}`);
    assertValidRustSyntax(`fn _s() -> &'static str { ${escaped} }`);

    assert.equal(formatFloat(Number.NaN), "f32::NAN");
    assert.equal(formatFloat(Number.POSITIVE_INFINITY), "f32::INFINITY");
    assert.equal(formatFloat(Number.NEGATIVE_INFINITY), "f32::NEG_INFINITY");
    assert.equal(formatFloat(-0), "0.0_f32");
    assert.equal(formatFloat(1e21), "1e+21_f32");
    assert.equal(formatFloat(1e-7), "1e-7_f32");
    assert.equal(formatFloat(42), "42.0_f32");

    assert.equal(formatF64(Number.NaN), "f64::NAN");
    assert.equal(formatF64(Number.POSITIVE_INFINITY), "f64::INFINITY");
    assert.equal(formatF64(Number.NEGATIVE_INFINITY), "f64::NEG_INFINITY");
    assert.equal(formatF64(-0), "0.0_f64");
    assert.equal(formatF64(1e21), "1e+21_f64");
    assert.equal(formatF64(1e-7), "1e-7_f64");
    assert.equal(formatF64(42), "42.0_f64");
    assertValidRustSyntax(
      `fn _f() { let _ = (${formatFloat(Number.NaN)}, ${formatFloat(Number.POSITIVE_INFINITY)}, ${formatFloat(1e21)}, ${formatF64(1e-7)}); }`,
    );

    for (const kw of [
      "gen",
      "type",
      "match",
      "ref",
      "in",
      "self",
      "Self",
      "super",
      "crate",
      "loop",
      "async",
      "await",
      "try",
      "dyn",
    ]) {
      assert.throws(
        () => assertIdent(kw, "route param"),
        (err: unknown) =>
          err instanceof StaticEvalError && /reserved Rust 2024 keyword/i.test(err.message),
        `Expected keyword "${kw}" to be rejected as Rust 2024 keyword`,
      );
    }
    assert.throws(
      () => assertIdent("_", "route param"),
      (err: unknown) =>
        err instanceof StaticEvalError && /Invalid Rust route param "_"/i.test(err.message),
    );

    const unformatted = "fn ok(){let x=1;let _=x;}";
    const formatted = formatRustCode(unformatted);
    assert.notEqual(formatted, unformatted);
    assert.equal(formatted.trimEnd(), "fn ok() {\n    let x = 1;\n    let _ = x;\n}");
    assert.throws(
      () => formatRustCode("fn broken( {"),
      (err: unknown) => err instanceof Error && /rustfmt failed/i.test(err.message),
    );
  });

  test("enforces current_url, initial_url guards, 404 on_mount skip, and sync_system_theme semantics", () => {
    const projectDir = "/tmp/draki-web-lifecycle-probe";
    const mkMountContract = (structName: string, rsPath: string): RustContractSpec => ({
      rsPath,
      genTsPath: rsPath.replace(/\.rs$/, ".gen.ts"),
      structName,
      messageName: "Message",
      hasNewConstructor: false,
      enums: [],
      fields: [{ name: "label", rustType: "String", tsType: "string", autoSet: false, autoToggle: false }],
      methods: [{ name: "on_enter", kind: "action", params: [], onMount: true }],
    });

    const homeContract = mkMountContract("HomeModel", `${projectDir}/app/page.rs`);
    const adminContract = mkMountContract("AdminModel", `${projectDir}/app/admin/page.rs`);
    const loginContract = mkMountContract("LoginModel", `${projectDir}/app/login/page.rs`);

    const homeIr = runWithEvalContext({}, () => {
      const m = createContractModelProxy<any>({ fields: { label: "str" }, getters: {} });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: [],
        root: validateAndLowerNode(<Text>Home:{m.label}</Text>),
      };
    });

    const adminIr = runWithEvalContext({}, () => {
      const m = createContractModelProxy<any>({ fields: { label: "str" }, getters: {} });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/admin/page.tsx",
        local_states: [],
        root: validateAndLowerNode(<Text>Admin:{m.label}</Text>),
      };
    });

    const loginIr = runWithEvalContext({}, () => {
      const m = createContractModelProxy<any>({ fields: { label: "str" }, getters: {} });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/login/page.tsx",
        local_states: [],
        root: validateAndLowerNode(<Text>Login:{m.label}</Text>),
      };
    });

    const itemIr = runWithEvalContext({ allowedParams: ["id"] }, () => {
      const params = useParams<{ id: string }>();
      const search = useSearchParams();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/items/[id]/page.tsx",
        local_states: [],
        root: validateAndLowerNode(
          <Text>
            Item {params.id} tab={search.get("tab")}
          </Text>,
        ),
      };
    });

    const tree: AppIrTree = {
      appDir: `${projectDir}/app`,
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: `${projectDir}/app/page.tsx`,
          rsPath: homeContract.rsPath,
          contract: homeContract,
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: homeIr,
        },
        {
          segments: [{ kind: "static", name: "admin" }],
          tsxPath: `${projectDir}/app/admin/page.tsx`,
          rsPath: adminContract.rsPath,
          contract: adminContract,
          variantName: "Admin",
          moduleName: "page_admin",
          appMsgVariant: "PageAdmin",
          viewFnName: "view_page_admin",
          params: [],
          layoutIndices: [],
          ir: adminIr,
        },
        {
          segments: [{ kind: "static", name: "login" }],
          tsxPath: `${projectDir}/app/login/page.tsx`,
          rsPath: loginContract.rsPath,
          contract: loginContract,
          variantName: "Login",
          moduleName: "page_login",
          appMsgVariant: "PageLogin",
          viewFnName: "view_page_login",
          params: [],
          layoutIndices: [],
          ir: loginIr,
        },
        {
          segments: [
            { kind: "static", name: "items" },
            { kind: "dynamic", name: "id" },
          ],
          tsxPath: `${projectDir}/app/items/[id]/page.tsx`,
          variantName: "ItemsId",
          moduleName: "page_items_id",
          appMsgVariant: "PageItemsId",
          viewFnName: "view_page_items_id",
          params: ["id"],
          layoutIndices: [],
          ir: itemIr,
        },
      ],
    };

    const darkRs = generateWebAppRs(tree, `${projectDir}/src/generated`, {
      defaultTheme: "dark",
    });
    const lightRs = generateWebAppRs(tree, `${projectDir}/src/generated`, {
      defaultTheme: "light",
    });
    const disabledSyncRs = generateWebAppRs(tree, `${projectDir}/src/generated`, {
      defaultTheme: "dark",
      syncSystemTheme: false,
    });
    const systemRs = generateWebAppRs(tree, `${projectDir}/src/generated`, {
      defaultTheme: "system",
    });

    // sync_system_theme defaults to true across all defaultTheme modes so OS theme is cached
    // (AppState::sync_system_theme guards theme_mode behind ThemePreference::System)
    assert.ok(darkRs.includes("sync_system_theme: true"));
    assert.ok(lightRs.includes("sync_system_theme: true"));
    assert.ok(systemRs.includes("sync_system_theme: true"));
    assert.ok(disabledSyncRs.includes("sync_system_theme: false"));
    assert.ok(systemRs.includes("fn current_url(&self) -> Option<String>"));
    assert.ok(systemRs.includes("fn sync_system_theme(&mut self, mode: ThemeMode)"));
    assertValidRustSyntax(systemRs);

    runIsolatedCargoProbe({
      probeName: "lifecycle-guards-theme",
      generatedRs: systemRs,
      extraFiles: {
        "app/page.rs": [
          "use std::sync::atomic::{AtomicUsize, Ordering};",
          "pub static HOME_MOUNTS: AtomicUsize = AtomicUsize::new(0);",
          "#[derive(Debug, Default)]",
          "pub struct HomeModel { pub label: String }",
          "impl HomeModel { pub fn on_enter(&mut self) { HOME_MOUNTS.fetch_add(1, Ordering::SeqCst); self.label = \"mounted\".into(); } }",
        ].join("\n"),
        "app/admin/page.rs": [
          "use std::sync::atomic::{AtomicUsize, Ordering};",
          "pub static ADMIN_MOUNTS: AtomicUsize = AtomicUsize::new(0);",
          "#[derive(Debug, Default)]",
          "pub struct AdminModel { pub label: String }",
          "impl AdminModel { pub fn on_enter(&mut self) { ADMIN_MOUNTS.fetch_add(1, Ordering::SeqCst); self.label = \"secret\".into(); } }",
        ].join("\n"),
        "app/login/page.rs": [
          "use std::sync::atomic::{AtomicUsize, Ordering};",
          "pub static LOGIN_MOUNTS: AtomicUsize = AtomicUsize::new(0);",
          "#[derive(Debug, Default)]",
          "pub struct LoginModel { pub label: String }",
          "impl LoginModel { pub fn on_enter(&mut self) { LOGIN_MOUNTS.fetch_add(1, Ordering::SeqCst); self.label = \"login\".into(); } }",
        ].join("\n"),
      },
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use std::sync::atomic::Ordering;",
        "    use draki_web_core::WebApplication;",
        "    use crate::generated::{",
        "        App, AppMessage, GuardDecision, Location, RouteGuard, ThemeMessage, ThemeMode,",
        "        ThemePreference, page_admin, page_home, page_login,",
        "    };",
        "",
        "    struct AuthGuard;",
        "    impl RouteGuard for AuthGuard {",
        "        fn before_navigate(&self, _from: &Location, to: &Location) -> GuardDecision {",
        '            if to.pathname() == "/admin" {',
        '                GuardDecision::Redirect(Location::parse("/login"))',
        '            } else if to.pathname() == "/blocked" {',
        '                GuardDecision::Block("forbidden".to_string())',
        '            } else if to.pathname() == "/loop-a" {',
        '                GuardDecision::Redirect(Location::parse("/loop-b"))',
        '            } else if to.pathname() == "/loop-b" {',
        '                GuardDecision::Redirect(Location::parse("/loop-a"))',
        "            } else {",
        "                GuardDecision::Allow",
        "            }",
        "        }",
        "    }",
        "",
        "    #[test]",
        "    fn guards_initial_url_skips_404_mount_exposes_full_url_and_syncs_system_theme() {",
        "        // 1. initial_url(\"/admin\") evaluates AuthGuard BEFORE constructing/mounting Admin",
        "        page_admin::ADMIN_MOUNTS.store(0, Ordering::SeqCst);",
        "        page_login::LOGIN_MOUNTS.store(0, Ordering::SeqCst);",
        "        let driver_admin = App::builder()",
        "            .guard(AuthGuard)",
        '            .initial_url("/admin")',
        "            .into_driver()",
        "            .unwrap();",
        '        assert_eq!(driver_admin.current_url().as_deref(), Some("/login"));',
        '        assert_eq!(driver_admin.app().pathname(), Some("/login"));',
        "        assert_eq!(page_admin::ADMIN_MOUNTS.load(Ordering::SeqCst), 0);",
        "        assert_eq!(page_login::LOGIN_MOUNTS.load(Ordering::SeqCst), 1);",
        '        assert!(driver_admin.text_content().contains("Login:login"));',
        "",
        "        // 1b. GuardDecision::Block falls back to default route without mounting blocked target",
        "        page_home::HOME_MOUNTS.store(0, Ordering::SeqCst);",
        "        let driver_blocked = App::builder()",
        "            .guard(AuthGuard)",
        '            .initial_url("/blocked")',
        "            .into_driver()",
        "            .unwrap();",
        '        assert_eq!(driver_blocked.current_url().as_deref(), Some("/"));',
        "        assert_eq!(page_home::HOME_MOUNTS.load(Ordering::SeqCst), 1);",
        "",
        "        // 1c. Redirect loop bounded by max_redirect_hops falls back cleanly",
        "        let driver_loop = App::builder()",
        "            .guard(AuthGuard)",
        "            .max_redirect_hops(2)",
        '            .initial_url("/loop-a")',
        "            .into_driver()",
        "            .unwrap();",
        '        assert_eq!(driver_loop.current_url().as_deref(), Some("/"));',
        "",
        "        // 2. initial_url(\"/does-not-exist\") 404 must NOT run Home's on_mount",
        "        page_home::HOME_MOUNTS.store(0, Ordering::SeqCst);",
        "        let driver_404 = App::builder()",
        '            .initial_url("/does-not-exist")',
        "            .into_driver()",
        "            .unwrap();",
        "        assert_eq!(page_home::HOME_MOUNTS.load(Ordering::SeqCst), 0);",
        '        assert_eq!(driver_404.current_url().as_deref(), Some("/does-not-exist"));',
        "",
        "        // 3. current_url preserves pathname + ?query + #hash while pathname() returns pathname",
        "        let mut driver = App::builder()",
        '            .initial_url("/items/42?tab=info#sec")',
        "            .into_driver()",
        "            .unwrap();",
        '        assert_eq!(driver.current_url().as_deref(), Some("/items/42?tab=info#sec"));',
        '        assert_eq!(driver.app().pathname(), Some("/items/42"));',
        "",
        "        // 4. sync_system_theme updates theme_mode ONLY while ThemePreference::System is active,",
        "        //    and caches OS theme transitions occurring while manually pinned",
        "        assert_eq!(driver.app().state.theme_pref, ThemePreference::System);",
        "        driver.sync_system_theme(ThemeMode::Light);",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Light);",
        "        assert_eq!(driver.app().state.theme_pref, ThemePreference::System);",
        "",
        "        // Pin manually to Light; OS transitions to Dark -> theme_mode MUST stay Light!",
        "        driver.dispatch(AppMessage::Theme(ThemeMessage::SetLight));",
        "        assert_eq!(driver.app().state.theme_pref, ThemePreference::Light);",
        "        driver.sync_system_theme(ThemeMode::Dark);",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Light);",
        "        assert_eq!(driver.app().state.theme_pref, ThemePreference::Light);",
        "",
        "        // Switching back to System MUST apply the newly cached Dark OS theme!",
        "        driver.dispatch(AppMessage::Theme(ThemeMessage::SetSystem));",
        "        assert_eq!(driver.app().state.theme_pref, ThemePreference::System);",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Dark);",
        "    }",
        "}",
      ].join("\n"),
    });

    // Also verify defaultTheme: "dark" (with default sync_system_theme: true) ignores OS Light until SetSystem
    runIsolatedCargoProbe({
      probeName: "dark-default-sync-system-theme",
      generatedRs: darkRs,
      extraFiles: {
        "app/page.rs":
          "#[derive(Debug, Default)] pub struct HomeModel { pub label: String } impl HomeModel { pub fn on_enter(&mut self) {} }",
        "app/admin/page.rs":
          "#[derive(Debug, Default)] pub struct AdminModel { pub label: String } impl AdminModel { pub fn on_enter(&mut self) {} }",
        "app/login/page.rs":
          "#[derive(Debug, Default)] pub struct LoginModel { pub label: String } impl LoginModel { pub fn on_enter(&mut self) {} }",
      },
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use crate::generated::{App, AppMessage, ThemeMessage, ThemeMode, ThemePreference};",
        "",
        "    #[test]",
        "    fn dark_default_keeps_dark_on_os_light_then_applies_cached_light_on_set_system() {",
        "        let mut driver = App::into_driver().unwrap();",
        "        assert_eq!(driver.app().state.theme_pref, ThemePreference::Dark);",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Dark);",
        "        driver.sync_system_theme(ThemeMode::Light);",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Dark);",
        "        driver.dispatch(AppMessage::Theme(ThemeMessage::SetSystem));",
        "        assert_eq!(driver.app().state.theme_pref, ThemePreference::System);",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Light);",
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("serializes multi-window & i18n JSON payloads, escapes format! braces, and prevents route param collisions", () => {
    const projectDir = "/tmp/draki-web-hygiene-probe";
    const homeIr = runWithEvalContext({}, (ctx) => {
      const [label, setLabel] = useUiState('{evil}\n"quoted"\\x', "label");
      const [routeTarget] = useUiState("/next\nline", "routeTarget");
      const [locale] = useUiState('en"US\n', "locale");
      const [count] = useUiState(7, "count");
      const [badWidth] = useUiState(1.5, "badWidth");
      const [formatted, setFormatted] = useUiState("", "formatted");
      const [rows] = useUiState(["alpha", "beta"], "rows");

      const formatWithBraces = setFormatted.format("{prefix}={{}}}");

      const root = validateAndLowerNode(
        <Column>
          <Button onClick={windows.open({ label: "sub", route: routeTarget, title: 'Win "1"', width: 640, height: 480 })}>
            OpenWin
          </Button>
          <Button onClick={windows.close(label)}>CloseWin</Button>
          <Button onClick={windows.focus(label)}>FocusWin</Button>
          <Button onClick={windows.navigate(label, routeTarget)}>NavWin</Button>
          <Button onClick={windows.setTitle(label, 'T\n"2"')}>TitleWin</Button>
          <Button onClick={windows.setSize(label, 800, 600)}>SizeWin</Button>
          <Button onClick={pluginEffect("multi-window", "set_size", ["sub", badWidth, rows as never])}>
            SizeNonFiniteAndList
          </Button>
          <Button onClick={windows.broadcast("main", "sync\ntopic", '{"ok":true}')}>BcastWin</Button>
          <Button onClick={windows.send("main", label, "dm", 'hi\n"there"')}>SendWin</Button>
          <Button onClick={pluginEffect("i18n", "set_locale", [locale])}>I18nLocale</Button>
          <Button onClick={pluginEffect("i18n", "load_json", [locale, '{"hi":"hello"}'])}>I18nLoad</Button>
          <Button onClick={pluginEffect("i18n", "load_file", [locale, "/tmp/en.json"])}>I18nFile</Button>
          <Button onClick={pluginEffect("i18n", "set_override", [locale, "greeting", "Hi {name}\n!"])}>
            I18nOverride
          </Button>
          <Button onClick={pluginEffect("i18n", "remove_override", [locale, "greeting"])}>I18nRemove</Button>
          <Button onClick={pluginEffect("i18n", "clear_overrides", [locale])}>I18nClear</Button>
          <Button
            onClick={pluginEffect("i18n", "resolve", ["greeting", "count:int", count, "name:str", label])}
          >
            I18nResolve
          </Button>
          <Button onClick={pluginEffect("i18n", "resolve", ["ambig", "a:int:str", "42"])}>
            I18nResolveAmbiguous
          </Button>
          <Input id="brace-input" value={formatted} onChange={formatWithBraces} />
          <For each={rows}>
            {(item) => (
              <Input id="row-{v}" value={item} onChange={setLabel} />
            )}
          </For>
          <Text>Formatted: {formatted}</Text>
        </Column>,
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const collidingParams = [
      "state",
      "msg",
      "segments",
      "router",
      "layouts",
      "boundaries",
      "slots",
      "theme_ctx",
      "theme_mode",
    ];
    const collidingPageIr = runWithEvalContext({ allowedParams: collidingParams }, (ctx) => {
      const params = useParams<Record<string, string>>();
      const [hits, setHits] = useUiState(0, "hits");
      useWindowTitle("Collide:", params.state!, "/", params.theme_mode!);
      const root = validateAndLowerNode(
        <Column>
          <Text>
            P={params.state}|{params.msg}|{params.segments}|{params.router}|{params.layouts}|
            {params.boundaries}|{params.slots}|{params.theme_ctx}|{params.theme_mode}|hits={hits}
          </Text>
          <Button onClick={batch(setHits.inc(1), notify("Hit", params.state!))}>Hit</Button>
        </Column>,
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/c/page.tsx",
        local_states: ctx.localStates.decls,
        window_title: ctx.localStates.windowTitle,
        root,
      };
    });

    const braceStaticIr = runWithEvalContext({ allowedParams: ["id"] }, () => {
      const params = useParams<{ id: string }>();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/brace/page.tsx",
        local_states: [],
        root: validateAndLowerNode(<Text>BraceSeg:{params.id}</Text>),
      };
    });

    const tree: AppIrTree = {
      appDir: `${projectDir}/app`,
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: `${projectDir}/app/page.tsx`,
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: homeIr,
        },
        {
          segments: [
            { kind: "static", name: "c" },
            ...collidingParams.map((name) => ({ kind: "dynamic" as const, name })),
          ],
          tsxPath: `${projectDir}/app/c/page.tsx`,
          variantName: "CollideAll",
          moduleName: "page_collide_all",
          appMsgVariant: "PageCollideAll",
          viewFnName: "view_page_collide_all",
          params: collidingParams,
          layoutIndices: [],
          ir: collidingPageIr,
        },
        {
          segments: [
            { kind: "static", name: "lit{v}" },
            { kind: "dynamic", name: "id" },
          ],
          tsxPath: `${projectDir}/app/brace/page.tsx`,
          variantName: "BraceStatic",
          moduleName: "page_brace_static",
          appMsgVariant: "PageBraceStatic",
          viewFnName: "view_page_brace_static",
          params: ["id"],
          layoutIndices: [],
          ir: braceStaticIr,
        },
      ],
    };

    const generated = generateWebAppRs(tree, `${projectDir}/src/generated`);
    assertValidRustSyntax(generated);
    assert.ok(generated.includes('{\\"label\\":'));
    assert.ok(generated.includes('{\\"locale\\":'));
    assert.ok(generated.includes('{\\"key\\":'));

    // Verify allocWidgetIdExpr escapes literal `{`/`}` inside <For> loops
    const escapedLoopId = allocWidgetIdExpr("row", "row-{v}", {
      mode: { kind: "routed_page", pages: [] },
      loopIndexVars: ["idx"],
    });
    assert.equal(escapedLoopId, 'format!("row-{{v}}_{}", idx)');
    assertValidRustSyntax(`fn _id(idx: usize) -> String { ${escapedLoopId} }`);

    runIsolatedCargoProbe({
      probeName: "hygiene-json-braces",
      generatedRs: generated,
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use draki_web_core::WebEffect;",
        "    use crate::generated::{App, Route, page_home};",
        "",
        "    #[test]",
        "    fn payloads_are_json_braces_escaped_and_colliding_params_compile_and_run() {",
        "        // Route::to_pathname escapes literal {v} in static segment",
        '        let r = Route::BraceStatic { id: "99".to_string() };',
        '        assert_eq!(r.to_pathname(), "/lit{v}/99");',
        "",
        "        // Colliding route params ([state], [msg], ..., [theme_mode]) compile & execute cleanly",
        "        let mut driver = App::into_driver().unwrap();",
        '        driver.navigate("/c/s1/m2/g3/r4/l5/b6/sl7/tc8/tm9");',
        '        assert_eq!(driver.title(), "Collide:s1/tm9");',
        '        assert!(driver.text_content().contains("P=s1|m2|g3|r4|l5|b6|sl7|tc8|tm9|hits=0"));',
        "",
        "        // Format template with literal braces works without format! error",
        '        driver.navigate("/");',
        '        assert!(driver.html().contains("id=\\"row-{v}\\""));',
        '        assert!(driver.input("brace-input", "VAL"));',
        '        assert!(driver.text_content().contains("Formatted: {prefix}={VAL}"));',
        "",
        "        // Inspect emitted multi-window & i18n plugin payloads for exact JSON equality",
        "        let mut state = page_home::State::default();",
        "        state.bad_width = f32::NAN;",
        "        let fx_close = state.update(page_home::Message::PluginMultiWindowClose);",
        "        match fx_close {",
        "            WebEffect::PluginEffect { event, .. } => {",
        '                assert_eq!(event.plugin, "multi-window");',
        '                assert_eq!(event.kind, "close");',
        '                assert_eq!(event.payload, r#"{"label":"{evil}\\n\\"quoted\\"\\\\x"}"#);',
        "            }",
        '            _ => panic!("expected PluginEffect for multi-window close"),',
        "        }",
        "        let fx_size_nan = state.update(page_home::Message::PluginMultiWindowSetSize2);",
        "        match fx_size_nan {",
        "            WebEffect::PluginEffect { event, .. } => {",
        '                assert_eq!(event.plugin, "multi-window");',
        '                assert_eq!(event.kind, "set_size");',
        '                assert_eq!(event.payload, r#"{"label":"sub","width":null,"height":"alpha,beta"}"#);',
        "            }",
        '            _ => panic!("expected PluginEffect for multi-window set_size"),',
        "        }",
        "        let fx_resolve = state.update(page_home::Message::PluginI18nResolve);",
        "        match fx_resolve {",
        "            WebEffect::PluginEffect { event, .. } => {",
        '                assert_eq!(event.plugin, "i18n");',
        '                assert_eq!(event.kind, "resolve");',
        '                assert_eq!(event.payload, r#"{"key":"greeting","args":{"count":7,"name":"{evil}\\n\\"quoted\\"\\\\x"}}"#);',
        "            }",
        '            _ => panic!("expected PluginEffect for i18n resolve"),',
        "        }",
        "        let fx_resolve_ambig = state.update(page_home::Message::PluginI18nResolve2);",
        "        match fx_resolve_ambig {",
        "            WebEffect::PluginEffect { event, .. } => {",
        '                assert_eq!(event.plugin, "i18n");',
        '                assert_eq!(event.kind, "resolve");',
        '                assert_eq!(event.payload, r#"{"key":"ambig","args":[["a:int:str","42"]]}"#);',
        "            }",
        '            _ => panic!("expected PluginEffect for i18n ambiguous resolve"),',
        "        }",
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("emits type-safe Rust for borrowed bool/float loops, Table in For, non-string attrs, clipboard_write, and hoisted Copy ops", () => {
    const projectDir = "/tmp/draki-web-typecheck-probe";
    const contract: RustContractSpec = {
      rsPath: `${projectDir}/app/page.rs`,
      genTsPath: `${projectDir}/app/.draki/page.gen.ts`,
      structName: "TypedModel",
      messageName: "Message",
      hasNewConstructor: false,
      enums: [
        {
          name: "Severity",
          variants: [
            { name: "Low", value: "low" },
            { name: "High", value: "high" },
          ],
        },
      ],
      fields: [
        { name: "active", rustType: "bool", tsType: "boolean", autoSet: false, autoToggle: false },
        { name: "count_i32", rustType: "i32", tsType: "number", autoSet: false, autoToggle: false },
        { name: "count_u32", rustType: "u32", tsType: "number", autoSet: false, autoToggle: false },
        { name: "ratio", rustType: "f32", tsType: "number", autoSet: false, autoToggle: false },
        { name: "total", rustType: "usize", tsType: "number", autoSet: false, autoToggle: false },
        { name: "severity", rustType: "Severity", tsType: "string", autoSet: false, autoToggle: false },
        { name: "flags", rustType: "Vec<bool>", tsType: "boolean[]", autoSet: false, autoToggle: false },
        { name: "scores", rustType: "Vec<f32>", tsType: "number[]", autoSet: false, autoToggle: false },
      ],
      methods: [
        {
          name: "describe_len",
          kind: "getter",
          params: [{ name: "n", rustType: "usize", tsType: "number" }],
          returnTsType: "string",
          onMount: false,
        },
        {
          name: "describe_empty",
          kind: "getter",
          params: [{ name: "empty", rustType: "bool", tsType: "boolean" }],
          returnTsType: "string",
          onMount: false,
        },
      ],
    };

    const pageIr = runWithEvalContext({}, (ctx) => {
      const model = createContractModelProxy<any>({
        fields: {
          active: "bool",
          count_i32: "num",
          count_u32: "num",
          ratio: "num",
          total: "num",
          severity: "str",
          flags: "list_bool",
          scores: "list_num",
        },
        getters: {
          describe_len: { kind: "str" },
          describe_empty: { kind: "str" },
        },
      });
      const [names] = useUiState(["alpha", "beta"], "names");
      const [uiCount] = useUiState(99, "uiCount");
      const theme = useTheme();
      const route = useRoute();

      const filteredFlags = model.flags.filter((flag: any) => flag);
      const filteredNames = names.filter((n) => n.contains("a"));
      const lenExpr = filteredNames.len();
      const emptyExpr = filteredNames.isEmpty();

      const root = validateAndLowerNode(
        <WebHtml
          tag="section"
          testId="typed-root"
          data-active={model.active}
          data-i32={model.count_i32}
          data-u32={model.count_u32}
          data-f32={model.ratio}
          data-usize={model.total}
          data-severity={model.severity}
          data-dark={theme.isDark}
          data-loading={route.isLoading}
        >
          <Column>
            <Text>
              Len={model.describe_len(lenExpr)}/{model.describe_len(lenExpr)} Empty=
              {model.describe_empty(emptyExpr)}/{model.describe_empty(emptyExpr)} TrueFlags=
              {filteredFlags.len()}
            </Text>
            <For each={model.flags}>
              {(flag: any, idx) => (
                <WebHtml tag="div" aria-posinset={idx}>
                  <Show when={flag}>
                    <Text>FlagOn:{idx}</Text>
                  </Show>
                </WebHtml>
              )}
            </For>
            <For each={model.scores}>
              {(score: any) => <Progress min={0} max={100} value={score} />}
            </For>
            <For each={filteredNames}>
              {(groupName) => (
                <Column>
                  <Text>Group:{groupName}</Text>
                  <Table
                    rows={names}
                    columns={[{ header: "Row", render: (r) => <Text>{r}</Text> }]}
                  />
                </Column>
              )}
            </For>
            <Button onClick={clipboard.write(42 as never)}>CopyIntLit</Button>
            <Button onClick={clipboard.write(true as never)}>CopyBoolLit</Button>
            <Button onClick={clipboard.write(uiCount as never)}>CopyIntState</Button>
          </Column>
        </WebHtml>,
      );

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const tree: AppIrTree = {
      appDir: `${projectDir}/app`,
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: `${projectDir}/app/page.tsx`,
          rsPath: contract.rsPath,
          contract,
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: pageIr,
        },
      ],
    };

    const generated = generateWebAppRs(tree, `${projectDir}/src/generated`);
    assertValidRustSyntax(generated);
    assert.ok(generated.includes("impl std::fmt::Display for page_home::Severity"));

    runIsolatedCargoProbe({
      probeName: "rust-typechecks",
      generatedRs: generated,
      extraFiles: {
        "app/page.rs": [
          "#[derive(Debug, Clone, PartialEq, Eq, Default)]",
          "pub enum Severity { #[default] Low, High }",
          "",
          "#[derive(Debug)]",
          "pub struct TypedModel {",
          "    pub active: bool,",
          "    pub count_i32: i32,",
          "    pub count_u32: u32,",
          "    pub ratio: f32,",
          "    pub total: usize,",
          "    pub severity: Severity,",
          "    pub flags: Vec<bool>,",
          "    pub scores: Vec<f32>,",
          "}",
          "",
          "impl Default for TypedModel {",
          "    fn default() -> Self {",
          "        Self {",
          "            active: true,",
          "            count_i32: -5,",
          "            count_u32: 12,",
          "            ratio: 0.75,",
          "            total: 100,",
          "            severity: Severity::High,",
          "            flags: vec![true, false, true],",
          "            scores: vec![25.0, 80.0],",
          "        }",
          "    }",
          "}",
          "",
          "impl TypedModel {",
          '    pub fn describe_len(&self, n: usize) -> String { format!("n={n}") }',
          '    pub fn describe_empty(&self, empty: bool) -> String { format!("e={empty}") }',
          "}",
        ].join("\n"),
      },
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use draki_web_core::WebEffect;",
        "    use crate::generated::{App, page_home_ui};",
        "",
        "    #[test]",
        "    fn all_rust_typecheck_cases_compile_and_render() {",
        "        let driver = App::into_driver().unwrap();",
        "        let html = driver.html();",
        '        assert!(html.contains("data-active=\\"true\\""));',
        '        assert!(html.contains("data-i32=\\"-5\\""));',
        '        assert!(html.contains("data-u32=\\"12\\""));',
        '        assert!(html.contains("data-f32=\\"0.75\\""));',
        '        assert!(html.contains("data-usize=\\"100\\""));',
        '        assert!(html.contains("data-severity=\\"high\\""));',
        '        assert!(html.contains("data-dark=\\"true\\""));',
        '        assert!(html.contains("data-loading=\\"false\\""));',
        '        assert!(html.contains("aria-posinset=\\"0\\""));',
        '        assert!(html.contains("<progress"));',
        '        assert!(html.contains("<table"));',
        "        let txt = driver.text_content();",
        '        assert!(txt.contains("Len=n=2/n=2 Empty=e=false/e=false TrueFlags=2"), "txt={txt}");',
        '        assert!(txt.contains("FlagOn:0"));',
        '        assert!(!txt.contains("FlagOn:1"));',
        '        assert!(txt.contains("FlagOn:2"));',
        "",
        "        // Verify non-string clipboard_write ops stringify int literal, bool literal, and int state",
        "        let mut ui = page_home_ui::UiState::default();",
        "        match ui.update(page_home_ui::UiMessage::ClipboardWrite) {",
        '            WebEffect::ClipboardWrite(s) => assert_eq!(s, "42"),',
        '            _ => panic!("expected ClipboardWrite(42)"),',
        "        }",
        "        match ui.update(page_home_ui::UiMessage::ClipboardWrite2) {",
        '            WebEffect::ClipboardWrite(s) => assert_eq!(s, "true"),',
        '            _ => panic!("expected ClipboardWrite(true)"),',
        "        }",
        "        match ui.update(page_home_ui::UiMessage::ClipboardWrite3) {",
        '            WebEffect::ClipboardWrite(s) => assert_eq!(s, "99"),',
        '            _ => panic!("expected ClipboardWrite(99)"),',
        "        }",
        "    }",
        "}",
      ].join("\n"),
    });

    // Also verify contract-only page (no useUiState) with batch(actions.a, actions.b) compiles & runs
    const batchOnlyContract: RustContractSpec = {
      rsPath: `${projectDir}/app/batch_only/page.rs`,
      genTsPath: `${projectDir}/app/batch_only/.draki/page.gen.ts`,
      structName: "CounterModel",
      messageName: "Message",
      hasNewConstructor: false,
      enums: [],
      fields: [
        { name: "a", rustType: "i32", tsType: "number", autoSet: false, autoToggle: false },
        { name: "b", rustType: "i32", tsType: "number", autoSet: false, autoToggle: false },
      ],
      methods: [
        { name: "inc_a", kind: "action", params: [], onMount: false },
        { name: "inc_b", kind: "action", params: [], onMount: false },
      ],
    };
    const batchOnlyIr = runWithEvalContext({}, () => {
      const m = createContractModelProxy<any>({ fields: { a: "num", b: "num" }, getters: {} });
      const incA = createContractAction("IncA");
      const incB = createContractAction("IncB");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/batch_only/page.tsx",
        local_states: [],
        root: validateAndLowerNode(
          <Column>
            <Text>
              A={m.a} B={m.b}
            </Text>
            <Button onClick={batch(incA, incB)}>Both</Button>
          </Column>,
        ),
      };
    });
    const batchOnlyGenerated = generateWebAppRs(
      {
        appDir: `${projectDir}/app`,
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: `${projectDir}/app/batch_only/page.tsx`,
            rsPath: batchOnlyContract.rsPath,
            contract: batchOnlyContract,
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: batchOnlyIr,
          },
        ],
      },
      `${projectDir}/src/generated`,
    );
    assertValidRustSyntax(batchOnlyGenerated);
    assert.ok(
      batchOnlyGenerated.includes("page_home_combined::Message::Batch("),
      "expected contract-only batch(actions.a, actions.b) to emit combined Batch message",
    );
    runIsolatedCargoProbe({
      probeName: "contract-only-batch",
      generatedRs: batchOnlyGenerated,
      extraFiles: {
        "app/batch_only/page.rs": [
          "#[derive(Debug, Default)]",
          "pub struct CounterModel { pub a: i32, pub b: i32 }",
          "impl CounterModel {",
          "    pub fn inc_a(&mut self) { self.a += 1; }",
          "    pub fn inc_b(&mut self) { self.b += 10; }",
          "}",
        ].join("\n"),
      },
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use crate::generated::{App, AppMessage, page_home_combined, page_home_msg};",
        "",
        "    #[test]",
        "    fn contract_only_batch_dispatches_all_actions() {",
        "        let mut driver = App::into_driver().unwrap();",
        '        assert!(driver.text_content().contains("A=0 B=0"));',
        "        driver.dispatch(AppMessage::PageHome(page_home_combined::Message::Batch(vec![",
        "            page_home_combined::Message::Data(page_home_msg::Message::IncA),",
        "            page_home_combined::Message::Data(page_home_msg::Message::IncB),",
        "        ])));",
        '        assert!(driver.text_content().contains("A=1 B=10"));',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("wires shortcuts, devtools manifest/node-ids, and local <Image> base64 data URI embedding", async () => {
    const scratch = mkdtempSync(join(tmpdir(), "draki-web-assets-"));
    try {
      const pngBytes = Buffer.from(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
        "base64",
      );
      const pngPath = join(scratch, "logo.png");
      writeFileSync(pngPath, pngBytes);
      const localLogo = localImage(pngPath);

      const pageIr = runWithEvalContext({}, (ctx) => {
        const [count, setCount] = useUiState(0, "count");
        const [armed, setArmed] = useUiState(false, "armed");
        const [modalOpen, setModalOpen] = useUiState(false, "modalOpen");
        useShortcut("CmdOrCtrl+K", setCount.inc(1), { description: "Increment count" });
        useShortcut("CmdOrCtrl+S", setCount.inc(10), { when: armed });
        useShortcut("Alt+R", setCount.inc(2), { repeat: true });
        useShortcut("Escape", setModalOpen(false), { allowInInput: true });
        useShortcut("CmdOrCtrl+K", setCount.inc(100), { when: modalOpen });

        const root = validateAndLowerNode(
          <WebHtml tag="section" id="sc-root">
            <Column>
              <Text>
                Count={count} Armed={armed} Modal={modalOpen}
              </Text>
              <Button onClick={setArmed.toggle}>Arm</Button>
              <Button onClick={setModalOpen.toggle}>ToggleModal</Button>
              <Image src={localLogo} />
            </Column>
          </WebHtml>,
        );
        // Also verify remote https:// <Image> IR stays intact alongside embedded local PNG
        root.children.push({
          kind: "node",
          node: {
            tag: "Image",
            props: { src: { kind: "string", value: "https://draki.dev/banner.png" } },
            children: [],
          },
        });

        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/page.tsx",
          local_states: ctx.localStates.decls,
          shortcuts: ctx.localStates.shortcuts,
          root,
        };
      });

      const layoutIr = runWithEvalContext({}, (ctx) => {
        const [layoutHits, setLayoutHits] = useUiState(0, "layoutHits");
        useShortcut("Alt+L", setLayoutHits.inc(1));
        const root = {
          tag: "Column" as const,
          props: {},
          children: [
            { kind: "node" as const, node: validateAndLowerNode(<Text>LayoutHits={layoutHits}</Text>) },
            {
              kind: "node" as const,
              node: {
                tag: "Slot" as const,
                props: { name: { kind: "string" as const, value: "panel" } },
                children: [],
              },
            },
            {
              kind: "node" as const,
              node: {
                tag: "Slot" as const,
                props: { name: { kind: "string" as const, value: "children" } },
                children: [],
              },
            },
          ],
        };
        return {
          version: 1 as const,
          kind: "layout" as const,
          source: "app/layout.tsx",
          local_states: ctx.localStates.decls,
          shortcuts: ctx.localStates.shortcuts,
          root,
        };
      });

      const slotIr = runWithEvalContext({}, (ctx) => {
        const [slotHits, setSlotHits] = useUiState(0, "slotHits");
        useShortcut("Alt+P", setSlotHits.inc(1));
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/@panel/default.tsx",
          local_states: ctx.localStates.decls,
          shortcuts: ctx.localStates.shortcuts,
          root: validateAndLowerNode(<Text>SlotHits={slotHits}</Text>),
        };
      });

      const notFoundIr = runWithEvalContext({}, (ctx) => {
        const [nfHits, setNfHits] = useUiState(0, "nfHits");
        useShortcut("Alt+N", setNfHits.inc(1));
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/not-found.tsx",
          local_states: ctx.localStates.decls,
          shortcuts: ctx.localStates.shortcuts,
          root: validateAndLowerNode(<Text>NotFoundHits={nfHits}</Text>),
        };
      });

      const tree: AppIrTree = {
        appDir: join(scratch, "app"),
        layouts: [
          {
            segments: [],
            fsSegments: [],
            tsxPath: join(scratch, "app/layout.tsx"),
            moduleName: "layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            viewFnName: "view_layout_root",
            params: [],
            slotNames: ["panel"],
            parallelSlotIndices: [0],
            ir: layoutIr,
          },
        ],
        parallelSlots: [
          {
            name: "panel",
            layoutIndex: 0,
            baseSegments: [],
            pascalId: "RootPanel",
            fieldName: "root_panel",
            pages: [],
            fallback: {
              tsxPath: join(scratch, "app/@panel/default.tsx"),
              moduleName: "slot_root_panel_default",
              appMsgVariant: "SlotRootPanelDefault",
              viewFnName: "view_slot_root_panel_default",
              ir: slotIr,
            },
          },
        ],
        notFoundEntries: [
          {
            kind: "not_found",
            segments: [],
            fsSegments: [],
            tsxPath: join(scratch, "app/not-found.tsx"),
            moduleName: "not_found_root",
            fieldName: "not_found_root",
            appMsgVariant: "NotFoundRoot",
            viewFnName: "view_not_found_root",
            params: [],
            layoutIndices: [0],
            ir: notFoundIr,
          },
        ],
        pages: [
          {
            segments: [],
            tsxPath: join(scratch, "app/page.tsx"),
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [0],
            ir: pageIr,
          },
        ],
      };

      const prodFiles = await web({ outDir: "./src/generated", devtools: false }).emitAppRouter(
        tree,
        { projectDir: scratch },
      );
      assert.equal(prodFiles.length, 1, "local image must be embedded as data URI without images/ files");
      const prodCode = String(prodFiles[0]!.content);
      assert.ok(!prodCode.includes("DRAKI_DEVTOOLS_MANIFEST_JSON"));
      assert.ok(!prodCode.includes('"draki-node-id"'));
      assert.ok(prodCode.includes("data:image/png;base64,"));
      assert.ok(prodCode.includes("https://draki.dev/banner.png"));

      const devFiles = await web({ outDir: "./src/generated", devtools: true }).emitAppRouter(
        tree,
        { projectDir: scratch },
      );
      assert.equal(devFiles.length, 1);
      const devCode = String(devFiles[0]!.content);
      assertValidRustSyntax(devCode);
      assert.ok(devCode.includes("pub const DRAKI_DEVTOOLS_MANIFEST_JSON: &str"));
      assert.ok(devCode.includes("pub fn devtools_manifest_json() -> &'static str"));
      assert.ok(devCode.includes('.data("draki-node-id"'));

      // Validate shortcut key identifier hygiene
      assert.throws(
        () =>
          emitWebShortcutBindingConst({
            keys: {
              raw: "Bad",
              ctrl: false,
              shift: false,
              alt: false,
              meta: false,
              cmd_or_ctrl: false,
              key: "KeyA); evil()" as never,
            },
            action: { kind: "theme_action", action: "toggle" },
          }),
        (err: unknown) =>
          err instanceof StaticEvalError && /Invalid Rust shortcut key/i.test(err.message),
      );

      // Unsafe Image static src checks with specific reason/prop assertions
      const badImageSrcCases: Array<{ src: string; reasonRe: RegExp }> = [
        { src: "javascript:alert(1)", reasonRe: /disallowed URL scheme "javascript:"/i },
        { src: "data:image/svg+xml;base64,PHN2Zy8+", reasonRe: /allowed raster MIME type/i },
        { src: "data:text/html;base64,PHNjcmlwdD4=", reasonRe: /allowed raster MIME type/i },
        { src: "data:image/png;base64,   ", reasonRe: /allowed raster MIME type/i },
      ];
      for (const { src: badSrc, reasonRe } of badImageSrcCases) {
        assert.throws(
          () =>
            emitWebNode(
              {
                tag: "Image",
                props: { src: { kind: "string", value: badSrc } },
                children: [],
              },
              { mode: { kind: "routed_page", pages: [] } },
            ),
          (err: unknown) =>
            err instanceof StaticEvalError &&
            err.tag === "Image" &&
            err.prop === "src" &&
            reasonRe.test(err.message),
          `Expected <Image src=${JSON.stringify(badSrc)}> to fail with ${reasonRe}`,
        );
      }

      // Valid base64 data: URI with whitespace is compacted to match draki-web-core sanitize_url
      const compactedImg = emitWebNode(
        {
          tag: "Image",
          props: { src: { kind: "string", value: "data:image/png;base64, iVBORw0K \n Ggo=" } },
          children: [],
        },
        { mode: { kind: "routed_page", pages: [] } },
      );
      assert.ok(compactedImg.includes('"data:image/png;base64,iVBORw0KGgo="'));

      assert.throws(
        () =>
          emitWebNode(
            {
              tag: "Image",
              props: { src: { kind: "image_asset", file_name: "evil.svg" } },
              children: [],
            },
            { mode: { kind: "routed_page", pages: [] } },
          ),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.tag === "Image" &&
          err.prop === "src" &&
          /unsupported or disallowed image MIME extension/i.test(err.message),
      );

      runIsolatedCargoProbe({
        probeName: "shortcuts-devtools-images",
        generatedRs: devCode,
        testBodyRs: [
          "#[cfg(test)]",
          "mod tests {",
          "    use draki_web_core::draki_runtime::shortcut::{KeyCode, Shortcut, ShortcutKeyEvent, ShortcutModifiers};",
          "    use crate::generated::{App, AppMessage, page_home};",
          "",
          "    fn cmd_or_ctrl() -> ShortcutModifiers {",
          "        #[cfg(target_os = \"macos\")]",
          "        { ShortcutModifiers::META }",
          "        #[cfg(not(target_os = \"macos\"))]",
          "        { ShortcutModifiers::CONTROL }",
          "    }",
          "",
          "    #[test]",
          "    fn shortcuts_devtools_manifest_and_embedded_images_work_end_to_end() {",
          "        let manifest = App::devtools_manifest_json();",
          '        assert!(manifest.contains("\\"engine\\":\\"web\\"") || manifest.contains("\\"engine\\": \\"web\\""));',
          '        assert!(manifest.contains("\\"pattern\\":\\"/\\"") || manifest.contains("\\"pattern\\": \\"/\\""));',
          '        assert!(manifest.contains("app/layout.tsx"), "expected layout entry in manifest: {manifest}");',
          '        assert!(manifest.contains("panel"), "expected parallel slot entry in manifest: {manifest}");',
          "",
          "        let mut driver = App::into_driver().unwrap();",
          "        let html = driver.html();",
          "        // Correlate every rendered data-draki-node-id directly against the DevTools manifest",
          '        let marker = "data-draki-node-id=\\"";',
          "        let mut found_ids = Vec::new();",
          "        let mut rest = html;",
          "        while let Some(idx) = rest.find(marker) {",
          "            let after = &rest[idx + marker.len()..];",
          "            let end = after.find('\"').expect(\"closing quote for data-draki-node-id\");",
          "            found_ids.push(&after[..end]);",
          "            rest = &after[end + 1..];",
          "        }",
          '        assert!(!found_ids.is_empty(), "expected devtools node ids in html");',
          "        for node_id in &found_ids {",
          '            assert!(manifest.contains(node_id), "rendered node id `{node_id}` missing from manifest");',
          "        }",
          '        assert!(html.contains("src=\\"data:image/png;base64,iVBORw0KGgo"), "expected embedded PNG data URI in html: {html}");',
          '        assert!(html.contains("src=\\"https://draki.dev/banner.png\\""));',
          "",
          "        let ev_k = ShortcutKeyEvent::new(Shortcut::new(cmd_or_ctrl(), KeyCode::KeyK), false, false);",
          "        assert!(!driver.shortcut_key(ev_k, true));",
          '        assert!(driver.text_content().contains("Count=0"));',
          "",
          "        // Repeat key event rejected when repeat == false",
          "        let ev_k_rep = ShortcutKeyEvent::new(Shortcut::new(cmd_or_ctrl(), KeyCode::KeyK), true, false);",
          "        assert!(!driver.shortcut_key(ev_k_rep, false));",
          '        assert!(driver.text_content().contains("Count=0"));',
          "",
          "        assert!(driver.shortcut_key(ev_k, false));",
          '        assert!(driver.text_content().contains("Count=1"));',
          "",
          "        // Repeat key event accepted when repeat == true (Alt+R)",
          "        let ev_r_rep = ShortcutKeyEvent::new(Shortcut::new(ShortcutModifiers::ALT, KeyCode::KeyR), true, false);",
          "        assert!(driver.shortcut_key(ev_r_rep, false));",
          '        assert!(driver.text_content().contains("Count=3"));',
          "",
          "        let ev_s = ShortcutKeyEvent::new(Shortcut::new(cmd_or_ctrl(), KeyCode::KeyS), false, false);",
          "        assert!(!driver.shortcut_key(ev_s, false));",
          "        driver.dispatch(AppMessage::PageHome(page_home::Message::ToggleArmed));",
          "        assert!(driver.shortcut_key(ev_s, false));",
          '        assert!(driver.text_content().contains("Count=13"));',
          "",
          "        driver.dispatch(AppMessage::PageHome(page_home::Message::ToggleModalOpen));",
          "        assert!(driver.shortcut_key(ev_k, false));",
          '        assert!(driver.text_content().contains("Count=113"));',
          "",
          "        let ev_esc = ShortcutKeyEvent::new(Shortcut::new(ShortcutModifiers::NONE, KeyCode::Escape), false, false);",
          "        assert!(driver.shortcut_key(ev_esc, true));",
          '        assert!(driver.text_content().contains("Modal=false"));',
          "",
          "        let ev_p = ShortcutKeyEvent::new(Shortcut::new(ShortcutModifiers::ALT, KeyCode::KeyP), false, false);",
          "        assert!(driver.shortcut_key(ev_p, false));",
          '        assert!(driver.text_content().contains("SlotHits=1"));',
          "        let ev_l = ShortcutKeyEvent::new(Shortcut::new(ShortcutModifiers::ALT, KeyCode::KeyL), false, false);",
          "        assert!(driver.shortcut_key(ev_l, false));",
          '        assert!(driver.text_content().contains("LayoutHits=1"));',
          "",
          "        // Boundary (not-found.tsx) shortcut fires on 404 route while page shortcut is inactive",
          '        driver.navigate("/no-such-route");',
          "        assert!(!driver.shortcut_key(ev_k, false));",
          "        let ev_n = ShortcutKeyEvent::new(Shortcut::new(ShortcutModifiers::ALT, KeyCode::KeyN), false, false);",
          "        assert!(driver.shortcut_key(ev_n, false));",
          '        assert!(driver.text_content().contains("NotFoundHits=1"));',
          "    }",
          "}",
        ].join("\n"),
      });
    } finally {
      clearRegisteredImages();
      rmSync(scratch, { recursive: true, force: true });
    }
  });
});
