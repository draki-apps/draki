import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { cva, type VariantProps } from "class-variance-authority";
import { twMerge } from "tailwind-merge";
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
  validateAndLowerNode,
  type DrakiChild,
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
  isBusy: boolean;
}

type ProfileMsg = "Save" | "ToggleEdit";

describe("@draki/core standard primitives", () => {
  test("flattens cva + twMerge and desugars Tailwind into canonical IR props (Section 5.2)", () => {
    const state = createStateProxy<ProfileState>();
    const save = createContractAction<[]>("Save");

    function ProfilePage() {
      return (
        <Panel tone="neutral" className="p-6 w-full">
          <Text class="text-xl font-bold">{state.username}</Text>
          <Show when={state.isEditing}>
            <Button onClick={save}>保存修改</Button>
          </Show>
        </Panel>
      );
    }

    const raw = ProfilePage();
    const ir = validateAndLowerNode(raw);

    assert.equal(ir.tag, "Container");
    assert.equal("class" in ir.props, false);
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
    assert.deepEqual(ir.props.bg, { kind: "color", r: 0x17, g: 0x17, b: 0x17 });

    const xml = renderIrToXml(ir);
    assert.match(xml, /padding="24"/);
    assert.match(xml, /width="fill"/);
    assert.match(xml, /bg="#171717"/);
    assert.match(xml, /size="20" weight="bold" bind="self\.username"/);
    assert.match(xml, /when="self\.is_editing"/);
    assert.match(xml, /on_press="ContractAction\(Save\)"/);
  });

  test("explicit canonical props work directly and override Tailwind class sugar", () => {
    const state = createStateProxy<ProfileState>();
    const save = createContractAction<[]>("Save");

    const raw = (
      <Container
        class="p-4 bg-neutral-900 rounded-sm"
        padding={[10, 20]}
        width="fill"
        radius={12}
        clip
      >
        <Column spacing={8}>
          <Text size={18} weight="semibold" color="#34d399">
            Hello
          </Text>
          <Button onClick={save} disabled={state.isBusy} padding={12}>
            Save
          </Button>
        </Column>
      </Container>
    );

    const ir = validateAndLowerNode(raw);
    assert.deepEqual(ir.props.padding, {
      kind: "padding",
      top: 10,
      right: 20,
      bottom: 10,
      left: 20,
    });
    assert.deepEqual(ir.props.radius, { kind: "number", value: 12 });
    assert.deepEqual(ir.props.clip, { kind: "boolean", value: true });
  });

  test("desugars hover:, active:, disabled: pseudo-classes and explicit hover override", () => {
    const save = createContractAction<[]>("Save");
    const raw = (
      <Button
        onClick={save}
        class="bg-blue-600 hover:bg-blue-500 hover:border-blue-300 active:bg-blue-700 disabled:bg-neutral-700 disabled:text-neutral-400"
        hover={{ bg: "#60a5fa" }}
      >
        Save
      </Button>
    );

    const ir = validateAndLowerNode(raw);
    assert.deepEqual(ir.states?.hovered?.bg, {
      kind: "color",
      r: 0x60,
      g: 0xa5,
      b: 0xfa,
    });
    assert.deepEqual(ir.states?.pressed?.bg, {
      kind: "color",
      r: 0x1d,
      g: 0x4e,
      b: 0xd8,
    });
    assert.deepEqual(ir.states?.disabled?.bg, {
      kind: "color",
      r: 0x40,
      g: 0x40,
      b: 0x40,
    });
  });

  test("rejects closures, class instances, unknown Tailwind classes, and invalid pseudo-classes", () => {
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
          <Container class="p-4 unknown-magic">
            <Text>Oops</Text>
          </Container>,
        ),
      (err) => err instanceof StaticEvalError && /unknown-magic/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <Container class="hover:bg-neutral-800">
            <Text>Nope</Text>
          </Container>,
        ),
      StaticEvalError,
    );

    assert.throws(
      () => validateAndLowerNode(<Button class="hover:p-8">Nope</Button>),
      StaticEvalError,
    );
  });

  test("desugars dark:, dark:hover:, dark:active:, dark:disabled: variants and rejects layout props in dark:", () => {
    const save = createContractAction<[]>("Save");
    const raw = (
      <Container class="bg-white border-neutral-200 dark:bg-neutral-900 dark:border-neutral-800">
        <Text class="text-neutral-900 dark:text-white">Adaptive</Text>
        <Button
          onClick={save}
          class="bg-neutral-100 hover:bg-neutral-200 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:active:bg-neutral-950 dark:disabled:bg-neutral-900"
        >
          Save
        </Button>
      </Container>
    );

    const ir = validateAndLowerNode(raw);
    assert.deepEqual(ir.dark?.props?.bg, { kind: "color", r: 0x17, g: 0x17, b: 0x17 });
    assert.deepEqual(ir.dark?.props?.border_color, {
      kind: "color",
      r: 0x26,
      g: 0x26,
      b: 0x26,
    });

    const btn = ir.children[1];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.deepEqual(btn.node.dark?.props?.bg, {
        kind: "color",
        r: 0x26,
        g: 0x26,
        b: 0x26,
      });
      assert.deepEqual(btn.node.dark?.states?.hovered?.bg, {
        kind: "color",
        r: 0x40,
        g: 0x40,
        b: 0x40,
      });
      assert.deepEqual(btn.node.dark?.states?.pressed?.bg, {
        kind: "color",
        r: 0x0a,
        g: 0x0a,
        b: 0x0a,
      });
      assert.deepEqual(btn.node.dark?.states?.disabled?.bg, {
        kind: "color",
        r: 0x17,
        g: 0x17,
        b: 0x17,
      });
    }

    const xml = renderIrToXml(ir);
    assert.match(xml, /dark:bg="#171717"/);
    assert.match(xml, /dark:hover:bg="#404040"/);

    // Non-visual layout props in dark: fail fast!
    assert.throws(
      () =>
        validateAndLowerNode(
          <Container class="p-4 dark:p-8">
            <Text>Bad</Text>
          </Container>,
        ),
      StaticEvalError,
    );

    // animate-spin on non-Svg primitive fails fast with a helpful error!
    assert.throws(
      () =>
        validateAndLowerNode(
          <Container class="animate-spin">
            <Text>No</Text>
          </Container>,
        ),
      StaticEvalError,
    );
  });

  test("desugars Tailwind shadow presets, shadow colors, hover:shadow-*, and dark:shadow-*", () => {
    const raw = (
      <Container class="bg-white shadow-md shadow-blue-500 dark:shadow-xl">
        <Button class="bg-blue-600 shadow-sm hover:shadow-lg active:shadow-none">
          Elevated
        </Button>
      </Container>
    );

    const ir = validateAndLowerNode(raw);
    assert.deepEqual(ir.props.shadow, {
      kind: "shadow",
      r: 0x3b,
      g: 0x82,
      b: 0xf6,
      a: 0.18,
      offset_x: 0,
      offset_y: 4,
      blur_radius: 8,
    });
    assert.deepEqual(ir.dark?.props?.shadow, {
      kind: "shadow",
      r: 0,
      g: 0,
      b: 0,
      a: 0.3,
      offset_x: 0,
      offset_y: 12,
      blur_radius: 24,
    });

    const btn = ir.children[0];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.equal(btn.node.states?.hovered?.shadow?.kind, "shadow");
      if (btn.node.states?.hovered?.shadow?.kind === "shadow") {
        assert.equal(btn.node.states.hovered.shadow.blur_radius, 16);
      }
      if (btn.node.states?.pressed?.shadow?.kind === "shadow") {
        assert.equal(btn.node.states.pressed.shadow.a, 0);
      }
    }
  });

  test("desugars linear gradient utilities (bg-gradient-to-*, from-*, via-*, to-*) and dark: gradients", () => {
    const raw = (
      <Container class="bg-gradient-to-r from-blue-600 via-indigo-600 to-purple-600 dark:from-indigo-900 dark:to-slate-900">
        <Button class="bg-gradient-to-br from-emerald-500 to-cyan-500 hover:from-emerald-400 hover:to-cyan-400">
          Gradient
        </Button>
      </Container>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.props.gradient?.kind, "gradient");
    if (ir.props.gradient?.kind === "gradient") {
      assert.equal(ir.props.gradient.angle_deg, 90);
      assert.equal(ir.props.gradient.stops.length, 3);
      assert.equal(ir.props.gradient.stops[1]?.offset, 0.5);
    }
    assert.equal(ir.dark?.props?.gradient?.kind, "gradient");
    if (ir.dark?.props?.gradient?.kind === "gradient") {
      assert.equal(ir.dark.props.gradient.angle_deg, 90);
      assert.equal(ir.dark.props.gradient.stops.length, 2);
    }
    const xml = renderIrToXml(ir);
    assert.match(xml, /gradient="linear\(90deg,/);
    assert.match(xml, /dark:gradient="linear\(90deg,/);
  });

  test("validates all extended native widgets (Tooltip, Markdown, Stack, Grid, MouseArea, QrCode, TextEditor, ComboBox)", () => {
    interface RichState {
      md: unknown;
      qr: unknown;
      editor: unknown;
      combo: unknown;
      selected: string;
      imgHandle: unknown;
    }
    const state = createStateProxy<RichState>();
    const onLink = createContractAction<[string]>("OnLink", { payload: true });
    const onClick = createContractAction<[]>("OnClick");
    const onRight = createContractAction<[]>("OnRight");
    const onAction = createContractAction<[unknown]>("OnAction", { payload: true });
    const onSelect = createContractAction<[string]>("OnSelect", { payload: true });

    const raw = (
      <Column class="gap-3">
        <Tooltip content="Helpful hint" position="right" gap={6} delay={150}>
          <Text>Hover me</Text>
        </Tooltip>
        <Image handle={state.imgHandle} width={120} height={60} contentFit="cover" opacity={0.9} />
        <Markdown items={state.md} onLinkClick={onLink} size={14} />
        <Stack width={200} height={100}>
          <Container class="w-full h-full bg-slate-800" />
          <Text>Badge</Text>
        </Stack>
        <Grid columns={3} spacing={8}>
          <Text>A</Text>
          <Text>B</Text>
          <Text>C</Text>
        </Grid>
        <MouseArea onClick={onClick} onRightClick={onRight} cursor="pointer">
          <Text>Interactive area</Text>
        </MouseArea>
        <QrCode data={state.qr} cellSize={4} />
        <TextEditor content={state.editor} onAction={onAction} placeholder="Write..." height={100} />
        <ComboBox state={state.combo} value={state.selected} placeholder="Pick..." onSelect={onSelect} />
      </Column>
    );

    const ir = validateAndLowerNode(raw);
    const nodes = ir.children.map((c) => {
      assert.equal(c.kind, "node");
      return c.node;
    });
    assert.deepEqual(
      nodes.map((n) => n.tag),
      ["Tooltip", "Image", "Markdown", "Stack", "Grid", "MouseArea", "QrCode", "TextEditor", "ComboBox"],
    );
    assert.deepEqual(nodes[0]!.props.position, { kind: "string", value: "right" });
    assert.deepEqual(nodes[0]!.props.delay, { kind: "number", value: 150 });
    assert.deepEqual(nodes[1]!.props.content_fit, { kind: "string", value: "cover" });
    assert.deepEqual(nodes[1]!.props.opacity, { kind: "number", value: 0.9 });
    assert.deepEqual(nodes[2]!.props.on_link_click, {
      kind: "contract_action",
      variant: "OnLink",
      acceptsPayload: true,
    });
    assert.deepEqual(nodes[4]!.props.columns, { kind: "number", value: 3 });
    assert.deepEqual(nodes[5]!.props.on_press, { kind: "contract_action", variant: "OnClick" });
    assert.deepEqual(nodes[5]!.props.on_right_press, { kind: "contract_action", variant: "OnRight" });
    assert.deepEqual(nodes[5]!.props.cursor, { kind: "string", value: "pointer" });
    assert.deepEqual(nodes[6]!.props.cell_size, { kind: "number", value: 4 });
    assert.deepEqual(nodes[7]!.props.on_action, {
      kind: "contract_action",
      variant: "OnAction",
      acceptsPayload: true,
    });
    assert.deepEqual(nodes[8]!.props.on_select, {
      kind: "contract_action",
      variant: "OnSelect",
      acceptsPayload: true,
    });
  });

  test("desugars alpha colors, full palette, per-corner radius, portions, max-w/h, flex-wrap, line-height, wrapping, and cursor", () => {
    const raw = (
      <Container class="w-1/2 max-w-lg max-h-[420px] rounded-t-xl bg-sky-500/20 border border-rose-400/50">
        <Row class="flex-wrap gap-2 overflow-hidden">
          <Text class="leading-relaxed whitespace-nowrap text-white/80 content-center">
            Rich Iced 0.14 Typography
          </Text>
          <MouseArea class="cursor-pointer">
            <Container class="flex-1 bg-transparent rounded-bl-md" />
          </MouseArea>
        </Row>
      </Container>
    );

    const ir = validateAndLowerNode(raw);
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

  test("validates Table, PaneGrid, Opaque, Modal, and styled form controls", () => {
    const state = createStateProxy<{ open: boolean; text: string; pct: number }>();
    const close = createContractAction<[]>("Close");
    const setText = createContractAction<[string]>("SetText", { payload: true });
    const raw = (
      <Stack class="w-full h-full">
        <Column class="gap-3">
          <Input
            id="search"
            value={state.text}
            onChange={setText}
            class="rounded-md bg-white dark:bg-neutral-900 border border-blue-500/40"
          />
          <Progress
            value={state.pct}
            class="rounded-full bg-slate-200 dark:bg-slate-800 text-emerald-500"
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
      </Stack>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.tag, "Stack");
    assert.equal(ir.children.length, 2);

    const col = ir.children[0];
    assert.equal(col?.kind, "node");
    if (col?.kind === "node") {
      const [input, progress, table, paneGrid, opaque] = col.node.children.map((c) => {
        assert.equal(c.kind, "node");
        return c.node;
      });
      assert.deepEqual(input!.props.id, { kind: "string", value: "search" });
      assert.deepEqual(input!.props.on_change, {
        kind: "contract_action",
        variant: "SetText",
        acceptsPayload: true,
      });
      assert.deepEqual(input!.dark?.props?.bg, { kind: "color", r: 0x17, g: 0x17, b: 0x17 });
      assert.deepEqual(progress!.props.radius, { kind: "number", value: 9999 });
      assert.equal(table!.props.table_spec?.kind, "table_spec");
      if (table!.props.table_spec?.kind === "table_spec") {
        assert.equal(table!.props.table_spec.static_row_count, 1);
        assert.equal(table!.props.table_spec.columns.length, 2);
        assert.equal(table!.props.table_spec.columns[1]?.align_x, "end");
      }
      assert.deepEqual(paneGrid!.props.axis, { kind: "string", value: "vertical" });
      assert.deepEqual(paneGrid!.props.ratio, { kind: "number", value: 0.4 });
      assert.equal(paneGrid!.props.pane_grid_spec?.kind, "pane_grid_spec");
      assert.equal(opaque!.tag, "Opaque");
    }

    const modal = ir.children[1];
    assert.equal(modal?.kind, "node");
    if (modal?.kind === "node") {
      assert.equal(modal.node.tag, "Show");
      assert.deepEqual(modal.node.props.when, { kind: "state", path: ["open"] });
      const outerOpaque = modal.node.children[0];
      assert.equal(outerOpaque?.kind, "node");
      if (outerOpaque?.kind === "node") {
        assert.equal(outerOpaque.node.tag, "Opaque");
        const backdropArea = outerOpaque.node.children[0];
        assert.equal(backdropArea?.kind, "node");
        if (backdropArea?.kind === "node") {
          assert.equal(backdropArea.node.tag, "MouseArea");
          assert.deepEqual(backdropArea.node.props.on_press, {
            kind: "contract_action",
            variant: "Close",
          });
        }
      }
    }
  });
});
