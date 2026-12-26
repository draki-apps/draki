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
  notify,
  pluginEffect,
  runWithEvalContext,
  setActiveStylePlugin,
  useMarkdown,
  useParams,
  usePathname,
  useRoute,
  useSearchParams,
  useTextEditor,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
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
  generateWebAppRs,
  web,
  webTarget,
} from "../src/index.ts";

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
});
