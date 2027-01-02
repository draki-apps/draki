import assert from "node:assert/strict";
import { describe, test } from "node:test";
import {
  Column,
  Container,
  StaticEvalError,
  Text,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
} from "@draki/core";
import {
  AnimatePresence,
  Collapsible,
  Motion,
  MotionGroup,
  defineVariants,
  easings,
  springFromBounce,
  springs,
} from "../src/index.ts";

describe("@draki/motion standalone package", () => {
  test("compiles real-time spring physics, bounce/visualDuration, variants, and multi-channel poses", () => {
    const drawerVariants = defineVariants({
      closed: { width: 48, x: -8, opacity: 0, rotate: -4 },
      open: { width: 224, x: 0, opacity: 1, rotate: 0 },
    });

    const result = runWithEvalContext({}, () => {
      const [open] = useUiState(false, "open");
      return validateAndLowerNode(
        <Motion
          variants={drawerVariants}
          initial="closed"
          animate="open"
          exit="closed"
          when={open}
          layout
          layoutId="studio-sidebar"
          transition={springFromBounce(0, 0.32)}
        >
          <Container style={{ width: "100%", height: "100%" }}>
            <Text>Sidebar</Text>
          </Container>
        </Motion>,
      );
    });

    assert.equal(result.tag, "Motion");
    assert.deepEqual(result.props.when, { kind: "state", path: ["open"], source: "ui" });
    const spec = result.props.motion;
    assert.equal(spec?.kind, "motion");
    if (spec?.kind === "motion") {
      assert.equal(spec.initial.width, 48);
      assert.equal(spec.animate.width, 224);
      assert.equal(spec.exit?.width, 48);
      assert.equal(spec.initial.opacity, 0);
      assert.equal(spec.initial.rotate, -4);
      assert.equal(spec.clip, true);
      assert.equal(spec.layout, true);
      assert.equal(spec.layout_id, "studio-sidebar");

      // Verify exact analytical critical-damping conversion for bounce=0, visualDuration=0.32.
      assert.ok(spec.spring, "spring transition must emit runtime spring parameters");
      const expectedStiffness = (2 * Math.PI / 0.32) ** 2;
      const expectedDamping = 2 * Math.sqrt(expectedStiffness);
      assert.ok(Math.abs(spec.spring.stiffness - expectedStiffness) < 1e-2);
      assert.ok(Math.abs(spec.spring.damping - expectedDamping) < 1e-2);
      assert.equal(spec.spring.mass, 1);
    }
  });

  test("Collapsible lowers horizontal & vertical clipped spring animations and respects overrides", () => {
    const result = runWithEvalContext({}, () => {
      const [open] = useUiState(true, "open");
      return validateAndLowerNode(
        <Column>
          <Collapsible
            open={open}
            axis="x"
            openSize={280}
            closedSize={0}
            slideOffset={-14}
            transition={springs.drawer}
          >
            <Container style={{ width: 256, height: "100%" }}>
              <Text>Files</Text>
            </Container>
          </Collapsible>
          <Collapsible
            open={open}
            axis="x"
            openSize={224}
            closedSize={48}
            transition={springs.sidebar}
          >
            <Container style={{ width: "100%", height: "100%" }}>
              <Text>Dock</Text>
            </Container>
          </Collapsible>
          <Collapsible
            open={open}
            axis="y"
            openSize={46}
            closedSize={0}
            slideOffset={-6}
            fade={false}
            unmountOnExit={false}
            transition={springs.snappy}
          >
            <Text>Toolbar</Text>
          </Collapsible>
        </Column>,
      );
    });

    const c0 = result.children[0];
    const c1 = result.children[1];
    const c2 = result.children[2];
    assert.ok(c0?.kind === "node" && c0.node.props.motion?.kind === "motion");
    assert.ok(c1?.kind === "node" && c1.node.props.motion?.kind === "motion");
    assert.ok(c2?.kind === "node" && c2.node.props.motion?.kind === "motion");
    if (
      c0?.kind === "node" &&
      c0.node.props.motion?.kind === "motion" &&
      c1?.kind === "node" &&
      c1.node.props.motion?.kind === "motion" &&
      c2?.kind === "node" &&
      c2.node.props.motion?.kind === "motion"
    ) {
      assert.deepEqual(c0.node.props.when, { kind: "state", path: ["open"], source: "ui" });
      assert.equal(c0.node.props.motion.initial.width, 0);
      assert.equal(c0.node.props.motion.animate.width, 280);
      assert.equal(c0.node.props.motion.initial.x, -14);
      assert.equal(c0.node.props.motion.initial.opacity, 0);
      assert.equal(c0.node.props.motion.clip, true);
      assert.equal(c0.node.props.motion.unmount_on_exit, true);
      assert.equal(c0.node.props.motion.skip_initial_enter, true);
      assert.deepEqual(c0.node.props.motion.spring, { stiffness: 360, damping: 35, mass: 1 });

      assert.deepEqual(c1.node.props.when, { kind: "state", path: ["open"], source: "ui" });
      assert.equal(c1.node.props.motion.initial.width, 48);
      assert.equal(c1.node.props.motion.animate.width, 224);
      assert.equal(c1.node.props.motion.clip, true);
      assert.equal(c1.node.props.motion.unmount_on_exit, undefined);
      assert.equal(c1.node.props.motion.skip_initial_enter, true);
      assert.equal(c1.node.props.motion.initial.opacity, undefined);
      assert.deepEqual(c1.node.props.motion.spring, { stiffness: 380, damping: 36, mass: 1 });

      assert.equal(c2.node.props.motion.initial.height, 0);
      assert.equal(c2.node.props.motion.animate.height, 46);
      assert.equal(c2.node.props.motion.initial.y, -6);
      assert.equal(c2.node.props.motion.initial.opacity, undefined);
      assert.equal(c2.node.props.motion.unmount_on_exit, undefined);
      assert.equal(c2.node.props.motion.skip_initial_enter, true);
      assert.deepEqual(c2.node.props.motion.spring, { stiffness: 440, damping: 32, mass: 1 });
    }
  });

  test("AnimatePresence and MotionGroup (forward & reverse) lower exact timing and curves", () => {
    const result = runWithEvalContext({}, () => {
      const [visible] = useUiState(false, "visible");
      return validateAndLowerNode(
        <Column>
          <AnimatePresence
            when={visible}
            initial={{ y: 8, scale: 0.96, opacity: 0 }}
            animate={{ y: 0, scale: 1, opacity: 1 }}
            transition={{ duration: 0.22, ease: easings.apple }}
          >
            <Text>Modal</Text>
          </AnimatePresence>
          <MotionGroup stagger={0.05} delayChildren={0.02} direction={-1}>
            <Motion initial={{ y: 10 }} animate={{ y: 0 }}>
              <Text>A</Text>
            </Motion>
            <Motion initial={{ y: 10 }} animate={{ y: 0 }}>
              <Text>B</Text>
            </Motion>
          </MotionGroup>
        </Column>,
      );
    });

    const p0 = result.children[0];
    const g1 = result.children[1];
    assert.ok(p0?.kind === "node" && p0.node.props.motion?.kind === "motion");
    if (p0?.kind === "node" && p0.node.props.motion?.kind === "motion") {
      assert.deepEqual(p0.node.props.when, { kind: "state", path: ["visible"], source: "ui" });
      assert.equal(p0.node.props.motion.unmount_on_exit, true);
      assert.equal(p0.node.props.motion.exit?.opacity, 0);
      assert.equal(p0.node.props.motion.exit?.scale, 0.96);
      assert.equal(p0.node.props.motion.duration, 0.22);
      assert.equal(p0.node.props.motion.spring, undefined);
      assert.ok(p0.node.props.motion.curve[32]! > 0.85);
    }
    assert.ok(g1?.kind === "node" && g1.node.props.motion?.kind === "motion");
    if (g1?.kind === "node" && g1.node.props.motion?.kind === "motion") {
      assert.equal(g1.node.props.motion.orchestrator_only, true);
      const ch0 = g1.node.children[0];
      const ch1 = g1.node.children[1];
      assert.ok(ch0?.kind === "node" && ch0.node.props.motion?.kind === "motion");
      assert.ok(ch1?.kind === "node" && ch1.node.props.motion?.kind === "motion");
      if (
        ch0?.kind === "node" &&
        ch0.node.props.motion?.kind === "motion" &&
        ch1?.kind === "node" &&
        ch1.node.props.motion?.kind === "motion"
      ) {
        // direction = -1 assigns delayChildren to last item and delayChildren + stagger to first.
        assert.equal(ch0.node.props.motion.delay, 0.07);
        assert.equal(ch1.node.props.motion.delay, 0.02);
      }
    }
  });

  test("rejects unknown variant names, out-of-range bounce, and empty layoutId with StaticEvalError", () => {
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <Motion variants={{ open: { opacity: 1 } }} animate="missing">
              <Text>Bad</Text>
            </Motion>,
          ),
        ),
      (err) => err instanceof StaticEvalError && err.prop === "animate" && /Unknown variant/.test(err.message),
    );
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <Motion animate={{ x: 10 }} transition={{ type: "spring", bounce: 1.5, visualDuration: 0.3 }}>
              <Text>Bad</Text>
            </Motion>,
          ),
        ),
      (err) => err instanceof StaticEvalError && err.prop === "transition" && /bounce/.test(err.message),
    );
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <Motion animate={{ x: 10 }} layoutId="   ">
              <Text>Bad</Text>
            </Motion>,
          ),
        ),
      (err) => err instanceof StaticEvalError && err.prop === "layoutId",
    );
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [open] = useUiState(true, "open");
          return validateAndLowerNode(
            <Collapsible open={open} axis={"horizontal" as "x"} openSize={200}>
              <Text>Bad</Text>
            </Collapsible>,
          );
        }),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "Collapsible" &&
        err.prop === "axis" &&
        /"x" or "y"/.test(err.message),
    );
    for (const badOpen of [undefined as unknown as number, -1, Number.NaN, Number.POSITIVE_INFINITY]) {
      assert.throws(
        () =>
          runWithEvalContext({}, () => {
            const [open] = useUiState(true, "open");
            return validateAndLowerNode(
              <Collapsible open={open} axis="x" openSize={badOpen}>
                <Text>Bad</Text>
              </Collapsible>,
            );
          }),
        (err) =>
          err instanceof StaticEvalError &&
          err.tag === "Collapsible" &&
          err.prop === "openSize" &&
          /non-negative finite/.test(err.message),
      );
    }
    for (const badClosed of [-5, Number.NaN, Number.POSITIVE_INFINITY]) {
      assert.throws(
        () =>
          runWithEvalContext({}, () => {
            const [open] = useUiState(true, "open");
            return validateAndLowerNode(
              <Collapsible open={open} axis="y" openSize={120} closedSize={badClosed}>
                <Text>Bad</Text>
              </Collapsible>,
            );
          }),
        (err) =>
          err instanceof StaticEvalError &&
          err.tag === "Collapsible" &&
          err.prop === "closedSize" &&
          /non-negative finite/.test(err.message),
      );
    }
  });

  test("validates springFromBounce, defineVariants, AnimatePresence ergonomics, Collapsible bounds, and MotionGroup", () => {
    const lowBounce = springFromBounce(-0.95, 0.25);
    const highBounce = springFromBounce(0.95, 0.5);
    assert.equal(lowBounce.type, "spring");
    assert.equal(highBounce.type, "spring");
    for (const badBounce of [-0.96, 0.96, Number.NaN, Number.POSITIVE_INFINITY, "0" as unknown as number]) {
      assert.throws(
        () => springFromBounce(badBounce, 0.35),
        (err) =>
          err instanceof StaticEvalError &&
          err.tag === "Motion" &&
          err.prop === "transition" &&
          /bounce/.test(err.message),
      );
    }
    for (const badDuration of [0, -0.1, Number.NaN, Number.POSITIVE_INFINITY, "0.3" as unknown as number]) {
      assert.throws(
        () => springFromBounce(0, badDuration),
        (err) =>
          err instanceof StaticEvalError &&
          err.tag === "Motion" &&
          err.prop === "transition" &&
          /visualDuration/.test(err.message),
      );
    }

    for (const badVariants of [null, [], "invalid", 42]) {
      assert.throws(
        () => defineVariants(badVariants as never),
        (err) =>
          err instanceof StaticEvalError &&
          err.tag === "Motion" &&
          err.prop === "variants",
      );
    }

    const presenceIr = runWithEvalContext({}, () => {
      const [shown] = useUiState(true, "shown");
      return validateAndLowerNode(
        <AnimatePresence
          when={shown}
          unmountOnExit={false}
          skipInitialEnter
          initial={{ opacity: 0, y: 6 }}
          animate={{ opacity: 1, y: 0 }}
        >
          <Text>Persistent Toast</Text>
        </AnimatePresence>,
      );
    });
    assert.equal(presenceIr.props.motion?.kind, "motion");
    if (presenceIr.props.motion?.kind === "motion") {
      assert.equal(presenceIr.props.motion.unmount_on_exit, undefined);
      assert.equal(presenceIr.props.motion.skip_initial_enter, true);
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [shown] = useUiState(true, "shown");
          return validateAndLowerNode(
            <AnimatePresence when={shown} unmountOnExit={"no" as unknown as boolean}>
              <Text>Bad</Text>
            </AnimatePresence>,
          );
        }),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "AnimatePresence" &&
        err.prop === "unmountOnExit",
    );

    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [open] = useUiState(true, "open");
          return validateAndLowerNode(
            <Collapsible open={open} axis="x" openSize={100} closedSize={140}>
              <Text>Bad</Text>
            </Collapsible>,
          );
        }),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "Collapsible" &&
        err.prop === "closedSize" &&
        /cannot exceed/.test(err.message),
    );
    for (const badOffset of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
      assert.throws(
        () =>
          runWithEvalContext({}, () => {
            const [open] = useUiState(true, "open");
            return validateAndLowerNode(
              <Collapsible open={open} axis="x" openSize={200} slideOffset={badOffset}>
                <Text>Bad</Text>
              </Collapsible>,
            );
          }),
        (err) =>
          err instanceof StaticEvalError &&
          err.tag === "Collapsible" &&
          err.prop === "slideOffset",
      );
    }

    for (const badStagger of [-0.05, Number.NaN, Number.POSITIVE_INFINITY]) {
      assert.throws(
        () =>
          runWithEvalContext({}, () =>
            validateAndLowerNode(
              <MotionGroup stagger={badStagger}>
                <Text>Bad</Text>
              </MotionGroup>,
            ),
          ),
        (err) =>
          err instanceof StaticEvalError &&
          err.tag === "MotionGroup" &&
          err.prop === "stagger",
      );
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <MotionGroup delayChildren={-0.1}>
              <Text>Bad</Text>
            </MotionGroup>,
          ),
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "MotionGroup" &&
        err.prop === "delayChildren",
    );
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <MotionGroup direction={0 as 1}>
              <Text>Bad</Text>
            </MotionGroup>,
          ),
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "MotionGroup" &&
        err.prop === "direction",
    );
  });
});
