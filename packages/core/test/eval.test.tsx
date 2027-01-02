import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, realpath, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, before, describe, test } from "node:test";
import { generateContractTs, parseRustContract } from "../src/contract.ts";
import { bundleWithEsbuild, createChildrenSlotNode, createSlotNode, evaluatePageFile } from "../src/eval.ts";
import {
  clearRegisteredFonts,
  detectFontCallerDirFromStack,
  resolveRegisteredFont,
} from "../src/fonts.ts";
import { assertNoDynamicStateBranching } from "../src/guard.ts";
import {
  clearRegisteredImages,
  detectImageCallerDirFromStack,
  resolveRegisteredImage,
} from "../src/images.ts";
import {
  clearRegisteredLotties,
  detectLottieCallerDirFromStack,
  resolveRegisteredLottie,
} from "../src/lottie/bake.ts";
import { resetLambdaVarCounter, toIrExpr } from "../src/ops.ts";
import {
  Column,
  For,
  INTERACTIVE_STYLE_PROPS,
  Link,
  Motion,
  Show,
  StaticEvalError,
  batch,
  clipboard,
  comparePrefixSpecificity,
  compareRouteSpecificity,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  definePrimitive,
  blur,
  dialog,
  focus,
  focusNext,
  focusPrevious,
  fontsource,
  localFont,
  localLottie,
  matchHrefToRoute,
  notify,
  opener,
  parseDirSegment,
  parseHrefUrl,
  pluginEffect,
  renderIrToXml,
  runWithEvalContext,
  screenshot,
  setActiveStylePlugin,
  snapToEnd,
  useMarkdown,
  useParams,
  usePathname,
  useRoute,
  useSearchParams,
  useTextEditor,
  useTheme,
  useUiState,
  useWindowTitle,
  windows,
  validateAndLowerNode,
  validateRouteSegments,
  type BaseStyleSugarProps,
  type LayoutProps,
} from "../src/index.ts";
import { createParamsProxy } from "../src/proxy.ts";
import { discoverAndEvaluateAppTree } from "../src/router.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";

// Custom target-agnostic test primitives registered purely via definePrimitive().
const Box = definePrimitive<BaseStyleSugarProps>({
  tag: "Box",
  allowedProps: new Set(["padding", "width", "height", "bg", "spacing"]),
});

const Label = definePrimitive<BaseStyleSugarProps>({
  tag: "Label",
  allowedProps: new Set(["size", "color", "font_family", "font_style"]),
  allowStateChild: true,
  allowWidgetChild: false,
});

const Action = definePrimitive<BaseStyleSugarProps & { onClick?: unknown }>({
  tag: "Action",
  allowedProps: new Set(["on_press", "bg", "color"]),
  allowStateChild: true,
});

const TSX_PRAGMA = "/** @jsxRuntime automatic */\n/** @jsxImportSource @draki/core */\n";

async function createTempTsxFixture(prefix: string): Promise<string> {
  const dir = await realpath(await mkdtemp(join(tmpdir(), prefix)));
  await mkdir(join(dir, "node_modules", "@draki"), { recursive: true });
  await symlink(
    resolve(import.meta.dirname, ".."),
    join(dir, "node_modules", "@draki", "core"),
    "dir",
  );
  await writeFile(join(dir, "package.json"), JSON.stringify({ name: "fixture", type: "module" }));
  await writeFile(
    join(dir, "tsconfig.json"),
    JSON.stringify({ compilerOptions: { jsx: "react-jsx", jsxImportSource: "@draki/core" } }),
  );
  return dir;
}

