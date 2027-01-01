import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { afterEach, beforeEach, describe, test } from "node:test";
import { extractCallerDirFromStack } from "../src/caller_dir.ts";
import { generateContractTs, parseRustContract } from "../src/contract.ts";
import { toIrExpr, type ListExpr } from "../src/ops.ts";
import {
  Button,
  Chart,
  Column,
  ComboBox,
  Container,
  For,
  Grid,
  Image,
  Input,
  Lottie,
  Markdown,
  Modal,
  MouseArea,
  Opaque,
  PaneGrid,
  Progress,
  QrCode,
  Row,
  ScrollArea,
  Show,
  ScrollArea,
  Stack,
  StaticEvalError,
  Svg,
  Table,
  Text,
  TextEditor,
  Tooltip,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  getActiveStylePlugin,
  parseCssLength,
  renderIrToXml,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  withStylePlugin,
  type StylePlugin,
} from "../src/index.ts";
import { clearRegisteredLotties } from "../src/lottie/bake.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";

interface ProfileState {
  username: string;
  isEditing: boolean;
  isBusy: boolean;
}

describe("@draki/core built-in CSS Attribute Transform & standard primitives", () => {
  let savedPlugin: StylePlugin | null = null;

  beforeEach(() => {
    savedPlugin = getActiveStylePlugin();
    setActiveStylePlugin(null);
  });

  afterEach(() => {
    setActiveStylePlugin(savedPlugin);
  });

  test("lowers standard inline style={{ ... }} without any style plugin installed", () => {
    const state = createStateProxy<ProfileState>();
    const save = createContractAction<[]>("Save");

    const ir = validateAndLowerNode(
      <Container
        style={{
          padding: 24,
          width: "100%",
          borderRadius: 6,
          border: "1px solid #262626",
          backgroundColor: "#171717",
          overflow: "hidden",
        }}
      >
        <Column style={{ gap: 12 }}>
          <Text style={{ fontSize: 20, fontWeight: "bold", color: "oklch(62.3% 0.214 259.815)" }}>
            {state.username}
          </Text>
          <Show when={state.isEditing}>
            <Button onClick={save} disabled={state.isBusy} style={{ padding: "8px 16px" }}>
              Save
            </Button>
          </Show>
        </Column>
      </Container>,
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
    assert.deepEqual(ir.props.border_color, { kind: "color", r: 0x26, g: 0x26, b: 0x26 });
    assert.deepEqual(ir.props.bg, { kind: "color", r: 0x17, g: 0x17, b: 0x17 });
    assert.deepEqual(ir.props.clip, { kind: "boolean", value: true });

    const col = ir.children[0];
    assert.equal(col?.kind, "node");
    if (col?.kind === "node") {
      assert.deepEqual(col.node.props.spacing, { kind: "number", value: 12 });
      const showNode = col.node.children[1];
      assert.equal(showNode?.kind, "node");
      if (showNode?.kind === "node") {
        const btn = showNode.node.children[0];
        assert.equal(btn?.kind, "node");
        if (btn?.kind === "node") {
          assert.deepEqual(btn.node.props.disabled, { kind: "state", path: ["isBusy"] });
          assert.deepEqual(btn.node.props.padding, {
            kind: "padding",
            top: 8,
            right: 16,
            bottom: 8,
            left: 16,
          });
        }
      }
    }

    const xml = renderIrToXml(ir);
    assert.match(xml, /padding="24"/);
    assert.match(xml, /width="fill"/);
    assert.match(xml, /bg="#171717"/);
    assert.match(xml, /size="20" weight="bold" color="#2b7fff" bind="self\.username"/);
    assert.match(xml, /when="self\.is_editing"/);
    assert.match(xml, /on_press="ContractAction\(Save\)"/);
  });

  test("evaluates CSS Color 4 (rgb, hsl, oklch, oklab, color-mix), calc() arithmetic, rem, per-corner radii, shadows, and linear-gradients", () => {
    const ir = validateAndLowerNode(
      <Container
        style={{
          width: "calc(1 / 2 * 100%)",
          maxWidth: "32rem",
          maxHeight: 420,
          borderTopLeftRadius: 12,
          borderTopRightRadius: 12,
          backgroundColor: "color-mix(in oklab, #0ea5e9 20%, transparent)",
          borderColor: "rgb(251 113 133 / 50%)",
          borderWidth: 1,
          backgroundImage: "linear-gradient(to right in oklab, #2563eb 0%, #4f46e5 50%, #9333ea 100%)",
          boxShadow: "0 10px 15px -3px rgb(59 130 246 / 0.25)",
        }}
      >
        <Row style={{ flexWrap: "wrap", gap: "0.5rem", overflow: "hidden" }}>
          <Text
            style={{
              lineHeight: 1.625,
              whiteSpace: "nowrap",
              color: "rgba(255, 255, 255, 0.8)",
              alignContent: "center",
            }}
          >
            Rich CSS Native Typography
          </Text>
          <MouseArea style={{ cursor: "pointer" }}>
            <Container style={{ flex: 1, backgroundColor: "transparent", borderBottomLeftRadius: 6 }} />
          </MouseArea>
        </Row>
      </Container>,
    );

    assert.deepEqual(ir.props.width, { kind: "length", mode: "portion", value: 500 });
    assert.deepEqual(ir.props.max_width, { kind: "number", value: 512 });
    assert.deepEqual(ir.props.max_height, { kind: "number", value: 420 });
    assert.deepEqual(ir.props.border_width, { kind: "number", value: 1 });
    assert.deepEqual(ir.props.radius, {
      kind: "radius",
      top_left: 12,
      top_right: 12,
      bottom_right: 0,
      bottom_left: 0,
    });
    assert.deepEqual(ir.props.bg, { kind: "color", r: 0x0e, g: 0xa5, b: 0xe9, a: 0.2 });
    assert.deepEqual(ir.props.border_color, { kind: "color", r: 0xfb, g: 0x71, b: 0x85, a: 0.5 });
    assert.deepEqual(ir.props.gradient, {
      kind: "gradient",
      angle_deg: 90,
      stops: [
        { offset: 0, r: 0x25, g: 0x63, b: 0xeb },
        { offset: 0.5, r: 0x4f, g: 0x46, b: 0xe5 },
        { offset: 1, r: 0x93, g: 0x33, b: 0xea },
      ],
    });
    assert.deepEqual(ir.props.shadow, {
      kind: "shadow",
      r: 59,
      g: 130,
      b: 246,
      a: 0.25,
      offset_x: 0,
      offset_y: 10,
      blur_radius: 15,
    });

    const row = ir.children[0];
    assert.equal(row?.kind, "node");
    if (row?.kind === "node") {
      assert.deepEqual(row.node.props.wrap, { kind: "boolean", value: true });
      assert.deepEqual(row.node.props.clip, { kind: "boolean", value: true });
      assert.deepEqual(row.node.props.spacing, { kind: "number", value: 8 });
      const txt = row.node.children[0];
      assert.equal(txt?.kind, "node");
      if (txt?.kind === "node") {
        assert.deepEqual(txt.node.props.line_height, { kind: "number", value: 1.625 });
        assert.deepEqual(txt.node.props.wrapping, { kind: "string", value: "none" });
        assert.deepEqual(txt.node.props.color, { kind: "color", r: 255, g: 255, b: 255, a: 0.8 });
        assert.deepEqual(txt.node.props.align_y, { kind: "string", value: "center" });
      }
      const ma = row.node.children[1];
      assert.equal(ma?.kind, "node");
      if (ma?.kind === "node") {
        assert.deepEqual(ma.node.props.cursor, { kind: "string", value: "pointer" });
        const innerBox = ma.node.children[0];
        assert.equal(innerBox?.kind, "node");
        if (innerBox?.kind === "node") {
          assert.deepEqual(innerBox.node.props.flex, { kind: "number", value: 1 });
          assert.deepEqual(innerBox.node.props.bg, { kind: "color", r: 0, g: 0, b: 0, a: 0 });
          assert.deepEqual(innerBox.node.props.radius, {
            kind: "radius",
            top_left: 0,
            top_right: 0,
            bottom_right: 0,
            bottom_left: 6,
          });
        }
      }
    }

    // Exercise general evalCalcExpr arithmetic (`+`, `-`, `*`, `/`, parens) plus hsl(), oklch(), and oklab().
    const calcIr = validateAndLowerNode(
      <Container
        style={{
          width: "calc(10rem + 24px)",
          padding: "calc((40px - 8px) / 2)",
          backgroundColor: "hsl(210 100% 50% / 50%)",
          borderColor: "oklch(62.3% 0.214 259.815 / 0.8)",
          borderWidth: 1,
        }}
      >
        <Text style={{ color: "oklab(0.7 -0.1 0.1)" }}>Color 4</Text>
      </Container>,
    );
    assert.deepEqual(calcIr.props.width, { kind: "length", mode: "fixed", value: 184 });
    assert.deepEqual(calcIr.props.padding, { kind: "padding", top: 16, right: 16, bottom: 16, left: 16 });
    assert.deepEqual(calcIr.props.bg, { kind: "color", r: 0, g: 128, b: 255, a: 0.5 });
    assert.deepEqual(calcIr.props.border_color, { kind: "color", r: 0x2b, g: 0x7f, b: 0xff, a: 0.8 });
    const oklabText = calcIr.children[0];
    assert.equal(oklabText?.kind, "node");
    if (oklabText?.kind === "node") {
      assert.equal(oklabText.node.props.color?.kind, "color");
      if (oklabText.node.props.color?.kind === "color") {
        // Negative oklab `a` and positive `b` yields a greenish hue (g > r && g > b).
        assert.ok(oklabText.node.props.color.g > oklabText.node.props.color.r);
        assert.ok(oklabText.node.props.color.g > oklabText.node.props.color.b);
      }
    }
  });

  test("rejects class/className without a style plugin, removed flat style props, invalid style values, and closures", () => {
    assert.throws(
      () => validateAndLowerNode(<Container class="p-4" />),
      (err) => err instanceof StaticEvalError && /@draki\/tailwind/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error flat visual props are forbidden; use style={{ ... }} or className
          <Text color="#ffffff">No flat color prop</Text>,
        ),
      (err) => err instanceof StaticEvalError && /Style prop "color"/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error flat visual props are forbidden
          <Container bg="#171717" />,
        ),
      (err) => err instanceof StaticEvalError && /Style prop "bg"/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error flat visual props are forbidden
          <Container padding={16} />,
        ),
      (err) => err instanceof StaticEvalError && /Style prop "padding"/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error explicit hover object prop is forbidden
          <Button hover={{ bg: "#111111" }}>No hover prop</Button>,
        ),
      (err) => err instanceof StaticEvalError && /Style prop "hover"/.test(err.message),
    );

    // Invalid inline style shapes & values fail fast with concrete diagnostics
    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error invalid style type
          <Container style="padding: 4px" />,
        ),
      (err) => err instanceof StaticEvalError && /plain CSS style object/.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error array is not a valid style object
          <Container style={[]} />,
        ),
      (err) => err instanceof StaticEvalError && /plain CSS style object/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Container style={{ padding: Number.NaN }} />),
      (err) => err instanceof StaticEvalError && /Invalid value for <Container style/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Container style={{ width: "calc(10px / 0)" }} />),
      (err) => err instanceof StaticEvalError && /Invalid CSS width/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Svg content="<svg />" style={{ opacity: 1.5 }} />),
      (err) => err instanceof StaticEvalError && /Invalid CSS opacity/.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error Container only accepts dynamic NumExpr opacity, not static numbers
          <Container style={{ opacity: 0.5 }} />,
        ),
      (err) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "opacity".*on <Container>/.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error unsupported CSS property
          <Container style={{ backdropFilter: "blur(4px)" }} />,
        ),
      (err) => err instanceof StaticEvalError && /Unsupported CSS property "backdrop-filter"/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <Button
            // @ts-expect-error testing runtime guard against closures
            onClick={() => console.log("boom")}
          >
            Bad
          </Button>,
        ),
      (err) => err instanceof StaticEvalError && /JS function\/closure/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error testing runtime guard against class instances
          <Container extra={new Date()}>
            <Text>Hello</Text>
          </Container>,
        ),
      (err) => err instanceof StaticEvalError && /Date/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <Container style={{ animation: "spin 1s linear infinite" }}>
            <Text>No spin on Container</Text>
          </Container>,
        ),
      (err) => err instanceof StaticEvalError && /"animate-spin" is only supported on <Svg>/.test(err.message),
    );
  });

  test("integrates with pluggable StylePlugin (dark:, states, var() inheritance, optional decls, data-* negative controls, and exception safety)", () => {
    const save = createContractAction<[]>("Save");

    const ir = withStylePlugin(mockStylePlugin, () =>
      validateAndLowerNode(
        <Container
          class="p-4 bg-white dark:bg-neutral-900"
          style={{ padding: "10px 20px", borderRadius: 12 }}
        >
          <Button
            onClick={save}
            data-active={false}
            class="text-sm bg-blue-600 hover:bg-blue-500 active:bg-blue-700 disabled:bg-neutral-800 dark:bg-neutral-800 dark:hover:bg-blue-500 data-[active]:bg-emerald-600"
          >
            Save
          </Button>
        </Container>,
      ),
    );

    assert.deepEqual(ir.props.bg, { kind: "color", r: 255, g: 255, b: 255 });
    assert.deepEqual(ir.props.padding, { kind: "padding", top: 10, right: 20, bottom: 10, left: 20 });
    assert.deepEqual(ir.props.radius, { kind: "number", value: 12 });
    assert.deepEqual(ir.dark?.props?.bg, { kind: "color", r: 0x17, g: 0x17, b: 0x17 });

    const btn = ir.children[0];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      // Negative control: static `data-active={false}` must NOT fold `data-[active]:bg-emerald-600`!
      assert.deepEqual(btn.node.props.bg, { kind: "color", r: 0x25, g: 0x63, b: 0xeb });
      assert.equal(btn.node.data_styles, undefined);
      // Optional bundled line-height on `text-sm` is ignored on Button while `size` is applied.
      assert.deepEqual(btn.node.props.size, { kind: "number", value: 14 });
      assert.equal(btn.node.props.line_height, undefined);
      assert.deepEqual(btn.node.dark?.props?.bg, { kind: "color", r: 0x26, g: 0x26, b: 0x26 });
      assert.deepEqual(btn.node.states?.hovered?.bg, { kind: "color", r: 0x3b, g: 0x82, b: 0xf6 });
      assert.deepEqual(btn.node.states?.pressed?.bg, { kind: "color", r: 0x1d, g: 0x4e, b: 0xd8 });
      assert.deepEqual(btn.node.states?.disabled?.bg, { kind: "color", r: 0x26, g: 0x26, b: 0x26 });
      assert.deepEqual(btn.node.dark?.states?.hovered?.bg, { kind: "color", r: 0x3b, g: 0x82, b: 0xf6 });
    }

    // Re-evaluating inherited var() when dark: overrides a custom property, plus `initial` fallback & cycle termination
    const varPlugin: StylePlugin = {
      name: "var-test-plugin",
      resolveTokens(tokens) {
        return {
          themeVars: new Map([
            ["--surface", "#ffffff"],
            ["--unset-var", "initial"],
            ["--cyc-a", "var(--cyc-b)"],
            ["--cyc-b", "var(--cyc-a)"],
          ]),
          rules: tokens.map((t) => {
            if (t === "surface") {
              return {
                token: t,
                selector: {},
                declarations: [
                  { property: "background-color", value: "var(--surface)" },
                  { property: "border-color", value: "var(--unset-var, #123456)" },
                ],
              };
            }
            if (t === "cycle-bad") {
              return {
                token: t,
                selector: {},
                declarations: [{ property: "background-color", value: "var(--cyc-a)" }],
              };
            }
            return {
              token: t,
              selector: { dark: true },
              declarations: [{ property: "--surface", value: "#111111" }],
            };
          }),
          unknownTokens: [],
        };
      },
    };
    const varIr = withStylePlugin(varPlugin, () =>
      validateAndLowerNode(<Container class="surface dark:surface-override" />),
    );
    assert.deepEqual(varIr.props.bg, { kind: "color", r: 0xff, g: 0xff, b: 0xff });
    assert.deepEqual(varIr.props.border_color, { kind: "color", r: 0x12, g: 0x34, b: 0x56 });
    assert.deepEqual(varIr.dark?.props?.bg, { kind: "color", r: 0x11, g: 0x11, b: 0x11 });

    // Circular CSS custom property terminates cleanly and fails fast instead of hanging.
    assert.throws(
      () => withStylePlugin(varPlugin, () => validateAndLowerNode(<Container class="cycle-bad" />)),
      (err) => err instanceof StaticEvalError && /Invalid CSS background-color/.test(err.message),
    );

    // `withStylePlugin` restores previous plugin even when callback throws.
    assert.equal(getActiveStylePlugin(), null);
    assert.throws(() => {
      withStylePlugin(mockStylePlugin, () => {
        assert.equal(getActiveStylePlugin(), mockStylePlugin);
        throw new Error("unwind-check");
      });
    }, /unwind-check/);
    assert.equal(getActiveStylePlugin(), null);

    // Strict guards apply to StylePlugin outputs with exact diagnostics
    withStylePlugin(mockStylePlugin, () => {
      assert.throws(
        () => validateAndLowerNode(<Container class="p-4 unknown-magic" />),
        (err) => err instanceof StaticEvalError && /unknown-magic/.test(err.message),
      );
      assert.throws(
        () => validateAndLowerNode(<Container class="p-4 dark:p-8" />),
        (err) =>
          err instanceof StaticEvalError &&
          /"dark:" variant on <Container> cannot override prop "padding"/.test(err.message),
      );
      assert.throws(
        () => validateAndLowerNode(<Container class="hover:bg-neutral-800" />),
        (err) =>
          err instanceof StaticEvalError &&
          /Interactive pseudo-class "hovered" is not supported on <Container>/.test(err.message),
      );
      assert.throws(
        () => validateAndLowerNode(<Button class="hover:p-8">No</Button>),
        (err) =>
          err instanceof StaticEvalError &&
          /Interactive pseudo-class "hovered" on <Button> cannot override layout prop "padding"/.test(err.message),
      );
      assert.throws(
        () => validateAndLowerNode(<Button class="leading-6">No</Button>),
        (err) =>
          err instanceof StaticEvalError &&
          /Unsupported style attribute "line_height".*<Button>/.test(err.message),
      );
      assert.throws(
        () => validateAndLowerNode(<Button data-active={true} class="data-[active]:p-8">No</Button>),
        (err) =>
          err instanceof StaticEvalError &&
          /"data-\[active\]:" variant on <Button> cannot override prop "padding"/.test(err.message),
      );
    });
  });

  test("validates all extended native widgets (Tooltip, Markdown, Stack, Grid, MouseArea, QrCode, TextEditor, ComboBox, Table, PaneGrid, Opaque, Modal) without plugins", () => {
    interface RichState {
      md: unknown;
      qr: unknown;
      editor: unknown;
      combo: unknown;
      selected: string;
      imgHandle: unknown;
      open: boolean;
      text: string;
      pct: number;
    }
    const state = createStateProxy<RichState>();
    const onLink = createContractAction<[string]>("OnLink", { payload: true });
    const onClick = createContractAction<[]>("OnClick");
    const onRight = createContractAction<[]>("OnRight");
    const onAction = createContractAction<[unknown]>("OnAction", { payload: true });
    const onSelect = createContractAction<[string]>("OnSelect", { payload: true });
    const close = createContractAction<[]>("Close");
    const setText = createContractAction<[string]>("SetText", { payload: true });

    const ir = validateAndLowerNode(
      <Stack style={{ width: "100%", height: "100%" }}>
        <Column style={{ gap: 12 }}>
          <Tooltip content="Helpful hint" position="right" gap={6} delay={150}>
            <Text>Hover me</Text>
          </Tooltip>
          <Image
            handle={state.imgHandle}
            style={{ width: 120, height: 60, opacity: 0.9 }}
            contentFit="cover"
          />
          <Markdown items={state.md} onLinkClick={onLink} style={{ fontSize: 14 }} />
          <Stack style={{ width: 200, height: 100 }}>
            <Container style={{ width: "100%", height: "100%", backgroundColor: "#1e293b" }} />
            <Text>Badge</Text>
          </Stack>
          <Grid columns={3} style={{ gap: 8 }}>
            <Text>A</Text>
            <Text>B</Text>
            <Text>C</Text>
          </Grid>
          <MouseArea onClick={onClick} onRightClick={onRight} style={{ cursor: "pointer" }}>
            <Text>Interactive area</Text>
          </MouseArea>
          <QrCode data={state.qr} cellSize={4} />
          <TextEditor
            content={state.editor}
            onAction={onAction}
            placeholder="Write..."
            style={{ height: 100 }}
          />
          <ComboBox
            state={state.combo}
            value={state.selected}
            placeholder="Pick..."
            onSelect={onSelect}
          />
          <Input
            id="search"
            value={state.text}
            onChange={setText}
            style={{ borderRadius: 6, backgroundColor: "#ffffff", border: "1px solid #3b82f6" }}
          />
          <Progress
            value={state.pct}
            style={{ borderRadius: 9999, backgroundColor: "#e2e8f0", color: "#10b981" }}
          />
          <Table
            rows={[{ name: "Iced", ver: "0.14" }]}
            columns={[
              { header: "Name", render: (r) => <Text>{r.name}</Text>, width: "fill" },
              { header: "Ver", render: (r) => <Text>{r.ver}</Text>, alignX: "end" },
            ]}
            paddingX={8}
            paddingY={4}
            separator={1}
          />
          <PaneGrid
            axis="vertical"
            ratio={0.4}
            panes={[
              { title: "A", content: <Text>Left</Text> },
              { title: "B", content: <Text>Right</Text> },
            ]}
          />
          <Opaque>
            <Text>Overlay Content</Text>
          </Opaque>
        </Column>
        <Modal open={state.open} onClose={close}>
          <Text>Dialog</Text>
        </Modal>
      </Stack>,
    );

    assert.equal(ir.tag, "Stack");
    assert.equal(ir.children.length, 2);
    const col = ir.children[0];
    assert.equal(col?.kind, "node");
    if (col?.kind === "node") {
      const nodes = col.node.children.map((c) => {
        assert.equal(c.kind, "node");
        return c.node;
      });
      assert.deepEqual(
        nodes.map((n) => n.tag),
        [
          "Tooltip",
          "Image",
          "Markdown",
          "Stack",
          "Grid",
          "MouseArea",
          "QrCode",
          "TextEditor",
          "ComboBox",
          "Input",
          "Progress",
          "Table",
          "PaneGrid",
          "Opaque",
        ],
      );
      assert.deepEqual(nodes[0]!.props.content, { kind: "string", value: "Helpful hint" });
      assert.deepEqual(nodes[0]!.props.position, { kind: "string", value: "right" });
      assert.deepEqual(nodes[0]!.props.gap, { kind: "number", value: 6 });
      assert.deepEqual(nodes[0]!.props.delay, { kind: "number", value: 150 });
      assert.deepEqual(nodes[1]!.props.handle, { kind: "state", path: ["imgHandle"] });
      assert.deepEqual(nodes[1]!.props.width, { kind: "length", mode: "fixed", value: 120 });
      assert.deepEqual(nodes[1]!.props.height, { kind: "length", mode: "fixed", value: 60 });
      assert.deepEqual(nodes[1]!.props.content_fit, { kind: "string", value: "cover" });
      assert.deepEqual(nodes[1]!.props.opacity, { kind: "number", value: 0.9 });
      assert.deepEqual(nodes[2]!.props.items, { kind: "state", path: ["md"] });
      assert.deepEqual(nodes[2]!.props.size, { kind: "number", value: 14 });
      assert.deepEqual(nodes[2]!.props.on_link_click, {
        kind: "contract_action",
        variant: "OnLink",
        acceptsPayload: true,
      });
      assert.deepEqual(nodes[3]!.props.width, { kind: "length", mode: "fixed", value: 200 });
      assert.deepEqual(nodes[4]!.props.columns, { kind: "number", value: 3 });
      assert.deepEqual(nodes[4]!.props.spacing, { kind: "number", value: 8 });
      assert.deepEqual(nodes[5]!.props.cursor, { kind: "string", value: "pointer" });
      assert.deepEqual(nodes[5]!.props.on_press, { kind: "contract_action", variant: "OnClick" });
      assert.deepEqual(nodes[5]!.props.on_right_press, { kind: "contract_action", variant: "OnRight" });
      assert.deepEqual(nodes[6]!.props.data, { kind: "state", path: ["qr"] });
      assert.deepEqual(nodes[6]!.props.cell_size, { kind: "number", value: 4 });
      assert.deepEqual(nodes[7]!.props.content, { kind: "state", path: ["editor"] });
      assert.deepEqual(nodes[7]!.props.height, { kind: "length", mode: "fixed", value: 100 });
      assert.deepEqual(nodes[8]!.props.state, { kind: "state", path: ["combo"] });
      assert.deepEqual(nodes[8]!.props.value, { kind: "state", path: ["selected"] });
      assert.deepEqual(nodes[9]!.props.id, { kind: "string", value: "search" });
      assert.deepEqual(nodes[9]!.props.border_color, { kind: "color", r: 0x3b, g: 0x82, b: 0xf6 });
      assert.deepEqual(nodes[10]!.props.value, { kind: "state", path: ["pct"] });
      assert.deepEqual(nodes[10]!.props.radius, { kind: "number", value: 9999 });
      assert.deepEqual(nodes[10]!.props.color, { kind: "color", r: 0x10, g: 0xb9, b: 0x81 });
      assert.deepEqual(nodes[11]!.props.padding_x, { kind: "number", value: 8 });
      assert.deepEqual(nodes[11]!.props.separator, { kind: "number", value: 1 });
      assert.equal(nodes[11]!.props.table_spec?.kind, "table_spec");
      if (nodes[11]!.props.table_spec?.kind === "table_spec") {
        assert.equal(nodes[11]!.props.table_spec.columns.length, 2);
      }
      assert.deepEqual(nodes[12]!.props.axis, { kind: "string", value: "vertical" });
      assert.deepEqual(nodes[12]!.props.ratio, { kind: "number", value: 0.4 });
      assert.equal(nodes[12]!.props.pane_grid_spec?.kind, "pane_grid_spec");
      if (nodes[12]!.props.pane_grid_spec?.kind === "pane_grid_spec") {
        assert.equal(nodes[12]!.props.pane_grid_spec.panes.length, 2);
      }
      assert.equal(nodes[13]!.children.length, 1);
    }

    // Default `<Modal>` works cleanly WITHOUT a style plugin and wires backdrop, MouseArea, and card!
    const modal = ir.children[1];
    assert.equal(modal?.kind, "node");
    if (modal?.kind === "node") {
      assert.equal(modal.node.tag, "Show");
      assert.deepEqual(modal.node.props.when, { kind: "state", path: ["open"] });
      const outerOpaque = modal.node.children[0];
      assert.equal(outerOpaque?.kind, "node");
      if (outerOpaque?.kind === "node") {
        const mouseArea = outerOpaque.node.children[0];
        assert.equal(mouseArea?.kind, "node");
        if (mouseArea?.kind === "node") {
          assert.equal(mouseArea.node.tag, "MouseArea");
          assert.deepEqual(mouseArea.node.props.on_press, { kind: "contract_action", variant: "Close" });
          const backdrop = mouseArea.node.children[0];
          assert.equal(backdrop?.kind, "node");
          if (backdrop?.kind === "node") {
            assert.deepEqual(backdrop.node.props.bg, { kind: "color", r: 0, g: 0, b: 0, a: 0.6 });
            const innerOpaque = backdrop.node.children[0];
            assert.equal(innerOpaque?.kind, "node");
            if (innerOpaque?.kind === "node") {
              const card = innerOpaque.node.children[0];
              assert.equal(card?.kind, "node");
              if (card?.kind === "node") {
                assert.deepEqual(card.node.props.max_width, { kind: "number", value: 448 });
                assert.deepEqual(card.node.props.radius, { kind: "number", value: 12 });
                assert.deepEqual(card.node.props.bg, { kind: "color", r: 255, g: 255, b: 255 });
              }
            }
          }
        }
      }
    }
  });
  test("extractCallerDirFromStack resolves Windows, UNC, POSIX, and file:// frames", () => {
    const windowsStack = [
      "Error",
      "    at detectCallerDir (D:\\a\\draki\\draki\\packages\\core\\src\\caller_dir.ts:81:35)",
      "    at detectImageCallerDir (D:\\a\\draki\\draki\\packages\\core\\src\\images.ts:62:10)",
      "    at registerImageFromPath (D:\\a\\draki\\draki\\packages\\core\\src\\images.ts:74:5)",
      "    at Object.<anonymous> (D:\\a\\draki\\draki\\examples\\app-router-demo\\app\\widgets\\page.tsx:56:19)",
    ].join("\n");
    assert.equal(
      extractCallerDirFromStack(windowsStack, ["/packages/core/src/images.ts"]),
      "D:\\a\\draki\\draki\\examples\\app-router-demo\\app\\widgets",
    );

    const bareWindowsStack = [
      "Error",
      "    at localLottie (D:\\a\\draki\\draki\\packages\\core\\src\\lottie\\bake.ts:210:12)",
      "    at D:\\a\\draki\\draki\\examples\\markdown-editor\\app\\page.tsx:12:22",
    ].join("\n");
    assert.equal(
      extractCallerDirFromStack(bareWindowsStack, ["/packages/core/src/lottie/"]),
      "D:\\a\\draki\\draki\\examples\\markdown-editor\\app",
    );

    const parensWindowsStack = [
      "Error",
      "    at render (C:\\Program Files (x86)\\Draki App\\app\\page.tsx:14:9)",
    ].join("\n");
    assert.equal(
      extractCallerDirFromStack(parensWindowsStack),
      "C:\\Program Files (x86)\\Draki App\\app",
    );

    const uncStack = [
      "Error",
      "    at \\\\fileserver\\share\\draki\\app\\page.tsx:8:3",
    ].join("\n");
    assert.equal(
      extractCallerDirFromStack(uncStack),
      "\\\\fileserver\\share\\draki\\app",
    );

    const nativeFile = resolve(process.cwd(), "examples/markdown-editor/app/page.tsx");
    const fileUrlStack = [
      "Error",
      "    at ModuleJob.run (node:internal/modules/esm/module_job:262:25)",
      `    at async evalPage (${pathToFileURL(nativeFile).href}?t=12345:20:7)`,
    ].join("\n");
    assert.equal(extractCallerDirFromStack(fileUrlStack), dirname(nativeFile));
  });

  test("preserves fractional calc() denominators and percentage proportions on a unified 1000-unit scale", () => {
    assert.deepEqual(parseCssLength("calc(1 / 2 * 100%)"), { kind: "length", mode: "portion", value: 500 });
    assert.deepEqual(parseCssLength("calc(1 / 3 * 100%)"), { kind: "length", mode: "portion", value: 333 });
    assert.deepEqual(parseCssLength("calc(2 / 3 * 100%)"), { kind: "length", mode: "portion", value: 667 });
    assert.deepEqual(parseCssLength("calc(1 / 4 * 100%)"), { kind: "length", mode: "portion", value: 250 });
    assert.deepEqual(parseCssLength("calc(3 / 4 * 100%)"), { kind: "length", mode: "portion", value: 750 });
    assert.deepEqual(parseCssLength("calc(1 / 12 * 100%)"), { kind: "length", mode: "portion", value: 83 });
    assert.deepEqual(parseCssLength("calc(11 / 12 * 100%)"), { kind: "length", mode: "portion", value: 917 });
    // Direct percentages match fractional calc() on the same scale
    assert.deepEqual(parseCssLength("50%"), { kind: "length", mode: "portion", value: 500 });
    assert.deepEqual(parseCssLength("25%"), { kind: "length", mode: "portion", value: 250 });
    assert.deepEqual(parseCssLength("calc(3 / 3 * 100%)"), { kind: "length", mode: "fill" });
    assert.deepEqual(parseCssLength("99.995%"), { kind: "length", mode: "fill" });
    assert.deepEqual(parseCssLength("99.98%"), { kind: "length", mode: "portion", value: 1000 });
    assert.deepEqual(parseCssLength("0.01%"), { kind: "length", mode: "portion", value: 1 });
    assert.deepEqual(parseCssLength("10000%"), { kind: "length", mode: "portion", value: 65535 });
    assert.deepEqual(parseCssLength("0%"), { kind: "length", mode: "fixed", value: 0 });
    assert.deepEqual(parseCssLength("calc(0 / 4 * 100%)"), { kind: "length", mode: "fixed", value: 0 });
    // Invalid division by zero, negative percentages/fractions, and non-finite overflow rejected cleanly
    assert.equal(parseCssLength("calc(1 / 0 * 100%)"), null);
    assert.equal(parseCssLength("calc(-1 / 2 * 100%)"), null);
    assert.equal(parseCssLength("calc(1e309 * 100%)"), null);
    assert.equal(parseCssLength("-10%"), null);
    assert.throws(
      () => validateAndLowerNode(<Container style={{ width: "calc(1 / 0 * 100%)" }} />),
      (err) => err instanceof StaticEvalError && /Invalid CSS width/.test(err.message),
    );
  });

  test("serializes <Chart> and <Lottie> deterministically via renderIrToXml() without crashing", () => {
    const minimalLottie = {
      v: "5.7.4",
      fr: 30,
      ip: 0,
      op: 15,
      w: 64,
      h: 64,
      layers: [
        {
          ind: 1,
          ty: 1,
          sc: "#3b82f6",
          sw: 64,
          sh: 64,
          ks: {
            o: { a: 0, k: 100 },
            r: { a: 0, k: 0 },
            p: { a: 0, k: [0, 0, 0] },
            a: { a: 0, k: [0, 0, 0] },
            s: { a: 0, k: [100, 100, 100] },
          },
          ip: 0,
          op: 15,
        },
      ],
    };

    const lowerTree = () =>
      validateAndLowerNode(
        <Column>
          <Chart
            chartType="bar"
            labels={["Q1", "Q2"]}
            series={[
              { label: "Revenue", values: [12, 24], color: "#3b82f6" },
              { label: "Expense", values: [8, 10], color: "#ef4444" },
            ]}
          />
          <Lottie src={minimalLottie} loop={false} speed={1.5} />
        </Column>,
      );

    try {
      const xml1 = renderIrToXml(lowerTree());
      const xml2 = renderIrToXml(lowerTree());
      assert.equal(xml1, xml2);
      assert.match(xml1, /<Chart chart_spec="bar\(series=2\)" \/>/);
      assert.match(xml1, /<Lottie src="lottie\/lottie-[0-9a-f]{10}" loop="false" speed="1\.5" \/>/);
    } finally {
      clearRegisteredLotties();
    }
  });

  test("populates IrTableSpec.rows_state_source for data, ui, and untagged state rows", () => {
    const dataModel = createContractModelProxy<{ rows: Array<{ title: string }> }>({});
    const plainState = createStateProxy<{ rows: Array<{ title: string }> }>();

    const { dataIr, uiIr, plainIr } = runWithEvalContext({}, () => {
      const [uiRows] = useUiState(["alpha", "beta"], "uiRows");
      return {
        dataIr: validateAndLowerNode(
          <Table
            rows={dataModel.rows}
            columns={[{ header: "Title", render: (r) => <Text>{r.title}</Text> }]}
          />,
        ),
        uiIr: validateAndLowerNode(
          <Table
            rows={uiRows}
            columns={[{ header: "Item", render: (r) => <Text>{r}</Text> }]}
          />,
        ),
        plainIr: validateAndLowerNode(
          <Table
            rows={plainState.rows}
            columns={[{ header: "Title", render: (r) => <Text>{r.title}</Text> }]}
          />,
        ),
      };
    });

    assert.equal(dataIr.props.table_spec?.kind, "table_spec");
    if (dataIr.props.table_spec?.kind === "table_spec") {
      assert.deepEqual(dataIr.props.table_spec.rows_state, ["rows"]);
      assert.equal(dataIr.props.table_spec.rows_state_source, "data");
      assert.equal("static_row_count" in dataIr.props.table_spec, false);
      assert.deepEqual(dataIr.props.table_spec.columns[0]?.cell?.children, [
        { kind: "loop_item", var_name: "row", path: ["title"] },
      ]);
    }

    assert.equal(uiIr.props.table_spec?.kind, "table_spec");
    if (uiIr.props.table_spec?.kind === "table_spec") {
      assert.deepEqual(uiIr.props.table_spec.rows_state, ["ui_rows"]);
      assert.equal(uiIr.props.table_spec.rows_state_source, "ui");
      assert.equal("static_row_count" in uiIr.props.table_spec, false);
      assert.deepEqual(uiIr.props.table_spec.columns[0]?.cell?.children, [
        { kind: "loop_item", var_name: "row", path: [] },
      ]);
    }

    assert.equal(plainIr.props.table_spec?.kind, "table_spec");
    if (plainIr.props.table_spec?.kind === "table_spec") {
      assert.deepEqual(plainIr.props.table_spec.rows_state, ["rows"]);
      assert.equal("rows_state_source" in plainIr.props.table_spec, false);
      assert.equal("static_row_count" in plainIr.props.table_spec, false);
      assert.deepEqual(plainIr.props.table_spec.columns[0]?.cell?.children, [
        { kind: "loop_item", var_name: "row", path: ["title"] },
      ]);
    }

    // Invalid root state proxy, root contract model proxy, or non-array rows fails fast with StaticEvalError
    assert.throws(
      () =>
        validateAndLowerNode(
          <Table
            // @ts-expect-error testing invalid root proxy rows
            rows={plainState}
            columns={[{ header: "Title", render: () => <Text>x</Text> }]}
          />,
        ),
      (err) => err instanceof StaticEvalError && /Cannot pass root "state" proxy directly to <Table rows=\{...\}>/.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          <Table
            // @ts-expect-error testing invalid root contract model proxy rows
            rows={dataModel}
            columns={[{ header: "Title", render: () => <Text>x</Text> }]}
          />,
        ),
      (err) => err instanceof StaticEvalError && /Cannot pass root "state" proxy directly to <Table rows=\{...\}>/.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          <Table
            // @ts-expect-error testing invalid non-array rows
            rows={"not-an-array"}
            columns={[{ header: "Title", render: () => <Text>x</Text> }]}
          />,
        ),
      (err) => err instanceof StaticEvalError && /<Table rows=\{...\}> must be a static array or symbolic state array binding/.test(err.message),
    );
  });

  test("lowers truncate, shrink-0, shrink, flex-1, min-w-0, and min-h-0 from both class tokens and inline style={{ ... }}", () => {
    const classTree = withStylePlugin(mockStylePlugin, () =>
      validateAndLowerNode(
        <Column class="h-full min-h-0">
          <Row class="h-[56px] shrink-0 min-w-0 gap-2">
            <Container class="w-9 h-9 shrink-0" />
            <Column class="flex-1 min-w-0">
              <Text class="truncate">Spark item title</Text>
            </Column>
            <Container class="shrink flex-none" />
          </Row>
          <ScrollArea class="flex-1 min-h-0">
            <Text class="truncate">Scrollable item</Text>
          </ScrollArea>
        </Column>,
      ),
    );

    assert.deepEqual(classTree.props.height, { kind: "length", mode: "fill" });
    assert.deepEqual(classTree.props.min_height, { kind: "number", value: 0 });

    const headerRow = classTree.children[0];
    assert.equal(headerRow?.kind, "node");
    if (headerRow?.kind === "node") {
      assert.deepEqual(headerRow.node.props.height, { kind: "length", mode: "fixed", value: 56 });
      assert.deepEqual(headerRow.node.props.flex_shrink, { kind: "number", value: 0 });
      assert.deepEqual(headerRow.node.props.min_width, { kind: "number", value: 0 });

      const iconTile = headerRow.node.children[0];
      assert.equal(iconTile?.kind, "node");
      if (iconTile?.kind === "node") {
        assert.deepEqual(iconTile.node.props.width, { kind: "length", mode: "fixed", value: 36 });
        assert.deepEqual(iconTile.node.props.height, { kind: "length", mode: "fixed", value: 36 });
        assert.deepEqual(iconTile.node.props.flex_shrink, { kind: "number", value: 0 });
      }

      const textCol = headerRow.node.children[1];
      assert.equal(textCol?.kind, "node");
      if (textCol?.kind === "node") {
        assert.deepEqual(textCol.node.props.flex, { kind: "number", value: 1 });
        assert.deepEqual(textCol.node.props.min_width, { kind: "number", value: 0 });
        const title = textCol.node.children[0];
        assert.equal(title?.kind, "node");
        if (title?.kind === "node") {
          assert.deepEqual(title.node.props.truncate, { kind: "boolean", value: true });
          assert.deepEqual(title.node.props.wrapping, { kind: "string", value: "none" });
          assert.deepEqual(title.node.props.clip, { kind: "boolean", value: true });
        }
      }

      const flexNoneBox = headerRow.node.children[2];
      assert.equal(flexNoneBox?.kind, "node");
      if (flexNoneBox?.kind === "node") {
        assert.deepEqual(flexNoneBox.node.props.flex, { kind: "number", value: 0 });
        assert.deepEqual(flexNoneBox.node.props.flex_shrink, { kind: "number", value: 0 });
      }
    }

    const scrollArea = classTree.children[1];
    assert.equal(scrollArea?.kind, "node");
    if (scrollArea?.kind === "node") {
      assert.deepEqual(scrollArea.node.props.flex, { kind: "number", value: 1 });
      assert.deepEqual(scrollArea.node.props.min_height, { kind: "number", value: 0 });
    }

    const inlineTree = validateAndLowerNode(
      <Column style={{ minHeight: 0, flex: "1 1 0%" }}>
        <Row style={{ height: 56, flexShrink: 0, minWidth: 0 }}>
          <Container style={{ width: 36, height: 36, flexShrink: 0 }} />
          <Text
            style={{
              flex: 1,
              minWidth: 0,
              textOverflow: "ellipsis",
              whiteSpace: "nowrap",
            }}
          >
            Inline Spark title
          </Text>
          <Text style={{ flexShrink: 1, textOverflow: "clip" }}>Clipped text</Text>
        </Row>
        <ScrollArea style={{ flexGrow: 1, minHeight: "0px" }} />
      </Column>,
    );

    assert.deepEqual(inlineTree.props.min_height, { kind: "number", value: 0 });
    assert.deepEqual(inlineTree.props.flex, { kind: "number", value: 1 });
    const inlineRow = inlineTree.children[0];
    assert.equal(inlineRow?.kind, "node");
    if (inlineRow?.kind === "node") {
      assert.deepEqual(inlineRow.node.props.flex_shrink, { kind: "number", value: 0 });
      assert.deepEqual(inlineRow.node.props.min_width, { kind: "number", value: 0 });
      const inlineTitle = inlineRow.node.children[1];
      assert.equal(inlineTitle?.kind, "node");
      if (inlineTitle?.kind === "node") {
        assert.deepEqual(inlineTitle.node.props.flex, { kind: "number", value: 1 });
        assert.deepEqual(inlineTitle.node.props.min_width, { kind: "number", value: 0 });
        assert.deepEqual(inlineTitle.node.props.truncate, { kind: "boolean", value: true });
        assert.deepEqual(inlineTitle.node.props.wrapping, { kind: "string", value: "none" });
      }
      const clippedText = inlineRow.node.children[2];
      assert.equal(clippedText?.kind, "node");
      if (clippedText?.kind === "node") {
        assert.deepEqual(clippedText.node.props.flex_shrink, { kind: "number", value: 1 });
        assert.deepEqual(clippedText.node.props.truncate, { kind: "boolean", value: false });
      }
    }
    const inlineScroll = inlineTree.children[1];
    assert.equal(inlineScroll?.kind, "node");
    if (inlineScroll?.kind === "node") {
      assert.deepEqual(inlineScroll.node.props.flex, { kind: "number", value: 1 });
      assert.deepEqual(inlineScroll.node.props.min_height, { kind: "number", value: 0 });
    }
  });
});

