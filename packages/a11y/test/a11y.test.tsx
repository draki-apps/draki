import assert from "node:assert/strict";
import { afterEach, beforeEach, describe, test } from "node:test";
import {
  Button,
  Checkbox,
  Column,
  Container,
  Input,
  Link,
  Radio,
  Row,
  Select,
  Slider,
  StaticEvalError,
  Switch,
  Text,
  createContractAction,
  createStateProxy,
  getActiveStylePlugin,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type CompiledStyleRule,
  type IrNode,
  type StylePlugin,
} from "@draki/core";
import {
  FocusTrap,
  Landmark,
  LiveRegion,
  SkipLink,
  VisuallyHidden,
  a11y,
  a11yProps,
  auditIrTree,
  compositeOver,
  contrastRatio,
  relativeLuminance,
  useFocusTrapShortcuts,
  useRovingKeyboardNav,
} from "../src/index.ts";

function makeTestStylePlugin(): StylePlugin {
  const table: Record<string, { property: string; value: string }> = {
    "bg-white": { property: "background-color", value: "#ffffff" },
    "bg-zinc-950": { property: "background-color", value: "#09090b" },
    "bg-glass": { property: "background-color", value: "rgba(255, 255, 255, 0.1)" },
    "text-zinc-900": { property: "color", value: "#18181b" },
    "text-zinc-50": { property: "color", value: "#fafafa" },
  };
  return {
    name: "test-a11y-style-plugin",
    resolveTokens(tokens) {
      const rules: CompiledStyleRule[] = [];
      const unknownTokens: string[] = [];
      for (const token of tokens) {
        const isDark = token.startsWith("dark:");
        const base = isDark ? token.slice(5) : token;
        const decl = table[base];
        if (!decl) {
          unknownTokens.push(token);
          continue;
        }
        rules.push({
          token,
          selector: isDark ? { dark: true } : {},
          declarations: [{ ...decl }],
        });
      }
      return { themeVars: new Map(), rules, unknownTokens };
    },
  };
}

