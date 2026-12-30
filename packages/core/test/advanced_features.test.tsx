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
  For,
  Input,
  Markdown,
  Row,
  Show,
  StaticEvalError,
  Text,
  TextEditor,
  batch,
  createStateProxy,
  evaluatePageFile,
  renderIrToXml,
  runWithEvalContext,
  useEngine,
  useMarkdown,
  useShortcut,
  useTextEditor,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  type IrNode,
  type LocalStateDecl,
  type StrInput,
} from "../src/index.ts";
import { resetLambdaVarCounter, toIrExpr } from "../src/ops.ts";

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
      scoped_by_index: true,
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
      key_expr: innerKey,
    });
    const tselNode = findNodes(nestedIr, (n) => n.attrs?.["data-tsel"] !== undefined)[0]!;
    assert.deepEqual(tselNode.attrs?.["data-tsel"], {
      kind: "state",
      path: ["tag_sel"],
      source: "ui",
      index_var: "index_1",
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
      StaticEvalError,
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
      StaticEvalError,
    );

    // 5. Invalid key expressions rejected
    const badKeys: unknown[] = [
      "static-not-fn",
      null,
      123,
      () => null,
      () => undefined,
      () => ({ plain: true }),
      () => () => "fn",
      () => "static-literal",
      () => 42,
      () => true,
    ];
    for (const badKey of badKeys) {
      assert.throws(
        () =>
          runWithEvalContext({}, () =>
            validateAndLowerNode(
              <For each={state.groups} key={badKey as any}>
                {(g) => <Text>{g.id}</Text>}
              </For>,
            ),
          ),
        StaticEvalError,
        `Expected bad key ${String(badKey)} to throw StaticEvalError`,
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
      StaticEvalError,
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
      StaticEvalError,
    );
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [todos] = useUiState([{ id: 1, title: "A", done: false }], "todos");
          return todos.each((t) => <Text>{t.title}</Text>, { key: "bad" as any });
        }),
      StaticEvalError,
    );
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
      assert.throws(() => (setProfile.setField as (f: string, v: unknown) => unknown)("missing", "x"), StaticEvalError);
      assert.throws(() => setProfile.setField("age", "not-num" as any), StaticEvalError);
      assert.throws(() => setProfile.setField("age", otherName as any), StaticEvalError);
      assert.throws(() => setProfile.setField("age", Number.NaN), StaticEvalError);
      assert.throws(() => setProfile.setField("isActive", 1 as any), StaticEvalError);
      assert.throws(() => setProfile.setField("tags", [1, 2] as any), StaticEvalError);
      assert.throws(() => setProfile.toggleField("fullName" as any), StaticEvalError);
      assert.throws(() => setProfile.toggleField("missing" as any), StaticEvalError);
      assert.throws(
        () => useShortcut("CmdOrCtrl+B", setProfile.reset, { when: profile.fullName as any }),
        StaticEvalError,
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
    const invalidStructs: unknown[] = [
      {},
      new Date(),
      new Map(),
      { fn: () => {} },
      { nested: { a: 1 } },
      { badNum: Number.NaN },
      { badInf: Number.POSITIVE_INFINITY },
      { nums: [1, 2] },
      { nil: null },
      { fooBar: 1, foo_bar: 2 },
    ];
    for (const bad of invalidStructs) {
      assert.throws(
        () => runWithEvalContext({}, () => useUiState(bad as any, "bad")),
        StaticEvalError,
        `Expected invalid struct ${String(bad)} to throw`,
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
        assert.throws(() => setTodos.push({ id: 3, title: "Only2" } as any), StaticEvalError);
        assert.throws(
          () => setTodos.push({ id: 3, title: "X", done: false, weight: 1, extra: 1 } as any),
          StaticEvalError,
        );
        assert.throws(() => setTodos.updateAt(0, {}), StaticEvalError);
        assert.throws(() => setTodos.updateAt(0, { unknown: 1 } as any), StaticEvalError);
        assert.throws(() => setTodos.updateAt(-1, { done: true }), StaticEvalError);
        assert.throws(() => setTodos.updateAt(1.5, { done: true }), StaticEvalError);
        assert.throws(() => setTodos.updateAt(draft as any, { done: true }), StaticEvalError);
        assert.throws(() => setTodos.toggleAt(0, "title" as any), StaticEvalError);
        assert.throws(() => setTodos.toggleAt(0, "missing" as any), StaticEvalError);
        assert.throws(() => setTodos.removeAt(-1), StaticEvalError);
        assert.throws(() => setTodos.removeAt(draft as any), StaticEvalError);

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
      assert.throws(() => useUiState([{ id: 1 }, { other: 2 }] as any), StaticEvalError);
    });

    // Invalid struct list declarations throw StaticEvalError
    const invalidLists: unknown[] = [
      [{}],
      [1, 2, 3],
      [{ id: 1 }, "not-an-object"],
      [{ id: 1 }, { id: 2, extra: true }],
      [{ id: 1, title: "a" }, { id: 2 }],
      [{ id: 1, title: "a" }, { id: "two", title: "b" }],
      [{ id: 1, tags: ["a"] }, { id: 2, tags: "not-list" }],
    ];
    for (const bad of invalidLists) {
      assert.throws(
        () => runWithEvalContext({}, () => useUiState(bad as any, "badList")),
        StaticEvalError,
        `Expected invalid struct list to throw`,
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
        () => validateAndLowerNode(<Container style={{ cursor: fg as any }} />),
        StaticEvalError,
      );
      // Mismatched expression types throw StaticEvalError
      assert.throws(
        () => validateAndLowerNode(<Container style={{ width: fg as any }} />),
        StaticEvalError,
      );
      assert.throws(
        () => validateAndLowerNode(<Container style={{ backgroundColor: w as any }} />),
        StaticEvalError,
      );
      assert.throws(
        () => validateAndLowerNode(<Container style={{ opacity: active as any }} />),
        StaticEvalError,
      );
      // Action binding rejected in style
      assert.throws(
        () => validateAndLowerNode(<Container style={{ width: setActive.toggle as any }} />),
        StaticEvalError,
      );
      // Root state proxy rejected
      const rawState = createStateProxy<{ x: number }>();
      assert.throws(
        () => validateAndLowerNode(<Container style={{ width: rawState as any }} />),
        StaticEvalError,
      );
      // Loop index rejected on string/color style prop
      assert.throws(
        () =>
          validateAndLowerNode(
            <For each={items}>
              {(_it, idx) => <Container style={{ color: idx as any }} />}
            </For>,
          ),
        StaticEvalError,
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

  test("DEFAULT_ENGINE_CAPABILITIES enables gpui.nativeLottie and web.nativeTooltipNode", () => {
    assert.equal(DEFAULT_ENGINE_CAPABILITIES.gpui?.nativeLottie, true);
    assert.equal(DEFAULT_ENGINE_CAPABILITIES.web?.nativeTooltipNode, true);

    const gpuiCaps = runWithEvalContext({ engine: "gpui" }, () => useEngine().capabilities);
    assert.equal(gpuiCaps.nativeLottie, true);

    const webCaps = runWithEvalContext({ engine: "web" }, () => useEngine().capabilities);
    assert.equal(webCaps.nativeTooltipNode, true);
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
});