describe("Rust contract parser & fluent generator", () => {
  async function parseFixture(rsSource: string) {
    const dir = await mkdtemp(join(tmpdir(), "draki-parser-test-"));
    const rsPath = join(dir, "page.rs");
    const genPath = join(dir, ".draki", "page.gen.ts");
    try {
      await writeFile(rsPath, rsSource, "utf8");
      return await parseRustContract(rsPath, genPath);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  }

  async function parseFixtureStrict(rsSource: string) {
    const spec = await parseFixture(rsSource);
    if (!spec) throw new Error("Expected parseRustContract to return a contract spec");
    return spec;
  }

  test("handles raw byte/C strings, char/byte-char escapes, raw idents, and lifetimes without mis-parsing", async () => {
    const spec = await parseFixtureStrict(`
use draki_contract::{draki_actions, draki_model};

const BYTES: &[u8] = b"hello \\" } // not comment";
const CSTR: &std::ffi::CStr = c"hello \\" /* } */";
const RAW0: &str = r"raw // } \\";
const RAW_BYTES: &[u8] = br##"embedded " and "# } /* not comment */"##;
const RAW_CSTR: &std::ffi::CStr = cr#"embedded " and } // not comment"#;
const ADJACENT_CHARS: ([char; 2], [char; 2], [char; 2], [char; 2]) = (
    ['\\n','"'],
    ['\\'','"'],
    ['\\u{1f600}','"'],
    ['😀','"'],
);
const ADJACENT_BYTES: ((u8, char), (u8, char), (u8, char)) = (
    (b'x','"'),
    (b'\\'','"'),
    (b'\\x7f','"'),
);

#[draki_model]
pub struct State {
    pub title: String,
    pub flags: Vec<bool>,
}

#[draki_actions]
impl State {
    pub fn borrowed<'a, 'b: 'a>(&'a self, input: &'b str) -> &'static str {
        let r#type = "not_raw }";
        let _ = stringify!(r#r"hello \\" } world");
        let _ = (r#type, input, '}', b'}', br#"a " }"#, cr#"a " }"#, ['\\'','"'], (b'\\'','"'));
        "ok"
    }

    pub fn static_ref<'a>(&self, _a: &'a str, _b: &'_ str) -> String {
        self.title.clone()
    }
}
`);
    assert.equal(spec.structName, "State");
    assert.deepEqual(
      spec.fields.map((f) => [f.name, f.rustType, f.tsType]),
      [
        ["title", "String", "string"],
        ["flags", "Vec<bool>", "readonly boolean[]"],
      ],
    );
    assert.equal(spec.methods.length, 2);
    assert.deepEqual(
      spec.methods.map((m) => ({
        name: m.name,
        kind: m.kind,
        params: m.params.map((p) => [p.name, p.rustType, p.tsType]),
        returnRustType: m.returnRustType,
        returnTsType: m.returnTsType,
      })),
      [
        {
          name: "borrowed",
          kind: "getter",
          params: [["input", "&'b str", "string"]],
          returnRustType: "&'static str",
          returnTsType: "string",
        },
        {
          name: "static_ref",
          kind: "getter",
          params: [
            ["_a", "&'a str", "string"],
            ["_b", "&'_ str", "string"],
          ],
          returnRustType: "String",
          returnTsType: "string",
        },
      ],
    );
  });

  test("parses nested generic parameters and complex where clauses with closures and const generics", async () => {
    const spec = await parseFixtureStrict(`
use draki_contract::{draki_actions, draki_model};

#[draki_model]
pub struct GenericState {
    pub name: String,
}

#[draki_actions]
impl<T> GenericState<T>
where
    T: Fn(),
{
    pub fn encode<U: Into<Vec<u8>>, const N: usize>(&self, seed: usize) -> Vec<String>
    where
        U: Clone + Fn(usize) -> bool,
        [u8; { 1 + 1 }]: Sized,
    {
        let _ = seed;
        vec![self.name.clone()]
    }

    pub fn update_with<F>(&mut self, idx: usize)
    where
        for<'a> F: Fn(&'a str) -> String,
    {
        let _ = idx;
    }

    pub fn const_ret(&self) -> Foo<{ 1 < 2 }>
    where
        [u8; { 2 > 1 }]: Sized,
    {
        unimplemented!()
    }
}
`);
    assert.equal(spec.structName, "GenericState");
    assert.deepEqual(
      spec.fields.map((f) => [f.name, f.rustType, f.tsType]),
      [["name", "String", "string"]],
    );
    assert.equal(spec.methods.length, 3);
    assert.deepEqual(
      spec.methods.map((m) => ({
        name: m.name,
        kind: m.kind,
        params: m.params.map((p) => [p.name, p.rustType, p.tsType]),
        returnRustType: m.returnRustType,
        returnTsType: m.returnTsType,
        isListReturn: m.isListReturn,
      })),
      [
        {
          name: "encode",
          kind: "getter",
          params: [["seed", "usize", "number"]],
          returnRustType: "Vec<String>",
          returnTsType: "readonly string[]",
          isListReturn: true,
        },
        {
          name: "update_with",
          kind: "action",
          params: [["idx", "usize", "number"]],
          returnRustType: undefined,
          returnTsType: undefined,
          isListReturn: undefined,
        },
        {
          name: "const_ret",
          kind: "getter",
          params: [],
          returnRustType: "Foo<{ 1 < 2 }>",
          returnTsType: "unknown",
          isListReturn: undefined,
        },
      ],
    );
  });

  test("preserves async-action chaining (a -> then=b -> then=c), supports zero-arg callbacks, and rejects cycles/invalid targets", async () => {
    const spec = await parseFixtureStrict(`
use std::future::Future;
use draki_contract::{draki_actions, draki_model};

#[draki_model]
pub struct State {
    pub status: String,
}

#[draki_actions]
impl State {
    #[draki(on_mount, then = "step_b")]
    pub fn step_a(&mut self) -> impl Future<Output = String> + Send + 'static {
        async { "token".to_string() }
    }

    #[draki(then = r#"step_c"#)]
    pub fn step_b(&mut self, token: String) -> impl Future<Output = usize> + Send + 'static {
        async move { token.len() }
    }

    pub fn step_c(&mut self, len: usize) {
        self.status = len.to_string();
    }

    #[draki(then = "on_pinged")]
    pub fn ping(&mut self) -> impl Future<Output = ()> + Send + 'static {
        async {}
    }

    pub fn on_pinged(&mut self) {}

    pub fn copy_clip(&mut self) -> iced::Task<()> {
        iced::Task::none()
    }
}
`);
    const a = spec.methods.find((m) => m.name === "step_a");
    const b = spec.methods.find((m) => m.name === "step_b");
    const c = spec.methods.find((m) => m.name === "step_c");
    const ping = spec.methods.find((m) => m.name === "ping");
    const onPinged = spec.methods.find((m) => m.name === "on_pinged");
    const copyClip = spec.methods.find((m) => m.name === "copy_clip");
    assert.equal(a?.kind, "async_action");
    assert.equal(a?.onMount, true);
    assert.equal(a?.thenMethod, "step_b");
    assert.equal(a?.thenPayloadRustType, "String");
    assert.equal(b?.kind, "async_action");
    assert.equal(b?.thenMethod, "step_c");
    assert.equal(b?.thenPayloadRustType, "usize");
    assert.equal(c?.kind, "callback");
    assert.equal(ping?.kind, "async_action");
    assert.equal(ping?.thenMethod, "on_pinged");
    assert.equal(ping?.thenPayloadRustType, undefined);
    assert.equal(onPinged?.kind, "callback");
    assert.equal(copyClip?.kind, "action");
    assert.equal(copyClip?.returnsTask, true);

    const genTs = generateContractTs(spec);
    assert.match(genTs, /stepA: createContractAction<\[\]>\("StepA"\)/);
    assert.match(genTs, /stepB: createContractAction<\[token: StrInput\]>\("StepB", \{ payload: true \}\)/);
    assert.match(genTs, /ping: createContractAction<\[\]>\("Ping"\)/);
    assert.doesNotMatch(genTs, /stepC:/);
    assert.doesNotMatch(genTs, /onPinged:/);

    // Self-referencing then = "fetch" is rejected
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(then = "fetch")]
    pub fn fetch(&mut self) -> impl std::future::Future<Output = ()> { async {} }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /cannot reference itself/.test(err.message),
    );

    // Cyclic 2-node then chain a -> b -> a is rejected
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(then = "b")]
    pub fn a(&mut self) -> impl std::future::Future<Output = ()> { async {} }
    #[draki(then = "a")]
    pub fn b(&mut self) -> impl std::future::Future<Output = ()> { async {} }
}
`),
      (err: unknown) =>
        err instanceof StaticEvalError && /Cyclic #\[draki\(then = \.\.\.\)\] chain.*a -> b -> a/.test(err.message),
    );

    // Cyclic 3-node chain with stem entry -> b -> c -> b is rejected
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(then = "b")]
    pub fn entry(&mut self) -> impl std::future::Future<Output = ()> { async {} }
    #[draki(then = "c")]
    pub fn b(&mut self) -> impl std::future::Future<Output = ()> { async {} }
    #[draki(then = "b")]
    pub fn c(&mut self) -> impl std::future::Future<Output = ()> { async {} }
}
`),
      (err: unknown) =>
        err instanceof StaticEvalError && /Cyclic #\[draki\(then = \.\.\.\)\] chain.*b -> c -> b/.test(err.message),
    );

    // Missing then target is rejected
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(then = "missing")]
    pub fn load(&mut self) -> impl std::future::Future<Output = i32> { async { 1 } }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /"missing".*not found/.test(err.message),
    );

    // Negative control: then targeting a &self getter is rejected
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(then = "read_x")]
    pub fn load(&mut self) -> impl std::future::Future<Output = i32> { async { 1 } }
    pub fn read_x(&self) -> i32 { self.x }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /takes &self/.test(err.message),
    );

    // Negative control: then targeting a method with >1 payload param is rejected
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(then = "on_two")]
    pub fn load(&mut self) -> impl std::future::Future<Output = i32> { async { 1 } }
    pub fn on_two(&mut self, a: i32, b: String) { let _ = (a, b); }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /accepts 2 parameters/.test(err.message),
    );

    // Negative control: then placed on a &self getter is rejected
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(then = "done")]
    pub fn read_x(&self) -> i32 { self.x }
    pub fn done(&mut self) {}
}
`),
      (err: unknown) => err instanceof StaticEvalError && /takes &self/.test(err.message),
    );
  });

  test("rejects async fn, invalid #[draki(...)] attrs, mismatched markers, pub(self), and supports extern fn", async () => {
    // Plain .rs file without #[draki_model] returns null
    assert.equal(await parseFixture(`pub struct Plain { pub x: i32 }`), null);

    // #[draki_model] without pub struct (private or pub(self)) fails fast
    await assert.rejects(
      () => parseFixture(`#[draki_model]\nstruct PrivateState { pub x: i32 }`),
      (err: unknown) => err instanceof StaticEvalError && /no paired `pub struct`/.test(err.message),
    );
    await assert.rejects(
      () => parseFixture(`#[draki_model]\npub(self) struct SelfOnlyState { pub x: i32 }`),
      (err: unknown) => err instanceof StaticEvalError && /no paired `pub struct`/.test(err.message),
    );

    // Unconditional marker validation for #[draki_enum] and #[draki_actions]
    await assert.rejects(
      () => parseFixture(`#[draki_enum]\nenum Filter { A }\n#[draki_model]\npub struct State { pub x: i32 }`),
      (err: unknown) => err instanceof StaticEvalError && /no paired `pub enum`/.test(err.message),
    );
    await assert.rejects(
      () => parseFixture(`#[draki_enum]\npub(self) enum Filter { A }\n#[draki_model]\npub struct State { pub x: i32 }`),
      (err: unknown) => err instanceof StaticEvalError && /no paired `pub enum`/.test(err.message),
    );
    await assert.rejects(
      () => parseFixture(`#[draki_enum(bad)]\nenum Filter { A }`),
      (err: unknown) => err instanceof StaticEvalError && /#\[draki_enum\].*does not accept attribute arguments/.test(err.message),
    );
    await assert.rejects(
      () => parseFixture(`#[draki_actions(bad)]\nfn f() {}`),
      (err: unknown) => err instanceof StaticEvalError && /#\[draki_actions\].*does not accept attribute arguments/.test(err.message),
    );
    await assert.rejects(
      () => parseFixture(`#[draki_actions]\nfn f() {}\n#[draki_model]\npub struct State { pub x: i32 }`),
      (err: unknown) => err instanceof StaticEvalError && /no paired `impl` block/.test(err.message),
    );

    // async fn rejected on both &mut self and &self
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(then = "done")]
    pub async fn fetch(&mut self) -> i32 { 42 }
    pub fn done(&mut self, v: i32) { self.x = v; }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /async fn/.test(err.message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    pub async fn compute(&self) -> i32 { self.x }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /async fn/.test(err.message),
    );

    // Exact diagnostic checks on malformed #[draki(...)] on #[draki_model] fields
    const badModelCases: Array<[string, RegExp]> = [
      ["#[draki(unknown)]", /Invalid #\[draki\(\.\.\.\)\] attribute `unknown` on #\[draki_model\]/],
      ["#[draki(togle)]", /Invalid #\[draki\(\.\.\.\)\] attribute `togle` on #\[draki_model\]/],
      ["#[draki()]", /Expected at least one argument inside #\[draki\(\.\.\.\)\] on #\[draki_model\]/],
      ["#[draki]", /Invalid #\[draki\] attribute on #\[draki_model\] in .*: expected parenthesized arguments/],
      ["#[draki(set, set)]", /Duplicate `set` in #\[draki\(\.\.\.\)\] attribute on #\[draki_model\]/],
      ["#[draki(toggle, toggle)]", /Duplicate `toggle` in #\[draki\(\.\.\.\)\] attribute on #\[draki_model\]/],
      ["#[draki(set = true)]", /Invalid #\[draki\(\.\.\.\)\] attribute `set = true` on #\[draki_model\]/],
      ["#[draki(on_mount)]", /Invalid #\[draki\(\.\.\.\)\] attribute `on_mount` on #\[draki_model\]/],
    ];
    for (const [badAttr, pattern] of badModelCases) {
      await assert.rejects(
        () =>
          parseFixture(`
#[draki_model]
pub struct State {
    ${badAttr}
    pub flag: bool,
}
`),
        (err: unknown) => err instanceof StaticEvalError && pattern.test(err.message),
        `expected ${badAttr} on #[draki_model] field to match ${pattern}`,
      );
    }

    // Exact diagnostic checks on malformed #[draki(...)] on #[draki_actions] methods
    const badActionCases: Array<[string, RegExp]> = [
      ["#[draki(unknown)]", /Invalid #\[draki\(\.\.\.\)\] attribute `unknown` on #\[draki_actions\]/],
      ["#[draki(then = 123)]", /Invalid #\[draki\(then = 123\)\].*expected a string literal identifier/],
      ['#[draki(then = "123bad")]', /`123bad` is not a valid Rust identifier/],
      ['#[draki(then = "")]', /`` is not a valid Rust identifier/],
      ['#[draki(then = "_")]', /`_` is not a valid Rust identifier/],
      ["#[draki(then = on_done)]", /Invalid #\[draki\(then = on_done\)\].*expected a string literal identifier/],
      ['#[draki(then == "on_done")]', /Invalid #\[draki\(\.\.\.\)\] attribute `then == "on_done"` on #\[draki_actions\]/],
      ["#[draki(on_mount, on_mount)]", /Duplicate `on_mount` in #\[draki\(\.\.\.\)\] attribute on #\[draki_actions\]/],
      ['#[draki(then = "on_done", then = "on_done")]', /Duplicate `then` in #\[draki\(\.\.\.\)\] attribute on #\[draki_actions\]/],
      ["#[draki(toggle)]", /Invalid #\[draki\(\.\.\.\)\] attribute `toggle` on #\[draki_actions\]/],
      ["#[draki()]", /Expected at least one argument inside #\[draki\(\.\.\.\)\] on #\[draki_actions\]/],
      ["#[draki]", /Invalid #\[draki\] attribute on #\[draki_actions\] in .*: expected parenthesized arguments/],
    ];
    for (const [badAttr, pattern] of badActionCases) {
      await assert.rejects(
        () =>
          parseFixture(`
#[draki_model]
pub struct State { pub flag: bool }
#[draki_actions]
impl State {
    ${badAttr}
    pub fn run(&mut self) {}
    pub fn on_done(&mut self) {}
}
`),
        (err: unknown) => err instanceof StaticEvalError && pattern.test(err.message),
        `expected ${badAttr} on #[draki_actions] method to match ${pattern}`,
      );
    }

    // #[draki(...)] helper attribute on #[draki_enum] variant is rejected
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_enum]
pub enum Mode {
    #[draki(set)]
    A,
}
#[draki_model]
pub struct State { pub mode: Mode }
`),
      (err: unknown) => err instanceof StaticEvalError && /helper attributes are not supported on #\[draki_enum\]/.test(err.message),
    );

    // Semantic field/method guards: private & pub(self), toggle non-bool, on_mount on &self / with params
    await assert.rejects(
      () => parseFixture(`#[draki_model]\npub struct State { #[draki(set)] secret: String }`),
      (err: unknown) => err instanceof StaticEvalError && /must be pub/.test(err.message),
    );
    await assert.rejects(
      () => parseFixture(`#[draki_model]\npub struct State { #[draki(set)] pub(self) secret: String }`),
      (err: unknown) => err instanceof StaticEvalError && /must be pub/.test(err.message),
    );
    await assert.rejects(
      () => parseFixture(`#[draki_model]\npub struct State { #[draki(toggle)] pub count: i32 }`),
      (err: unknown) => err instanceof StaticEvalError && /expected "bool"/.test(err.message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(on_mount)]
    pub(self) fn hidden(&mut self) {}
}
`),
      (err: unknown) => err instanceof StaticEvalError && /must be pub/.test(err.message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(on_mount)]
    pub fn read_x(&self) -> i32 { self.x }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /takes &self/.test(err.message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(on_mount)]
    pub fn load(&mut self, id: String) { let _ = id; }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /no parameters beyond &mut self/.test(err.message),
    );

    // Positive control: pub extern "C" fn in #[draki_actions] and pub(self) non-annotated items ignored
    const externSpec = await parseFixtureStrict(`
#[draki_model]
pub struct State {
    pub title: String,
    pub(self) internal: i32,
}
impl State {
    pub(self) fn new() -> Self { unimplemented!() }
}
#[draki_actions]
impl State {
    pub(self) fn internal_helper(&mut self) {}
    pub extern "C" fn abi_getter(&self) -> i32 { self.internal }
    pub unsafe extern "C" fn abi_action(&mut self, v: i32) { self.internal = v; }
}
`);
    assert.equal(externSpec.hasNewConstructor, undefined);
    assert.deepEqual(
      externSpec.fields.map((f) => f.name),
      ["title"],
    );
    assert.deepEqual(
      externSpec.methods.map((m) => [m.name, m.kind]),
      [
        ["abi_getter", "getter"],
        ["abi_action", "action"],
      ],
    );
  });

  test("rejects tuple/unit #[draki_model] structs without brace stealing and handles unit/bitflag vs non-unit #[draki_enum] variants", async () => {
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct BadTuple(pub String);

pub struct Innocent {
    pub value: String,
}
`),
      (err: unknown) => err instanceof StaticEvalError && /BadTuple/.test(err.message) && /tuple/.test(err.message),
    );

    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct BadUnit;

impl BadUnit {
    pub fn noop(&self) {}
}
`),
      (err: unknown) => err instanceof StaticEvalError && /BadUnit/.test(err.message) && /unit/.test(err.message),
    );

    // Tuple variant in #[draki_enum]
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_enum]
pub enum Status {
    Idle,
    Failed(String),
}
#[draki_model]
pub struct State { pub status: Status }
`),
      (err: unknown) => err instanceof StaticEvalError && /Status/.test(err.message) && /Failed/.test(err.message) && /tuple/.test(err.message),
    );

    // Struct variant in #[draki_enum]
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_enum]
pub enum Status {
    Idle,
    Custom { code: i32 },
}
#[draki_model]
pub struct State { pub status: Status }
`),
      (err: unknown) => err instanceof StaticEvalError && /Status/.test(err.message) && /Custom/.test(err.message) && /struct/.test(err.message),
    );

    // Positive control: bitflag `<<` and turbofish `::<u8, u16>` discriminants preserve all variants!
    const discSpec = await parseFixtureStrict(`
#[draki_enum]
#[repr(u8)]
pub enum Perm {
    Read = 1 << 0,
    Write = 1 << 1,
    Admin = 1 << 2,
    Custom = helper::<u8, u16>() as u8,
}
#[draki_model]
pub struct State { pub perm: Perm }
`);
    assert.deepEqual(
      discSpec.enums[0]?.variants,
      [
        { name: "Read", value: "read" },
        { name: "Write", value: "write" },
        { name: "Admin", value: "admin" },
        { name: "Custom", value: "custom" },
      ],
    );
  });

  test("scopes hasNewConstructor to inherent impl of structName, skips module-scope #[cfg(test)], and scans use only at top-level", async () => {
    // Negative controls: top-level #[cfg(test)] use/impl, item-level #[cfg(test)] fn new/method, helper struct new(), trait impl new(), self-receiver new(&mut self), and inner use statements
    const negSpec = await parseFixtureStrict(`
use crate::domain::Record as DomainRecord;

#[cfg(test)]
use mock_test::LocalOnly;

#[draki_model]
pub struct State {
    pub title: String,
    pub record: DomainRecord,
    pub local_only: LocalOnly,
}

pub struct Helper;
impl Helper {
    pub fn new() -> Self { Self }
}

pub trait Factory {
    fn new() -> Self;
}
impl Factory for State {
    pub fn new() -> Self { unimplemented!() }
}

#[cfg(test)]
impl State {
    pub fn new() -> Self { unimplemented!() }
}

impl State {
    #[cfg(test)]
    pub fn new() -> Self { unimplemented!() }
    fn new() -> Self { unimplemented!() }
    pub fn new(&mut self) {
        use fake::LocalOnly;
        let _ = "pub fn new()";
    }
}

#[draki_actions]
impl State {
    #[cfg(test)]
    pub fn test_only(&mut self) {}
}

fn helper_fn() {
    use evil_inner::String;
    let _ = ();
}

#[cfg(test)]
mod tests {
    use mock_test::String;
    impl super::State {
        pub fn new() -> Self { unimplemented!() }
    }
}
`);
    assert.equal(negSpec.hasNewConstructor, undefined);
    assert.deepEqual(negSpec.methods, []);
    // Top-level `use` expanded `DomainRecord`, while `#[cfg(test)]` & function-body `use` did NOT shadow `String` or expand `LocalOnly`!
    assert.equal(negSpec.fields.find((f) => f.name === "title")?.rustType, "String");
    assert.equal(negSpec.fields.find((f) => f.name === "title")?.tsType, "string");
    assert.equal(negSpec.fields.find((f) => f.name === "record")?.rustType, "crate::domain::Record");
    assert.equal(negSpec.fields.find((f) => f.name === "local_only")?.rustType, "LocalOnly");

    // Positive controls: inherent `impl State { pub fn new(...) }` (zero-arg, route-param, and extern "C" constructor)
    const zeroArgSpec = await parseFixtureStrict(`
#[draki_model]
pub struct State { pub title: String }
impl State {
    pub fn new() -> Self { Self { title: String::new() } }
}
`);
    assert.equal(zeroArgSpec.hasNewConstructor, true);

    const paramArgSpec = await parseFixtureStrict(`
#[draki_model]
pub struct State { pub section: String }
impl State {
    pub fn new(section: String) -> Self { Self { section } }
}
`);
    assert.equal(paramArgSpec.hasNewConstructor, true);

    const externNewSpec = await parseFixtureStrict(`
#[draki_model]
pub struct State { pub section: String }
impl State {
    pub extern "C" fn new(section: String) -> Self { Self { section } }
}
`);
    assert.equal(externNewSpec.hasNewConstructor, true);
  });

  test("generates fluent ListExpr<boolean>/ListInput<boolean> and validates multi-param enum actions", async () => {
    const spec = await parseFixtureStrict(`
#[draki_enum]
pub enum ViewMode {
    Editor,
    Split,
}

#[draki_model]
pub struct State {
    #[draki(set)]
    pub flags: Vec<bool>,
    pub mode: ViewMode,
}

#[draki_actions]
impl State {
    pub fn active_flags(&self) -> Vec<bool> { self.flags.clone() }
    pub fn select_mode(&mut self, idx: usize, mode: ViewMode) { let _ = (idx, mode); }
    pub fn swap_modes(&mut self, a: ViewMode, b: ViewMode) { let _ = (a, b); }
}
`);
    const genTs = generateContractTs(spec);
    assert.match(genTs, /readonly flags: ListExpr<boolean>;/);
    assert.match(genTs, /active_flags\(\): ListExpr<boolean>;/);
    assert.match(genTs, /flags: "list_bool",/);
    assert.match(genTs, /active_flags: \{ kind: "list_bool", isList: true \},/);
    assert.match(
      genTs,
      /setFlags: createContractAction<\[value: ListInput<boolean>\]>\("SetFlags", \{ payload: true \}\),/,
    );
    assert.match(
      genTs,
      /selectMode: createContractAction<\[idx: NumInput, mode: StrInput<ViewMode>\]>\("SelectMode", \{ enumType: "ViewMode" \}\),/,
    );
    assert.match(
      genTs,
      /swapModes: createContractAction<\[a: StrInput<ViewMode>, b: StrInput<ViewMode>\]>\("SwapModes", \{ enumType: "ViewMode" \}\),/,
    );

    // Runtime proxy supports `list_bool` fluent BoolExpr item operations on both fields and getters
    const proxy = createContractModelProxy<{
      readonly flags: ListExpr<boolean>;
      active_flags(): ListExpr<boolean>;
    }>({
      fields: { flags: "list_bool" },
      getters: { active_flags: { kind: "list_bool", isList: true } },
    });
    const negated = toIrExpr(proxy.flags.filter((b) => b.not()));
    if (negated.kind !== "op_call") throw new Error(`Expected op_call, got ${negated.kind}`);
    assert.equal(negated.op, "filter");
    assert.equal(negated.is_list, true);
    assert.deepEqual(negated.args[0], { kind: "state", path: ["flags"], source: "data" });
    const filterLambda = negated.args[1];
    if (filterLambda?.kind !== "op_lambda") throw new Error("Expected filter op_lambda");
    assert.equal(filterLambda.params.length, 1);
    assert.deepEqual(filterLambda.body, {
      kind: "op_call",
      op: "not",
      args: [{ kind: "op_var", name: filterLambda.params[0]! }],
    });

    const getterAny = toIrExpr(proxy.active_flags().any((b) => b.not()));
    if (getterAny.kind !== "op_call") throw new Error(`Expected op_call, got ${getterAny.kind}`);
    assert.equal(getterAny.op, "any");
    assert.deepEqual(getterAny.args[0], {
      kind: "method_call",
      method: "active_flags",
      args: [],
      is_list: true,
    });
    const anyLambda = getterAny.args[1];
    if (anyLambda?.kind !== "op_lambda") throw new Error("Expected any op_lambda");
    assert.equal(anyLambda.params.length, 1);
    assert.deepEqual(anyLambda.body, {
      kind: "op_call",
      op: "not",
      args: [{ kind: "op_var", name: anyLambda.params[0]! }],
    });

    // Negative control: multi-param action mixing enum + String fails fast
    const mixedStringSpec = await parseFixtureStrict(`
#[draki_enum]
pub enum ViewMode { Editor, Split }
#[draki_model]
pub struct State { pub mode: ViewMode }
#[draki_actions]
impl State {
    pub fn rename_in_mode(&mut self, name: String, mode: ViewMode) { let _ = (name, mode); }
}
`);
    assert.throws(
      () => generateContractTs(mixedStringSpec),
      (err: unknown) => err instanceof StaticEvalError && /rename_in_mode/.test(err.message) && /enumType/.test(err.message),
    );

    // Negative control: multi-param action mixing enum + opaque struct (`unknown`) fails fast
    const mixedOpaqueSpec = await parseFixtureStrict(`
#[draki_enum]
pub enum ViewMode { Editor, Split }
#[draki_model]
pub struct State { pub mode: ViewMode }
#[draki_actions]
impl State {
    pub fn apply_opaque(&mut self, payload: CustomOpaque, mode: ViewMode) { let _ = (payload, mode); }
}
`);
    assert.throws(
      () => generateContractTs(mixedOpaqueSpec),
      (err: unknown) => err instanceof StaticEvalError && /apply_opaque/.test(err.message) && /enumType/.test(err.message),
    );

    // Negative control: multi-param action mixing two distinct enums fails fast
    const twoEnumsSpec = await parseFixtureStrict(`
#[draki_enum]
pub enum ViewMode { Editor, Split }
#[draki_enum]
pub enum Level { Low, High }
#[draki_model]
pub struct State { pub mode: ViewMode }
#[draki_actions]
impl State {
    pub fn configure(&mut self, mode: ViewMode, level: Level) { let _ = (mode, level); }
}
`);
    assert.throws(
      () => generateContractTs(twoEnumsSpec),
      (err: unknown) => err instanceof StaticEvalError && /configure/.test(err.message) && /ViewMode.*Level/.test(err.message),
    );
  });

  test("rejects generic models/enums, bad params, trait impls, and preserves acronym variants and refs", async () => {
    await assert.rejects(
      () => parseFixture(`#[draki_model]\npub struct GenericState<T> { pub name: String }`),
      (err: unknown) => err instanceof StaticEvalError && /generic/i.test(err.message),
    );
    await assert.rejects(
      () => parseFixture(`#[draki_enum]\npub enum Format<'a> { A }\n#[draki_model]\npub struct State { pub x: i32 }`),
      (err: unknown) => err instanceof StaticEvalError && /generic/i.test(err.message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl Trait for State {
    pub fn update(&mut self) {}
}
`),
      (err: unknown) => err instanceof StaticEvalError && /trait impl/.test(err.message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl Other {
    pub fn update(&mut self) {}
}
`),
      (err: unknown) => err instanceof StaticEvalError && /does not match/.test(err.message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    pub fn bad(&mut self, (a, b): (i32, i32)) { let _ = (a, b); }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /unsupported parameter/.test(err.message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    pub fn ping(&mut self) {}
    pub fn ping(&mut self) {}
}
`),
      (err: unknown) => err instanceof StaticEvalError && /Duplicate method/.test(err.message),
    );

    const spec = await parseFixtureStrict(`
#[cfg(test)]
#[draki_model]
pub struct Ignored { pub hidden: i32 }

type Name = String;
type Names = Vec<Name>;
type Nested = Vec<Vec<String>>;

#[draki_enum]
pub enum Format { JSON, HTTP, AI, UI, HTMLParser, Editor }

#[draki_model]
pub struct State {
    #[draki(set)]
    #[draki(toggle)]
    pub ready: bool,
    pub title: &Vec<String>,
    pub names: Names,
    pub nested: Nested,
    pub label: Name,
    pub note: &&str,
    pub maybe: Option<i32>,
    pub boxed: Box<String>,
    pub shared: std::sync::Arc<String>,
    pub alloc_names: alloc::vec::Vec<String>,
    pub std_label: ::std::string::String,
    #[cfg(test)]
    pub secret: i32,
    #[cfg(all(test, feature = "extra"))]
    pub extra: i32,
    pub(in self::submod) hidden: i32,
    pub visible: i32,
}

#[draki_actions]
impl State {
    pub fn read(&self, r#type: &str) -> &Vec<String> {
        let _ = r#type;
        &self.title
    }
}
`);
    assert.deepEqual(
      spec.enums[0]?.variants.map((variant) => [variant.name, variant.value]),
      [
        ["JSON", "JSON"],
        ["HTTP", "HTTP"],
        ["AI", "AI"],
        ["UI", "UI"],
        ["HTMLParser", "HTMLParser"],
        ["Editor", "editor"],
      ],
    );
    const byName = new Map(spec.fields.map((field) => [field.name, field]));
    assert.equal(byName.has("secret"), false);
    assert.equal(byName.has("extra"), false);
    assert.equal(byName.has("hidden"), false);
    assert.equal(byName.get("title")?.tsType, "readonly string[]");
    assert.equal(byName.get("names")?.tsType, "readonly string[]");
    assert.equal(byName.get("nested")?.tsType, "readonly (readonly string[])[]");
    assert.equal(byName.get("label")?.tsType, "string");
    assert.equal(byName.get("note")?.tsType, "string");
    assert.equal(byName.get("maybe")?.tsType, "number");
    assert.equal(byName.get("boxed")?.tsType, "string");
    assert.equal(byName.get("shared")?.tsType, "string");
    assert.equal(byName.get("alloc_names")?.tsType, "readonly string[]");
    assert.equal(byName.get("std_label")?.tsType, "string");
    assert.equal(byName.get("visible")?.tsType, "number");
    assert.equal(spec.methods[0]?.params[0]?.name, "type");
    assert.equal(spec.methods[0]?.isListReturn, true);

    const collision = await parseFixtureStrict(`
#[draki_model]
pub struct State {
    #[draki(set)]
    pub foo: i32,
}
#[draki_actions]
impl State {
    pub fn set_foo(&mut self, value: i32) { self.foo = value; }
}
`);
    assert.throws(
      () => generateContractTs(collision),
      (err: unknown) => err instanceof StaticEvalError && /collides/.test(err.message),
    );
    const modelEnum = await parseFixtureStrict(`
#[draki_enum]
pub enum Model { A }
#[draki_model]
pub struct State { pub mode: Model }
`);
    assert.throws(
      () => generateContractTs(modelEnum),
      (err: unknown) => err instanceof StaticEvalError && /collides with the generated Model interface/.test(err.message),
    );
  });

  test("parses on_plugin_event for async and String actions and rejects invalid specs", async () => {
    const spec = await parseFixtureStrict(`
use std::future::Future;
use draki_contract::{draki_actions, draki_model};

#[draki_model]
pub struct State { pub locale: String }

#[draki_actions]
impl State {
    #[draki(on_plugin_event = "spark-host:refresh-summon", then = "on_refreshed")]
    pub fn refresh_summon(&mut self) -> impl Future<Output = ()> + Send + 'static {
        async {}
    }

    pub fn on_refreshed(&mut self) {}

    #[draki(on_plugin_event = "spark-host:locale-changed")]
    pub fn apply_locale(&mut self, payload: String) {
        self.locale = payload;
    }
}
`);
    const refresh = spec.methods.find((method) => method.name === "refresh_summon");
    const locale = spec.methods.find((method) => method.name === "apply_locale");
    assert.equal(refresh?.kind, "async_action");
    assert.equal(refresh?.thenMethod, "on_refreshed");
    assert.deepEqual(refresh?.onPluginEvent, { plugin: "spark-host", kind: "refresh-summon" });
    assert.equal(locale?.kind, "action");
    assert.deepEqual(locale?.onPluginEvent, { plugin: "spark-host", kind: "locale-changed" });
    assert.equal(spec.methods.find((method) => method.name === "on_refreshed")?.onPluginEvent, undefined);

    const badAttrs: Array<[string, RegExp]> = [
      ['#[draki(on_plugin_event = "spark-host")]', /containing `:`/],
      ['#[draki(on_plugin_event = ":refresh")]', /plugin name must be non-empty/],
      ['#[draki(on_plugin_event = "spark-host:")]', /event kind must be non-empty/],
      ['#[draki(on_plugin_event = "a:b", on_plugin_event = "c:d")]', /Duplicate `on_plugin_event`/],
    ];
    for (const [attr, pattern] of badAttrs) {
      await assert.rejects(
        () =>
          parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    ${attr}
    pub fn run(&mut self) {}
}
`),
        (err: unknown) => err instanceof StaticEvalError && pattern.test((err as Error).message),
        `expected ${attr} to match ${pattern}`,
      );
    }

    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(on_plugin_event = "spark-host:refresh")]
    pub fn read(&self) -> i32 { self.x }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /takes &self/.test((err as Error).message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(on_plugin_event = "spark-host:refresh")]
    pub fn run(&mut self, n: i32) { let _ = n; }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /one `String` parameter/.test((err as Error).message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State { pub x: i32 }
#[draki_actions]
impl State {
    #[draki(on_plugin_event = "spark-host:refresh")]
    pub fn run(&mut self, a: String, b: String) { let _ = (a, b); }
}
`),
      (err: unknown) => err instanceof StaticEvalError && /one `String` parameter/.test((err as Error).message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_model]
pub struct State {
    #[draki(on_plugin_event = "spark-host:refresh")]
    pub x: i32,
}
`),
      (err: unknown) => err instanceof StaticEvalError && /on #\[draki_model\]/.test((err as Error).message),
    );
    await assert.rejects(
      () =>
        parseFixture(`
#[draki_enum]
pub enum Mode {
    #[draki(on_plugin_event = "spark-host:refresh")]
    A,
}
#[draki_model]
pub struct State { pub mode: Mode }
`),
      (err: unknown) => err instanceof StaticEvalError && /not supported on #\[draki_enum\]/.test((err as Error).message),
    );
  });
});

describe("Image disk paths and ScrollArea padding", () => {
  test("lowers filePath, loop_item handle, and ScrollArea padding/spacing", () => {
    const ir = runWithEvalContext({}, () => {
      const [iconPath] = useUiState("/tmp/icon.png", "iconPath");
      const [paths] = useUiState(["/tmp/a.png"], "paths");
      return validateAndLowerNode(
        <Column>
          <Image filePath="/tmp/icon.png" />
          <Image filePath={iconPath} />
          <For each={paths}>
            {(path) => (
              <Row>
                <Image filePath={path} />
                <Image handle={path} />
              </Row>
            )}
          </For>
          <ScrollArea id="results" padding={10} spacing={4}>
            <Text>Hi</Text>
          </ScrollArea>
        </Column>,
      );
    });

    assert.equal(ir.tag, "Column");
    const nodes = ir.children.map((child) => {
      assert.equal(child.kind, "node");
      return child.node;
    });
    assert.deepEqual(
      nodes.map((node) => node.tag),
      ["Image", "Image", "For", "ScrollArea"],
    );
    assert.deepEqual(nodes[0]!.props.file_path, { kind: "string", value: "/tmp/icon.png" });
    assert.deepEqual(nodes[1]!.props.file_path, { kind: "state", path: ["icon_path"], source: "ui" });
    const row = nodes[2]!.children[0];
    assert.equal(row?.kind, "node");
    if (row?.kind === "node") {
      const images = row.node.children.map((child) => {
        assert.equal(child.kind, "node");
        return child.node;
      });
      assert.deepEqual(images[0]!.props.file_path, {
        kind: "loop_item",
        var_name: "item",
        path: [],
      });
      assert.deepEqual(images[1]!.props.handle, {
        kind: "loop_item",
        var_name: "item",
        path: [],
      });
    }
    assert.deepEqual(nodes[3]!.props.padding, {
      kind: "padding",
      top: 10,
      right: 10,
      bottom: 10,
      left: 10,
    });
    assert.deepEqual(nodes[3]!.props.spacing, { kind: "number", value: 4 });
    assert.deepEqual(nodes[3]!.props.id, { kind: "string", value: "results" });
  });
});

describe("Native CSD window control & drag region lowering", () => {
  test("lowers windowControlArea, windowDrag, and data-window-drag on Container, Row, and Column and rejects invalid targets/values", () => {
    const ir = validateAndLowerNode(
      <Column windowControlArea="drag">
        <Row windowDrag>
          <Container data-window-drag>
            <Text>Titlebar</Text>
          </Container>
          <Container windowControlArea="min" />
          <Container windowControlArea="max" />
          <Container windowControlArea="close" />
        </Row>
        <Row windowDrag={false} data-window-drag="false">
          <Container data-window-drag={false} />
        </Row>
      </Column>,
    );

    assert.equal(ir.tag, "Column");
    assert.deepEqual(ir.props.window_control_area, { kind: "string", value: "drag" });
    assert.equal("window_drag" in ir.props, false);

    const dragRow = ir.children[0];
    assert.equal(dragRow?.kind, "node");
    if (dragRow?.kind === "node") {
      assert.deepEqual(dragRow.node.props.window_control_area, { kind: "string", value: "drag" });
      assert.equal("window_drag" in dragRow.node.props, false);

      const children = dragRow.node.children.map((c) => {
        assert.equal(c.kind, "node");
        return c.node;
      });
      assert.deepEqual(children[0]!.props.window_control_area, { kind: "string", value: "drag" });
      // Preserves `data-window-drag` in `attrs` for Web targets while canonicalizing IR prop.
      assert.deepEqual(children[0]!.attrs?.["data-window-drag"], { kind: "boolean", value: true });
      assert.deepEqual(children[1]!.props.window_control_area, { kind: "string", value: "min" });
      assert.deepEqual(children[2]!.props.window_control_area, { kind: "string", value: "max" });
      assert.deepEqual(children[3]!.props.window_control_area, { kind: "string", value: "close" });
    }

    const nonDragRow = ir.children[1];
    assert.equal(nonDragRow?.kind, "node");
    if (nonDragRow?.kind === "node") {
      assert.equal(nonDragRow.node.props.window_control_area, undefined);
      const inner = nonDragRow.node.children[0];
      assert.equal(inner?.kind, "node");
      if (inner?.kind === "node") {
        assert.equal(inner.node.props.window_control_area, undefined);
      }
    }

    // Rejects invalid area names, non-boolean windowDrag, conflicting props, and non-layout primitives
    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error testing invalid windowControlArea value
          <Row windowControlArea="resize" />,
        ),
      (err) => err instanceof StaticEvalError && /Expected windowControlArea/.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error testing non-boolean windowDrag
          <Container windowDrag="yes" />,
        ),
      (err) => err instanceof StaticEvalError && /Expected boolean literal/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<Row windowControlArea="close" windowDrag />),
      (err) =>
        err instanceof StaticEvalError &&
        /Conflicting windowControlArea and windowDrag/.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error windowControlArea is only supported on Container, Row, and Column
          <Text windowControlArea="drag">No</Text>,
        ),
      (err) =>
        err instanceof StaticEvalError &&
        /Unsupported prop "windowControlArea" on <Text>/.test(err.message),
    );
  });
});

