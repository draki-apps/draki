import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import {
  Column,
  Container,
  Opaque,
  Stack,
  StaticEvalError,
  Text,
  createContractAction,
  createStateProxy,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { Float, Pin, VerticalSlider } from "../src/index.ts";

describe("@draki/iced-core Iced-specific primitives", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("validates and lowers Pin, Float, and VerticalSlider props and children into canonical IR", () => {
    const state = createStateProxy<{ level: number }>();
    const onLevel = createContractAction<[number]>("SetLevel", { payload: true });

    const raw = (
      <Column class="gap-3">
        <Stack style={{ width: 200, height: 100 }}>
          <Container class="w-full h-full bg-slate-800" />
          <Pin x={12} y={8}>
            <Text>Badge</Text>
          </Pin>
        </Stack>
        <Float scale={1.05} translateX={4} translateY={-2}>
          <Opaque>
            <Text>Floating</Text>
          </Opaque>
        </Float>
        <VerticalSlider min={0} max={100} value={state.level} onChange={onLevel} style={{ height: 120 }} />
      </Column>
    );

    const ir = validateAndLowerNode(raw);
    assert.equal(ir.tag, "Column");
    assert.equal(ir.children.length, 3);

    const stack = ir.children[0];
    assert.equal(stack?.kind, "node");
    if (stack?.kind === "node") {
      const pin = stack.node.children[1];
      assert.equal(pin?.kind, "node");
      if (pin?.kind === "node") {
        assert.equal(pin.node.tag, "Pin");
        assert.deepEqual(pin.node.props.x, { kind: "number", value: 12 });
        assert.deepEqual(pin.node.props.y, { kind: "number", value: 8 });
        assert.equal(pin.node.children.length, 1);
        assert.equal(pin.node.children[0]?.kind, "node");
        if (pin.node.children[0]?.kind === "node") {
          assert.equal(pin.node.children[0].node.tag, "Text");
        }
      }
    }

    const flt = ir.children[1];
    assert.equal(flt?.kind, "node");
    if (flt?.kind === "node") {
      assert.equal(flt.node.tag, "Float");
      assert.deepEqual(flt.node.props.scale, { kind: "number", value: 1.05 });
      assert.deepEqual(flt.node.props.translate_x, { kind: "number", value: 4 });
      assert.deepEqual(flt.node.props.translate_y, { kind: "number", value: -2 });
      assert.equal(flt.node.children.length, 1);
      assert.equal(flt.node.children[0]?.kind, "node");
      if (flt.node.children[0]?.kind === "node") {
        assert.equal(flt.node.children[0].node.tag, "Opaque");
      }
    }

    const slider = ir.children[2];
    assert.equal(slider?.kind, "node");
    if (slider?.kind === "node") {
      assert.equal(slider.node.tag, "VerticalSlider");
      assert.deepEqual(slider.node.props.min, { kind: "number", value: 0 });
      assert.deepEqual(slider.node.props.max, { kind: "number", value: 100 });
      assert.deepEqual(slider.node.props.height, { kind: "length", mode: "fixed", value: 120 });
      assert.deepEqual(slider.node.props.value, { kind: "state", path: ["level"] });
      assert.deepEqual(slider.node.props.on_change, {
        kind: "contract_action",
        variant: "SetLevel",
        acceptsPayload: true,
      });
    }
  });

  test("rejects widget children in VerticalSlider, invalid Float scale, and disallowed Pin props", () => {
    const state = createStateProxy<{ level: number }>();

    assert.throws(
      () =>
        validateAndLowerNode(
          <VerticalSlider value={state.level}>
            <Text>Invalid child</Text>
          </VerticalSlider>,
        ),
      (err) => err instanceof StaticEvalError,
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <Float scale={-0.5}>
            <Text>Bad scale</Text>
          </Float>,
        ),
      (err) => err instanceof StaticEvalError,
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <Pin class="bg-red-500" x={0} y={0}>
            <Text>Bad style</Text>
          </Pin>,
        ),
      (err) => err instanceof StaticEvalError,
    );
  });

  test("promotes integer useUiState bound to VerticalSlider to float", () => {
    const decls = runWithEvalContext({}, (ctx) => {
      const [level, setLevel] = useUiState(50, "level");
      validateAndLowerNode(<VerticalSlider min={0} max={100} value={level} onChange={setLevel} />);
      return ctx.localStates.decls;
    });
    assert.deepEqual(decls, [{ id: "level", kind: "float", initial: 50 }]);
  });
});
