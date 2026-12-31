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
  createContext,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  definePrimitive,
  dialog,
  focus,
  focusNext,
  focusPrevious,
  localImage,
  localLottie,
  notify,
  pluginEffect,
  runWithEvalContext,
  setActiveStylePlugin,
  snapToEnd,
  structSchema,
  useContext,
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
import { emitIrExpr } from "../src/emit/expr.ts";
import { emitWebShortcutBindingConst } from "../src/shortcuts_emit.ts";
import { clearRegisteredImages } from "../../core/src/images.ts";
import { clearRegisteredLotties } from "../../core/src/lottie/bake.ts";
import {
  FocusTrap,
  Landmark,
  LiveRegion,
  SkipLink,
  a11yProps,
} from "../../a11y/src/index.ts";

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
    assert.ok(escaped.includes("\\u{08}"), `expected \\u{08} in ${escaped}`);
    assert.ok(escaped.includes("\\u{0c}"), `expected \\u{0c} in ${escaped}`);
    assert.ok(escaped.includes("\\u{1b}"), `expected \\u{1b} in ${escaped}`);
    assert.ok(escaped.includes("\\u{01}"), `expected \\u{01} in ${escaped}`);
    assert.ok(escaped.includes("\\u{7f}"), `expected \\u{7f} in ${escaped}`);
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

  test("forwards node.attrs (data-testid, role, aria-*, a11yProps, Landmark, LiveRegion, FocusTrap, SkipLink) cleanly and skips internal audit sentinels", () => {
    const pageIr = runWithEvalContext({}, (ctx) => {
      const [expanded, setExpanded] = useUiState(false, "expanded");
      const [isDisabled, setIsDisabled] = useUiState(false, "isDisabled");
      const [trapOpen, setTrapOpen] = useUiState(true, "trapOpen");
      const [active, setActive] = useUiState(true, "active");

      const root = validateAndLowerNode(
        <Column class="gap-2">
          <SkipLink targetId="main-input" label="Jump to input" />
          <Landmark as="main" label="Main Workspace" description="Primary editing region">
            <Container
              data-testid="a11y-card"
              data-active={active}
              class="p-2 data-[active]:bg-blue-500"
              {...a11yProps({
                role: "heading",
                level: 2,
                tabIndex: -1,
                hidden: false,
                disabled: isDisabled,
                invalid: true,
                required: true,
                selected: true,
                checked: "mixed",
              })}
            >
              <Text>Card Title</Text>
            </Container>
            <Container
              data-testid="explicit-override"
              role="region"
              aria-label="Explicit Label"
              {...a11yProps({
                role: "group",
                label: "Fallback Label",
                tabIndex: 0,
              })}
            >
              <Text>Override Check</Text>
            </Container>
            <Button
              data-testid="toggle-btn"
              onClick={batch(setExpanded.toggle, setIsDisabled.toggle, setActive.toggle)}
              {...a11yProps({
                label: "Toggle panel",
                expanded,
              })}
            >
              Toggle
            </Button>
            <Input id="main-input" value="" placeholder="Type here" />
            <LiveRegion politeness="polite" label="Status updates">
              <Text>Ready</Text>
            </LiveRegion>
            <FocusTrap id="confirm-dialog" active={trapOpen} modal label="Confirm Action">
              <Button data-testid="close-trap" onClick={setTrapOpen(false)}>
                Close
              </Button>
            </FocusTrap>
          </Landmark>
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

    const generated = generateWebAppRs(
      {
        appDir: "/tmp/draki-web-a11y/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-web-a11y/app/page.tsx",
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
      "/tmp/draki-web-a11y/src/generated",
    );

    assertValidRustSyntax(generated);
    assert.ok(generated.includes('.test_id("a11y-card")'));
    assert.ok(generated.includes('.test_id("toggle-btn")'));
    assert.ok(generated.includes('.role("main")'));
    assert.ok(generated.includes('.aria("label", "Main Workspace")'));
    assert.ok(generated.includes('.aria("description", "Primary editing region")'));
    assert.ok(generated.includes('.aria("live", "polite")'));
    assert.ok(generated.includes('.aria("atomic", "true")'));
    assert.ok(generated.includes('.aria("modal", "true")'));
    assert.ok(generated.includes('.aria("level", "2")'));
    assert.ok(generated.includes('.attr("tabindex", "-1")'));
    assert.ok(!generated.includes("data-a11y-role-main"));
    assert.ok(!generated.includes("data-a11y-level-2"));
    assert.ok(!generated.includes("data-a11y-hidden-false"));
    assert.ok(!generated.includes("data-a11y-disabled-dynamic"));
    assert.ok(!generated.includes("data-a11y-tabindex-negative"));
    assert.ok(!generated.includes("data-a11y-tabindex-focusable"));

    runIsolatedCargoProbe({
      probeName: "a11y-attrs",
      generatedRs: generated,
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use crate::generated::App;",
        "",
        "    #[test]",
        "    fn a11y_attrs_and_test_ids_render_and_bridge_to_aria() {",
        "        let mut driver = App::into_driver().unwrap();",
        "        let html = driver.html();",
        '        assert!(!html.contains("data-a11y-role-"), "sentinel role flag leaked: {html}");',
        '        assert!(!html.contains("data-a11y-level-"), "sentinel level flag leaked: {html}");',
        '        assert!(!html.contains("-false=\\""), "sentinel -false flag leaked: {html}");',
        '        assert!(!html.contains("-dynamic=\\""), "sentinel -dynamic flag leaked: {html}");',
        '        assert!(!html.contains("data-a11y-tabindex-negative"), "sentinel negative flag leaked");',
        '        assert!(!html.contains("data-a11y-tabindex-focusable"), "sentinel focusable flag leaked");',
        "",
        '        let card = driver.find_by_test_id("a11y-card").expect("a11y-card testid");',
        '        assert_eq!(card.attrs.get("role").map(String::as_str), Some("heading"));',
        '        assert_eq!(card.attrs.get("aria-level").map(String::as_str), Some("2"));',
        '        assert_eq!(card.attrs.get("tabindex").map(String::as_str), Some("-1"));',
        '        assert_eq!(card.attrs.get("aria-hidden").map(String::as_str), Some("false"));',
        '        assert_eq!(card.attrs.get("aria-disabled").map(String::as_str), Some("false"));',
        '        assert_eq!(card.attrs.get("aria-invalid").map(String::as_str), Some("true"));',
        '        assert_eq!(card.attrs.get("aria-required").map(String::as_str), Some("true"));',
        '        assert_eq!(card.attrs.get("aria-selected").map(String::as_str), Some("true"));',
        '        assert_eq!(card.attrs.get("aria-checked").map(String::as_str), Some("mixed"));',
        '        assert_eq!(card.attrs.get("data-active").map(String::as_str), Some("true"));',
        "",
        '        let ov = driver.find_by_test_id("explicit-override").expect("override testid");',
        '        assert_eq!(ov.attrs.get("role").map(String::as_str), Some("region"));',
        '        assert_eq!(ov.attrs.get("aria-label").map(String::as_str), Some("Explicit Label"));',
        '        assert_eq!(ov.attrs.get("tabindex").map(String::as_str), Some("0"));',
        "",
        '        let mains = driver.find_by_role("main");',
        "        assert_eq!(mains.len(), 1);",
        '        assert_eq!(mains[0].attrs.get("aria-label").map(String::as_str), Some("Main Workspace"));',
        '        assert_eq!(mains[0].attrs.get("aria-description").map(String::as_str), Some("Primary editing region"));',
        "",
        '        let live = driver.find_by_role("status");',
        "        assert_eq!(live.len(), 1);",
        '        assert_eq!(live[0].attrs.get("aria-live").map(String::as_str), Some("polite"));',
        '        assert_eq!(live[0].attrs.get("aria-atomic").map(String::as_str), Some("true"));',
        "",
        '        let dialogs = driver.find_by_role("dialog");',
        "        assert_eq!(dialogs.len(), 1);",
        '        assert_eq!(dialogs[0].attrs.get("aria-modal").map(String::as_str), Some("true"));',
        '        assert_eq!(dialogs[0].attrs.get("aria-label").map(String::as_str), Some("Confirm Action"));',
        "",
        '        let toggle = driver.find_by_test_id("toggle-btn").expect("toggle-btn");',
        '        assert_eq!(toggle.attrs.get("aria-expanded").map(String::as_str), Some("false"));',
        '        assert!(driver.click("toggle-btn"));',
        '        let toggle_after = driver.find_by_test_id("toggle-btn").expect("toggle-btn");',
        '        assert_eq!(toggle_after.attrs.get("aria-expanded").map(String::as_str), Some("true"));',
        '        let card_after = driver.find_by_test_id("a11y-card").expect("a11y-card");',
        '        assert_eq!(card_after.attrs.get("aria-disabled").map(String::as_str), Some("true"));',
        "",
        "        // SkipLink click fires WebEffect::Focus(\"main-input\")",
        '        let skip = driver.find_by_role("link")[0].draki_id.clone();',
        "        assert!(driver.click(&skip));",
        '        assert_eq!(driver.focused_id(), Some("main-input"));',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("emits real SVG <QrCode> (default & sized), baked <Lottie> with tick() progression, and <Slider disabled>", () => {
    try {
      const animatedBoxLottie = localLottie({
        v: "5.7.4",
        fr: 10,
        ip: 0,
        op: 10,
        w: 100,
        h: 100,
        layers: [
          {
            ty: 4,
            ind: 1,
            ip: 0,
            op: 10,
            ks: {
              o: { a: 0, k: 100 },
              r: { a: 0, k: 0 },
              p: {
                a: 1,
                k: [
                  { t: 0, s: [20, 50, 0], e: [80, 50, 0] },
                  { t: 10, s: [80, 50, 0] },
                ],
              },
              a: { a: 0, k: [0, 0, 0] },
              s: { a: 0, k: [100, 100, 100] },
            },
            shapes: [
              {
                ty: "gr",
                it: [
                  { ty: "rc", p: { a: 0, k: [0, 0] }, s: { a: 0, k: [24, 24] }, r: { a: 0, k: 4 } },
                  { ty: "fl", c: { a: 0, k: [0.2, 0.5, 0.9, 1] }, o: { a: 0, k: 100 } },
                  {
                    ty: "st",
                    c: { a: 0, k: [0.1, 0.2, 0.4, 1] },
                    o: { a: 0, k: 100 },
                    w: { a: 0, k: 2 },
                    lc: 2,
                    lj: 2,
                  },
                ],
              },
            ],
          },
        ],
      });

      const pageIr = runWithEvalContext({}, (ctx) => {
        const [playing, setPlaying] = useUiState(true, "playing");
        const [level, setLevel] = useUiState(50, "level");
        const [locked, setLocked] = useUiState(true, "locked");

        const root = validateAndLowerNode(
          <Column class="gap-3">
            <QrCode data-testid="qr-default" value="https://draki.dev" />
            <QrCode data-testid="qr-cell" value="cell-sized" cellSize={6} />
            <QrCode data-testid="qr-total" value="total-sized" totalSize={180} />
            <Lottie
              data-testid="hero-lottie"
              src={animatedBoxLottie}
              loop={true}
              speed={2.0}
              playing={playing}
            />
            <Button data-testid="toggle-play" onClick={setPlaying.toggle}>
              Play/Pause
            </Button>
            <Button data-testid="toggle-lock" onClick={setLocked.toggle}>
              Lock
            </Button>
            <Slider
              data-testid="vol-slider"
              min={0}
              max={100}
              step={5}
              value={level}
              disabled={locked}
              onChange={setLevel}
            />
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

      const generated = generateWebAppRs(
        {
          appDir: "/tmp/draki-web-media/app",
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              segments: [],
              tsxPath: "/tmp/draki-web-media/app/page.tsx",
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
        "/tmp/draki-web-media/src/generated",
      );

      assertValidRustSyntax(generated);
      assert.ok(generated.includes("const LOTTIE_ASSET_0: draki_web_core::WebLottieSpec"));
      assert.ok(generated.includes("draki_web_core::lottie(draki_web_core::WebLottieProgram::new("));
      assert.ok(!generated.includes("[Animation]"));
      assert.ok(generated.includes("draki_web_core::qr_code("));
      assert.ok(generated.includes("draki_web_core::qr_code_with_size("));
      assert.ok(generated.includes("Some(6.0_f32), None"));
      assert.ok(generated.includes("None, Some(180.0_f32)"));
      assert.ok(generated.includes("draki_web_core::slider("));
      assert.ok(generated.includes(".disabled(state.locked)"));

      runIsolatedCargoProbe({
        probeName: "qr-lottie-slider",
        generatedRs: generated,
        testBodyRs: [
          "#[cfg(test)]",
          "mod tests {",
          "    use crate::generated::App;",
          "",
          "    #[test]",
          "    fn qr_svg_lottie_frames_and_disabled_slider_render_and_animate() {",
          "        let mut driver = App::into_driver().unwrap();",
          "        let html = driver.html();",
          '        assert!(!html.contains("[Animation]"), "stub should be gone");',
          '        assert!(html.contains("shape-rendering=\\"crispEdges\\""), "real QR SVG expected: {html}");',
          '        assert!(html.contains("width=\\"180\\""), "qr_code_with_size total_size=180 expected: {html}");',
          "",
          '        let qr_def = driver.find_by_test_id("qr-default").expect("qr-default");',
          '        assert_eq!(qr_def.tag, "svg");',
          '        assert_eq!(qr_def.attrs.get("data-widget").map(String::as_str), Some("qrcode"));',
          '        assert_eq!(qr_def.attrs.get("data-qr-value").map(String::as_str), Some("https://draki.dev"));',
          "",
          '        let qr_cell = driver.find_by_test_id("qr-cell").expect("qr-cell");',
          '        assert_eq!(qr_cell.tag, "svg");',
          '        assert_eq!(qr_cell.attrs.get("width").map(String::as_str), Some("174"));',
          '        assert_eq!(qr_cell.attrs.get("height").map(String::as_str), Some("174"));',
          "",
          '        let qr_total = driver.find_by_test_id("qr-total").expect("qr-total");',
          '        assert_eq!(qr_total.tag, "svg");',
          '        assert_eq!(qr_total.attrs.get("width").map(String::as_str), Some("180"));',
          '        assert_eq!(qr_total.attrs.get("height").map(String::as_str), Some("180"));',
          "",
          '        let lottie0 = driver.find_by_test_id("hero-lottie").expect("hero-lottie");',
          '        assert_eq!(lottie0.tag, "svg");',
          '        assert_eq!(lottie0.attrs.get("data-widget").map(String::as_str), Some("lottie"));',
          '        assert_eq!(lottie0.attrs.get("data-lottie-frame").map(String::as_str), Some("0"));',
          '        assert!(html.contains("<path d=\\"M"), "baked Lottie <path> expected");',
          '        assert!(driver.has_active_animations(), "playing Lottie should be active");',
          "",
          "        driver.tick(0.25);",
          '        let lottie1 = driver.find_by_test_id("hero-lottie").expect("hero-lottie after tick");',
          '        assert_eq!(lottie1.attrs.get("data-lottie-frame").map(String::as_str), Some("5"));',
          "",
          '        assert!(driver.click("toggle-play"));',
          '        assert!(!driver.has_active_animations(), "paused Lottie should not be active");',
          "",
          '        let slider = driver.find_by_test_id("vol-slider").expect("vol-slider");',
          '        assert_eq!(slider.attrs.get("disabled").map(String::as_str), Some("true"));',
          '        assert!(driver.click("toggle-lock"));',
          '        let slider_unlocked = driver.find_by_test_id("vol-slider").expect("vol-slider unlocked");',
          '        assert!(slider_unlocked.attrs.get("disabled").is_none());',
          "    }",
          "}",
        ].join("\n"),
      });
    } finally {
      clearRegisteredLotties();
    }
  });

  test("executes focus(), focusNext(), focusPrevious(), snapToEnd() WebEffects and <ScrollArea onScroll> on WebTestDriver", () => {
    const pageIr = runWithEvalContext({}, (ctx) => {
      const [scrollInt, setScrollInt] = useUiState(0, "scrollInt");
      const [scrollFloat, setScrollFloat] = useUiState(0.5, "scrollFloat");
      const [valA, setValA] = useUiState("", "valA");
      const [valB, setValB] = useUiState("", "valB");

      const root = validateAndLowerNode(
        <Column class="gap-2">
          <Input id="field-a" value={valA} onChange={setValA} placeholder="A" />
          <Input id="field-b" value={valB} onChange={setValB} placeholder="B" />
          <Button data-testid="btn-focus-a" onClick={focus("field-a")}>
            Focus A
          </Button>
          <Button data-testid="btn-focus-next" onClick={focusNext()}>
            Focus Next
          </Button>
          <Button data-testid="btn-focus-prev" onClick={focusPrevious()}>
            Focus Prev
          </Button>
          <Button data-testid="btn-snap-end" onClick={snapToEnd("feed-scroll")}>
            Snap End
          </Button>
          <ScrollArea id="feed-scroll" onScroll={setScrollInt}>
            <Text>IntScroll={scrollInt}</Text>
          </ScrollArea>
          <ScrollArea id="float-scroll" onScroll={setScrollFloat}>
            <Text>FloatScroll={scrollFloat}</Text>
          </ScrollArea>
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

    const generated = generateWebAppRs(
      {
        appDir: "/tmp/draki-web-effects/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-web-effects/app/page.tsx",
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
      "/tmp/draki-web-effects/src/generated",
    );

    assertValidRustSyntax(generated);
    assert.ok(generated.includes('draki_web_core::WebEffect::Focus("field-a".to_string())'));
    assert.ok(generated.includes("draki_web_core::WebEffect::FocusNext"));
    assert.ok(generated.includes("draki_web_core::WebEffect::FocusPrevious"));
    assert.ok(generated.includes('draki_web_core::WebEffect::SnapToEnd("feed-scroll".to_string())'));
    assert.ok(generated.includes(".on_scroll("));
    assert.ok(generated.includes("__v.round() as i32"));

    runIsolatedCargoProbe({
      probeName: "focus-scroll-effects",
      generatedRs: generated,
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use crate::generated::App;",
        "",
        "    #[test]",
        "    fn focus_snap_and_scroll_callbacks_work_end_to_end() {",
        "        let mut driver = App::into_driver().unwrap();",
        "        assert_eq!(driver.focused_id(), None);",
        '        assert!(driver.click("btn-focus-a"));',
        '        assert_eq!(driver.focused_id(), Some("field-a"));',
        "",
        '        assert!(driver.click("btn-focus-next"));',
        '        assert_eq!(driver.focused_id(), Some("field-b"));',
        "",
        '        assert!(driver.click("btn-focus-prev"));',
        '        assert_eq!(driver.focused_id(), Some("field-a"));',
        "",
        '        assert!(driver.click("btn-snap-end"));',
        '        assert_eq!(driver.last_snapped_to_end(), Some("feed-scroll"));',
        "",
        '        assert!(driver.scroll("feed-scroll", 128.7));',
        '        assert!(driver.text_content().contains("IntScroll=129"), "txt={}", driver.text_content());',
        '        assert!(driver.scroll("float-scroll", 42.5));',
        '        assert!(driver.text_content().contains("FloatScroll=42.5"), "txt={}", driver.text_content());',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("compiles and executes reusable components, context, Vec<Struct>, nested <For>, per-item useUiState, dynamic set_expr, composable batch(), NumExpr arithmetic, and virtual plugin helpers", () => {
    const projectDir = "/tmp/draki-web-wave2-full";

    const BadgeThemeCtx = createContext("slate");

    function CounterCard({ title, testPrefix }: { title: string; testPrefix: string }) {
      const [hits, setHits] = useUiState(0, "hits");
      const badgeTheme = useContext(BadgeThemeCtx);
      return (
        <Container data-testid={`${testPrefix}-card`} data-theme-badge={badgeTheme}>
          <Text>
            {title}:{badgeTheme}:{hits}
          </Text>
          <Button data-testid={`${testPrefix}-inc`} onClick={setHits.inc(1)}>
            +1
          </Button>
        </Container>
      );
    }

    const VirtualTestBox = definePrimitive<{
      id: string;
      items: unknown;
      offset: unknown;
      onScroll?: unknown;
      children?: unknown;
    }>({
      tag: "VirtualTestBox",
      allowedProps: new Set(["id", "items", "offset", "on_scroll"]),
      lowerProps(rawProps, props, ctx) {
        const consumed = new Set<string>();
        props.id = ctx.lowerValue("id", rawProps.id);
        consumed.add("id");
        props.items = ctx.lowerValue("items", rawProps.items);
        consumed.add("items");
        props.offset = ctx.lowerValue("offset", rawProps.offset);
        consumed.add("offset");
        if (rawProps.onScroll !== undefined) {
          props.on_scroll = ctx.lowerEventHandler("onScroll", rawProps.onScroll);
          consumed.add("onScroll");
        }
        return consumed;
      },
    });

    const mockVirtualPlugin: CompilerPlugin = {
      name: "@mock/web-virtual-helpers",
      emitters: {
        web(node, helpers) {
          if (node.tag !== "VirtualTestBox") return undefined;
          assert.equal(typeof helpers.emitLoopChild, "function");
          assert.equal(typeof helpers.emitFloatExpr, "function");
          assert.equal(typeof helpers.emitItemsSliceExpr, "function");
          const id = helpers.emitStringRefExpr(node.props.id, `"vlist"`);
          const itemsSlice = helpers.emitItemsSliceExpr!(node.props.items!);
          const offsetExpr = helpers.emitFloatExpr!(node.props.offset, "0.0_f32");
          const scrollVal = node.props.on_scroll;
          let scrollPayload = "__y";
          if (scrollVal?.kind === "local_setter") {
            const decl = helpers.getLocalSetterDecl(scrollVal.field);
            if (decl?.kind === "int") scrollPayload = "__y.round() as i32";
          }
          const scrollCb = scrollVal
            ? helpers.emitEventCallback({
                val: scrollVal,
                tag: node.tag,
                propName: "onScroll",
                eventParam: "__y",
                eventType: "f32",
                payloadExpr: scrollPayload,
              })
            : "move |_: f32| AppMessage::Noop";
          const templateChild = node.children[0];
          assert.ok(templateChild && templateChild.kind === "node");
          const idxVar =
            node.props.index_var?.kind === "string" ? node.props.index_var.value : "index";
          const itemVar =
            node.props.item_var?.kind === "string" ? node.props.item_var.value : "item";
          const bodyExpr = helpers.emitLoopChild!(templateChild.node, {
            indexVar: idxVar,
            itemOwned: false,
          });
          return `crate::mock_virtual_list(${id}, ${itemsSlice}, ${offsetExpr}, ${scrollCb}, |${itemVar}, ${idxVar}| ${bodyExpr})`;
        },
      },
    };

    const contract: RustContractSpec = {
      rsPath: `${projectDir}/app/page.rs`,
      genTsPath: `${projectDir}/app/.draki/page.gen.ts`,
      structName: "BoardModel",
      messageName: "Message",
      hasNewConstructor: false,
      enums: [],
      structs: [
        {
          name: "Project",
          fields: [
            { name: "name", rustType: "String", tsType: "string" },
            { name: "active", rustType: "bool", tsType: "boolean" },
            { name: "score", rustType: "i32", tsType: "number" },
            { name: "tags", rustType: "Vec<String>", tsType: "readonly string[]" },
          ],
        },
      ],
      fields: [
        { name: "commits", rustType: "i32", tsType: "number", autoSet: false, autoToggle: false },
        {
          name: "projects",
          rustType: "Vec<Project>",
          tsType: "readonly Project[]",
          autoSet: false,
          autoToggle: false,
        },
      ],
      methods: [{ name: "bump_commits", kind: "action", params: [], onMount: false }],
    };

    const homeIr = runWithEvalContext({}, (ctx) => {
      const route = useRoute();
      const theme = useTheme();
      const model = createContractModelProxy<any>({
        structs: {
          Project: {
            name: "str",
            active: "bool",
            score: "num",
            tags: "list_str",
          },
        },
        fields: {
          commits: "num",
          projects: { listStruct: "Project" },
        },
        getters: {},
      });
      const bumpCommits = createContractAction("BumpCommits");

      const [selectedName, setSelectedName] = useUiState("none", "selectedName");
      const [calcVal, setCalcVal] = useUiState(10, "calcVal");
      const [flag, setFlag] = useUiState(false, "flag");
      const [batchClicks, setBatchClicks] = useUiState(0, "batchClicks");
      const [vOffset, setVOffset] = useUiState(0.5, "vOffset");

      const activeProjects = model.projects.filter((p: any) => p.active);
      const projectNames = model.projects.map((p: any) => p.name);

      const root = validateAndLowerNode(
        <Column class="gap-3">
          <BadgeThemeCtx.Provider value="emerald">
            <CounterCard title="Alpha" testPrefix="card-a" />
          </BadgeThemeCtx.Provider>
          <BadgeThemeCtx.Provider value="amber">
            <CounterCard title="Beta" testPrefix="card-b" />
          </BadgeThemeCtx.Provider>

          <Text>
            Arith: add={calcVal.add(5)} sub={calcVal.sub(3)} mul={calcVal.mul(2)} div=
            {calcVal.div(4)} rem={calcVal.rem(3)} div0={calcVal.div(0)}
          </Text>
          <Text>
            Selected={selectedName} Calc={calcVal} Flag={flag} Commits={model.commits} Batch=
            {batchClicks} VOff={vOffset}
          </Text>
          <Button data-testid="btn-calc-add" onClick={setCalcVal(calcVal.add(5))}>
            Add5
          </Button>
          <Button data-testid="btn-flag-flip" onClick={setFlag(flag.not())}>
            FlipFlag
          </Button>

          <Button
            data-testid="btn-theme-batch"
            onClick={batch(bumpCommits, setBatchClicks.inc(1), theme.toggle)}
          >
            ThemeBatch
          </Button>
          <Button
            data-testid="btn-nav-batch"
            onClick={batch(bumpCommits, setBatchClicks.inc(1), theme.setLight, route.push("/done"))}
          >
            NavBatch
          </Button>

          {model.projects.each((project: any, pIdx: any) => {
            const [expanded, setExpanded] = useUiState(false, "expanded");
            const [likes, setLikes] = useUiState(0, "likes");
            const [rating, setRating] = useUiState(1.5, "rating");
            const [status, setStatus] = useUiState("todo", "status");
            const [note, setNote] = useUiState("", "note");
            const [customTags, setCustomTags] = useUiState([] as string[], "customTags");

            return (
              <Container data-testid={project.name}>
                <Text>
                  Proj[{pIdx}]={project.name} Score={project.score.add(100)} Exp={expanded} Likes=
                  {likes} Rate={rating} Status={status} Note={note}
                </Text>
                <Button data-testid={project.name.concat("-exp")} onClick={setExpanded.toggle}>
                  ToggleExp
                </Button>
                <Button data-testid={project.name.concat("-like")} onClick={setLikes.inc(1)}>
                  Like
                </Button>
                <Button data-testid={project.name.concat("-unlike")} onClick={setLikes.dec(1)}>
                  Unlike
                </Button>
                <Button data-testid={project.name.concat("-rate")} onClick={setRating.inc(0.5)}>
                  RateUp
                </Button>
                <Button
                  data-testid={project.name.concat("-cycle")}
                  onClick={setStatus.cycle(["todo", "doing", "done"])}
                >
                  CycleStatus
                </Button>
                <Button
                  data-testid={project.name.concat("-note-copy")}
                  onClick={clipboard.write(note)}
                >
                  CopyNote
                </Button>
                <Button
                  data-testid={project.name.concat("-pick")}
                  onClick={setSelectedName(project.name)}
                >
                  Pick
                </Button>
                <Input
                  data-testid={project.name.concat("-note")}
                  value={note}
                  onChange={setNote}
                  placeholder="Note"
                />
                <Button
                  data-testid={project.name.concat("-add-tag")}
                  onClick={batch(setCustomTags.push(note), setNote.clear)}
                >
                  AddTag
                </Button>
                <Button
                  data-testid={project.name.concat("-push-lit")}
                  onClick={setCustomTags.push("pinned")}
                >
                  PinTag
                </Button>
                <Button
                  data-testid={project.name.concat("-clear-tags")}
                  onClick={setCustomTags.clear}
                >
                  ClearTags
                </Button>
                {project.tags.each((tag: any, tIdx: any) => (
                  <Text>
                    Tag[{pIdx}.{tIdx}]={tag}
                  </Text>
                ))}
                {customTags.each((ct: any, ctIdx: any) => (
                  <Row>
                    <Text>
                      CTag[{pIdx}.{ctIdx}]={ct}
                    </Text>
                    <Button
                      data-testid={project.name.concat("-rm-tag-").concat(ct)}
                      onClick={setCustomTags.removeAt(ctIdx)}
                    >
                      Rm
                    </Button>
                  </Row>
                ))}
              </Container>
            );
          })}

          <Text>ActiveCount={activeProjects.len()}</Text>
          {projectNames.each((n: any) => (
            <Text>MappedName={n}</Text>
          ))}

          <VirtualTestBox
            id="v-projects"
            items={model.projects}
            offset={vOffset}
            onScroll={setVOffset}
          >
            <Text>VItem</Text>
          </VirtualTestBox>
          <VirtualTestBox id="v-active" items={activeProjects} offset={12}>
            <Text>VActive</Text>
          </VirtualTestBox>
        </Column>,
      );

      for (const ch of root.children) {
        if (ch.kind === "node" && ch.node.tag === "VirtualTestBox") {
          const prefix =
            ch.node.props.id?.kind === "string" && ch.node.props.id.value === "v-active"
              ? "VA["
              : "V[";
          ch.node.children = [
            {
              kind: "node",
              node: {
                tag: "Text",
                props: {},
                children: [
                  { kind: "text", value: prefix },
                  { kind: "loop_index", var_name: "index" },
                  { kind: "text", value: "]=" },
                  { kind: "loop_item", var_name: "item", path: ["name"] },
                ],
              },
            },
          ];
        }
      }

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const doneIr = runWithEvalContext({}, () => {
      const route = useRoute();
      const theme = useTheme();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/done/page.tsx",
        local_states: [],
        root: validateAndLowerNode(
          <Column>
            <Text>DonePage Theme={theme.current}</Text>
            <Button
              data-testid="btn-stateless-batch"
              onClick={batch(route.setLoading(true), theme.setDark)}
            >
              StatelessBatch
            </Button>
          </Column>,
        ),
      };
    });

    const generated = withCompilerPlugins([mockVirtualPlugin], () =>
      generateWebAppRs(
        {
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
              ir: homeIr,
            },
            {
              segments: [{ kind: "static", name: "done" }],
              tsxPath: `${projectDir}/app/done/page.tsx`,
              variantName: "Done",
              moduleName: "page_done",
              appMsgVariant: "PageDone",
              viewFnName: "view_page_done",
              params: [],
              layoutIndices: [],
              ir: doneIr,
            },
          ],
        },
        `${projectDir}/src/generated`,
      ),
    );

    assertValidRustSyntax(generated);
    assert.ok(generated.includes("std::collections::HashMap<usize, bool>"));
    assert.ok(generated.includes("std::collections::HashMap<usize, i32>"));
    assert.ok(generated.includes("std::collections::HashMap<usize, String>"));
    assert.ok(generated.includes("std::collections::HashMap<usize, Vec<String>>"));
    assert.ok(generated.includes("for (index_1, item_1) in (item.tags.iter()).enumerate()"));
    assert.ok(generated.includes("AppMessage::Batch(vec!["));
    assert.ok(generated.includes("draki_ops::num_add("));
    assert.ok(generated.includes("draki_ops::num_sub("));
    assert.ok(generated.includes("draki_ops::num_mul("));
    assert.ok(generated.includes("draki_ops::num_div("));
    assert.ok(generated.includes("draki_ops::num_rem("));
    assert.ok(generated.includes('crate::mock_virtual_list("v-projects"'));
    assert.ok(generated.includes('crate::mock_virtual_list("v-active"'));

    runIsolatedCargoProbe({
      probeName: "wave2-full-features",
      generatedRs: generated,
      extraFiles: {
        "app/page.rs": [
          "#[derive(Debug, Clone)]",
          "pub struct Project {",
          "    pub name: String,",
          "    pub active: bool,",
          "    pub score: i32,",
          "    pub tags: Vec<String>,",
          "}",
          "",
          "#[derive(Debug)]",
          "pub struct BoardModel {",
          "    pub commits: i32,",
          "    pub projects: Vec<Project>,",
          "}",
          "",
          "impl Default for BoardModel {",
          "    fn default() -> Self {",
          "        Self {",
          "            commits: 0,",
          "            projects: vec![",
          "                Project {",
          '                    name: "Alpha".to_string(),',
          "                    active: true,",
          "                    score: 10,",
          '                    tags: vec!["rust".to_string(), "wasm".to_string()],',
          "                },",
          "                Project {",
          '                    name: "Beta".to_string(),',
          "                    active: false,",
          "                    score: 25,",
          '                    tags: vec!["ui".to_string()],',
          "                },",
          "            ],",
          "        }",
          "    }",
          "}",
          "",
          "impl BoardModel {",
          "    pub fn bump_commits(&mut self) { self.commits += 1; }",
          "}",
        ].join("\n"),
      },
      testBodyRs: [
        "pub fn mock_virtual_list<T, M: 'static>(",
        "    id: &str,",
        "    items: &[T],",
        "    offset: f32,",
        "    on_scroll: impl Fn(f32) -> M + 'static,",
        "    mut render_item: impl FnMut(&T, usize) -> draki_web_core::WebNode<M>,",
        ") -> draki_web_core::WebNode<M> {",
        "    let children: Vec<_> = items",
        "        .iter()",
        "        .enumerate()",
        "        .map(|(i, it)| render_item(it, i))",
        "        .collect();",
        "    draki_web_core::scroll_area(draki_web_core::column(children))",
        "        .id(id)",
        '        .data("virtual-offset", format!("{offset:.1}"))',
        "        .on_scroll(on_scroll)",
        "}",
        "",
        "#[cfg(test)]",
        "mod tests {",
        "    use crate::generated::App;",
        "    use draki_web_core::draki_runtime::ThemeMode;",
        "",
        "    #[test]",
        "    fn wave2_reusability_structs_nested_for_scoped_state_set_expr_batch_arith_virtual_all_work() {",
        "        let mut driver = App::into_driver().unwrap();",
        "        let txt = driver.text_content();",
        "",
        "        // Reusable components + Context",
        '        assert!(txt.contains("Alpha:emerald:0"), "txt={txt}");',
        '        assert!(txt.contains("Beta:amber:0"), "txt={txt}");',
        '        assert!(driver.click("card-a-inc"));',
        '        assert!(driver.text_content().contains("Alpha:emerald:1"));',
        '        assert!(driver.text_content().contains("Beta:amber:0"), "card B state must stay independent");',
        "",
        "        // NumExpr arithmetic & zero-divisor safety",
        '        assert!(driver.text_content().contains("Arith: add=15 sub=7 mul=20 div=2.5 rem=1 div0=0"), "txt={}", driver.text_content());',
        "",
        "        // Dynamic set_expr on int & bool",
        '        assert!(driver.click("btn-calc-add"));',
        '        assert!(driver.text_content().contains("Calc=15"));',
        '        assert!(driver.click("btn-flag-flip"));',
        '        assert!(driver.text_content().contains("Flag=true"));',
        "",
        "        // Struct list + nested <For> + mapped names + active count",
        '        assert!(driver.text_content().contains("Proj[0]=Alpha Score=110 Exp=false Likes=0 Rate=1.5 Status=todo"));',
        '        assert!(driver.text_content().contains("Proj[1]=Beta Score=125 Exp=false Likes=0 Rate=1.5 Status=todo"));',
        '        assert!(driver.text_content().contains("Tag[0.0]=rust"));',
        '        assert!(driver.text_content().contains("Tag[0.1]=wasm"));',
        '        assert!(driver.text_content().contains("Tag[1.0]=ui"));',
        '        assert!(driver.text_content().contains("ActiveCount=1"));',
        '        assert!(driver.text_content().contains("MappedName=Alpha"));',
        '        assert!(driver.text_content().contains("MappedName=Beta"));',
        "",
        "        // Loop-scoped per-item useUiState independence (row 0 vs row 1)",
        '        assert!(driver.click("Alpha-exp"));',
        '        assert!(driver.click("Alpha-like"));',
        '        assert!(driver.click("Alpha-like"));',
        '        assert!(driver.click("Alpha-unlike"));',
        '        assert!(driver.click("Alpha-rate"));',
        '        assert!(driver.click("Alpha-cycle"));',
        '        assert!(driver.text_content().contains("Proj[0]=Alpha Score=110 Exp=true Likes=1 Rate=2 Status=doing"));',
        '        assert!(driver.text_content().contains("Proj[1]=Beta Score=125 Exp=false Likes=0 Rate=1.5 Status=todo"));',
        "",
        "        // Dynamic set_expr reading struct field from <For>",
        '        assert!(driver.click("Beta-pick"));',
        '        assert!(driver.text_content().contains("Selected=Beta"));',
        "",
        "        // Loop-scoped local_setter (<Input>) + push_from + clear_string + push_literal + nested removeAt + clear_list",
        '        assert!(driver.input("Alpha-note", "  urgent  "));',
        '        assert!(driver.click("Alpha-note-copy"));',
        '        assert!(driver.click("Alpha-add-tag"));',
        '        assert!(driver.text_content().contains("CTag[0.0]=urgent"));',
        '        assert!(driver.click("Alpha-push-lit"));',
        '        assert!(driver.text_content().contains("CTag[0.1]=pinned"));',
        '        assert!(driver.click("Alpha-rm-tag-urgent"));',
        '        assert!(!driver.text_content().contains("urgent"));',
        '        assert!(driver.text_content().contains("CTag[0.0]=pinned"));',
        '        assert!(driver.click("Alpha-clear-tags"));',
        '        assert!(!driver.text_content().contains("CTag[0.0]=pinned"));',
        "",
        "        // Virtual plugin helpers (emitItemsSliceExpr + emitFloatExpr + emitLoopChild + onScroll)",
        '        assert!(driver.text_content().contains("V[0]=Alpha"));',
        '        assert!(driver.text_content().contains("V[1]=Beta"));',
        '        assert!(driver.text_content().contains("VA[0]=Alpha"));',
        '        assert!(!driver.text_content().contains("VA[1]="), "inactive Beta must be filtered out of v-active");',
        '        let v_active = driver.find_by_id("v-active").expect("v-active container");',
        '        assert_eq!(v_active.attrs.get("data-virtual-offset").map(String::as_str), Some("12.0"));',
        '        assert!(driver.scroll("v-projects", 64.5));',
        '        assert!(driver.text_content().contains("VOff=64.5"));',
        '        assert!(driver.html().contains("data-virtual-offset=\\"64.5\\""));',
        "",
        "        // Composable batch() mixing contract + UI + theme.toggle (staying on page)",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Dark);",
        '        assert!(driver.click("btn-theme-batch"));',
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Light);",
        '        assert!(driver.text_content().contains("Commits=1 Batch=1"));',
        "",
        "        // Composable batch() mixing contract + UI + theme + route.push(\"/done\")",
        '        assert!(driver.click("btn-nav-batch"));',
        '        assert_eq!(driver.app().state.router.pathname(), "/done");',
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Light);",
        '        assert!(driver.text_content().contains("DonePage Theme=light"));',
        "",
        "        // Stateless route composable batch(route.setLoading(true), theme.setDark)",
        '        assert!(driver.click("btn-stateless-batch"));',
        "        assert!(driver.app().state.router.is_loading());",
        "        assert_eq!(driver.app().state.theme_mode, ThemeMode::Dark);",
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("emits, compiles, and executes disabled controls, searchable ComboBox, rich Tooltip, keyed <For> + scoped_by_key, struct/struct_list useUiState, and dynamic inline styles on WebTestDriver", () => {
    const projectDir = "/tmp/draki-web-wave2-upgrades";

    const homeIr = runWithEvalContext({}, (ctx) => {
      // 1. Controls + searchable ComboBox + rich Tooltip
      const [locked, setLocked] = useUiState(false, "locked");
      const [lang, setLang] = useUiState("Rust", "lang");
      const [lastQuery, setLastQuery] = useUiState("", "lastQuery");
      const [themePick, setThemePick] = useUiState("Light", "themePick");

      // 2. Pure-TSX struct useUiState
      const [draft, setDraft] = useUiState("Grace", "draft");
      const [otherTags] = useUiState(["zig", "c"] as const, "otherTags");
      const [profile, setProfile] = useUiState(
        {
          fullName: "Ada",
          age: 32,
          rating: 4.5,
          isActive: true,
          tags: ["rust"] as const,
        },
        "profile",
      );

      // 3. Pure-TSX struct_list useUiState + keyed <For> + scoped_by_key state
      const [selectedIdx, setSelectedIdx] = useUiState(0, "selectedIdx");
      const [todos, setTodos] = useUiState(
        [
          { id: 101, title: "Alpha", done: false, weight: 1 },
          { id: 202, title: "Beta", done: true, weight: 2.5 },
        ],
        "todos",
      );

      // 4. Dynamic inline styles (all 15 props)
      const [boxW, setBoxW] = useUiState(200, "boxW");
      const [boxH, setBoxH] = useUiState(100, "boxH");
      const [minW] = useUiState(80, "minW");
      const [maxW] = useUiState(400, "maxW");
      const [minH] = useUiState(40, "minH");
      const [maxH] = useUiState(300, "maxH");
      const [alpha, setAlpha] = useUiState(0.75, "alpha");
      const [rad, setRad] = useUiState(12, "rad");
      const [bw, setBw] = useUiState(2, "bw");
      const [pad, setPad] = useUiState(16, "pad");
      const [sp, setSp] = useUiState(8, "sp");
      const [fs, setFs] = useUiState(18, "fs");
      const [bgHex, setBgHex] = useUiState("#111827", "bgHex");
      const [bcHex] = useUiState("#3b82f6", "bcHex");

      const activeTodos = todos.filter((t) => t.done.not());
      const todoTitles = todos.map((t) => t.title);
      const doneCount = todos.count((t) => t.done);
      const hasDone = todos.any((t) => t.done);
      const allDone = todos.all((t) => t.done);
      const has101 = todos.find((t) => t.id.eq(101)).isSome();

      const root = validateAndLowerNode(
        <Column style={{ gap: sp, padding: pad }} data-testid="dyn-stack">
          {/* --- Section 1: Controls, ComboBox search, Rich Tooltip --- */}
          <Text>
            Controls: Locked={locked} Lang={lang} Query={lastQuery} Theme={themePick}
          </Text>
          <Button data-testid="toggle-lock" onClick={setLocked.toggle}>
            ToggleLock
          </Button>
          <Select
            data-testid="theme-select"
            options={["Light", "Dark"]}
            value={themePick}
            onChange={setThemePick}
            disabled={locked}
          />
          <ComboBox
            data-testid="lang-cb"
            options={["Rust", "TypeScript", "Python", "Scala"]}
            value={lang}
            placeholder="Search languages..."
            disabled={locked}
            onSelect={setLang}
            onQueryChange={setLastQuery}
          />
          <Radio
            data-testid="theme-radio-dark"
            label="Dark"
            value="Dark"
            selected={themePick}
            onSelect={setThemePick}
            disabled={locked}
          />
          <Tooltip
            data-testid="rich-tip"
            position="bottom"
            delay={250}
            content={
              <Column>
                <Text>Save Draft</Text>
                <Text>Cmd+S</Text>
              </Column>
            }
          >
            <Button data-testid="rich-tip-trigger" onClick={setLocked.toggle}>
              RichTrigger
            </Button>
          </Tooltip>
          <Tooltip data-testid="delayed-tip" position="right" delay={150} content="Quick hint">
            <Text>DelayedTarget</Text>
          </Tooltip>
          <Tooltip data-testid="legacy-tip" content="Plain tip">
            <Text>LegacyTarget</Text>
          </Tooltip>

          {/* --- Section 2: Pure-TSX struct useUiState --- */}
          <Text>
            Profile: Name={profile.fullName} Age={profile.age} Rating={profile.rating} Active=
            {profile.isActive} TagsLen={profile.tags.len()}
          </Text>
          <For each={profile.tags}>{(t) => <Text>PTag={t}</Text>}</For>
          <Input data-testid="draft-input" value={draft} onChange={setDraft} placeholder="Draft" />
          <Button data-testid="prof-lit-name" onClick={setProfile.setField("fullName", "Linus")}>
            LitName
          </Button>
          <Button data-testid="prof-sym-name" onClick={setProfile.setField("fullName", draft)}>
            SymName
          </Button>
          <Button
            data-testid="prof-inc-age"
            onClick={setProfile.setField("age", profile.age.add(1))}
          >
            IncAge
          </Button>
          <Button data-testid="prof-set-rating" onClick={setProfile.setField("rating", 5.0)}>
            SetRating
          </Button>
          <Button
            data-testid="prof-lit-tags"
            onClick={setProfile.setField("tags", ["rust", "wasm"])}
          >
            LitTags
          </Button>
          <Button data-testid="prof-sym-tags" onClick={setProfile.setField("tags", otherTags)}>
            SymTags
          </Button>
          <Button data-testid="prof-toggle-active" onClick={setProfile.toggleField("isActive")}>
            ToggleActive
          </Button>
          <Button data-testid="prof-reset" onClick={setProfile.reset}>
            ResetProfile
          </Button>

          {/* --- Section 3: struct_list + keyed <For> + scoped_by_key --- */}
          <Text>
            TodosStats: Len={todos.len()} Active={activeTodos.len()} Done={doneCount} Any={hasDone}{" "}
            All={allDone} Has101={has101}
          </Text>
          <For each={todoTitles}>{(title) => <Text>TitleItem={title}</Text>}</For>
          <Button
            data-testid="todos-push"
            onClick={setTodos.push({
              id: todos.len().add(301),
              title: draft,
              done: false,
              weight: 1.5,
            })}
          >
            PushTodo
          </Button>
          <Button
            data-testid="todos-update0"
            onClick={setTodos.updateAt(0, { title: "AlphaEdited", weight: 3.5 })}
          >
            Update0
          </Button>
          <Button data-testid="todos-sel1" onClick={setSelectedIdx(1)}>
            Sel1
          </Button>
          <Button
            data-testid="todos-toggle-sel"
            onClick={setTodos.toggleAt(selectedIdx, "done")}
          >
            ToggleSel
          </Button>
          <Button data-testid="todos-rm0" onClick={setTodos.removeAt(0)}>
            Rm0
          </Button>
          <Button data-testid="todos-rm-sel" onClick={setTodos.removeAt(selectedIdx)}>
            RmSel
          </Button>
          <Button data-testid="todos-clear" onClick={setTodos.clear}>
            ClearTodos
          </Button>
          <Button data-testid="todos-reset" onClick={setTodos.reset}>
            ResetTodos
          </Button>

          <For each={todos} key={(t) => t.id}>
            {(todo, idx) => {
              const [expanded, setExpanded] = useUiState(false, "expanded");
              const [votes, setVotes] = useUiState(0, "votes");
              const [note, setNote] = useUiState("", "note");
              const [rowTags, setRowTags] = useUiState([] as string[], "rowTags");
              const [meta, setMeta] = useUiState({ pinned: false, label: "init" }, "meta");
              const [cards, setCards] = useUiState([{ cid: 1, ok: false }], "cards");

              return (
                <Column>
                  <Text>
                    Row[{idx}]#{todo.id}={todo.title} Done={todo.done} W={todo.weight} Exp=
                    {expanded} Votes={votes} Note={note} NoteUp={note.toUpper()} NoteUp2=
                    {note.toUpper()} Pin={meta.pinned} MetaLbl={meta.label} Cards={cards.len()}
                  </Text>
                  <Button
                    data-testid={todo.title.concat("-exp")}
                    onClick={setExpanded.toggle}
                  >
                    Exp
                  </Button>
                  <Button
                    data-testid={todo.title.concat("-vote")}
                    onClick={setVotes.inc(3)}
                  >
                    Vote
                  </Button>
                  <Input
                    data-testid={todo.title.concat("-note")}
                    value={note}
                    onChange={setNote}
                    placeholder="Note"
                  />
                  <Button
                    data-testid={todo.title.concat("-add-tag")}
                    onClick={batch(setRowTags.push(note), setRowTags.push("fixed"))}
                  >
                    AddTag
                  </Button>
                  <Button
                    data-testid={todo.title.concat("-rm-tag0")}
                    onClick={setRowTags.removeAt(0)}
                  >
                    RmTag0
                  </Button>
                  <Button
                    data-testid={todo.title.concat("-pin")}
                    onClick={batch(
                      setMeta.toggleField("pinned"),
                      setMeta.setField("label", "saved"),
                    )}
                  >
                    Pin
                  </Button>
                  <Button
                    data-testid={todo.title.concat("-add-card")}
                    onClick={setCards.push({ cid: 2, ok: true })}
                  >
                    AddCard
                  </Button>
                  <Button
                    data-testid={todo.title.concat("-toggle-done")}
                    onClick={setTodos.toggleAt(idx, "done")}
                  >
                    ToggleRowDone
                  </Button>
                  <Button
                    data-testid={todo.title.concat("-rm-row")}
                    onClick={setTodos.removeAt(idx)}
                  >
                    RmRow
                  </Button>
                  <For each={rowTags}>
                    {(rt) => (
                      <Text>
                        RowTag[{todo.id}]={rt}
                      </Text>
                    )}
                  </For>
                </Column>
              );
            }}
          </For>

          {/* --- Section 4: Dynamic inline styles --- */}
          <Container
            data-testid="dyn-box"
            class="bg-white dark:bg-zinc-900"
            style={{
              width: boxW,
              height: boxH,
              minWidth: minW,
              maxWidth: maxW,
              minHeight: minH,
              maxHeight: maxH,
              opacity: alpha,
              borderRadius: rad,
              borderWidth: bw,
              backgroundColor: bgHex,
              color: profile.isActive.select("#22c55e", "#ef4444"),
              borderColor: bcHex,
            }}
          >
            <Text data-testid="dyn-text" style={{ fontSize: fs }}>
              DynamicBox
            </Text>
          </Container>
          <Button
            data-testid="dyn-mutate"
            onClick={batch(
              setBoxW(320),
              setBoxH(180),
              setAlpha(0.5),
              setRad(24),
              setBw(4),
              setPad(24),
              setSp(12),
              setFs(22),
              setBgHex("#0f172a"),
            )}
          >
            MutateStyles
          </Button>
          <Button
            data-testid="dyn-clamp"
            onClick={batch(setBoxW(-50), setAlpha(1.8))}
          >
            ClampStyles
          </Button>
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

    const generated = generateWebAppRs(
      {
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
        ],
      },
      `${projectDir}/src/generated`,
    );

    assertValidRustSyntax(generated);
    // Verify generated code structure for all 4 upgrade pillars
    assert.ok(generated.includes("draki_web_core::tooltip_node("));
    assert.ok(generated.includes('.tooltip_position("bottom")'));
    assert.ok(generated.includes(".tooltip_delay_ms(250u32)"));
    assert.ok(generated.includes('.tooltip_position("right")'));
    assert.ok(generated.includes(".tooltip_delay_ms(150u32)"));
    assert.ok(generated.includes("draki_web_core::tooltip("));
    assert.ok(generated.includes('.data("key",'));
    assert.ok(generated.includes("std::collections::HashMap<String, bool>"));
    assert.ok(generated.includes("std::collections::HashMap<String, i32>"));
    assert.ok(generated.includes("std::collections::HashMap<String, String>"));
    assert.ok(generated.includes("std::collections::HashMap<String, Vec<String>>"));
    assert.ok(generated.includes("pub struct UiProfile"));
    assert.ok(generated.includes("pub struct UiTodosItem"));
    assert.ok(generated.includes("std::collections::HashMap<String, UiMeta>"));
    assert.ok(generated.includes("std::collections::HashMap<String, Vec<UiCardsItem>>"));

    runIsolatedCargoProbe({
      probeName: "wave2-web-upgrades",
      generatedRs: generated,
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use crate::generated::App;",
        "",
        "    #[test]",
        "    fn all_web_codegen_upgrades_execute_live_on_test_driver() {",
        "        let mut driver = App::into_driver().unwrap();",
        "",
        "        // 1. Searchable ComboBox filtering + onQueryChange + option click + disabled forwarding",
        '        assert!(driver.input("lang-cb", "sc"));',
        '        assert!(driver.text_content().contains("Query=sc"), "txt={}", driver.text_content());',
        '        assert_eq!(driver.find_by_attr("data-combobox-option", "TypeScript").len(), 1);',
        '        assert_eq!(driver.find_by_attr("data-combobox-option", "Scala").len(), 1);',
        '        assert!(driver.find_by_attr("data-combobox-option", "Rust").is_empty());',
        '        let ts_opt = driver.find_by_attr("data-combobox-option", "TypeScript")[0].draki_id.clone();',
        "        assert!(driver.click(&ts_opt));",
        '        assert!(driver.text_content().contains("Lang=TypeScript"));',
        '        assert_eq!(driver.find_by_attr("data-combobox-option", "Rust").len(), 1);',
        "",
        "        // Toggle disabled=true -> Select, ComboBox, Radio all become disabled",
        '        assert!(driver.click("toggle-lock"));',
        '        assert_eq!(driver.find_by_test_id("theme-select").unwrap().attrs.get("disabled").map(String::as_str), Some("true"));',
        '        assert_eq!(driver.find_by_test_id("lang-cb").unwrap().attrs.get("aria-disabled").map(String::as_str), Some("true"));',
        '        assert_eq!(driver.find_by_test_id("theme-radio-dark").unwrap().attrs.get("disabled").map(String::as_str), Some("true"));',
        '        assert!(!driver.input("lang-cb", "py"));',
        '        assert!(driver.click("toggle-lock"));',
        '        assert!(!driver.find_by_test_id("theme-select").unwrap().attrs.contains_key("disabled"));',
        '        assert!(driver.select("theme-select", "Dark"));',
        '        assert!(driver.text_content().contains("Theme=Dark"));',
        "",
        "        // Rich <Tooltip> + delayed string <Tooltip> + legacy plain <Tooltip>",
        '        let rich_tip = driver.find_by_test_id("rich-tip").unwrap();',
        '        assert_eq!(rich_tip.attrs.get("data-widget").map(String::as_str), Some("tooltip"));',
        '        assert_eq!(rich_tip.attrs.get("data-tooltip-position").map(String::as_str), Some("bottom"));',
        '        assert_eq!(rich_tip.attrs.get("data-tooltip-delay-ms").map(String::as_str), Some("250"));',
        '        assert!(driver.text_content().contains("Save Draft"));',
        '        assert!(driver.text_content().contains("Cmd+S"));',
        '        assert!(driver.scoped_css().contains("data-draki-tooltip-content"));',
        '        let delayed_tip = driver.find_by_test_id("delayed-tip").unwrap();',
        '        assert_eq!(delayed_tip.attrs.get("data-tooltip-position").map(String::as_str), Some("right"));',
        '        assert_eq!(delayed_tip.attrs.get("data-tooltip-delay-ms").map(String::as_str), Some("150"));',
        '        let legacy_tip = driver.find_by_test_id("legacy-tip").unwrap();',
        '        assert_eq!(legacy_tip.attrs.get("title").map(String::as_str), Some("Plain tip"));',
        "",
        "        // 2. Pure-TSX struct useUiState interactions",
        '        assert!(driver.text_content().contains("Profile: Name=Ada Age=32 Rating=4.5 Active=true TagsLen=1"));',
        '        assert!(driver.click("prof-lit-name"));',
        '        assert!(driver.text_content().contains("Name=Linus"));',
        '        assert!(driver.input("draft-input", "Barbara"));',
        '        assert!(driver.click("prof-sym-name"));',
        '        assert!(driver.text_content().contains("Name=Barbara"));',
        '        assert!(driver.click("prof-inc-age"));',
        '        assert!(driver.text_content().contains("Age=33"));',
        '        assert!(driver.click("prof-set-rating"));',
        '        assert!(driver.text_content().contains("Rating=5"));',
        '        assert!(driver.click("prof-lit-tags"));',
        '        assert!(driver.text_content().contains("TagsLen=2"));',
        '        assert!(driver.text_content().contains("PTag=wasm"));',
        '        assert!(driver.click("prof-sym-tags"));',
        '        assert!(driver.text_content().contains("PTag=zig"));',
        '        assert!(driver.click("prof-toggle-active"));',
        '        assert!(driver.text_content().contains("Active=false"));',
        '        assert!(driver.click("prof-reset"));',
        '        assert!(driver.text_content().contains("Profile: Name=Ada Age=32 Rating=4.5 Active=true TagsLen=1"));',
        "",
        "        // 3. Keyed <For> data-key + scoped_by_key HashMap<String, T> surviving item removal",
        '        assert_eq!(driver.find_by_attr("data-key", "101").len(), 1);',
        '        assert_eq!(driver.find_by_attr("data-key", "202").len(), 1);',
        '        assert!(driver.text_content().contains("TodosStats: Len=2 Active=1 Done=1 Any=true All=false Has101=true"));',
        '        assert!(driver.click("Beta-exp"));',
        '        assert!(driver.click("Beta-vote"));',
        '        assert!(driver.input("Beta-note", "keep-me"));',
        '        assert!(driver.click("Beta-add-tag"));',
        '        assert!(driver.click("Beta-pin"));',
        '        assert!(driver.click("Beta-add-card"));',
        '        assert!(driver.text_content().contains("Row[1]#202=Beta Done=true W=2.5 Exp=true Votes=3 Note=keep-me NoteUp=KEEP-ME NoteUp2=KEEP-ME Pin=true MetaLbl=saved Cards=2"), "txt={}", driver.text_content());',
        '        assert!(driver.text_content().contains("RowTag[202]=keep-me"));',
        '        assert!(driver.text_content().contains("RowTag[202]=fixed"));',
        '        assert!(driver.click("Beta-rm-tag0"));',
        '        assert!(!driver.text_content().contains("RowTag[202]=keep-me"));',
        '        assert!(driver.text_content().contains("RowTag[202]=fixed"));',
        "",
        "        // Remove item #101 at index 0 -> #202 shifts from index 1 to index 0, keeping its keyed state!",
        '        assert!(driver.click("todos-rm0"));',
        '        assert!(driver.find_by_attr("data-key", "101").is_empty());',
        '        assert_eq!(driver.find_by_attr("data-key", "202").len(), 1);',
        '        assert!(driver.text_content().contains("Row[0]#202=Beta Done=true W=2.5 Exp=true Votes=3 Note=keep-me NoteUp=KEEP-ME NoteUp2=KEEP-ME Pin=true MetaLbl=saved Cards=2"), "keyed state must follow key 202 after shift! txt={}", driver.text_content());',
        "",
        "        // Push new dynamic struct item -> appears at index 1 with fresh defaults",
        '        assert!(driver.input("draft-input", "Gamma"));',
        '        assert!(driver.click("todos-push"));',
        '        assert!(driver.text_content().contains("Row[1]#302=Gamma Done=false W=1.5 Exp=false Votes=0 Note= NoteUp= NoteUp2= Pin=false MetaLbl=init Cards=1"), "txt={}", driver.text_content());',
        "",
        "        // updateAt, toggleAt (dynamic index & loop index), removeAt (dynamic index), clear, reset",
        '        assert!(driver.click("todos-update0"));',
        '        assert!(driver.text_content().contains("Row[0]#202=AlphaEdited Done=true W=3.5"));',
        '        assert!(driver.click("AlphaEdited-toggle-done"));',
        '        assert!(driver.text_content().contains("Row[0]#202=AlphaEdited Done=false W=3.5"));',
        '        assert!(driver.click("AlphaEdited-toggle-done"));',
        '        assert!(driver.text_content().contains("Row[0]#202=AlphaEdited Done=true W=3.5"));',
        '        assert!(driver.click("todos-sel1"));',
        '        assert!(driver.click("todos-toggle-sel"));',
        '        assert!(driver.text_content().contains("Row[1]#302=Gamma Done=true"));',
        '        assert!(driver.click("todos-rm-sel"));',
        '        assert!(driver.text_content().contains("TodosStats: Len=1"));',
        '        assert!(driver.click("todos-clear"));',
        '        assert!(driver.text_content().contains("TodosStats: Len=0"));',
        '        assert!(driver.click("todos-reset"));',
        '        assert!(driver.text_content().contains("TodosStats: Len=2 Active=1 Done=1 Any=true All=false Has101=true"));',
        "",
        "        // 4. Dynamic inline styles live CSS updates & clamping (parsed per element from VDOM)",
        "        fn find_style(nodes: &[draki_web_core::VNode], tid: &str) -> Option<String> {",
        "            for node in nodes {",
        "                match node {",
        "                    draki_web_core::VNode::Element(el) => {",
        '                        if el.attrs.get("data-testid").map(String::as_str) == Some(tid) {',
        '                            return Some(el.attrs.get("style").cloned().unwrap_or_default());',
        "                        }",
        "                        if let Some(found) = find_style(&el.children, tid) {",
        "                            return Some(found);",
        "                        }",
        "                    }",
        "                    draki_web_core::VNode::Fragment(children) => {",
        "                        if let Some(found) = find_style(children, tid) {",
        "                            return Some(found);",
        "                        }",
        "                    }",
        "                    _ => {}",
        "                }",
        "            }",
        "            None",
        "        }",
        "        let style_map = |driver: &draki_web_core::WebTestDriver<App>, tid: &str| {",
        '            let style = find_style(&driver.rendered().vdom, tid).unwrap_or_else(|| panic!("missing {tid}"));',
        "            style",
        "                .split(';')",
        "                .filter_map(|decl| {",
        "                    let (k, v) = decl.split_once(':')?;",
        "                    Some((k.trim().to_string(), v.trim().to_string()))",
        "                })",
        "                .collect::<std::collections::BTreeMap<String, String>>()",
        "        };",
        "",
        '        let stack0 = style_map(&driver, "dyn-stack");',
        '        assert_eq!(stack0.get("gap").map(String::as_str), Some("8px"));',
        '        assert_eq!(stack0.get("padding").map(String::as_str), Some("16px"));',
        "",
        '        let box0 = style_map(&driver, "dyn-box");',
        '        assert_eq!(box0.get("width").map(String::as_str), Some("200px"));',
        '        assert_eq!(box0.get("height").map(String::as_str), Some("100px"));',
        '        assert_eq!(box0.get("min-width").map(String::as_str), Some("80px"));',
        '        assert_eq!(box0.get("max-width").map(String::as_str), Some("400px"));',
        '        assert_eq!(box0.get("min-height").map(String::as_str), Some("40px"));',
        '        assert_eq!(box0.get("max-height").map(String::as_str), Some("300px"));',
        '        assert_eq!(box0.get("opacity").map(String::as_str), Some("0.75"));',
        '        assert_eq!(box0.get("border-radius").map(String::as_str), Some("12px"));',
        '        assert_eq!(box0.get("border-width").map(String::as_str), Some("2px"));',
        '        assert_eq!(box0.get("background-color").map(String::as_str), Some("#111827"));',
        '        assert_eq!(box0.get("color").map(String::as_str), Some("#22c55e"));',
        '        assert_eq!(box0.get("border-color").map(String::as_str), Some("#3b82f6"));',
        "",
        '        let text0 = style_map(&driver, "dyn-text");',
        '        assert_eq!(text0.get("font-size").map(String::as_str), Some("18px"));',
        "",
        "        // Mutate dynamic styles + toggle profile.isActive to flip dynamic color select()",
        '        assert!(driver.click("dyn-mutate"));',
        '        assert!(driver.click("prof-toggle-active"));',
        '        let stack1 = style_map(&driver, "dyn-stack");',
        '        assert_eq!(stack1.get("gap").map(String::as_str), Some("12px"));',
        '        assert_eq!(stack1.get("padding").map(String::as_str), Some("24px"));',
        '        let box1 = style_map(&driver, "dyn-box");',
        '        assert_eq!(box1.get("width").map(String::as_str), Some("320px"));',
        '        assert_eq!(box1.get("height").map(String::as_str), Some("180px"));',
        '        assert_eq!(box1.get("opacity").map(String::as_str), Some("0.5"));',
        '        assert_eq!(box1.get("border-radius").map(String::as_str), Some("24px"));',
        '        assert_eq!(box1.get("border-width").map(String::as_str), Some("4px"));',
        '        assert_eq!(box1.get("background-color").map(String::as_str), Some("#0f172a"));',
        '        assert_eq!(box1.get("color").map(String::as_str), Some("#ef4444"));',
        '        assert_eq!(style_map(&driver, "dyn-text").get("font-size").map(String::as_str), Some("22px"));',
        "",
        "        // Clamp negative width -> 0 and opacity > 1 -> 1 (exact value equality prevents prefix collision)",
        '        assert!(driver.click("dyn-clamp"));',
        '        let box2 = style_map(&driver, "dyn-box");',
        '        assert_eq!(box2.get("width").map(String::as_str), Some("0"));',
        '        assert_eq!(box2.get("opacity").map(String::as_str), Some("1"));',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("emits, compiles, and executes Markdown (onLinkClick/size), PaneGrid (both axes), TextEditor (syntax language), nested structs/schema-backed empty lists/set_struct/nested paths, and dynamic transforms/hoverStyle/darkStyle", () => {
    // 1. Direct IR unit checks for Markdown props.size (static + dynamic) & TextEditor props.language (static + dynamic)
    const mdDirectRust = emitWebNode(
      {
        tag: "Markdown",
        props: {
          source: { kind: "string", value: "[Docs](https://draki.dev)" },
          size: { kind: "state", path: ["md_size"], source: "ui" },
          on_link_click: { kind: "contract_action", variant: "OpenUrl", acceptsPayload: true },
        },
        children: [],
      },
      {
        mode: {
          kind: "routed_page",
          pages: [{ segments: [], variantName: "Home" }],
          msgPath: "page_home::Message",
          appMsgVariant: "PageHome",
        },
      },
    );
    assertValidRustSyntax(`fn _check() { let _ = ${mdDirectRust}; }`);
    assert.ok(mdDirectRust.includes(".markdown_size((state.md_size) as f32)"));
    assert.ok(
      mdDirectRust.includes(
        ".on_link_click(move |__v: String| AppMessage::PageHome(page_home::Message::OpenUrl(__v)))",
      ),
    );
    assert.ok(!mdDirectRust.includes(".font_size("));

    const editorDirectRust = emitWebNode(
      {
        tag: "TextEditor",
        props: {
          initial_value: { kind: "string", value: "const x = 1;" },
          language: { kind: "state", path: ["lang"], source: "ui" },
        },
        children: [],
      },
      {
        mode: { kind: "routed_page", pages: [] },
      },
    );
    assertValidRustSyntax(`fn _check() { let _ = ${editorDirectRust}; }`);
    assert.ok(
      editorDirectRust.includes(
        ".language(AsRef::<str>::as_ref(&state.lang).to_string())",
      ),
    );

    const litStructExpr = emitIrExpr(
      {
        kind: "literal_struct",
        struct_name: "UiBadge",
        fields: { code: { kind: "literal_string", value: "core" }, level: { kind: "literal_number", value: 2 } },
      },
      {
        mode: { kind: "routed_page", pages: [], msgPath: "page_home::Message" },
      },
    );
    assertValidRustSyntax(`fn _check() { let _ = ${litStructExpr}; }`);
    assert.equal(litStructExpr, 'page_home::UiBadge { code: "core".to_string(), level: 2i32 }');

    const emptyLitStructListExpr = emitIrExpr(
      { kind: "literal_struct_list", struct_name: "UiBadge", items: [] },
      { mode: { kind: "routed_page", pages: [], msgPath: "page_home::Message" } },
    );
    assertValidRustSyntax(`fn _check() { let _ = ${emptyLitStructListExpr}; }`);
    assert.equal(emptyLitStructListExpr, "Vec::<page_home::UiBadge>::new()");

    const nonEmptyLitStructListExpr = emitIrExpr(
      {
        kind: "literal_struct_list",
        struct_name: "UiBadge",
        items: [{ code: { kind: "literal_string", value: "a" }, level: { kind: "literal_number", value: 1 } }],
      },
      { mode: { kind: "routed_page", pages: [], msgPath: "page_home::Message" } },
    );
    assertValidRustSyntax(`fn _check() { let _ = ${nonEmptyLitStructListExpr}; }`);
    assert.equal(
      nonEmptyLitStructListExpr,
      'vec![page_home::UiBadge { code: "a".to_string(), level: 1i32 }]',
    );

    // 2. Full end-to-end TSX evaluation, codegen, rustfmt, cargo compilation (#![deny(warnings)]), and WebTestDriver execution
    const projectDir = "/tmp/draki-web-wave2-full";
    const TaskSchema = structSchema({
      id: "int",
      title: "string",
      meta: {
        verified: "bool",
        note: "string",
        score: "float",
      },
      subtasks: [{ label: "string", done: "bool" }],
    });

    const homeIr = runWithEvalContext({}, (ctx) => {
      const theme = useTheme();
      const [mdSrc] = useUiState(
        "Visit [Draki Docs](https://draki.dev/docs) now.",
        "mdSrc",
      );
      const [mdSize, setMdSize] = useUiState(18, "mdSize");
      const [lastLink, setLastLink] = useUiState("", "lastLink");
      const [linkClicks, setLinkClicks] = useUiState(0, "linkClicks");
      const codeEditor = useTextEditor("fn main() {\n    let x: i32 = 42;\n}", "codeEditor");
      const [draftCity, setDraftCity] = useUiState("Berlin", "draftCity");

      // Nested struct state
      const [account, setAccount] = useUiState(
        {
          handle: "ada",
          profile: {
            bio: "Engineer",
            verified: false,
            address: { city: "London", zip: 10001 },
            badges: [{ code: "core", level: 1 }],
          },
        },
        "account",
      );
      const [backupAccount] = useUiState(
        {
          handle: "alan",
          profile: {
            bio: "Mathematician",
            verified: true,
            address: { city: "Cambridge", zip: 20002 },
            badges: [{ code: "enigma", level: 5 }],
          },
        },
        "backupAccount",
      );

      // Empty schema-backed struct list with nested struct + nested struct list
      const [tasks, setTasks] = useUiState([], { name: "tasks", schema: TaskSchema });

      // Dynamic transform / hoverStyle / darkStyle states
      const [cardScale, setCardScale] = useUiState(1.1, "cardScale");
      const [cardScaleX, setCardScaleX] = useUiState(1.2, "cardScaleX");
      const [cardScaleY, setCardScaleY] = useUiState(0.8, "cardScaleY");
      const [cardRot, setCardRot] = useUiState(15, "cardRot");
      const [cardTx, setCardTx] = useUiState(12, "cardTx");
      const [cardTy, setCardTy] = useUiState(-6, "cardTy");
      const [rawTransform, setRawTransform] = useUiState("skewX(8deg)", "rawTransform");
      const [hoverScale, setHoverScale] = useUiState(1.08, "hoverScale");
      const [hoverColor, setHoverColor] = useUiState("#facc15", "hoverColor");
      const [darkText, setDarkText] = useUiState("#38bdf8", "darkText");
      const [darkScale, setDarkScale] = useUiState(1.04, "darkScale");

      const root = validateAndLowerNode(
        <Column class="gap-3 p-4">
          <Button data-testid="toggle-theme" onClick={theme.toggle}>
            ToggleTheme
          </Button>

          {/* --- 1. Markdown with static/dynamic size & payload/unit onLinkClick --- */}
          <Markdown
            data-testid="md-static-size"
            source={mdSrc}
            style={{ fontSize: 18 }}
            onLinkClick={setLastLink}
          />
          <Markdown
            data-testid="md-dyn-size"
            content="[Guide](https://draki.dev/guide)"
            style={{ fontSize: mdSize }}
            onLinkClick={setLinkClicks.inc(1)}
          />
          <Button data-testid="md-grow" onClick={setMdSize(22)}>
            GrowMd
          </Button>
          <Text>
            MdState: Link={lastLink} Clicks={linkClicks}
          </Text>

          {/* --- 2. PaneGrid horizontal & vertical draggable splitters --- */}
          <PaneGrid
            data-testid="pg-vertical"
            axis="vertical"
            panes={[
              { title: "Left", content: <Text>VLeft</Text> },
              { title: "Right", content: <Text>VRight</Text> },
            ]}
          />
          <PaneGrid
            data-testid="pg-horizontal"
            axis="horizontal"
            panes={[
              { title: "Top", content: <Text>HTop</Text> },
              { title: "Bottom", content: <Text>HBottom</Text> },
            ]}
          />

          {/* --- 3. TextEditor with syntax highlighting --- */}
          <TextEditor
            data-testid="rust-ed"
            content={codeEditor}
            highlight="rust"
            placeholder="Write Rust"
          />

          {/* --- 4. Nested structs, empty schema-backed struct list, set_struct, nested field paths --- */}
          <Text>
            Account: {account.handle}|{account.profile.bio}|V={account.profile.verified}|
            {account.profile.address.city}:{account.profile.address.zip}|Badges=
            {account.profile.badges.len()}
          </Text>
          <For each={account.profile.badges}>
            {(b) => (
              <Text>
                Badge:{b.code}={b.level}
              </Text>
            )}
          </For>
          <Input
            data-testid="city-input"
            value={draftCity}
            onChange={setDraftCity}
            placeholder="City"
          />
          <Button
            data-testid="acct-bio"
            onClick={setAccount.setField("profile.bio", "Principal Engineer")}
          >
            SetBio
          </Button>
          <Button
            data-testid="acct-city"
            onClick={setAccount.setField("profile.address.city", draftCity)}
          >
            SetCity
          </Button>
          <Button
            data-testid="acct-verify"
            onClick={setAccount.toggleField("profile.verified")}
          >
            ToggleVerify
          </Button>
          <Button
            data-testid="acct-addr"
            onClick={setAccount.setField("profile.address", { city: "Tokyo", zip: 15000 })}
          >
            ReplaceAddr
          </Button>
          <Button
            data-testid="acct-badges"
            onClick={setAccount.setField("profile.badges", [
              { code: "rust", level: 3 },
              { code: "wasm", level: 2 },
            ])}
          >
            SetBadges
          </Button>
          <Button
            data-testid="acct-clear-badges"
            onClick={setAccount.setField("profile.badges", [])}
          >
            ClearBadges
          </Button>
          <Button
            data-testid="acct-replace"
            onClick={setAccount.set({
              handle: "grace",
              profile: {
                bio: "Admiral",
                verified: true,
                address: { city: "NYC", zip: 10011 },
                badges: [{ code: "cobol", level: 9 }],
              },
            })}
          >
            ReplaceAccount
          </Button>
          <Button
            data-testid="acct-copy-backup"
            onClick={setAccount.setField("profile.address.city", backupAccount.profile.address.city)}
          >
            CopyBackupCity
          </Button>
          <Button
            data-testid="acct-copy-self"
            onClick={setAccount.set(account)}
          >
            CopySelf
          </Button>

          <Text>TasksCount={tasks.len()}</Text>
          <Button
            data-testid="task-push"
            onClick={setTasks.push({
              id: 1,
              title: "Ship Wave 2",
              meta: { verified: false, note: "wip", score: 4.5 },
              subtasks: [{ label: "web", done: true }],
            })}
          >
            PushTask
          </Button>
          <Button
            data-testid="task-update0"
            onClick={setTasks.updateAt(0, {
              title: "Shipped",
              "meta.note": "done",
              "meta.score": 5.0,
            })}
          >
            UpdateTask0
          </Button>
          <Button
            data-testid="task-set-note0"
            onClick={setTasks.setFieldAt(0, "meta.note", "audited")}
          >
            SetNote0
          </Button>
          <Button
            data-testid="task-toggle-v0"
            onClick={setTasks.toggleAt(0, "meta.verified")}
          >
            ToggleTaskVerified0
          </Button>
          <For each={tasks} key={(t) => t.id}>
            {(t) => {
              const [rowNested, setRowNested] = useUiState(
                { info: { label: "init", pinned: false } },
                "rowNested",
              );
              const [rowLogs, setRowLogs] = useUiState([], {
                name: "rowLogs",
                schema: { msg: "string", ok: "bool" },
              });
              return (
                <Column>
                  <Text>
                    Task#{t.id}={t.title}|V={t.meta.verified}|N={t.meta.note}|S={t.meta.score}|Sub=
                    {t.subtasks.len()}|Row={rowNested.info.label}:{rowNested.info.pinned}|Logs=
                    {rowLogs.len()}
                  </Text>
                  <Button
                    data-testid="task-row-mutate"
                    onClick={batch(
                      setRowNested.setField("info.label", "starred"),
                      setRowNested.toggleField("info.pinned"),
                      setRowLogs.push({ msg: "ok", ok: true }),
                    )}
                  >
                    MutateRowNested
                  </Button>
                  <Button
                    data-testid="task-row-set-whole"
                    onClick={setRowNested.set({ info: { label: "replaced", pinned: false } })}
                  >
                    ReplaceRowNested
                  </Button>
                  <For each={t.subtasks}>
                    {(st) => (
                      <Text>
                        Subtask:{st.label}={st.done}
                      </Text>
                    )}
                  </For>
                </Column>
              );
            }}
          </For>

          {/* --- 5. Dynamic transforms, hoverStyle, and darkStyle --- */}
          <Container
            data-testid="xf-box"
            style={{
              scale: cardScale,
              scaleX: cardScaleX,
              scaleY: cardScaleY,
              rotate: cardRot,
              translateX: cardTx,
              translateY: cardTy,
            }}
          >
            <Text>Transformed</Text>
          </Container>
          <Container data-testid="raw-xf-box" style={{ transform: rawTransform }}>
            <Text>RawTransform</Text>
          </Container>
          <Button
            data-testid="hover-dark-box"
            class="bg-white hover:bg-blue-600 dark:bg-zinc-900"
            hoverStyle={{ scale: hoverScale, translateY: -4, color: hoverColor }}
            darkStyle={{ color: darkText, scale: darkScale, rotate: 5 }}
          >
            HoverDark
          </Button>
          <Container
            data-testid="hover-dark-card"
            style={{ backgroundColor: "#ffffff" }}
            hoverStyle={{ backgroundColor: "#1d4ed8", scale: hoverScale }}
            darkStyle={{ backgroundColor: "#27272a", color: darkText }}
          >
            <Text>HoverDarkCard</Text>
          </Container>
          <Button
            data-testid="xf-mutate"
            onClick={batch(
              setCardScale(1.25),
              setCardScaleX(1.5),
              setCardScaleY(0.75),
              setCardRot(-30),
              setCardTx(24),
              setCardTy(10),
              setRawTransform("perspective(600px) rotateY(20deg)"),
              setHoverScale(1.15),
              setHoverColor("#fb7185"),
              setDarkText("#a78bfa"),
              setDarkScale(1.12),
            )}
          >
            MutateTransforms
          </Button>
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

    const generated = generateWebAppRs(
      {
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
        ],
      },
      `${projectDir}/src/generated`,
    );

    assertValidRustSyntax(generated);
    // Verify generated code structure for every Wave 2 feature
    assert.ok(generated.includes(".markdown_size(18.0_f32)"));
    assert.ok(generated.includes(".markdown_size(((state.md_size) as f32).max(1.0_f32))"));
    assert.ok(generated.includes(".on_link_click(move |__v: String|"));
    assert.ok(generated.includes(".on_link_click({ let __draki_msg ="));
    assert.ok(generated.includes("draki_web_core::pane_grid_axis(vec!["));
    assert.ok(generated.includes("], false)"));
    assert.ok(generated.includes("], true)"));
    assert.ok(generated.includes('.language("rust")'));
    // Depth-first nested structs & empty schema-backed struct list Vec::new()
    assert.ok(generated.includes("pub struct UiAccountProfileAddress"));
    assert.ok(generated.includes("pub struct UiAccountProfileBadgesItem"));
    assert.ok(generated.includes("pub struct UiAccountProfile"));
    assert.ok(generated.includes("pub struct UiAccount"));
    assert.ok(generated.includes("pub struct UiTasksItemMeta"));
    assert.ok(generated.includes("pub struct UiTasksItemSubtasksItem"));
    assert.ok(generated.includes("pub struct UiTasksItem"));
    assert.ok(generated.includes("pub fn __draki_default_tasks() -> Vec<UiTasksItem> {\n        Vec::new()\n    }"));
    assert.ok(generated.includes("self.account = __val_0;"));
    assert.ok(generated.includes("self.account.profile.address.city = __val_0;"));
    assert.ok(generated.includes("self.account.profile.verified = !self.account.profile.verified;"));
    assert.ok(generated.includes("__item.meta.verified = !__item.meta.verified;"));
    // Dynamic transforms, hover_style, dark_style
    assert.ok(generated.includes(".scale((state.card_scale) as f32)"));
    assert.ok(generated.includes(".scale_x((state.card_scale_x) as f32)"));
    assert.ok(generated.includes(".scale_y((state.card_scale_y) as f32)"));
    assert.ok(generated.includes(".rotate_deg((state.card_rot) as f32)"));
    assert.ok(generated.includes(".translate_x((state.card_tx) as f32)"));
    assert.ok(generated.includes(".translate_y((state.card_ty) as f32)"));
    assert.ok(generated.includes(".transform(AsRef::<str>::as_ref(&state.raw_transform).to_string())"));
    assert.ok(generated.includes(".hover_style(draki_web_core::WebStyle::new().bg("));
    assert.ok(generated.includes(".scale((state.hover_scale) as f32).translate_y(-4.0_f32)"));
    assert.ok(generated.includes(".dark_style(draki_web_core::WebStyle::new().bg("));
    assert.ok(generated.includes(".scale((state.dark_scale) as f32).rotate_deg(5.0_f32)"));

    runIsolatedCargoProbe({
      probeName: "wave2-parity-nested-transforms",
      generatedRs: generated,
      testBodyRs: [
        "#[cfg(test)]",
        "mod tests {",
        "    use crate::generated::App;",
        "",
        "    #[test]",
        "    fn wave2_markdown_panegrid_syntax_nested_structs_and_transforms_execute_live() {",
        "        let mut driver = App::into_driver().unwrap();",
        "",
        "        // 1. Markdown size + onLinkClick (payload setter + unit action)",
        '        let md_static_id = driver.find_by_test_id("md-static-size").unwrap().draki_id.clone();',
        '        let md_dyn_id = driver.find_by_test_id("md-dyn-size").unwrap().draki_id.clone();',
        '        assert!(driver.html().contains("font-size: 18px"));',
        '        assert!(driver.click_markdown_link(&md_static_id, "https://draki.dev/docs"));',
        '        assert!(driver.click_markdown_link(&md_dyn_id, "https://draki.dev/guide"));',
        '        assert!(driver.text_content().contains("MdState: Link=https://draki.dev/docs Clicks=1"), "txt={}", driver.text_content());',
        '        assert!(driver.click("md-grow"));',
        '        assert!(driver.html().contains("font-size: 22px"));',
        "",
        "        // 2. PaneGrid interactive draggable splitters on BOTH vertical & horizontal axes",
        '        let pg_v = driver.find_by_test_id("pg-vertical").unwrap();',
        '        assert_eq!(pg_v.attrs.get("data-widget").map(String::as_str), Some("pane-grid"));',
        '        assert_eq!(pg_v.attrs.get("data-axis").map(String::as_str), Some("vertical"));',
        '        let pg_h = driver.find_by_test_id("pg-horizontal").unwrap();',
        '        assert_eq!(pg_h.attrs.get("data-widget").map(String::as_str), Some("pane-grid"));',
        '        assert_eq!(pg_h.attrs.get("data-axis").map(String::as_str), Some("horizontal"));',
        '        let splitters = driver.find_by_attr("data-draki-splitter", "true");',
        "        assert_eq!(splitters.len(), 2);",
        '        assert!(splitters.iter().any(|s| s.attrs.get("aria-orientation").map(String::as_str) == Some("vertical")));',
        '        assert!(splitters.iter().any(|s| s.attrs.get("aria-orientation").map(String::as_str) == Some("horizontal")));',
        '        assert!(driver.html().contains("cursor: col-resize"));',
        '        assert!(driver.html().contains("cursor: row-resize"));',
        "",
        "        // 3. TextEditor syntax highlighting (.language(\"rust\"))",
        '        let editors = driver.find_by_attr("data-widget", "text-editor");',
        "        assert_eq!(editors.len(), 1);",
        '        assert_eq!(editors[0].attrs.get("data-language").map(String::as_str), Some("rust"));',
        '        assert_eq!(driver.find_by_attr("data-draki-syntax-layer", "true").len(), 1);',
        '        assert!(driver.html().contains("<span class=\\"draki-tok-keyword\\">fn</span>"));',
        '        assert!(driver.scoped_css().contains(".draki-tok-keyword"));',
        "",
        "        // 4. Nested structs, schema-backed empty struct list, set_struct, nested field updates",
        '        assert!(driver.text_content().contains("Account: ada|Engineer|V=false|London:10001|Badges=1"));',
        '        assert!(driver.text_content().contains("Badge:core=1"));',
        '        assert!(driver.text_content().contains("TasksCount=0"));',
        '        assert!(driver.click("acct-bio"));',
        '        assert!(driver.click("acct-city"));',
        '        assert!(driver.click("acct-verify"));',
        '        assert!(driver.text_content().contains("Account: ada|Principal Engineer|V=true|Berlin:10001|Badges=1"));',
        '        assert!(driver.click("acct-addr"));',
        '        assert!(driver.text_content().contains("Tokyo:15000"));',
        '        assert!(driver.click("acct-badges"));',
        '        assert!(driver.text_content().contains("Badges=2"));',
        '        assert!(driver.text_content().contains("Badge:rust=3"));',
        '        assert!(driver.text_content().contains("Badge:wasm=2"));',
        '        assert!(driver.click("acct-clear-badges"));',
        '        assert!(driver.text_content().contains("Badges=0"));',
        '        assert!(driver.click("acct-replace"));',
        '        assert!(driver.text_content().contains("Account: grace|Admiral|V=true|NYC:10011|Badges=1"));',
        '        assert!(driver.text_content().contains("Badge:cobol=9"));',
        '        assert!(driver.click("acct-copy-backup"));',
        '        assert!(driver.text_content().contains("Cambridge:10011"));',
        '        assert!(driver.click("acct-copy-self"));',
        '        assert!(driver.text_content().contains("Account: grace|Admiral|V=true|Cambridge:10011|Badges=1"));',
        "",
        '        assert!(driver.click("task-push"));',
        '        assert!(driver.text_content().contains("TasksCount=1"));',
        '        assert!(driver.text_content().contains("Task#1=Ship Wave 2|V=false|N=wip|S=4.5|Sub=1|Row=init:false|Logs=0"));',
        '        assert!(driver.text_content().contains("Subtask:web=true"));',
        '        assert!(driver.click("task-update0"));',
        '        assert!(driver.text_content().contains("Task#1=Shipped|V=false|N=done|S=5|Sub=1"));',
        '        assert!(driver.click("task-set-note0"));',
        '        assert!(driver.text_content().contains("N=audited"));',
        '        assert!(driver.click("task-toggle-v0"));',
        '        assert!(driver.text_content().contains("V=true|N=audited"));',
        '        assert!(driver.click("task-row-mutate"));',
        '        assert!(driver.text_content().contains("Row=starred:true|Logs=1"));',
        '        assert!(driver.click("task-row-set-whole"));',
        '        assert!(driver.text_content().contains("Row=replaced:false|Logs=1"));',
        "",
        "        // 5. Dynamic transforms, hoverStyle (static + dynamic), darkStyle (static + dynamic)",
        '        let html0 = driver.html().to_string();',
        '        assert!(html0.contains("transform: scale(1.1) scaleX(1.2) scaleY(0.8) rotate(15deg) translateX(12px) translateY(-6px)"), "html={html0}");',
        '        assert!(html0.contains("transform: skewX(8deg)"), "html={html0}");',
        '        let css0 = driver.scoped_css().to_string();',
        '        assert!(css0.contains(":hover { background-color: #155dfc !important; transform: scale(1.08) translateY(-4px) !important; color: #facc15 !important; }"), "css={css0}");',
        '        assert!(css0.contains(":hover { background-color: #1d4ed8 !important; transform: scale(1.08) !important; }"), "css={css0}");',
        '        assert!(css0.contains("[data-theme=\\"dark\\"]") && css0.contains("background-color: #18181b !important") && css0.contains("transform: scale(1.04) rotate(5deg) !important") && css0.contains("color: #38bdf8 !important"), "css={css0}");',
        '        assert!(css0.contains("background-color: #27272a !important; color: #38bdf8 !important"), "css={css0}");',
        "",
        '        assert!(driver.click("xf-mutate"));',
        '        let html1 = driver.html().to_string();',
        '        assert!(html1.contains("transform: scale(1.25) scaleX(1.5) scaleY(0.75) rotate(-30deg) translateX(24px) translateY(10px)"), "html={html1}");',
        '        assert!(html1.contains("transform: perspective(600px) rotateY(20deg)"), "html={html1}");',
        '        assert!(html1.contains("background-color: #27272a") && html1.contains("color: #a78bfa") && html1.contains("scale(1.12)"), "dark html={html1}");',
        '        let css1 = driver.scoped_css().to_string();',
        '        assert!(css1.contains("transform: scale(1.15) translateY(-4px) !important") && css1.contains("color: #fb7185 !important"), "css={css1}");',
        '        assert!(css1.contains("transform: scale(1.12) rotate(5deg) !important") && css1.contains("color: #a78bfa !important"), "css={css1}");',
        "",
        "        // Toggle Dark -> Light: inline dark override clears while [data-theme=\"dark\"] scoped rule stays",
        '        assert!(driver.click("toggle-theme"));',
        '        let light_html = driver.html().to_string();',
        '        assert!(!light_html.contains("background-color: #27272a"), "light_html={light_html}");',
        '        assert!(!light_html.contains("color: #a78bfa"), "light_html={light_html}");',
        '        assert!(!light_html.contains("scale(1.12)"), "light_html={light_html}");',
        '        assert!(light_html.contains("background-color: #ffffff"), "light_html={light_html}");',
        '        let light_css = driver.scoped_css().to_string();',
        '        assert!(light_css.contains("[data-theme=\\"dark\\"]") && light_css.contains("color: #a78bfa !important"));',
        "    }",
        "}",
      ].join("\n"),
    });
  });

  test("emits loop-scoped clipboard.read & pluginEffect inside <For> and avoids hoisting <Show>-only expressions", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [rows] = useUiState(["alpha", "beta"] as const, "rows");
      const [showDetail] = useUiState(false, "showDetail");
      const [query] = useUiState("hello", "query");
      const upperQuery = query.toUpper();
      const lowerQuery = query.toLower();
      const root = validateAndLowerNode(
        <Column>
          <Text>{lowerQuery}</Text>
          <Text>{lowerQuery}</Text>
          <Show when={showDetail}>
            <Row>
              <Text>{upperQuery}</Text>
              <Text>{upperQuery}</Text>
            </Row>
          </Show>
          <For each={rows} key={(r) => r}>
            {() => {
              const [clip, setClip] = useUiState("", "clip");
              const [picked, setPicked] = useUiState("", "picked");
              return (
                <Row>
                  <Button onClick={clipboard.read(setClip)}>Paste</Button>
                  <Button onClick={dialog.openFile(setPicked)}>Pick</Button>
                  <Text>{clip}{picked}</Text>
                </Row>
              );
            }}
          </For>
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

    const code = generateWebAppRs(
      {
        appDir: "/tmp/draki-web-scoped-eff/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/draki-web-scoped-eff/app/page.tsx",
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
      "/tmp/draki-web-scoped-eff/src/generated",
    );

    assertValidRustSyntax(code);
    assert.match(code, /ClipboardClip\(String,\s*Option<String>\)/);
    assert.match(code, /self\.clip\.insert\(__scope,\s*text\)/);
    assert.match(code, /PluginResultPicked\(String,\s*Option<String>\)/);
    assert.match(code, /self\.picked\.insert\(__scope,\s*value\)/);
    assert.match(code, /ClipboardReadClip\(\s*item\.(?:clone|to_string)\(\),?\s*\)/);
    assert.match(code, /PluginDialogPickFile\(\s*item\.(?:clone|to_string)\(\),?\s*\)/);
    assert.match(code, /Box::new\(move \|v\| Message::ClipboardClip\(__key_0\.clone\(\),\s*v\)\)/);
    assert.match(code, /Some\(Box::new\(move \|v\| Message::PluginResultPicked\(\s*__key_0\.clone\(\),\s*v,?\s*\)\)\)/);
    assert.match(code, /let __draki_c\d+ = draki_ops::str_to_lower/);
    assert.doesNotMatch(code, /let __draki_c\d+ = draki_ops::str_to_upper/);
    assert.match(code, /if state\.show_detail[\s\S]*draki_ops::str_to_upper/);
  });
});