describe("Typography in data-[...] variants, container font_family, Input onFocus/onBlur, and ScrollArea scrollToIndex/disabled", () => {
  test("lowers typography props inside data-[...]: variants on Text and Button while still rejecting layout props", () => {
    const ir = withStylePlugin(mockStylePlugin, () =>
      runWithEvalContext({}, () => {
        const [active] = useUiState(false, "active");
        return validateAndLowerNode(
          <Column class="font-mono">
            <Container style={{ fontFamily: "Inter" }}>
              <Row style={{ fontFamily: "Geist" }}>
                <Text
                  data-active={active}
                  class="text-xs font-normal data-[active]:font-semibold data-[active]:italic data-[active]:underline data-[active]:line-through data-[active]:text-sm dark:data-[active]:font-bold"
                >
                  Item
                </Text>
                <Button
                  data-active={active}
                  class="font-medium data-[active]:font-bold data-[active]:italic data-[active]:underline data-[active]:line-through data-[active]:text-base"
                >
                  Select
                </Button>
              </Row>
            </Container>
          </Column>,
        );
      }),
    );

    assert.deepEqual(ir.props.font_family, { kind: "string", value: "__monospace__" });
    const container = ir.children[0];
    assert.equal(container?.kind, "node");
    if (container?.kind === "node") {
      assert.deepEqual(container.node.props.font_family, { kind: "string", value: "Inter" });
      const row = container.node.children[0];
      assert.equal(row?.kind, "node");
      if (row?.kind === "node") {
        assert.deepEqual(row.node.props.font_family, { kind: "string", value: "Geist" });
        const text = row.node.children[0];
        const btn = row.node.children[1];
        assert.equal(text?.kind, "node");
        assert.equal(btn?.kind, "node");
        if (text?.kind === "node") {
          const rule = text.node.data_styles?.[0];
          assert.ok(rule);
          assert.equal(rule.attr, "active");
          assert.deepEqual(rule.props?.weight, { kind: "string", value: "semibold" });
          assert.deepEqual(rule.props?.font_style, { kind: "string", value: "italic" });
          assert.deepEqual(rule.props?.underline, { kind: "boolean", value: true });
          assert.deepEqual(rule.props?.strikethrough, { kind: "boolean", value: true });
          assert.deepEqual(rule.props?.size, { kind: "number", value: 14 });
          assert.deepEqual(rule.dark_props?.weight, { kind: "string", value: "bold" });
          assert.equal(rule.props?.line_height, undefined);
        }
        if (btn?.kind === "node") {
          const rule = btn.node.data_styles?.[0];
          assert.ok(rule);
          assert.deepEqual(rule.props?.weight, { kind: "string", value: "bold" });
          assert.deepEqual(rule.props?.font_style, { kind: "string", value: "italic" });
          assert.deepEqual(rule.props?.underline, { kind: "boolean", value: true });
          assert.deepEqual(rule.props?.strikethrough, { kind: "boolean", value: true });
          assert.deepEqual(rule.props?.size, { kind: "number", value: 16 });
        }
      }
    }

    // Explicit layout or non-allowed typography props in data-[...]: are still rejected
    assert.throws(
      () =>
        withStylePlugin(mockStylePlugin, () =>
          runWithEvalContext({}, () => {
            const [active] = useUiState(false, "active2");
            return validateAndLowerNode(
              <Text data-active={active} class="data-[active]:leading-8">
                Bad
              </Text>,
            );
          }),
        ),
      (err) => err instanceof StaticEvalError && /cannot override prop "line_height"/.test(err.message),
    );
    assert.throws(
      () =>
        withStylePlugin(mockStylePlugin, () =>
          runWithEvalContext({}, () => {
            const [active] = useUiState(false, "active3");
            return validateAndLowerNode(
              <Container data-active={active} class="data-[active]:font-semibold" />,
            );
          }),
        ),
      (err) => err instanceof StaticEvalError && /Unsupported style attribute "weight"/.test(err.message),
    );
  });

  test("lowers Input onFocus/onBlur and ScrollArea scrollToIndex/disabled", () => {
    const ir = runWithEvalContext({}, () => {
      const [query, setQuery] = useUiState("", "query");
      const [focused, setFocused] = useUiState(false, "focused");
      const [selectedIdx] = useUiState(2, "selectedIdx");
      const [locked] = useUiState(false, "locked");
      return validateAndLowerNode(
        <Column>
          <Input
            id="search"
            value={query}
            onChange={setQuery}
            onFocus={setFocused(true)}
            onBlur={setFocused(false)}
          />
          <ScrollArea id="results" scrollToIndex={selectedIdx} disabled={locked}>
            <Text>Row 0</Text>
          </ScrollArea>
          <ScrollArea scrollToIndex={4} disabled>
            <Text>Static</Text>
          </ScrollArea>
        </Column>,
      );
    });

    const input = ir.children[0];
    const dynScroll = ir.children[1];
    const staticScroll = ir.children[2];
    assert.equal(input?.kind, "node");
    assert.equal(dynScroll?.kind, "node");
    assert.equal(staticScroll?.kind, "node");
    if (input?.kind === "node") {
      assert.equal(input.node.props.on_focus?.kind, "local_action");
      assert.equal(input.node.props.on_blur?.kind, "local_action");
    }
    if (dynScroll?.kind === "node") {
      assert.deepEqual(dynScroll.node.props.scroll_to_index, {
        kind: "state",
        path: ["selected_idx"],
        source: "ui",
      });
      assert.deepEqual(dynScroll.node.props.disabled, {
        kind: "state",
        path: ["locked"],
        source: "ui",
      });
    }
    if (staticScroll?.kind === "node") {
      assert.deepEqual(staticScroll.node.props.scroll_to_index, { kind: "number", value: 4 });
      assert.deepEqual(staticScroll.node.props.disabled, { kind: "boolean", value: true });
    }
  });
});

