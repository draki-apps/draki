/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  Button,
  Checkbox,
  Column,
  Container,
  Input,
  Link,
  Row,
  Slider,
  StaticEvalError,
  Text,
  clearStylePluginCache,
  createContractAction,
  createStateProxy,
  getActiveStylePlugin,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type CompiledStyleRule,
  type IrNode,
  type RawHNode,
  type StylePlugin,
} from "@draki/core";
import {
  Landmark,
  LiveRegion,
  a11y,
  a11yProps,
  auditIrTree,
  compositeOver,
  contrastRatio,
  relativeLuminance,
  type A11yAuditReport,
} from "../src/index.ts";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const FEATURE_PATH = resolve(__dirname, "../../../tests/bdd/features/12_a11y_plugin.feature");

function makeTestStylePlugin(): StylePlugin {
  const table: Record<string, { property: string; value: string }> = {
    "bg-white": { property: "background-color", value: "#ffffff" },
    "bg-zinc-950": { property: "background-color", value: "#09090b" },
    "text-zinc-900": { property: "color", value: "#18181b" },
    "text-zinc-50": { property: "color", value: "#fafafa" },
  };
  return {
    name: "bdd-a11y-style-plugin",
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

interface A11yBddWorld {
  savedStylePlugin: StylePlugin | null;
  viewAttrs?: Record<string, unknown>;
  nodeA11yAttrs?: {
    window: Record<string, unknown>;
    heading: Record<string, unknown>;
    checkbox: Record<string, unknown>;
    slider: Record<string, unknown>;
    button: Record<string, unknown>;
  };
  rawTree?: RawHNode;
  loweredTree?: IrNode;
  liveRegionIr?: IrNode;
  defectiveIr?: IrNode;
  darkDefectiveIr?: IrNode;
  auditReport?: A11yAuditReport;
  darkAuditReport?: A11yAuditReport;
}

function executeStep(world: A11yBddWorld, step: BddStep): void {
  switch (step.text) {
    case "a Draki view annotated with a11yProps roles, labels, states, bounds, and heading levels": {
      world.viewAttrs = a11yProps({
        role: "heading",
        label: "Settings",
        level: 2,
        checked: "mixed",
        live: "polite",
        tabIndex: 0,
      });
      assert.equal(world.viewAttrs["data-a11y-role"], "heading");
      assert.equal(world.viewAttrs["data-a11y-role-heading"], true);
      assert.equal(world.viewAttrs["data-a11y-label"], "Settings");
      assert.equal(world.viewAttrs["data-a11y-level"], "2");
      assert.equal(world.viewAttrs["data-a11y-level-2"], true);
      assert.equal(world.viewAttrs["data-a11y-checked"], "mixed");
      assert.equal(world.viewAttrs["data-a11y-live"], "polite");
      assert.equal(world.viewAttrs["data-a11y-tabindex"], "0");
      assert.equal(world.viewAttrs["data-a11y-tabindex-focusable"], true);
      return;
    }

    case "an A11yTree containing window, main landmark, heading, checkbox, slider, and button nodes": {
      const state = createStateProxy<{ checked: boolean; level: number }>();
      const windowAttrs = a11yProps({ role: "window", label: "Draki" });
      const headingAttrs = a11yProps({ role: "heading", level: 2 });
      const checkboxAttrs = a11yProps({ checked: "mixed" });
      const sliderAttrs = a11yProps({ role: "slider", label: "Volume" });
      const buttonAttrs = a11yProps({ role: "button", label: "Save", live: "polite", tabIndex: 0 });
      world.nodeA11yAttrs = {
        window: windowAttrs,
        heading: headingAttrs,
        checkbox: checkboxAttrs,
        slider: sliderAttrs,
        button: buttonAttrs,
      };
      world.rawTree = (
        <Container {...windowAttrs}>
          <Landmark as="main" label="Workspace">
            <Text {...headingAttrs}>Settings</Text>
            <Checkbox label="Select All" checked={state.checked} {...checkboxAttrs} />
            <Slider value={state.level} {...sliderAttrs} />
            <Button {...buttonAttrs}>Save</Button>
          </Landmark>
        </Container>
      );
      return;
    }

    case "the semantic tree is converted via to_accesskit_update": {
      assert.ok(world.rawTree && world.nodeA11yAttrs, "annotated JSX tree must be prepared");
      world.loweredTree = validateAndLowerNode(world.rawTree);
      // TypeScript coverage stops at static data-a11y-* attributes on the lowered IR.
      // It does not call the Rust `to_accesskit_update` bridge.
      assert.equal(world.nodeA11yAttrs.window["data-a11y-role"], "window");
      assert.equal(world.nodeA11yAttrs.window["data-a11y-label"], "Draki");
      assert.equal(world.nodeA11yAttrs.heading["data-a11y-role"], "heading");
      assert.equal(world.nodeA11yAttrs.heading["data-a11y-level"], "2");
      assert.equal(world.nodeA11yAttrs.checkbox["data-a11y-checked"], "mixed");
      assert.equal(world.nodeA11yAttrs.slider["data-a11y-role"], "slider");
      assert.equal(world.nodeA11yAttrs.slider["data-a11y-label"], "Volume");
      assert.equal(world.nodeA11yAttrs.button["data-a11y-role"], "button");
      assert.equal(world.nodeA11yAttrs.button["data-a11y-label"], "Save");
      assert.equal(world.nodeA11yAttrs.button["data-a11y-live"], "polite");
      assert.equal(world.nodeA11yAttrs.button["data-a11y-tabindex"], "0");
      return;
    }

    case "the resulting accesskit::TreeUpdate contains TreeInfo with root and toolkit metadata": {
      // TS checks the lowered data-a11y-* markers only, not an accesskit::TreeUpdate value.
      const root = world.loweredTree!;
      const rootAttrs = new Set(root.debug?.dataAttrs ?? []);
      assert.ok(rootAttrs.has("a11y-role"), "root missing data-a11y-role");
      assert.ok(rootAttrs.has("a11y-role-window"), "root missing window role marker");
      assert.ok(rootAttrs.has("a11y-label"), "root missing data-a11y-label");

      const landmarkChild = root.children[0];
      assert.equal(landmarkChild?.kind, "node");
      const landmarkAttrs = new Set(landmarkChild.node.debug?.dataAttrs ?? []);
      assert.ok(landmarkAttrs.has("a11y-role"), "landmark missing data-a11y-role");
      assert.ok(landmarkAttrs.has("a11y-role-main"), "landmark missing main role marker");
      assert.ok(landmarkAttrs.has("a11y-label"), "landmark missing data-a11y-label");
      return;
    }

    case "every reachable node maps to its corresponding accesskit::Role, Toggled, Live, Rect, and zero-based level": {
      // TS asserts the static data-a11y-* role/state markers, not AccessKit Role/Toggled/Rect values.
      const landmarkChild = world.loweredTree!.children[0];
      assert.equal(landmarkChild?.kind, "node");
      const children = landmarkChild.node.children;
      assert.equal(children.length, 4);

      const [heading, checkbox, slider, button] = children;
      assert.equal(heading?.kind, "node");
      assert.equal(checkbox?.kind, "node");
      assert.equal(slider?.kind, "node");
      assert.equal(button?.kind, "node");

      const headingAttrs = new Set(heading.node.debug?.dataAttrs ?? []);
      assert.equal(heading.node.tag, "Text");
      assert.ok(headingAttrs.has("a11y-role-heading"), "heading missing a11y-role-heading");
      assert.ok(headingAttrs.has("a11y-level"), "heading missing a11y-level");
      assert.ok(headingAttrs.has("a11y-level-2"), "heading missing a11y-level-2");

      const checkboxAttrs = new Set(checkbox.node.debug?.dataAttrs ?? []);
      assert.equal(checkbox.node.tag, "Checkbox");
      assert.ok(checkboxAttrs.has("a11y-checked"), "checkbox missing a11y-checked");

      const sliderAttrs = new Set(slider.node.debug?.dataAttrs ?? []);
      assert.equal(slider.node.tag, "Slider");
      assert.ok(sliderAttrs.has("a11y-role-slider"), "slider missing a11y-role-slider");
      assert.ok(sliderAttrs.has("a11y-label"), "slider missing a11y-label");

      const buttonAttrs = new Set(button.node.debug?.dataAttrs ?? []);
      assert.equal(button.node.tag, "Button");
      assert.ok(buttonAttrs.has("a11y-role-button"), "button missing a11y-role-button");
      assert.ok(buttonAttrs.has("a11y-label"), "button missing a11y-label");
      assert.ok(buttonAttrs.has("a11y-live"), "button missing a11y-live");
      assert.ok(buttonAttrs.has("a11y-tabindex"), "button missing a11y-tabindex");
      assert.ok(buttonAttrs.has("a11y-tabindex-focusable"), "button missing a11y-tabindex-focusable");
      return;
    }

    case "a11yProps rejects invalid heading levels outside 1..=6, empty roles, and blank labels with StaticEvalError": {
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
      return;
    }

    case "an A11yPlugin registered on AppLifecycle across desktop and WASM targets": {
      // Validate strict compile-time rejection for invalid announcer calls.
      assert.throws(
        () => a11y.announce("   "),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes("a11y.announce(message)"),
      );
      assert.throws(
        () => a11y.announce("Muted", "off" as "polite"),
        (err: unknown) =>
          err instanceof StaticEvalError && err.message.includes('"polite" or "assertive"'),
      );
      return;
    }

    case "polite and assertive announcements are dispatched via a11y.announce or SystemEvent::Plugin commands": {
      world.liveRegionIr = runWithEvalContext({}, () => {
        const [statusMsg] = useUiState("Saved", "statusMsg");
        const [reduced] = useUiState(true, "reduced");
        return validateAndLowerNode(
          <Column>
            <LiveRegion politeness="polite">
              <Text>Polite status</Text>
            </LiveRegion>
            <LiveRegion politeness="assertive">
              <Text>Assertive alert</Text>
            </LiveRegion>
            <Row>
              <Button onClick={a11y.announce("Saved", "polite")}>Polite</Button>
              <Button onClick={a11y.announce(statusMsg, "assertive")}>Assertive</Button>
              <Button onClick={a11y.setReducedMotion(reduced)}>Reduced</Button>
              <Button onClick={a11y.setHighContrast(true)}>Contrast</Button>
            </Row>
          </Column>,
        );
      });
      return;
    }

    case "the bounded announcement history preserves the newest records without exceeding capacity": {
      const row = world.liveRegionIr!.children[2];
      assert.equal(row?.kind, "node");
      const politeBtn = row.node.children[0];
      const assertiveBtn = row.node.children[1];
      assert.equal(politeBtn?.kind, "node");
      assert.equal(assertiveBtn?.kind, "node");
      assert.deepEqual(politeBtn.node.props.on_press, {
        kind: "local_action",
        ops: [
          {
            op: "plugin_effect",
            plugin: "a11y",
            command: "announce",
            args: [
              { kind: "string", value: "Saved" },
              { kind: "string", value: "polite" },
            ],
          },
        ],
      });
      assert.deepEqual(assertiveBtn.node.props.on_press, {
        kind: "local_action",
        ops: [
          {
            op: "plugin_effect",
            plugin: "a11y",
            command: "announce",
            args: [
              { kind: "state", field: "status_msg" },
              { kind: "string", value: "assertive" },
            ],
          },
        ],
      });
      return;
    }

    case "A11yEvent::Announcement is delivered to both A11yEventListener and AppHandle PluginEvent commands": {
      const politeLive = world.liveRegionIr!.children[0];
      const assertiveLive = world.liveRegionIr!.children[1];
      assert.equal(politeLive?.kind, "node");
      assert.equal(assertiveLive?.kind, "node");
      assert.ok(politeLive.node.debug?.dataAttrs?.includes("a11y-role-status"));
      assert.ok(politeLive.node.debug?.dataAttrs?.includes("a11y-live"));
      assert.ok(assertiveLive.node.debug?.dataAttrs?.includes("a11y-role-alert"));
      assert.ok(assertiveLive.node.debug?.dataAttrs?.includes("a11y-atomic"));
      return;
    }

    case "reduced_motion and high_contrast preference updates propagate to the backend and listeners": {
      const row = world.liveRegionIr!.children[2];
      assert.equal(row?.kind, "node");
      const rmBtn = row.node.children[2];
      const hcBtn = row.node.children[3];
      assert.equal(rmBtn?.kind, "node");
      assert.equal(hcBtn?.kind, "node");
      assert.deepEqual(rmBtn.node.props.on_press, {
        kind: "local_action",
        ops: [
          {
            op: "plugin_effect",
            plugin: "a11y",
            command: "set_reduced_motion",
            args: [{ kind: "state", field: "reduced" }],
          },
        ],
      });
      assert.deepEqual(hcBtn.node.props.on_press, {
        kind: "local_action",
        ops: [
          {
            op: "plugin_effect",
            plugin: "a11y",
            command: "set_high_contrast",
            args: [{ kind: "boolean", value: true }],
          },
        ],
      });
      return;
    }

    case "a Rust A11yTree and a lowered TypeScript IrNode tree containing accessibility defects": {
      const state = createStateProxy<{ query: string }>();
      const noop = createContractAction<[]>("Noop");

      // Light-mode tree covering contrast, unnamed interactive control, heading skip, invalid heading,
      // focusable inside hidden, duplicate IDs, and unlabeled + empty modal.
      const baseDefective = validateAndLowerNode(
        <Container style={{ backgroundColor: "#ffffff" }}>
          <Column>
            <Text {...a11yProps({ role: "heading", level: 1 })}>Top</Text>
            <Text {...a11yProps({ role: "heading", level: 4 })}>Skipped</Text>
            <Text style={{ color: "#aaaaaa", fontSize: 14 }}>Low Contrast</Text>
            <Button onClick={noop} />
            <Link href="/empty" />
            <Input id="dup-id" value={state.query} placeholder="First" />
            <Input id="dup-id" value={state.query} placeholder="Second" />
            <Container {...a11yProps({ hidden: true })}>
              <Button onClick={noop}>Hidden Focusable</Button>
            </Container>
            <Container {...a11yProps({ role: "dialog", modal: true })}>
              <Text>Empty Modal</Text>
            </Container>
          </Column>
        </Container>,
      );
      // Append an IR node with an invalid heading level marker (level 9) to verify auditIrTree detects it.
      const col = baseDefective.children[0];
      assert.equal(col?.kind, "node");
      col.node.children.push({
        kind: "node",
        node: {
          tag: "Text",
          props: {},
          debug: { dataAttrs: ["a11y-role-heading", "a11y-level-9"] },
          children: [{ kind: "text", value: "Invalid heading" }],
        },
      });
      world.defectiveIr = baseDefective;

      // Dark-mode tree missing dark:text-zinc-50 on dark:bg-zinc-950
      setActiveStylePlugin(makeTestStylePlugin());
      try {
        world.darkDefectiveIr = validateAndLowerNode(
          <Container class="bg-white dark:bg-zinc-950">
            <Text class="text-zinc-900">Unreadable in dark mode</Text>
          </Container>,
        );
      } finally {
        setActiveStylePlugin(null);
        clearStylePluginCache();
      }
      return;
    }

    case "audit_tree and auditIrTree evaluate the trees": {
      world.auditReport = auditIrTree(world.defectiveIr!);
      world.darkAuditReport = auditIrTree(world.darkDefectiveIr!);
      return;
    }

    case "exact WCAG 2.1 relative luminance and alpha-composited contrast ratios flag light and dark pairs below 4.5:1 AA": {
      assert.equal(relativeLuminance({ r: 0, g: 0, b: 0 }), 0);
      assert.equal(relativeLuminance({ r: 255, g: 255, b: 255 }), 1);
      assert.ok(
        Math.abs(contrastRatio({ r: 0, g: 0, b: 0, a: 1 }, { r: 255, g: 255, b: 255, a: 1 }) - 21) <
          1e-9,
      );
      assert.ok(contrastRatio({ r: 0x76, g: 0x76, b: 0x76 }, { r: 255, g: 255, b: 255 }) >= 4.5);
      assert.ok(contrastRatio({ r: 0x77, g: 0x77, b: 0x77 }, { r: 255, g: 255, b: 255 }) < 4.5);
      const composited = compositeOver(
        { r: 0, g: 0, b: 0, a: 0.5 },
        { r: 255, g: 255, b: 255, a: 1 },
      );
      assert.ok(Math.abs(composited.r - 127.5) <= 1);

      assert.ok(
        world.auditReport!.findings.some(
          (f) => f.rule === "insufficient-contrast" && f.theme === "light",
        ),
        "expected light-mode contrast finding",
      );
      assert.ok(
        world.darkAuditReport!.findings.some(
          (f) => f.rule === "insufficient-contrast" && f.theme === "dark",
        ),
        "expected dark-mode contrast finding",
      );
      return;
    }

    case "interactive controls missing accessible names, heading skips (H1 to H4), invalid heading levels, focusable controls inside hidden subtrees, duplicate IDs, and unlabeled or empty modals are reported": {
      const rules = new Set(world.auditReport!.findings.map((f) => f.rule));
      for (const expectedRule of [
        "missing-accessible-name",
        "heading-level-skip",
        "invalid-heading-level",
        "focusable-inside-hidden",
        "duplicate-id",
        "modal-missing-label",
        "modal-missing-focusable-child",
      ]) {
        assert.ok(
          rules.has(expectedRule as never),
          `expected auditIrTree rule "${expectedRule}", got [${[...rules].join(", ")}]`,
        );
      }
      return;
    }

    case "a compliant accessible tree passes both Rust and TypeScript audits with zero findings": {
      // This TypeScript step runs auditIrTree only. The Rust audit_tree path is covered separately.
      const cleanIr = validateAndLowerNode(
        <Container style={{ backgroundColor: "#ffffff" }}>
          <Column>
            <Landmark as="main" label="Workspace">
              <Text {...a11yProps({ role: "heading", level: 1 })} style={{ color: "#111111" }}>
                Dashboard
              </Text>
              <Text {...a11yProps({ role: "heading", level: 2 })} style={{ color: "#111111" }}>
                Summary
              </Text>
              <Button style={{ color: "#111111" }}>Save</Button>
            </Landmark>
            <Container {...a11yProps({ role: "dialog", modal: true, label: "Confirm" })}>
              <Button style={{ color: "#111111" }}>Close</Button>
            </Container>
          </Column>
        </Container>,
      );
      const cleanReport = auditIrTree(cleanIr);
      assert.equal(cleanReport.clean, true, `unexpected findings: ${JSON.stringify(cleanReport.findings)}`);
      assert.equal(cleanReport.findings.length, 0);
      return;
    }

    default:
      throw new Error(`Unmatched TypeScript BDD step on line ${step.line}: ${step.text}`);
  }
}

defineFeatureSuite<A11yBddWorld>(
  FEATURE_PATH,
  () => {
    const savedStylePlugin = getActiveStylePlugin();
    setActiveStylePlugin(null);
    return { savedStylePlugin };
  },
  executeStep,
  (world) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
  },
  { tag: "ts" },
);
