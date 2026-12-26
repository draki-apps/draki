import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  ComboBox,
  Container,
  Grid,
  Image,
  Input,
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
  createStateProxy,
  renderIrToXml,
  setActiveStylePlugin,
  validateAndLowerNode,
  withStylePlugin,
  type StylePlugin,
} from "../src/index.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";

interface ProfileState {
  username: string;
  isEditing: boolean;
  isBusy: boolean;
}

describe("@draki/core built-in CSS Attribute Transform & standard primitives", () => {
  test("lowers standard inline style={{ ... }} without any style plugin installed", () => {
    setActiveStylePlugin(null);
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

    const xml = renderIrToXml(ir);
    assert.match(xml, /padding="24"/);
    assert.match(xml, /width="fill"/);
    assert.match(xml, /bg="#171717"/);
    assert.match(xml, /size="20" weight="bold" color="#2b7fff" bind="self\.username"/);
    assert.match(xml, /when="self\.is_editing"/);
    assert.match(xml, /on_press="ContractAction\(Save\)"/);
  });

  test("evaluates CSS Color 4 (rgb, hsl, oklch, color-mix), calc(), rem, per-corner radii, shadows, and linear-gradients", () => {
    setActiveStylePlugin(null);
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

    assert.deepEqual(ir.props.width, { kind: "length", mode: "portion", value: 1 });
    assert.deepEqual(ir.props.max_width, { kind: "number", value: 512 });
    assert.deepEqual(ir.props.max_height, { kind: "number", value: 420 });
    assert.deepEqual(ir.props.radius, {
      kind: "radius",
      top_left: 12,
      top_right: 12,
      bottom_right: 0,
      bottom_left: 0,
    });
    assert.deepEqual(ir.props.bg, { kind: "color", r: 0x0e, g: 0xa5, b: 0xe9, a: 0.2 });
    assert.deepEqual(ir.props.border_color, { kind: "color", r: 0xfb, g: 0x71, b: 0x85, a: 0.5 });
    assert.equal(ir.props.gradient?.kind, "gradient");
    if (ir.props.gradient?.kind === "gradient") {
      assert.equal(ir.props.gradient.angle_deg, 90);
      assert.equal(ir.props.gradient.stops.length, 3);
      assert.equal(ir.props.gradient.stops[1]?.offset, 0.5);
    }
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
      }
    }
  });

  test("rejects class/className without a style plugin, removed flat style props, closures, and invalid values", () => {
    setActiveStylePlugin(null);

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
          <Container bg="#171717" padding={16} />,
        ),
      (err) => err instanceof StaticEvalError && /Style prop/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error explicit hover object prop is forbidden
          <Button hover={{ bg: "#111111" }}>No hover prop</Button>,
        ),
      (err) => err instanceof StaticEvalError && /Style prop "hover"/.test(err.message),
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
      StaticEvalError,
    );
  });

  test("integrates cleanly with any pluggable StylePlugin (dark:, states, var() inheritance, style override, and strict guards)", () => {
    const save = createContractAction<[]>("Save");

    const ir = withStylePlugin(mockStylePlugin, () =>
      validateAndLowerNode(
        <Container
          class="p-4 bg-white dark:bg-neutral-900"
          style={{ padding: "10px 20px", borderRadius: 12 }}
        >
          <Button
            onClick={save}
            class="bg-blue-600 hover:bg-blue-500 active:bg-blue-700 disabled:bg-neutral-800 dark:bg-neutral-800 dark:hover:bg-blue-500"
          >
            Save
          </Button>
        </Container>,
      ),
    );

    assert.deepEqual(ir.props.padding, { kind: "padding", top: 10, right: 20, bottom: 10, left: 20 });
    assert.deepEqual(ir.props.radius, { kind: "number", value: 12 });
    assert.deepEqual(ir.dark?.props?.bg, { kind: "color", r: 0x17, g: 0x17, b: 0x17 });

    const btn = ir.children[0];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.deepEqual(btn.node.states?.hovered?.bg, { kind: "color", r: 0x3b, g: 0x82, b: 0xf6 });
      assert.deepEqual(btn.node.states?.pressed?.bg, { kind: "color", r: 0x1d, g: 0x4e, b: 0xd8 });
      assert.deepEqual(btn.node.states?.disabled?.bg, { kind: "color", r: 0x26, g: 0x26, b: 0x26 });
      assert.deepEqual(btn.node.dark?.states?.hovered?.bg, { kind: "color", r: 0x3b, g: 0x82, b: 0xf6 });
    }

    // Re-evaluating inherited var() when dark: overrides a custom property
    const varPlugin: StylePlugin = {
      name: "var-test-plugin",
      resolveTokens(tokens) {
        return {
          themeVars: new Map([["--surface", "#ffffff"]]),
          rules: tokens.map((t) =>
            t === "surface"
              ? {
                  token: t,
                  selector: {},
                  declarations: [{ property: "background-color", value: "var(--surface)" }],
                }
              : {
                  token: t,
                  selector: { dark: true },
                  declarations: [{ property: "--surface", value: "#111111" }],
                },
          ),
          unknownTokens: [],
        };
      },
    };
    const varIr = withStylePlugin(varPlugin, () =>
      validateAndLowerNode(<Container class="surface dark:surface-override" />),
    );
    assert.deepEqual(varIr.props.bg, { kind: "color", r: 0xff, g: 0xff, b: 0xff });
    assert.deepEqual(varIr.dark?.props?.bg, { kind: "color", r: 0x11, g: 0x11, b: 0x11 });

    // Strict guards still apply to StylePlugin outputs
    withStylePlugin(mockStylePlugin, () => {
      assert.throws(
        () => validateAndLowerNode(<Container class="p-4 unknown-magic" />),
        (err) => err instanceof StaticEvalError && /unknown-magic/.test(err.message),
      );
      assert.throws(
        () => validateAndLowerNode(<Container class="p-4 dark:p-8" />),
        StaticEvalError,
      );
      assert.throws(
        () => validateAndLowerNode(<Container class="hover:bg-neutral-800" />),
        StaticEvalError,
      );
      assert.throws(
        () => validateAndLowerNode(<Button class="hover:p-8">No</Button>),
        StaticEvalError,
      );
    });
  });

  test("validates all extended native widgets (Tooltip, Markdown, Stack, Grid, MouseArea, QrCode, TextEditor, ComboBox, Table, PaneGrid, Opaque, Modal) without plugins", () => {
    setActiveStylePlugin(null);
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
        <Modal
          open={state.open}
          onClose={close}
          backdropClass=""
          cardClass=""
          backdropStyle={{ width: "100%", height: "100%", backgroundColor: "rgba(0,0,0,0.6)" }}
          cardStyle={{ width: "100%", maxWidth: 448, padding: 24, borderRadius: 12, backgroundColor: "#ffffff" }}
        >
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
      assert.deepEqual(nodes[0]!.props.position, { kind: "string", value: "right" });
      assert.deepEqual(nodes[1]!.props.opacity, { kind: "number", value: 0.9 });
      assert.deepEqual(nodes[5]!.props.cursor, { kind: "string", value: "pointer" });
      assert.deepEqual(nodes[10]!.props.radius, { kind: "number", value: 9999 });
      assert.equal(nodes[11]!.props.table_spec?.kind, "table_spec");
      assert.equal(nodes[12]!.props.pane_grid_spec?.kind, "pane_grid_spec");
    }

    const modal = ir.children[1];
    assert.equal(modal?.kind, "node");
    if (modal?.kind === "node") {
      assert.equal(modal.node.tag, "Show");
    }
  });
});
