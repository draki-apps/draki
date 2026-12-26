import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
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
  prepareStylePluginForProject,
  renderIrToXml,
  setActiveStylePlugin,
  validateAndLowerNode,
  withStylePlugin,
  type DrakiChild,
} from "@draki/core";
import { createStylePlugin, registerTailwindStylePlugin } from "../src/index.ts";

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
  });

  test("compiles cva + twMerge classes through official Tailwind v4 into canonical IR", () => {
    const state = createStateProxy<ProfileState>();
    const save = createContractAction<[]>("Save");

    const ir = validateAndLowerNode(
      <Panel tone="neutral" className="p-6 w-full">
        <Text class="text-xl font-bold">{state.username}</Text>
        <Show when={state.isEditing}>
          <Button onClick={save}>Save</Button>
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

    const xml = renderIrToXml(ir);
    assert.match(xml, /padding="24"/);
    assert.match(xml, /width="fill"/);
    assert.match(xml, /size="20"/);
    assert.match(xml, /weight="bold"/);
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
    assert.deepEqual(ir.props.radius, { kind: "number", value: 12 });
    assert.deepEqual(ir.props.clip, { kind: "boolean", value: true });
    assert.equal(ir.props.bg?.kind, "color");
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

    assert.equal(ir.dark?.props?.bg?.kind, "color");
    assert.equal(ir.dark?.props?.border_color?.kind, "color");

    const btn = ir.children[0];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.equal(btn.node.states?.hovered?.bg?.kind, "color");
      assert.equal(btn.node.states?.pressed?.bg?.kind, "color");
      assert.equal(btn.node.states?.disabled?.bg?.kind, "color");
      assert.equal(btn.node.dark?.states?.hovered?.bg?.kind, "color");
      assert.equal(btn.node.data_styles?.length, 2);
      const activeRule = btn.node.data_styles?.find((r) => r.attr === "active");
      assert.equal(activeRule?.props?.bg?.kind, "color");
      if (activeRule?.props?.bg?.kind === "color") {
        assert.equal(activeRule.props.bg.r, 0x00);
        assert.equal(activeRule.props.bg.g, 0x6c);
        assert.equal(activeRule.props.bg.b, 0xec);
        assert.equal(activeRule.props.bg.a, 0.12);
      }
      assert.equal(activeRule?.dark_props?.bg?.kind, "color");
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
    if (ir.props.gradient?.kind === "gradient") {
      assert.equal(ir.props.gradient.angle_deg, 90);
      assert.equal(ir.props.gradient.stops.length, 3);
    }
    assert.equal(ir.dark?.props?.gradient?.kind, "gradient");
    assert.equal(ir.props.shadow?.kind, "shadow");
    if (ir.props.shadow?.kind === "shadow") {
      assert.ok(ir.props.shadow.blur_radius > 0);
      assert.ok(ir.props.shadow.b > ir.props.shadow.r, "shadow-blue-500/30 should tint shadow blue");
    }
    assert.equal(ir.dark?.props?.shadow?.kind, "shadow");

    const btn = ir.children[0];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.equal(btn.node.props.gradient?.kind, "gradient");
      assert.equal(btn.node.states?.hovered?.gradient?.kind, "gradient");
      assert.equal(btn.node.states?.hovered?.shadow?.kind, "shadow");
      if (btn.node.states?.pressed?.shadow?.kind === "shadow") {
        assert.equal(btn.node.states.pressed.shadow.a, 0);
      }
    }
  });

  test("supports custom Tailwind v4 @theme design tokens and custom utilities", async () => {
    const customPlugin = await createStylePlugin({
      projectDir: process.cwd(),
      cssSource: `
        @import "tailwindcss";
        @theme {
          --color-brand: #006cec;
          --color-paper: #fdfdfe;
          --radius-card: 18px;
        }
      `,
    });

    const ir = withStylePlugin(customPlugin, () =>
      validateAndLowerNode(
        <Container class="bg-paper rounded-card p-5">
          <Container class="bg-brand/20">
            <Text class="text-brand">Branded</Text>
          </Container>
        </Container>,
      ),
    );

    assert.deepEqual(ir.props.bg, { kind: "color", r: 0xfd, g: 0xfd, b: 0xfe });
    assert.deepEqual(ir.props.radius, { kind: "number", value: 18 });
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
    const mono = fontsource("@fontsource/jetbrains-mono", {
      weights: [400],
      resolveFrom: join(process.cwd(), "examples/app-router-demo"),
    });
    assert.equal(mono.className, "font-['JetBrains_Mono']");

    const ir = validateAndLowerNode(
      <Text class={`${mono.className} text-sm`}>let x = 42;</Text>,
    );
    assert.deepEqual(ir.props.font_family, { kind: "string", value: "JetBrains Mono" });
    assert.deepEqual(ir.props.size, { kind: "number", value: 14 });
  });

  test("fails fast on typos, unsupported CSS properties, unsupported variants, and layout props in dark:", () => {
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
      () => validateAndLowerNode(<Button class="data-[a]:data-[b]:bg-white">X</Button>),
      (err) => err instanceof StaticEvalError && /duplicate data attribute/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Container class="p-4 dark:p-8" />),
      StaticEvalError,
    );
    assert.throws(
      () => validateAndLowerNode(<Button class="hover:p-8">X</Button>),
      StaticEvalError,
    );
    assert.throws(
      () => validateAndLowerNode(<Container class="hover:bg-neutral-800" />),
      StaticEvalError,
    );
  });

  test("auto-discovers @draki/tailwind only when installed in project package.json", async () => {
    const tmp = await mkdtemp(join(tmpdir(), "draki-style-discovery-"));
    try {
      const noPluginDir = join(tmp, "no-plugin");
      const withPluginDir = join(tmp, "with-plugin");
      await mkdir(join(noPluginDir, "app"), { recursive: true });
      await mkdir(join(withPluginDir, "app"), { recursive: true });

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

      clearStylePluginCache();
      const barePlugin = await prepareStylePluginForProject(noPluginDir);
      assert.equal(barePlugin, null);

      // Without plugin installed, inline style works and class fails fast!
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
    } finally {
      clearStylePluginCache();
      await registerTailwindStylePlugin();
      await rm(tmp, { recursive: true, force: true });
    }
  });
});
