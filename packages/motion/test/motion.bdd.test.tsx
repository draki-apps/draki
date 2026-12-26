/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  Column,
  Container,
  StaticEvalError,
  Text,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  type IrNode,
} from "@draki/core";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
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

const __dirname = dirname(fileURLToPath(import.meta.url));
const featurePath = resolve(__dirname, "../../../tests/bdd/specs/core_motion_and_chart.feature");

interface MotionTsWorld {
  ir?: IrNode;
  validationErrors: Array<{
    label: string;
    expectedTag: string;
    expectedProp: string;
    expectedMessage: RegExp;
    err: unknown;
  }>;
}

defineFeatureSuite<MotionTsWorld>(
  featurePath,
  () => ({ validationErrors: [] }),
  (world: MotionTsWorld, step: BddStep) => {
    const text = step.text;

    switch (text) {
      case "a @draki/motion Motion component using defineVariants, layoutId, when state, and springFromBounce(0, 0.32)": {
        return;
      }
      case "the Motion tree is validated and lowered to IR": {
        const drawerVariants = defineVariants({
          closed: { width: 48, x: -8, opacity: 0, rotate: -4 },
          open: { width: 224, x: 0, opacity: 1, rotate: 0 },
        });
        world.ir = runWithEvalContext({}, () => {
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
        return;
      }
      case "initial, animate, exit poses, clip, layout, layout_id, and critically damped spring stiffness/damping match analytical formulas": {
        const ir = world.ir;
        assert.ok(ir);
        assert.equal(ir.tag, "Motion");
        assert.deepEqual(ir.props.when, { kind: "state", path: ["open"], source: "ui" });
        const spec = ir.props.motion;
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
          assert.ok(spec.spring);
          const expectedStiffness = (2 * Math.PI / 0.32) ** 2;
          const expectedDamping = 2 * Math.sqrt(expectedStiffness);
          assert.ok(Math.abs(spec.spring.stiffness - expectedStiffness) < 1e-2);
          assert.ok(Math.abs(spec.spring.damping - expectedDamping) < 1e-2);
          assert.equal(spec.spring.mass, 1);
        }
        return;
      }

      case "horizontal drawer, dock rail, and vertical toolbar Collapsible components with springs presets": {
        return;
      }
      case "the Collapsible components are lowered to IR": {
        world.ir = runWithEvalContext({}, () => {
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
                <Text>Drawer</Text>
              </Collapsible>
              <Collapsible
                open={open}
                axis="x"
                openSize={224}
                closedSize={48}
                transition={springs.sidebar}
              >
                <Text>Dock</Text>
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
        return;
      }
      case "axis dimensions, slideOffset, fade opacity, clip, unmount_on_exit, and spring presets are emitted accurately": {
        const ir = world.ir;
        assert.ok(ir);
        const [c0, c1, c2] = ir.children;
        assert.ok(c0?.kind === "node" && c0.node.props.motion?.kind === "motion");
        assert.ok(c1?.kind === "node" && c1.node.props.motion?.kind === "motion");
        assert.ok(c2?.kind === "node" && c2.node.props.motion?.kind === "motion");

        assert.equal(c0.node.props.motion.initial.width, 0);
        assert.equal(c0.node.props.motion.animate.width, 280);
        assert.equal(c0.node.props.motion.initial.x, -14);
        assert.equal(c0.node.props.motion.initial.opacity, 0);
        assert.equal(c0.node.props.motion.clip, true);
        assert.equal(c0.node.props.motion.unmount_on_exit, true);
        assert.deepEqual(c0.node.props.motion.spring, { stiffness: 360, damping: 35, mass: 1 });

        assert.equal(c1.node.props.motion.initial.width, 48);
        assert.equal(c1.node.props.motion.animate.width, 224);
        assert.equal(c1.node.props.motion.unmount_on_exit, undefined);
        assert.deepEqual(c1.node.props.motion.spring, { stiffness: 380, damping: 36, mass: 1 });

        assert.equal(c2.node.props.motion.initial.height, 0);
        assert.equal(c2.node.props.motion.animate.height, 46);
        assert.equal(c2.node.props.motion.initial.y, -6);
        assert.equal(c2.node.props.motion.initial.opacity, undefined);
        assert.equal(c2.node.props.motion.unmount_on_exit, undefined);
        assert.deepEqual(c2.node.props.motion.spring, { stiffness: 440, damping: 32, mass: 1 });
        return;
      }

      case "an AnimatePresence modal with easings.apple and a reverse-staggered MotionGroup": {
        return;
      }
      case "both components are lowered to IR": {
        world.ir = runWithEvalContext({}, () => {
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
        return;
      }
      case "AnimatePresence enables unmount_on_exit with exit pose and baked curve while MotionGroup assigns reversed stagger delays": {
        const ir = world.ir;
        assert.ok(ir);
        const [p0, g1] = ir.children;
        assert.ok(p0?.kind === "node" && p0.node.props.motion?.kind === "motion");
        assert.equal(p0.node.props.motion.unmount_on_exit, true);
        assert.equal(p0.node.props.motion.exit?.opacity, 0);
        assert.equal(p0.node.props.motion.exit?.scale, 0.96);
        assert.ok(p0.node.props.motion.curve[32]! > 0.85);

        assert.ok(g1?.kind === "node" && g1.node.props.motion?.kind === "motion");
        assert.equal(g1.node.props.motion.orchestrator_only, true);
        const [ch0, ch1] = g1.node.children;
        assert.ok(ch0?.kind === "node" && ch0.node.props.motion?.kind === "motion");
        assert.ok(ch1?.kind === "node" && ch1.node.props.motion?.kind === "motion");
        assert.equal(ch0.node.props.motion.delay, 0.07);
        assert.equal(ch1.node.props.motion.delay, 0.02);
        return;
      }

      case "invalid Motion and Collapsible prop configurations": {
        world.validationErrors = [];
        return;
      }
      case "each invalid configuration is lowered": {
        const cases: Array<{
          label: string;
          expectedTag: string;
          expectedProp: string;
          expectedMessage: RegExp;
          run: () => unknown;
        }> = [
          {
            label: "unknown variant",
            expectedTag: "Motion",
            expectedProp: "animate",
            expectedMessage: /Unknown variant "missing" in <Motion animate="missing">/,
            run: () =>
              runWithEvalContext({}, () =>
                validateAndLowerNode(
                  <Motion variants={{ open: { opacity: 1 } }} animate="missing">
                    <Text>Bad</Text>
                  </Motion>,
                ),
              ),
          },
          {
            label: "out-of-range bounce",
            expectedTag: "Motion",
            expectedProp: "transition",
            expectedMessage: /<Motion transition\.bounce> must be a finite number in \[-0\.95, 0\.95\]/,
            run: () =>
              runWithEvalContext({}, () =>
                validateAndLowerNode(
                  <Motion
                    animate={{ x: 10 }}
                    transition={{ type: "spring", bounce: 1.5, visualDuration: 0.3 }}
                  >
                    <Text>Bad</Text>
                  </Motion>,
                ),
              ),
          },
          {
            label: "blank layoutId",
            expectedTag: "Motion",
            expectedProp: "layoutId",
            expectedMessage: /<Motion layoutId=\{\.\.\.\}> must be a non-empty string/,
            run: () =>
              runWithEvalContext({}, () =>
                validateAndLowerNode(
                  <Motion animate={{ x: 10 }} layoutId="   ">
                    <Text>Bad</Text>
                  </Motion>,
                ),
              ),
          },
          {
            label: "invalid Collapsible axis",
            expectedTag: "Collapsible",
            expectedProp: "axis",
            expectedMessage: /<Collapsible axis> must be "x" or "y"/,
            run: () =>
              runWithEvalContext({}, () => {
                const [open] = useUiState(true, "open");
                return validateAndLowerNode(
                  <Collapsible open={open} axis={"horizontal" as "x"} openSize={200}>
                    <Text>Bad</Text>
                  </Collapsible>,
                );
              }),
          },
          {
            label: "negative openSize",
            expectedTag: "Collapsible",
            expectedProp: "openSize",
            expectedMessage: /<Collapsible openSize> must be a non-negative finite number/,
            run: () =>
              runWithEvalContext({}, () => {
                const [open] = useUiState(true, "open");
                return validateAndLowerNode(
                  <Collapsible open={open} axis="x" openSize={-10}>
                    <Text>Bad</Text>
                  </Collapsible>,
                );
              }),
          },
          {
            label: "NaN closedSize",
            expectedTag: "Collapsible",
            expectedProp: "closedSize",
            expectedMessage: /<Collapsible closedSize> must be a non-negative finite number/,
            run: () =>
              runWithEvalContext({}, () => {
                const [open] = useUiState(true, "open");
                return validateAndLowerNode(
                  <Collapsible open={open} axis="y" openSize={100} closedSize={Number.NaN}>
                    <Text>Bad</Text>
                  </Collapsible>,
                );
              }),
          },
        ];
        for (const c of cases) {
          try {
            c.run();
            world.validationErrors.push({
              label: c.label,
              expectedTag: c.expectedTag,
              expectedProp: c.expectedProp,
              expectedMessage: c.expectedMessage,
              err: undefined,
            });
          } catch (err) {
            world.validationErrors.push({
              label: c.label,
              expectedTag: c.expectedTag,
              expectedProp: c.expectedProp,
              expectedMessage: c.expectedMessage,
              err,
            });
          }
        }
        return;
      }
      case "every invalid variant, out-of-range bounce, blank layoutId, invalid axis, and bad openSize/closedSize throws StaticEvalError": {
        assert.equal(world.validationErrors.length, 6);
        for (const { label, expectedTag, expectedProp, expectedMessage, err } of world.validationErrors) {
          assert.ok(
            err instanceof StaticEvalError,
            `expected StaticEvalError for "${label}", got ${String(err)}`,
          );
          assert.equal(err.tag, expectedTag, `unexpected error tag for "${label}"`);
          assert.equal(err.prop, expectedProp, `unexpected error prop for "${label}"`);
          assert.match(err.message, expectedMessage, `unexpected error message for "${label}"`);
        }
        return;
      }

      default:
        throw new Error(`Unhandled BDD step on line ${step.line}: ${text}`);
    }
  },
  undefined,
  { tag: "@motion-ts" },
);
