/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  Container,
  DEFAULT_ENGINE_CAPABILITIES,
  DYNAMIC_STYLE_PROP_MAP,
  For,
  Input,
  Markdown,
  MouseArea,
  Row,
  Show,
  StaticEvalError,
  Text,
  TextEditor,
  batch,
  collectDevToolsManifest,
  createContractAction,
  createStateProxy,
  evaluatePageFile,
  renderIrToXml,
  runWithEvalContext,
  structSchema,
  useEngine,
  useMarkdown,
  useShortcut,
  useTextEditor,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  withStylePlugin,
  type EngineEmitHelpers,
  type IrNode,
  type LocalStateDecl,
  type StrInput,
} from "../src/index.ts";
import { resetLambdaVarCounter, toIrExpr } from "../src/ops.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";
import {
  VirtualGrid,
  VirtualList,
  VirtualTable,
  useVirtualizer,
} from "../../virtual/src/index.ts";
import { emitOnMeasureItemCallback, readVirtualSpec } from "../../virtual/src/emit_shared.ts";

const expectStaticEvalError =
  (pattern: RegExp) =>
  (err: unknown): boolean =>
    err instanceof StaticEvalError && pattern.test(err.message);

function findNodes(node: IrNode, predicate: (n: IrNode) => boolean, out: IrNode[] = []): IrNode[] {
  if (predicate(node)) out.push(node);
  for (const child of node.children) {
    if (child.kind === "node") findNodes(child.node, predicate, out);
  }
  for (const val of Object.values(node.props)) {
    if (val.kind === "node") findNodes(val.node, predicate, out);
  }
  return out;
}

