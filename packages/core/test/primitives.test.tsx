import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { afterEach, beforeEach, describe, test } from "node:test";
import { extractCallerDirFromStack } from "../src/caller_dir.ts";
import {
  Button,
  Chart,
  Column,
  ComboBox,
  Container,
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
  Show,
  Stack,
  StaticEvalError,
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
          assert.deepEqual(innerBox.node.props.width, { kind: "length", mode: "fill" });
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
      () => validateAndLowerNode(<Container style={{ opacity: 1.5 }} />),
      (err) => err instanceof StaticEvalError && /Invalid CSS opacity/.test(err.message),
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
});