describe("@draki/core partial evaluation & guards", () => {
  before(() => {
    setActiveStylePlugin(mockStylePlugin);
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("supports custom primitives registered via definePrimitive()", () => {
    const state = createStateProxy<{ title: string }>();
    const raw = (
      <Box class="p-4 w-full bg-neutral-900">
        <Label class="text-lg text-white">{state.title}</Label>
      </Box>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.tag, "Box");
    assert.deepEqual(ir.props.padding, {
      kind: "padding",
      top: 16,
      right: 16,
      bottom: 16,
      left: 16,
    });
    assert.deepEqual(ir.props.width, { kind: "length", mode: "fill" });
    assert.equal(ir.children[0]?.kind, "node");
  });

  test("traps implicit arithmetic and string concatenation on state Proxy", () => {
    const state = createStateProxy<{ username: string; count: number }>();

    assert.throws(
      () => (state.count as unknown as number) + 1,
      StaticEvalError,
    );
    assert.throws(() => "Hello " + state.username, StaticEvalError);
    assert.throws(() => `${state.username}`, StaticEvalError);
  });

  test("rejects raw HTML intrinsic elements", () => {
    assert.throws(() => {
      // @ts-expect-error testing invalid intrinsic tag
      return <div>nope</div>;
    }, StaticEvalError);
  });

  test("catches JS ternary and logical branching on symbolic state", () => {
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          "export default function P({ state }) { return state.isEditing ? <Label>A</Label> : <Label>B</Label>; }",
          "page.tsx",
        ),
      StaticEvalError,
    );

    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          "export default function P({ state }) { return state.isEditing && <Label>A</Label>; }",
          "page.tsx",
        ),
      StaticEvalError,
    );

    assert.doesNotThrow(() =>
      assertNoDynamicStateBranching(
        'export default function P({ state }) { return <Show when={state.isEditing}><Label>"state.x ?"</Label></Show>; }',
        "page.tsx",
      ),
    );
  });

  test("evaluates layout.tsx with {children} slot and <Link> navigation", () => {
    function RootLayout({ children }: LayoutProps) {
      const [sidebarOpen] = useUiState(true, "sidebarOpen");
      return (
        <Box class="w-full h-full">
          <Link href="/">Home</Link>
          <Link href="/settings/appearance" replace>
            Appearance
          </Link>
          <Link back>Back</Link>
          <Show when={sidebarOpen}>
            <Label>Open</Label>
          </Show>
          <Box class="w-full">{children}</Box>
        </Box>
      );
    }

    const ir = runWithEvalContext({}, () =>
      validateAndLowerNode(RootLayout({ children: createChildrenSlotNode() }), {
        allowSlot: true,
      }),
    );
    const xml = renderIrToXml(ir);

    assert.match(xml, /<Link href="\/">/);
    assert.match(xml, /<Link href="\/settings\/appearance" replace="true">/);
    assert.match(xml, /<Link back="true">/);
    assert.match(xml, /<Slot name="children" \/>/);
  });

  test("rejects layout missing {children} slot or duplicating {children} slot", () => {
    const missing = (
      <Box>
        <Label>No slot</Label>
      </Box>
    );
    assert.throws(
      () => validateAndLowerNode(missing, { allowSlot: true }),
      StaticEvalError,
    );

    const slot = createChildrenSlotNode();
    const duplicated = (
      <Box>
        {slot}
        {slot}
      </Box>
    );
    assert.throws(
      () => validateAndLowerNode(duplicated, { allowSlot: true }),
      StaticEvalError,
    );
  });

  test("rejects invalid <Link> props", () => {
    assert.throws(() => validateAndLowerNode(<Link>Broken</Link>), StaticEvalError);
    assert.throws(
      () => validateAndLowerNode(<Link href="settings">Broken</Link>),
      StaticEvalError,
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          <Link href="/" back>
            Broken
          </Link>,
        ),
      StaticEvalError,
    );
  });

  test("binds Next.js-style dynamic route params and rejects unknown params at compile time", () => {
    const params = createParamsProxy<{ session: string }>(["session"]);
    const raw = (
      <Box>
        <Label>Session: {params.session}</Label>
      </Box>
    );

    const ir = validateAndLowerNode(raw);
    const label = ir.children[0];
    assert.equal(label?.kind, "node");
    if (label?.kind === "node") {
      assert.deepEqual(label.node.children, [
        { kind: "text", value: "Session: " },
        { kind: "param", name: "session" },
      ]);
    }

    const xml = renderIrToXml(ir);
    assert.match(xml, /<Param name="session" \/>/);

    // Unknown param on this route fails immediately at compile time!
    assert.throws(
      () => (params as unknown as { unknownParam: string }).unknownParam,
      StaticEvalError,
    );

    // Implicit coercion on param Proxy fails immediately!
    assert.throws(() => "id=" + params.session, StaticEvalError);
  });

  test("supports compile-time useRoute / usePathname / useSearchParams / useParams without prop drilling", () => {
    function DeepChild() {
      const pathname = usePathname();
      const searchParams = useSearchParams();
      const route = useRoute();
      const params = useParams<{ session: string }>();

      return (
        <Box>
          <Label>Path: {pathname}</Label>
          <Label>Session: {params.session}</Label>
          <Show when={searchParams.has("tab")}>
            <Label>Tab: {searchParams.get("tab")}</Label>
          </Show>
          <Show when={route.canGoForward}>
            <Link forward>Forward</Link>
          </Show>
        </Box>
      );
    }

    const ir = runWithEvalContext({ allowedParams: ["session"] }, () =>
      validateAndLowerNode(<DeepChild />),
    );
    const xml = renderIrToXml(ir);
    assert.match(xml, /<RoutePathname \/>/);
    assert.match(xml, /<Param name="session" \/>/);
    assert.match(xml, /when="has_query\(tab\)"/);
    assert.match(xml, /<RouteQuery key="tab" \/>/);
    assert.match(xml, /when="route\.can_go_forward"/);
    assert.match(xml, /<Link forward="true">/);
  });

  test("validates multiple named parallel route slots in layout.tsx and parses URL query/hash", () => {
    const parsed = parseHrefUrl("/settings/appearance?tab=theme&debug=1#fonts");
    assert.equal(parsed.pathname, "/settings/appearance");
    assert.deepEqual(parsed.query, [
      ["tab", "theme"],
      ["debug", "1"],
    ]);
    assert.equal(parsed.hash, "fonts");

    const okLayout = (
      <Box>
        {createSlotNode("children")}
        {createSlotNode("inspector")}
      </Box>
    );
    const ir = validateAndLowerNode(okLayout, {
      allowSlot: true,
      expectedSlots: ["children", "inspector"],
    });
    const xml = renderIrToXml(ir);
    assert.match(xml, /<Slot name="children" \/>/);
    assert.match(xml, /<Slot name="inspector" \/>/);

    // Missing named parallel slot fails fast!
    assert.throws(
      () =>
        validateAndLowerNode(<Box>{createSlotNode("children")}</Box>, {
          allowSlot: true,
          expectedSlots: ["children", "inspector"],
        }),
      StaticEvalError,
    );
  });

  test("supports compile-time useTheme() hook (isDark, isLight, current, toggle, set)", () => {
    function ThemeControl() {
      const theme = useTheme();
      return (
        <Box>
          <Label>Mode: {theme.current}</Label>
          <Show when={theme.isDark} fallback={<Label>Light</Label>}>
            <Label>Dark</Label>
          </Show>
          <Show when={theme.isLight}>
            <Action onClick={theme.setDark}>Go Dark</Action>
          </Show>
          <Action onClick={theme.toggle}>Toggle</Action>
          <Action onClick={theme.set("light")}>Set Light</Action>
        </Box>
      );
    }

    const ir = runWithEvalContext({}, () => validateAndLowerNode(<ThemeControl />));
    const xml = renderIrToXml(ir);
    assert.match(xml, /<ThemeName \/>/);
    assert.match(xml, /when="theme\.is_dark"/);
    assert.match(xml, /when="theme\.is_light"/);
    assert.match(xml, /on_press="Theme::toggle"/);
    assert.match(xml, /on_press="Theme::set_dark"/);
    assert.match(xml, /on_press="Theme::set_light"/);
  });

  test("lowers react-icons / lucide-react SVG components and Tailwind animations", () => {
    const REACT_EL = Symbol.for("react.transitional.element");
    const REACT_CONSUMER = Symbol.for("react.consumer");
    const REACT_FORWARD_REF = Symbol.for("react.forward_ref");

    // Simulate react-icons GenIcon -> IconBase -> IconContext.Consumer -> <svg>
    const FakeConsumer = {
      $$typeof: REACT_CONSUMER,
      _context: { _currentValue: {} },
    };
    function FakeReactIcon(props: { className?: string; size?: number }) {
      return {
        $$typeof: REACT_EL,
        type: FakeConsumer,
        props: {
          children: () => ({
            $$typeof: REACT_EL,
            type: "svg",
            props: {
              viewBox: "0 0 24 24",
              fill: "none",
              stroke: "currentColor",
              strokeWidth: 2,
              className: props.className,
              width: props.size ?? "1em",
              height: props.size ?? "1em",
              children: [
                {
                  $$typeof: REACT_EL,
                  type: "circle",
                  props: { cx: 12, cy: 12, r: 10 },
                },
              ],
            },
          }),
        },
      };
    }

    // Simulate lucide-react forwardRef SVG icon
    const FakeLucideIcon = {
      $$typeof: REACT_FORWARD_REF,
      render: (props: { className?: string }) => ({
        $$typeof: REACT_EL,
        type: "svg",
        props: {
          viewBox: "0 0 24 24",
          stroke: "currentColor",
          strokeLinecap: "round",
          className: props.className,
          children: {
            $$typeof: REACT_EL,
            type: "path",
            props: { d: "M12 2v20" },
          },
        },
      }),
    };

    const raw = (
      <Box>
        <FakeReactIcon className="size-4 text-blue-500 dark:text-blue-300 animate-spin transition-colors duration-300 ease-out" />
        {/* @ts-expect-error synthetic forwardRef icon component */}
        <FakeLucideIcon className="w-5 h-5 text-emerald-500 animate-pulse" />
      </Box>
    );

    const ir = validateAndLowerNode(raw);
    const first = ir.children[0];
    assert.equal(first?.kind, "node");
    if (first?.kind === "node") {
      assert.equal(first.node.tag, "Svg");
      assert.deepEqual(first.node.props.width, { kind: "length", mode: "fixed", value: 16 });
      assert.deepEqual(first.node.props.height, { kind: "length", mode: "fixed", value: 16 });
      assert.deepEqual(first.node.props.animate, { kind: "string", value: "spin" });
      assert.deepEqual(first.node.props.transition, { kind: "string", value: "colors" });
      assert.deepEqual(first.node.props.duration, { kind: "number", value: 300 });
      assert.deepEqual(first.node.props.ease, { kind: "string", value: "out" });
      assert.equal(first.node.props.content?.kind, "string");
      if (first.node.props.content?.kind === "string") {
        assert.match(first.node.props.content.value, /xmlns="http:\/\/www\.w3\.org\/2000\/svg"/);
        assert.match(first.node.props.content.value, /stroke-width="2"/);
        assert.match(first.node.props.content.value, /stroke="#ffffff"/);
      }
    }

    const second = ir.children[1];
    assert.equal(second?.kind, "node");
    if (second?.kind === "node") {
      assert.equal(second.node.tag, "Svg");
      assert.deepEqual(second.node.props.animate, { kind: "string", value: "pulse" });
      if (second.node.props.content?.kind === "string") {
        assert.match(second.node.props.content.value, /stroke-linecap="round"/);
      }
    }
  });

  test("resolves @fontsource/* packages, decodes .woff to SFNT .ttf, and supports both style={{ fontFamily: ref }} and ref.className", () => {
    const demoDir = resolve(import.meta.dirname, "../../../examples/app-router-demo");
    const mono = fontsource("@fontsource/jetbrains-mono", {
      weights: [400, 700],
      subset: "latin",
      resolveFrom: demoDir,
    });

    assert.equal(mono.family, "JetBrains Mono");
    assert.equal(mono.className, "font-['JetBrains_Mono']");
    assert.equal(mono.files.length, 2);
    for (const file of mono.files) {
      assert.match(file.fileName, /\.ttf$/);
      // Verify SFNT TrueType header (0x00010000)
      assert.equal(file.bytes[0], 0x00);
      assert.equal(file.bytes[1], 0x01);
      assert.equal(file.bytes[2], 0x00);
      assert.equal(file.bytes[3], 0x00);
    }

    const raw = (
      <Box>
        <Label style={{ fontFamily: mono, fontStyle: "italic" }}>
          Explicit
        </Label>
        <Label class={`${mono.className} text-sm`}>ClassName</Label>
      </Box>
    );

    const ir = validateAndLowerNode(raw);
    const first = ir.children[0];
    const second = ir.children[1];
    assert.equal(first?.kind, "node");
    assert.equal(second?.kind, "node");
    if (first?.kind === "node") {
      assert.deepEqual(first.node.props.font_family, {
        kind: "string",
        value: "JetBrains Mono",
      });
      assert.deepEqual(first.node.props.font_style, {
        kind: "string",
        value: "italic",
      });
    }
    if (second?.kind === "node") {
      assert.deepEqual(second.node.props.font_family, {
        kind: "string",
        value: "JetBrains Mono",
      });
    }

    // Reject unknown option keys (such as singular `weight` or `style`) with actionable hints.
    assert.throws(
      () =>
        fontsource(
          "@fontsource/jetbrains-mono",
          { weight: [400, 700], resolveFrom: demoDir } as unknown as Parameters<typeof fontsource>[1],
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unknown option "weight"/.test(err.message) &&
        /Did you mean "weights"\?/.test(err.message),
    );
    assert.throws(
      () =>
        fontsource(
          "@fontsource/jetbrains-mono",
          { style: ["italic"], resolveFrom: demoDir } as unknown as Parameters<typeof fontsource>[1],
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unknown option "style"/.test(err.message) &&
        /Did you mean "styles"\?/.test(err.message),
    );
    assert.throws(
      () => fontsource("@fontsource/jetbrains-mono", null as unknown as Parameters<typeof fontsource>[1]),
      (err: unknown) => err instanceof StaticEvalError && /options must be a plain object/.test(err.message),
    );
    assert.throws(
      () =>
        localFont({
          family: "BadLocal",
          files: "./missing.ttf",
          weight: 400,
        } as unknown as Parameters<typeof localFont>[0]),
      (err: unknown) => err instanceof StaticEvalError && /Unknown option "weight" passed to localFont\(\)/.test(err.message),
    );
  });

  test("bakes <Motion> cubic-bezier, spring physics, custom JS ease fn, and whileHover/whileTap into pure IR", () => {
    const state = createStateProxy<{ expanded: boolean }>();

    const raw = (
      <Box>
        <Motion
          initial={{ y: 20, scale: 0.95 }}
          animate={{ y: 0, scale: 1 }}
          whileHover={{ scale: 1.05 }}
          whileTap={{ scale: 0.96 }}
          when={state.expanded}
          transition={{ duration: 1, ease: [0.22, 1, 0.36, 1], delay: 0.1 }}
        >
          <Label>Bezier</Label>
        </Motion>
        <Motion
          initial={{ x: -10 }}
          animate={{ x: 0 }}
          transition={{ type: "spring", stiffness: 300, damping: 16, mass: 1 }}
        >
          <Label>Spring</Label>
        </Motion>
        <Motion
          initial={{ y: 0 }}
          animate={{ y: -8 }}
          transition={{
            duration: 0.8,
            repeat: Infinity,
            repeatType: "reverse",
            ease: (t) => t * t,
          }}
        >
          <Label>CustomFn</Label>
        </Motion>
      </Box>
    );

    const ir = validateAndLowerNode(raw);

    const m1 = ir.children[0];
    assert.equal(m1?.kind, "node");
    if (m1?.kind === "node") {
      assert.equal(m1.node.tag, "Motion");
      assert.deepEqual(m1.node.props.when, { kind: "state", path: ["expanded"] });
      const spec = m1.node.props.motion;
      assert.equal(spec?.kind, "motion");
      if (spec?.kind === "motion") {
        assert.equal(spec.duration, 1);
        assert.equal(spec.delay, 0.1);
        assert.equal(spec.curve.length, 65);
        assert.equal(spec.curve[0], 0);
        assert.equal(spec.curve[64], 1);
        assert.deepEqual(spec.while_hover, { x: 0, y: 0, scale: 1.05 });
        assert.deepEqual(spec.while_tap, { x: 0, y: 0, scale: 0.96 });
      }
    }

    const m2 = ir.children[1];
    assert.equal(m2?.kind, "node");
    if (m2?.kind === "node" && m2.node.props.motion?.kind === "motion") {
      const spring = m2.node.props.motion;
      assert.equal(spring.curve.length, 65);
      // Underdamped spring (stiffness=300, damping=16) exhibits genuine overshoot > 1.0!
      assert.ok(spring.curve.some((v) => v > 1.02));
      assert.equal(spring.curve[64], 1);
    }

    const m3 = ir.children[2];
    assert.equal(m3?.kind, "node");
    if (m3?.kind === "node" && m3.node.props.motion?.kind === "motion") {
      const custom = m3.node.props.motion;
      assert.equal(custom.repeat, -1);
      assert.equal(custom.repeat_type, "reverse");
      // t=0.5 -> 0.5^2 = 0.25
      assert.equal(custom.curve[32], 0.25);
    }
  });

  test("bakes multi-keyframe arrays with custom times and applies compile-time staggerChildren choreography", () => {
    const raw = (
      <Motion
        transition={{
          staggerChildren: 0.05,
          delayChildren: 0.1,
          staggerDirection: 1,
        }}
      >
        <Box>
          <Motion
            animate={{ x: [0, 20, -10, 0], scale: [1, 1.1, 1] }}
            transition={{ duration: 1, ease: "linear" }}
          >
            <Label>First</Label>
          </Motion>
          <Motion
            initial={{ y: 12 }}
            animate={{ y: 0 }}
            transition={{ duration: 0.3, delay: 0.02 }}
          >
            <Label>Second</Label>
          </Motion>
          <Motion initial={{ y: 12 }} animate={{ y: 0 }} transition={{ duration: 0.3 }}>
            <Label>Third</Label>
          </Motion>
        </Box>
      </Motion>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.tag, "Motion");
    assert.equal(
      ir.props.motion?.kind === "motion" && ir.props.motion.orchestrator_only,
      true,
    );

    const box = ir.children[0];
    assert.equal(box?.kind, "node");
    if (box?.kind === "node") {
      const [c0, c1, c2] = box.node.children;
      assert.equal(c0?.kind, "node");
      assert.equal(c1?.kind, "node");
      assert.equal(c2?.kind, "node");
      if (
        c0?.kind === "node" &&
        c0.node.props.motion?.kind === "motion" &&
        c1?.kind === "node" &&
        c1.node.props.motion?.kind === "motion" &&
        c2?.kind === "node" &&
        c2.node.props.motion?.kind === "motion"
      ) {
        // Stagger delays: 0.10, 0.02 + 0.15 = 0.17, 0.20
        assert.equal(c0.node.props.motion.delay, 0.1);
        assert.equal(c1.node.props.motion.delay, 0.17);
        assert.equal(c2.node.props.motion.delay, 0.2);

        // Keyframe track baked to 65 poses
        const track = c0.node.props.motion.keyframes;
        assert.ok(track);
        assert.equal(track.length, 65);
        assert.equal(track[0]!.x, 0);
        assert.equal(track[0]!.scale, 1);
        assert.equal(track[32]!.scale, 1.1);
        assert.equal(track[64]!.x, 0);
        assert.equal(track[64]!.scale, 1);
      }
    }

    // Reverse staggerDirection (-1)
    const revRaw = (
      <Motion transition={{ staggerChildren: 0.1, staggerDirection: -1 }}>
        <Motion initial={{ y: 10 }} animate={{ y: 0 }}>
          <Label>A</Label>
        </Motion>
        <Motion initial={{ y: 10 }} animate={{ y: 0 }}>
          <Label>B</Label>
        </Motion>
      </Motion>
    );
    const revIr = validateAndLowerNode(revRaw);
    const [r0, r1] = revIr.children;
    if (
      r0?.kind === "node" &&
      r0.node.props.motion?.kind === "motion" &&
      r1?.kind === "node" &&
      r1.node.props.motion?.kind === "motion"
    ) {
      assert.equal(r0.node.props.motion.delay, 0.1);
      assert.equal(r1.node.props.motion.delay, 0);
    }
  });

  test("lowers <For each={state.items}> with symbolic loop item bindings", () => {
    const state = createStateProxy<{ items: { title: string }[] }>();
    const raw = (
      <Box>
        <For each={state.items}>
          {(item) => <Label>Item: {item.title}</Label>}
        </For>
      </Box>
    );

    const ir = validateAndLowerNode(raw);
    const forNode = ir.children[0];
    assert.equal(forNode?.kind, "node");
    if (forNode?.kind === "node") {
      assert.equal(forNode.node.tag, "For");
      assert.deepEqual(forNode.node.props.each, { kind: "state", path: ["items"] });
      const body = forNode.node.children[0];
      assert.equal(body?.kind, "node");
      if (body?.kind === "node") {
        assert.deepEqual(body.node.children, [
          { kind: "text", value: "Item: " },
          { kind: "loop_item", var_name: "item", path: ["title"] },
        ]);
      }
    }
  });

  test("collects compile-time useUiState() and batch() actions without page.rs", () => {
    const ActionBtn = definePrimitive<{ onClick?: unknown; children?: unknown }>({
      tag: "ActionBtn",
      allowedProps: new Set(["on_press"]),
    });

    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      const [open, setOpen] = useUiState(true, "open");
      const [draft, setDraft] = useUiState("", "draft");
      const [items, setItems] = useUiState(["A"] as const, "items");

      const node = validateAndLowerNode(
        <Box>
          <Show when={open}>
            <Label>{draft}</Label>
          </Show>
          <ActionBtn onClick={batch(setItems.push(draft), setDraft.clear, setOpen.toggle)}>
            Submit
          </ActionBtn>
          {items.each((it) => (
            <Label>{it}</Label>
          ))}
        </Box>,
      );
      return { ir: node, decls: localStates.decls };
    });

    assert.equal(decls.length, 3);
    assert.deepEqual(decls[0], { id: "open", kind: "bool", initial: true });
    assert.deepEqual(decls[1], { id: "draft", kind: "string", initial: "" });
    assert.deepEqual(decls[2], { id: "items", kind: "string_list", initial: ["A"] });

    const btn = ir.children[1];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.equal(btn.node.props.on_press?.kind, "local_action");
      if (btn.node.props.on_press?.kind === "local_action") {
        assert.equal(btn.node.props.on_press.ops.length, 3);
        assert.equal(btn.node.props.on_press.ops[0]?.op, "push_from");
        assert.equal(btn.node.props.on_press.ops[1]?.op, "clear_string");
        assert.equal(btn.node.props.on_press.ops[2]?.op, "toggle");
      }
    }
  });

  test("registers clipboard effects, useTextEditor(), and useMarkdown() without page.rs", () => {
    const ActionBtn = definePrimitive<{ onClick?: unknown; children?: unknown }>({
      tag: "ActionBtn",
      allowedProps: new Set(["on_press"]),
    });

    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      const [title, setTitle] = useUiState("Hello", "title");
      const editor = useTextEditor("# Hello", "editor");
      const preview = useMarkdown("# Hello", "preview");
      void editor;
      void preview;

      const node = validateAndLowerNode(
        <Box>
          <ActionBtn onClick={batch(clipboard.write(title), clipboard.read(setTitle))}>
            Clip
          </ActionBtn>
        </Box>,
      );
      return { ir: node, decls: localStates.decls };
    });

    assert.ok(decls.some((d) => d.id === "editor" && d.kind === "text_editor"));
    assert.ok(decls.some((d) => d.id === "preview" && d.kind === "markdown_items"));

    const clipBtn = ir.children[0];
    assert.equal(clipBtn?.kind, "node");
    if (clipBtn?.kind === "node") {
      assert.equal(clipBtn.node.props.on_press?.kind, "local_action");
      if (clipBtn.node.props.on_press?.kind === "local_action") {
        assert.deepEqual(clipBtn.node.props.on_press.ops, [
          { op: "clipboard_write", value: { kind: "state", field: "title" } },
          { op: "clipboard_read", target_field: "title" },
        ]);
      }
    }
  });

  test("rejects JS ternary, logical, negation, and if-statement branching on symbolic model/state", () => {
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          "export default function P() { return model.loading ? <Box /> : <Box />; }",
          "p.tsx",
        ),
      StaticEvalError,
    );
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          "export default function P() { return !model.ready; }",
          "p.tsx",
        ),
      StaticEvalError,
    );
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          "export default function P({ state }) { if (state.flag) return <Box />; return <Box />; }",
          "p.tsx",
        ),
      StaticEvalError,
    );
  });

  test("collects useWindowTitle() and native widget focus/scroll operations", () => {
    const ActionBtn = definePrimitive<{ onClick?: unknown; children?: unknown }>({
      tag: "ActionBtn",
      allowedProps: new Set(["on_press"]),
    });

    const { ir, title } = runWithEvalContext(
      { allowedParams: ["section"] },
      ({ localStates }) => {
        const params = useParams<{ section: string }>();
        useWindowTitle("Settings · ", params.section);
        const node = validateAndLowerNode(
          <ActionBtn onClick={batch(focus("input-1"), focusNext(), focusPrevious(), blur(), snapToEnd("log"))}>
            Ops
          </ActionBtn>,
        );
        return { ir: node, title: localStates.windowTitle };
      },
    );

    assert.deepEqual(title, [
      { kind: "text", value: "Settings · " },
      { kind: "param", name: "section" },
    ]);
    assert.equal(ir.props.on_press?.kind, "local_action");
    if (ir.props.on_press?.kind === "local_action") {
      assert.deepEqual(ir.props.on_press.ops, [
        { op: "widget_focus", target_id: "input-1" },
        { op: "widget_focus_next" },
        { op: "widget_focus_previous" },
        { op: "widget_blur" },
        { op: "widget_snap_to_end", target_id: "log" },
      ]);
    }
  });

  test("lowers fluent BoolExpr/ListExpr control flow and indexed removeAt(idx) cleanly", () => {
    const Btn = definePrimitive<{ disabled?: unknown; onClick?: unknown; children?: unknown }>({
      tag: "Btn",
      allowedProps: new Set(["disabled", "on_press"]),
      allowStateChild: true,
    });

    const ir = runWithEvalContext({}, () => {
      const [loading] = useUiState(false, "loading");
      const [title] = useUiState("", "title");
      const [items, setItems] = useUiState(["alpha"], "items");

      const raw = (
        <Box>
          {loading.not().branch(<Label>Count: {items.len()}</Label>)}
          <Btn disabled={loading.or(title.isEmpty())}>Save</Btn>
          {items.isEmpty().branch(
            <Label>Empty</Label>,
            items.each((item, idx) => (
              <Btn onClick={setItems.removeAt(idx)}>
                #{idx} {item}
              </Btn>
            )),
          )}
        </Box>
      );
      return validateAndLowerNode(raw);
    });

    assert.equal(ir.children.length, 3);
    const showNotLoading = ir.children[0]!;
    assert.equal(showNotLoading.kind, "node");
    if (showNotLoading.kind === "node") {
      assert.equal(showNotLoading.node.tag, "Show");
      assert.deepEqual(showNotLoading.node.props.when, {
        kind: "expr",
        expr: {
          kind: "op_call",
          op: "not",
          args: [{ kind: "state", path: ["loading"], source: "ui" }],
        },
      });
    }

    const listBranch = ir.children[2]!;
    assert.equal(listBranch.kind, "node");
    if (listBranch.kind === "node") {
      assert.equal(listBranch.node.tag, "Show");
      assert.equal(listBranch.node.props.fallback?.kind, "node");
      if (listBranch.node.props.fallback?.kind === "node") {
        assert.equal(listBranch.node.props.fallback.node.tag, "For");
        const rowBtn = listBranch.node.props.fallback.node.children[0]!;
        assert.equal(rowBtn.kind, "node");
        if (rowBtn.kind === "node") {
          assert.deepEqual(rowBtn.node.props.on_press, {
            kind: "local_action",
            ops: [{ op: "remove_at", field: "items", index_var: "index" }],
          });
        }
      }
    }
  });

  test("bakes Bodymovin Lottie JSON with transforms, keyframes, Trim Paths, and path/frame deduplication", () => {
    const ref = localLottie({
      v: "5.7.4",
      fr: 30,
      ip: 0,
      op: 30,
      w: 100,
      h: 100,
      layers: [
        {
          ind: 1,
          ty: 4,
          ks: {
            o: { a: 0, k: 100 },
            r: { a: 0, k: 0 },
            p: { a: 0, k: [50, 50, 0] },
            a: { a: 0, k: [0, 0, 0] },
            s: { a: 0, k: [100, 100, 100] },
          },
          shapes: [
            {
              ty: "gr",
              it: [
                { ty: "el", p: { a: 0, k: [0, 0] }, s: { a: 0, k: [60, 60] } },
                {
                  ty: "tm",
                  s: { a: 0, k: 0 },
                  e: {
                    a: 1,
                    k: [
                      { t: 0, s: [0], e: [100] },
                      { t: 15, s: [100] },
                    ],
                  },
                  o: { a: 0, k: 0 },
                },
                { ty: "st", c: { a: 0, k: [0.1, 0.8, 0.5, 1] }, o: { a: 0, k: 100 }, w: { a: 0, k: 6 }, lc: 2, lj: 2 },
                { ty: "tr", p: { a: 0, k: [0, 0] }, a: { a: 0, k: [0, 0] }, s: { a: 0, k: [100, 100] }, r: { a: 0, k: 0 }, o: { a: 0, k: 100 } },
              ],
            },
          ],
          ip: 0,
          op: 30,
        },
      ],
    });

    assert.equal(ref.asset.width, 100);
    assert.equal(ref.asset.height, 100);
    assert.equal(ref.asset.timeline.length, 30);
    // Frames 15..29 are identical hold frames -> deduplicated cleanly!
    assert.ok(ref.asset.frames.length < ref.asset.timeline.length);
    assert.ok(ref.asset.ops.length > 0 && ref.asset.pts.length > 0);
  });

  test("folds static data-* rules and preserves dynamic data_styles through built-in Attribute Transform", () => {
    const StyledBtn = definePrimitive<BaseStyleSugarProps>({
      tag: "StyledBtn",
      allowedProps: new Set(["bg", "color", "border_color"]),
      interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
    });

    // Static data-active={true} folds at compile time with zero runtime data_styles.
    const staticIr = validateAndLowerNode(
      <StyledBtn
        data-active={true}
        class="bg-transparent data-[active]:bg-white dark:data-[active]:bg-zinc-800"
      />,
    );
    assert.equal(staticIr.data_styles, undefined);
    assert.deepEqual(staticIr.props.bg, { kind: "color", r: 255, g: 255, b: 255 });
    assert.ok(staticIr.dark?.props?.bg);

    // Dynamic symbolic binding emits data_styles.
    const model = createContractModelProxy<{
      view_mode: "editor" | "split";
      is_split(): boolean;
    }>({ getters: { is_split: {} } });

    const dynamicIr = validateAndLowerNode(
      <StyledBtn
        data-active={model.is_split()}
        data-mode={model.view_mode}
        class="bg-transparent data-[active]:bg-white data-[mode=split]:border-indigo-500"
      />,
    );
    assert.equal(dynamicIr.data_styles?.length, 2);
    assert.equal(dynamicIr.data_styles?.[0]?.attr, "active");
    assert.equal(dynamicIr.data_styles?.[0]?.cond.kind, "expr");
    assert.equal(dynamicIr.data_styles?.[1]?.attr, "mode");
    assert.equal(dynamicIr.data_styles?.[1]?.value, "split");
    assert.deepEqual(dynamicIr.data_styles?.[1]?.cond, {
      kind: "state",
      path: ["view_mode"],
      source: "data",
    });
  });

  test("parses Rust #[draki_model] / #[draki_actions] / #[draki_enum] contracts and generates typed TS bindings", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-contract-test-"));
    try {
      const rsPath = join(dir, "page.rs");
      const genPath = join(dir, ".draki", "page.gen.ts");
      await writeFile(
        rsPath,
        `use draki_contract::{draki_actions, draki_enum, draki_model};

#[draki_enum]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    Editor,
    #[default]
    Split,
    Preview,
}

#[draki_model]
#[derive(Debug, Default)]
pub struct State {
    #[draki(toggle)]
    pub sidebar_open: bool,
    #[draki(set)]
    pub view_mode: ViewMode,
    #[draki(set)]
    pub query: String,
    pub items: Vec<String>,
}

#[draki_actions]
impl State {
    pub fn is_split(&self) -> bool { self.view_mode == ViewMode::Split }
    pub fn visible_items(&self) -> Vec<String> { self.items.clone() }
    pub fn open_item(&mut self, idx: usize) { let _ = idx; }
    pub fn copy_all(&mut self) -> iced::Task<()> { iced::Task::none() }

    #[draki(on_mount, then = "on_saved")]
    pub fn save(&mut self) -> impl std::future::Future<Output = Result<String, String>> + Send + 'static {
        async move { Ok("ok".to_string()) }
    }

    pub fn on_saved(&mut self, res: Result<String, String>) { let _ = res; }
}
`,
        "utf8",
      );

      const spec = await parseRustContract(rsPath, genPath);
      assert.ok(spec);
      assert.equal(spec.structName, "State");
      assert.equal(spec.enums.length, 1);
      assert.deepEqual(
        spec.enums[0]?.variants.map((v) => v.value),
        ["editor", "split", "preview"],
      );
      assert.equal(spec.fields.find((f) => f.name === "sidebar_open")?.autoToggle, true);
      assert.equal(spec.fields.find((f) => f.name === "view_mode")?.enumName, "ViewMode");
      assert.equal(spec.methods.find((m) => m.name === "visible_items")?.isListReturn, true);
      assert.equal(spec.methods.find((m) => m.name === "copy_all")?.returnsTask, true);
      assert.equal(spec.methods.find((m) => m.name === "save")?.kind, "async_action");
      assert.equal(spec.methods.find((m) => m.name === "save")?.onMount, true);
      assert.equal(spec.methods.find((m) => m.name === "save")?.thenPayloadRustType, "Result<String, String>");
      assert.equal(spec.methods.find((m) => m.name === "on_saved")?.kind, "callback");

      const genTs = generateContractTs(spec);
      assert.match(genTs, /export type ViewMode = "editor" \| "split" \| "preview";/);
      assert.match(genTs, /toggleSidebarOpen: createContractAction<\[\]>\("ToggleSidebarOpen"\)/);
      assert.match(genTs, /setViewMode: createContractAction<\[value: StrInput<ViewMode>\]>\("SetViewMode", \{ payload: true, enumType: "ViewMode" \}\)/);
      assert.match(genTs, /openItem: createContractAction<\[idx: NumInput\]>\("OpenItem", \{ payload: true \}\)/);
      assert.match(genTs, /save: createContractAction<\[\]>\("Save"\)/);
      assert.doesNotMatch(genTs, /onSaved:/);

      // Runtime contract action helper works both directly (payload) and invoked (bound args).
      const setMode = createContractAction<[value: "editor" | "split"]>("SetViewMode", {
        payload: true,
        enumType: "ViewMode",
      });
      const ActionBtn = definePrimitive<{ onClick?: unknown; onChange?: unknown }>({
        tag: "ActionBtn",
        allowedProps: new Set(["on_press", "on_change"]),
      });
      const actionIr = validateAndLowerNode(
        <ActionBtn onClick={setMode("split")} onChange={setMode} />,
      );
      assert.deepEqual(actionIr.props.on_press, {
        kind: "contract_action",
        variant: "SetViewMode",
        args: [{ kind: "literal_string", value: "split" }],
        enumType: "ViewMode",
      });
      assert.deepEqual(actionIr.props.on_change, {
        kind: "contract_action",
        variant: "SetViewMode",
        acceptsPayload: true,
        enumType: "ViewMode",
      });
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("lowers fluent draki_ops expressions, useUiState, and mixed data+UI batch() with zero AST parsing", () => {
    const ActionBtn = definePrimitive<{ onClick?: unknown; children?: unknown }>({
      tag: "ActionBtn",
      allowedProps: new Set(["on_press"]),
      allowStateChild: true,
    });
    const model = createContractModelProxy<{
      files: import("../src/index.ts").ListExpr<string>;
      active_file: import("../src/index.ts").StrExpr;
      dirty: import("../src/index.ts").BoolExpr;
    }>({
      fields: { files: "list_str", active_file: "str", dirty: "bool" },
      getters: {},
    });
    const createFile = createContractAction<[name: import("../src/index.ts").StrInput]>("CreateFile");
    const openFile = createContractAction<[name: import("../src/index.ts").StrInput]>("OpenFile");

    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      const [query, setQuery] = useUiState("", "query");
      const [open, setOpen] = useUiState(false, "open");
      const trimmed = query.trim();
      const visible = model.files.filter((f) =>
        trimmed.isEmpty().or(f.containsCi(trimmed)),
      );
      const badge = model.dirty.select("Unsaved", "Saved");

      const node = validateAndLowerNode(
        <Box>
          <Label>{badge}</Label>
          {visible.isEmpty().branch(
            <Label>Empty</Label>,
            visible.each((file) => (
              <ActionBtn onClick={openFile(file)}>{file}</ActionBtn>
            )),
          )}
          <ActionBtn onClick={batch(createFile(query), setQuery.clear, setOpen(false))}>
            Create
          </ActionBtn>
        </Box>,
      );
      return { ir: node, decls: localStates.decls };
    });

    assert.equal(decls.length, 2);
    assert.equal(ir.children.length, 3);
    const label0 = ir.children[0];
    assert.equal(label0?.kind, "node");
    if (label0?.kind === "node") {
      assert.equal(label0.node.children[0]?.kind, "expr");
      if (label0.node.children[0]?.kind === "expr") {
        assert.equal(label0.node.children[0].expr.kind, "op_call");
        if (label0.node.children[0].expr.kind === "op_call") {
          assert.equal(label0.node.children[0].expr.op, "select_str");
        }
      }
    }
    const createBtn = ir.children[2];
    assert.equal(createBtn?.kind, "node");
    if (createBtn?.kind === "node") {
      assert.equal(createBtn.node.props.on_press?.kind, "combined_action");
      if (createBtn.node.props.on_press?.kind === "combined_action") {
        assert.equal(createBtn.node.props.on_press.actions.length, 2);
        assert.equal(createBtn.node.props.on_press.actions[0]?.kind, "contract_action");
        assert.equal(createBtn.node.props.on_press.actions[1]?.kind, "local_action");
      }
    }
  });

  test("lowers declarative pluginEffect, opener, notify, dialog, and screenshot into extensible plugin_effect ops", () => {
    const ActionBtn = definePrimitive<{ onClick?: unknown; children?: unknown }>({
      tag: "ActionBtn",
      allowedProps: new Set(["on_press"]),
    });

    const { ir, xml } = runWithEvalContext({ allowedParams: ["slug"] }, () => {
      const [filePath, setFilePath] = useUiState("", "filePath");
      const [shotPath, setShotPath] = useUiState("", "shotPath");
      const [status, setStatus] = useUiState("idle", "status");
      const [flag, setFlag] = useUiState(false, "flag");
      const params = useParams<{ slug: string }>();
      const pathname = usePathname();
      void flag;

      // Invalid pluginEffect arguments fail fast at compile time with specific diagnostics.
      assert.throws(
        () => pluginEffect("", "cmd"),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /non-empty alphanumeric\/hyphen\/underscore plugin identifier/.test(err.message),
      );
      assert.throws(
        () => pluginEffect("bad plugin!", "cmd"),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /non-empty alphanumeric\/hyphen\/underscore plugin identifier/.test(err.message),
      );
      assert.throws(
        () => pluginEffect("valid", ""),
        (err: unknown) =>
          err instanceof StaticEvalError && /requires a non-empty command name/.test(err.message),
      );
      assert.throws(
        () => pluginEffect("valid", "bad cmd!"),
        (err: unknown) =>
          err instanceof StaticEvalError && /requires a non-empty command name/.test(err.message),
      );
      assert.throws(
        () =>
          pluginEffect(
            "dialog",
            "pick_file",
            [],
            setFlag as unknown as import("../src/index.ts").StringSetter,
          ),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /targetSetter requires a string useUiState\(""\) setter/.test(err.message),
      );

      const node = validateAndLowerNode(
        <Box>
          <ActionBtn onClick={opener.openUrl("https://draki.dev")}>Docs</ActionBtn>
          <ActionBtn onClick={opener.openPath(filePath)}>Reveal</ActionBtn>
          <ActionBtn onClick={notify("Saved", pathname)}>Notify</ActionBtn>
          <ActionBtn onClick={batch(setStatus("picking"), dialog.openFile(setFilePath))}>
            Open
          </ActionBtn>
          <ActionBtn onClick={dialog.saveFile(setFilePath)}>Save As</ActionBtn>
          <ActionBtn onClick={screenshot.capturePrimary(setShotPath)}>Capture</ActionBtn>
          <ActionBtn
            onClick={pluginEffect("telemetry", "track", [params.slug, 42, true], setStatus)}
          >
            Track
          </ActionBtn>
        </Box>,
      );
      return { ir: node, xml: renderIrToXml(node) };
    });

    const opsOf = (idx: number) => {
      const child = ir.children[idx];
      assert.equal(child?.kind, "node");
      assert.equal(child.node.props.on_press?.kind, "local_action");
      return child.node.props.on_press.ops;
    };

    assert.deepEqual(opsOf(0), [
      {
        op: "plugin_effect",
        plugin: "opener",
        command: "open_url",
        args: [{ kind: "string", value: "https://draki.dev" }],
      },
    ]);
    assert.deepEqual(opsOf(1), [
      {
        op: "plugin_effect",
        plugin: "opener",
        command: "open_path",
        args: [{ kind: "state", field: "file_path" }],
      },
    ]);
    assert.deepEqual(opsOf(2), [
      {
        op: "plugin_effect",
        plugin: "notification",
        command: "send",
        args: [{ kind: "string", value: "Saved" }, { kind: "route_pathname" }],
      },
    ]);
    assert.deepEqual(opsOf(3), [
      { op: "set_string", field: "status", value: "picking" },
      {
        op: "plugin_effect",
        plugin: "dialog",
        command: "pick_file",
        args: [],
        target_field: "file_path",
      },
    ]);
    assert.deepEqual(opsOf(4), [
      {
        op: "plugin_effect",
        plugin: "dialog",
        command: "save_file",
        args: [],
        target_field: "file_path",
      },
    ]);
    assert.deepEqual(opsOf(5), [
      {
        op: "plugin_effect",
        plugin: "screenshot",
        command: "capture_primary",
        args: [],
        target_field: "shot_path",
      },
    ]);
    assert.deepEqual(opsOf(6), [
      {
        op: "plugin_effect",
        plugin: "telemetry",
        command: "track",
        args: [
          { kind: "param", name: "slug" },
          { kind: "number", value: 42 },
          { kind: "boolean", value: true },
        ],
        target_field: "status",
      },
    ]);

    assert.match(xml, /plugin:opener\.open_url/);
    assert.match(xml, /plugin:dialog\.pick_file-&gt;file_path/);
    assert.match(xml, /plugin:screenshot\.capture_primary-&gt;shot_path/);
  });

  test("lowers declarative windows.* multi-window effects with static and dynamic arguments", () => {
    const Btn = definePrimitive<{ onClick?: unknown }>({
      tag: "Btn",
      allowedProps: new Set(["on_press"]),
    });

    const { ir } = runWithEvalContext({}, (ctx) => {
      const [status, setStatus] = useUiState("", "status");
      const [label, _setLabel] = useUiState("inspector", "label");
      const [route, _setRoute] = useUiState("/inspector", "route");
      const [title, _setTitle] = useUiState("Dynamic Inspector", "title");
      const [width, _setWidth] = useUiState(640, "width");
      const [height, _setHeight] = useUiState(480, "height");
      const [pinned, setPinned] = useUiState(false, "pinned");
      const [sender, _setSender] = useUiState("tools", "sender");
      void pinned;

      // Non-string setters fail fast at compile time across windows.* helpers.
      const badSetter = setPinned as unknown as import("../src/index.ts").StringSetter;
      assert.throws(
        () => windows.open({ label: "bad" }, badSetter),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /targetSetter requires a string useUiState\(""\) setter/.test(err.message),
      );
      assert.throws(
        () => windows.list(badSetter),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /targetSetter requires a string useUiState\(""\) setter/.test(err.message),
      );
      assert.throws(
        () => windows.count(badSetter),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /targetSetter requires a string useUiState\(""\) setter/.test(err.message),
      );

      const root = validateAndLowerNode(
        <Column>
          <Btn
            onClick={windows.open(
              {
                label: "inspector",
                route: "/inspector",
                title: "Live Inspector",
                width: 520,
                height: 440,
                alwaysOnTop: true,
                focusIfExists: true,
              },
              setStatus,
            )}
          />
          <Btn onClick={windows.navigate(label, "/settings", setStatus)} />
          <Btn onClick={windows.setTitle(label, "Renamed", setStatus)} />
          <Btn onClick={windows.setSize(label, 800, 600, setStatus)} />
          <Btn onClick={windows.focus(label, setStatus)} />
          <Btn onClick={windows.close(label, setStatus)} />
          <Btn onClick={windows.closeAll(setStatus)} />
          <Btn onClick={windows.broadcast("sync", status)} />
          <Btn onClick={windows.send(label, "ping", "hello", "main")} />
          <Btn onClick={windows.list(setStatus)} />
          <Btn onClick={windows.count(setStatus)} />
          <Btn onClick={windows.open({ label: "minimal" })} />
          <Btn
            onClick={windows.open({
              label: "frameless",
              decorations: false,
              resizable: false,
              alwaysOnTop: true,
              focusIfExists: false,
            })}
          />
          <Btn
            onClick={windows.open({
              label,
              route,
              title,
              width,
              height,
              alwaysOnTop: pinned,
            })}
          />
          <Btn onClick={windows.setSize(label, width, height)} />
          <Btn onClick={windows.broadcast("sync", status, sender)} />
          <Btn onClick={windows.send(label, "ping", status, sender)} />
        </Column>,
      );
      return { ir: root, decls: ctx.localStates.decls };
    });

    const opsOf = (idx: number) => {
      const child = ir.children[idx];
      assert.equal(child?.kind, "node");
      assert.equal(child.node.props.on_press?.kind, "local_action");
      return child.node.props.on_press.ops;
    };

    assert.deepEqual(opsOf(0), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "open",
        args: [
          { kind: "string", value: "inspector" },
          { kind: "string", value: "/inspector" },
          { kind: "string", value: "Live Inspector" },
          { kind: "number", value: 520 },
          { kind: "number", value: 440 },
          { kind: "boolean", value: true },
          { kind: "boolean", value: true },
          { kind: "boolean", value: true },
          { kind: "boolean", value: true },
        ],
        target_field: "status",
      },
    ]);
    assert.deepEqual(opsOf(1), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "navigate",
        args: [
          { kind: "state", field: "label" },
          { kind: "string", value: "/settings" },
        ],
        target_field: "status",
      },
    ]);
    assert.deepEqual(opsOf(2), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "set_title",
        args: [
          { kind: "state", field: "label" },
          { kind: "string", value: "Renamed" },
        ],
        target_field: "status",
      },
    ]);
    assert.deepEqual(opsOf(3), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "set_size",
        args: [
          { kind: "state", field: "label" },
          { kind: "number", value: 800 },
          { kind: "number", value: 600 },
        ],
        target_field: "status",
      },
    ]);
    assert.deepEqual(opsOf(4), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "focus",
        args: [{ kind: "state", field: "label" }],
        target_field: "status",
      },
    ]);
    assert.deepEqual(opsOf(5), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "close",
        args: [{ kind: "state", field: "label" }],
        target_field: "status",
      },
    ]);
    assert.deepEqual(opsOf(6), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "close_all",
        args: [],
        target_field: "status",
      },
    ]);
    assert.deepEqual(opsOf(7), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "broadcast",
        args: [
          { kind: "string", value: "main" },
          { kind: "string", value: "sync" },
          { kind: "state", field: "status" },
        ],
      },
    ]);
    assert.deepEqual(opsOf(8), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "send_message",
        args: [
          { kind: "string", value: "main" },
          { kind: "state", field: "label" },
          { kind: "string", value: "ping" },
          { kind: "string", value: "hello" },
        ],
      },
    ]);
    assert.deepEqual(opsOf(9), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "list",
        args: [],
        target_field: "status",
      },
    ]);
    assert.deepEqual(opsOf(10), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "count",
        args: [],
        target_field: "status",
      },
    ]);
    // Minimal windows.open({ label }) uses documented defaults and omits target_field.
    assert.deepEqual(opsOf(11), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "open",
        args: [
          { kind: "string", value: "minimal" },
          { kind: "string", value: "/" },
          { kind: "string", value: "" },
          { kind: "number", value: 960 },
          { kind: "number", value: 640 },
          { kind: "boolean", value: true },
          { kind: "boolean", value: true },
          { kind: "boolean", value: false },
          { kind: "boolean", value: true },
        ],
      },
    ]);
    // Explicit false overrides are preserved instead of replaced by ?? defaults.
    assert.deepEqual(opsOf(12), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "open",
        args: [
          { kind: "string", value: "frameless" },
          { kind: "string", value: "/" },
          { kind: "string", value: "" },
          { kind: "number", value: 960 },
          { kind: "number", value: 640 },
          { kind: "boolean", value: false },
          { kind: "boolean", value: false },
          { kind: "boolean", value: true },
          { kind: "boolean", value: false },
        ],
      },
    ]);
    // Dynamic useUiState arguments for open, setSize, broadcast(from), and send(from).
    assert.deepEqual(opsOf(13), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "open",
        args: [
          { kind: "state", field: "label" },
          { kind: "state", field: "route" },
          { kind: "state", field: "title" },
          { kind: "state", field: "width" },
          { kind: "state", field: "height" },
          { kind: "boolean", value: true },
          { kind: "boolean", value: true },
          { kind: "state", field: "pinned" },
          { kind: "boolean", value: true },
        ],
      },
    ]);
    assert.deepEqual(opsOf(14), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "set_size",
        args: [
          { kind: "state", field: "label" },
          { kind: "state", field: "width" },
          { kind: "state", field: "height" },
        ],
      },
    ]);
    assert.deepEqual(opsOf(15), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "broadcast",
        args: [
          { kind: "state", field: "sender" },
          { kind: "string", value: "sync" },
          { kind: "state", field: "status" },
        ],
      },
    ]);
    assert.deepEqual(opsOf(16), [
      {
        op: "plugin_effect",
        plugin: "multi-window",
        command: "send_message",
        args: [
          { kind: "state", field: "sender" },
          { kind: "state", field: "label" },
          { kind: "string", value: "ping" },
          { kind: "state", field: "status" },
        ],
      },
    ]);
  });
  test("parses catch-all, optional catch-all, dynamic, and route-group segments and enforces specificity precedence", () => {
    assert.deepEqual(parseDirSegment("docs"), { kind: "static", name: "docs" });
    assert.deepEqual(parseDirSegment("[id]"), { kind: "dynamic", name: "id" });
    assert.deepEqual(parseDirSegment("[...slug]"), { kind: "catch_all", name: "slug" });
    assert.deepEqual(parseDirSegment("[[...slug]]"), { kind: "optional_catch_all", name: "slug" });
    assert.deepEqual(parseDirSegment("(marketing)"), { kind: "group", name: "marketing" });
    assert.deepEqual(parseDirSegment("[...docPath]"), { kind: "catch_all", name: "doc_path" });

    for (const [invalid, pattern] of [
      ["[]", /Invalid dynamic route parameter/],
      ["[...]", /Invalid catch-all route parameter/],
      ["[[...]]", /Invalid optional catch-all route parameter/],
      ["[[slug]]", /Expected "\[\[\.\.\.param\]\]"/],
      ["[...123bad]", /Invalid catch-all route parameter/],
      ["[[...a.b]]", /Invalid optional catch-all route parameter/],
      ["[unbalanced", /Unbalanced brackets/],
      ["()", /Invalid route group directory/],
      ["(bad group)", /Invalid route group directory/],
      ["(unbalanced", /Unbalanced parentheses/],
    ] as const) {
      assert.throws(
        () => parseDirSegment(invalid),
        (err) => err instanceof StaticEvalError && pattern.test(err.message),
      );
    }

    assert.throws(
      () =>
        validateRouteSegments([
          { kind: "static", name: "docs" },
          { kind: "catch_all", name: "slug" },
          { kind: "static", name: "extra" },
        ]),
      (err) => err instanceof StaticEvalError && /must be the terminal segment/.test(err.message),
    );
    assert.throws(
      () =>
        validateRouteSegments([
          { kind: "optional_catch_all", name: "slug" },
          { kind: "dynamic", name: "id" },
        ]),
      (err) => err instanceof StaticEvalError && /must be the terminal segment/.test(err.message),
    );
    assert.throws(
      () =>
        validateRouteSegments([
          { kind: "dynamic", name: "slug" },
          { kind: "catch_all", name: "slug" },
        ]),
      (err) => err instanceof StaticEvalError && /Duplicate route parameter "slug"/.test(err.message),
    );
    assert.throws(
      () => validateRouteSegments([{ kind: "dynamic", name: "123bad" }]),
      (err) => err instanceof StaticEvalError && /Invalid route parameter identifier/.test(err.message),
    );

    // Prefix specificity puts static `docs` before deeper dynamic `[org]/[repo]`, and `docs/guides` before `docs`.
    assert.ok(
      comparePrefixSpecificity(
        [{ kind: "static", name: "docs" }],
        [
          { kind: "dynamic", name: "org" },
          { kind: "dynamic", name: "repo" },
        ],
      ) < 0,
    );
    assert.ok(
      comparePrefixSpecificity(
        [
          { kind: "static", name: "docs" },
          { kind: "static", name: "guides" },
        ],
        [{ kind: "static", name: "docs" }],
      ) < 0,
    );

    const routes = [
      {
        variantName: "DocsOptionalCatchAllSlug",
        segments: [
          { kind: "static" as const, name: "docs" },
          { kind: "optional_catch_all" as const, name: "slug" },
        ],
      },
      {
        variantName: "DocsCatchAllSlug",
        segments: [
          { kind: "static" as const, name: "docs" },
          { kind: "catch_all" as const, name: "slug" },
        ],
      },
      {
        variantName: "DocsSlug",
        segments: [
          { kind: "static" as const, name: "docs" },
          { kind: "dynamic" as const, name: "slug" },
        ],
      },
      {
        variantName: "DocsIntro",
        segments: [
          { kind: "static" as const, name: "docs" },
          { kind: "static" as const, name: "intro" },
        ],
      },
    ];

    // Specificity ordering: static > dynamic > catch_all > optional_catch_all
    const sorted = [...routes].sort((a, b) => compareRouteSpecificity(a.segments, b.segments));
    assert.deepEqual(
      sorted.map((r) => r.variantName),
      ["DocsIntro", "DocsSlug", "DocsCatchAllSlug", "DocsOptionalCatchAllSlug"],
    );

    assert.deepEqual(matchHrefToRoute("/docs/intro", routes), {
      variantName: "DocsIntro",
      params: [],
    });
    assert.deepEqual(matchHrefToRoute("/docs/guide", routes), {
      variantName: "DocsSlug",
      params: [["slug", "guide"]],
    });
    assert.deepEqual(matchHrefToRoute("/docs/a/b", routes), {
      variantName: "DocsCatchAllSlug",
      params: [["slug", "a/b"]],
    });
    assert.deepEqual(matchHrefToRoute("/docs", routes), {
      variantName: "DocsOptionalCatchAllSlug",
      params: [["slug", ""]],
    });

    // Exact static "/docs" outranks optional catch-all "/docs/[[...slug]]".
    const exactAndOpt = [
      routes[0]!,
      { variantName: "Docs", segments: [{ kind: "static" as const, name: "docs" }] },
    ];
    assert.deepEqual(matchHrefToRoute("/docs", exactAndOpt), {
      variantName: "Docs",
      params: [],
    });
    assert.deepEqual(matchHrefToRoute("/docs/a/b", exactAndOpt), {
      variantName: "DocsOptionalCatchAllSlug",
      params: [["slug", "a/b"]],
    });

    // Root optional catch-all matches "/", pure catch-all rejects "/", empty inner segments rejected,
    // and dynamic prefix + catch-all extracts both params.
    assert.deepEqual(
      matchHrefToRoute("/", [
        { variantName: "OptionalCatchAllSlug", segments: [{ kind: "optional_catch_all", name: "slug" }] },
      ]),
      { variantName: "OptionalCatchAllSlug", params: [["slug", ""]] },
    );
    assert.equal(
      matchHrefToRoute("/", [
        { variantName: "CatchAllSlug", segments: [{ kind: "catch_all", name: "slug" }] },
      ]),
      null,
    );
    assert.equal(matchHrefToRoute("/docs/a//b", routes), null);
    assert.deepEqual(
      matchHrefToRoute("/acme/repo/issues", [
        {
          variantName: "OrgCatchAllPath",
          segments: [
            { kind: "dynamic", name: "org" },
            { kind: "catch_all", name: "path" },
          ],
        },
      ]),
      {
        variantName: "OrgCatchAllPath",
        params: [
          ["org", "acme"],
          ["path", "repo/issues"],
        ],
      },
    );

    // Pure catch-all does NOT match 0 segments ("/docs").
    const onlyCatchAll = [routes[1]!];
    assert.equal(matchHrefToRoute("/docs", onlyCatchAll), null);
    assert.deepEqual(matchHrefToRoute("/docs/x/y/z", onlyCatchAll), {
      variantName: "DocsCatchAllSlug",
      params: [["slug", "x/y/z"]],
    });
  });

  test("discovers route groups with isolated layouts, catch-all routes, boundary files, and rejects group collisions & non-terminal catch-all", async () => {
    const coreEntry = resolve(import.meta.dirname, "../src/index.ts");
    const jsxEntry = resolve(import.meta.dirname, "../src/jsx-runtime.ts");
    const rootTmp = await mkdtemp(join(tmpdir(), "draki-router-adv-"));
    try {
      const appDir = join(rootTmp, "app");
      await mkdir(join(appDir, "(marketing)", "about"), { recursive: true });
      await mkdir(join(appDir, "(app)", "dashboard"), { recursive: true });
      await mkdir(join(appDir, "docs", "[...slug]"), { recursive: true });
      await mkdir(join(appDir, "wiki", "[[...path]]"), { recursive: true });

      const layoutSrc = (label: string) =>
        `import { Column, Text } from ${JSON.stringify(coreEntry)};
import { jsx, jsxs } from ${JSON.stringify(jsxEntry)};
export default function Layout({ children }: { children: unknown }) {
  return jsxs(Column, { children: [jsx(Text, { children: ${JSON.stringify(label)} }), children] });
}`;
      const pageSrc = (label: string) =>
        `import { Text } from ${JSON.stringify(coreEntry)};
import { jsx } from ${JSON.stringify(jsxEntry)};
export default function Page() { return jsx(Text, { children: ${JSON.stringify(label)} }); }`;

      await writeFile(join(appDir, "layout.tsx"), layoutSrc("RootLayout"));
      await writeFile(join(appDir, "page.tsx"), pageSrc("HomePage"));
      await writeFile(join(appDir, "not-found.tsx"), pageSrc("RootNotFound"));
      await writeFile(join(appDir, "(marketing)", "layout.tsx"), layoutSrc("MarketingLayout"));
      await writeFile(join(appDir, "(marketing)", "about", "page.tsx"), pageSrc("AboutPage"));
      await writeFile(join(appDir, "(app)", "layout.tsx"), layoutSrc("AppLayout"));
      await writeFile(join(appDir, "(app)", "dashboard", "page.tsx"), pageSrc("DashboardPage"));
      await writeFile(join(appDir, "(app)", "loading.tsx"), pageSrc("AppLoading"));
      await writeFile(
        join(appDir, "(app)", "error.tsx"),
        `import { Button, Column, Text, useRoute } from ${JSON.stringify(coreEntry)};
import { jsx, jsxs } from ${JSON.stringify(jsxEntry)};
export default function AppError() {
  const route = useRoute();
  return jsxs(Column, {
    children: [
      jsx(Text, { children: route.errorMessage }),
      jsx(Button, { onClick: route.clearError, children: "Retry" }),
    ],
  });
}`,
      );
      await writeFile(
        join(appDir, "docs", "[...slug]", "page.tsx"),
        `import { Text, useParams } from ${JSON.stringify(coreEntry)};
import { jsx } from ${JSON.stringify(jsxEntry)};
export default function DocsCatchAll() {
  const params = useParams<{ slug: string }>();
  return jsx(Text, { children: params.slug });
}`,
      );
      await writeFile(join(appDir, "docs", "not-found.tsx"), pageSrc("DocsNotFound"));
      await writeFile(
        join(appDir, "wiki", "[[...path]]", "page.tsx"),
        `import { Text, useParams } from ${JSON.stringify(coreEntry)};
import { jsx } from ${JSON.stringify(jsxEntry)};
export default function WikiOpt() {
  const params = useParams<{ path: string }>();
  return jsx(Text, { children: params.path });
}`,
      );

      const tree = await discoverAndEvaluateAppTree(appDir);

      // Verify layouts: root, (marketing), (app) with distinct module/field names
      assert.deepEqual(
        tree.layouts.map((l) => l.moduleName),
        ["layout_root", "layout_group_app", "layout_group_marketing"],
      );

      const about = tree.pages.find((p) => p.variantName === "About");
      const dashboard = tree.pages.find((p) => p.variantName === "Dashboard");
      const docs = tree.pages.find((p) => p.variantName === "DocsCatchAllSlug");
      const wiki = tree.pages.find((p) => p.variantName === "WikiOptionalCatchAllPath");
      assert.ok(about && dashboard && docs && wiki);

      // Group layouts stay isolated by tree lineage!
      assert.deepEqual(
        about.layoutIndices.map((i) => tree.layouts[i]!.moduleName),
        ["layout_root", "layout_group_marketing"],
      );
      assert.deepEqual(
        dashboard.layoutIndices.map((i) => tree.layouts[i]!.moduleName),
        ["layout_root", "layout_group_app"],
      );
      assert.deepEqual(about.segments, [{ kind: "static", name: "about" }]);
      assert.deepEqual(dashboard.segments, [{ kind: "static", name: "dashboard" }]);
      assert.deepEqual(docs.segments, [
        { kind: "static", name: "docs" },
        { kind: "catch_all", name: "slug" },
      ]);
      assert.deepEqual(wiki.segments, [
        { kind: "static", name: "wiki" },
        { kind: "optional_catch_all", name: "path" },
      ]);
      assert.deepEqual(docs.params, ["slug"]);
      assert.deepEqual(wiki.params, ["path"]);

      // Verify discovered route boundary entries including segments, fsSegments, and layoutIndices
      assert.deepEqual(
        tree.notFoundEntries?.map((e) => ({
          moduleName: e.moduleName,
          segments: e.segments,
          layouts: e.layoutIndices.map((i) => tree.layouts[i]!.moduleName),
        })),
        [
          { moduleName: "not_found_root", segments: [], layouts: ["layout_root"] },
          {
            moduleName: "not_found_docs",
            segments: [{ kind: "static", name: "docs" }],
            layouts: ["layout_root"],
          },
        ],
      );
      for (const [entry, expectedMod] of [
        [tree.loadingEntries?.[0], "loading_group_app"],
        [tree.errorEntries?.[0], "error_group_app"],
      ] as const) {
        assert.ok(entry);
        assert.equal(entry.moduleName, expectedMod);
        assert.deepEqual(entry.segments, []);
        assert.deepEqual(entry.fsSegments, [{ kind: "group", name: "app" }]);
        assert.deepEqual(
          entry.layoutIndices.map((i) => tree.layouts[i]!.moduleName),
          ["layout_root", "layout_group_app"],
        );
      }

      // Duplicate effective URL pattern across route groups throws StaticEvalError
      const dupDir = join(rootTmp, "dup-app");
      await mkdir(join(dupDir, "(a)", "about"), { recursive: true });
      await mkdir(join(dupDir, "(b)", "about"), { recursive: true });
      await writeFile(join(dupDir, "(a)", "about", "page.tsx"), pageSrc("A"));
      await writeFile(join(dupDir, "(b)", "about", "page.tsx"), pageSrc("B"));
      await assert.rejects(
        () => discoverAndEvaluateAppTree(dupDir),
        (err) => err instanceof StaticEvalError && /Duplicate route URL pattern "\/about"/.test(err.message),
      );

      // Duplicate dynamic URL pattern across groups ((a)/users/[id] vs (b)/users/[slug]) throws
      const dupDynDir = join(rootTmp, "dup-dyn");
      await mkdir(join(dupDynDir, "(a)", "users", "[id]"), { recursive: true });
      await mkdir(join(dupDynDir, "(b)", "users", "[slug]"), { recursive: true });
      await writeFile(join(dupDynDir, "(a)", "users", "[id]", "page.tsx"), pageSrc("A"));
      await writeFile(join(dupDynDir, "(b)", "users", "[slug]", "page.tsx"), pageSrc("B"));
      await assert.rejects(
        () => discoverAndEvaluateAppTree(dupDynDir),
        (err) => err instanceof StaticEvalError && /Duplicate route URL pattern/.test(err.message),
      );

      // Duplicate root pattern ((a)/page.tsx vs page.tsx) throws
      const dupRootDir = join(rootTmp, "dup-root");
      await mkdir(join(dupRootDir, "(a)"), { recursive: true });
      await writeFile(join(dupRootDir, "page.tsx"), pageSrc("Root"));
      await writeFile(join(dupRootDir, "(a)", "page.tsx"), pageSrc("GroupRoot"));
      await assert.rejects(
        () => discoverAndEvaluateAppTree(dupRootDir),
        (err) => err instanceof StaticEvalError && /Duplicate route URL pattern "\/"/.test(err.message),
      );

      // Nested segment under [...slug] or [[...path]] throws StaticEvalError
      const badCatchAll = join(rootTmp, "bad-catchall");
      await mkdir(join(badCatchAll, "docs", "[...slug]", "nested"), { recursive: true });
      await writeFile(join(badCatchAll, "docs", "[...slug]", "nested", "page.tsx"), pageSrc("Bad"));
      await assert.rejects(
        () => discoverAndEvaluateAppTree(badCatchAll),
        (err) => err instanceof StaticEvalError && /must be the terminal segment/.test(err.message),
      );

      const badOptCatchAll = join(rootTmp, "bad-opt-catchall");
      await mkdir(join(badOptCatchAll, "wiki", "[[...path]]", "nested"), { recursive: true });
      await writeFile(join(badOptCatchAll, "wiki", "[[...path]]", "nested", "page.tsx"), pageSrc("BadOpt"));
      await assert.rejects(
        () => discoverAndEvaluateAppTree(badOptCatchAll),
        (err) => err instanceof StaticEvalError && /must be the terminal segment/.test(err.message),
      );
      // Duplicate not-found prefix across route groups throws StaticEvalError
      const dupNfDir = join(rootTmp, "dup-not-found");
      await mkdir(join(dupNfDir, "(a)", "docs"), { recursive: true });
      await mkdir(join(dupNfDir, "(b)", "docs"), { recursive: true });
      await writeFile(join(dupNfDir, "page.tsx"), pageSrc("Home"));
      await writeFile(join(dupNfDir, "(a)", "docs", "not-found.tsx"), pageSrc("NF-A"));
      await writeFile(join(dupNfDir, "(b)", "docs", "not-found.tsx"), pageSrc("NF-B"));
      await assert.rejects(
        () => discoverAndEvaluateAppTree(dupNfDir),
        (err) => err instanceof StaticEvalError && /Duplicate not-found boundary/.test(err.message),
      );
    } finally {
      await rm(rootTmp, { recursive: true, force: true });
    }
  });

  test("lowers extended useRoute() boundary state & actions (isLoading, hasError, errorMessage, clearError, setLoading, setError)", () => {
    const { ir, xml, title } = runWithEvalContext({}, (ctx) => {
      const route = useRoute();
      useWindowTitle("Error: ", route.errorMessage);
      const node = validateAndLowerNode(
        <Box>
          <Show when={route.isLoading}>
            <Label>Loading...</Label>
          </Show>
          <Show when={route.hasError}>
            <Label>{route.errorMessage}</Label>
          </Show>
          <Action onClick={route.clearError}>Clear</Action>
          <Action onClick={route.setLoading(true)}>Start Loading</Action>
          <Action onClick={route.setError("Network timeout")}>Fail</Action>
          <Action onClick={route.setError(null)}>Reset Error</Action>
        </Box>,
      );
      return { ir: node, xml: renderIrToXml(node), title: ctx.localStates.windowTitle };
    });

    assert.equal(ir.children.length, 6);
    assert.deepEqual(title, [
      { kind: "text", value: "Error: " },
      { kind: "route_error_message" },
    ]);
    assert.match(xml, /when="route\.is_loading"/);
    assert.match(xml, /when="route\.has_error"/);
    assert.match(xml, /<RouteErrorMessage \/>/);

    const actionProps = ir.children.slice(2).map((child) => {
      assert.equal(child.kind, "node");
      return child.node.props.on_press;
    });
    assert.deepEqual(actionProps, [
      { kind: "router_action", action: "clear_error" },
      { kind: "router_action", action: "set_loading", value: true },
      { kind: "router_action", action: "set_error", message: "Network timeout" },
      { kind: "router_action", action: "set_error", message: null },
    ]);

    assert.throws(
      () => runWithEvalContext({}, () => useRoute().setLoading("yes" as unknown as boolean)),
      (err) => err instanceof StaticEvalError && /static boolean literal/.test(err.message),
    );
    assert.throws(
      () => runWithEvalContext({}, () => useRoute().setError(42 as unknown as string)),
      (err) => err instanceof StaticEvalError && /static string or null/.test(err.message),
    );
  });

  test("skips internal @draki/core frames (monorepo & node_modules) when resolving image, font, and lottie caller directories", async () => {
    const monorepoImageStack = [
      "Error",
      "    at detectImageCallerDir (/repo/packages/core/src/images.ts:116:17)",
      "    at registerImageFromPath (/repo/packages/core/src/images.ts:132:5)",
      "    at lowerSrcProp (/repo/packages/core/src/guard/prop_helpers.ts:230:40)",
      "    at lowerExplicitProp (/repo/packages/core/src/guard/prop_lower.ts:55:12)",
      "    at validateAndLowerNode (/repo/packages/core/src/guard.ts:390:10)",
      "    at DemoPage (/workspace/demo/app/hero/page.tsx?t=1700000-1:12:5)",
    ].join("\n");
    assert.equal(detectImageCallerDirFromStack(monorepoImageStack), "/workspace/demo/app/hero");

    // Outer non-internal caller frame AFTER `eval.ts` proves `evalEntryDir` short-circuits at `eval.ts`
    // rather than falling through to `/workspace/runner-caller.ts`.
    const publishedEvalStack = [
      "Error",
      "    at detectCallerDir (file:///app/node_modules/@draki/core/src/caller_dir.ts:80:17)",
      "    at lowerSrcProp (file:///app/node_modules/@draki/core/src/guard/prop_helpers.ts:230:40)",
      "    at validateAndLowerNode (file:///app/node_modules/@draki/core/dist/guard.js:390:10)",
      "    at evaluatePageFile (file:///app/node_modules/@draki/core/src/eval.ts:160:12)",
      "    at runTest (/workspace/runner-caller.ts:99:3)",
    ].join("\n");
    const allInternalStack = [
      "Error",
      "    at detectCallerDir (file:///app/node_modules/@draki/core/src/caller_dir.ts:80:17)",
      "    at evaluatePageFile (file:///app/node_modules/@draki/core/src/eval.ts:160:12)",
      "    at runRunner (file:///app/node_modules/@draki/core/src/runner.ts:394:18)",
    ].join("\n");

    const parenPathStack = [
      "Error",
      "    at detectCallerDir (/repo/packages/core/src/caller_dir.ts:80:17)",
      "    at Page (/Users/dev/My App (v2)/app/page.tsx?t=1700000-1:12:5)",
    ].join("\n");
    const mdxFrameStack = [
      "Error",
      "    at detectCallerDir (file:///app/node_modules/@draki/core/src/caller_dir.ts:80:17)",
      "    at MDXContent (/app/docs/guide/page.mdx:8:3)",
    ].join("\n");
    const windowsBackslashStack = [
      "Error",
      "    at registerImageFromPath (C:\\repo\\node_modules\\@draki\\core\\src\\images.ts:132:5)",
      "    at lowerSrcProp (C:\\repo\\node_modules\\@draki\\core\\src\\guard\\prop_helpers.ts:230:40)",
      "    at Page (C:\\repo\\app\\home\\page.tsx:10:5)",
    ].join("\n");
    const windowsForwardSlashStack = [
      "Error",
      "    at localFont (C:/repo/node_modules/@draki/core/src/fonts.ts:360:5)",
      "    at Page (C:/repo/app/home/page.tsx:10:5)",
    ].join("\n");

    for (const detector of [
      detectImageCallerDirFromStack,
      detectFontCallerDirFromStack,
      detectLottieCallerDirFromStack,
    ]) {
      assert.equal(detector(publishedEvalStack, "/app/src/pages/home"), "/app/src/pages/home");
      assert.equal(detector(publishedEvalStack), "/workspace");
      assert.equal(detector(parenPathStack), "/Users/dev/My App (v2)/app");
      assert.equal(detector(mdxFrameStack), "/app/docs/guide");
      assert.equal(detector(windowsBackslashStack), "C:\\repo\\app\\home");
      assert.equal(detector(windowsForwardSlashStack), "C:/repo/app/home");
      assert.equal(detector(""), undefined);
      assert.equal(detector(allInternalStack), undefined);
    }

    const publishedFontStack = [
      "Error",
      "    at detectCallerDir (file:///app/node_modules/.pnpm/@draki+core@0.1.0/node_modules/@draki/core/src/fonts.ts:200:17)",
      "    at localFont (file:///app/node_modules/.pnpm/@draki+core@0.1.0/node_modules/@draki/core/src/fonts.ts:415:10)",
      "    at file:///app/src/theme/fonts.ts?t=1700000-2:4:22",
    ].join("\n");
    assert.equal(detectFontCallerDirFromStack(publishedFontStack), "/app/src/theme");

    const publishedLottieStack = [
      "Error",
      "    at detectLottieCallerDir (file:///app/node_modules/@draki/core/src/lottie/bake.ts:210:17)",
      "    at lowerSrcProp (file:///app/node_modules/@draki/core/src/guard/prop_helpers.ts:215:19)",
      "    at jsx (file:///app/node_modules/@draki/core/src/jsx-runtime.ts:201:12)",
      "    at HeroCard (/app/src/components/HeroCard.tsx:18:9)",
    ].join("\n");
    assert.equal(detectLottieCallerDirFromStack(publishedLottieStack), "/app/src/components");

    // End-to-end relative resolution via evaluatePageFile inside os.tmpdir() for <Image src="./...">,
    // <Lottie src="./...">, localImage()/localLottie()/localFont() in both page and child component.
    const tmp = await createTempTsxFixture("draki-asset-caller-");
    try {
      const appDir = join(tmp, "app");
      const compDir = join(tmp, "components");
      await mkdir(appDir, { recursive: true });
      await mkdir(compDir, { recursive: true });

      const fakePng = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x01]);
      const fakeCardPng = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x02]);
      const fakeTtf = Buffer.from([0x00, 0x01, 0x00, 0x00, 0x00, 0x01]);
      const fakeCompTtf = Buffer.from([0x00, 0x01, 0x00, 0x00, 0x00, 0x02]);
      const makeSolidLottie = (size: number, color: string) =>
        JSON.stringify({
          v: "5.7.4",
          fr: 30,
          ip: 0,
          op: 10,
          w: size,
          h: size,
          layers: [
            {
              ind: 1,
              ty: 1,
              sc: color,
              sw: size,
              sh: size,
              ks: {
                o: { a: 0, k: 100 },
                r: { a: 0, k: 0 },
                p: { a: 0, k: [0, 0, 0] },
                a: { a: 0, k: [0, 0, 0] },
                s: { a: 0, k: [100, 100, 100] },
              },
              ip: 0,
              op: 10,
            },
          ],
        });

      await writeFile(join(appDir, "hero.png"), fakePng);
      await writeFile(join(appDir, "spin.json"), makeSolidLottie(40, "#10b981"));
      await writeFile(join(appDir, "sample.ttf"), fakeTtf);
      await writeFile(join(compDir, "badge.png"), fakeCardPng);
      await writeFile(join(compDir, "comp-spin.json"), makeSolidLottie(24, "#6366f1"));
      await writeFile(join(compDir, "comp.ttf"), fakeCompTtf);

      await writeFile(
        join(compDir, "Badge.tsx"),
        `${TSX_PRAGMA}import { Column, Image, Lottie, Text, localFont, localImage, localLottie } from "@draki/core";
const badgeImg = localImage("./badge.png");
const compLottie = localLottie("./comp-spin.json");
const compFont = localFont({ family: "CompTestFont", files: "./comp.ttf" });
export function Badge() {
  return (
    <Column>
      <Image src={badgeImg} />
      <Lottie src={compLottie} />
      <Text style={{ fontFamily: compFont }}>Badge</Text>
    </Column>
  );
}
`,
      );
      await writeFile(
        join(appDir, "page.tsx"),
        `${TSX_PRAGMA}import { Column, Image, Lottie, Text, localFont } from "@draki/core";
import { Badge } from "../components/Badge.tsx";
export default function Page() {
  const sampleFont = localFont({ family: "SampleTestFont", files: "./sample.ttf" });
  return (
    <Column>
      <Image src="./hero.png" />
      <Lottie src="./spin.json" />
      <Badge />
      <Text style={{ fontFamily: sampleFont }}>Hi</Text>
    </Column>
  );
}
`,
      );

      const doc = await evaluatePageFile({ entry: join(appDir, "page.tsx") });
      assert.equal(doc.root.tag, "Column");
      assert.equal(doc.root.children.length, 4);
      const imgNode = doc.root.children[0];
      const lottieNode = doc.root.children[1];
      const badgeCol = doc.root.children[2];
      const textNode = doc.root.children[3];
      assert.equal(imgNode?.kind, "node");
      assert.equal(lottieNode?.kind, "node");
      assert.equal(badgeCol?.kind, "node");
      assert.equal(textNode?.kind, "node");
      if (
        imgNode?.kind === "node" &&
        lottieNode?.kind === "node" &&
        badgeCol?.kind === "node" &&
        textNode?.kind === "node"
      ) {
        assert.equal(imgNode.node.props.src?.kind, "image_asset");
        if (imgNode.node.props.src?.kind === "image_asset") {
          assert.match(imgNode.node.props.src.file_name, /^hero-[0-9a-f]{8}\.png$/);
          const regImg = resolveRegisteredImage(imgNode.node.props.src.file_name);
          assert.deepEqual(Buffer.from(regImg?.bytes ?? []), fakePng);
        }

        assert.equal(lottieNode.node.props.src?.kind, "lottie_asset");
        let pageLottieId = "";
        if (lottieNode.node.props.src?.kind === "lottie_asset") {
          pageLottieId = lottieNode.node.props.src.asset_id;
          assert.match(pageLottieId, /^lottie-[0-9a-f]{10}$/);
          const baked = resolveRegisteredLottie(pageLottieId);
          assert.equal(baked?.width, 40);
          assert.equal(baked?.height, 40);
        }

        const badgeImgNode = badgeCol.node.children[0];
        const badgeLottieNode = badgeCol.node.children[1];
        const badgeTextNode = badgeCol.node.children[2];
        assert.equal(badgeImgNode?.kind, "node");
        assert.equal(badgeLottieNode?.kind, "node");
        assert.equal(badgeTextNode?.kind, "node");
        if (
          badgeImgNode?.kind === "node" &&
          badgeLottieNode?.kind === "node" &&
          badgeTextNode?.kind === "node"
        ) {
          assert.equal(badgeImgNode.node.props.src?.kind, "image_asset");
          if (badgeImgNode.node.props.src?.kind === "image_asset") {
            assert.match(badgeImgNode.node.props.src.file_name, /^badge-[0-9a-f]{8}\.png$/);
            const regBadge = resolveRegisteredImage(badgeImgNode.node.props.src.file_name);
            assert.deepEqual(Buffer.from(regBadge?.bytes ?? []), fakeCardPng);
          }

          assert.equal(badgeLottieNode.node.props.src?.kind, "lottie_asset");
          if (badgeLottieNode.node.props.src?.kind === "lottie_asset") {
            const compLottieId = badgeLottieNode.node.props.src.asset_id;
            assert.match(compLottieId, /^lottie-[0-9a-f]{10}$/);
            assert.notEqual(compLottieId, pageLottieId);
            const bakedComp = resolveRegisteredLottie(compLottieId);
            assert.equal(bakedComp?.width, 24);
            assert.equal(bakedComp?.height, 24);
          }

          assert.deepEqual(badgeTextNode.node.props.font_family, {
            kind: "string",
            value: "CompTestFont",
          });
          const regCompFont = resolveRegisteredFont("CompTestFont");
          assert.equal(regCompFont?.files.length, 1);
          assert.deepEqual(Buffer.from(regCompFont?.files[0]?.bytes ?? []), fakeCompTtf);
        }

        assert.deepEqual(textNode.node.props.font_family, {
          kind: "string",
          value: "SampleTestFont",
        });
        const regSampleFont = resolveRegisteredFont("SampleTestFont");
        assert.equal(regSampleFont?.files.length, 1);
        assert.deepEqual(Buffer.from(regSampleFont?.files[0]?.bytes ?? []), fakeTtf);
      }

      // Missing image reports out-of-repo appDir as the first searched directory, never internal @draki/core paths.
      await writeFile(
        join(appDir, "missing.tsx"),
        `${TSX_PRAGMA}import { Image } from "@draki/core";
export default function MissingPage() {
  return <Image src="./does-not-exist.png" />;
}
`,
      );
      await assert.rejects(
        () => evaluatePageFile({ entry: join(appDir, "missing.tsx") }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes(`searched from ${appDir}`) &&
          !err.message.includes("packages/core/src") &&
          !err.message.includes("packages/core/dist"),
      );
    } finally {
      clearRegisteredImages();
      clearRegisteredLotties();
      clearRegisteredFonts();
      await rm(tmp, { recursive: true, force: true });
    }
  });

  test("guards template literal ${...} expressions, hooks, aliased .gen imports, and locally imported component files", async () => {
    // 1. Template literal `${...}` expressions (including nested `{}` blocks), regexes with quotes,
    //    URLs with `//`, JSX apostrophes (multi-line & same-line), JSX division, and postfix `++`.
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          'export default function P() { return <Box class={`p-4 ${model.loading ? "opacity-50" : "opacity-100"}`} />; }',
          "p.tsx",
        ),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes('"model.loading ?"'),
    );
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          'export default function P() { const [open] = useUiState(false); return <Box class={`val ${({ a: 1 }).a && open ? "x" : "y"}`} />; }',
          "p.tsx",
        ),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes('"open ?"'),
    );
    assert.doesNotThrow(() =>
      assertNoDynamicStateBranching(
        'export default function P() { return <Box class={`a ${`model.loading ? 1 : 2`}`} />; }',
        "p.tsx",
      ),
    );
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          'export default function P() { const [open] = useUiState(false); return <Box class={`a ${`model.loading ? 1 : 2`} ${open && `b`}`} />; }',
          "p.tsx",
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.message.includes('"open &&"') &&
        !err.message.includes("model.loading"),
    );
    // Quoted ternary branches after `/foo"bar/` ensure an unstripped quote inside regex would have swallowed the branch.
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          'export default function P() { const url = "https://draki.dev"; const re = /foo"bar/; return model.loading ? "yes" : "no"; }',
          "p.tsx",
        ),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes('"model.loading ?"'),
    );
    // Unescaped regexes that would genuinely trigger the guard if regex stripping were deleted.
    assert.doesNotThrow(() =>
      assertNoDynamicStateBranching(
        'export default function P() { const doc = `model.loading ? "fake" : "text"`; const r1 = /model.loading ? a : b/; const r2 = /state.flag && ok/; return <Label>Don\'t panic! {doc}</Label>; }',
        "p.tsx",
      ),
    );
    // Multi-line lone quote, contraction apostrophes (multi-line & same-line), JSX division, and postfix `++` must NOT swallow expressions.
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          "export default function P() { const [open] = useUiState(false); return <Text>'hi\n{open ? 'yes' : 'no'}</Text>; }",
          "p.tsx",
        ),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes('"open ?"'),
    );
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          'export default function P() { const [open] = useUiState(false); return <Text>Don\'t panic\n{open ? "yes" : "no"}</Text>; }',
          "p.tsx",
        ),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes('"open ?"'),
    );
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          "export default function P() { const [open] = useUiState(false); return <Text>It's {open ? 'yes' : 'no'}</Text>; }",
          "p.tsx",
        ),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes('"open ?"'),
    );
    // Trailing `/ 2` and `/ 3` ensure deleting `canStartRegex = false` after `}` or `++` would treat `/ ... /` as a regex and swallow `open ?`.
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          'export default function P() { const [open] = useUiState(false); const count = 1; return <Text>{count} / {open ? "yes" : "no"} / 2</Text>; }',
          "p.tsx",
        ),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes('"open ?"'),
    );
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          'export default function P() { const [open] = useUiState(false); let i = 1; return i++ / (open ? 1 : 2) / 3; }',
          "p.tsx",
        ),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes('"open ?"'),
    );

    // 2. Expanded dynamic identifiers, `<`/`>` comparisons, TS non-null `!`, and aliased `.draki/*.gen` imports.
    const invalidCases: Array<[code: string, expected: RegExp]> = [
      ['export default function P() { const [open, setOpen] = useUiState(false); return open ? <Box /> : <Label>X</Label>; }', /"open \?"/],
      ['export default function P() { const [open] = useUiState(false); return open ? <Text>Hello, world</Text> : <Text>Bye</Text>; }', /"open \?"/],
      ['export default function P() { const [open] = useUiState(false); return open ? <Text>Are you sure?</Text> : <Text>No</Text>; }', /"open \?"/],
      ['export default function P() { const [open] = useUiState(false); if (open) return <Box />; return <Label>X</Label>; }', /"if \(open\)"/],
      ['export default function P() { const [open] = useUiState(false); return open && <Box />; }', /"open &&"/],
      ['export default function P() { const [open] = useUiState(false); return open || <Box />; }', /"open \|\|"/],
      ['export default function P() { const [open] = useUiState(false); return !open; }', /"!open"/],
      ['export default function P() { const [open] = useUiState(false); return !(open); }', /"!\(open\)"/],
      ['export default function P() { const [open] = useUiState(false); return (open) ? <Box /> : <Label>X</Label>; }', /"open \?"/],
      ['export default function P() { const [count] = useUiState(0); return count.gt(0) ? <Box /> : <Label>0</Label>; }', /"count\.gt\(0\) \?"/],
      ['export default function P() { const [count] = useUiState(0); return count > 0 ? <Box /> : null; }', /"count > 0 \?"/],
      ['export default function P() { const [count] = useUiState(0); return count < 10 && <Box />; }', /"count < 10 &&"/],
      ['export default function P({ state }) { return state.user!.active ? <Box /> : null; }', /"state\.user!\.active \?"/],
      ['export default function P() { const [mode] = useUiState<"a" | "b">("a"); return mode === "a" ? <Box /> : <Label>B</Label>; }', /"mode === "" \?"/],
      ['export default function P() { const theme = useTheme(); return theme.isDark ? <Box /> : <Label>L</Label>; }', /"theme\.isDark \?"/],
      ['export default function P() { const { isDark } = useTheme(); if (isDark) return <Box />; return <Label>L</Label>; }', /"if \(isDark\)"/],
      ['export default function P() { const { isDark: darkMode } = useTheme(); return darkMode ? <Box /> : <Label>L</Label>; }', /"darkMode \?"/],
      ['export default function P() { const route = useRoute(); if (route.is("/settings")) return <Box />; return <Label>H</Label>; }', /"if \(route\.is\(""\)\)"/],
      ['export default function P() { const route = useRoute(); return route.startsWith("/a") && <Box />; }', /"route\.startsWith\(""\) &&"/],
      ['export default function P() { const sp = useSearchParams(); return sp.has("tab") ? <Box /> : <Label>None</Label>; }', /"sp\.has\(""\) \?"/],
      ['export default function P() { const sp = useSearchParams(); return sp.get("tab") || "default"; }', /"sp\.get\(""\) \|\|"/],
      ['export default function P() { const p = useParams<{ id: string }>(); return p.id ? <Box /> : <Label>None</Label>; }', /"p\.id \?"/],
      ['export default function P() { const pn = usePathname(); return pn ? <Box /> : <Label>None</Label>; }', /"pn \?"/],
      ['import { model as m } from "./.draki/page.gen"; export default function P() { return m.loading ? <Box /> : <Label>Done</Label>; }', /"m\.loading \?"/],
      ['import { actions, model as appModel } from "../.draki/layout.gen.ts"; export default function P() { if (appModel.dirty) return <Box />; return <Label>Ok</Label>; }', /"if \(appModel\.dirty\)"/],
      ['import { model as m } from "./.draki/page.gen"; export default function P() { return m.ready && <Box />; }', /"m\.ready &&"/],
      ['import * as gen from "./.draki/page.gen"; export default function P() { return gen.model.loading ? <Box /> : <Label>Ok</Label>; }', /"gen\.model\.loading \?"/],
    ];
    for (const [code, expected] of invalidCases) {
      assert.throws(
        () => assertNoDynamicStateBranching(code, "guarded.tsx"),
        (err: unknown) => err instanceof StaticEvalError && expected.test(err.message),
        `Expected ${expected} for: ${code}`,
      );
    }

    // Negative controls: `import type`, inline `import { type model as m }`, JSX `?`, optional params,
    // call-paren `helper(open) ? "a" : "b"`, theme action destructuring, TS optional types, unrelated properties.
    assert.doesNotThrow(() =>
      assertNoDynamicStateBranching(
        `import type { model as m } from "./.draki/page.gen";
import { type model as inlineModel } from "./.draki/layout.gen";
function formatStaticFlag(m: boolean, inlineModel: boolean) {
  return m ? (inlineModel ? "both" : "yes") : "no";
}
function helper(open?: unknown) {
  return Boolean(open);
}
interface Props { open?: boolean; theme?: string; href?: string; }
export function Helper(props: Props) {
  if (props.href) {
    const route = useRoute();
    return <Show when={route.is(props.href)}><Label>{props.open ? "y" : "n"}</Label></Show>;
  }
  return <Label>Hello! {props.theme ?? "light"} {formatStaticFlag(true, false)}</Label>;
}
export default function P() {
  const [open, setOpen] = useUiState(false, "open");
  const { toggle, current } = useTheme();
  const action = toggle || setOpen.toggle;
  const tag = helper(open) ? "a" : "b";
  return (
    <Box class={\`w-full \${"bg-white"}\`}>
      <Label>Is it open?</Label>
      <Show when={open.not()}><Label>Closed! {current} {tag}</Label></Show>
      <Action onClick={action}>Toggle</Action>
    </Box>
  );
}`,
        "valid.tsx",
      ),
    );

    // 3. eval.ts scans locally imported relative component files inside os.tmpdir()
    //    (transitive re-exports, .js->.tsx remapping, `import /* comment */ type` skip, .draki/*.gen skip, cycles).
    const tmp = await createTempTsxFixture("draki-guard-imports-");
    try {
      const appDir = join(tmp, "app");
      const compDir = join(tmp, "components");
      const drakiDir = join(appDir, ".draki");
      await mkdir(compDir, { recursive: true });
      await mkdir(drakiDir, { recursive: true });

      // Include a real guard-triggering pattern in `.draki/page.gen.ts` to prove the skip rule is exercised!
      await writeFile(
        join(drakiDir, "page.gen.ts"),
        `import { createContractModelProxy } from "@draki/core";
export const model = createContractModelProxy<{ loading: boolean }>({ fields: { loading: "bool" } });
export function _generatedGuardProbe(state: { ok?: boolean }) { return state.ok ? 1 : 0; }
`,
      );
      await writeFile(
        join(appDir, "valid-gen.tsx"),
        `${TSX_PRAGMA}import { Show, Text } from "@draki/core";
import { model } from "./.draki/page.gen.ts";
export default function ValidGenPage() {
  return <Show when={model.loading}><Text>Loading</Text></Show>;
}
`,
      );
      const validGenDoc = await evaluatePageFile({ entry: join(appDir, "valid-gen.tsx") });
      assert.equal(validGenDoc.root.tag, "Show");

      // Transitive barrel re-export (`page.tsx -> ../components/index.ts -> ./Leaky.js -> Leaky.tsx`) must be caught!
      await writeFile(
        join(compDir, "Leaky.tsx"),
        `${TSX_PRAGMA}import { Text } from "@draki/core";
import { model as m } from "../app/.draki/page.gen.ts";
export type LeakyType = string;
export function Leaky() {
  return m.loading ? <Text>Loading</Text> : <Text>Ready</Text>;
}
`,
      );
      await writeFile(
        join(compDir, "index.ts"),
        `export { Leaky } from "./Leaky.js";\n`,
      );
      await writeFile(
        join(appDir, "page.tsx"),
        `${TSX_PRAGMA}import { Leaky } from "../components";
export default function Page() {
  return <Leaky />;
}
`,
      );

      await assert.rejects(
        () => evaluatePageFile({ entry: join(appDir, "page.tsx") }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes("Leaky.tsx") &&
          err.message.includes("m.loading ?"),
      );

      // Type-only imports (including with inline comments) must NOT trigger scanning of `Leaky.tsx`.
      await writeFile(
        join(appDir, "type-only.tsx"),
        `${TSX_PRAGMA}import { Text } from "@draki/core";
import type { LeakyType } from "../components/Leaky";
import /* comment */ type { Leaky } from "../components/Leaky";
type _Check = LeakyType | typeof Leaky;
export default function TypeOnlyPage() {
  return <Text>Type-only ok</Text>;
}
`,
      );
      const typeOnlyDoc = await evaluatePageFile({ entry: join(appDir, "type-only.tsx") });
      assert.equal(typeOnlyDoc.root.tag, "Text");

      // Cyclic local relative imports without violations must terminate cleanly and evaluate!
      await writeFile(
        join(compDir, "CycleA.tsx"),
        `${TSX_PRAGMA}import { Text } from "@draki/core";
import { CYCLE_LABEL } from "./CycleB";
export const FROM_A = "A";
export function CycleA() {
  return <Text>{CYCLE_LABEL}</Text>;
}
`,
      );
      await writeFile(
        join(compDir, "CycleB.tsx"),
        `import { FROM_A } from "./CycleA";
export const CYCLE_LABEL = "cycle-ok";
export const readFromA = () => FROM_A;
`,
      );
      await writeFile(
        join(appDir, "cyclic.tsx"),
        `${TSX_PRAGMA}import { CycleA } from "../components/CycleA";
export default function CyclicPage() {
  return <CycleA />;
}
`,
      );

      const cyclicDoc = await evaluatePageFile({ entry: join(appDir, "cyclic.tsx") });
      assert.equal(cyclicDoc.root.tag, "Text");
      assert.deepEqual(cyclicDoc.root.children, [{ kind: "text", value: "cycle-ok" }]);
    } finally {
      await rm(tmp, { recursive: true, force: true });
    }
  });

  test("resets lambdaVarCounter deterministically across repeated evaluations", async () => {
    const extractLambdaVars = (node: unknown): string[] => {
      const vars: string[] = [];
      const walk = (v: unknown): void => {
        if (!v || typeof v !== "object") return;
        if (Array.isArray(v)) {
          for (const item of v) walk(item);
          return;
        }
        const rec = v as Record<string, unknown>;
        if (rec.kind === "op_lambda" && Array.isArray(rec.params)) {
          for (const p of rec.params) {
            if (typeof p === "string") vars.push(p);
          }
        }
        for (const child of Object.values(rec)) walk(child);
      };
      walk(node);
      return vars;
    };

    // Direct resetLambdaVarCounter() determinism check
    const model = createContractModelProxy<{ items: import("../src/index.ts").ListExpr<string> }>({
      fields: { items: "list_str" },
    });
    resetLambdaVarCounter();
    const firstExpr = toIrExpr(model.items.filter((x) => x.isEmpty().not()).map((x) => x.toUpper()));
    resetLambdaVarCounter();
    const secondExpr = toIrExpr(model.items.filter((x) => x.isEmpty().not()).map((x) => x.toUpper()));
    assert.deepEqual(extractLambdaVars(firstExpr), ["__u0", "__u1"]);
    assert.deepEqual(extractLambdaVars(secondExpr), ["__u0", "__u1"]);

    // Repeated evaluatePageFile() calls inside os.tmpdir() produce identical IR and identical __u0, __u1 identifiers
    const tmp = await createTempTsxFixture("draki-deterministic-lambda-");
    try {
      const pagePath = join(tmp, "page.tsx");
      await writeFile(
        pagePath,
        `${TSX_PRAGMA}import { Column, Text, useUiState } from "@draki/core";
export default function Page() {
  const [items] = useUiState(["alpha", "beta"], "items");
  const filtered = items.filter((s) => s.isEmpty().not()).map((s) => s.toUpper());
  return (
    <Column>
      {filtered.each((item) => (
        <Text>{item}</Text>
      ))}
    </Column>
  );
}
`,
      );

      const doc1 = await evaluatePageFile({ entry: pagePath });
      const doc2 = await evaluatePageFile({ entry: pagePath });
      assert.deepEqual(extractLambdaVars(doc1.root), ["__u0", "__u1"]);
      assert.deepEqual(extractLambdaVars(doc2.root), ["__u0", "__u1"]);
      assert.deepEqual(doc1, doc2);
    } finally {
      await rm(tmp, { recursive: true, force: true });
    }
  });

  test("esbuild bundler prunes unused exports & define dead branches, tracks dependencies, invalidates transitive module edits, and synthesizes missing .draki/*.gen contracts", async () => {
    const tmp = await createTempTsxFixture("draki-esbuild-pipeline-");
    try {
      const appDir = join(tmp, "app");
      const compDir = join(tmp, "components");
      await mkdir(appDir, { recursive: true });
      await mkdir(compDir, { recursive: true });

      const barrelPath = join(compDir, "kit.tsx");
      const typesOnlyPath = join(compDir, "types.ts");
      const childPath = join(compDir, "ChildBadge.tsx");
      const pagePath = join(appDir, "page.tsx");

      await writeFile(
        typesOnlyPath,
        `export interface OnlyTypeMarker { label: string; }\nexport const SHOULD_NEVER_BUNDLE_TYPE_FILE = "TYPE_ONLY_SENTINEL_999";\n`,
      );
      await writeFile(
        barrelPath,
        `${TSX_PRAGMA}import { Text } from "@draki/core";
export function UsedChip({ text }: { text: string }) {
  return <Text>{text}</Text>;
}
export function UnusedHeavyWidget() {
  return <Text>DEAD_EXPORT_SENTINEL_XYZ_8842</Text>;
}
`,
      );
      await writeFile(
        childPath,
        `${TSX_PRAGMA}import { Text } from "@draki/core";
export function ChildBadge() {
  return <Text>child-v1</Text>;
}
`,
      );
      await writeFile(
        pagePath,
        `${TSX_PRAGMA}import { Column, Text } from "@draki/core";
import type { OnlyTypeMarker } from "../components/types.ts";
import { UsedChip } from "../components/kit.tsx";
import { ChildBadge } from "../components/ChildBadge.tsx";
declare const __EXPERIMENTAL_PANEL__: boolean;
export default function Page() {
  const item: OnlyTypeMarker = { label: "live-chip" };
  return (
    <Column>
      <UsedChip text={item.label} />
      <ChildBadge />
      {__EXPERIMENTAL_PANEL__ ? <Text>DEAD_DEFINE_BRANCH_SENTINEL_777</Text> : null}
    </Column>
  );
}
`,
      );

      // 1. Tree-shaking + compile-time define dead-branch pruning + dependency graph extraction
      const artifact = await bundleWithEsbuild({
        entry: pagePath,
        define: { __EXPERIMENTAL_PANEL__: "false" },
      });
      assert.ok(artifact.code.includes("live-chip"));
      assert.ok(
        !artifact.code.includes("DEAD_EXPORT_SENTINEL_XYZ_8842"),
        "esbuild tree-shaking must prune unused barrel exports",
      );
      assert.ok(
        !artifact.code.includes("DEAD_DEFINE_BRANCH_SENTINEL_777"),
        "esbuild define folding must prune dead conditional branches",
      );
      assert.ok(
        !artifact.code.includes("TYPE_ONLY_SENTINEL_999"),
        "type-only imported module must be elided from bundle",
      );
      assert.deepEqual(
        artifact.dependencies,
        [pagePath, childPath, barrelPath].sort(),
      );

      // 2. Transitive module hot-revaluation without stale Node ESM cache
      const docV1 = await evaluatePageFile({
        entry: pagePath,
        define: { __EXPERIMENTAL_PANEL__: "false" },
      });
      assert.match(renderIrToXml(docV1.root), /child-v1/);

      await writeFile(
        childPath,
        `${TSX_PRAGMA}import { Text } from "@draki/core";
export function ChildBadge() {
  return <Text>child-v2-updated</Text>;
}
`,
      );
      const docV2 = await evaluatePageFile({
        entry: pagePath,
        define: { __EXPERIMENTAL_PANEL__: "false" },
      });
      assert.match(
        renderIrToXml(docV2.root),
        /child-v2-updated/,
        "editing a transitive child module must take effect immediately without stale ESM cache",
      );

      // 3. Standalone virtual .draki/page.gen synthesis from sibling page.rs without pre-written .draki/page.gen.ts
      const standaloneDir = join(tmp, "standalone");
      await mkdir(standaloneDir, { recursive: true });
      await writeFile(
        join(standaloneDir, "page.rs"),
        `use draki_contract::{draki_actions, draki_model};
#[draki_model]
#[derive(Default)]
pub struct State {
    pub count: i32,
}
#[draki_actions]
impl State {
    pub fn bump(&mut self) { self.count += 1; }
}
`,
      );
      await writeFile(
        join(standaloneDir, "page.tsx"),
        `${TSX_PRAGMA}import { Button, Column, Text } from "@draki/core";
import { actions, model } from "./.draki/page.gen";
export default function StandalonePage() {
  return (
    <Column>
      <Text>{model.count}</Text>
      <Button onClick={actions.bump}>Bump</Button>
    </Column>
  );
}
`,
      );
      const standaloneDoc = await evaluatePageFile({ entry: join(standaloneDir, "page.tsx") });
      const standaloneXml = renderIrToXml(standaloneDoc.root);
      assert.match(standaloneXml, /self\.count/);
      assert.match(standaloneXml, /ContractAction\(Bump\)/);

      // 4. Hermetic react-icons barrel tree-shaking check (~7 MB pi barrel pruned down to single icon)
      const exampleReactIcons = resolve(
        import.meta.dirname,
        "../../../examples/markdown-editor/node_modules/react-icons",
      );
      const repoReactIcons = existsSync(exampleReactIcons)
        ? exampleReactIcons
        : resolve(import.meta.dirname, "../../../node_modules/react-icons");
      await symlink(repoReactIcons, join(tmp, "node_modules", "react-icons"), "dir");
      const iconPage = join(appDir, "icon-page.tsx");
      await writeFile(
        iconPage,
        `${TSX_PRAGMA}import { Column } from "@draki/core";
import { PiFolder } from "react-icons/pi";
export default function IconPage() {
  return (
    <Column>
      <PiFolder />
    </Column>
  );
}
`,
      );
      const iconBundle = await bundleWithEsbuild({ entry: iconPage });
      assert.ok(iconBundle.code.includes("PiFolder"), "used icon PiFolder must remain in bundle");
      assert.ok(
        !iconBundle.code.includes("PiAirplane"),
        "unused icon PiAirplane from react-icons/pi must be tree-shaken out",
      );
      assert.ok(
        iconBundle.bytes < 80_000,
        `Expected tree-shaken single-icon bundle < 80 KB (from ~7 MB barrel), got ${iconBundle.bytes} bytes`,
      );
    } finally {
      await rm(tmp, { recursive: true, force: true });
    }
  });
});