describe("@draki/a11y plugin package", () => {
  let savedStylePlugin: StylePlugin | null = null;

  beforeEach(() => {
    savedStylePlugin = getActiveStylePlugin();
    setActiveStylePlugin(null);
  });

  afterEach(() => {
    setActiveStylePlugin(savedStylePlugin);
  });

  test("a11yProps emits all 14 standardized data-a11y-* attributes and strict compile-time errors", () => {
    const state = createStateProxy<{
      expanded: boolean;
      label: string;
      hidden: boolean;
      disabled: boolean;
    }>();
    const expanded = state.expanded;
    const hidden = state.hidden;
    const disabled = state.disabled;

    const attrs = a11yProps({
      role: "  Button ",
      label: "  Toggle menu ",
      description: "Opens workspace actions",
      live: "polite",
      expanded,
      checked: "mixed",
      selected: true,
      disabled: false,
      invalid: true,
      required: true,
      hidden: false,
      modal: false,
      level: 3,
      tabIndex: -1,
    });

    assert.equal(attrs["data-a11y-role"], "button");
    assert.equal(attrs["data-a11y-label"], "Toggle menu");
    assert.equal(attrs["data-a11y-description"], "Opens workspace actions");
    assert.equal(attrs["data-a11y-live"], "polite");
    assert.equal(attrs["data-a11y-expanded"], expanded);
    assert.equal(attrs["data-a11y-checked"], "mixed");
    assert.equal(attrs["data-a11y-selected"], "true");
    assert.equal(attrs["data-a11y-disabled"], "false");
    assert.equal(attrs["data-a11y-invalid"], "true");
    assert.equal(attrs["data-a11y-required"], "true");
    assert.equal(attrs["data-a11y-hidden"], "false");
    assert.equal(attrs["data-a11y-modal"], "false");
    assert.equal(attrs["data-a11y-level"], "3");
    assert.equal(attrs["data-a11y-tabindex"], "-1");
    assert.equal(attrs["data-a11y-role-button"], true);
    assert.equal(attrs["data-a11y-level-3"], true);
    assert.equal(attrs["data-a11y-hidden-false"], true);
    assert.equal(attrs["data-a11y-modal-false"], true);
    assert.equal(attrs["data-a11y-disabled-false"], true);
    assert.equal(attrs["data-a11y-tabindex-negative"], true);

    const dynAttrs = a11yProps({ hidden, disabled, checked: true, tabIndex: 0 });
    assert.equal(dynAttrs["data-a11y-hidden"], hidden);
    assert.equal(dynAttrs["data-a11y-hidden-dynamic"], true);
    assert.equal(dynAttrs["data-a11y-disabled"], disabled);
    assert.equal(dynAttrs["data-a11y-disabled-dynamic"], true);
    assert.equal(dynAttrs["data-a11y-checked"], "true");
    assert.equal(dynAttrs["data-a11y-tabindex-focusable"], true);

    const ir = validateAndLowerNode(
      <Button {...a11yProps({ role: "button", label: state.label, expanded })}>Menu</Button>,
    );
    assert.equal(ir.tag, "Button");
    assert.ok(ir.debug?.dataAttrs?.includes("a11y-role"));
    assert.ok(ir.debug?.dataAttrs?.includes("a11y-role-button"));
    assert.ok(ir.debug?.dataAttrs?.includes("a11y-label"));
    assert.ok(ir.debug?.dataAttrs?.includes("a11y-expanded"));

    assert.throws(
      () => a11yProps({ level: 0 }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.prop === "data-a11y-level" &&
        err.message.includes("between 1 and 6"),
    );
    assert.throws(
      () => a11yProps({ level: 7 }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.prop === "data-a11y-level" &&
        err.message.includes("between 1 and 6"),
    );
    assert.throws(
      () => a11yProps({ level: Number.NaN }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.prop === "data-a11y-level" &&
        err.message.includes("between 1 and 6"),
    );
    assert.throws(
      () => a11yProps({ role: "   " }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.prop === "data-a11y-role" &&
        err.message.includes("non-empty"),
    );
    assert.throws(
      () => a11yProps({ label: "   " }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.prop === "data-a11y-label" &&
        err.message.includes("non-empty"),
    );
    assert.throws(
      () => a11yProps({ description: "" }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.prop === "data-a11y-description" &&
        err.message.includes("empty"),
    );
    assert.throws(
      () => a11yProps({ tabIndex: Number.POSITIVE_INFINITY }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.prop === "data-a11y-tabindex" &&
        err.message.includes("integer"),
    );
    assert.throws(
      () => a11yProps({ live: "loud" as "polite" }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.prop === "data-a11y-live" &&
        err.message.includes("assertive"),
    );
    assert.throws(
      () => a11yProps({ checked: "indeterminate" as "mixed" }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.prop === "data-a11y-checked" &&
        err.message.includes("mixed"),
    );
  });

  test("declarative TSX components lower to @draki/core primitives with exact metadata and validation", () => {
    const ir = runWithEvalContext({}, () => {
      const [trapOpen] = useUiState(true, "trapOpen");
      return validateAndLowerNode(
        <Container style={{ backgroundColor: "#ffffff" }}>
          <Column>
            <SkipLink targetId="main-content" />
            <Landmark as="navigation" label="Primary Navigation" description="Top-level links">
              <Link href="/docs" style={{ color: "#111111" }}>
                Docs
              </Link>
            </Landmark>
            <Landmark as="main" label="Workspace">
              <Text {...a11yProps({ role: "heading", level: 1 })} style={{ color: "#111111" }}>
                Dashboard
              </Text>
              <Button>
                <VisuallyHidden>
                  <Text>Close panel</Text>
                </VisuallyHidden>
              </Button>
            </Landmark>
            <LiveRegion politeness="assertive">
              <Text style={{ color: "#111111" }}>Connection lost</Text>
            </LiveRegion>
            <LiveRegion>
              <Text style={{ color: "#111111" }}>Saved</Text>
            </LiveRegion>
            <FocusTrap id="confirm-modal" active={trapOpen} modal label="Confirm Action">
              <Button style={{ color: "#111111" }}>Confirm</Button>
            </FocusTrap>
            <FocusTrap id="inline-trap">
              <Button style={{ color: "#111111" }}>Inline Action</Button>
            </FocusTrap>
          </Column>
        </Container>,
      );
    });

    assert.equal(ir.tag, "Container");
    const colChild = ir.children[0];
    assert.equal(colChild?.kind, "node");
    if (colChild?.kind !== "node") return;
    const col = colChild.node;
    assert.equal(col.children.length, 7);

    // 1. SkipLink: role=link, label, skip-target, default text, and batched focus+plugin_effect.
    const skipNode = col.children[0]?.kind === "node" ? col.children[0].node : undefined;
    assert.ok(skipNode);
    assert.equal(skipNode.tag, "Button");
    assert.ok(skipNode.debug?.dataAttrs?.includes("a11y-role-link"));
    assert.ok(skipNode.debug?.dataAttrs?.includes("a11y-label"));
    assert.ok(skipNode.debug?.dataAttrs?.includes("a11y-skip-target"));
    assert.deepEqual(skipNode.props.on_press, {
      kind: "local_action",
      ops: [
        { op: "widget_focus", target_id: "main-content" },
        {
          op: "plugin_effect",
          plugin: "a11y",
          command: "focus",
          args: [{ kind: "string", value: "main-content" }],
        },
      ],
    });
    const skipTextNode = skipNode.children[0]?.kind === "node" ? skipNode.children[0].node : undefined;
    assert.deepEqual(skipTextNode?.children, [{ kind: "text", value: "Skip to main content" }]);

    // 2. Landmark navigation carries role, label, and description.
    const navNode = col.children[1]?.kind === "node" ? col.children[1].node : undefined;
    assert.ok(navNode);
    assert.equal(navNode.tag, "Container");
    assert.ok(navNode.debug?.dataAttrs?.includes("a11y-role-navigation"));
    assert.ok(navNode.debug?.dataAttrs?.includes("a11y-label"));
    assert.ok(navNode.debug?.dataAttrs?.includes("a11y-description"));

    // 3. VisuallyHidden clips to 1x1 without aria-hidden.
    const mainNode = col.children[2]?.kind === "node" ? col.children[2].node : undefined;
    assert.ok(mainNode?.debug?.dataAttrs?.includes("a11y-role-main"));
    const iconBtn = mainNode?.children[1]?.kind === "node" ? mainNode.children[1].node : undefined;
    const vhNode = iconBtn?.children[0]?.kind === "node" ? iconBtn.children[0].node : undefined;
    assert.ok(vhNode);
    assert.deepEqual(vhNode.props.width, { kind: "length", mode: "fixed", value: 1 });
    assert.deepEqual(vhNode.props.height, { kind: "length", mode: "fixed", value: 1 });
    assert.deepEqual(vhNode.props.clip, { kind: "boolean", value: true });
    assert.ok(vhNode.debug?.dataAttrs?.includes("a11y-visually-hidden"));
    assert.ok(!vhNode.debug?.dataAttrs?.includes("a11y-hidden"));

    // 4. LiveRegion assertive -> alert; default polite -> status.
    const assertiveLive = col.children[3]?.kind === "node" ? col.children[3].node : undefined;
    assert.ok(assertiveLive?.debug?.dataAttrs?.includes("a11y-role-alert"));
    assert.ok(assertiveLive?.debug?.dataAttrs?.includes("a11y-live"));
    assert.ok(assertiveLive?.debug?.dataAttrs?.includes("a11y-atomic"));

    const politeLive = col.children[4]?.kind === "node" ? col.children[4].node : undefined;
    assert.ok(politeLive?.debug?.dataAttrs?.includes("a11y-role-status"));
    assert.ok(politeLive?.debug?.dataAttrs?.includes("a11y-live"));

    // 5. FocusTrap with active={trapOpen} wraps in <Show> AND inner Container has full trap/modal metadata.
    const trapShow = col.children[5]?.kind === "node" ? col.children[5].node : undefined;
    assert.equal(trapShow?.tag, "Show");
    assert.deepEqual(trapShow?.props.when, {
      kind: "state",
      path: ["trap_open"],
      source: "ui",
    });
    const trapContainer =
      trapShow?.children[0]?.kind === "node" ? trapShow.children[0].node : undefined;
    assert.equal(trapContainer?.tag, "Container");
    assert.ok(trapContainer?.debug?.dataAttrs?.includes("a11y-focus-trap"));
    assert.ok(trapContainer?.debug?.dataAttrs?.includes("a11y-trap-active"));
    assert.ok(trapContainer?.debug?.dataAttrs?.includes("a11y-role-dialog"));
    assert.ok(trapContainer?.debug?.dataAttrs?.includes("a11y-modal"));
    assert.ok(trapContainer?.debug?.dataAttrs?.includes("a11y-label"));

    // 6. FocusTrap without active renders Container directly with role=group (not wrapped in <Show>).
    const inlineTrap = col.children[6]?.kind === "node" ? col.children[6].node : undefined;
    assert.equal(inlineTrap?.tag, "Container");
    assert.ok(inlineTrap?.debug?.dataAttrs?.includes("a11y-focus-trap"));
    assert.ok(inlineTrap?.debug?.dataAttrs?.includes("a11y-role-group"));
    assert.ok(!inlineTrap?.debug?.dataAttrs?.includes("a11y-modal"));

    const report = auditIrTree(ir);
    assert.equal(report.ok, true, `unexpected findings: ${JSON.stringify(report.findings)}`);
    assert.equal(report.clean, true);
    assert.equal(report.findings.length, 0);

    // Specific StaticEvalError assertions with tag, prop, and message diagnostics.
    assert.throws(
      () => Landmark({ as: "invalid" as "main" }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "Landmark" &&
        err.prop === "as" &&
        err.message.includes("navigation"),
    );
    assert.throws(
      () => FocusTrap({ id: "   " }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "FocusTrap" &&
        err.prop === "id" &&
        err.message.includes("non-empty"),
    );
    assert.throws(
      () => LiveRegion({ politeness: "off" as "polite" }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "LiveRegion" &&
        err.prop === "politeness" &&
        err.message.includes("assertive"),
    );
    assert.throws(
      () => SkipLink({ targetId: "" }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "SkipLink" &&
        err.prop === "targetId" &&
        err.message.includes("SkipLink"),
    );
    assert.throws(
      () => SkipLink({ targetId: "main", label: "   " }),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        err.tag === "SkipLink" &&
        err.prop === "label" &&
        err.message.includes("non-empty label"),
    );
  });

  test("SkipLink targeting, Landmark id/tabIndex lowering, FocusTrap shortcuts, and roving keyboard nav (P1-16)", async () => {
    // 1. Landmark with id lowers to data-a11y-id + data-a11y-tabindex="-1" without emitting invalid Container props.
    //    SkipLink normalizes "#main-content", supports focusWidget={false} and onActivate, and rejects "#" / whitespace.
    const { ir, shortcuts, decls } = runWithEvalContext({}, (ctx) => {
      const [trapOpen, setTrapOpen] = useUiState(true, "trapOpen");
      const [selectedIdx, setSelectedIdx] = useUiState(0, "selectedIdx");
      const [skipped, setSkipped] = useUiState(false, "skipped");

      useRovingKeyboardNav({
        orientation: "both",
        onNext: setSelectedIdx.inc(),
        onPrevious: setSelectedIdx.dec(),
        onFirst: setSelectedIdx(0),
        onLast: setSelectedIdx(9),
        onSelect: setSkipped(true),
        onDismiss: setTrapOpen(false),
        when: trapOpen,
      });

      const root = validateAndLowerNode(
        <Container
          style={{ backgroundColor: "#ffffff" }}
          darkStyle={{ backgroundColor: "#09090b" }}
        >
          <Column>
            <SkipLink
              id="skip-to-main"
              targetId="  #main-content  "
              focusWidget={false}
              onActivate={setSkipped(true)}
              data-testid="skip-link"
              aria-keyshortcuts="Alt+1"
            />
            <Landmark
              as="main"
              id="main-content"
              label="Primary Content"
              darkStyle={{ backgroundColor: "#09090b" }}
              data-testid="main-landmark"
              aria-roledescription="workspace main"
            >
              <Text style={{ color: "#111111" }} darkStyle={{ color: "#fafafa" }}>
                Hello
              </Text>
            </Landmark>
            <LiveRegion
              id="save-status"
              politeness="polite"
              role="status"
              atomic={false}
              description="Autosave notifications"
            >
              <Text style={{ color: "#111111" }} darkStyle={{ color: "#fafafa" }}>
                Ready
              </Text>
            </LiveRegion>
            <VisuallyHidden id="sr-hint" data-testid="vh-hint">
              <Text>Press Escape to close</Text>
            </VisuallyHidden>
            <FocusTrap
              active={trapOpen}
              modal
              role="alertdialog"
              label="Delete Project"
              description="Irreversible action"
              onEscape={setTrapOpen(false)}
              trapTab
            >
              <Button
                style={{ color: "#111111" }}
                darkStyle={{ color: "#fafafa" }}
                onClick={a11y.focusTarget("#main-content")}
              >
                Cancel
              </Button>
            </FocusTrap>
          </Column>
        </Container>,
      );

      return {
        ir: root,
        shortcuts: ctx.localStates.shortcuts,
        decls: ctx.localStates.decls,
      };
    });

    const col = ir.children[0]?.kind === "node" ? ir.children[0].node : undefined;
    assert.ok(col);

    // SkipLink normalized "#main-content" -> "main-content", focusWidget={false} + onActivate
    const skipBtn = col.children[0]?.kind === "node" ? col.children[0].node : undefined;
    assert.ok(skipBtn);
    assert.deepEqual(skipBtn.attrs?.["data-a11y-skip-target"], {
      kind: "string",
      value: "main-content",
    });
    assert.deepEqual(skipBtn.attrs?.["data-a11y-id"], {
      kind: "string",
      value: "skip-to-main",
    });
    assert.deepEqual(skipBtn.attrs?.["data-testid"], {
      kind: "string",
      value: "skip-link",
    });
    assert.deepEqual(skipBtn.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "plugin_effect",
          plugin: "a11y",
          command: "focus",
          args: [{ kind: "string", value: "main-content" }],
        },
        {
          op: "set_bool",
          field: "skipped",
          value: true,
        },
      ],
    });

    // Landmark lowered id -> data-a11y-id="main-content" and tabIndex -> data-a11y-tabindex="-1" without Container.props.id
    const landmarkNode = col.children[1]?.kind === "node" ? col.children[1].node : undefined;
    assert.ok(landmarkNode);
    assert.equal(landmarkNode.tag, "Container");
    assert.equal(landmarkNode.props.id, undefined);
    assert.deepEqual(landmarkNode.attrs?.["data-a11y-id"], {
      kind: "string",
      value: "main-content",
    });
    assert.deepEqual(landmarkNode.attrs?.["data-a11y-tabindex"], {
      kind: "string",
      value: "-1",
    });
    assert.deepEqual(landmarkNode.attrs?.["data-testid"], {
      kind: "string",
      value: "main-landmark",
    });
    assert.deepEqual(landmarkNode.dark?.props?.bg, {
      kind: "color",
      r: 9,
      g: 9,
      b: 11,
    });

    // LiveRegion atomic={false}, id, description
    const liveNode = col.children[2]?.kind === "node" ? col.children[2].node : undefined;
    assert.ok(liveNode);
    assert.deepEqual(liveNode.attrs?.["data-a11y-id"], {
      kind: "string",
      value: "save-status",
    });
    assert.deepEqual(liveNode.attrs?.["data-a11y-atomic"], {
      kind: "string",
      value: "false",
    });
    assert.deepEqual(liveNode.attrs?.["data-a11y-description"], {
      kind: "string",
      value: "Autosave notifications",
    });

    // VisuallyHidden id + data-testid
    const vhNode = col.children[3]?.kind === "node" ? col.children[3].node : undefined;
    assert.ok(vhNode);
    assert.deepEqual(vhNode.attrs?.["data-a11y-id"], {
      kind: "string",
      value: "sr-hint",
    });

    // FocusTrap role="alertdialog" + a11y.focusTarget("#main-content") button
    const trapShow = col.children[4]?.kind === "node" ? col.children[4].node : undefined;
    const trapContainer =
      trapShow?.children[0]?.kind === "node" ? trapShow.children[0].node : undefined;
    assert.ok(trapContainer);
    assert.deepEqual(trapContainer.attrs?.["data-a11y-role"], {
      kind: "string",
      value: "alertdialog",
    });
    assert.deepEqual(trapContainer.attrs?.["data-a11y-description"], {
      kind: "string",
      value: "Irreversible action",
    });
    const cancelBtn =
      trapContainer.children[0]?.kind === "node" ? trapContainer.children[0].node : undefined;
    assert.deepEqual(cancelBtn?.props.on_press, {
      kind: "local_action",
      ops: [
        { op: "widget_focus", target_id: "main-content" },
        {
          op: "plugin_effect",
          plugin: "a11y",
          command: "focus",
          args: [{ kind: "string", value: "main-content" }],
        },
      ],
    });

    // Verify registered shortcuts (roving nav + FocusTrap Escape/Tab/Shift+Tab)
    const keySignatures = shortcuts.map(
      (s) => `${s.keys.shift ? "Shift+" : ""}${s.keys.key}`,
    );
    assert.ok(keySignatures.includes("ArrowDown"));
    assert.ok(keySignatures.includes("ArrowRight"));
    assert.ok(keySignatures.includes("ArrowUp"));
    assert.ok(keySignatures.includes("ArrowLeft"));
    assert.ok(keySignatures.includes("Home"));
    assert.ok(keySignatures.includes("End"));
    assert.ok(keySignatures.includes("Enter"));
    assert.ok(keySignatures.includes("Space"));
    assert.ok(keySignatures.includes("Escape"));
    assert.ok(keySignatures.includes("Tab"));
    assert.ok(keySignatures.includes("Shift+Tab"));

    // Tree passes WCAG 2.1 audit cleanly with zero findings
    const cleanAudit = auditIrTree(ir);
    assert.equal(cleanAudit.clean, true, JSON.stringify(cleanAudit.findings));

    // Duplicate Landmark data-a11y-id is caught by auditIrTree
    const dupLandmarkIr = validateAndLowerNode(
      <Column>
        <Landmark as="banner" id="dup-landmark" label="Header" />
        <Landmark as="contentinfo" id="dup-landmark" label="Footer" />
      </Column>,
    );
    const dupReport = auditIrTree(dupLandmarkIr);
    assert.equal(dupReport.ok, false);
    assert.ok(dupReport.findings.some((f) => f.rule === "duplicate-id"));

    // Standalone FocusTrap evaluation outside runWithEvalContext falls back cleanly without crashing
    const standaloneTrap = validateAndLowerNode(
      <FocusTrap modal label="Standalone Trap">
        <Button>OK</Button>
      </FocusTrap>,
    );
    assert.equal(standaloneTrap.tag, "Container");
    assert.deepEqual(standaloneTrap.attrs?.["data-a11y-focus-trap"], {
      kind: "string",
      value: "focus_trap",
    });

    // active={false} skips FocusTrap and useFocusTrapShortcuts shortcut registration
    const inactiveShortcuts = runWithEvalContext({}, (ctx) => {
      const [, setOpen] = useUiState(false, "open");
      useFocusTrapShortcuts({ when: false, onEscape: setOpen(false), trapTab: true });
      validateAndLowerNode(
        <FocusTrap active={false} onEscape={setOpen(false)} trapTab label="Closed">
          <Button>Hidden</Button>
        </FocusTrap>,
      );
      return ctx.localStates.shortcuts;
    });
    assert.equal(inactiveShortcuts.length, 0);

    // Validation errors for malformed IDs, invalid roles, unsupported props, and invalid roving options
    assert.throws(
      () => SkipLink({ targetId: "#" }),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "SkipLink" && err.prop === "targetId",
    );
    assert.throws(
      () => SkipLink({ targetId: "main content" }),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "SkipLink" && err.prop === "targetId",
    );
    assert.throws(
      () => Landmark({ as: "main", id: "#bad-hash" }),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "Landmark" && err.prop === "id",
    );
    assert.throws(
      () =>
        Landmark({
          as: "main",
          ...({ unknownProp: "x" } as unknown as Record<string, never>),
        }),
      (err: unknown) =>
        err instanceof StaticEvalError && err.tag === "Landmark" && err.prop === "unknownProp",
    );
    assert.throws(
      () => LiveRegion({ role: "dialog" as "status" }),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "LiveRegion" && err.prop === "role",
    );
    assert.throws(
      () => FocusTrap({ role: "main" as "dialog" }),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "FocusTrap" && err.prop === "role",
    );
    assert.throws(
      () => runWithEvalContext({}, () => useRovingKeyboardNav({})),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes("at least one key handler"),
    );
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          useRovingKeyboardNav({
            orientation: "diagonal" as "vertical",
            onNext: a11y.cycleFocusNext(),
          }),
        ),
      (err: unknown) => err instanceof StaticEvalError && err.message.includes("orientation"),
    );

    // Verify dual-engine Iced and GPUI Rust codegen for FocusTrap + roving shortcuts
    const [{ iced }, { gpui }] = await Promise.all([
      import("../../iced-core/src/index.ts"),
      import("../../gpui-core/src/index.ts"),
    ]);
    const tree = {
      appDir: "/virtual/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "/virtual/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_home",
          params: [],
          layoutIndices: [],
          ir: {
            version: 1 as const,
            kind: "page" as const,
            source: "app/page.tsx",
            local_states: decls,
            shortcuts,
            root: ir,
          },
        },
      ],
    };
    const icedFiles = await iced({ outDir: "out", format: false }).emitAppRouter(tree, {
      projectDir: "/virtual",
    });
    const gpuiFiles = await gpui({ outDir: "out", format: false }).emitAppRouter(tree, {
      projectDir: "/virtual",
    });
    const icedRust = String(icedFiles[0]!.content);
    const gpuiRust = String(gpuiFiles[0]!.content);
    assert.ok(icedRust.includes("KeyCode::Escape"));
    assert.ok(icedRust.includes("KeyCode::Tab"));
    assert.ok(icedRust.includes("KeyCode::ArrowDown"));
    assert.ok(gpuiRust.includes("KeyCode::Escape"));
    assert.ok(gpuiRust.includes("KeyCode::Tab"));
    assert.ok(gpuiRust.includes("KeyCode::ArrowDown"));
  });

  test("declarative a11y effect helpers emit exact pluginEffect ops and reject invalid args", () => {
    const ir = runWithEvalContext({}, () => {
      const [statusMsg] = useUiState("Saved", "statusMsg");
      const [reduced] = useUiState(false, "reduced");
      return validateAndLowerNode(
        <Row>
          <Button onClick={a11y.announce(statusMsg, "assertive")}>Announce Assertive</Button>
          <Button onClick={a11y.announce("  Saved  ")}>Announce Default Polite</Button>
          <Button onClick={a11y.pushFocusTrap("modal-1")}>Push Trap</Button>
          <Button onClick={a11y.popFocusTrap()}>Pop Trap</Button>
          <Button onClick={a11y.focusNode("search-input")}>Focus Input</Button>
          <Button onClick={a11y.focusNext()}>Next</Button>
          <Button onClick={a11y.focusPrevious()}>Prev</Button>
          <Button onClick={a11y.setReducedMotion(reduced)}>Reduced Motion</Button>
          <Button onClick={a11y.setHighContrast(true)}>High Contrast</Button>
        </Row>,
      );
    });

    const expectedOps = [
      {
        op: "plugin_effect",
        plugin: "a11y",
        command: "announce",
        args: [
          { kind: "state", field: "status_msg" },
          { kind: "string", value: "assertive" },
        ],
      },
      {
        op: "plugin_effect",
        plugin: "a11y",
        command: "announce",
        args: [
          { kind: "string", value: "Saved" },
          { kind: "string", value: "polite" },
        ],
      },
      {
        op: "plugin_effect",
        plugin: "a11y",
        command: "push_trap",
        args: [{ kind: "string", value: "modal-1" }],
      },
      { op: "plugin_effect", plugin: "a11y", command: "pop_trap", args: [] },
      {
        op: "plugin_effect",
        plugin: "a11y",
        command: "focus",
        args: [{ kind: "string", value: "search-input" }],
      },
      { op: "plugin_effect", plugin: "a11y", command: "focus_next", args: [] },
      { op: "plugin_effect", plugin: "a11y", command: "focus_prev", args: [] },
      {
        op: "plugin_effect",
        plugin: "a11y",
        command: "set_reduced_motion",
        args: [{ kind: "state", field: "reduced" }],
      },
      {
        op: "plugin_effect",
        plugin: "a11y",
        command: "set_high_contrast",
        args: [{ kind: "boolean", value: true }],
      },
    ];

    assert.equal(ir.children.length, expectedOps.length);
    for (let i = 0; i < expectedOps.length; i++) {
      const child = ir.children[i];
      assert.equal(child?.kind, "node");
      if (child?.kind === "node") {
        assert.deepEqual(child.node.props.on_press, {
          kind: "local_action",
          ops: [expectedOps[i]],
        });
      }
    }

    assert.throws(
      () => a11y.announce("   "),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes("a11y.announce(message)"),
    );
    assert.throws(
      () => a11y.announce("Hi", "off" as "polite"),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes('"polite" or "assertive"'),
    );
    assert.throws(
      () => a11y.pushFocusTrap(""),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes("a11y.pushFocusTrap(id)"),
    );
    assert.throws(
      () => a11y.focusNode("  "),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes("a11y.focusNode(id)"),
    );
  });

  test("auditIrTree evaluates WCAG 2.1 light/dark contrast, translucent surfaces, and bold large-text thresholds", () => {
    assert.equal(relativeLuminance({ r: 0, g: 0, b: 0 }), 0);
    assert.equal(relativeLuminance({ r: 255, g: 255, b: 255 }), 1);
    assert.ok(
      Math.abs(contrastRatio({ r: 0, g: 0, b: 0, a: 1 }, { r: 255, g: 255, b: 255, a: 1 }) - 21) <
        1e-9,
    );
    assert.ok(contrastRatio({ r: 0x76, g: 0x76, b: 0x76 }, { r: 255, g: 255, b: 255 }) >= 4.5);
    assert.ok(contrastRatio({ r: 0x77, g: 0x77, b: 0x77 }, { r: 255, g: 255, b: 255 }) < 4.5);
    assert.deepEqual(
      compositeOver({ r: 0, g: 0, b: 0, a: 0 }, { r: 0, g: 0, b: 0, a: 0 }),
      { r: 0, g: 0, b: 0, a: 0 },
    );

    setActiveStylePlugin(makeTestStylePlugin());
    const darkIr = validateAndLowerNode(
      <Container class="bg-white dark:bg-zinc-950">
        <Column>
          <Text class="text-zinc-900">Missing dark text color</Text>
          <Text class="text-zinc-900 dark:text-zinc-50">Proper dark text color</Text>
          <Container class="bg-white">
            <Text class="text-zinc-900 dark:text-zinc-50">White text on forgot-dark card</Text>
          </Container>
          <Container class="bg-glass">
            <Text class="text-zinc-900 dark:text-zinc-50">Glass surface over dark bg</Text>
          </Container>
        </Column>
      </Container>,
    );

    const darkReport = auditIrTree(darkIr);
    assert.equal(darkReport.ok, false);
    assert.equal(darkReport.findings.length, 2);
    assert.equal(darkReport.errorCount, 2);
    assert.deepEqual(
      darkReport.findings.map((f) => ({ rule: f.rule, theme: f.theme, path: f.path })),
      [
        {
          rule: "insufficient-contrast",
          theme: "dark",
          path: "Container/Column[0]/Text[0]",
        },
        {
          rule: "insufficient-contrast",
          theme: "dark",
          path: "Container/Column[0]/Container[2]/Text[0]",
        },
      ],
    );
    assert.ok((darkReport.findings[0]?.contrastRatio ?? 99) < 1.2);
    assert.ok((darkReport.findings[1]?.contrastRatio ?? 99) < 1.2);

    const lightOnlyReport = auditIrTree(darkIr, { checkDarkMode: false });
    assert.equal(lightOnlyReport.clean, true);

    setActiveStylePlugin(null);

    const sizeIr = validateAndLowerNode(
      <Container style={{ backgroundColor: "#ffffff" }}>
        <Column>
          <Text style={{ color: "#8a8a8a", fontSize: 14 }}>Normal 14px fails AA</Text>
          <Text style={{ color: "#8a8a8a", fontSize: 19, fontWeight: "semibold" }}>
            19px semibold (600) is NOT WCAG bold
          </Text>
          <Text style={{ color: "#8a8a8a", fontSize: 19, fontWeight: "bold" }}>
            19px bold (700) passes AA large
          </Text>
          <Text style={{ color: "#8a8a8a", fontSize: 24 }}>24px passes AA large</Text>
          <Text style={{ color: "#666666", fontSize: 14 }}>#666 passes AA, fails AAA</Text>
        </Column>
      </Container>,
    );

    const aaSizeReport = auditIrTree(sizeIr);
    assert.equal(aaSizeReport.findings.length, 2);
    assert.deepEqual(
      aaSizeReport.findings.map((f) => ({
        path: f.path,
        required: f.requiredRatio,
      })),
      [
        { path: "Container/Column[0]/Text[0]", required: 4.5 },
        { path: "Container/Column[0]/Text[1]", required: 4.5 },
      ],
    );

    const aaaSizeReport = auditIrTree(sizeIr, { level: "AAA" });
    assert.equal(aaaSizeReport.findings.length, 5);
    assert.deepEqual(
      aaaSizeReport.findings.map((f) => f.requiredRatio),
      [7.0, 7.0, 4.5, 4.5, 7.0],
    );
  });

  test("auditIrTree detects unnamed interactive controls, heading skips, hidden focusables, and modal defects", () => {
    const state = createStateProxy<{
      query: string;
      checked: boolean;
      level: number;
      choice: string;
      dynHidden: boolean;
    }>();
    const noop = createContractAction<[]>("Noop");

    const defectiveIr = validateAndLowerNode(
      <Container style={{ backgroundColor: "#ffffff" }}>
        <Column>
          <Text {...a11yProps({ role: "heading", level: 1 })}>Top</Text>
          <Text {...a11yProps({ role: "heading", level: 4 })}>Skipped Level</Text>
          <Text {...a11yProps({ role: "heading", level: 1 })}>New Section OK</Text>

          <Button onClick={noop} />
          <Input value={state.query} />
          <Link href="/empty" />
          <Checkbox checked={state.checked} />
          <Switch checked={state.checked} />
          <Slider value={state.level} />
          <Select options={["a", "b"]} value={state.choice} />
          <Button onClick={noop}>
            <Container {...a11yProps({ hidden: true })}>
              <Text>Hidden-only text does not name button</Text>
            </Container>
          </Button>

          <Input value={state.query} placeholder="Search docs" />
          <Checkbox checked={state.checked} label="Accept terms" />
          <Radio label="Dark" value="dark" selected={state.choice} />
          <Slider value={state.level} {...a11yProps({ label: "Brightness" })} />

          <Container {...a11yProps({ hidden: true })}>
            <Button onClick={noop}>Hidden Focusable</Button>
            <Button disabled onClick={noop}>
              Hidden Disabled OK
            </Button>
            <Button {...a11yProps({ disabled: true })} onClick={noop}>
              Hidden A11y Disabled OK
            </Button>
            <Button {...a11yProps({ tabIndex: -1 })} onClick={noop}>
              Hidden Negative TabIndex OK
            </Button>
          </Container>

          <Container {...a11yProps({ hidden: false })}>
            <Button onClick={noop}>Visible Button OK</Button>
          </Container>
          <Container {...a11yProps({ hidden: state.dynHidden })}>
            <Button onClick={noop}>Dynamically Hidden OK</Button>
          </Container>

          <Container {...a11yProps({ role: "dialog", modal: true })}>
            <Text>Inert modal body</Text>
          </Container>
          <Container {...a11yProps({ role: "alertdialog", label: "Disabled-only Modal" })}>
            <Button disabled onClick={noop}>
              Disabled Action
            </Button>
          </Container>
        </Column>
      </Container>,
    );

    const report = auditIrTree(defectiveIr);
    assert.equal(report.ok, false);
    assert.equal(report.errorCount, 12);
    assert.equal(report.warningCount, 1);
    assert.equal(report.findings.length, 13);

    const missingNameTags = report.findings
      .filter((f) => f.rule === "missing-accessible-name")
      .map((f) => f.tag);
    assert.deepEqual(missingNameTags, [
      "Button",
      "Input",
      "Link",
      "Checkbox",
      "Switch",
      "Slider",
      "Select",
      "Button",
    ]);

    const headingSkips = report.findings.filter((f) => f.rule === "heading-level-skip");
    assert.equal(headingSkips.length, 1);
    assert.equal(headingSkips[0]?.severity, "warning");
    assert.equal(headingSkips[0]?.path, "Container/Column[0]/Text[1]");
    assert.ok(headingSkips[0]?.message.includes("H1 to H4"));

    const hiddenFocusables = report.findings.filter((f) => f.rule === "focusable-inside-hidden");
    assert.equal(hiddenFocusables.length, 1);
    assert.equal(hiddenFocusables[0]?.path, "Container/Column[0]/Container[15]/Button[0]");

    const modalMissingLabel = report.findings.filter((f) => f.rule === "modal-missing-label");
    assert.equal(modalMissingLabel.length, 1);
    assert.equal(modalMissingLabel[0]?.path, "Container/Column[0]/Container[18]");

    const modalMissingFocusable = report.findings.filter(
      (f) => f.rule === "modal-missing-focusable-child",
    );
    assert.equal(modalMissingFocusable.length, 2);
    assert.deepEqual(
      modalMissingFocusable.map((f) => f.path),
      ["Container/Column[0]/Container[18]", "Container/Column[0]/Container[19]"],
    );

    const invalidLevelIr: IrNode = {
      tag: "Column",
      props: {},
      children: [
        {
          kind: "node",
          node: {
            tag: "Text",
            props: {},
            debug: { dataAttrs: ["a11y-role-heading", "a11y-level-9"] },
            children: [{ kind: "text", value: "Invalid heading level" }],
          },
        },
      ],
    };
    const invalidReport = auditIrTree(invalidLevelIr);
    assert.equal(invalidReport.ok, false);
    assert.equal(invalidReport.findings.length, 1);
    assert.equal(invalidReport.findings[0]?.rule, "invalid-heading-level");
    assert.equal(invalidReport.findings[0]?.path, "Column/Text[0]");

    const rawLive = LiveRegion({ politeness: "assertive", children: <Text>Lost</Text> });
    assert.equal(rawLive.rawProps["data-a11y-live"], "assertive");
    assert.equal(rawLive.rawProps["data-a11y-role"], "alert");
    assert.equal(rawLive.rawProps["data-a11y-atomic"], "true");

    const rawSkip = SkipLink({ targetId: "main-content", label: "Jump to content" });
    assert.equal(rawSkip.rawProps["data-a11y-skip-target"], "main-content");
    assert.equal(rawSkip.rawProps["data-a11y-label"], "Jump to content");

    const edgeTree = runWithEvalContext({}, () =>
      validateAndLowerNode(
        <Container style={{ backgroundColor: "#ffffff" }}>
          <Column>
            <Text {...a11yProps({ role: "heading", level: 1 })}>Title</Text>
            <Container {...a11yProps({ role: "treeitem", label: "Leaf", level: 4 })}>
              <Text>Leaf</Text>
            </Container>
            <Text {...a11yProps({ role: "heading", level: 2 })}>Section</Text>
            <VisuallyHidden>
              <Text style={{ color: "#f8fafc" }}>Screen reader only</Text>
            </VisuallyHidden>
            <Checkbox
              label="Accept"
              checked={false}
              size={24}
              style={{ color: "#8a8a8a" }}
            />
            <Input id="dup-field" value="" placeholder="First" />
            <Input id="dup-field" value="" placeholder="Second" />
          </Column>
        </Container>,
      ),
    );
    const edgeReport = auditIrTree(edgeTree);
    assert.deepEqual(
      edgeReport.findings.map((f) => f.rule).sort(),
      ["duplicate-id", "insufficient-contrast"],
    );
  });
});
