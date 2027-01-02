/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { Fragment } from "../src/jsx-runtime.ts";
import { after, before, describe, test } from "node:test";
import { assertNoDynamicStateBranching } from "../src/guard.ts";
import { toIrExpr } from "../src/ops.ts";
import { createParamsProxy } from "../src/proxy.ts";
import { parseCssLinearGradient, parseCssShadow } from "../src/style/values.ts";
import {
  Button,
  Chart,
  Column,
  For,
  INTERACTIVE_STYLE_PROPS,
  Link,
  Progress,
  RichText,
  Row,
  Span,
  StaticEvalError,
  Table,
  Text,
  createContractAction,
  createStateProxy,
  definePrimitive,
  evaluateCssNumeric,
  isValidRouteParamIdent,
  makeBoolExpr,
  makeNumExpr,
  makeStrExpr,
  matchHrefToRoute,
  navigate,
  parseCssColor,
  parseCssLength,
  parseDirSegment,
  parseShortcutString,
  pluginEffect,
  resolveCssVars,
  runWithEvalContext,
  setActiveStylePlugin,
  structSchema,
  useRoute,
  useShortcut,
  useShortcuts,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  validateRouteSegments,
  validateStaticRouteHref,
  windows,
  withStylePlugin,
  type BaseStyleSugarProps,
  type ChartProps,
  type CompiledStyleRule,
  type PaddingInput,
  type StylePlugin,
} from "../src/index.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";

type JsxElem = ReturnType<typeof Text>;
const KeyedFragment = Fragment as unknown as (props: {
  key?: unknown;
  children?: unknown;
}) => JsxElem;

const StyledBox = definePrimitive<
  BaseStyleSugarProps & {
    windowDrag?: boolean;
  }