describe("@draki/core advanced features: keyed <For>, struct/struct-list useUiState, dynamic inline styles, engine capabilities", () => {
  test("keyed <For key={...}> & list.each(..., { key }) lower key_expr and scope per-item useUiState with scoped_by_key", () => {
    function KeyedRow({ label }: { label: StrInput }) {
      const [expanded, setExpanded] = useUiState(false, "expanded");
      const [score, setScore] = useUiState(0, "score");
      const [note, setNote] = useUiState("", "note");
      const [tags, setTags] = useUiState(["init"] as const, "tags");
      return (
        <Column data-expanded={expanded}>
          <Button onClick={setExpanded.toggle}>{label}</Button>
          <Button onClick={setScore.inc(3)}>Inc</Button>
          <Input value={note} onChange={setNote} />
          <Button onClick={setNote.format("item: {}")}>Fmt</Button>
          <Button onClick={batch(setTags.push(note), setTags.removeAt(0), setTags.clear)}>
            Tags
          </Button>
          <Show when={expanded}>
            <Text>{note}</Text>
            <Text>{note.toUpper()}</Text>
          </Show>
        </Column>
      );
    }

    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      const [todos] = useUiState(
        [
          { id: 1, title: "Alpha", done: false },
          { id: 2, title: "Beta", done: true },
        ],
        "todos",
      );
      const root = validateAndLowerNode(
        <Column>
          <For each={todos} key={(item) => item.id}>
            {(item) => <KeyedRow label={item.title} />}
          </For>
        </Column>,
      );
      return { ir: root, decls: localStates.decls };
    });

    const expectedKey = { kind: "loop_item" as const, var_name: "item", path: ["id"] };

    const forNode = findNodes(ir, (n) => n.tag === "For")[0]!;
    assert.deepEqual(forNode.props.key_expr, expectedKey);

    // Per-item decls are tagged with scoped_by_key (and NOT scoped_by_index).
    const expandedDecl = decls.find((d) => d.id === "expanded");
    assert.deepEqual(expandedDecl, {
      id: "expanded",
      kind: "bool",
      initial: false,
      scoped_by_key: true,
    });
    const scoreDecl = decls.find((d) => d.id === "score");
    assert.deepEqual(scoreDecl, {
      id: "score",
      kind: "int",
      initial: 0,
      scoped_by_key: true,
    });
    const noteDecl = decls.find((d) => d.id === "note");
    assert.deepEqual(noteDecl, {
      id: "note",
      kind: "string",
      initial: "",
      scoped_by_key: true,
    });
    const tagsDecl = decls.find((d) => d.id === "tags");
    assert.deepEqual(tagsDecl, {
      id: "tags",
      kind: "string_list",
      initial: ["init"],
      scoped_by_key: true,
    });

    // Ops, bindings, setters, attrs, children, and expressions preserve key_expr.
    const buttons = findNodes(ir, (n) => n.tag === "Button");
    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "toggle", field: "expanded", key_expr: expectedKey }],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "inc", field: "score", by: 3, key_expr: expectedKey }],
    });
    assert.deepEqual(buttons[2]?.props.on_press, {
      kind: "local_setter",
      field: "note",
      valueKind: "string",
      formatTemplate: "item: {}",
      key_expr: expectedKey,
    });
    assert.deepEqual(buttons[3]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "push_from",
          field: "tags",
          source_field: "note",
          trim: true,
          skip_empty: true,
          key_expr: expectedKey,
          source_key_expr: expectedKey,
        },
        {
          op: "remove_at",
          field: "tags",
          index_literal: 0,
          key_expr: expectedKey,
        },
        {
          op: "clear_list",
          field: "tags",
          key_expr: expectedKey,
        },
      ],
    });

    const inputNode = findNodes(ir, (n) => n.tag === "Input")[0]!;
    assert.deepEqual(inputNode.props.value, {
      kind: "state",
      path: ["note"],
      source: "ui",
      key_expr: expectedKey,
    });
    assert.deepEqual(inputNode.props.on_change, {
      kind: "local_setter",
      field: "note",
      valueKind: "string",
      key_expr: expectedKey,
    });

    const rowCol = findNodes(ir, (n) => n.attrs?.["data-expanded"] !== undefined)[0]!;
    assert.deepEqual(rowCol.attrs?.["data-expanded"], {
      kind: "state",
      path: ["expanded"],
      source: "ui",
      key_expr: expectedKey,
    });

    const texts = findNodes(ir, (n) => n.tag === "Text");
    assert.deepEqual(texts[0]?.children, [
      { kind: "state", path: ["note"], source: "ui", key_expr: expectedKey },
    ]);
    assert.deepEqual(texts[1]?.children, [
      {
        kind: "expr",
        expr: {
          kind: "op_call",
          op: "str_to_upper",
          args: [{ kind: "state", path: ["note"], source: "ui", key_expr: expectedKey }],
        },
      },
    ]);

    const xml = renderIrToXml(ir);
    assert.match(xml, /key_expr="item\.id"/);
    assert.match(xml, /self\.expanded\[key=item\.id\]/);
    assert.match(xml, /self\.note\[key=item\.id\]/);
  });

  test("list.each(..., { key }), nested keyed/unkeyed loops, computed key expressions, and keyed loop validation guards", () => {
    const state = createStateProxy<{
      groups: Array<{ id: string; tags: string[]; children: Array<{ uid: number; label: string }> }>;
    }>();

    // 1. list.each(..., { key }) with computed expression key
    const { ir: eachIr, decls: eachDecls } = runWithEvalContext({}, ({ localStates }) => {
      const [todos] = useUiState([{ itemId: 1, title: "Ship", done: false }], "todos");
      const root = validateAndLowerNode(
        <Column>
          {todos.each(
            (todo, idx) => {
              const [open, setOpen] = useUiState(false, "open");
              return (
                <Row>
                  <Button onClick={setOpen.toggle}>{todo.title}</Button>
                  <Show when={open}>
                    <Text>{idx}</Text>
                  </Show>
                </Row>
              );
            },
            { key: (todo, idx) => todo.itemId.format("todo-").concat(idx.format("-")) },
          )}
        </Column>,
      );
      return { ir: root, decls: localStates.decls };
    });

    const eachFor = findNodes(eachIr, (n) => n.tag === "For")[0]!;
    const expectedComputedKeyExpr = {
      kind: "op_call" as const,
      op: "str_concat",
      args: [
        {
          kind: "op_call" as const,
          op: "num_fmt",
          args: [
            { kind: "loop_item" as const, var_name: "item", path: ["item_id"] },
            { kind: "literal_string" as const, value: "todo-" },
          ],
        },
        {
          kind: "op_call" as const,
          op: "num_fmt",
          args: [
            { kind: "loop_index" as const, var_name: "index" },
            { kind: "literal_string" as const, value: "-" },
          ],
        },
      ],
    };
    assert.deepEqual(eachFor.props.key_expr, { kind: "expr", expr: expectedComputedKeyExpr });
    assert.deepEqual(eachDecls.find((d) => d.id === "open"), {
      id: "open",
      kind: "bool",
      initial: false,
      scoped_by_key: true,
    });
    const eachShow = findNodes(eachIr, (n) => n.tag === "Show")[0]!;
    assert.deepEqual(eachShow.props.when, {
      kind: "state",
      path: ["open"],
      source: "ui",
      key_expr: expectedComputedKeyExpr,
    });

    // 2. Nested keyed loop + inner unkeyed loop restores outer key_expr afterwards
    function OuterBody({ g }: { g: { id: string; tags: string[]; children: Array<{ uid: number; label: string }> } }) {
      const [beforeFlag] = useUiState(false, "beforeFlag");
      return (
        <Column data-before={beforeFlag}>
          <For each={g.children} key={(c) => c.uid}>
            {(c) => {
              const [childOpen] = useUiState(false, "childOpen");
              return <Text data-copen={childOpen}>{c.label}</Text>;
            }}
          </For>
          <For each={g.tags}>
            {(tag) => {
              const [tagSel] = useUiState(false, "tagSel");
              return <Text data-tsel={tagSel}>{tag}</Text>;
            }}
          </For>
          <AfterSibling />
        </Column>
      );
    }
    function AfterSibling() {
      const [afterFlag] = useUiState(true, "afterFlag");
      return <Text data-after={afterFlag}>after</Text>;
    }

    const { ir: nestedIr, decls: nestedDecls } = runWithEvalContext({}, ({ localStates }) => {
      const root = validateAndLowerNode(
        <For each={state.groups} key={(g) => g.id}>
          {(g) => <OuterBody g={g} />}
        </For>,
      );
      return { ir: root, decls: localStates.decls };
    });

    const outerKey = { kind: "loop_item" as const, var_name: "item", path: ["id"] };
    const innerKey = { kind: "loop_item" as const, var_name: "item_1", path: ["uid"] };
    const fmt = (value: Record<string, unknown>) => ({
      kind: "op_call" as const,
      op: "str_fmt",
      args: [
        { kind: "literal_string" as const, value: "" },
        value,
        { kind: "literal_string" as const, value: "" },
      ],
    });
    const concat = (left: Record<string, unknown>, right: Record<string, unknown>) => ({
      kind: "op_call" as const,
      op: "str_concat",
      args: [
        {
          kind: "op_call" as const,
          op: "str_concat",
          args: [left, { kind: "literal_string" as const, value: "\u001f" }],
        },
        right,
      ],
    });
    const childKey = concat(fmt(outerKey), fmt(innerKey));
    const tagKey = concat(fmt(outerKey), fmt({ kind: "loop_index", var_name: "index_1" }));

    assert.deepEqual(nestedDecls.find((d) => d.id === "before_flag"), {
      id: "before_flag",
      kind: "bool",
      initial: false,
      scoped_by_key: true,
    });
    assert.deepEqual(nestedDecls.find((d) => d.id === "child_open"), {
      id: "child_open",
      kind: "bool",
      initial: false,
      scoped_by_key: true,
    });
    assert.deepEqual(nestedDecls.find((d) => d.id === "tag_sel"), {
      id: "tag_sel",
      kind: "bool",
      initial: false,
      scoped_by_key: true,
    });
    assert.deepEqual(nestedDecls.find((d) => d.id === "after_flag"), {
      id: "after_flag",
      kind: "bool",
      initial: true,
      scoped_by_key: true,
    });

    const copenNode = findNodes(nestedIr, (n) => n.attrs?.["data-copen"] !== undefined)[0]!;
    assert.deepEqual(copenNode.attrs?.["data-copen"], {
      kind: "state",
      path: ["child_open"],
      source: "ui",
      key_expr: childKey,
    });
    const tselNode = findNodes(nestedIr, (n) => n.attrs?.["data-tsel"] !== undefined)[0]!;
    assert.deepEqual(tselNode.attrs?.["data-tsel"], {
      kind: "state",
      path: ["tag_sel"],
      source: "ui",
      key_expr: tagKey,
    });
    const afterNode = findNodes(nestedIr, (n) => n.attrs?.["data-after"] !== undefined)[0]!;
    assert.deepEqual(afterNode.attrs?.["data-after"], {
      kind: "state",
      path: ["after_flag"],
      source: "ui",
      key_expr: outerKey,
    });

    // 3. loop_index as key
    const idxKeyIr = runWithEvalContext({}, () =>
      validateAndLowerNode(
        <For each={state.groups} key={(_g, idx) => idx}>
          {(g) => <Text>{g.id}</Text>}
        </For>,
      ),
    );
    assert.deepEqual(idxKeyIr.props.key_expr, { kind: "loop_index", var_name: "index" });

    // 4. Guards: useWindowTitle, useShortcut, useTextEditor, useMarkdown, auto widgets reject keyed <For>
    function KeyedTitleBad() {
      const [lbl] = useUiState("x", "lbl");
      useWindowTitle(lbl);
      return <Text>{lbl}</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <For each={state.groups} key={(g) => g.id}>
              {() => <KeyedTitleBad />}
            </For>,
          ),
        ),
      (err: unknown) => err instanceof StaticEvalError && /useWindowTitle\(\) cannot reference loop-scoped/.test(err.message),
    );

    function KeyedShortcutActionBad() {
      const [, setFlag] = useUiState(false, "flag");
      useShortcut("CmdOrCtrl+K", setFlag.toggle);
      return <Text>x</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <For each={state.groups} key={(g) => g.id}>
              {() => <KeyedShortcutActionBad />}
            </For>,
          ),
        ),
      (err: unknown) => err instanceof StaticEvalError && /loop-scoped state/.test(err.message),
    );

    function KeyedShortcutWhenBad() {
      const [flag] = useUiState(false, "flag");
      const [, setRoot] = useUiState(false, "rootFlag");
      useShortcut("CmdOrCtrl+K", setRoot.toggle, { when: flag });
      return <Text>x</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <For each={state.groups} key={(g) => g.id}>
              {() => <KeyedShortcutWhenBad />}
            </For>,
          ),
        ),
      (err: unknown) => err instanceof StaticEvalError && /loop-scoped state/.test(err.message),
    );

    function KeyedEditorBad() {
      useTextEditor("hi", "ed");
      return <Text>x</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <For each={state.groups} key={(g) => g.id}>
              {() => <KeyedEditorBad />}
            </For>,
          ),
        ),
      (err: unknown) => err instanceof StaticEvalError && /useTextEditor/.test(err.message),
    );

    function KeyedMarkdownBad() {
      useMarkdown("# hi", "md");
      return <Text>x</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <For each={state.groups} key={(g) => g.id}>
              {() => <KeyedMarkdownBad />}
            </For>,
          ),
        ),
      (err: unknown) => err instanceof StaticEvalError && /useMarkdown/.test(err.message),
    );

    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <For each={state.groups} key={(g) => g.id}>
              {() => <TextEditor initialValue="x" />}
            </For>,
          ),
        ),
      expectStaticEvalError(
        /Auto-managed <TextEditor> cannot allocate internal widget state inside a <For> loop/,
      ),
    );
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(
            <For each={state.groups} key={(g) => g.id}>
              {() => <Markdown content="# hi" />}
            </For>,
          ),
        ),
      expectStaticEvalError(
        /Auto-managed <Markdown> cannot allocate internal widget state inside a <For> loop/,
      ),
    );

    // 5. Invalid key expressions rejected
    const badKeys: Array<[unknown, RegExp]> = [
      ["static-not-fn", /<For key=\{\.\.\.\}> expects a function/],
      [null, /<For key=\{\.\.\.\}> expects a function/],
      [123, /<For key=\{\.\.\.\}> expects a function/],
      [() => null, /<For key=\{\.\.\.\}> must return a symbolic string\/number expression/],
      [() => undefined, /<For key=\{\.\.\.\}> must return a symbolic string\/number expression/],
      [() => ({ plain: true }), /<For key=\{\.\.\.\}> must return a symbolic string\/number expression/],
      [() => () => "fn", /<For key=\{\.\.\.\}> must return a symbolic string\/number expression/],
      [() => "static-literal", /<For key=\{\.\.\.\}> must return a symbolic string\/number expression/],
      [() => 42, /<For key=\{\.\.\.\}> must return a symbolic string\/number expression/],
      [() => true, /<For key=\{\.\.\.\}> must return a symbolic string\/number expression/],
    ];
    for (const [badKey, expectedPattern] of badKeys) {
      assert.throws(
        () =>
          runWithEvalContext({}, () =>
            validateAndLowerNode(
              <For each={state.groups} key={badKey as any}>
                {(g) => <Text>{g.id}</Text>}
              </For>,
            ),
          ),
        expectStaticEvalError(expectedPattern),
        `Expected bad key ${String(badKey)} to throw StaticEvalError matching ${expectedPattern}`,
      );
    }

    // Reject returning whole struct or boolean field as key
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [todos] = useUiState([{ id: 1, title: "A", done: false }], "todos");
          return validateAndLowerNode(
            <For each={todos} key={(t) => t as any}>
              {(t) => <Text>{t.title}</Text>}
            </For>,
          );
        }),
      expectStaticEvalError(
        /<For key=\{\.\.\.\}> must return a symbolic string or numeric expression, got "struct" expression/,
      ),
    );
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [todos] = useUiState([{ id: 1, title: "A", done: false }], "todos");
          return validateAndLowerNode(
            <For each={todos} key={(t) => t.done as any}>
              {(t) => <Text>{t.title}</Text>}
            </For>,
          );
        }),
      expectStaticEvalError(
        /<For key=\{\.\.\.\}> must return a symbolic string or numeric expression, got "bool" expression/,
      ),
    );
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [todos] = useUiState([{ id: 1, title: "A", done: false }], "todos");
          return todos.each((t) => <Text>{t.title}</Text>, { key: "bad" as any });
        }),
      expectStaticEvalError(/list\.each\(\.\.\., \{ key \}\) expects a function/),
    );
  });

  test("nested <For> scopes useUiState for both keyed and index-only loops", () => {
    const fmt = (value: Record<string, unknown>) => ({
      kind: "op_call" as const,
      op: "str_fmt",
      args: [
        { kind: "literal_string" as const, value: "" },
        value,
        { kind: "literal_string" as const, value: "" },
      ],
    });
    const concat = (left: Record<string, unknown>, right: Record<string, unknown>) => ({
      kind: "op_call" as const,
      op: "str_concat",
      args: [
        {
          kind: "op_call" as const,
          op: "str_concat",
          args: [left, { kind: "literal_string" as const, value: "\u001f" }],
        },
        right,
      ],
    });
    const indexPart = (varName: string) => fmt({ kind: "loop_index", var_name: varName });

    const { decls: unkeyedDecls, ir: unkeyedIr } = runWithEvalContext({}, ({ localStates }) => {
      const [rows] = useUiState(["a", "b"] as const, "rows");
      const root = validateAndLowerNode(
        <For each={rows}>
          {() => {
            const [outerOpen] = useUiState(false, "outerOpen");
            return (
              <Column data-outer={outerOpen}>
                <For each={rows}>
                  {(row) => {
                    const [innerOpen, setInnerOpen] = useUiState(false, "innerOpen");
                    return (
                      <Button data-inner={innerOpen} onClick={setInnerOpen.toggle}>
                        {row}
                      </Button>
                    );
                  }}
                </For>
              </Column>
            );
          }}
        </For>,
      );
      return { decls: localStates.decls, ir: root };
    });

    const unkeyedKey = concat(indexPart("index"), indexPart("index_1"));
    assert.deepEqual(unkeyedDecls.find((d) => d.id === "outer_open"), {
      id: "outer_open",
      kind: "bool",
      initial: false,
      scoped_by_index: true,
    });
    assert.deepEqual(unkeyedDecls.find((d) => d.id === "inner_open"), {
      id: "inner_open",
      kind: "bool",
      initial: false,
      scoped_by_key: true,
    });
    const unkeyedBtn = findNodes(unkeyedIr, (n) => n.tag === "Button")[0]!;
    assert.deepEqual(unkeyedBtn.props.on_press, {
      kind: "local_action",
      ops: [{ op: "toggle", field: "inner_open", key_expr: unkeyedKey }],
    });
    assert.deepEqual(unkeyedBtn.attrs?.["data-inner"], {
      kind: "state",
      path: ["inner_open"],
      source: "ui",
      key_expr: unkeyedKey,
    });

    const { decls: keyedDecls, ir: keyedIr } = runWithEvalContext({}, ({ localStates }) => {
      const groups = createStateProxy<{
        groups: Array<{ id: string; tags: Array<{ uid: number; label: string }> }>;
      }>();
      const root = validateAndLowerNode(
        <For each={groups.groups} key={(group) => group.id}>
          {(group) => (
            <For each={group.tags} key={(tag) => tag.uid}>
              {(tag) => {
                const [open, setOpen] = useUiState(false, "open");
                return (
                  <Button data-open={open} onClick={setOpen.toggle}>
                    {tag.label}
                  </Button>
                );
              }}
            </For>
          )}
        </For>,
      );
      return { decls: localStates.decls, ir: root };
    });
    const keyedKey = concat(
      fmt({ kind: "loop_item", var_name: "item", path: ["id"] }),
      fmt({ kind: "loop_item", var_name: "item_1", path: ["uid"] }),
    );
    assert.deepEqual(keyedDecls.find((d) => d.id === "open"), {
      id: "open",
      kind: "bool",
      initial: false,
      scoped_by_key: true,
    });
    const keyedBtn = findNodes(keyedIr, (n) => n.tag === "Button")[0]!;
    assert.deepEqual(keyedBtn.props.on_press, {
      kind: "local_action",
      ops: [{ op: "toggle", field: "open", key_expr: keyedKey }],
    });
    assert.deepEqual(keyedBtn.attrs?.["data-open"], {
      kind: "state",
      path: ["open"],
      source: "ui",
      key_expr: keyedKey,
    });
  });

  test("pure-TSX struct useUiState creates LocalStateDecl, typed StructStateProxy, StructSetter ops, and validates errors", () => {
    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      const [otherName] = useUiState("Grace", "otherName");
      const [otherTags] = useUiState(["zig", "c"] as const, "otherTags");
      const [profile, setProfile] = useUiState(
        {
          fullName: "Ada",
          age: 32,
          rating: 4.5,
          isActive: true,
          tags: ["rust"] as const,
        },
        "userProfile",
      );

      // Boolean struct field works in useShortcut({ when })
      useShortcut("CmdOrCtrl+R", setProfile.reset, { when: profile.isActive });

      const root = validateAndLowerNode(
        <Column>
          <Text>{profile.fullName}</Text>
          <Text>{profile.age.format(" yrs")}</Text>
          <Text>{profile.rating}</Text>
          <Show when={profile.isActive}>
            <For each={profile.tags}>{(tag) => <Text>{tag}</Text>}</For>
          </Show>
          <Button onClick={setProfile.setField("fullName", "Linus")}>LitName</Button>
          <Button onClick={setProfile.setField("fullName", otherName)}>SymName</Button>
          <Button onClick={setProfile.setField("age", profile.age.add(1))}>IncAge</Button>
          <Button onClick={setProfile.setField("rating", 5.0)}>SetRating</Button>
          <Button onClick={setProfile.setField("tags", ["rust", "ts"])}>LitTags</Button>
          <Button onClick={setProfile.setField("tags", otherTags)}>SymTags</Button>
          <Button onClick={setProfile.toggleField("isActive")}>ToggleActive</Button>
          <Button onClick={setProfile.reset}>Reset</Button>
        </Column>,
      );

      // Invalid setter calls throw StaticEvalError
      assert.throws(
        () => (setProfile.setField as (f: string, v: unknown) => unknown)("missing", "x"),
        expectStaticEvalError(/Unknown struct field "missing" on useUiState\("user_profile"\)/),
      );
      assert.throws(
        () => setProfile.setField("age", "not-num" as any),
        expectStaticEvalError(/expects a finite number or symbolic numeric expression for "age"/),
      );
      assert.throws(
        () => setProfile.setField("age", otherName as any),
        expectStaticEvalError(
          /expects a finite number or symbolic numeric expression for "age", got "str" expression/,
        ),
      );
      assert.throws(
        () => setProfile.setField("age", Number.NaN),
        expectStaticEvalError(/expects a finite number for "age"/),
      );
      assert.throws(
        () => setProfile.setField("isActive", 1 as any),
        expectStaticEvalError(
          /expects a boolean literal or symbolic boolean expression for "isActive"/,
        ),
      );
      assert.throws(
        () => setProfile.setField("tags", [1, 2] as any),
        expectStaticEvalError(
          /expects a string\[\] literal or symbolic string list expression for "tags"/,
        ),
      );
      assert.throws(
        () => setProfile.toggleField("fullName" as any),
        expectStaticEvalError(
          /toggleField\("fullName"\) requires a boolean field, but "fullName" has kind "string"/,
        ),
      );
      assert.throws(
        () => setProfile.toggleField("missing" as any),
        expectStaticEvalError(/Unknown struct field "missing" on useUiState\("user_profile"\)/),
      );
      assert.throws(
        () => useShortcut("CmdOrCtrl+B", setProfile.reset, { when: profile.fullName as any }),
        expectStaticEvalError(
          /useShortcut\("CmdOrCtrl\+B", \.\.\., \{ when \}\) requires a boolean expression, received "str" expression/,
        ),
      );

      return { ir: root, decls: localStates.decls };
    });

    const profileDecl = decls.find((d) => d.id === "user_profile") as Extract<
      LocalStateDecl,
      { kind: "struct" }
    >;
    assert.deepEqual(profileDecl, {
      id: "user_profile",
      kind: "struct",
      struct_name: "UiUserProfile",
      fields: [
        { name: "fullName", rust_name: "full_name", kind: "string" },
        { name: "age", rust_name: "age", kind: "int" },
        { name: "rating", rust_name: "rating", kind: "float" },
        { name: "isActive", rust_name: "is_active", kind: "bool" },
        { name: "tags", rust_name: "tags", kind: "string_list" },
      ],
      initial: {
        full_name: "Ada",
        age: 32,
        rating: 4.5,
        is_active: true,
        tags: ["rust"],
      },
    });

    const texts = findNodes(ir, (n) => n.tag === "Text");
    assert.deepEqual(texts[0]?.children, [
      { kind: "state", path: ["user_profile", "full_name"], source: "ui" },
    ]);
    assert.deepEqual(texts[1]?.children, [
      {
        kind: "expr",
        expr: {
          kind: "op_call",
          op: "num_fmt",
          args: [
            { kind: "state", path: ["user_profile", "age"], source: "ui" },
            { kind: "literal_string", value: " yrs" },
          ],
        },
      },
    ]);

    const buttons = findNodes(ir, (n) => n.tag === "Button");
    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user_profile",
          struct_field: "full_name",
          value_kind: "string",
          value: { kind: "literal_string", value: "Linus" },
        },
      ],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user_profile",
          struct_field: "full_name",
          value_kind: "string",
          value: { kind: "state", path: ["other_name"], source: "ui" },
        },
      ],
    });
    assert.deepEqual(buttons[2]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user_profile",
          struct_field: "age",
          value_kind: "int",
          value: {
            kind: "op_call",
            op: "num_add",
            args: [
              { kind: "state", path: ["user_profile", "age"], source: "ui" },
              { kind: "literal_number", value: 1 },
            ],
          },
        },
      ],
    });
    assert.deepEqual(buttons[4]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user_profile",
          struct_field: "tags",
          value_kind: "string_list",
          value: { kind: "literal_string_list", values: ["rust", "ts"] },
        },
      ],
    });
    assert.deepEqual(buttons[5]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user_profile",
          struct_field: "tags",
          value_kind: "string_list",
          value: { kind: "state", path: ["other_tags"], source: "ui" },
        },
      ],
    });
    assert.deepEqual(buttons[6]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "toggle_struct_field",
          field: "user_profile",
          struct_field: "is_active",
        },
      ],
    });
    assert.deepEqual(buttons[7]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "reset_struct", field: "user_profile" }],
    });

    // Validation errors for invalid struct initial values
    const invalidStructs: Array<[unknown, RegExp]> = [
      [{}, /cannot be an empty object; define at least one typed field/],
      [new Date(), /Unsupported useUiState\(\) initial value/],
      [new Map(), /Unsupported useUiState\(\) initial value/],
      [{ callback: () => {} }, /Unsupported useUiState\(\) struct field "useUiState\("bad"\)\.callback"/],
      [{ nested: {} }, /useUiState\("bad"\)\.nested cannot be an empty object/],
      [
        { nestedDate: new Date() },
        /Unsupported useUiState\(\) struct field "useUiState\("bad"\)\.nestedDate"/,
      ],
      [
        { badNum: Number.NaN },
        /struct field "useUiState\("bad"\)\.badNum" numeric initial value must be finite/,
      ],
      [
        { badInf: Number.POSITIVE_INFINITY },
        /struct field "useUiState\("bad"\)\.badInf" numeric initial value must be finite/,
      ],
      [
        { nums: [1, 2] },
        /Unsupported useUiState\(\) struct array field "useUiState\("bad"\)\.nums"/,
      ],
      [{ nil: null }, /Unsupported useUiState\(\) struct field "useUiState\("bad"\)\.nil"/],
      [{ fooBar: 1, foo_bar: 2 }, /Duplicate normalized struct field "foo_bar"/],
    ];
    for (const [bad, expectedPattern] of invalidStructs) {
      assert.throws(
        () => runWithEvalContext({}, () => useUiState(bad as any, "bad")),
        expectStaticEvalError(expectedPattern),
        `Expected invalid struct ${String(bad)} to throw matching ${expectedPattern}`,
      );
    }
  });

  test("pure-TSX struct-list useUiState promotes int->float, chains filter/map/find/any/all/count/each, and supports all StructListSetter ops", () => {
    interface Todo {
      id: number;
      title: string;
      done: boolean;
      weight: number;
    }

    resetLambdaVarCounter();
    const { ir, decls, filterExpr, mapExpr, countExpr, anyExpr, allExpr, findExpr } =
      runWithEvalContext({}, ({ localStates }) => {
        const [draft, setDraft] = useUiState("", "draft");
        const [selectedIdx] = useUiState(0, "selectedIdx");
        const initialTodos: Todo[] = [
          { id: 1, title: "Ship", done: false, weight: 1 },
          { id: 2, title: "Verify", done: true, weight: 2.5 },
        ];
        const [todos, setTodos] = useUiState(initialTodos, "todos");

        const active = todos.filter((t) => t.done.not());
        const titles = todos.map((t) => t.title);
        const doneCount = todos.count((t) => t.done);
        const hasDone = todos.any((t) => t.done);
        const allDone = todos.all((t) => t.done);
        const firstMatch = todos.find((t) => t.id.eq(1)).isSome();

        const root = validateAndLowerNode(
          <Column>
            <Button
              onClick={setTodos.push({
                id: todos.len().add(1),
                title: draft,
                done: false,
                weight: 1.0,
              })}
            >
              Add
            </Button>
            <Button onClick={setTodos.updateAt(0, { title: "Updated", weight: 3.5 })}>
              UpdateFirst
            </Button>
            <Button onClick={setTodos.toggleAt(selectedIdx, "done")}>ToggleSelected</Button>
            <Button onClick={setTodos.removeAt(0)}>RemoveFirst</Button>
            <Button onClick={setTodos.removeAt(selectedIdx)}>RemoveSelected</Button>
            <Button onClick={setTodos.clear}>Clear</Button>
            <Button onClick={setTodos.reset}>Reset</Button>
            {active.each(
              (todo, idx) => (
                <Row>
                  <Text>{todo.title}</Text>
                  <Button onClick={setTodos.toggleAt(idx, "done")}>Toggle</Button>
                  <Button onClick={setTodos.updateAt(idx, { title: todo.title.toUpper() })}>
                    Upper
                  </Button>
                  <Button onClick={setTodos.removeAt(idx)}>Delete</Button>
                  <Button
                    onClick={batch(
                      setTodos.push({
                        id: idx.add(10),
                        title: todo.title,
                        done: todo.done,
                        weight: todo.weight,
                      }),
                      setDraft.clear,
                    )}
                  >
                    Clone
                  </Button>
                </Row>
              ),
              { key: (todo) => todo.id },
            )}
          </Column>,
        );

        // Validation errors on StructListSetter
        assert.throws(
          () => setTodos.push({ id: 3, title: "Only2" } as any),
          expectStaticEvalError(
            /Missing required field "done" in push\(\) on useUiState\("todos"\)/,
          ),
        );
        assert.throws(
          () => setTodos.push({ id: 3, title: "X", done: false, weight: 1, extra: 1 } as any),
          expectStaticEvalError(
            /Unknown struct field "extra" in push\(\) on useUiState\("todos"\)/,
          ),
        );
        assert.throws(
          () => setTodos.updateAt(0, {}),
          expectStaticEvalError(
            /updateAt\(index, patch\) on useUiState\("todos"\) requires at least one defined field in patch/,
          ),
        );
        assert.throws(
          () => setTodos.updateAt(0, { unknown: 1 } as any),
          expectStaticEvalError(/Unknown struct field "unknown" in updateAt\(\) on useUiState\("todos"\)/),
        );
        assert.throws(
          () => setTodos.updateAt(-1, { done: true }),
          expectStaticEvalError(/expects a non-negative integer or symbolic numeric expression/),
        );
        assert.throws(
          () => setTodos.updateAt(1.5, { done: true }),
          expectStaticEvalError(/expects a non-negative integer or symbolic numeric expression/),
        );
        assert.throws(
          () => setTodos.updateAt(draft as any, { done: true }),
          expectStaticEvalError(
            /expects a non-negative integer or symbolic numeric expression, got "str" expression/,
          ),
        );
        assert.throws(
          () => setTodos.toggleAt(0, "title" as any),
          expectStaticEvalError(
            /toggleAt\(\.\.\., "title"\) requires a boolean field, but "title" has kind "string"/,
          ),
        );
        assert.throws(
          () => setTodos.toggleAt(0, "missing" as any),
          expectStaticEvalError(/Unknown struct field "missing" on toggleAt\(\) on useUiState\("todos"\)/),
        );
        assert.throws(
          () => setTodos.removeAt(-1),
          expectStaticEvalError(/setList\.removeAt\(index\) expects a non-negative integer/),
        );
        assert.throws(
          () => setTodos.removeAt(draft as any),
          expectStaticEvalError(
            /removeAt\(index\) expects a non-negative integer or symbolic numeric expression, got "str" expression/,
          ),
        );

        return {
          ir: root,
          decls: localStates.decls,
          filterExpr: toIrExpr(active),
          mapExpr: toIrExpr(titles),
          countExpr: toIrExpr(doneCount),
          anyExpr: toIrExpr(hasDone),
          allExpr: toIrExpr(allDone),
          findExpr: toIrExpr(firstMatch),
        };
      });

    const todosDecl = decls.find((d) => d.id === "todos") as Extract<
      LocalStateDecl,
      { kind: "struct_list" }
    >;
    assert.deepEqual(todosDecl, {
      id: "todos",
      kind: "struct_list",
      struct_name: "UiTodosItem",
      fields: [
        { name: "id", rust_name: "id", kind: "int" },
        { name: "title", rust_name: "title", kind: "string" },
        { name: "done", rust_name: "done", kind: "bool" },
        { name: "weight", rust_name: "weight", kind: "float" },
      ],
      initial: [
        { id: 1, title: "Ship", done: false, weight: 1 },
        { id: 2, title: "Verify", done: true, weight: 2.5 },
      ],
    });

    const todosRef = { kind: "state", path: ["todos"], source: "ui" } as const;
    assert.deepEqual(filterExpr, {
      kind: "op_call",
      op: "filter",
      is_list: true,
      args: [
        todosRef,
        {
          kind: "op_lambda",
          params: ["__u0"],
          body: {
            kind: "op_call",
            op: "not",
            args: [{ kind: "op_var", name: "__u0", path: ["done"] }],
          },
        },
      ],
    });
    assert.deepEqual(mapExpr, {
      kind: "op_call",
      op: "map",
      is_list: true,
      args: [
        todosRef,
        {
          kind: "op_lambda",
          params: ["__u1"],
          body: { kind: "op_var", name: "__u1", path: ["title"] },
        },
      ],
    });
    assert.deepEqual(countExpr, {
      kind: "op_call",
      op: "count",
      args: [
        todosRef,
        {
          kind: "op_lambda",
          params: ["__u2"],
          body: { kind: "op_var", name: "__u2", path: ["done"] },
        },
      ],
    });
    assert.deepEqual(anyExpr, {
      kind: "op_call",
      op: "any",
      args: [
        todosRef,
        {
          kind: "op_lambda",
          params: ["__u3"],
          body: { kind: "op_var", name: "__u3", path: ["done"] },
        },
      ],
    });
    assert.deepEqual(allExpr, {
      kind: "op_call",
      op: "all",
      args: [
        todosRef,
        {
          kind: "op_lambda",
          params: ["__u4"],
          body: { kind: "op_var", name: "__u4", path: ["done"] },
        },
      ],
    });
    assert.deepEqual(findExpr, {
      kind: "op_call",
      op: "is_some",
      args: [
        {
          kind: "op_call",
          op: "find",
          args: [
            todosRef,
            {
              kind: "op_lambda",
              params: ["__u5"],
              body: {
                kind: "op_call",
                op: "num_eq",
                args: [
                  { kind: "op_var", name: "__u5", path: ["id"] },
                  { kind: "literal_number", value: 1 },
                ],
              },
            },
          ],
        },
      ],
    });

    const buttons = findNodes(ir, (n) => n.tag === "Button");
    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "push_struct",
          field: "todos",
          fields: {
            id: {
              kind: "op_call",
              op: "num_add",
              args: [
                {
                  kind: "op_call",
                  op: "len",
                  args: [{ kind: "state", path: ["todos"], source: "ui" }],
                },
                { kind: "literal_number", value: 1 },
              ],
            },
            title: { kind: "state", path: ["draft"], source: "ui" },
            done: { kind: "literal_bool", value: false },
            weight: { kind: "literal_number", value: 1 },
          },
        },
      ],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "update_struct_at",
          field: "todos",
          index: { kind: "literal_number", value: 0 },
          fields: {
            title: { kind: "literal_string", value: "Updated" },
            weight: { kind: "literal_number", value: 3.5 },
          },
        },
      ],
    });
    assert.deepEqual(buttons[2]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "toggle_struct_at",
          field: "todos",
          index: { kind: "state", path: ["selected_idx"], source: "ui" },
          struct_field: "done",
        },
      ],
    });
    assert.deepEqual(buttons[3]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "remove_at", field: "todos", index_literal: 0 }],
    });
    assert.deepEqual(buttons[4]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "remove_at",
          field: "todos",
          index_expr: { kind: "state", path: ["selected_idx"], source: "ui" },
        },
      ],
    });
    assert.deepEqual(buttons[5]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "clear_list", field: "todos" }],
    });
    assert.deepEqual(buttons[6]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "reset_struct_list", field: "todos" }],
    });
    // Loop-bound struct list ops
    assert.deepEqual(buttons[7]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "toggle_struct_at",
          field: "todos",
          index: { kind: "loop_index", var_name: "index" },
          struct_field: "done",
        },
      ],
    });
    assert.deepEqual(buttons[8]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "update_struct_at",
          field: "todos",
          index: { kind: "loop_index", var_name: "index" },
          fields: {
            title: {
              kind: "op_call",
              op: "str_to_upper",
              args: [{ kind: "loop_item", var_name: "item", path: ["title"] }],
            },
          },
        },
      ],
    });
    assert.deepEqual(buttons[9]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "remove_at", field: "todos", index_var: "index" }],
    });
    assert.deepEqual(buttons[10]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "push_struct",
          field: "todos",
          fields: {
            id: {
              kind: "op_call",
              op: "num_add",
              args: [
                { kind: "loop_index", var_name: "index" },
                { kind: "literal_number", value: 10 },
              ],
            },
            title: { kind: "loop_item", var_name: "item", path: ["title"] },
            done: { kind: "loop_item", var_name: "item", path: ["done"] },
            weight: { kind: "loop_item", var_name: "item", path: ["weight"] },
          },
        },
        { op: "clear_string", field: "draft" },
      ],
    });

    // float -> int element order also promotes to float, and same-length mismatched keys reject
    runWithEvalContext({}, ({ localStates }) => {
      useUiState([{ w: 1.5 }, { w: 2 }], "weightsFloatFirst");
      const decl = localStates.decls.find((d) => d.id === "weights_float_first");
      assert.equal(decl?.kind, "struct_list");
      assert.equal(decl?.kind === "struct_list" && decl.fields[0]?.kind, "float");
      assert.throws(
        () => useUiState([{ id: 1 }, { other: 2 }] as any),
        expectStaticEvalError(/is missing required field "id"/),
      );
    });

    // Invalid struct list declarations throw StaticEvalError
    const invalidLists: Array<[unknown, RegExp]> = [
      [[{}], /cannot be an empty object; define at least one typed field/],
      [[1, 2, 3], /expects a non-empty plain struct object/],
      [[{ id: 1 }, "not-an-object"], /must be a plain struct object matching/],
      [[{ id: 1 }, { id: 2, extra: true }], /has mismatched keys/],
      [[{ id: 1, title: "a" }, { id: 2 }], /has mismatched keys/],
      [[{ id: 1, title: "a" }, { id: "two", title: "b" }], /\.id has incompatible type "string"; expected "int"/],
      [
        [{ id: 1, tags: ["a"] }, { id: 2, tags: "not-list" }],
        /\.tags has incompatible type "string"; expected "string_list"/,
      ],
    ];
    for (const [bad, expectedPattern] of invalidLists) {
      assert.throws(
        () => runWithEvalContext({}, () => useUiState(bad as any, "badList")),
        expectStaticEvalError(expectedPattern),
        `Expected invalid struct list to throw matching ${expectedPattern}`,
      );
    }
  });

  test("dynamic inline style expressions lower all 15 supported props into IrNode.dynamic_styles and reject unsupported/mismatched bindings", () => {
    const { ir } = runWithEvalContext({}, () => {
      const [w] = useUiState(200, "w");
      const [h] = useUiState(100, "h");
      const [minW] = useUiState(80, "minW");
      const [maxW] = useUiState(400, "maxW");
      const [minH] = useUiState(40, "minH");
      const [maxH] = useUiState(300, "maxH");
      const [alpha] = useUiState(0.8, "alpha");
      const [rad] = useUiState(12, "rad");
      const [bw] = useUiState(2, "bw");
      const [pad] = useUiState(16, "pad");
      const [sp] = useUiState(8, "sp");
      const [fs] = useUiState(18, "fs");
      const [bg] = useUiState("#111827", "bg");
      const [fg] = useUiState("#f9fafb", "fg");
      const [bc] = useUiState("#3b82f6", "bc");
      const [active, setActive] = useUiState(true, "active");
      const [items] = useUiState([{ id: 1, width: 120, color: "#ef4444" }], "items");

      const root = validateAndLowerNode(
        <Column
          style={{
            gap: sp,
            padding: pad,
            overflow: "hidden",
          }}
        >
          <Container
            style={{
              width: w,
              height: h,
              minWidth: minW,
              maxWidth: maxW,
              minHeight: minH,
              maxHeight: maxH,
              opacity: alpha,
              borderRadius: rad,
              borderWidth: bw,
              backgroundColor: bg,
              color: fg,
              borderColor: bc,
            }}
          >
            <Text
              style={{
                fontSize: fs,
                color: active.select("#22c55e", "#94a3b8"),
              }}
            >
              Styled
            </Text>
          </Container>
          <For each={items} key={(it) => it.id}>
            {(it, idx) => (
              <Container
                style={{
                  width: it.width,
                  height: idx,
                  backgroundColor: it.color,
                }}
              >
                <Text>Item</Text>
              </Container>
            )}
          </For>
        </Column>,
      );

      // Unsupported dynamic style property throws clear StaticEvalError
      assert.throws(
        () => validateAndLowerNode(<Container style={{ boxShadow: fg as any }} />),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          /Dynamic inline style "boxShadow" is not supported/.test(err.message) &&
          /Supported dynamic inline style properties:/.test(err.message),
      );
      assert.throws(
        () => validateAndLowerNode(<MouseArea style={{ cursor: fg as any }} />),
        expectStaticEvalError(/Dynamic inline style "cursor" is not supported on <MouseArea>/),
      );
      // Mismatched expression types throw StaticEvalError
      assert.throws(
        () => validateAndLowerNode(<Container style={{ width: fg as any }} />),
        expectStaticEvalError(
          /Dynamic style "width" on <Container> expects a numeric expression, got "str" expression/,
        ),
      );
      assert.throws(
        () => validateAndLowerNode(<Container style={{ backgroundColor: w as any }} />),
        expectStaticEvalError(
          /Dynamic style "backgroundColor" on <Container> expects a string\/color expression, got "num" expression/,
        ),
      );
      assert.throws(
        () => validateAndLowerNode(<Container style={{ opacity: active as any }} />),
        expectStaticEvalError(
          /Dynamic style "opacity" on <Container> expects a numeric expression, got "bool" expression/,
        ),
      );
      // Action binding rejected in style
      assert.throws(
        () => validateAndLowerNode(<Container style={{ width: setActive.toggle as any }} />),
        expectStaticEvalError(
          /Unsupported symbolic binding "local_action" for <Container style=\{\{ width: \.\.\. \}\}>/,
        ),
      );
      // Root state proxy rejected
      const rawState = createStateProxy<{ x: number }>();
      assert.throws(
        () => validateAndLowerNode(<Container style={{ width: rawState as any }} />),
        expectStaticEvalError(
          /Cannot pass root "state" proxy directly to <Container style=\{\{ width: \.\.\. \}\}>/,
        ),
      );
      // Loop index rejected on string/color style prop
      assert.throws(
        () =>
          validateAndLowerNode(
            <For each={items}>
              {(_it, idx) => <Container style={{ color: idx as any }} />}
            </For>,
          ),
        expectStaticEvalError(
          /Dynamic style "color" on <Container> expects a string\/color expression, got loop index "index"/,
        ),
      );

      return { ir: root };
    });

    // Column has static `clip: true` in props and dynamic `spacing` + `padding` in dynamic_styles
    assert.deepEqual(ir.props.clip, { kind: "boolean", value: true });
    assert.deepEqual(ir.dynamic_styles, {
      spacing: { kind: "state", path: ["sp"], source: "ui" },
      padding: { kind: "state", path: ["pad"], source: "ui" },
    });

    const containers = findNodes(ir, (n) => n.tag === "Container");
    assert.deepEqual(containers[0]?.dynamic_styles, {
      width: { kind: "state", path: ["w"], source: "ui" },
      height: { kind: "state", path: ["h"], source: "ui" },
      min_width: { kind: "state", path: ["min_w"], source: "ui" },
      max_width: { kind: "state", path: ["max_w"], source: "ui" },
      min_height: { kind: "state", path: ["min_h"], source: "ui" },
      max_height: { kind: "state", path: ["max_h"], source: "ui" },
      opacity: { kind: "state", path: ["alpha"], source: "ui" },
      radius: { kind: "state", path: ["rad"], source: "ui" },
      border_width: { kind: "state", path: ["bw"], source: "ui" },
      bg: { kind: "state", path: ["bg"], source: "ui" },
      color: { kind: "state", path: ["fg"], source: "ui" },
      border_color: { kind: "state", path: ["bc"], source: "ui" },
    });

    const styledText = findNodes(ir, (n) => n.tag === "Text")[0]!;
    assert.deepEqual(styledText.dynamic_styles, {
      size: { kind: "state", path: ["fs"], source: "ui" },
      color: {
        kind: "expr",
        expr: {
          kind: "op_call",
          op: "select_str",
          args: [
            { kind: "state", path: ["active"], source: "ui" },
            { kind: "literal_string", value: "#22c55e" },
            { kind: "literal_string", value: "#94a3b8" },
          ],
        },
      },
    });

    assert.deepEqual(containers[1]?.dynamic_styles, {
      width: { kind: "loop_item", var_name: "item", path: ["width"] },
      height: { kind: "loop_index", var_name: "index" },
      bg: { kind: "loop_item", var_name: "item", path: ["color"] },
    });

    const xml = renderIrToXml(ir);
    assert.match(xml, /dyn:width="self\.w"/);
    assert.match(xml, /dyn:bg="self\.bg"/);
    assert.match(xml, /dyn:size="self\.fs"/);
    assert.match(xml, /dyn:height="index"/);
  });

  test("DEFAULT_ENGINE_CAPABILITIES enables gpui.nativeLottie and iced.nativeTooltipNode", () => {
    assert.equal(DEFAULT_ENGINE_CAPABILITIES.gpui?.nativeLottie, true);
    assert.equal(DEFAULT_ENGINE_CAPABILITIES.iced?.nativeTooltipNode, true);

    const gpuiCaps = runWithEvalContext({ engine: "gpui" }, () => useEngine().capabilities);
    assert.equal(gpuiCaps.nativeLottie, true);

    const icedCaps = runWithEvalContext({ engine: "iced" }, () => useEngine().capabilities);
    assert.equal(icedCaps.nativeTooltipNode, true);
  });

  test("end-to-end evaluatePageFile handles keyed <For>, struct/struct-list useUiState, and dynamic styles via esbuild JSX transform", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-adv-eval-"));
    try {
      await mkdir(join(dir, "app"), { recursive: true });
      await writeFile(
        join(dir, "app", "page.tsx"),
        `import { Button, Column, Container, For, Row, Text, useUiState } from "@draki/core";

export default function Page() {
  const [profile, setProfile] = useUiState({ name: "Ada", width: 240, active: true }, "profile");
  const [todos, setTodos] = useUiState([{ id: 1, title: "Ship", done: false }], "todos");

  return (
    <Column>
      <Container style={{ width: profile.width, backgroundColor: profile.active.select("#111", "#eee") }}>
        <Text>{profile.name}</Text>
        <Button onClick={setProfile.toggleField("active")}>Toggle</Button>
      </Container>
      <For each={todos} key={(t) => t.id}>
        {(todo, idx) => {
          const [open, setOpen] = useUiState(false, "open");
          return (
            <Row data-open={open}>
              <Text>{todo.title}</Text>
              <Button onClick={setOpen.toggle}>Expand</Button>
              <Button onClick={setTodos.toggleAt(idx, "done")}>Done</Button>
            </Row>
          );
        }}
      </For>
    </Column>
  );
}
`,
      );

      const doc = await evaluatePageFile({ entry: join(dir, "app", "page.tsx") });
      assert.equal(doc.local_states?.length, 3);
      assert.equal(doc.local_states?.[0]?.kind, "struct");
      assert.equal(doc.local_states?.[1]?.kind, "struct_list");
      assert.deepEqual(doc.local_states?.[2], {
        id: "open",
        kind: "bool",
        initial: false,
        scoped_by_key: true,
      });

      const forNode = findNodes(doc.root, (n) => n.tag === "For")[0]!;
      assert.deepEqual(forNode.props.key_expr, {
        kind: "loop_item",
        var_name: "item",
        path: ["id"],
      });

      const container = findNodes(doc.root, (n) => n.tag === "Container")[0]!;
      assert.deepEqual(container.dynamic_styles?.width, {
        kind: "state",
        path: ["profile", "width"],
        source: "ui",
      });
      assert.equal(container.dynamic_styles?.bg?.kind, "expr");
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("per-item struct and struct-list useUiState inside keyed <For> carry scoped_by_key and key_expr", () => {
    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      const [boards] = useUiState([{ id: 10, name: "Main" }], "boards");
      const root = validateAndLowerNode(
        <For each={boards} key={(b) => b.id}>
          {() => {
            const [meta, setMeta] = useUiState({ pinned: false, title: "Draft" }, "meta");
            const [cards, setCards] = useUiState([{ cardId: 1, done: false }], "cards");
            return (
              <Column>
                <Text>{meta.title}</Text>
                <Button onClick={setMeta.toggleField("pinned")}>Pin</Button>
                <Button onClick={setMeta.setField("title", "Saved")}>Save</Button>
                <Button onClick={setMeta.reset}>ResetMeta</Button>
                <Button onClick={setCards.push({ cardId: 2, done: false })}>AddCard</Button>
                <Button onClick={setCards.toggleAt(0, "done")}>ToggleCard</Button>
                <Button onClick={setCards.removeAt(0)}>RemoveCard</Button>
                <Button onClick={setCards.reset}>ResetCards</Button>
                <Text>{cards.len()}</Text>
              </Column>
            );
          }}
        </For>,
      );
      return { ir: root, decls: localStates.decls };
    });

    const expectedKey = { kind: "loop_item" as const, var_name: "item", path: ["id"] };
    const metaDecl = decls.find((d) => d.id === "meta");
    assert.equal(metaDecl?.kind, "struct");
    assert.equal("scoped_by_key" in metaDecl! && metaDecl.scoped_by_key, true);
    assert.equal("scoped_by_index" in metaDecl!, false);

    const cardsDecl = decls.find((d) => d.id === "cards");
    assert.equal(cardsDecl?.kind, "struct_list");
    assert.equal("scoped_by_key" in cardsDecl! && cardsDecl.scoped_by_key, true);
    assert.equal("scoped_by_index" in cardsDecl!, false);

    const texts = findNodes(ir, (n) => n.tag === "Text");
    assert.deepEqual(texts[0]?.children, [
      { kind: "state", path: ["meta", "title"], source: "ui", key_expr: expectedKey },
    ]);
    assert.deepEqual(texts[1]?.children, [
      {
        kind: "expr",
        expr: {
          kind: "op_call",
          op: "len",
          args: [{ kind: "state", path: ["cards"], source: "ui", key_expr: expectedKey }],
        },
      },
    ]);

    const buttons = findNodes(ir, (n) => n.tag === "Button");
    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "toggle_struct_field", field: "meta", struct_field: "pinned", key_expr: expectedKey }],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "meta",
          struct_field: "title",
          value_kind: "string",
          value: { kind: "literal_string", value: "Saved" },
          key_expr: expectedKey,
        },
      ],
    });
    assert.deepEqual(buttons[2]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "reset_struct", field: "meta", key_expr: expectedKey }],
    });
    assert.deepEqual(buttons[3]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "push_struct",
          field: "cards",
          fields: {
            card_id: { kind: "literal_number", value: 2 },
            done: { kind: "literal_bool", value: false },
          },
          key_expr: expectedKey,
        },
      ],
    });
    assert.deepEqual(buttons[4]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "toggle_struct_at",
          field: "cards",
          index: { kind: "literal_number", value: 0 },
          struct_field: "done",
          key_expr: expectedKey,
        },
      ],
    });
    assert.deepEqual(buttons[5]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "remove_at", field: "cards", index_literal: 0, key_expr: expectedKey }],
    });
    assert.deepEqual(buttons[6]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "reset_struct_list", field: "cards", key_expr: expectedKey }],
    });
  });

  test("nested struct & nested struct_list useUiState support recursive dot-path access, nested setters, depth/cycle guards, and int->float promotion", () => {
    resetLambdaVarCounter();
    const { ir, decls, filteredExpr } = runWithEvalContext({}, ({ localStates }) => {
      const [otherUser] = useUiState(
        {
          name: "Grace",
          profile: {
            fullBio: "Compiler pioneer",
            level: 9,
            verified: true,
            address: { city: "NYC", zipCode: 10001 },
          },
          badges: [{ id: 1, title: "Legend" }],
        },
        "otherUser",
      );

      const [user, setUser] = useUiState(
        {
          name: "Ada",
          profile: {
            fullBio: "Rust dev",
            level: 3,
            verified: false,
            address: { city: "London", zipCode: 20002 },
          },
          badges: [{ id: 1, title: "Core" }],
        },
        "user",
      );

      const [users, setUsers] = useUiState(
        [
          {
            id: 1,
            meta: { score: 1, isActive: false },
            subtasks: [{ label: "Init", done: false }],
          },
          {
            id: 2,
            meta: { score: 2.5, isActive: true },
            subtasks: [],
          },
        ],
        "users",
      );

      // Empty array first, then non-empty nested struct_list unifies cleanly too
      useUiState(
        [
          { id: 1, items: [] },
          { id: 2, items: [{ label: "Later", weight: 1.5 }] },
        ],
        "emptyFirstList",
      );

      // Shared non-cyclic DAG object is allowed and cloned cleanly
      const sharedMeta = { tag: "ok", count: 1 };
      useUiState({ a: sharedMeta, b: sharedMeta }, "dagStruct");

      // Max depth 6 succeeds (depth 0 root -> 6 nested levels)
      useUiState(
        { d1: { d2: { d3: { d4: { d5: { d6: { leaf: "deep" } } } } } } },
        "depthSix",
      );

      // Nested boolean field works in useShortcut({ when })
      useShortcut("CmdOrCtrl+Shift+V", setUser.toggleField("profile.verified"), {
        when: user.profile.verified,
      });

      const highScoreUsers = users.filter((u) => u.meta.score.gt(1));

      const root = validateAndLowerNode(
        <Column>
          <Text>{user.profile.fullBio}</Text>
          <Text>{user.profile.address.city}</Text>
          <Text>{user.profile.level.add(1)}</Text>
          <Button onClick={setUser.setField("profile.fullBio", "Systems dev")}>SetBio</Button>
          <Button onClick={setUser.setField("profile.address.zipCode", 30303)}>SetZip</Button>
          <Button
            onClick={setUser.setField("profile", {
              fullBio: "Updated",
              level: user.profile.level.add(1),
              verified: true,
              address: { city: "Paris", zipCode: 75001 },
            })}
          >
            SetWholeProfile
          </Button>
          <Button onClick={setUser.setField("profile", otherUser.profile)}>CopyProfile</Button>
          <Button onClick={setUser.toggleField("profile.verified")}>ToggleVerified</Button>
          <Button onClick={setUser.setField("badges", [{ id: 2, title: "Lead" }])}>
            SetBadges
          </Button>
          <Button onClick={setUser.set(otherUser)}>CopyUser</Button>
          <Button
            onClick={setUsers.push({
              id: 3,
              meta: { score: 4.5, isActive: true },
              subtasks: [{ label: "Ship", done: false }],
            })}
          >
            PushUser
          </Button>
          <Button onClick={setUsers.updateAt(0, { "meta.score": 9.5 })}>UpdateNestedDot</Button>
          <Button onClick={setUsers.setFieldAt(0, "meta.score", 7.25)}>SetFieldAtNested</Button>
          <Button onClick={setUsers.toggleAt(0, "meta.isActive")}>ToggleNestedAt</Button>
          {user.badges.each((badge) => (
            <Text>{badge.title}</Text>
          ))}
          {highScoreUsers.each((item, idx) => (
            <Row>
              <Text>{item.meta.score}</Text>
              <Button onClick={setUsers.setFieldAt(idx, "meta.score", item.meta.score.add(1))}>
                Bump
              </Button>
            </Row>
          ))}
        </Column>,
      );

      // Invalid nested paths, types, and shortcut guards
      assert.throws(
        () => (setUser.setField as any)("", "x"),
        expectStaticEvalError(/Invalid struct field path "" on useUiState\("user"\)/),
      );
      assert.throws(
        () => (setUser.setField as any)(".fullBio", "x"),
        expectStaticEvalError(
          /Invalid struct field path "\.fullBio" on useUiState\("user"\): path segments cannot be empty/,
        ),
      );
      assert.throws(
        () => (setUser.setField as any)("profile.", "x"),
        expectStaticEvalError(
          /Invalid struct field path "profile\." on useUiState\("user"\): path segments cannot be empty/,
        ),
      );
      assert.throws(
        () => (setUser.setField as any)("profile..fullBio", "x"),
        expectStaticEvalError(
          /Invalid struct field path "profile\.\.fullBio" on useUiState\("user"\): path segments cannot be empty/,
        ),
      );
      assert.throws(
        () => (setUser.setField as any)("name.sub", "x"),
        expectStaticEvalError(
          /Cannot access nested path "name\.sub" on useUiState\("user"\): field "name" has kind "string", not "struct"/,
        ),
      );
      assert.throws(
        () => (setUser.setField as any)("profile.missing", "x"),
        expectStaticEvalError(/Unknown struct field "profile\.missing" on useUiState\("user"\)/),
      );
      assert.throws(
        () => (setUser.setField as any)("profile", { fullBio: "incomplete" }),
        expectStaticEvalError(/Missing required field "level" in setField\("profile", \.\.\.\)/),
      );
      assert.throws(
        () => (setUser.setField as any)("profile", "not-struct"),
        expectStaticEvalError(
          /expects a plain struct object or symbolic struct expression for "profile"/,
        ),
      );
      assert.throws(
        () => (setUser.setField as any)("profile", user.name),
        expectStaticEvalError(
          /expects a plain struct object or symbolic struct expression for "profile", got "str" expression/,
        ),
      );
      assert.throws(
        () => (setUser.toggleField as any)("profile.fullBio"),
        expectStaticEvalError(
          /toggleField\("profile\.fullBio"\) requires a boolean field, but "profile\.fullBio" has kind "string"/,
        ),
      );
      assert.throws(
        () => (setUsers.toggleAt as any)(0, "meta.score"),
        expectStaticEvalError(
          /toggleAt\(\.\.\., "meta\.score"\) requires a boolean field, but "meta\.score" has kind "float"/,
        ),
      );
      assert.throws(
        () => useShortcut("CmdOrCtrl+E", setUser.reset, { when: user.profile.fullBio as any }),
        expectStaticEvalError(
          /useShortcut\("CmdOrCtrl\+E", \.\.\., \{ when \}\) requires a boolean expression, received "str" expression/,
        ),
      );
      assert.throws(
        () => useShortcut("CmdOrCtrl+F", setUser.reset, { when: user.profile as any }),
        expectStaticEvalError(
          /useShortcut\("CmdOrCtrl\+F", \.\.\., \{ when \}\) requires a boolean expression, received "struct" expression/,
        ),
      );

      // Depth > 6 rejected
      assert.throws(
        () =>
          useUiState(
            { d1: { d2: { d3: { d4: { d5: { d6: { d7: { leaf: "too-deep" } } } } } } } } as any,
            "depthSeven",
          ),
        (err: unknown) =>
          err instanceof StaticEvalError && /Maximum struct nesting depth \(6\) exceeded/.test(err.message),
      );

      // Circular object reference rejected cleanly
      const cyclic: Record<string, unknown> = { name: "Loop" };
      cyclic.inner = cyclic;
      assert.throws(
        () => useUiState(cyclic as any, "cyclicStruct"),
        (err: unknown) =>
          err instanceof StaticEvalError && /Circular reference detected/.test(err.message),
      );

      // Non-empty string[] vs struct_list mismatch in struct_list still rejected
      assert.throws(
        () =>
          useUiState(
            [
              { id: 1, tags: ["a"] },
              { id: 2, tags: [{ label: "b" }] },
            ] as any,
            "mismatchNested",
          ),
        expectStaticEvalError(/\.tags has incompatible type "struct_list"; expected "string_list"/),
      );

      return { ir: root, decls: localStates.decls, filteredExpr: toIrExpr(highScoreUsers) };
    });

    const userDecl = decls.find((d) => d.id === "user") as Extract<
      LocalStateDecl,
      { kind: "struct" }
    >;
    assert.equal(userDecl.struct_name, "UiUser");
    assert.deepEqual(userDecl.fields, [
      { name: "name", rust_name: "name", kind: "string" },
      {
        name: "profile",
        rust_name: "profile",
        kind: "struct",
        struct_name: "UiUserProfile",
        struct_fields: [
          { name: "fullBio", rust_name: "full_bio", kind: "string" },
          { name: "level", rust_name: "level", kind: "int" },
          { name: "verified", rust_name: "verified", kind: "bool" },
          {
            name: "address",
            rust_name: "address",
            kind: "struct",
            struct_name: "UiUserProfileAddress",
            struct_fields: [
              { name: "city", rust_name: "city", kind: "string" },
              { name: "zipCode", rust_name: "zip_code", kind: "int" },
            ],
          },
        ],
      },
      {
        name: "badges",
        rust_name: "badges",
        kind: "struct_list",
        struct_name: "UiUserBadgesItem",
        struct_fields: [
          { name: "id", rust_name: "id", kind: "int" },
          { name: "title", rust_name: "title", kind: "string" },
        ],
      },
    ]);
    assert.deepEqual(userDecl.initial, {
      name: "Ada",
      profile: {
        full_bio: "Rust dev",
        level: 3,
        verified: false,
        address: { city: "London", zip_code: 20002 },
      },
      badges: [{ id: 1, title: "Core" }],
    });

    // Struct list nested int -> float promotion and empty-array unification
    const usersDecl = decls.find((d) => d.id === "users") as Extract<
      LocalStateDecl,
      { kind: "struct_list" }
    >;
    assert.equal(usersDecl.struct_name, "UiUsersItem");
    const metaField = usersDecl.fields.find((f) => f.name === "meta")!;
    assert.equal(metaField.kind, "struct");
    assert.equal(metaField.struct_name, "UiUsersItemMeta");
    assert.equal(metaField.struct_fields?.find((f) => f.name === "score")?.kind, "float");
    const subtasksField = usersDecl.fields.find((f) => f.name === "subtasks")!;
    assert.equal(subtasksField.kind, "struct_list");
    assert.equal(subtasksField.struct_name, "UiUsersItemSubtasksItem");

    const emptyFirstDecl = decls.find((d) => d.id === "empty_first_list") as Extract<
      LocalStateDecl,
      { kind: "struct_list" }
    >;
    assert.equal(emptyFirstDecl.fields.find((f) => f.name === "items")?.kind, "struct_list");

    // Symbolic nested path reads
    const texts = findNodes(ir, (n) => n.tag === "Text");
    assert.deepEqual(texts[0]?.children, [
      { kind: "state", path: ["user", "profile", "full_bio"], source: "ui" },
    ]);
    assert.deepEqual(texts[1]?.children, [
      { kind: "state", path: ["user", "profile", "address", "city"], source: "ui" },
    ]);
    // Inside users.filter(...).each(...)
    assert.deepEqual(texts[4]?.children, [
      { kind: "loop_item", var_name: "item", path: ["meta", "score"] },
    ]);

    // Filter lambda accesses nested op_var path ["meta", "score"]
    assert.deepEqual(filteredExpr, {
      kind: "op_call",
      op: "filter",
      is_list: true,
      args: [
        { kind: "state", path: ["users"], source: "ui" },
        {
          kind: "op_lambda",
          params: ["__u0"],
          body: {
            kind: "op_call",
            op: "num_gt",
            args: [
              { kind: "op_var", name: "__u0", path: ["meta", "score"] },
              { kind: "literal_number", value: 1 },
            ],
          },
        },
      ],
    });

    // Nested setter ops
    const buttons = findNodes(ir, (n) => n.tag === "Button");
    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user",
          struct_field: "profile.full_bio",
          field_path: ["profile", "full_bio"],
          value_kind: "string",
          value: { kind: "literal_string", value: "Systems dev" },
        },
      ],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user",
          struct_field: "profile.address.zip_code",
          field_path: ["profile", "address", "zip_code"],
          value_kind: "int",
          value: { kind: "literal_number", value: 30303 },
        },
      ],
    });
    assert.deepEqual(buttons[2]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user",
          struct_field: "profile",
          value_kind: "struct",
          value: {
            kind: "literal_struct",
            struct_name: "UiUserProfile",
            fields: {
              full_bio: { kind: "literal_string", value: "Updated" },
              level: {
                kind: "op_call",
                op: "num_add",
                args: [
                  { kind: "state", path: ["user", "profile", "level"], source: "ui" },
                  { kind: "literal_number", value: 1 },
                ],
              },
              verified: { kind: "literal_bool", value: true },
              address: {
                kind: "literal_struct",
                struct_name: "UiUserProfileAddress",
                fields: {
                  city: { kind: "literal_string", value: "Paris" },
                  zip_code: { kind: "literal_number", value: 75001 },
                },
              },
            },
          },
        },
      ],
    });
    assert.deepEqual(buttons[3]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user",
          struct_field: "profile",
          value_kind: "struct",
          value: { kind: "state", path: ["other_user", "profile"], source: "ui" },
        },
      ],
    });
    assert.deepEqual(buttons[4]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "toggle_struct_field",
          field: "user",
          struct_field: "profile.verified",
          field_path: ["profile", "verified"],
        },
      ],
    });
    assert.deepEqual(buttons[5]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct_field",
          field: "user",
          struct_field: "badges",
          value_kind: "struct_list",
          value: {
            kind: "literal_struct_list",
            struct_name: "UiUserBadgesItem",
            items: [
              {
                id: { kind: "literal_number", value: 2 },
                title: { kind: "literal_string", value: "Lead" },
              },
            ],
          },
        },
      ],
    });
    assert.deepEqual(buttons[6]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_struct",
          field: "user",
          value: { kind: "state", path: ["other_user"], source: "ui" },
        },
      ],
    });
    assert.deepEqual(buttons[7]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "push_struct",
          field: "users",
          fields: {
            id: { kind: "literal_number", value: 3 },
            meta: {
              kind: "literal_struct",
              struct_name: "UiUsersItemMeta",
              fields: {
                score: { kind: "literal_number", value: 4.5 },
                is_active: { kind: "literal_bool", value: true },
              },
            },
            subtasks: {
              kind: "literal_struct_list",
              struct_name: "UiUsersItemSubtasksItem",
              items: [
                {
                  label: { kind: "literal_string", value: "Ship" },
                  done: { kind: "literal_bool", value: false },
                },
              ],
            },
          },
        },
      ],
    });
    assert.deepEqual(buttons[8]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "update_struct_at",
          field: "users",
          index: { kind: "literal_number", value: 0 },
          fields: {},
          nested_fields: [
            {
              field_path: ["meta", "score"],
              struct_field: "meta.score",
              value_kind: "float",
              value: { kind: "literal_number", value: 9.5 },
            },
          ],
        },
      ],
    });
    assert.deepEqual(buttons[9]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "update_struct_at",
          field: "users",
          index: { kind: "literal_number", value: 0 },
          fields: {},
          nested_fields: [
            {
              field_path: ["meta", "score"],
              struct_field: "meta.score",
              value_kind: "float",
              value: { kind: "literal_number", value: 7.25 },
            },
          ],
        },
      ],
    });
    assert.deepEqual(buttons[10]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "toggle_struct_at",
          field: "users",
          index: { kind: "literal_number", value: 0 },
          struct_field: "meta.is_active",
          field_path: ["meta", "is_active"],
        },
      ],
    });
  });

  test("empty typed struct arrays and pinned int/float schemas via useUiState(initial, { schema }) and structSchema()", () => {
    const taskSchema = structSchema({
      id: "string",
      title: "string",
      done: "bool",
      priority: "int",
      score: "float",
      tags: "string[]",
      meta: {
        author: "string",
        views: "int",
      },
      subtasks: [{ label: "string", done: "bool" }],
    });

    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      // 1. Empty struct array with explicit schema (both via structSchema() and inline `as const`)
      const [tasks, setTasks] = useUiState([], { name: "tasks", schema: taskSchema });
      const [inlineTyped, setInlineTyped] = useUiState([], {
        name: "inlineTyped",
        schema: {
          id: "string",
          done: "bool",
          score: "float",
          meta: { author: "string", views: "int" },
        } as const,
      });
      // Compile-time type checks (verified by tsc without `any`):
      const _checkInlineId: StrInput = inlineTyped.map((it) => it.id).get(0).unwrapOr("");
      const _checkInlinePush = setInlineTyped.push({
        id: "x",
        done: false,
        score: 1.5,
        meta: { author: "Ada", views: 3 },
      });
      const _checkInlineNested = setInlineTyped.setFieldAt(0, "meta.views", 5);
      void _checkInlineId;
      void _checkInlinePush;
      void _checkInlineNested;

      // 2. Empty array WITHOUT schema remains string_list for backwards compatibility
      useUiState([], "legacyEmptyStrings");

      // 3. Non-empty struct array pinning integer literal `1` as `float` via schema
      useUiState([{ id: "a", score: 1 }], {
        name: "pinnedList",
        schema: { id: "string", score: "float" },
      });

      // 4. Single struct pinning integer literal `0` as `float` via schema + empty nested struct_list
      const [metrics, setMetrics] = useUiState(
        { label: "CPU", usage: 0, samples: [] },
        {
          name: "metrics",
          schema: { label: "string", usage: "float", samples: [{ ts: "int", val: "float" }] },
        },
      );

      const root = validateAndLowerNode(
        <Column>
          <Text>{metrics.usage.format("%")}</Text>
          <Button onClick={setMetrics.setField("usage", 42.5)}>SetUsage</Button>
          <Button
            onClick={setTasks.push({
              id: "t1",
              title: "Write tests",
              done: false,
              priority: 1,
              score: 9.5,
              tags: ["core"],
              meta: { author: "Ada", views: 0 },
              subtasks: [{ label: "Unit", done: true }],
            })}
          >
            AddTask
          </Button>
          <Button onClick={setTasks.setFieldAt(0, "meta.views", 10)}>IncViews</Button>
          {tasks.each((t) => (
            <Row>
              <Text>{t.title}</Text>
              <Text>{t.meta.author}</Text>
            </Row>
          ))}
        </Column>,
      );

      // Invalid schema / option / initial value errors
      assert.throws(
        () => useUiState([], { schema: {} as any }),
        expectStaticEvalError(/schema cannot be an empty object; define at least one typed field/),
      );
      assert.throws(
        () => useUiState([], { schema: { bad: "number" } as any }),
        expectStaticEvalError(/Invalid schema field kind "number" for ".*\.bad"/),
      );
      assert.throws(
        () => useUiState([], { schema: { badList: [] } as any }),
        expectStaticEvalError(/Invalid struct-list schema for ".*\.badList"/),
      );
      assert.throws(
        () => useUiState([], { schema: { badList: [{ a: "int" }, { b: "int" }] } as any }),
        expectStaticEvalError(/Invalid struct-list schema for ".*\.badList"/),
      );
      assert.throws(
        () => useUiState([], { schema: { fooBar: "int", foo_bar: "int" } as any }),
        expectStaticEvalError(/Duplicate normalized struct field "foo_bar" in .* schema/),
      );
      assert.throws(
        () => useUiState(42 as any, { schema: { a: "int" } }),
        expectStaticEvalError(
          /useUiState\(\.\.\., \{ schema \}\) can only be used with a plain struct object or an array of struct objects/,
        ),
      );
      assert.throws(
        () => useUiState([{ count: 1.5 }], { schema: { count: "int" } }),
        expectStaticEvalError(/\.count expects a finite integer initial value per "int" schema/),
      );
      assert.throws(
        () => useUiState([{ id: "1" }] as any, { schema: { id: "string", title: "string" } }),
        expectStaticEvalError(/is missing required schema field "title"/),
      );
      assert.throws(
        () => useUiState([{ id: "1", extra: true }] as any, { schema: { id: "string" } }),
        expectStaticEvalError(/Unknown struct field "extra" in .*Expected schema fields: id/),
      );
      assert.throws(
        () => useUiState(["not-an-object"] as any, { schema: { id: "string" } }),
        expectStaticEvalError(/must be a plain struct object matching the declared schema/),
      );
      assert.throws(
        () => useUiState([], { shema: { id: "string" } } as any),
        expectStaticEvalError(/Unknown useUiState\(\) option "shema"\. Supported options: name, schema/),
      );
      assert.throws(
        () => useUiState([], { name: 123 as any }),
        expectStaticEvalError(/useUiState\(\) option "name" must be a string/),
      );
      assert.throws(
        () => useUiState([], 123 as any),
        expectStaticEvalError(/useUiState\(\) 2nd argument must be a string field name or an options object/),
      );

      // Circular schema rejected
      const cycSchema: Record<string, unknown> = { id: "string" };
      cycSchema.next = cycSchema;
      assert.throws(
        () => useUiState([], { schema: cycSchema as any }),
        (err: unknown) =>
          err instanceof StaticEvalError && /Circular reference detected/.test(err.message),
      );

      // Schema depth > 6 rejected
      assert.throws(
        () =>
          useUiState([], {
            schema: {
              d1: { d2: { d3: { d4: { d5: { d6: { d7: { leaf: "string" } } } } } } },
            } as any,
          }),
        (err: unknown) =>
          err instanceof StaticEvalError && /Maximum struct schema nesting depth \(6\)/.test(err.message),
      );

      return { ir: root, decls: localStates.decls };
    });

    const tasksDecl = decls.find((d) => d.id === "tasks") as Extract<
      LocalStateDecl,
      { kind: "struct_list" }
    >;
    assert.deepEqual(tasksDecl, {
      id: "tasks",
      kind: "struct_list",
      struct_name: "UiTasksItem",
      fields: [
        { name: "id", rust_name: "id", kind: "string" },
        { name: "title", rust_name: "title", kind: "string" },
        { name: "done", rust_name: "done", kind: "bool" },
        { name: "priority", rust_name: "priority", kind: "int" },
        { name: "score", rust_name: "score", kind: "float" },
        { name: "tags", rust_name: "tags", kind: "string_list" },
        {
          name: "meta",
          rust_name: "meta",
          kind: "struct",
          struct_name: "UiTasksItemMeta",
          struct_fields: [
            { name: "author", rust_name: "author", kind: "string" },
            { name: "views", rust_name: "views", kind: "int" },
          ],
        },
        {
          name: "subtasks",
          rust_name: "subtasks",
          kind: "struct_list",
          struct_name: "UiTasksItemSubtasksItem",
          struct_fields: [
            { name: "label", rust_name: "label", kind: "string" },
            { name: "done", rust_name: "done", kind: "bool" },
          ],
        },
      ],
      initial: [],
    });

    const legacyDecl = decls.find((d) => d.id === "legacy_empty_strings");
    assert.deepEqual(legacyDecl, {
      id: "legacy_empty_strings",
      kind: "string_list",
      initial: [],
    });

    const pinnedListDecl = decls.find((d) => d.id === "pinned_list") as Extract<
      LocalStateDecl,
      { kind: "struct_list" }
    >;
    assert.equal(pinnedListDecl.fields.find((f) => f.name === "score")?.kind, "float");

    const metricsDecl = decls.find((d) => d.id === "metrics") as Extract<
      LocalStateDecl,
      { kind: "struct" }
    >;
    assert.equal(metricsDecl.fields.find((f) => f.name === "usage")?.kind, "float");
    assert.equal(metricsDecl.fields.find((f) => f.name === "samples")?.kind, "struct_list");

    const texts = findNodes(ir, (n) => n.tag === "Text");
    assert.deepEqual(texts[2]?.children, [
      { kind: "loop_item", var_name: "item", path: ["meta", "author"] },
    ]);
  });

  test("dynamic transform style props, hoverStyle, and darkStyle lower cleanly into dynamic_styles, dynamic_states, dynamic_dark_styles, states, and dark.props", () => {
    // Verify all 7 transform keys in DYNAMIC_STYLE_PROP_MAP
    assert.deepEqual(DYNAMIC_STYLE_PROP_MAP.scale, { irKey: "scale", kind: "num" });
    assert.deepEqual(DYNAMIC_STYLE_PROP_MAP.scaleX, { irKey: "scale_x", kind: "num" });
    assert.deepEqual(DYNAMIC_STYLE_PROP_MAP.scaleY, { irKey: "scale_y", kind: "num" });
    assert.deepEqual(DYNAMIC_STYLE_PROP_MAP.rotate, { irKey: "rotate", kind: "num" });
    assert.deepEqual(DYNAMIC_STYLE_PROP_MAP.translateX, { irKey: "translate_x", kind: "num" });
    assert.deepEqual(DYNAMIC_STYLE_PROP_MAP.translateY, { irKey: "translate_y", kind: "num" });
    assert.deepEqual(DYNAMIC_STYLE_PROP_MAP.transform, { irKey: "transform", kind: "str" });

    const { ir } = withStylePlugin(mockStylePlugin, () =>
      runWithEvalContext({}, () => {
        const [s] = useUiState(1.0, "s");
        const [sx] = useUiState(1.0, "sx");
        const [sy] = useUiState(1.0, "sy");
        const [deg] = useUiState(0, "deg");
        const [tx] = useUiState(0, "tx");
        const [ty] = useUiState(0, "ty");
        const [tf] = useUiState("translateX(0px)", "tf");
        const [hoverBg] = useUiState("#2563eb", "hoverBg");
        const [darkBg] = useUiState("#0f172a", "darkBg");
        const [darkFg] = useUiState("#f8fafc", "darkFg");
        const [active] = useUiState(false, "active");

        const root = validateAndLowerNode(
          <Column>
            <Container
              style={{
                scale: s,
                scaleX: sx,
                scaleY: sy,
                rotate: deg,
                translateX: tx,
                translateY: ty,
                transform: tf,
              }}
            >
              <Text>Transforms</Text>
            </Container>
            <Container
              class="bg-blue-600 dark:bg-neutral-800"
              style={{ scale: 1.0, rotate: 15 }}
              hoverStyle={{
                backgroundColor: "#1d4ed8",
                borderColor: hoverBg,
                scale: 1.05,
              }}
              darkStyle={{
                backgroundColor: "#000000",
                color: darkFg,
                opacity: s,
              }}
            >
              <Text darkStyle={{ color: darkBg }}>Card</Text>
            </Container>
            <Button
              class="bg-blue-600 hover:bg-blue-500"
              hoverStyle={{ backgroundColor: hoverBg, translateY: ty }}
              darkStyle={{ backgroundColor: darkBg }}
            >
              Action
            </Button>
          </Column>,
        );

        // Error cases for transforms, hoverStyle, and darkStyle
        assert.throws(
          () => validateAndLowerNode(<Container style={{ scale: hoverBg as any }} />),
          expectStaticEvalError(
            /Dynamic style "scale" on <Container> expects a numeric expression, got "str" expression/,
          ),
        );
        assert.throws(
          () => validateAndLowerNode(<Container style={{ rotate: active as any }} />),
          expectStaticEvalError(
            /Dynamic style "rotate" on <Container> expects a numeric expression, got "bool" expression/,
          ),
        );
        assert.throws(
          () => validateAndLowerNode(<Container style={{ transform: s as any }} />),
          expectStaticEvalError(
            /Dynamic style "transform" on <Container> expects a string\/color expression, got "num" expression/,
          ),
        );
        assert.throws(
          () => validateAndLowerNode(<Container style={{ scale: "big" as any }} />),
          expectStaticEvalError(
            /Transform style "scale" on <Container style=\{\{ \.\.\. \}\}> expects a finite number or symbolic numeric expression/,
          ),
        );
        assert.throws(
          () => validateAndLowerNode(<Container style={{ rotate: Number.NaN }} />),
          expectStaticEvalError(
            /Transform style "rotate" on <Container style=\{\{ \.\.\. \}\}> expects a finite number or symbolic numeric expression/,
          ),
        );
        assert.throws(
          () => validateAndLowerNode(<Container style={{ transform: 42 as any }} />),
          expectStaticEvalError(
            /Transform style "transform" on <Container style=\{\{ \.\.\. \}\}> expects a non-empty string or symbolic string expression/,
          ),
        );
        assert.throws(
          () => validateAndLowerNode(<Container style={{ transform: "" }} />),
          expectStaticEvalError(
            /Transform style "transform" on <Container style=\{\{ \.\.\. \}\}> expects a non-empty string or symbolic string expression/,
          ),
        );
        assert.throws(
          () => validateAndLowerNode(<Container hoverStyle={"bad" as any} />),
          expectStaticEvalError(/Expected plain CSS style object for <Container hoverStyle=\{\{ \.\.\. \}\}>/),
        );
        assert.throws(
          () => validateAndLowerNode(<Container darkStyle={123 as any} />),
          expectStaticEvalError(/Expected plain CSS style object for <Container darkStyle=\{\{ \.\.\. \}\}>/),
        );
        assert.throws(
          () => validateAndLowerNode(<Container hoverStyle={{ backgroundColor: s as any }} />),
          expectStaticEvalError(
            /Dynamic style "backgroundColor" on <Container> expects a string\/color expression, got "num" expression/,
          ),
        );
        assert.throws(
          () => validateAndLowerNode(<Container darkStyle={{ opacity: hoverBg as any }} />),
          expectStaticEvalError(
            /Dynamic style "opacity" on <Container> expects a numeric expression, got "str" expression/,
          ),
        );
        assert.throws(
          () => validateAndLowerNode(<Container hoverStyle={{ boxShadow: hoverBg as any }} />),
          expectStaticEvalError(/Dynamic inline style "boxShadow" is not supported on <Container>/),
        );
        assert.throws(
          () =>
            validateAndLowerNode(
              // @ts-expect-error hoverStyle only allows visual style props
              <Button hoverStyle={{ padding: 20 }}>No</Button>,
            ),
          expectStaticEvalError(
            /"hoverStyle" variant on <Button> cannot override prop "padding"\. "hoverStyle" supports visual style props only/,
          ),
        );
        assert.throws(
          () =>
            validateAndLowerNode(
              // @ts-expect-error darkStyle only allows visual style props
              <Container darkStyle={{ padding: 20 }} />,
            ),
          expectStaticEvalError(
            /"dark:" variant on <Container> cannot override prop "padding"\. "dark:" supports visual style props only/,
          ),
        );

        return { ir: root };
      }),
    );

    const containers = findNodes(ir, (n) => n.tag === "Container");
    assert.deepEqual(containers[0]?.dynamic_styles, {
      scale: { kind: "state", path: ["s"], source: "ui" },
      scale_x: { kind: "state", path: ["sx"], source: "ui" },
      scale_y: { kind: "state", path: ["sy"], source: "ui" },
      rotate: { kind: "state", path: ["deg"], source: "ui" },
      translate_x: { kind: "state", path: ["tx"], source: "ui" },
      translate_y: { kind: "state", path: ["ty"], source: "ui" },
      transform: { kind: "state", path: ["tf"], source: "ui" },
    });

    // Container 1: static transforms in dynamic_styles, mixed static+dynamic hoverStyle & darkStyle
    assert.deepEqual(containers[1]?.dynamic_styles, {
      scale: { kind: "number", value: 1 },
      rotate: { kind: "number", value: 15 },
    });
    assert.deepEqual(containers[1]?.states?.hovered, {
      bg: { kind: "color", r: 0x1d, g: 0x4e, b: 0xd8 },
    });
    assert.deepEqual(containers[1]?.dynamic_states, {
      hovered: {
        border_color: { kind: "state", path: ["hover_bg"], source: "ui" },
        scale: { kind: "number", value: 1.05 },
      },
    });
    // darkStyle static bg overrides class dark:bg-neutral-800
    assert.deepEqual(containers[1]?.dark?.props, {
      bg: { kind: "color", r: 0, g: 0, b: 0 },
    });
    assert.deepEqual(containers[1]?.dynamic_dark_styles, {
      color: { kind: "state", path: ["dark_fg"], source: "ui" },
      opacity: { kind: "state", path: ["s"], source: "ui" },
    });

    // Button: class hover:bg-blue-500 preserved in states.hovered, dynamic hoverStyle & darkStyle lowered cleanly
    const btn = findNodes(ir, (n) => n.tag === "Button")[0]!;
    assert.deepEqual(btn.states?.hovered?.bg, { kind: "color", r: 0x3b, g: 0x82, b: 0xf6 });
    assert.deepEqual(btn.dynamic_states, {
      hovered: {
        bg: { kind: "state", path: ["hover_bg"], source: "ui" },
        translate_y: { kind: "state", path: ["ty"], source: "ui" },
      },
    });
    assert.deepEqual(btn.dynamic_dark_styles, {
      bg: { kind: "state", path: ["dark_bg"], source: "ui" },
    });

    // XML serializer includes dynamic transforms, dynamic hover, and dynamic dark attributes
    const xml = renderIrToXml(ir);
    assert.match(xml, /dyn:scale="self\.s"/);
    assert.match(xml, /dyn:rotate="self\.deg"/);
    assert.match(xml, /dyn:transform="self\.tf"/);
    assert.match(xml, /dyn:hover:bg="self\.hover_bg"/);
    assert.match(xml, /dyn:hover:translate_y="self\.ty"/);
    assert.match(xml, /dyn:dark:bg="self\.dark_bg"/);

    // DevTools manifest detects dynamic hover & dark styles
    const manifest = collectDevToolsManifest(
      {
        appDir: "app",
        layouts: [],
        pages: [
          {
            segments: [],
            tsxPath: "app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: { version: 1, kind: "page", source: "app/page.tsx", root: ir },
          },
        ],
        parallelSlots: [],
      },
      { engine: "gpui" },
    );
    const rootElem = manifest.elements[0]!;
    const cardTextElem = rootElem.children[1]!.children[0]!;
    assert.equal(cardTextElem.tag, "Text");
    assert.equal(cardTextElem.hasDark, true);
    const btnElem = rootElem.children[2]!;
    assert.equal(btnElem.tag, "Button");
    assert.equal(btnElem.hasHover, true);
    assert.equal(btnElem.hasDark, true);
  });

  test("@draki/virtual auto-measurement hook & IR contract lowers measureItems and onMeasureItem across List, Grid, and Table", () => {
    const onMeasureContract = createContractAction<[index: number, size: number]>("ItemMeasured", {
      payload: true,
    });

    const { listNode, gridNode, tableNode, hookConfig } = runWithEvalContext({}, () => {
      const [items] = useUiState([{ id: 1, title: "Row 1" }], "items");
      const v = useVirtualizer({
        id: "feed",
        count: items.len(),
        estimateSize: 56,
        measureItems: true,
        onMeasureItem: onMeasureContract,
      });

      const listNode = validateAndLowerNode(
        <VirtualList
          virtualizer={v}
          items={items}
          renderItem={(item) => <Text>{item.title}</Text>}
        />,
      );

      const gridNode = validateAndLowerNode(
        <VirtualGrid
          id="cards"
          items={items}
          estimateSize={120}
          measureItems={true}
          onMeasureItem={onMeasureContract}
          renderItem={(item) => <Text>{item.title}</Text>}
        />,
      );

      const tableNode = validateAndLowerNode(
        <VirtualTable
          id="tbl"
          items={items}
          estimateRowHeight={44}
          measureItems={true}
          onMeasureItem={onMeasureContract}
          columns={[{ id: "title", header: "Title", cell: (item) => item.title }]}
        />,
      );

      // Validation errors
      assert.throws(
        () =>
          useVirtualizer({
            count: 10,
            estimateSize: 40,
            measureItems: "yes" as any,
          }),
        expectStaticEvalError(/useVirtualizer\(\) option "measureItems" must be a boolean/),
      );
      assert.throws(
        () =>
          useVirtualizer({
            count: 10,
            estimateSize: 40,
            onMeasureItem: (() => {}) as any,
          }),
        expectStaticEvalError(
          /useVirtualizer\(\) option "onMeasureItem" must be a declarative Draki action or event handler/,
        ),
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList
              items={items}
              measureItems={"bad" as any}
              renderItem={(it) => <Text>{it.title}</Text>}
            />,
          ),
        expectStaticEvalError(/<VirtualList measureItems=\{\.\.\.\}> requires a boolean/),
      );
      assert.throws(
        () =>
          validateAndLowerNode(
            <VirtualList
              items={items}
              onMeasureItem={(() => {}) as any}
              renderItem={(it) => <Text>{it.title}</Text>}
            />,
          ),
        expectStaticEvalError(
          /<VirtualList onMeasureItem=\{\.\.\.\}> must be a declarative Draki action or event handler/,
        ),
      );

      return { listNode, gridNode, tableNode, hookConfig: v.config };
    });

    assert.equal(hookConfig.measureItems, true);
    assert.equal(hookConfig.onMeasureItem, onMeasureContract);

    const listSpec = readVirtualSpec(listNode, "virtual_list");
    assert.equal(listSpec.measureItems, true);
    assert.deepEqual(listNode.props.on_measure_item, {
      kind: "contract_action",
      variant: "ItemMeasured",
      acceptsPayload: true,
    });

    const gridSpec = readVirtualSpec(gridNode, "virtual_grid");
    assert.equal(gridSpec.measureItems, true);
    assert.deepEqual(gridNode.props.on_measure_item, {
      kind: "contract_action",
      variant: "ItemMeasured",
      acceptsPayload: true,
    });

    const tableSpec = readVirtualSpec(tableNode, "virtual_table");
    assert.equal(tableSpec.measureItems, true);
    assert.deepEqual(tableNode.props.on_measure_item, {
      kind: "contract_action",
      variant: "ItemMeasured",
      acceptsPayload: true,
    });

    // Shared helper emits on_measure_item callback for Wave 2 engine emitters
    let receivedEventOpts: unknown;
    const mockHelpers = {
      emitEventCallback(opts: Parameters<EngineEmitHelpers["emitEventCallback"]>[0]) {
        receivedEventOpts = opts;
        return `|${opts.eventParam}: ${opts.eventType}| Msg::ItemMeasured(${opts.payloadExpr})`;
      },
    } as EngineEmitHelpers;
    const emitted = emitOnMeasureItemCallback(listNode, mockHelpers);
    assert.equal(
      emitted,
      "|__measurement: draki_plugin_virtual::VirtualItemMeasurement| Msg::ItemMeasured(__measurement)",
    );
    assert.deepEqual(receivedEventOpts, {
      val: listNode.props.on_measure_item,
      tag: "VirtualList",
      propName: "onMeasureItem",
      eventParam: "__measurement",
      eventType: "draki_plugin_virtual::VirtualItemMeasurement",
      payloadExpr: "__measurement",
    });
  });
});
