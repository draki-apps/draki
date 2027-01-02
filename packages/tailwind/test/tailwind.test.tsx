import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, before, describe, test } from "node:test";
import { cva, type VariantProps } from "class-variance-authority";
import { twMerge } from "tailwind-merge";
import {
  Button,
  Column,
  Container,
  Show,
  StaticEvalError,
  Text,
  clearStylePluginCache,
  createContractAction,
  createStateProxy,
  fontsource,
  getActiveStylePlugin,
  parseCssColor,
  prepareStylePluginForProject,
  renderIrToXml,
  setActiveStylePlugin,
  validateAndLowerNode,
  withStylePlugin,
  type DrakiChild,
} from "@draki/core";
import { parseCompiledTailwindCss } from "../src/ast.ts";
import {
  DEFAULT_RESOLVE_CACHE_MAX_ENTRIES,
  createStylePlugin,
  registerTailwindStylePlugin,
  tokenizeClassList,
} from "../src/index.ts";

const panelStyle = cva("p-4 rounded-md border", {
  variants: {
    tone: {
      neutral: "bg-neutral-900 border-neutral-800",
      alert: "bg-red-950 border-red-800",
    },
  },
  defaultVariants: { tone: "neutral" },
});

interface PanelProps extends VariantProps<typeof panelStyle> {
  className?: string;
  children?: DrakiChild;
}

function Panel({ tone, className, children }: PanelProps) {
  return (
    <Container class={twMerge(panelStyle({ tone }), className)}>
      <Column class="gap-3">{children}</Column>
    </Container>
  );
}

interface ProfileState {
  username: string;
  isEditing: boolean;
  isActive: boolean;
  mode: string;
}