>({
  tag: "StyledBox",
  allowedProps: new Set([
    "padding",
    "width",
    "height",
    "bg",
    "color",
    "border_color",
    "spacing",
    "window_drag",
    "window_control_area",
    "transition",
    "duration",
    "ease",
  ]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
});

const SemanticPadBox = definePrimitive<{
  padding?: PaddingInput;
  spacing?: number;
}>({
  tag: "SemanticPadBox",
  allowedProps: new Set(["padding", "spacing"]),
  semanticProps: new Set(["padding", "spacing"]),
});

describe("@draki/core compiler fast paths, constant folding & diagnostics hardening", () => {
  before(() => {
    setActiveStylePlugin(mockStylePlugin);
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("memoizes CSS color, numeric, length, shadow, gradient, and shortcut parsers with frozen immutable outputs", () => {
    const c1 = parseCssColor("#3b82f6");
    const c2 = parseCssColor("  #3b82f6  ");
    assert.ok(c1 && c2);
    assert.equal(c1, c2);
    assert.equal(Object.isFrozen(c1), true);

    const num1 = evaluateCssNumeric("calc(16px + 0.5rem)");
    const num2 = evaluateCssNumeric("calc(16px + 0.5rem)");
    assert.ok(num1 && num2);
    assert.equal(num1, num2);
    assert.deepEqual(num1, { value: 24, unit: "px" });
    assert.equal(Object.isFrozen(num1), true);

    const len1 = parseCssLength("50%");
    const len2 = parseCssLength("  50%  ");
    assert.ok(len1 && len2);
    assert.equal(len1, len2);
    assert.deepEqual(len1, { kind: "length", mode: "portion", value: 500 });
    assert.equal(Object.isFrozen(len1), true);

    const sh1 = parseCssShadow("0 4px 12px rgba(0, 0, 0, 0.25)");
    const sh2 = parseCssShadow("0 4px 12px rgba(0, 0, 0, 0.25)");
    assert.ok(sh1 && sh2);
    assert.equal(sh1, sh2);
    assert.equal(Object.isFrozen(sh1), true);

    const g1 = parseCssLinearGradient("linear-gradient(135deg, #3b82f6 0%, #10b981 100%)");
    const g2 = parseCssLinearGradient("linear-gradient(135deg, #3b82f6 0%, #10b981 100%)");
    assert.ok(g1 && g2);
    assert.equal(g1, g2);
    assert.equal(Object.isFrozen(g1), true);
    assert.equal(Object.isFrozen(g1.stops), true);
    assert.equal(Object.isFrozen(g1.stops[0]), true);

    const sc1 = parseShortcutString("CmdOrCtrl+Shift+K");
    const sc2 = parseShortcutString("  CmdOrCtrl+Shift+K ");
    assert.equal(sc1, sc2);
    assert.equal(sc1.key, "KeyK");
    assert.equal(sc1.cmd_or_ctrl, true);
    assert.equal(sc1.shift, true);
    assert.equal(Object.isFrozen(sc1), true);
  });

  test("caches theme CSS custom properties in resolveCssVars while respecting local custom property overrides", () => {
    const themeVars = new Map<string, string>([
      ["--accent", "#2563eb"],
      ["--surface", "var(--accent)"],
      ["--unrelated", "16px"],
    ]);
    const emptyLocal = new Map<string, string>();

    assert.equal(resolveCssVars("var(--surface)", emptyLocal, themeVars), "#2563eb");
    // Repeat lookup hits WeakMap theme cache.
    assert.equal(resolveCssVars("var(--surface)", emptyLocal, themeVars), "#2563eb");

    // Disjoint local var does not invalidate `--surface` -> `--accent` chain.
    const disjointLocal = new Map<string, string>([["--other", "#000000"]]);
    assert.equal(resolveCssVars("var(--surface)", disjointLocal, themeVars), "#2563eb");

    // Overriding transitive dependency `--accent` locally shadows themeVars accurately!
    const overrideLocal = new Map<string, string>([["--accent", "#10b981"]]);
    assert.equal(resolveCssVars("var(--surface)", overrideLocal, themeVars), "#10b981");

    // Original theme cache remains unpolluted after local override.
    assert.equal(resolveCssVars("var(--surface)", emptyLocal, themeVars), "#2563eb");
  });

  test("isolates memoized class-only style transforms from static data-* folding, windowDrag, and IR prop mutations", () => {
    const sharedClass =
      "p-4 bg-neutral-900 hover:bg-neutral-800 dark:bg-zinc-800 data-[active]:bg-white";

    // First node folds static `data-active={true}` into `props.bg = white` and normalizes `windowDrag={true}`.
    const foldedTrue = validateAndLowerNode(
      <StyledBox class={sharedClass} data-active={true} windowDrag={true} />,
    );
    assert.deepEqual(foldedTrue.props.bg, { kind: "color", r: 255, g: 255, b: 255 });
    assert.deepEqual(foldedTrue.props.window_control_area, { kind: "string", value: "drag" });
    assert.equal(foldedTrue.data_styles, undefined);
    assert.equal(foldedTrue.dark, undefined);
    assert.ok(foldedTrue.states?.hovered);

    // Mutate returned IR props directly to verify cached template maps cannot be corrupted.
    foldedTrue.props.extra_mutation = { kind: "string", value: "mutated" };
    foldedTrue.states.hovered.bg = { kind: "color", r: 1, g: 2, b: 3 };

    // Second node with the exact same class string and `data-active={false}` must retain `bg-neutral-900` (#171717),
    // `dark:bg-zinc-800` (#27272a), and have no `window_control_area` or `extra_mutation` leakage!
    const foldedFalse = validateAndLowerNode(
      <StyledBox class={sharedClass} data-active={false} />,
    );
    assert.deepEqual(foldedFalse.props.bg, { kind: "color", r: 23, g: 23, b: 23 });
    assert.deepEqual(foldedFalse.dark?.props?.bg, { kind: "color", r: 39, g: 39, b: 42 });
    assert.equal(foldedFalse.props.window_control_area, undefined);
    assert.equal(foldedFalse.props.extra_mutation, undefined);
    assert.deepEqual(foldedFalse.states?.hovered?.bg, { kind: "color", r: 38, g: 38, b: 38 });

    // Third node with dynamic symbolic `data-active` must still receive fresh `data_styles`.
    const dynamicIr = runWithEvalContext({}, () => {
      const [active] = useUiState(false, "active");
      return validateAndLowerNode(<StyledBox class={sharedClass} data-active={active} />);
    });
    assert.deepEqual(dynamicIr.props.bg, { kind: "color", r: 23, g: 23, b: 23 });
    assert.equal(dynamicIr.data_styles?.length, 1);
    assert.equal(dynamicIr.data_styles?.[0]?.attr, "active");
    assert.deepEqual(dynamicIr.data_styles?.[0]?.props?.bg, {
      kind: "color",
      r: 255,
      g: 255,
      b: 255,
    });

    // Fourth check: distinct rule selectors sharing the same token & declarations must not collide in class-only cache.
    const hoverVariantPlugin: StylePlugin = {
      name: "hover-only-plugin",
      resolveTokens() {
        return {
          themeVars: new Map(),
          rules: [
            {
              token: "custom-tint",
              selector: { state: "hovered" },
              declarations: [{ property: "background-color", value: "#ef4444" }],
            },
          ],
          unknownTokens: [],
        };
      },
    };
    const baseVariantPlugin: StylePlugin = {
      name: "base-only-plugin",
      resolveTokens() {
        return {
          themeVars: new Map(),
          rules: [
            {
              token: "custom-tint",
              selector: {},
              declarations: [{ property: "background-color", value: "#ef4444" }],
            },
          ],
          unknownTokens: [],
        };
      },
    };
    const hoverLowered = withStylePlugin(hoverVariantPlugin, () =>
      validateAndLowerNode(<StyledBox class="custom-tint" />),
    );
    const baseLowered = withStylePlugin(baseVariantPlugin, () =>
      validateAndLowerNode(<StyledBox class="custom-tint" />),
    );
    assert.equal(hoverLowered.props.bg, undefined);
    assert.deepEqual(hoverLowered.states?.hovered?.bg, { kind: "color", r: 239, g: 68, b: 68 });
    assert.deepEqual(baseLowered.props.bg, { kind: "color", r: 239, g: 68, b: 68 });
    assert.equal(baseLowered.states?.hovered?.bg, undefined);
  });

  test("folds compile-time BoolExpr, NumExpr, and StrExpr constants and algebraic identities cleanly", () => {
    const litTrue = makeBoolExpr({ kind: "literal_bool", value: true });
    const litFalse = makeBoolExpr({ kind: "literal_bool", value: false });

    assert.deepEqual(toIrExpr(litTrue.not()), { kind: "literal_bool", value: false });
    assert.deepEqual(toIrExpr(litFalse.not()), { kind: "literal_bool", value: true });
    assert.deepEqual(toIrExpr(litTrue.and(false)), { kind: "literal_bool", value: false });
    assert.deepEqual(toIrExpr(litFalse.or(true)), { kind: "literal_bool", value: true });
    assert.deepEqual(toIrExpr(litTrue.select("On", "Off")), {
      kind: "literal_string",
      value: "On",
    });
    assert.deepEqual(toIrExpr(litFalse.select("Yes", "No")), {
      kind: "literal_string",
      value: "No",
    });

    // Dead-branch elimination on BoolExpr.branch() when condition is a compile-time literal.
    const branchTree = validateAndLowerNode(
      <Column>
        {litTrue.branch(<Text>Kept</Text>, <Text>Pruned</Text>)}
        {litFalse.branch(<Text>Pruned</Text>, <Text>FallbackKept</Text>)}
        {litFalse.branch(<Text>OmittedCompletely</Text>)}
      </Column>,
    );
    assert.equal(branchTree.children.length, 2);
    assert.equal(branchTree.children[0]?.kind, "node");
    assert.equal(branchTree.children[1]?.kind, "node");
    if (branchTree.children[0]?.kind === "node" && branchTree.children[1]?.kind === "node") {
      // Lowered directly to <Text> without wrapping <Show>!
      assert.equal(branchTree.children[0].node.tag, "Text");
      assert.deepEqual(branchTree.children[0].node.children, [{ kind: "text", value: "Kept" }]);
      assert.equal(branchTree.children[1].node.tag, "Text");
      assert.deepEqual(branchTree.children[1].node.children, [
        { kind: "text", value: "FallbackKept" },
      ]);
    }

    // Symbolic algebraic simplifications: double-negation & boolean/numeric/string identities.
    runWithEvalContext({}, () => {
      const [flag] = useUiState(false, "flag");
      const [count] = useUiState(10, "count");
      const [name] = useUiState("draki", "name");

      const baseFlagIr = toIrExpr(flag);
      assert.deepEqual(toIrExpr(flag.not().not()), baseFlagIr);
      assert.deepEqual(toIrExpr(flag.and(true)), baseFlagIr);
      assert.deepEqual(toIrExpr(flag.or(false)), baseFlagIr);
      assert.deepEqual(toIrExpr(flag.and(false)), { kind: "literal_bool", value: false });
      assert.deepEqual(toIrExpr(flag.or(true)), { kind: "literal_bool", value: true });

      const baseCountIr = toIrExpr(count);
      assert.deepEqual(toIrExpr(count.add(0)), baseCountIr);
      assert.deepEqual(toIrExpr(count.sub(0)), baseCountIr);
      assert.deepEqual(toIrExpr(count.mul(1)), baseCountIr);
      assert.deepEqual(toIrExpr(count.div(1)), baseCountIr);

      const baseNameIr = toIrExpr(name);
      assert.deepEqual(toIrExpr(name.concat("")), baseNameIr);
    });

    // Numeric constant folding + `-0` normalization.
    const n10 = makeNumExpr({ kind: "literal_number", value: 10 });
    assert.deepEqual(toIrExpr(n10.add(5).mul(2).sub(4).div(2)), {
      kind: "literal_number",
      value: 13,
    });
    assert.deepEqual(toIrExpr(n10.rem(4)), { kind: "literal_number", value: 2 });
    assert.deepEqual(toIrExpr(n10.eq(10)), { kind: "literal_bool", value: true });
    assert.deepEqual(toIrExpr(n10.ne(10)), { kind: "literal_bool", value: false });
    assert.deepEqual(toIrExpr(n10.gt(8)), { kind: "literal_bool", value: true });
    assert.deepEqual(toIrExpr(n10.lte(10)), { kind: "literal_bool", value: true });
    const negZeroFolded = toIrExpr(makeNumExpr({ kind: "literal_number", value: 0 }).mul(-5));
    assert.equal(negZeroFolded.kind, "literal_number");
    if (negZeroFolded.kind === "literal_number") {
      assert.equal(Object.is(negZeroFolded.value, 0), true);
    }

    // String constant folding + UTF-8 vs UTF-16 `.len()` safety invariant.
    const sHello = makeStrExpr({ kind: "literal_string", value: "  Hello World  " });
    assert.deepEqual(toIrExpr(sHello.trim().toLower()), {
      kind: "literal_string",
      value: "hello world",
    });
    assert.deepEqual(toIrExpr(sHello.trim().toUpper()), {
      kind: "literal_string",
      value: "HELLO WORLD",
    });
    assert.deepEqual(toIrExpr(sHello.trim().containsCi("WORLD")), {
      kind: "literal_bool",
      value: true,
    });
    assert.deepEqual(toIrExpr(makeStrExpr({ kind: "literal_string", value: "ascii" }).len()), {
      kind: "literal_number",
      value: 5,
    });
    // Non-ASCII literal string must NOT fold to UTF-16 `.length` (2) because Rust `str_len` returns UTF-8 byte length (6).
    const cjkLenIr = toIrExpr(makeStrExpr({ kind: "literal_string", value: "你好" }).len());
    assert.equal(cjkLenIr.kind, "op_call");
    if (cjkLenIr.kind === "op_call") {
      assert.equal(cjkLenIr.op, "str_len");
    }
  });

  test("catches duplicate shortcut collisions while preserving conditional LIFO overlay stacking", () => {
    const saveAction = createContractAction<[]>("Save");
    const closeAction = createContractAction<[]>("Close");

    // 1. Intra-call canonical duplicate in `useShortcut([...])`
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          useShortcut(["CmdOrCtrl+K", "Mod+k"], saveAction);
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Duplicate shortcut "Mod\+k" in useShortcut\(\): collides with "CmdOrCtrl\+K"/.test(
          err.message,
        ),
    );

    // 2. Intra-map canonical duplicate in `useShortcuts({ ... })`, even when `{ when: false }`
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          useShortcuts(
            {
              Escape: closeAction,
              Esc: saveAction,
            },
            { when: false },
          );
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Duplicate shortcut "Esc" in useShortcuts\(\): collides with "Escape"/.test(err.message),
    );

    // 3. Cross-call unconditional shadowing in same unit
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          useShortcut("CmdOrCtrl+S", saveAction);
          useShortcut("Mod+s", closeAction);
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Duplicate unconditional shortcut "Mod\+s"/.test(err.message),
    );

    // 4. Cross-call identical `{ when }` condition collision
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [modalOpen] = useUiState(false, "modalOpen");
          useShortcut("Escape", closeAction, { when: modalOpen });
          useShortcut("Esc", saveAction, { when: modalOpen });
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Duplicate conditional shortcut "Esc"/.test(err.message),
    );

    // 5. Positive control: stacked conditional `Escape` handlers with distinct `{ when }` guards
    //    (e.g. multiple `<Modal>` / `<Dialog>` components) remain 100% valid, and folded `false` prunes cleanly.
    const decls = runWithEvalContext({}, ({ localStates }) => {
      const [dialogA] = useUiState(false, "dialogA");
      const [dialogB] = useUiState(false, "dialogB");
      useShortcut("Escape", closeAction, { when: dialogA });
      useShortcut("Escape", saveAction, { when: dialogB });
      useShortcut("CmdOrCtrl+P", saveAction, {
        when: makeBoolExpr({ kind: "literal_bool", value: false }),
      });
      return localStates.shortcuts;
    });
    assert.equal(decls.length, 2);
    assert.equal(decls[0]?.keys.key, "Escape");
    assert.equal(decls[1]?.keys.key, "Escape");
    assert.deepEqual(decls[0]?.action, { kind: "contract_action", variant: "Close" });
    assert.deepEqual(decls[1]?.action, { kind: "contract_action", variant: "Save" });
    assert.deepEqual(decls[0]?.when, { kind: "state", path: ["dialog_a"], source: "ui" });
    assert.deepEqual(decls[1]?.when, { kind: "state", path: ["dialog_b"], source: "ui" });

    // 6. Positive control: independent sibling component instances (`<ReusableNav />` x2) isolate
    //    their component-scoped shortcuts without cross-instance collision while preserving LIFO order.
    function ReusableNav({ onMove }: { onMove: typeof saveAction }) {
      useShortcut("ArrowRight", onMove);
      return <Text>Nav</Text>;
    }
    const siblingDecls = runWithEvalContext({}, ({ localStates }) => {
      validateAndLowerNode(
        <Column>
          <ReusableNav onMove={closeAction} />
          <ReusableNav onMove={saveAction} />
        </Column>,
      );
      return localStates.shortcuts;
    });
    assert.equal(siblingDecls.length, 2);
    assert.deepEqual(siblingDecls[0]?.action, { kind: "contract_action", variant: "Close" });
    assert.deepEqual(siblingDecls[1]?.action, { kind: "contract_action", variant: "Save" });
  });

  test("reports crisp StaticEvalError diagnostics for !important, circular/unresolved CSS vars, and invalid transition tokens", () => {
    // `!important` rejection
    assert.throws(
      () =>
        validateAndLowerNode(
          <StyledBox style={{ backgroundColor: "#ef4444 !important" }} />,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "StyledBox" &&
        /Unsupported "!important" modifier in CSS background-color/.test(err.message),
    );

    // Circular CSS custom property reference preserves `Invalid CSS background-color` prefix + adds circular hint
    const circularPlugin: StylePlugin = {
      name: "circular-vars-plugin",
      resolveTokens() {
        const rules: CompiledStyleRule[] = [
          {
            token: "bg-cycle",
            selector: {},
            declarations: [{ property: "background-color", value: "var(--cyc-a)" }],
          },
        ];
        return {
          themeVars: new Map([
            ["--cyc-a", "var(--cyc-b)"],
            ["--cyc-b", "var(--cyc-a)"],
          ]),
          rules,
          unknownTokens: [],
        };
      },
    };
    assert.throws(
      () =>
        withStylePlugin(circularPlugin, () =>
          validateAndLowerNode(<StyledBox class="bg-cycle" />),
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Invalid CSS background-color/.test(err.message) &&
        /Circular CSS custom property reference detected/.test(err.message),
    );

    // Unresolved CSS custom property hint
    assert.throws(
      () =>
        validateAndLowerNode(
          <StyledBox style={{ backgroundColor: "var(--undefined-brand-token)" }} />,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Invalid CSS background-color/.test(err.message) &&
        /Unresolved CSS custom property/.test(err.message),
    );

    // Invalid garbage token in `transition` shorthand
    assert.throws(
      () =>
        validateAndLowerNode(
          <StyledBox style={{ transition: "opacity 200ms definitely-not-a-timing-fn" }} />,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported CSS transition .*unrecognized token "definitely-not-a-timing-fn"/.test(
          err.message,
        ),
    );
  });

  test("rejects malformed route parameters, Rust reserved keywords, and invalid static route hrefs while keeping external <Span href> intact", () => {
    assert.equal(isValidRouteParamIdent("user_id"), true);
    assert.equal(isValidRouteParamIdent("_"), false);
    assert.equal(isValidRouteParamIdent("type"), false);
    assert.equal(isValidRouteParamIdent("match"), false);
    assert.equal(isValidRouteParamIdent("gen"), false);

    for (const [badSeg, expected] of [
      ["[_]", /cannot be "_" or a reserved Rust keyword/],
      ["[type]", /cannot be "_" or a reserved Rust keyword/],
      ["[match]", /cannot be "_" or a reserved Rust keyword/],
      ["[...fn]", /cannot be "_" or a reserved Rust keyword/],
      ["[[...async]]", /cannot be "_" or a reserved Rust keyword/],
      ["[-id]", /Invalid dynamic route parameter segment/],
      ["[id-]", /Invalid dynamic route parameter segment/],
      ["user-[id]", /partial dynamic segments are not supported/],
      ["[unbalanced", /Unbalanced brackets/],
    ] as const) {
      assert.throws(
        () => parseDirSegment(badSeg),
        (err: unknown) => err instanceof StaticEvalError && expected.test(err.message),
        `Expected ${expected} for segment ${badSeg}`,
      );
    }

    assert.throws(
      () => validateRouteSegments([{ kind: "dynamic", name: "self" }]),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /cannot be "_" or a reserved Rust keyword/.test(err.message),
    );

    // Permissive `createParamsProxy()` without `allowedParams` still rejects Rust keywords, `_`, leading/trailing hyphens, and non-identifiers.
    const unconstrainedParams = createParamsProxy<Record<string, string>>();
    for (const badKey of ["type", "_", "-id", "a.b", "123id"]) {
      assert.throws(
        () => unconstrainedParams[badKey],
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /Invalid dynamic route parameter identifier/.test(err.message),
      );
    }

    // Malformed static route hrefs fail fast across validateStaticRouteHref, <Link>, <Span href="/...">, navigate(), and useRoute().
    const protocolRelativeHref = "/" + "/remote-host/path";
    for (const [badHref, expected] of [
      [protocolRelativeHref, /protocol-relative URL/],
      ["/settings/my profile", /whitespace or control characters/],
      ["/users/[id]", /uninterpolated dynamic route template segment "\[id\]"/],
      ["/docs/[...slug]?tab=1", /uninterpolated dynamic route template segment "\[\.\.\.slug\]"/],
    ] as const) {
      assert.throws(
        () => validateStaticRouteHref(badHref, "must start with /"),
        (err: unknown) => err instanceof StaticEvalError && expected.test(err.message),
      );
      assert.throws(
        () => validateAndLowerNode(<Link href={badHref}>Go</Link>),
        (err: unknown) => err instanceof StaticEvalError && expected.test(err.message),
      );
      assert.throws(
        () => navigate(badHref),
        (err: unknown) => err instanceof StaticEvalError && expected.test(err.message),
      );
      assert.throws(
        () =>
          runWithEvalContext({}, () => {
            useRoute().push(badHref);
          }),
        (err: unknown) => err instanceof StaticEvalError && expected.test(err.message),
      );
    }

    // Internal `<Span href="/users/[id]">` is caught, while external `<Span href="mailto:...">` remains valid!
    assert.throws(
      () =>
        validateAndLowerNode(
          <RichText>
            <Span href="/users/[id]">Profile</Span>
          </RichText>,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /uninterpolated dynamic route template segment/.test(err.message),
    );
    const validExternalSpan = validateAndLowerNode(
      <RichText>
        <Span href="mailto:support">Support</Span>
      </RichText>,
    );
    assert.equal(validExternalSpan.tag, "RichText");

    // `matchHrefToRoute` runtime URL matching behavior for empty inner segments remains `null` (does not throw).
    assert.equal(
      matchHrefToRoute("/docs/a//b", [
        {
          variantName: "DocsCatchAll",
          segments: [
            { kind: "static", name: "docs" },
            { kind: "catch_all", name: "slug" },
          ],
        },
      ]),
      null,
    );
  });

  test("catches misplaced React-style symbolic JSX keys, invariant <For key>, and invalid <For> render callbacks", () => {
    const RowSchema = structSchema({ id: "string", label: "string" });

    // 1. Misplaced symbolic `key={item.id}` on primitive, component, or Fragment inside unkeyed `<For>`
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [rows] = useUiState([{ id: "a", label: "Alpha" }], {
            name: "rows",
            schema: RowSchema,
          });
          return validateAndLowerNode(
            <Column>
              <For each={rows}>
                {(item) => <Row key={item.id as unknown as string}><Text>{item.label}</Text></Row>}
              </For>
            </Column>,
          );
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "Row" &&
        err.prop === "key" &&
        /Reactive\/symbolic JSX "key" prop cannot be placed on <Row>/.test(err.message),
    );

    function RowItem({ label }: { label: unknown; key?: unknown }) {
      return <Text>{label as string}</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [rows] = useUiState([{ id: "a", label: "Alpha" }], {
            name: "rows",
            schema: RowSchema,
          });
          return validateAndLowerNode(
            <Column>
              <For each={rows}>
                {(item, idx) => <RowItem key={idx as unknown as number} label={item.label} />}
              </For>
            </Column>,
          );
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "RowItem" &&
        err.prop === "key" &&
        /Reactive\/symbolic JSX "key" prop cannot be placed on <RowItem>/.test(err.message),
    );

    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [rows] = useUiState([{ id: "a", label: "Alpha" }], {
            name: "rows",
            schema: RowSchema,
          });
          return validateAndLowerNode(
            <Column>
              <For each={rows}>
                {(item) => (
                  <KeyedFragment key={item.id as unknown as string}>
                    <Text>{item.label}</Text>
                  </KeyedFragment>
                )}
              </For>
            </Column>,
          );
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "Fragment" &&
        err.prop === "key" &&
        /Reactive\/symbolic JSX "key" prop cannot be placed on <Fragment>/.test(err.message),
    );

    // Positive control: static JS `.map()` with numeric/string `key={i}` continues to work cleanly!
    const staticMapped = validateAndLowerNode(
      <Column>
        {["one", "two"].map((label, idx) => (
          <Text key={idx}>{label}</Text>
        ))}
      </Column>,
    );
    assert.equal(staticMapped.children.length, 2);

    // 2. Loop-invariant or outer-loop `<For key={...}>` that does not depend on current loop's item/index
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [rows] = useUiState([{ id: "a", label: "Alpha" }], {
            name: "rows",
            schema: RowSchema,
          });
          const [header] = useUiState("fixed", "header");
          return validateAndLowerNode(
            <For each={rows} key={() => header}>
              {(item) => <Text>{item.label}</Text>}
            </For>,
          );
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /expression must depend on the current loop's item/.test(err.message),
    );

    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [outer] = useUiState([{ id: "o1", label: "Outer" }], {
            name: "outer",
            schema: RowSchema,
          });
          const [inner] = useUiState([{ id: "i1", label: "Inner" }], {
            name: "inner",
            schema: RowSchema,
          });
          return validateAndLowerNode(
            <For each={outer} key={(o) => o.id}>
              {(o) => (
                <For each={inner} key={() => o.id}>
                  {(i) => <Text>{i.label}</Text>}
                </For>
              )}
            </For>,
          );
        }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /expression must depend on the current loop's item/.test(err.message),
    );

    // 3. Invalid `<For>` render callback return shapes (async, null, multi-root Fragment)
    const proxyState = createStateProxy<{ items: { name: string }[] }>();
    assert.throws(
      () =>
        validateAndLowerNode(
          <For each={proxyState.items}>
            {((async () => <Text>Async</Text>) as unknown) as (item: { name: string }) => JsxElem}
          </For>,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /<For> render callback cannot be async/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <For each={proxyState.items}>
            {(() => null) as unknown as (item: { name: string }) => JsxElem}
          </For>,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /<For> render callback must return a single primitive H-Tree element \(got null\)/.test(
          err.message,
        ),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <For each={proxyState.items}>
            {(item) => (
              <>
                <Text>{item.name}</Text>
                <Text>ExtraSibling</Text>
              </>
            )}
          </For>,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /got 2 sibling elements/.test(err.message),
    );
  });

  test("rejects non-finite and out-of-range numeric values across Expr, props, hooks, plugin effects, Table, and Chart", () => {
    // Non-finite numbers in Expr & arithmetic division/modulo by zero
    assert.throws(
      () => toIrExpr(NaN),
      (err: unknown) =>
        err instanceof StaticEvalError && /Non-finite numeric value \(NaN\)/.test(err.message),
    );
    assert.throws(
      () => toIrExpr(Infinity),
      (err: unknown) =>
        err instanceof StaticEvalError && /Non-finite numeric value \(Infinity\)/.test(err.message),
    );
    assert.throws(
      () => makeNumExpr({ kind: "literal_number", value: 42 }).div(0),
      (err: unknown) => err instanceof StaticEvalError && /Division by zero/.test(err.message),
    );
    assert.throws(
      () => makeNumExpr({ kind: "literal_number", value: 42 }).rem(0),
      (err: unknown) => err instanceof StaticEvalError && /Modulo by zero/.test(err.message),
    );

    // Non-finite and negative semantic/widget/style numeric props
    assert.throws(
      () => validateAndLowerNode(<Progress value={NaN} />),
      (err: unknown) =>
        err instanceof StaticEvalError && /non-finite number \(NaN\)/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<SemanticPadBox spacing={NaN} />),
      (err: unknown) =>
        err instanceof StaticEvalError && /non-finite number \(NaN\)/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(<SemanticPadBox padding={[-4, 8]} />),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /expected non-negative finite number or \[v, h\]/.test(err.message),
    );

    // `useWindowTitle`, `pluginEffect`, and `windows.open`
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          useWindowTitle("Count: ", NaN);
        }),
      (err: unknown) =>
        err instanceof StaticEvalError && /non-finite number \(NaN\)/.test(err.message),
    );
    assert.throws(
      () => pluginEffect("telemetry", "metric", [Infinity]),
      (err: unknown) =>
        err instanceof StaticEvalError && /Non-finite numeric argument \(Infinity\)/.test(err.message),
    );
    assert.throws(
      () =>
        validateAndLowerNode(
          <Button onClick={windows.open({ label: "aux", width: -Infinity })}>Open</Button>,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError && /Non-finite numeric argument \(-Infinity\)/.test(err.message),
    );

    // `<Table>` negative / non-finite column width
    const tableState = createStateProxy<{ rows: { name: string }[] }>();
    assert.throws(
      () =>
        validateAndLowerNode(
          <Table
            rows={tableState.rows}
            columns={[
              {
                header: "Name",
                width: -20,
                render: (r) => <Text>{r.name}</Text>,
              },
            ]}
          />,
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "Table" &&
        /non-negative finite number/.test(err.message),
    );

    // `<Chart>` numeric bounds & axis min <= max validation
    const baseSeries = [{ id: "s1", values: [10, 20, 30] }];
    for (const [badChartProps, expected] of [
      [{ type: "donut" as const, series: baseSeries, donutRatio: 0.98 }, /donutRatio/],
      [{ type: "donut" as const, series: baseSeries, startAngle: NaN }, /startAngle/],
      [{ type: "bar" as const, series: baseSeries, barRadius: -4 }, /barRadius/],
      [
        {
          type: "line" as const,
          series: [{ id: "s1", values: [1, 2], strokeWidth: 0 }],
        },
        /strokeWidth/,
      ],
      [
        {
          type: "line" as const,
          series: [{ id: "s1", values: [1, 2], pointRadius: -2 }],
        },
        /pointRadius/,
      ],
      [
        {
          type: "line" as const,
          series: baseSeries,
          yAxis: { min: 100, max: 20 },
        },
        /min \(100\) cannot be greater than max \(20\)/,
      ],
    ] as const) {
      assert.throws(
        () => validateAndLowerNode(<Chart {...(badChartProps as unknown as ChartProps)} />),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.tag === "Chart" &&
          expected.test(err.message),
      );
    }
  });

  test("accelerates assertNoDynamicStateBranching on large static TSX while catching dynamic branches", () => {
    const largeStatic =
      'import { Column, Text } from "@draki/core";\nexport default function Page() {\n' +
      '  const label = true ? "Ready" : "Idle";\n' +
      Array.from({ length: 200 }, (_, i) => `  const row_${i} = "item_${i}";`).join("\n") +
      "\n  return <Column><Text>{label}</Text></Column>;\n}\n";

    assert.doesNotThrow(() => assertNoDynamicStateBranching(largeStatic, "large_static.tsx"));

    const largeWithLeakyTail =
      'import { Column, Text, useUiState } from "@draki/core";\nexport default function Page() {\n' +
      "  const [activePanel] = useUiState(false);\n" +
      Array.from({ length: 200 }, (_, i) => `  const row_${i} = "item_${i}";`).join("\n") +
      "\n  return activePanel ? <Column /> : <Text>Fallback</Text>;\n}\n";

    assert.throws(
      () => assertNoDynamicStateBranching(largeWithLeakyTail, "large_dynamic.tsx"),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes('"activePanel ?"'),
    );
  });
});
