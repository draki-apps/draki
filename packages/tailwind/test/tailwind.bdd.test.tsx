/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { resolve } from "node:path";
import { cva, type VariantProps } from "class-variance-authority";
import { twMerge } from "tailwind-merge";
import {
  Button,
  Column,
  Container,
  StaticEvalError,
  Text,
  clearStylePluginCache,
  createContractAction,
  createStateProxy,
  setActiveStylePlugin,
  validateAndLowerNode,
  withStylePlugin,
  type DrakiChild,
  type IrNode,
  type StylePlugin,
} from "@draki/core";
import { defineFeatureSuite, tableMaps, type BddStep } from "../../../tests/bdd/ts-harness.ts";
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

interface TailwindWorld {
  ir?: IrNode;
  customPlugin?: StylePlugin;
  invalidCases?: Array<{ className: string; element: string; errorPattern: string }>;
}

const featurePath = resolve(
  import.meta.dirname,
  "../../../tests/bdd/specs/core_tailwind_mdx_and_kits.feature",
);

defineFeatureSuite<TailwindWorld>(
  featurePath,
  () => ({}),
  async (world: TailwindWorld, step: BddStep) => {
    switch (step.text) {
      case "the default Tailwind v4 style plugin is registered": {
        await registerTailwindStylePlugin();
        break;
      }
      case "a Panel component composed with cva and twMerge is lowered into IR": {
        world.ir = validateAndLowerNode(
          <Panel tone="neutral" className="p-6 w-full">
            <Text class="text-xl font-bold">Overview</Text>
          </Panel>,
        );
        break;
      }
      case "twMerge resolves overridden padding and width utilities into canonical IR props": {
        const ir = world.ir!;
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
        break;
      }
      case "variant background and border colors compile to expected RGB tokens": {
        const ir = world.ir!;
        assert.equal(ir.props.bg?.kind, "color");
        assert.equal(ir.props.border_color?.kind, "color");
        if (ir.props.bg?.kind === "color" && ir.props.border_color?.kind === "color") {
          assert.ok(ir.props.bg.r < 40 && ir.props.bg.r === ir.props.bg.g);
          assert.ok(ir.props.border_color.r > ir.props.bg.r);
        }
        break;
      }
      case "a Container combines Tailwind class utilities with inline style overrides": {
        world.ir = validateAndLowerNode(
          <Container
            class="p-4 bg-neutral-900 rounded-sm"
            style={{ padding: "10px 20px", width: "100%", borderRadius: 12, overflow: "hidden" }}
          >
            <Column style={{ gap: 8 }}>
              <Text style={{ fontSize: 18, fontWeight: 600, color: "#34d399" }}>Hello</Text>
            </Column>
          </Container>,
        );
        break;
      }
      case "inline padding, borderRadius, width, overflow, fontSize, fontWeight, and color override the class values": {
        const ir = world.ir!;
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

        const col = ir.children[0];
        assert.equal(col?.kind, "node");
        if (col?.kind === "node") {
          const txt = col.node.children[0];
          assert.equal(txt?.kind, "node");
          if (txt?.kind === "node") {
            assert.deepEqual(txt.node.props.size, { kind: "number", value: 18 });
            assert.deepEqual(txt.node.props.weight, { kind: "string", value: "semibold" });
            assert.deepEqual(txt.node.props.color, { kind: "color", r: 0x34, g: 0xd3, b: 0x99 });
          }
        }
        break;
      }
      case "a Container and Button use dark:, hover:, active:, disabled:, and data-[...]: classes": {
        const state = createStateProxy<{ isActive: boolean; mode: string }>();
        const save = createContractAction<[]>("Save");
        world.ir = validateAndLowerNode(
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
        break;
      }
      case "light and dark color props, interactive state maps, and dynamic data_styles rules are lowered accurately": {
        const ir = world.ir!;
        assert.deepEqual(ir.props.bg, { kind: "color", r: 255, g: 255, b: 255 });
        assert.equal(ir.dark?.props?.bg?.kind, "color");
        assert.notDeepEqual(ir.dark?.props?.bg, ir.props.bg);

        const btn = ir.children[0];
        assert.equal(btn?.kind, "node");
        if (btn?.kind === "node") {
          assert.equal(btn.node.states?.hovered?.bg?.kind, "color");
          assert.equal(btn.node.states?.pressed?.bg?.kind, "color");
          assert.equal(btn.node.states?.disabled?.bg?.kind, "color");
          assert.equal(btn.node.dark?.states?.hovered?.bg?.kind, "color");
          assert.equal(btn.node.data_styles?.length, 2);

          const activeRule = btn.node.data_styles?.find((r) => r.attr === "active");
          assert.deepEqual(activeRule?.props?.bg, { kind: "color", r: 0x00, g: 0x6c, b: 0xec, a: 0.12 });
          assert.deepEqual(activeRule?.dark_props?.bg, { kind: "color", r: 0x1e, g: 0x89, b: 0xfd, a: 0.2 });

          const modeRule = btn.node.data_styles?.find((r) => r.attr === "mode");
          assert.equal(modeRule?.value, "write");
          assert.deepEqual(modeRule?.props?.bg, { kind: "color", r: 255, g: 255, b: 255 });
        }
        break;
      }
      case "a Container and Button use bg-gradient-to-r, bg-linear-to-br, dark gradient overrides, and tinted shadows": {
        world.ir = validateAndLowerNode(
          <Container class="bg-gradient-to-r from-blue-600 via-indigo-600 to-purple-600 dark:from-indigo-900 dark:to-slate-900 shadow-lg shadow-blue-500/30 dark:shadow-xl">
            <Button class="bg-linear-to-br from-emerald-500 to-cyan-500 hover:from-emerald-400 hover:to-cyan-400 shadow-sm hover:shadow-lg active:shadow-none">
              Gradient
            </Button>
          </Container>,
        );
        break;
      }
      case "gradient angles, color stops, dark inherited angles, and interactive shadow states are lowered accurately": {
        const ir = world.ir!;
        assert.equal(ir.props.gradient?.kind, "gradient");
        assert.equal(ir.dark?.props?.gradient?.kind, "gradient");
        if (ir.props.gradient?.kind === "gradient" && ir.dark?.props?.gradient?.kind === "gradient") {
          assert.equal(ir.props.gradient.angle_deg, 90);
          assert.equal(ir.dark.props.gradient.angle_deg, 90);
          assert.deepEqual(
            ir.props.gradient.stops.map((s) => s.offset),
            [0, 0.5, 1],
          );
        }
        assert.equal(ir.props.shadow?.kind, "shadow");
        assert.equal(ir.dark?.props?.shadow?.kind, "shadow");

        const btn = ir.children[0];
        assert.equal(btn?.kind, "node");
        if (btn?.kind === "node") {
          assert.equal(btn.node.props.gradient?.kind, "gradient");
          if (btn.node.props.gradient?.kind === "gradient") {
            assert.equal(btn.node.props.gradient.angle_deg, 135);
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
        break;
      }
      case "a custom Tailwind v4 style plugin defining @theme tokens and an @utility rule": {
        world.customPlugin = await createStylePlugin({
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
        break;
      }
      case "a Container uses the custom theme colors, border radius token, opacity modifier, and custom utility": {
        world.ir = withStylePlugin(world.customPlugin!, () =>
          validateAndLowerNode(
            <Container class="bg-paper rounded-card card-pad">
              <Container class="bg-brand/20">
                <Text class="text-brand">Branded</Text>
              </Container>
            </Container>,
          ),
        );
        break;
      }
      case "the lowered IR reflects the exact custom RGB color, opacity, radius, and padding values": {
        const ir = world.ir!;
        assert.deepEqual(ir.props.bg, { kind: "color", r: 0xfd, g: 0xfd, b: 0xfe });
        assert.deepEqual(ir.props.radius, { kind: "number", value: 18 });
        assert.deepEqual(ir.props.padding, {
          kind: "padding",
          top: 20,
          right: 20,
          bottom: 20,
          left: 20,
        });
        const inner = ir.children[0];
        assert.equal(inner?.kind, "node");
        if (inner?.kind === "node") {
          assert.deepEqual(inner.node.props.bg, { kind: "color", r: 0x00, g: 0x6c, b: 0xec, a: 0.2 });
        }
        break;
      }
      case "invalid Tailwind classes are lowered:": {
        world.invalidCases = tableMaps(step).map((row) => ({
          className: row.class_name!,
          element: row.element!,
          errorPattern: row.error_pattern!,
        }));
        break;
      }
      case "every invalid class throws a StaticEvalError matching its expected diagnostic pattern": {
        for (const item of world.invalidCases!) {
          assert.throws(
            () => {
              if (item.element === "Button") {
                validateAndLowerNode(<Button class={item.className}>X</Button>);
              } else {
                validateAndLowerNode(<Container class={item.className} />);
              }
            },
            (err) =>
              err instanceof StaticEvalError &&
              err.message.includes(item.errorPattern),
            `Expected StaticEvalError matching "${item.errorPattern}" for <${item.element} class="${item.className}">`,
          );
        }
        break;
      }
      default:
        throw new Error(`Unrecognized @tailwind BDD step (line ${step.line}): ${step.text}`);
    }
  },
  () => {
    setActiveStylePlugin(null);
    clearStylePluginCache();
  },
  { tag: "@tailwind" },
);