describe("@draki/tailwind official Tailwind CSS v4 style plugin", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
    clearStylePluginCache();
  });

  test("compiles cva + twMerge classes through official Tailwind v4 into canonical IR", () => {
    const state = createStateProxy<ProfileState>();
    const save = createContractAction<[]>("Save");

    const ir = validateAndLowerNode(
      <Panel tone="neutral" className="p-6 w-full">
        <Text class="text-xl font-bold">{state.username}</Text>
        <Show when={state.isEditing}>
          <Button class="text-sm" onClick={save}>
            Save
          </Button>
        </Show>
      </Panel>,
    );

    assert.equal(ir.tag, "Container");
    assert.deepEqual(ir.props.padding, {
      kind: "padding",
      top: 24,
      right: 24,
      bottom: 24,
      left: 24,
    });
    assert.deepEqual(ir.props.width, { kind: "length", mode: "fill" });
    assert.deepEqual(ir.props.radius, { kind: "number", value: 6 });
    assert.deepEqual(ir.props.border_width, { kind: "number", value: 1 });
    assert.equal(ir.props.bg?.kind, "color");
    if (ir.props.bg?.kind === "color") {
      // neutral-900 is dark neutral gray (distinguishes neutral from red-950 alert variant)
      assert.ok(ir.props.bg.r < 40 && ir.props.bg.r === ir.props.bg.g && ir.props.bg.g === ir.props.bg.b);
    }
    assert.equal(ir.props.border_color?.kind, "color");
    if (ir.props.border_color?.kind === "color" && ir.props.bg?.kind === "color") {
      assert.ok(ir.props.border_color.r > ir.props.bg.r, "border-neutral-800 is lighter than bg-neutral-900");
    }

    const col = ir.children[0];
    assert.equal(col?.kind, "node");
    if (col?.kind === "node") {
      assert.deepEqual(col.node.props.spacing, { kind: "number", value: 12 });
      const showNode = col.node.children[1];
      assert.equal(showNode?.kind, "node");
      if (showNode?.kind === "node") {
        assert.deepEqual(showNode.node.props.when, { kind: "state", path: ["isEditing"] });
        const btn = showNode.node.children[0];
        assert.equal(btn?.kind, "node");
        if (btn?.kind === "node") {
          // Optional bundled line-height from Tailwind `text-sm` is cleanly skipped on Button
          assert.deepEqual(btn.node.props.size, { kind: "number", value: 14 });
          assert.equal(btn.node.props.line_height, undefined);
          assert.deepEqual(btn.node.props.on_press, { kind: "contract_action", variant: "Save" });
        }
      }
    }

    const xml = renderIrToXml(ir);
    assert.match(xml, /padding="24"/);
    assert.match(xml, /width="fill"/);
    assert.match(xml, /size="20"/);
    assert.match(xml, /weight="bold"/);
    assert.match(xml, /bind="self\.username"/);
  });

  test("inline style={{ ... }} overrides Tailwind classes using standard CSS cascade", () => {
    const ir = validateAndLowerNode(
      <Container
        class="p-4 bg-neutral-900 rounded-sm"
        style={{ padding: "10px 20px", width: "100%", borderRadius: 12, overflow: "hidden" }}
      >
        <Column style={{ gap: 8 }}>
          <Text style={{ fontSize: 18, fontWeight: 600, color: "#34d399" }}>Hello</Text>
        </Column>
      </Container>,
    );

    assert.deepEqual(ir.props.padding, {
      kind: "padding",
      top: 10,
      right: 20,
      bottom: 10,
      left: 20,
    });
    assert.deepEqual(ir.props.width, { kind: "length", mode: "fill" });
    assert.deepEqual(ir.props.radius, { kind: "number", value: 12 });
    assert.deepEqual(ir.props.clip, { kind: "boolean", value: true });
    assert.equal(ir.props.bg?.kind, "color");
    if (ir.props.bg?.kind === "color") {
      assert.ok(ir.props.bg.r < 40 && ir.props.bg.r === ir.props.bg.b);
    }

    const col = ir.children[0];
    assert.equal(col?.kind, "node");
    if (col?.kind === "node") {
      assert.deepEqual(col.node.props.spacing, { kind: "number", value: 8 });
      const txt = col.node.children[0];
      assert.equal(txt?.kind, "node");
      if (txt?.kind === "node") {
        assert.deepEqual(txt.node.props.size, { kind: "number", value: 18 });
        assert.deepEqual(txt.node.props.weight, { kind: "string", value: "semibold" });
        assert.deepEqual(txt.node.props.color, { kind: "color", r: 0x34, g: 0xd3, b: 0x99 });
      }
    }
  });

  test("lowers dark:, hover:, active:, disabled:, and data-[...]: variants via LightningCSS AST", () => {
    const state = createStateProxy<ProfileState>();
    const save = createContractAction<[]>("Save");

    const ir = validateAndLowerNode(
      <Container class="bg-white border-neutral-200 dark:bg-neutral-900 dark:border-neutral-800">
        <Button
          onClick={save}
          data-active={state.isActive}
          data-mode={state.mode}
          class="bg-blue-600 hover:bg-blue-500 active:bg-blue-700 disabled:bg-neutral-700 dark:bg-neutral-800 dark:hover:bg-neutral-700 data-[active]:bg-[#006cec]/12 dark:data-[active]:bg-[#1e89fd]/20 data-[mode=write]:bg-white"
        >
          Save
        </Button>
      </Container>,
    );

    assert.deepEqual(ir.props.bg, { kind: "color", r: 255, g: 255, b: 255 });
    assert.equal(ir.dark?.props?.bg?.kind, "color");
    assert.notDeepEqual(ir.dark?.props?.bg, ir.props.bg);
    if (ir.dark?.props?.bg?.kind === "color") {
      assert.ok(ir.dark.props.bg.r < 40 && ir.dark.props.bg.r === ir.dark.props.bg.b);
    }
    assert.equal(ir.dark?.props?.border_color?.kind, "color");
    assert.notDeepEqual(ir.dark?.props?.border_color, ir.props.border_color);

    const btn = ir.children[0];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.equal(btn.node.props.bg?.kind, "color");
      assert.equal(btn.node.states?.hovered?.bg?.kind, "color");
      assert.equal(btn.node.states?.pressed?.bg?.kind, "color");
      assert.equal(btn.node.states?.disabled?.bg?.kind, "color");
      assert.equal(btn.node.dark?.props?.bg?.kind, "color");
      assert.equal(btn.node.dark?.states?.hovered?.bg?.kind, "color");

      if (
        btn.node.props.bg?.kind === "color" &&
        btn.node.states?.hovered?.bg?.kind === "color" &&
        btn.node.states?.pressed?.bg?.kind === "color"
      ) {
        assert.ok(btn.node.states.hovered.bg.g > btn.node.props.bg.g, "hover blue-500 is brighter than blue-600");
        assert.ok(btn.node.states.pressed.bg.g < btn.node.props.bg.g, "active blue-700 is darker than blue-600");
      }
      assert.notDeepEqual(btn.node.dark?.states?.hovered?.bg, btn.node.dark?.props?.bg);

      assert.equal(btn.node.data_styles?.length, 2);
      const activeRule = btn.node.data_styles?.find((r) => r.attr === "active");
      assert.deepEqual(activeRule?.cond, { kind: "state", path: ["isActive"] });
      assert.equal(activeRule?.value, undefined);
      assert.deepEqual(activeRule?.props?.bg, { kind: "color", r: 0x00, g: 0x6c, b: 0xec, a: 0.12 });
      assert.deepEqual(activeRule?.dark_props?.bg, { kind: "color", r: 0x1e, g: 0x89, b: 0xfd, a: 0.2 });

      const modeRule = btn.node.data_styles?.find((r) => r.attr === "mode");
      assert.equal(modeRule?.value, "write");
      assert.deepEqual(modeRule?.cond, { kind: "state", path: ["mode"] });
      assert.deepEqual(modeRule?.props?.bg, { kind: "color", r: 255, g: 255, b: 255 });
    }
  });

  test("lowers Tailwind v4 linear gradients (bg-linear-to-* & bg-gradient-to-*) and shadows with var() inheritance", () => {
    const ir = validateAndLowerNode(
      <Container class="bg-gradient-to-r from-blue-600 via-indigo-600 to-purple-600 dark:from-indigo-900 dark:to-slate-900 shadow-lg shadow-blue-500/30 dark:shadow-xl">
        <Button class="bg-linear-to-br from-emerald-500 to-cyan-500 hover:from-emerald-400 hover:to-cyan-400 shadow-sm hover:shadow-lg active:shadow-none">
          Gradient
        </Button>
      </Container>,
    );

    assert.equal(ir.props.gradient?.kind, "gradient");
    assert.equal(ir.dark?.props?.gradient?.kind, "gradient");
    if (ir.props.gradient?.kind === "gradient" && ir.dark?.props?.gradient?.kind === "gradient") {
      assert.equal(ir.props.gradient.angle_deg, 90);
      assert.deepEqual(
        ir.props.gradient.stops.map((s) => s.offset),
        [0, 0.5, 1],
      );
      // Dark variant inherits `--tw-gradient-position` (90deg) and overrides stop colors
      assert.equal(ir.dark.props.gradient.angle_deg, 90);
      assert.notDeepEqual(ir.dark.props.gradient.stops, ir.props.gradient.stops);
    }

    assert.equal(ir.props.shadow?.kind, "shadow");
    assert.equal(ir.dark?.props?.shadow?.kind, "shadow");
    if (ir.props.shadow?.kind === "shadow" && ir.dark?.props?.shadow?.kind === "shadow") {
      assert.ok(ir.props.shadow.offset_y > 0 && ir.props.shadow.blur_radius > 0);
      assert.ok(ir.props.shadow.b > ir.props.shadow.r, "shadow-blue-500/30 must tint shadow blue");
      assert.ok(Math.abs(ir.props.shadow.a - 0.3) < 0.02);
      assert.ok(
        ir.dark.props.shadow.blur_radius > ir.props.shadow.blur_radius,
        "dark:shadow-xl should have larger blur radius than shadow-lg",
      );
    }

    const btn = ir.children[0];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.equal(btn.node.props.gradient?.kind, "gradient");
      assert.equal(btn.node.states?.hovered?.gradient?.kind, "gradient");
      if (
        btn.node.props.gradient?.kind === "gradient" &&
        btn.node.states?.hovered?.gradient?.kind === "gradient"
      ) {
        assert.equal(btn.node.props.gradient.angle_deg, 135);
        assert.equal(btn.node.props.gradient.stops.length, 2);
        assert.equal(btn.node.states.hovered.gradient.angle_deg, 135);
        assert.notDeepEqual(
          btn.node.states.hovered.gradient.stops,
          btn.node.props.gradient.stops,
        );
      }

      assert.equal(btn.node.props.shadow?.kind, "shadow");
      assert.equal(btn.node.states?.hovered?.shadow?.kind, "shadow");
      if (
        btn.node.props.shadow?.kind === "shadow" &&
        btn.node.states?.hovered?.shadow?.kind === "shadow"
      ) {
        assert.ok(btn.node.states.hovered.shadow.blur_radius > btn.node.props.shadow.blur_radius);
      }

      assert.deepEqual(btn.node.states?.pressed?.shadow, {
        kind: "shadow",
        r: 0,
        g: 0,
        b: 0,
        a: 0,
        offset_x: 0,
        offset_y: 0,
        blur_radius: 0,
      });
    }
  });

  test("supports custom Tailwind v4 @theme design tokens and custom @utility rules", async () => {
    const customPlugin = await createStylePlugin({
      projectDir: resolve(import.meta.dirname, "../../.."),
      cssSource: `
        @import "tailwindcss";
        @theme {
          --color-brand: #006cec;
          --color-paper: #fdfdfe;
          --radius-card: 18px;
        }
        @utility card-pad {
          padding: 20px;
        }
      `,
    });

    const ir = withStylePlugin(customPlugin, () =>
      validateAndLowerNode(
        <Container class="bg-paper rounded-card card-pad">
          <Container class="bg-brand/20">
            <Text class="text-brand">Branded</Text>
          </Container>
        </Container>,
      ),
    );

    assert.deepEqual(ir.props.bg, { kind: "color", r: 0xfd, g: 0xfd, b: 0xfe });
    assert.deepEqual(ir.props.radius, { kind: "number", value: 18 });
    assert.deepEqual(ir.props.padding, { kind: "padding", top: 20, right: 20, bottom: 20, left: 20 });
    const inner = ir.children[0];
    assert.equal(inner?.kind, "node");
    if (inner?.kind === "node") {
      assert.deepEqual(inner.node.props.bg, { kind: "color", r: 0x00, g: 0x6c, b: 0xec, a: 0.2 });
      const txt = inner.node.children[0];
      assert.equal(txt?.kind, "node");
      if (txt?.kind === "node") {
        assert.deepEqual(txt.node.props.color, { kind: "color", r: 0x00, g: 0x6c, b: 0xec });
      }
    }
  });

  test("supports fontsource() ref.className directly through official Tailwind font-['...']", () => {
    const demoDir = resolve(import.meta.dirname, "../../../examples/app-router-demo");
    const mono = fontsource("@fontsource/jetbrains-mono", {
      weights: [400],
      resolveFrom: demoDir,
    });
    assert.equal(mono.className, "font-['JetBrains_Mono']");

    const ir = validateAndLowerNode(
      <Text class={`${mono.className} text-sm`}>let x = 42;</Text>,
    );
    assert.deepEqual(ir.props.font_family, { kind: "string", value: "JetBrains Mono" });
    assert.deepEqual(ir.props.size, { kind: "number", value: 14 });
  });

  test("lowers Tailwind v4 fractional widths & heights (w-1/2, w-1/3, w-2/3, w-1/4, w-1/12, h-1/3) without dropping denominators", () => {
    const ir = validateAndLowerNode(
      <Column>
        <Container class="w-1/2 h-1/3" />
        <Container class="w-1/3" />
        <Container class="w-2/3" />
        <Container class="w-1/4" />
        <Container class="w-3/4" />
        <Container class="w-1/12" />
        <Container class="w-11/12" />
        <Container class="w-[50%]" />
        <Container class="w-full" />
      </Column>,
    );

    const widths = ir.children.map((c) => {
      assert.equal(c.kind, "node");
      return c.node.props.width;
    });

    assert.deepEqual(widths, [
      { kind: "length", mode: "portion", value: 500 },
      { kind: "length", mode: "portion", value: 333 },
      { kind: "length", mode: "portion", value: 667 },
      { kind: "length", mode: "portion", value: 250 },
      { kind: "length", mode: "portion", value: 750 },
      { kind: "length", mode: "portion", value: 83 },
      { kind: "length", mode: "portion", value: 917 },
      { kind: "length", mode: "portion", value: 500 },
      { kind: "length", mode: "fill" },
    ]);
    assert.equal(ir.children[0]?.kind, "node");
    if (ir.children[0]?.kind === "node") {
      assert.deepEqual(ir.children[0].node.props.height, {
        kind: "length",
        mode: "portion",
        value: 333,
      });
    }
  });

  test("fails fast on typos, unsupported CSS properties/variants, stacked states, and disallowed props with exact diagnostics", async () => {
    assert.throws(
      () => validateAndLowerNode(<Container class="p-4 bg-not-a-color" />),
      (err) => err instanceof StaticEvalError && /bg-not-a-color/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Container class="backdrop-blur-md" />),
      (err) => err instanceof StaticEvalError && /backdrop-filter/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Container class="md:p-4" />),
      (err) => err instanceof StaticEvalError && /Unsupported Tailwind variant/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Button class="focus:bg-blue-500">X</Button>),
      (err) => err instanceof StaticEvalError && /:focus/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Button class="hover:active:bg-blue-500">X</Button>),
      (err) => err instanceof StaticEvalError && /stacked interactive pseudo-classes/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Button class="aria-[expanded=true]:bg-blue-500">X</Button>),
      (err) => err instanceof StaticEvalError && /\[aria-expanded\]/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Button class="data-[a]:data-[b]:bg-white">X</Button>),
      (err) => err instanceof StaticEvalError && /duplicate data attribute/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Button class="leading-6">X</Button>),
      (err) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "line_height".*<Button>/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Container class="p-4 dark:p-8" />),
      (err) =>
        err instanceof StaticEvalError &&
        /"dark:" variant on <Container> cannot override prop "padding"/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Button class="hover:p-8">X</Button>),
      (err) =>
        err instanceof StaticEvalError &&
        /Interactive pseudo-class "hovered" on <Button> cannot override layout prop "padding"/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Container class="hover:bg-neutral-800" />),
      (err) =>
        err instanceof StaticEvalError &&
        /Interactive pseudo-class "hovered" is not supported on <Container>/.test(err.message),
    );

    await assert.rejects(
      () =>
        createStylePlugin({
          projectDir: resolve(import.meta.dirname, "../../.."),
          cssSource: '@import "./does-not-exist.css";',
        }),
      (err) => err instanceof StaticEvalError && /Failed to load CSS stylesheet/.test(err.message),
    );
  });

  test("auto-discovers @draki/tailwind only when installed, handles cache/missing-css/multi-plugin conflicts cleanly", async () => {
    const prevPlugin = getActiveStylePlugin();
    const tmp = await mkdtemp(join(tmpdir(), "draki-style-discovery-"));
    try {
      const noPluginDir = join(tmp, "no-plugin");
      const withPluginDir = join(tmp, "with-plugin");
      const conflictDir = join(tmp, "conflict-plugins");
      await mkdir(join(noPluginDir, "app"), { recursive: true });
      await mkdir(join(withPluginDir, "app"), { recursive: true });
      await mkdir(join(conflictDir, "node_modules", "draki-style-alt"), { recursive: true });

      await writeFile(
        join(noPluginDir, "package.json"),
        JSON.stringify({ name: "bare-app", dependencies: { "@draki/core": "workspace:*" } }),
      );
      await writeFile(
        join(withPluginDir, "package.json"),
        JSON.stringify({
          name: "tw-app",
          dependencies: { "@draki/core": "workspace:*", "@draki/tailwind": "workspace:*" },
        }),
      );
      await writeFile(
        join(withPluginDir, "app", "globals.css"),
        `@import "tailwindcss";\n@theme { --color-accent: #ff3366; }\n`,
      );

      // Fake second style plugin to test multi-plugin conflict detection & explicit disambiguation
      await writeFile(
        join(conflictDir, "node_modules", "draki-style-alt", "package.json"),
        JSON.stringify({
          name: "draki-style-alt",
          type: "module",
          draki: { stylePlugin: "./index.js" },
        }),
      );
      await writeFile(
        join(conflictDir, "node_modules", "draki-style-alt", "index.js"),
        `export function createStylePlugin() { return { name: "draki-style-alt", resolveTokens: () => ({ themeVars: new Map(), rules: [], unknownTokens: [] }) }; }\n`,
      );
      await writeFile(
        join(conflictDir, "package.json"),
        JSON.stringify({
          name: "conflict-app",
          dependencies: {
            "@draki/core": "workspace:*",
            "@draki/tailwind": "workspace:*",
            "draki-style-alt": "1.0.0",
          },
        }),
      );

      clearStylePluginCache();
      const barePlugin = await prepareStylePluginForProject(noPluginDir);
      assert.equal(barePlugin, null);

      const bareIr = validateAndLowerNode(
        <Container style={{ padding: 12, backgroundColor: "#112233" }} />,
      );
      assert.deepEqual(bareIr.props.bg, { kind: "color", r: 0x11, g: 0x22, b: 0x33 });
      assert.throws(
        () => validateAndLowerNode(<Container class="p-4" />),
        (err) => err instanceof StaticEvalError && /@draki\/tailwind/.test(err.message),
      );

      // With @draki/tailwind in package.json, plugin + app/globals.css auto-loads!
      const twPlugin = await prepareStylePluginForProject(withPluginDir);
      assert.equal(twPlugin?.name, "@draki/tailwind");
      const twIr = validateAndLowerNode(<Container class="bg-accent p-3" />);
      assert.deepEqual(twIr.props.bg, { kind: "color", r: 0xff, g: 0x33, b: 0x66 });
      assert.deepEqual(twIr.props.padding, { kind: "padding", top: 12, right: 12, bottom: 12, left: 12 });

      // Cache hit must also restore active plugin after it was cleared externally.
      setActiveStylePlugin(null);
      const cachedPlugin = await prepareStylePluginForProject(withPluginDir);
      assert.equal(cachedPlugin, twPlugin);
      assert.equal(getActiveStylePlugin(), twPlugin);

      // Missing explicit cssPath fails fast.
      await assert.rejects(
        () => prepareStylePluginForProject(withPluginDir, { cssPath: "./app/missing.css" }),
        (err) => err instanceof StaticEvalError && /Configured CSS entry/.test(err.message),
      );

      // Multiple installed style plugins fail fast unless disambiguated via `stylePlugin`.
      await assert.rejects(
        () => prepareStylePluginForProject(conflictDir),
        (err) => err instanceof StaticEvalError && /Multiple Draki style plugins/.test(err.message),
      );
      const chosenAlt = await prepareStylePluginForProject(conflictDir, {
        stylePlugin: "draki-style-alt",
      });
      assert.equal(chosenAlt?.name, "draki-style-alt");
    } finally {
      clearStylePluginCache();
      setActiveStylePlugin(prevPlugin);
      await rm(tmp, { recursive: true, force: true });
    }
  });

  test("preserves exact Tailwind v4 canonical cascade order across single-batch and multi-batch incremental compilation", async () => {
    const projectDir = resolve(import.meta.dirname, "../../..");

    const cases: Array<{ tokens: string[]; assertOrder: (ordered: string[]) => void }> = [
      {
        tokens: ["p-4", "px-2"],
        assertOrder: (ordered) => assert.deepEqual(ordered, ["p-4", "px-2"]),
      },
      {
        tokens: ["px-2", "p-4"],
        assertOrder: (ordered) => assert.deepEqual(ordered, ["p-4", "px-2"]),
      },
      {
        tokens: ["bg-red-500", "bg-blue-500"],
        assertOrder: (ordered) => assert.deepEqual(ordered, ["bg-blue-500", "bg-red-500"]),
      },
      {
        tokens: ["bg-blue-500", "bg-red-500"],
        assertOrder: (ordered) => assert.deepEqual(ordered, ["bg-blue-500", "bg-red-500"]),
      },
      {
        tokens: [
          "dark:bg-neutral-900",
          "hover:bg-blue-500",
          "data-[active]:bg-[#006cec]/12",
          "bg-blue-600",
          "dark:hover:bg-neutral-700",
          "dark:data-[active]:bg-[#1e89fd]/20",
        ],
        assertOrder: (ordered) => {
          // Unconditional base utility must precede all conditional variants.
          assert.equal(ordered[0], "bg-blue-600");
          // Single dark: variant must precede compound dark:hover: / dark:data-[active]: variants.
          assert.ok(ordered.indexOf("dark:bg-neutral-900") < ordered.indexOf("dark:hover:bg-neutral-700"));
          assert.ok(
            ordered.indexOf("dark:bg-neutral-900") < ordered.indexOf("dark:data-[active]:bg-[#1e89fd]/20"),
          );
        },
      },
    ];

    for (const { tokens, assertOrder } of cases) {
      // Fresh plugin instances per case prevent earlier warm caches from bypassing incremental paths.
      const singleBatch = await createStylePlugin({ projectDir });
      const forwardSplit = await createStylePlugin({ projectDir });
      const reverseSplit = await createStylePlugin({ projectDir });

      for (const tok of tokens) {
        forwardSplit.resolveTokens([tok]);
      }
      for (const tok of [...tokens].reverse()) {
        reverseSplit.resolveTokens([tok]);
      }

      const expected = singleBatch.resolveTokens(tokens).rules.map((r) => r.token);
      const fwd = forwardSplit.resolveTokens(tokens).rules.map((r) => r.token);
      const rev = reverseSplit.resolveTokens(tokens).rules.map((r) => r.token);

      assertOrder(expected);
      assert.deepEqual(fwd, expected, `forward incremental order mismatch for [${tokens.join(", ")}]`);
      assert.deepEqual(rev, expected, `reverse incremental order mismatch for [${tokens.join(", ")}]`);
    }

    // Verify lowered padding & background IR match regardless of batch split order,
    // and that bg-red-500 wins over bg-blue-500 in both class attribute orders.
    const singleBatch = await createStylePlugin({ projectDir });
    const forwardSplit = await createStylePlugin({ projectDir });
    const reverseSplit = await createStylePlugin({ projectDir });
    for (const tok of ["p-4", "px-2", "bg-blue-500", "bg-red-500"]) {
      forwardSplit.resolveTokens([tok]);
    }
    for (const tok of ["bg-red-500", "bg-blue-500", "px-2", "p-4"]) {
      reverseSplit.resolveTokens([tok]);
    }

    const buildNodes = () => (
      <Column>
        <Container class="px-2 p-4" />
        <Container class="bg-red-500 bg-blue-500" />
        <Container class="bg-blue-500 bg-red-500" />
      </Column>
    );
    const irSingle = withStylePlugin(singleBatch, () => validateAndLowerNode(buildNodes()));
    const irForward = withStylePlugin(forwardSplit, () => validateAndLowerNode(buildNodes()));
    const irReverse = withStylePlugin(reverseSplit, () => validateAndLowerNode(buildNodes()));
    assert.deepEqual(irForward, irSingle);
    assert.deepEqual(irReverse, irSingle);

    const padded = irReverse.children[0];
    assert.equal(padded?.kind, "node");
    if (padded?.kind === "node") {
      // `px-2` must always override left/right of `p-4` in canonical Tailwind v4 order.
      assert.deepEqual(padded.node.props.padding, {
        kind: "padding",
        top: 16,
        right: 8,
        bottom: 16,
        left: 8,
      });
    }
    const bgRedFirst = irReverse.children[1];
    const bgBlueFirst = irReverse.children[2];
    assert.equal(bgRedFirst?.kind, "node");
    assert.equal(bgBlueFirst?.kind, "node");
    if (bgRedFirst?.kind === "node" && bgBlueFirst?.kind === "node") {
      assert.deepEqual(bgRedFirst.node.props.bg, bgBlueFirst.node.props.bg);
      assert.equal(bgRedFirst.node.props.bg?.kind, "color");
      if (bgRedFirst.node.props.bg?.kind === "color") {
        assert.ok(
          bgRedFirst.node.props.bg.r > bgRedFirst.node.props.bg.b,
          "bg-red-500 sorts after bg-blue-500 and must win in both orders",
        );
      }
    }
  });

  test("compiles 150 distinct arbitrary color tokens incrementally with exact parsed color declarations", async () => {
    const plugin = await createStylePlugin({
      projectDir: resolve(import.meta.dirname, "../../.."),
    });

    const anchorBefore = plugin.resolveTokens(["p-4"]);
    assert.equal(anchorBefore.rules.length, 1);
    const anchorDeclsBefore = structuredClone(anchorBefore.rules[0]!.declarations);

    const tokens = Array.from({ length: 150 }, (_, i) => {
      const hex = (0x100000 + i * 137).toString(16).padStart(6, "0");
      return {
        token: `text-[#${hex}]`,
        r: ((0x100000 + i * 137) >> 16) & 0xff,
        g: ((0x100000 + i * 137) >> 8) & 0xff,
        b: (0x100000 + i * 137) & 0xff,
      };
    });

    for (const item of tokens) {
      const resolved = plugin.resolveTokens([item.token]);
      assert.equal(resolved.unknownTokens.length, 0);
      assert.equal(resolved.rules.length, 1);
      assert.equal(resolved.rules[0]?.token, item.token);
      const colorDecl = resolved.rules[0]?.declarations.find((d) => d.property === "color");
      assert.ok(colorDecl, `missing color declaration for ${item.token}`);
      const parsed = parseCssColor(colorDecl.value);
      assert.deepEqual(parsed, { r: item.r, g: item.g, b: item.b });
    }

    // Previously cached anchor rule remains intact after 150 incremental compiles.
    const anchorAfter = plugin.resolveTokens(["p-4"]);
    assert.deepEqual(anchorAfter.rules[0]?.declarations, anchorDeclsBefore);

    // Lower the last arbitrary token through @draki/core to verify full end-to-end resolution.
    const last = tokens[149]!;
    const ir = withStylePlugin(plugin, () =>
      validateAndLowerNode(<Text class={last.token}>Token</Text>),
    );
    assert.deepEqual(ir.props.color, {
      kind: "color",
      r: last.r,
      g: last.g,
      b: last.b,
    });
  });

  test("handles @theme CSS functions, @property precedence, unlayered CSS trailing utilities, empty/cached errors, and percentage bounds", async () => {
    const customPlugin = await createStylePlugin({
      projectDir: resolve(import.meta.dirname, "../../.."),
      cssSource: `
        @import "tailwindcss";
        @theme {
          --color-brand: #006cec;
          --color-brand-soft: --alpha(var(--color-brand) / 50%);
          --color-brand-alias: --theme(--color-brand);
          --spacing-card: --spacing(5);
          --tw-shadow-alpha: 40%;
        }
        .override-pad {
          padding: 32px;
        }
      `,
    });

    // Empty token input returns empty rules without throwing.
    const emptyRes = customPlugin.resolveTokens([]);
    assert.deepEqual(emptyRes.rules, []);
    assert.deepEqual(emptyRes.unknownTokens, []);

    // `@theme` CSS functions (`--alpha()`, `--theme()`, `--spacing()`) expand cleanly,
    // `@property` emitted by `shadow-lg` does not overwrite `@theme` `--tw-shadow-alpha`,
    // and unlayered `.override-pad` trails `@layer utilities` (`p-4`) to win in the cascade.
    const ir = withStylePlugin(customPlugin, () =>
      validateAndLowerNode(
        <Column>
          <Container class="bg-brand-soft p-card" />
          <Container class="bg-brand-alias shadow-lg shadow-blue-500" />
          <Container class="override-pad p-4" />
        </Column>,
      ),
    );

    assert.equal(customPlugin.resolveTokens(["shadow-lg"]).themeVars.get("--tw-shadow-alpha"), "40%");

    const softBox = ir.children[0];
    assert.equal(softBox?.kind, "node");
    if (softBox?.kind === "node") {
      assert.deepEqual(softBox.node.props.bg, { kind: "color", r: 0x00, g: 0x6c, b: 0xec, a: 0.5 });
      assert.deepEqual(softBox.node.props.padding, {
        kind: "padding",
        top: 20,
        right: 20,
        bottom: 20,
        left: 20,
      });
    }

    const aliasBox = ir.children[1];
    assert.equal(aliasBox?.kind, "node");
    if (aliasBox?.kind === "node") {
      assert.deepEqual(aliasBox.node.props.bg, { kind: "color", r: 0x00, g: 0x6c, b: 0xec });
      assert.equal(aliasBox.node.props.shadow?.kind, "shadow");
      if (aliasBox.node.props.shadow?.kind === "shadow") {
        assert.ok(
          Math.abs(aliasBox.node.props.shadow.a - 0.4) < 0.02,
          "@theme --tw-shadow-alpha: 40% must not be overwritten by @property initial-value: 100%",
        );
      }
    }

    const unlayeredBox = ir.children[2];
    assert.equal(unlayeredBox?.kind, "node");
    if (unlayeredBox?.kind === "node") {
      assert.deepEqual(unlayeredBox.node.props.padding, {
        kind: "padding",
        top: 32,
        right: 32,
        bottom: 32,
        left: 32,
      });
    }

    // Cached invalid-variant error must re-throw StaticEvalError on subsequent calls too.
    assert.throws(
      () => customPlugin.resolveTokens(["md:p-4"]),
      (err) => err instanceof StaticEvalError && /Unsupported Tailwind variant/.test(err.message),
    );
    assert.throws(
      () => customPlugin.resolveTokens(["md:p-4"]),
      (err) => err instanceof StaticEvalError && /Unsupported Tailwind variant/.test(err.message),
    );

    // Percentage boundary widths: 0% -> fixed(0), 100% -> fill, 0.01% -> portion(1), negative -> error.
    const boundsIr = validateAndLowerNode(
      <Column>
        <Container class="w-[0%]" />
        <Container class="w-[100%]" />
        <Container class="w-[0.01%]" />
      </Column>,
    );
    const widths = boundsIr.children.map((c) => {
      assert.equal(c.kind, "node");
      return c.node.props.width;
    });
    assert.deepEqual(widths, [
      { kind: "length", mode: "fixed", value: 0 },
      { kind: "length", mode: "fill" },
      { kind: "length", mode: "portion", value: 1 },
    ]);
    assert.throws(
      () => validateAndLowerNode(<Container class="w-[-10%]" />),
      (err) => err instanceof StaticEvalError && /Invalid CSS width "-10%"/.test(err.message),
    );
  });

  test("strips !important, ignores commented tailwind imports, and walks nested media rules", async () => {
    const parsed = parseCompiledTailwindCss(`
      .bg-hot {
        background-color: #ef4444 !important;
        @media (min-width: 1px) {
          color: #111 !important;
        }
        & .child {
          outline-color: #222 !important;
        }
      }
    `);
    const decls = parsed.rulesByToken.get("bg-hot")?.[0]?.rule.declarations ?? [];
    assert.deepEqual(
      decls.map((decl) => [decl.property, decl.value]),
      [
        ["background-color", "#ef4444"],
        ["color", "#111"],
        ["outline-color", "#222"],
      ],
    );

    const plugin = await createStylePlugin({
      projectDir: process.cwd(),
      cssSource: `/* @import "tailwindcss"; */\n/* @custom-variant dark (&:where(.dark, .dark *)); */\n`,
    });
    const resolved = plugin.resolveTokens(["p-4"]);
    assert.ok(resolved.rules.some((rule) => rule.declarations.some((decl) => decl.property === "padding")));
    const ir = withStylePlugin(plugin, () => validateAndLowerNode(<Container class="p-4" />));
    assert.equal(ir.props.padding?.kind, "padding");
  });

  test("memoizes token order and class-list resolution across 500 nodes while preserving cascade permutation invariance", async () => {
    const plugin = await createStylePlugin({
      projectDir: resolve(import.meta.dirname, "../../.."),
    });

    // Cascade permutation invariance: `"px-4 p-2"` and `"p-2 px-4"` produce identical canonical order.
    const permA = plugin.resolveTokens(["px-4", "p-2"]);
    const permB = plugin.resolveTokens(["p-2", "px-4"]);
    assert.deepEqual(
      permA.rules.map((r) => r.token),
      ["p-2", "px-4"],
    );
    assert.deepEqual(
      permB.rules.map((r) => r.token),
      ["p-2", "px-4"],
    );

    const irA = withStylePlugin(plugin, () => validateAndLowerNode(<Container class="px-4 p-2" />));
    const irB = withStylePlugin(plugin, () => validateAndLowerNode(<Container class="p-2 px-4" />));
    assert.deepEqual(irA.props, irB.props);
    assert.deepEqual(irA.props.padding, {
      kind: "padding",
      top: 8,
      right: 16,
      bottom: 8,
      left: 16,
    });

    // Mutating returned arrays must not corrupt memoized cache entries.
    const beforeMutate = plugin.resolveTokens(["px-4", "p-2"]);
    beforeMutate.rules.pop();
    beforeMutate.unknownTokens.push("mutated");
    const afterMutate = plugin.resolveTokens(["px-4", "p-2"]);
    assert.deepEqual(
      afterMutate.rules.map((r) => r.token),
      ["p-2", "px-4"],
    );
    assert.deepEqual(afterMutate.unknownTokens, []);

    // 500 elements reusing 20 class strings (including variants) must not repeatedly recompile or re-sort.
    const freshPlugin = await createStylePlugin({
      projectDir: resolve(import.meta.dirname, "../../.."),
    });
    const templates = Array.from({ length: 20 }, (_, i) => [
      "w-full",
      `p-[${4 + i * 2}px]`,
      `px-${(i % 4) + 2}`,
      "rounded-lg",
      i % 2 === 0 ? "bg-neutral-900" : "bg-slate-900",
      "text-white",
      "hover:bg-neutral-800",
      "dark:bg-neutral-950",
    ]);

    for (let i = 0; i < 500; i++) {
      const res = freshPlugin.resolveTokens(templates[i % templates.length]!);
      assert.equal(res.unknownTokens.length, 0);
      assert.equal(res.rules.length, templates[i % templates.length]!.length);
    }

    const statsSym = Symbol.for("draki.tailwind.debugStats");
    const stats = (freshPlugin as unknown as Record<symbol, {
      compileBatchCalls: number;
      sortKeyComputeCalls: number;
      tokenOrderCacheSize: number;
      resolveCacheHits: number;
      resolveCacheMisses: number;
      sortCalls: number;
    }>)[statsSym];
    assert.ok(stats, "expected internal debug stats on Tailwind StylePlugin");
    assert.equal(stats.resolveCacheMisses, 20);
    assert.equal(stats.resolveCacheHits, 480);
    assert.equal(stats.sortCalls, 20, "must only sort once per unique class-list key");
    assert.ok(
      stats.compileBatchCalls > 0 && stats.compileBatchCalls <= 20,
      `expected compile batches only for newly-seen tokens (got ${stats.compileBatchCalls})`,
    );
    assert.ok(
      stats.sortKeyComputeCalls > 0 && stats.sortKeyComputeCalls === stats.tokenOrderCacheSize,
      `expected one sort-key computation per unique token (got ${stats.sortKeyComputeCalls} vs cache size ${stats.tokenOrderCacheSize})`,
    );

    // Resolving already-known tokens (incl. variants) in a brand-new permutation must NOT recompile or recompute sort keys.
    const compilesBefore = stats.compileBatchCalls;
    const sortKeysBefore = stats.sortKeyComputeCalls;
    const reversed = freshPlugin.resolveTokens([...templates[0]!].reverse());
    assert.deepEqual(
      reversed.rules.map((r) => r.token),
      freshPlugin.resolveTokens(templates[0]!).rules.map((r) => r.token),
    );
    assert.equal(
      stats.compileBatchCalls,
      compilesBefore,
      "already-known tokens must not re-invoke Tailwind compilation",
    );
    assert.equal(
      stats.sortKeyComputeCalls,
      sortKeysBefore,
      "already-known tokens must read cached sort keys without recomputation",
    );
  });

  test("resolves :root vs .dark / [data-draki-dark] / @media (prefers-color-scheme: dark) CSS custom properties across arbitrary var(), @theme, @theme inline, states, and data variants", async () => {
    const projectDir = resolve(import.meta.dirname, "../../..");
    const state = createStateProxy<ProfileState>();
    const save = createContractAction<[]>("Save");

    // 1. Standard shadcn/Tailwind v4 `@layer base` `:root` + `.dark` + `@theme inline` + `@theme`
    const shadcnPlugin = await createStylePlugin({
      projectDir,
      cssSource: `
        @import "tailwindcss";
        @layer base {
          :root {
            --raw-card: #f4f4f5;
            --card: var(--raw-card);
            --foreground: #09090b;
            --border: #e4e4e7;
            --accent: #dbeafe;
          }
          .dark {
            --dark-surface: #18181b;
            --raw-card: var(--dark-surface);
            --foreground: #fafafa;
            --border: #27272a;
            --accent: #1e3a8a;
          }
        }
        @theme inline {
          --color-card: var(--card);
          --color-foreground: var(--foreground);
        }
        @theme {
          --color-accent-theme: var(--accent);
        }
      `,
    });

    // Non-referencing utilities (`p-4`) must not receive extraneous synthetic dark rules.
    assert.equal(shadcnPlugin.resolveTokens(["p-4"]).rules.length, 1);

    const ir = withStylePlugin(shadcnPlugin, () =>
      validateAndLowerNode(
        <Container class="bg-[var(--card)] border border-[var(--border)] p-4">
          <Text class="text-[var(--foreground)]">Arbitrary var()</Text>
          <Container class="bg-card/80">
            <Text class="text-foreground">Theme inline token</Text>
          </Container>
          <Button
            onClick={save}
            data-active={state.isActive}
            class="bg-accent-theme hover:bg-[var(--accent)] data-[active]:bg-[var(--card)]"
          >
            Interactive
          </Button>
          <Container class="bg-[var(--card)] dark:bg-[#ef4444]" />
        </Container>,
      ),
    );

    // Light (:root) vs Dark (.dark) on arbitrary `bg-[var(--card)]` and `border-[var(--border)]`
    assert.deepEqual(ir.props.bg, { kind: "color", r: 0xf4, g: 0xf4, b: 0xf5 });
    assert.deepEqual(ir.dark?.props?.bg, { kind: "color", r: 0x18, g: 0x18, b: 0x1b });
    assert.deepEqual(ir.props.border_color, { kind: "color", r: 0xe4, g: 0xe4, b: 0xe7 });
    assert.deepEqual(ir.dark?.props?.border_color, { kind: "color", r: 0x27, g: 0x27, b: 0x2a });

    // `text-[var(--foreground)]`
    const arbTxt = ir.children[0];
    assert.equal(arbTxt?.kind, "node");
    if (arbTxt?.kind === "node") {
      assert.deepEqual(arbTxt.node.props.color, { kind: "color", r: 0x09, g: 0x09, b: 0x0b });
      assert.deepEqual(arbTxt.node.dark?.props?.color, { kind: "color", r: 0xfa, g: 0xfa, b: 0xfa });
    }

    // `@theme inline` (`bg-card/80` + `text-foreground`)
    const inlineCard = ir.children[1];
    assert.equal(inlineCard?.kind, "node");
    if (inlineCard?.kind === "node") {
      assert.deepEqual(inlineCard.node.props.bg, {
        kind: "color",
        r: 0xf4,
        g: 0xf4,
        b: 0xf5,
        a: 0.8,
      });
      assert.deepEqual(inlineCard.node.dark?.props?.bg, {
        kind: "color",
        r: 0x18,
        g: 0x18,
        b: 0x1b,
        a: 0.8,
      });
      const inlineTxt = inlineCard.node.children[0];
      assert.equal(inlineTxt?.kind, "node");
      if (inlineTxt?.kind === "node") {
        assert.deepEqual(inlineTxt.node.props.color, { kind: "color", r: 0x09, g: 0x09, b: 0x0b });
        assert.deepEqual(inlineTxt.node.dark?.props?.color, {
          kind: "color",
          r: 0xfa,
          g: 0xfa,
          b: 0xfa,
        });
      }
    }

    // `@theme` (`bg-accent-theme`), `hover:bg-[var(--accent)]`, and `data-[active]:bg-[var(--card)]`
    const btn = ir.children[2];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.deepEqual(btn.node.props.bg, { kind: "color", r: 0xdb, g: 0xea, b: 0xfe });
      assert.deepEqual(btn.node.dark?.props?.bg, { kind: "color", r: 0x1e, g: 0x3a, b: 0x8a });
      assert.deepEqual(btn.node.states?.hovered?.bg, { kind: "color", r: 0xdb, g: 0xea, b: 0xfe });
      assert.deepEqual(btn.node.dark?.states?.hovered?.bg, {
        kind: "color",
        r: 0x1e,
        g: 0x3a,
        b: 0x8a,
      });
      const activeRule = btn.node.data_styles?.find((r) => r.attr === "active");
      assert.deepEqual(activeRule?.props?.bg, { kind: "color", r: 0xf4, g: 0xf4, b: 0xf5 });
      assert.deepEqual(activeRule?.dark_props?.bg, { kind: "color", r: 0x18, g: 0x18, b: 0x1b });
    }

    // Explicit `dark:bg-[#ef4444]` must always override `.dark` variable value
    const explicitDark = ir.children[3];
    assert.equal(explicitDark?.kind, "node");
    if (explicitDark?.kind === "node") {
      assert.deepEqual(explicitDark.node.props.bg, { kind: "color", r: 0xf4, g: 0xf4, b: 0xf5 });
      assert.deepEqual(explicitDark.node.dark?.props?.bg, {
        kind: "color",
        r: 0xef,
        g: 0x44,
        b: 0x44,
      });
    }

    // 2. Unlayered `[data-draki-dark]`, `@media (prefers-color-scheme: dark) { :root { ... } }`,
    // and user-supplied `@custom-variant dark (&:where(.dark, .dark *));`
    const attrAndMediaPlugin = await createStylePlugin({
      projectDir,
      cssSource: `
        @import "tailwindcss";
        @custom-variant dark (&:where(.dark, .dark *));
        :root {
          --panel: #ffffff;
          --ink: #111827;
        }
        [data-draki-dark] {
          --panel: #0f172a;
        }
        @media (prefers-color-scheme: dark) {
          :root {
            --ink: #e2e8f0;
          }
        }
      `,
    });

    const attrIr = withStylePlugin(attrAndMediaPlugin, () =>
      validateAndLowerNode(
        <Container class="bg-[var(--panel)] dark:border-[#334155] border">
          <Text class="text-[var(--ink)]">Media + Attribute Dark</Text>
        </Container>,
      ),
    );
    assert.deepEqual(attrIr.props.bg, { kind: "color", r: 0xff, g: 0xff, b: 0xff });
    assert.deepEqual(attrIr.dark?.props?.bg, { kind: "color", r: 0x0f, g: 0x17, b: 0x2a });
    assert.deepEqual(attrIr.dark?.props?.border_color, { kind: "color", r: 0x33, g: 0x41, b: 0x55 });
    const mediaTxt = attrIr.children[0];
    assert.equal(mediaTxt?.kind, "node");
    if (mediaTxt?.kind === "node") {
      // `@media (prefers-color-scheme: dark) { :root }` must NOT overwrite light `:root`!
      assert.deepEqual(mediaTxt.node.props.color, { kind: "color", r: 0x11, g: 0x18, b: 0x27 });
      assert.deepEqual(mediaTxt.node.dark?.props?.color, {
        kind: "color",
        r: 0xe2,
        g: 0xe8,
        b: 0xf0,
      });
    }
  });

  test("bounds resolveCache with O(1) LRU eviction and validates maxResolveCacheEntries", async () => {
    const projectDir = resolve(import.meta.dirname, "../../..");
    assert.ok(
      DEFAULT_RESOLVE_CACHE_MAX_ENTRIES >= 4096 && DEFAULT_RESOLVE_CACHE_MAX_ENTRIES <= 8192,
    );

    await assert.rejects(
      () => createStylePlugin({ projectDir, maxResolveCacheEntries: 0 }),
      (err) => err instanceof StaticEvalError && /maxResolveCacheEntries/.test(err.message),
    );
    await assert.rejects(
      () => createStylePlugin({ projectDir, maxResolveCacheEntries: -4 }),
      (err) => err instanceof StaticEvalError && /maxResolveCacheEntries/.test(err.message),
    );
    await assert.rejects(
      () => createStylePlugin({ projectDir, maxResolveCacheEntries: 2.5 }),
      (err) => err instanceof StaticEvalError && /maxResolveCacheEntries/.test(err.message),
    );

    const cappedPlugin = await createStylePlugin({
      projectDir,
      maxResolveCacheEntries: 4,
    });
    const statsSym = Symbol.for("draki.tailwind.debugStats");
    const getStats = () =>
      (cappedPlugin as unknown as Record<
        symbol,
        {
          resolveCacheHits: number;
          resolveCacheMisses: number;
          resolveCacheEvictions: number;
          resolveCacheSize: number;
          resolveCacheMaxEntries: number;
        }
      >)[statsSym]!;

    assert.equal(getStats().resolveCacheMaxEntries, 4);

    // Fill cache to capacity: [p-1, p-2, p-3, p-4]
    for (const tok of ["p-1", "p-2", "p-3", "p-4"]) {
      cappedPlugin.resolveTokens([tok]);
    }
    assert.equal(getStats().resolveCacheSize, 4);
    assert.equal(getStats().resolveCacheEvictions, 0);

    // Touch `p-1` so it becomes most-recently-used -> LRU order: [p-2, p-3, p-4, p-1]
    cappedPlugin.resolveTokens(["p-1"]);
    assert.equal(getStats().resolveCacheHits, 1);

    // Insert `p-5` -> must evict `p-2` (oldest), keeping `p-1` resident!
    cappedPlugin.resolveTokens(["p-5"]);
    assert.equal(getStats().resolveCacheSize, 4);
    assert.equal(getStats().resolveCacheEvictions, 1);

    const hitsBeforeP1 = getStats().resolveCacheHits;
    cappedPlugin.resolveTokens(["p-1"]);
    assert.equal(getStats().resolveCacheHits, hitsBeforeP1 + 1, "recently touched p-1 must stay cached");

    const missesBeforeP2 = getStats().resolveCacheMisses;
    cappedPlugin.resolveTokens(["p-2"]);
    assert.equal(getStats().resolveCacheMisses, missesBeforeP2 + 1, "LRU p-2 must have been evicted");
    assert.equal(getStats().resolveCacheSize, 4);

    // Stress 32 distinct combinations: cache size never exceeds cap (4).
    for (let i = 0; i < 32; i++) {
      const res = cappedPlugin.resolveTokens([`p-[${i}px]`, "rounded-md"]);
      assert.equal(res.unknownTokens.length, 0);
      assert.ok(getStats().resolveCacheSize <= 4);
    }
    assert.equal(getStats().resolveCacheSize, 4);
    assert.ok(getStats().resolveCacheEvictions >= 30);
  });

  test("tokenizeClassList, space-delimited resolveTokens slots, CSS hex escapes, inline comments, and capacity-1 LRU", async () => {
    // 1. Zero-regex class-list tokenizer handles multi-whitespace, tabs/newlines, duplicates, and >16 token Set promotion.
    assert.deepEqual(tokenizeClassList(""), []);
    assert.deepEqual(tokenizeClassList("   \t\n  "), []);
    assert.deepEqual(
      tokenizeClassList("  w-full\tp-4\nrounded-lg   p-4  w-full  bg-neutral-900 "),
      ["w-full", "p-4", "rounded-lg", "bg-neutral-900"],
    );
    const twentyDistinct = Array.from({ length: 20 }, (_, i) => `p-[${i}px]`);
    assert.deepEqual(
      tokenizeClassList(`${twentyDistinct.join("  ")}  p-[0px]  p-[19px]`),
      twentyDistinct,
    );

    // 2. Space-containing token slots in resolveTokens normalize identically to pre-split tokens.
    const projectDir = resolve(import.meta.dirname, "../../..");
    const plugin = await createStylePlugin({ projectDir });
    const fromSplit = plugin.resolveTokens(["w-full", "p-4", "rounded-lg", "bg-neutral-900"]);
    const fromCombined = plugin.resolveTokens(["  w-full   p-4 ", "\trounded-lg\nbg-neutral-900  "]);
    assert.deepEqual(fromCombined.rules, fromSplit.rules);
    assert.deepEqual(fromCombined.unknownTokens, []);

    // 3. CSS hex code-point escapes (`\32 `), case-insensitive attribute selectors (`[data-theme="dark" i]`),
    //    and inline comments inside selectors, `@property`, and declarations parse cleanly.
    const parsedHexAndComments = parseCompiledTailwindCss(`
      /* leading comment */
      @property --tw-demo {
        syntax: "*";
        /* comment inside @property */
        initial-value: 12px;
      }
      :root /* light root */ {
        --surface: #fafafa;
      }
      [data-theme="dark" i] {
        --surface: #09090b;
      }
      .\\32 xl\\:p-4 {
        /* comment inside rule */
        padding: /* inline */ 16px !important;
      }
    `);
    assert.equal(parsedHexAndComments.themeVars.get("--tw-demo"), "12px");
    assert.equal(parsedHexAndComments.themeVars.get("--surface"), "#fafafa");
    assert.equal(parsedHexAndComments.darkThemeVars.get("--surface"), "#09090b");
    const hexDecls = parsedHexAndComments.rulesByToken.get("2xl:p-4")?.[0]?.rule.declarations;
    assert.deepEqual(hexDecls, [{ property: "padding", value: "16px" }]);

    // 4. Capacity-1 LRU boundary (`maxResolveCacheEntries: 1`) evicts and refreshes cleanly without stale pointers.
    const cap1 = await createStylePlugin({ projectDir, maxResolveCacheEntries: 1 });
    const statsSym = Symbol.for("draki.tailwind.debugStats");
    const getCap1Stats = () =>
      (cap1 as unknown as Record<
        symbol,
        {
          resolveCacheHits: number;
          resolveCacheMisses: number;
          resolveCacheEvictions: number;
          resolveCacheSize: number;
        }
      >)[statsSym]!;
    cap1.resolveTokens(["p-2"]);
    cap1.resolveTokens(["p-2"]);
    assert.equal(getCap1Stats().resolveCacheHits, 1);
    assert.equal(getCap1Stats().resolveCacheSize, 1);
    cap1.resolveTokens(["p-4"]);
    assert.equal(getCap1Stats().resolveCacheSize, 1);
    assert.equal(getCap1Stats().resolveCacheEvictions, 1);
    cap1.resolveTokens(["p-4"]);
    assert.equal(getCap1Stats().resolveCacheHits, 2);
  });
});
