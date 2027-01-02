/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  Container,
  Input,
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
  FocusTrap,
  LiveRegion,
  a11y,
  a11yProps,
  auditIrTree,
  resolveRovingFocusIndex,
  rovingItemProps,
  useFocusTrapShortcuts,
  useRovingKeyboardNav,
} from "../src/index.ts";

const TEST_APP_DIR = join(tmpdir(), "draki-a11y-unit", "app");
const TEST_OUT_DIR = join(tmpdir(), "draki-a11y-unit", "out");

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

describe("@draki/a11y edge-case hardening", () => {
  test("empty roving groups skip navigation/selection bindings while keeping Escape dismissal active", () => {
    const { shortcuts } = runWithEvalContext({}, (ctx) => {
      const [idx, setIdx] = useUiState(0, "idx");
      const [open, setOpen] = useUiState(true, "open");

      useRovingKeyboardNav({
        orientation: "both",
        itemCount: 0,
        onNext: setIdx.inc(),
        onPrevious: setIdx.dec(),
        onFirst: setIdx(0),
        onLast: setIdx(0),
        onSelect: setOpen(false),
        onDismiss: setOpen(false),
        when: open,
        escapeAllowInInput: false,
      });

      return {
        ir: validateAndLowerNode(<Text>{idx}</Text>),
        shortcuts: ctx.localStates.shortcuts,
      };
    });

    // Only Escape is registered when itemCount === 0, and escapeAllowInInput={false} is respected.
    assert.equal(shortcuts.length, 1);
    assert.equal(shortcuts[0]?.keys.key, "Escape");
    assert.equal(Boolean(shortcuts[0]?.allow_in_input), false);

    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          useRovingKeyboardNav({
            itemCount: -1,
            onNext: a11y.cycleFocusNext(),
          }),
        ),
      (err: unknown) => err instanceof StaticEvalError && /non-negative safe integer/.test(err.message),
    );
  });

  test("resolveRovingFocusIndex and rovingItemProps handle empty groups, all-disabled groups, and dynamic disabled toggles", () => {
    // Empty and all-disabled groups resolve to -1
    assert.equal(resolveRovingFocusIndex([], 0, "current"), -1);
    assert.equal(resolveRovingFocusIndex([], 0, "next"), -1);
    assert.equal(
      resolveRovingFocusIndex([{ disabled: true }, { disabled: true }], 0, "next"),
      -1,
    );

    // Dynamic disable toggle on currently active item (index 1 disabled -> moves cleanly to index 2)
    const items = [
      { disabled: false },
      { disabled: true },
      { disabled: false },
      { disabled: true },
    ];
    assert.equal(resolveRovingFocusIndex(items, 1, "current"), 2);
    assert.equal(resolveRovingFocusIndex(items, 1, "next"), 2);
    assert.equal(resolveRovingFocusIndex(items, 1, "previous"), 0);
    // Wrapping from index 2 skips disabled index 3 -> wraps to index 0
    assert.equal(resolveRovingFocusIndex(items, 2, "next", { loop: true }), 0);
    assert.equal(resolveRovingFocusIndex(items, 2, "next", { loop: false }), 2);
    // When trailing active item becomes disabled and loop=false, clamps backward to index 2
    assert.equal(resolveRovingFocusIndex(items, 3, "current"), 2);
    assert.equal(resolveRovingFocusIndex(items, 3, "next", { loop: false }), 2);

    // rovingItemProps enforces tabIndex=-1 on inactive or statically disabled items
    const activeAttrs = rovingItemProps({
      active: true,
      role: "option",
      label: "First Option",
      selected: true,
    });
    assert.equal(activeAttrs["data-a11y-tabindex"], "0");
    assert.equal(activeAttrs["data-a11y-tabindex-focusable"], true);
    assert.equal(activeAttrs["data-a11y-role"], "option");

    const disabledActiveAttrs = rovingItemProps({
      active: true,
      disabled: true,
      role: "option",
      label: "Disabled Option",
    });
    assert.equal(disabledActiveAttrs["data-a11y-tabindex"], "-1");
    assert.equal(disabledActiveAttrs["data-a11y-tabindex-negative"], true);
    assert.equal(disabledActiveAttrs["data-a11y-disabled"], "true");
  });

  test("dynamic disabled toggles and Escape allowInInput controls compile cleanly across GPUI and Iced", () => {
    const { ir, shortcuts, decls } = runWithEvalContext({}, (ctx) => {
      const [trapOpen, setTrapOpen] = useUiState(true, "trapOpen");
      const [trapDisabled] = useUiState(false, "trapDisabled");
      const [listDisabled] = useUiState(false, "listDisabled");
      const [cursor, setCursor] = useUiState(0, "cursor");
      const [query, setQuery] = useUiState("", "query");
      const [loading] = useUiState(true, "loading");

      // Static disabled={true} skips registration completely
      useFocusTrapShortcuts({
        when: trapOpen,
        disabled: true,
        onEscape: setTrapOpen(false),
        trapTab: true,
      });
      useRovingKeyboardNav({
        disabled: true,
        onNext: setCursor.inc(),
      });

      // Dynamic symbolic `disabled` combines with `when` (`trapOpen && !listDisabled`)
      useRovingKeyboardNav({
        orientation: "vertical",
        itemCount: 3,
        when: trapOpen,
        disabled: listDisabled,
        onNext: setCursor.inc(),
        onPrevious: setCursor.dec(),
        onDismiss: setTrapOpen(false),
        escapeAllowInInput: false,
      });

      const root = validateAndLowerNode(
        <Column>
          <FocusTrap
            id="search-modal"
            active={trapOpen}
            disabled={trapDisabled}
            modal
            label="Command Palette"
            onEscape={setTrapOpen(false)}
            escapeAllowInInput={false}
            trapTab
          >
            <Column>
              <Input value={query} onInput={setQuery} placeholder="Type a command..." />
              <Button onClick={setTrapOpen(false)}>Close ({cursor})</Button>
            </Column>
          </FocusTrap>
          <LiveRegion
            id="stream-log"
            politeness="polite"
            role="log"
            busy={loading}
            relevant="additions text"
            label="Stream Updates"
          >
            <Text>Streaming response...</Text>
          </LiveRegion>
        </Column>,
      );

      return {
        ir: root,
        shortcuts: ctx.localStates.shortcuts,
        decls: ctx.localStates.decls,
      };
    });

    // Dynamic `disabled` produced compound `op_call` (`and(..., not(...))`) guards on shortcuts
    assert.equal(shortcuts.length, 6);
    for (const sc of shortcuts) {
      assert.equal(sc.when?.kind, "expr");
    }
    const escapeShortcuts = shortcuts.filter((s) => s.keys.key === "Escape");
    assert.equal(escapeShortcuts.length, 2);
    assert.ok(escapeShortcuts.every((s) => !s.allow_in_input));

    // Both GPUI and Iced compile the dynamic `when && !disabled` guards into valid Rust
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: decls,
      shortcuts,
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
    assert.ok(gpuiRust.includes("trap_disabled"));
    assert.ok(icedRust.includes("trap_disabled"));
    assert.ok(gpuiRust.includes("list_disabled"));
    assert.ok(icedRust.includes("list_disabled"));
  });

  test("screen-reader roles, i32 tabIndex bounds, relationship IDs, and expanded interactive role audits validate strictly", () => {
    // Multi-token or malformed role strings are rejected
    assert.throws(
      () => a11yProps({ role: "button link" }),
      (err: unknown) => err instanceof StaticEvalError && err.prop === "data-a11y-role",
    );
    assert.throws(
      () => a11yProps({ role: "123" }),
      (err: unknown) => err instanceof StaticEvalError && err.prop === "data-a11y-role",
    );

    // 32-bit i32 tabIndex overflow is rejected at compile time
    assert.throws(
      () => a11yProps({ tabIndex: 2_147_483_648 }),
      (err: unknown) => err instanceof StaticEvalError && err.prop === "data-a11y-tabindex",
    );
    assert.throws(
      () => a11yProps({ tabIndex: -2_147_483_649 }),
      (err: unknown) => err instanceof StaticEvalError && err.prop === "data-a11y-tabindex",
    );

    // Static trap/focus IDs with whitespace, '#', or leading JSON chars are rejected
    assert.throws(() => a11y.pushFocusTrap("modal 1"), StaticEvalError);
    assert.throws(() => a11y.focusNode("#raw-hash"), StaticEvalError);
    assert.throws(() => a11y.focusNode('{"id":"x"}'), StaticEvalError);
    assert.throws(() => a11y.announce("bad\u0000msg"), StaticEvalError);

    // Invalid boolean props on FocusTrap / LiveRegion / SkipLink fail fast
    assert.throws(
      // @ts-expect-error intentional invalid boolean check
      () => FocusTrap({ modal: "yes" }),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "FocusTrap" && err.prop === "modal",
    );
    assert.throws(
      // @ts-expect-error intentional invalid boolean check
      () => LiveRegion({ atomic: "true" }),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "LiveRegion" && err.prop === "atomic",
    );
    assert.throws(
      // @ts-expect-error intentional invalid relevant token check
      () => LiveRegion({ relevant: "everything" }),
      (err: unknown) => err instanceof StaticEvalError && err.tag === "LiveRegion" && err.prop === "relevant",
    );

    // Relationship attributes normalize whitespace and reject '#'
    const rel = a11yProps({
      role: "combobox",
      labelledBy: "  title-1   title-2 ",
      describedBy: "desc-1",
      controls: "popup-list",
      busy: false,
    });
    assert.equal(rel["data-a11y-labelledby"], "title-1 title-2");
    assert.equal(rel["data-a11y-describedby"], "desc-1");
    assert.equal(rel["data-a11y-controls"], "popup-list");
    assert.equal(rel["data-a11y-busy"], "false");
    assert.throws(() => a11yProps({ labelledBy: "#bad" }), StaticEvalError);

    // Expanded interactive ARIA roles (option, menuitemcheckbox, combobox, searchbox, spinbutton)
    // are audited for accessible names, while labelledBy satisfies modal/widget naming.
    const unnamedOptionTree = validateAndLowerNode(
      <Column>
        <Container {...a11yProps({ role: "option" })} />
        <Container {...a11yProps({ role: "menuitemcheckbox", checked: true })} />
        <Container {...a11yProps({ role: "dialog", modal: true, labelledBy: "dlg-title" })}>
          <Text data-a11y-id="dlg-title">Dialog Title</Text>
          <Button>Confirm</Button>
        </Container>
      </Column>,
    );
    const audit = auditIrTree(unnamedOptionTree);
    assert.equal(audit.errorCount, 2);
    assert.deepEqual(
      audit.findings.map((f) => ({ rule: f.rule, path: f.path })),
      [
        { rule: "missing-accessible-name", path: "Column/Container[0]" },
        { rule: "missing-accessible-name", path: "Column/Container[1]" },
      ],
    );
  });
});
