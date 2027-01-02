/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import {
  Column,
  Container,
  StaticEvalError,
  Text,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type IrDocument,
} from "@draki/core";
import { generateGpuiAppRs } from "../../gpui-core/src/index.ts";
import { formatRustCode, generateAppRouterRs } from "../../iced-core/src/index.ts";
import {
  AnimatePresence,
  Collapsible,
  Motion,
  MotionConfig,
  MotionGroup,
  createSpring,
  cubicBezier,
  defineVariants,
  easings,
  springFromBounce,
  springs,
} from "../src/index.ts";

const TEST_APP_DIR = join(tmpdir(), "draki-motion-unit", "app");
const TEST_OUT_DIR = join(tmpdir(), "draki-motion-unit", "out");

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(`rustfmt failed to execute: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `rustfmt failed:\n${res.stderr}\n--- CODE ---\n${code}`);
}

describe("@draki/motion preset validation, edge cases, and reduced-motion propagation", () => {
  test("freezes all built-in presets and validates createSpring, cubicBezier, and deep defineVariants schemas", () => {
    assert.ok(Object.isFrozen(springs));
    assert.ok(Object.isFrozen(springs.sidebar));
    assert.ok(Object.isFrozen(springs.bouncy));
    assert.ok(Object.isFrozen(easings));
    assert.ok(Object.isFrozen(easings.apple));
    assert.ok(Object.isFrozen(springFromBounce(0.2, 0.4)));

    const customSpring = createSpring({ stiffness: 420, damping: 28, mass: 1.2, delay: 0.05 });
    assert.deepEqual(customSpring, {
      type: "spring",
      stiffness: 420,
      damping: 28,
      mass: 1.2,
      delay: 0.05,
    });
    assert.ok(Object.isFrozen(customSpring));

    assert.throws(() => createSpring(null as never), StaticEvalError);
    assert.throws(() => createSpring({ stiffness: 0 }), /stiffness/);
    assert.throws(() => createSpring({ damping: -5 }), /damping/);
    assert.throws(() => createSpring({ mass: Number.NaN }), /mass/);
    assert.throws(() => createSpring({ delay: -0.01 }), /delay/);
    assert.throws(
      // @ts-expect-error intentional unknown option key test
      () => createSpring({ bounce: 0.2 }),
      /unsupported option/,
    );

    const curve = cubicBezier(0.22, -0.3, 0.36, 1.25);
    assert.deepEqual(curve, [0.22, -0.3, 0.36, 1.25]);
    assert.ok(Object.isFrozen(curve));
    assert.throws(() => cubicBezier(-0.1, 0, 0.5, 1), /x1 and x2/);
    assert.throws(() => cubicBezier(0.2, 0, 1.1, 1), /x1 and x2/);
    assert.throws(() => cubicBezier(0.2, Number.NaN, 0.4, 1), /4 finite numbers/);

    // Deep defineVariants validation & immutability
    const variants = defineVariants({
      hidden: { opacity: 0, y: 12, scale: 0.95 },
      pulse: { opacity: [0.4, 1, 0.8], scaleX: [0.9, 1.05, 1] },
    });
    assert.ok(Object.isFrozen(variants));
    assert.ok(Object.isFrozen(variants.hidden));
    assert.ok(Object.isFrozen(variants.pulse.opacity));

    assert.throws(() => defineVariants({}), /at least one named variant/);
    assert.throws(() => defineVariants({ "   ": { opacity: 1 } }), /non-empty strings/);
    assert.throws(
      () => defineVariants({ bad: null as never }),
      /plain pose object/,
    );
    assert.throws(
      // @ts-expect-error intentional typo channel check
      () => defineVariants({ bad: { opacitiy: 0.5 } }),
      /unsupported pose channel "opacitiy"/,
    );
    assert.throws(
      () => defineVariants({ bad: { opacity: 1.5 } }),
      /opacity must be in \[0, 1\]/,
    );
    assert.throws(
      () => defineVariants({ bad: { width: -10 } }),
      /width must be non-negative/,
    );
    assert.throws(
      () => defineVariants({ bad: { scale: -0.5 } }),
      /scale must be non-negative/,
    );
    assert.throws(
      () => defineVariants({ bad: { x: [10] } }),
      /requires at least 2 values/,
    );
  });

  test("AnimatePresence, Collapsible, and MotionGroup handle boundary sizes, empty/nested groups, and invalid inputs", () => {
    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error intentional invalid `when` prop test
          <AnimatePresence when={"yes"}>
            <Text>Bad</Text>
          </AnimatePresence>,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError && err.tag === "AnimatePresence" && err.prop === "when",
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          <AnimatePresence when={true} layoutId="   ">
            <Text>Bad</Text>
          </AnimatePresence>,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError && err.tag === "AnimatePresence" && err.prop === "layoutId",
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          // @ts-expect-error intentional invalid `open` prop test
          <Collapsible open={1} openSize={120}>
            <Text>Bad</Text>
          </Collapsible>,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError && err.tag === "Collapsible" && err.prop === "open",
    );

    // Collapsible openSize === 0 / openSize === closedSize, empty MotionGroup, and nested MotionGroups
    const ir = runWithEvalContext({}, () => {
      const [open] = useUiState(true, "open");
      return validateAndLowerNode(
        <Column>
          <Collapsible open={open} axis="y" openSize={0} closedSize={0}>
            <Text>Zero Height</Text>
          </Collapsible>
          <Collapsible open={open} axis="x" openSize={48} closedSize={48}>
            <Text>Fixed Rail</Text>
          </Collapsible>
          <MotionGroup stagger={0.04} />
          <MotionGroup stagger={0.1} delayChildren={0.05}>
            <Motion initial={{ opacity: 0 }} animate={{ opacity: 1 }}>
              <Text>First</Text>
            </Motion>
            <MotionGroup stagger={0.02}>
              <Motion initial={{ opacity: 0 }} animate={{ opacity: 1 }}>
                <Text>Nested A</Text>
              </Motion>
              <Motion initial={{ opacity: 0 }} animate={{ opacity: 1 }}>
                <Text>Nested B</Text>
              </Motion>
            </MotionGroup>
          </MotionGroup>
        </Column>,
      );
    });

    const zeroCollapsible = ir.children[0];
    assert.ok(zeroCollapsible?.kind === "node" && zeroCollapsible.node.props.motion?.kind === "motion");
    if (zeroCollapsible?.kind === "node" && zeroCollapsible.node.props.motion?.kind === "motion") {
      assert.equal(zeroCollapsible.node.props.motion.initial.height, 0);
      assert.equal(zeroCollapsible.node.props.motion.animate.height, 0);
      // openSize === 0 && closedSize === 0 skips redundant fade opacity unless explicitly requested
      assert.equal(zeroCollapsible.node.props.motion.initial.opacity, undefined);
      assert.equal(zeroCollapsible.node.props.motion.unmount_on_exit, true);
    }

    const railCollapsible = ir.children[1];
    assert.ok(railCollapsible?.kind === "node" && railCollapsible.node.props.motion?.kind === "motion");
    if (railCollapsible?.kind === "node" && railCollapsible.node.props.motion?.kind === "motion") {
      assert.equal(railCollapsible.node.props.motion.initial.width, 48);
      assert.equal(railCollapsible.node.props.motion.animate.width, 48);
      assert.equal(railCollapsible.node.props.motion.unmount_on_exit, undefined);
    }

    const emptyGroup = ir.children[2];
    assert.ok(emptyGroup?.kind === "node" && emptyGroup.node.props.motion?.kind === "motion");
    assert.equal(emptyGroup?.kind === "node" ? emptyGroup.node.children.length : -1, 0);

    const outerGroup = ir.children[3];
    assert.ok(outerGroup?.kind === "node");
    if (outerGroup?.kind === "node") {
      const firstChild = outerGroup.node.children[0];
      const innerGroup = outerGroup.node.children[1];
      assert.ok(firstChild?.kind === "node" && firstChild.node.props.motion?.kind === "motion");
      assert.ok(innerGroup?.kind === "node" && innerGroup.node.props.motion?.kind === "motion");
      if (
        firstChild?.kind === "node" &&
        firstChild.node.props.motion?.kind === "motion" &&
        innerGroup?.kind === "node"
      ) {
        assert.equal(firstChild.node.props.motion.delay, 0.05);
        const nestedA = innerGroup.node.children[0];
        const nestedB = innerGroup.node.children[1];
        assert.ok(nestedA?.kind === "node" && nestedA.node.props.motion?.kind === "motion");
        assert.ok(nestedB?.kind === "node" && nestedB.node.props.motion?.kind === "motion");
        if (
          nestedA?.kind === "node" &&
          nestedA.node.props.motion?.kind === "motion" &&
          nestedB?.kind === "node" &&
          nestedB.node.props.motion?.kind === "motion"
        ) {
          assert.equal(nestedB.node.props.motion.delay, 0.02);
        }
      }
    }
  });

  test("static reducedMotion and MotionConfig strip spatial transforms & stagger while preserving opacity, sizing, and local overrides", () => {
    const cardVariants = defineVariants({
      hidden: { opacity: 0, x: -24, y: 16, scale: 0.9, rotate: -6 },
      visible: { opacity: 1, x: 0, y: 0, scale: 1, rotate: 0 },
    });

    const ir = runWithEvalContext({}, () => {
      const [open] = useUiState(true, "open");
      return validateAndLowerNode(
        <MotionConfig reducedMotion="always" transition={springs.bouncy}>
          <Column>
            <Motion
              variants={cardVariants}
              initial="hidden"
              animate="visible"
              exit="hidden"
              layout
              layoutId="reduced-card"
            >
              <Text>Reduced Card</Text>
            </Motion>
            <AnimatePresence
              when={open}
              initial={{ opacity: 0, y: 18, scale: 0.92 }}
              animate={{ opacity: [0, 0.6, 0.85], y: [18, -4, 0], scale: [0.92, 1.02, 1] }}
            >
              <Text>Reduced Modal</Text>
            </AnimatePresence>
            <Collapsible
              open={open}
              axis="x"
              openSize={260}
              closedSize={0}
              slideOffset={-20}
            >
              <Text>Reduced Sidebar</Text>
            </Collapsible>
            <MotionGroup stagger={0.08} delayChildren={0.1}>
              <Motion initial={{ opacity: 0, y: 12 }} animate={{ opacity: 1, y: 0 }}>
                <Text>Item 1</Text>
              </Motion>
              <Motion initial={{ opacity: 0, y: 12 }} animate={{ opacity: 1, y: 0 }}>
                <Text>Item 2</Text>
              </Motion>
            </MotionGroup>
            <Motion
              reducedMotion="never"
              initial={{ x: -30, opacity: 0 }}
              animate={{ x: 0, opacity: 1 }}
            >
              <Text>Explicitly Animated Spinner</Text>
            </Motion>
          </Column>
        </MotionConfig>,
      );
    });

    const [mCard, mModal, mSidebar, mGroup, mOverride] = ir.children;

    // 1. Variants Motion stripped x/y/scale/rotate, disabled FLIP layout, removed spring, settled in 0.001s, kept opacity & layoutId
    assert.ok(mCard?.kind === "node" && mCard.node.props.motion?.kind === "motion");
    if (mCard?.kind === "node" && mCard.node.props.motion?.kind === "motion") {
      const s = mCard.node.props.motion;
      assert.equal(s.initial.x, 0);
      assert.equal(s.initial.y, 0);
      assert.equal(s.initial.scale, 1);
      assert.equal(s.initial.rotate, undefined);
      assert.equal(s.initial.opacity, 0);
      assert.equal(s.animate.opacity ?? 1, 1);
      assert.equal(s.layout, undefined);
      assert.equal(s.layout_id, "reduced-card");
      assert.equal(s.spring, undefined);
      assert.equal(s.duration, 0.001);
    }

    // 2. AnimatePresence collapsed keyframe array to target opacity=0.85 and stripped y/scale keyframes
    assert.ok(mModal?.kind === "node" && mModal.node.props.motion?.kind === "motion");
    if (mModal?.kind === "node" && mModal.node.props.motion?.kind === "motion") {
      const s = mModal.node.props.motion;
      assert.equal(s.initial.y, 0);
      assert.equal(s.initial.scale, 1);
      assert.equal(s.initial.opacity, 0);
      assert.equal(s.animate.opacity, 0.85);
      assert.equal(s.keyframes, undefined);
      assert.equal(s.unmount_on_exit, true);
    }

    // 3. Collapsible stripped slideOffset (x === 0) while preserving width 0 -> 260, clip, and opacity
    assert.ok(mSidebar?.kind === "node" && mSidebar.node.props.motion?.kind === "motion");
    if (mSidebar?.kind === "node" && mSidebar.node.props.motion?.kind === "motion") {
      const s = mSidebar.node.props.motion;
      assert.equal(s.initial.x, 0);
      assert.equal(s.initial.width, 0);
      assert.equal(s.animate.width, 260);
      assert.equal(s.clip, true);
      assert.equal(s.duration, 0.001);
    }

    // 4. MotionGroup zeroed stagger & delayChildren and propagated reducedMotion to children
    assert.ok(mGroup?.kind === "node");
    if (mGroup?.kind === "node") {
      const [g0, g1] = mGroup.node.children;
      assert.ok(g0?.kind === "node" && g0.node.props.motion?.kind === "motion");
      assert.ok(g1?.kind === "node" && g1.node.props.motion?.kind === "motion");
      if (
        g0?.kind === "node" &&
        g0.node.props.motion?.kind === "motion" &&
        g1?.kind === "node" &&
        g1.node.props.motion?.kind === "motion"
      ) {
        assert.equal(g0.node.props.motion.delay, 0);
        assert.equal(g1.node.props.motion.delay, 0);
        assert.equal(g0.node.props.motion.initial.y, 0);
        assert.equal(g1.node.props.motion.initial.y, 0);
      }
    }

    // 5. Local `reducedMotion="never"` overrode enclosing `MotionConfig` and inherited `transition={springs.bouncy}`!
    assert.ok(mOverride?.kind === "node" && mOverride.node.props.motion?.kind === "motion");
    if (mOverride?.kind === "node" && mOverride.node.props.motion?.kind === "motion") {
      const s = mOverride.node.props.motion;
      assert.equal(s.initial.x, -30);
      assert.deepEqual(s.spring, { stiffness: 340, damping: 18, mass: 1 });
    }
  });

  test("dynamic symbolic BoolExpr reducedMotion propagates cleanly and compiles to valid GPUI and Iced Rust", () => {
    const { ir, decls } = runWithEvalContext({}, (ctx) => {
      const [prefersReduced] = useUiState(false, "prefersReduced");
      const [drawerOpen] = useUiState(true, "drawerOpen");

      const root = validateAndLowerNode(
        <MotionConfig reducedMotion={prefersReduced}>
          <Column>
            <Collapsible
              open={drawerOpen}
              axis="x"
              openSize={240}
              closedSize={0}
              slideOffset={-16}
            >
              <Container style={{ padding: 12 }}>
                <Text>Adaptive Drawer</Text>
              </Container>
            </Collapsible>
            <MotionGroup stagger={0.05} delayChildren={0.02}>
              <Motion initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }}>
                <Text>Row A</Text>
              </Motion>
              <Motion initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }}>
                <Text>Row B</Text>
              </Motion>
            </MotionGroup>
          </Column>
        </MotionConfig>,
      );

      return { ir: root, decls: ctx.localStates.decls };
    });

    // Collapsible lowered to <Show when={prefersReduced} fallback={fullMotion}>{reducedMotion}</Show>
    const collapsibleShow = ir.children[0];
    assert.ok(collapsibleShow?.kind === "node" && collapsibleShow.node.tag === "Show");
    if (collapsibleShow?.kind === "node") {
      const reducedBranch = collapsibleShow.node.children[0];
      const fullBranch = collapsibleShow.node.props.fallback;
      assert.ok(reducedBranch?.kind === "node" && reducedBranch.node.props.motion?.kind === "motion");
      assert.ok(fullBranch?.kind === "node" && fullBranch.node.props.motion?.kind === "motion");
      if (
        reducedBranch?.kind === "node" &&
        reducedBranch.node.props.motion?.kind === "motion" &&
        fullBranch?.kind === "node" &&
        fullBranch.node.props.motion?.kind === "motion"
      ) {
        assert.equal(reducedBranch.node.props.motion.initial.x, 0);
        assert.equal(reducedBranch.node.props.motion.spring, undefined);
        assert.equal(fullBranch.node.props.motion.initial.x, -16);
        assert.ok(fullBranch.node.props.motion.spring !== undefined);
      }
    }

    // MotionGroup lowered to a single <Show> at the group boundary (children are NOT double-wrapped in <Show>)
    const groupShow = ir.children[1];
    assert.ok(groupShow?.kind === "node" && groupShow.node.tag === "Show");
    if (groupShow?.kind === "node") {
      const reducedGroup = groupShow.node.children[0];
      const fullGroup = groupShow.node.props.fallback;
      assert.ok(reducedGroup?.kind === "node" && reducedGroup.node.tag === "Motion");
      assert.ok(fullGroup?.kind === "node" && fullGroup.node.tag === "Motion");
      if (reducedGroup?.kind === "node" && fullGroup?.kind === "node") {
        const rg1 = reducedGroup.node.children[1];
        const fg1 = fullGroup.node.children[1];
        assert.ok(rg1?.kind === "node" && rg1.node.tag === "Motion" && rg1.node.props.motion?.kind === "motion");
        assert.ok(fg1?.kind === "node" && fg1.node.tag === "Motion" && fg1.node.props.motion?.kind === "motion");
        if (
          rg1?.kind === "node" &&
          rg1.node.props.motion?.kind === "motion" &&
          fg1?.kind === "node" &&
          fg1.node.props.motion?.kind === "motion"
        ) {
          assert.equal(rg1.node.props.motion.delay, 0);
          assert.equal(fg1.node.props.motion.delay, 0.07);
        }
      }
    }

    // Dual-engine GPUI and Iced codegen verification
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: decls,
      root: ir,
    };
    const tree: AppIrTree = {
      appDir: TEST_APP_DIR,
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: doc.source,
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: doc,
        },
      ],
    };
    const gpuiRust = formatRustCode(generateGpuiAppRs(tree, TEST_OUT_DIR));
    const icedRust = formatRustCode(generateAppRouterRs(tree, TEST_OUT_DIR));
    assertValidRustSyntax(gpuiRust);
    assertValidRustSyntax(icedRust);
    assert.ok(gpuiRust.includes("prefers_reduced"));
    assert.ok(icedRust.includes("prefers_reduced"));
  });
});
