/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { generateContractTs, parseRustContract } from "../src/contract.ts";
import { assertNoDynamicStateBranching } from "../src/guard.ts";
import { parseCssLength } from "../src/style/values.ts";
import {
  Button,
  Column,
  ComboBox,
  Container,
  For,
  Input,
  Markdown,
  PaneGrid,
  QrCode,
  Row,
  ScrollArea,
  Show,
  Slider,
  StaticEvalError,
  Table,
  Text,
  TextEditor,
  Tooltip,
  batch,
  clipboard,
  createContext,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  defineHook,
  dialog,
  focus,
  getActiveEvalSession,
  pluginEffect,
  renderIrToXml,
  runInEvalSession,
  runWithEvalContext,
  setActiveStylePlugin,
  useContext,
  useId,
  useMarkdown,
  useRoute,
  useScopedId,
  useShortcut,
  useTextEditor,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  withHookScope,
  type BoolExpr,
  type DrakiChild,
  type IrNode,
  type ListExpr,
  type NumExpr,
  type StrExpr,
  type StrInput,
} from "../src/index.ts";
import { resetLambdaVarCounter, toIrExpr } from "../src/ops.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";

function findNodes(node: IrNode, predicate: (n: IrNode) => boolean, out: IrNode[] = []): IrNode[] {
  if (predicate(node)) out.push(node);
  for (const child of node.children) {
    if (child.kind === "node") findNodes(child.node, predicate, out);
  }
  for (const val of Object.values(node.props)) {
    if (val.kind === "node") findNodes(val.node, predicate, out);
    else if (val.kind === "table_spec") {
      for (const col of val.columns) {
        if (col.header_node) findNodes(col.header_node, predicate, out);
        if (col.cell) findNodes(col.cell, predicate, out);
        if (col.static_cells) {
          for (const sc of col.static_cells) findNodes(sc, predicate, out);
        }
      }
    } else if (val.kind === "pane_grid_spec") {
      for (const pane of val.panes) findNodes(pane.body, predicate, out);
    }
  }
  return out;
}

describe("@draki/core Wave 1: Context, scoped state, loop state, dynamic setters, struct lists, nested For, arithmetic, attrs", () => {
  before(() => {
    setActiveStylePlugin(mockStylePlugin);
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("createContext / useContext flows top-down through lazy JSX expansion, nested providers, fallbacks, For, Tooltip, Table, and unwinds on throw", () => {
    const LabelCtx = createContext<string | undefined>("default-val");

    function Reader() {
      const value = useContext(LabelCtx);
      return <Text>{value === undefined ? "explicit-undef" : value}</Text>;
    }

    function ThrowingChild(): never {
      throw new Error("ctx-boom");
    }

    function MaybeNull({ show }: { show: boolean }) {
      return show ? <Reader /> : null;
    }

    function FragmentChild() {
      return (
        <>
          <Reader />
          <Reader />
        </>
      );
    }

    // Default value outside any Provider
    const defaultIr = validateAndLowerNode(<Reader />);
    assert.deepEqual(defaultIr.children, [{ kind: "text", value: "default-val" }]);

    // Nested providers, explicit undefined override, Fragment children, Show fallback, For, Tooltip, Table
    const state = createStateProxy<{ open: boolean; items: string[] }>();
    const ir = validateAndLowerNode(
      <Column>
        <Reader />
        <LabelCtx.Provider value="outer">
          <Reader />
          <LabelCtx.Provider value="inner">
            <FragmentChild />
          </LabelCtx.Provider>
          <LabelCtx.Provider value={undefined}>
            <Reader />
          </LabelCtx.Provider>
          <MaybeNull show={false} />
          <MaybeNull show={true} />
          <Show when={state.open} fallback={<Reader />}>
            <Reader />
          </Show>
          <For each={state.items}>{() => <Reader />}</For>
          <Tooltip content={<Reader />}>
            <Reader />
          </Tooltip>
          <Table
            rows={[{ id: 1 }]}
            columns={[{ header: <Reader />, render: () => <Reader /> }]}
          />
        </LabelCtx.Provider>
        <Reader />
      </Column>,
    );

    const texts = findNodes(ir, (n) => n.tag === "Text").map((n) =>
      n.children.map((c) => (c.kind === "text" ? c.value : "?")).join(""),
    );
    assert.deepEqual(texts, [
      "default-val",
      "outer",
      "inner",
      "inner",
      "explicit-undef",
      "outer",
      "outer", // Show child
      "outer", // Show fallback
      "outer", // For body
      "outer", // Tooltip trigger
      "outer", // Tooltip content
      "outer", // Table header
      "outer", // Table cell
      "default-val",
    ]);

    // Exception inside Provider unwinds context stack cleanly
    assert.throws(
      () =>
        validateAndLowerNode(
          <LabelCtx.Provider value="leaked">
            <ThrowingChild />
          </LabelCtx.Provider>,
        ),
      /ctx-boom/,
    );
    const afterThrowIr = validateAndLowerNode(<Reader />);
    assert.deepEqual(afterThrowIr.children, [{ kind: "text", value: "default-val" }]);

    // Async component is still rejected during lazy expansion
    async function AsyncBad() {
      return <Text>Async</Text>;
    }
    assert.throws(
      () => validateAndLowerNode(<AsyncBad />),
      (err: unknown) => err instanceof StaticEvalError && /returned a Promise/.test(err.message),
    );
  });

  test("component-scoped useUiState / useTextEditor / useMarkdown isolates repeated components while preserving root names & same-component duplicate errors", () => {
    function AccordionPanel({ title, children }: { title: string; children?: DrakiChild }) {
      const [open, setOpen] = useUiState(false, "open");
      return (
        <Column>
          <Button onClick={setOpen.toggle}>{title}</Button>
          <Show when={open}>{children}</Show>
        </Column>
      );
    }

    function RichNote() {
      const editor = useTextEditor("hi", "notes");
      const preview = useMarkdown("# hi", "preview");
      return (
        <Column>
          <TextEditor content={editor} />
          <Markdown items={preview} />
        </Column>
      );
    }

    // Root depth 0 keeps exact unprefixed names; repeated child components allocate distinct snake_case fields
    const { decls, ir } = runWithEvalContext({}, ({ localStates }) => {
      const [open] = useUiState(true, "open");
      const [modalOpen] = useUiState(false, "modalOpen");
      const root = validateAndLowerNode(
        <Column>
          <Show when={open}>
            <Text>Root open</Text>
          </Show>
          <Show when={modalOpen}>
            <Text>Modal open</Text>
          </Show>
          <AccordionPanel title="First">
            <Text>Body 1</Text>
          </AccordionPanel>
          <AccordionPanel title="Second">
            <Text>Body 2</Text>
          </AccordionPanel>
          <RichNote />
          <RichNote />
        </Column>,
      );
      return { decls: localStates.decls, ir: root };
    });

    assert.equal(decls[0]?.id, "open");
    assert.equal(decls[1]?.id, "modal_open");

    const accordionIds = decls.slice(2, 4).map((d) => d.id);
    assert.equal(accordionIds.length, 2);
    assert.notEqual(accordionIds[0], accordionIds[1]);
    for (const id of accordionIds) {
      assert.match(id, /^[a-z][a-z0-9_]*_open$/);
      assert.notEqual(id, "open");
    }

    // Verify each AccordionPanel button toggles its own distinct field
    const buttons = findNodes(ir, (n) => n.tag === "Button");
    assert.equal(buttons.length, 2);
    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "toggle", field: accordionIds[0]! }],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "toggle", field: accordionIds[1]! }],
    });

    // RichNote instances get distinct editor & markdown fields
    const editorDecls = decls.filter((d) => d.kind === "text_editor");
    const mdDecls = decls.filter((d) => d.kind === "markdown_items");
    assert.equal(editorDecls.length, 2);
    assert.notEqual(editorDecls[0]!.id, editorDecls[1]!.id);
    assert.equal(mdDecls.length, 2);
    assert.notEqual(mdDecls[0]!.id, mdDecls[1]!.id);

    // Duplicate explicit name at root depth 0 still throws StaticEvalError
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          useUiState(false, "dup");
          useUiState(true, "dup");
        }),
      (err: unknown) => err instanceof StaticEvalError && /Duplicate useUiState field name/.test(err.message),
    );

    // Duplicate explicit name inside the SAME child component invocation still throws StaticEvalError
    function BadDuplicateChild() {
      useUiState(false, "sameField");
      useUiState(true, "sameField");
      return <Text>bad</Text>;
    }
    assert.throws(
      () => runWithEvalContext({}, () => validateAndLowerNode(<BadDuplicateChild />)),
      (err: unknown) => err instanceof StaticEvalError && /Duplicate useUiState field name/.test(err.message),
    );
  });

  test("loop-scoped per-item useUiState inside <For> tags decls, state bindings, setters, and ops with index_var and guards auto-managed widgets", () => {
    function ExpandableRow({ label }: { label: StrInput }) {
      const [expanded, setExpanded] = useUiState(false, "expanded");
      const [score, setScore] = useUiState(0, "score");
      const [note, setNote] = useUiState("", "note");
      const [tags, setTags] = useUiState(["init"] as const, "tags");
      return (
        <Column data-expanded={expanded}>
          <Button onClick={setExpanded.toggle}>{label}</Button>
          <Button onClick={setScore.inc(2)}>Inc</Button>
          <Button onClick={setNote(label)}>CopyLabel</Button>
          <Button onClick={batch(setTags.push(note), setTags.removeAt(0), setTags.clear)}>
            Tags
          </Button>
          <Show when={expanded}>
            <Text>{note}</Text>
          </Show>
        </Column>
      );
    }

    const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
      const [items] = useUiState(["A", "B"] as const, "items");
      const root = validateAndLowerNode(
        <Column>
          <For each={items}>{(item) => <ExpandableRow label={item} />}</For>
        </Column>,
      );
      return { ir: root, decls: localStates.decls };
    });

    assert.equal(decls[0]?.id, "items");
    assert.equal("scoped_by_index" in decls[0]!, false);

    const expandedDecl = decls.find((d) => d.id === "expanded");
    assert.deepEqual(expandedDecl, {
      id: "expanded",
      kind: "bool",
      initial: false,
      scoped_by_index: true,
    });
    const scoreDecl = decls.find((d) => d.id === "score");
    assert.deepEqual(scoreDecl, {
      id: "score",
      kind: "int",
      initial: 0,
      scoped_by_index: true,
    });
    const noteDecl = decls.find((d) => d.id === "note");
    assert.deepEqual(noteDecl, {
      id: "note",
      kind: "string",
      initial: "",
      scoped_by_index: true,
    });
    const tagsDecl = decls.find((d) => d.id === "tags");
    assert.deepEqual(tagsDecl, {
      id: "tags",
      kind: "string_list",
      initial: ["init"],
      scoped_by_index: true,
    });

    const buttons = findNodes(ir, (n) => n.tag === "Button");
    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "toggle", field: "expanded", index_var: "index" }],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "inc", field: "score", by: 2, index_var: "index" }],
    });
    assert.deepEqual(buttons[2]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_expr",
          field: "note",
          value_kind: "string",
          expr: { kind: "loop_item", var_name: "item", path: [] },
          index_var: "index",
        },
      ],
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
          index_var: "index",
          source_index_var: "index",
        },
        {
          op: "remove_at",
          field: "tags",
          index_literal: 0,
          scope_index_var: "index",
        },
        {
          op: "clear_list",
          field: "tags",
          index_var: "index",
        },
      ],
    });

    const showNode = findNodes(ir, (n) => n.tag === "Show")[0]!;
    assert.deepEqual(showNode.props.when, {
      kind: "state",
      path: ["expanded"],
      source: "ui",
      index_var: "index",
    });

    const rowCol = findNodes(ir, (n) => n.attrs?.["data-expanded"] !== undefined)[0]!;
    assert.deepEqual(rowCol.attrs?.["data-expanded"], {
      kind: "state",
      path: ["expanded"],
      source: "ui",
      index_var: "index",
    });

    const xml = renderIrToXml(ir);
    assert.match(xml, /self\.expanded\[index\]/);
    assert.match(xml, /self\.note\[index\]/);

    // Auto-managed stateful widgets & useTextEditor/useMarkdown inside <For> fail fast
    const state = createStateProxy<{ rows: string[] }>();
    const forbiddenInsideFor: Array<[string, () => unknown]> = [
      ["TextEditor", () => <TextEditor initialValue="x" />],
      ["ComboBox", () => <ComboBox options={["a", "b"]} />],
      ["Markdown", () => <Markdown content="# hi" />],
      ["QrCode", () => <QrCode value="https://example.com" />],
      [
        "PaneGrid",
        () => <PaneGrid panes={[{ content: <Text>A</Text> }, { content: <Text>B</Text> }]} />,
      ],
    ];
    for (const [label, makeWidget] of forbiddenInsideFor) {
      assert.throws(
        () =>
          runWithEvalContext({}, () =>
            validateAndLowerNode(<For each={state.rows}>{() => makeWidget() as DrakiChild as any}</For>),
          ),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes(label) &&
          /inside a <For> loop/.test(err.message),
        `Expected auto-managed ${label} inside <For> to throw`,
      );
    }

    function EditorInLoop() {
      useTextEditor("x", "ed");
      return <Text>x</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(<For each={state.rows}>{() => <EditorInLoop />}</For>),
        ),
      (err: unknown) => err instanceof StaticEvalError && /useTextEditor\(\) cannot be called inside a <For>/.test(err.message),
    );

    function MarkdownInLoop() {
      useMarkdown("x", "md");
      return <Text>x</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(<For each={state.rows}>{() => <MarkdownInLoop />}</For>),
        ),
      (err: unknown) => err instanceof StaticEvalError && /useMarkdown\(\) cannot be called inside a <For>/.test(err.message),
    );

    // Shortcuts and windowTitle reject loop-scoped state
    function ShortcutInLoop() {
      const [flag, setFlag] = useUiState(false, "loopFlag");
      useShortcut("CmdOrCtrl+K", setFlag.toggle, { when: flag });
      return <Text>x</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(<For each={state.rows}>{() => <ShortcutInLoop />}</For>),
        ),
      (err: unknown) => err instanceof StaticEvalError && /loop-scoped state/.test(err.message),
    );

    function TitleInLoop() {
      const [lbl] = useUiState("x", "loopLbl");
      useWindowTitle(lbl);
      return <Text>x</Text>;
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () =>
          validateAndLowerNode(<For each={state.rows}>{() => <TitleInLoop />}</For>),
        ),
      (err: unknown) => err instanceof StaticEvalError && /useWindowTitle\(\) cannot reference loop-scoped/.test(err.message),
    );
  });

  test("dynamic useUiState setters emit set_expr while static literals keep set_bool/set_number/set_string, and composable batch() supports route/theme/undefined", () => {
    const model = createContractModelProxy<{ name: StrExpr; limit: NumExpr }>({
      fields: { name: "str", limit: "num" },
    });
    const save = createContractAction<[]>("Save");

    const ir = runWithEvalContext({}, () => {
      const route = useRoute();
      const theme = useTheme();
      const [open, setOpen] = useUiState(false, "open");
      const [count, setCount] = useUiState(1, "count");
      const [title, setTitle] = useUiState("", "title");
      const [items] = useUiState(["alpha", "beta"] as const, "items");

      // Mismatched dynamic setter kinds throw StaticEvalError
      assert.throws(() => setOpen(title as unknown as boolean), StaticEvalError);
      assert.throws(() => setCount(title as unknown as number), StaticEvalError);
      assert.throws(() => setTitle(count as unknown as string), StaticEvalError);

      // Empty or all-falsy batch throws
      assert.throws(() => batch(undefined, false, null), StaticEvalError);

      return validateAndLowerNode(
        <Column>
          <Button onClick={setOpen(true)}>StaticBool</Button>
          <Button onClick={setOpen(open.not())}>DynBool</Button>
          <Button onClick={setCount(42)}>StaticNum</Button>
          <Button onClick={setCount(count.add(model.limit))}>DynNum</Button>
          <Button onClick={setTitle("hello")}>StaticStr</Button>
          <Button onClick={setTitle(model.name)}>DynStr</Button>
          <Button
            onClick={batch(
              undefined,
              false,
              null,
              setOpen(false),
              setTitle.clear,
              save,
              route.push("/home"),
              route.clearError,
              theme.toggle,
            )}
          >
            ComposableBatch
          </Button>
          <For each={items}>
            {(item, idx) => (
              <Button onClick={batch(setTitle(item), setCount(idx))}>Pick</Button>
            )}
          </For>
        </Column>,
      );
    });

    const buttons = findNodes(ir, (n) => n.tag === "Button");
    assert.deepEqual(buttons[0]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "set_bool", field: "open", value: true }],
    });
    assert.deepEqual(buttons[1]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_expr",
          field: "open",
          value_kind: "bool",
          expr: {
            kind: "op_call",
            op: "not",
            args: [{ kind: "state", path: ["open"], source: "ui" }],
          },
        },
      ],
    });
    assert.deepEqual(buttons[2]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "set_number", field: "count", value: 42 }],
    });
    assert.deepEqual(buttons[3]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_expr",
          field: "count",
          value_kind: "number",
          expr: {
            kind: "op_call",
            op: "num_add",
            args: [
              { kind: "state", path: ["count"], source: "ui" },
              { kind: "state", path: ["limit"], source: "data" },
            ],
          },
        },
      ],
    });
    assert.deepEqual(buttons[4]?.props.on_press, {
      kind: "local_action",
      ops: [{ op: "set_string", field: "title", value: "hello" }],
    });
    assert.deepEqual(buttons[5]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_expr",
          field: "title",
          value_kind: "string",
          expr: { kind: "state", path: ["name"], source: "data" },
        },
      ],
    });

    assert.deepEqual(buttons[6]?.props.on_press, {
      kind: "combined_action",
      actions: [
        {
          kind: "local_action",
          ops: [
            { op: "set_bool", field: "open", value: false },
            { op: "clear_string", field: "title" },
          ],
        },
        { kind: "contract_action", variant: "Save" },
        { kind: "route_action", action: "push", href: "/home" },
        { kind: "router_action", action: "clear_error" },
        { kind: "theme_action", action: "toggle" },
      ],
    });

    assert.deepEqual(buttons[7]?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "set_expr",
          field: "title",
          value_kind: "string",
          expr: { kind: "loop_item", var_name: "item", path: [] },
        },
        {
          op: "set_expr",
          field: "count",
          value_kind: "number",
          expr: { kind: "loop_index", var_name: "index" },
        },
      ],
    });
  });

  test("parses Rust struct contracts (Vec<Project>), generates ProjectExpr & structs proxy metadata, and supports filter/map/find/each + nested loops", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-struct-contract-"));
    try {
      const rsPath = join(dir, "page.rs");
      const genPath = join(dir, ".draki/page.gen.ts");
      await writeFile(
        rsPath,
        `use draki_contract::{draki_actions, draki_enum, draki_model};

#[draki_enum]
pub enum Priority {
    High,
    Normal,
}

#[derive(Clone, Debug)]
pub struct Meta {
    pub owner: String,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub id: usize,
    pub title: String,
    pub active: bool,
    pub priority: Priority,
    pub tags: Vec<String>,
    pub meta: Meta,
}

#[draki_model]
pub struct State {
    pub projects: Vec<Project>,
    pub featured: Project,
}

#[draki_actions]
impl State {
    pub fn active_projects(&self) -> Vec<Project> {
        self.projects.iter().filter(|p| p.active).cloned().collect()
    }
}
`,
        "utf8",
      );

      const spec = await parseRustContract(rsPath, genPath);
      assert.ok(spec);
      assert.equal(spec.structs?.length, 2);
      const projectStruct = spec.structs?.find((s) => s.name === "Project");
      assert.ok(projectStruct);
      assert.deepEqual(
        projectStruct.fields.map((f) => [f.name, f.tsType]),
        [
          ["id", "number"],
          ["title", "string"],
          ["active", "boolean"],
          ["priority", "Priority"],
          ["tags", "readonly string[]"],
          ["meta", "Meta"],
        ],
      );

      const generated = generateContractTs(spec);
      assert.ok(generated.includes("export interface MetaExpr {"));
      assert.ok(generated.includes("export interface ProjectExpr {"));
      assert.ok(generated.includes("readonly id: NumExpr;"));
      assert.ok(generated.includes("readonly title: StrExpr;"));
      assert.ok(generated.includes("readonly active: BoolExpr;"));
      assert.ok(generated.includes("readonly priority: StrExpr<Priority>;"));
      assert.ok(generated.includes("readonly tags: ListExpr<string>;"));
      assert.ok(generated.includes("readonly meta: MetaExpr;"));
      assert.ok(generated.includes("readonly projects: ListExpr<ProjectExpr>;"));
      assert.ok(generated.includes("readonly featured: ProjectExpr;"));
      assert.ok(generated.includes("active_projects(): ListExpr<ProjectExpr>;"));
      assert.ok(generated.includes("structs: {"));

      // Exercise the generated proxy schema directly
      interface MetaExpr {
        readonly owner: StrExpr;
      }
      interface ProjectExpr {
        readonly id: NumExpr;
        readonly title: StrExpr;
        readonly active: BoolExpr;
        readonly priority: StrExpr<"high" | "normal">;
        readonly tags: ListExpr<string>;
        readonly meta: MetaExpr;
      }
      interface Model {
        readonly projects: ListExpr<ProjectExpr>;
        readonly featured: ProjectExpr;
      }

      resetLambdaVarCounter();
      const model = createContractModelProxy<Model>({
        structs: {
          Meta: { owner: "str" },
          Project: {
            id: "num",
            title: "str",
            active: "bool",
            priority: "str",
            tags: "list_str",
            meta: { struct: "Meta" },
          },
        },
        fields: {
          projects: { listStruct: "Project" },
          featured: { struct: "Project" },
        },
      });

      const filtered = model.projects.filter((p) =>
        p.active.and(p.title.containsCi("draki")),
      );
      assert.deepEqual(toIrExpr(filtered), {
        kind: "op_call",
        op: "filter",
        is_list: true,
        args: [
          { kind: "state", path: ["projects"], source: "data" },
          {
            kind: "op_lambda",
            params: ["__u0"],
            body: {
              kind: "op_call",
              op: "and",
              args: [
                { kind: "op_var", name: "__u0", path: ["active"] },
                {
                  kind: "op_call",
                  op: "str_contains_ci",
                  args: [
                    { kind: "op_var", name: "__u0", path: ["title"] },
                    { kind: "literal_string", value: "draki" },
                  ],
                },
              ],
            },
          },
        ],
      });

      const titles = model.projects.map((p) => p.title);
      assert.deepEqual(toIrExpr(titles), {
        kind: "op_call",
        op: "map",
        is_list: true,
        args: [
          { kind: "state", path: ["projects"], source: "data" },
          {
            kind: "op_lambda",
            params: ["__u1"],
            body: { kind: "op_var", name: "__u1", path: ["title"] },
          },
        ],
      });

      const projectsRef = { kind: "state", path: ["projects"], source: "data" } as const;

      const hasFirst = model.projects.find((p) => p.id.eq(1)).isSome();
      assert.deepEqual(toIrExpr(hasFirst), {
        kind: "op_call",
        op: "is_some",
        args: [
          {
            kind: "op_call",
            op: "find",
            args: [
              projectsRef,
              {
                kind: "op_lambda",
                params: ["__u2"],
                body: {
                  kind: "op_call",
                  op: "num_eq",
                  args: [
                    { kind: "op_var", name: "__u2", path: ["id"] },
                    { kind: "literal_number", value: 1 },
                  ],
                },
              },
            ],
          },
        ],
      });
      const anyHigh = model.projects.any((p) => p.priority.eq("high"));
      assert.deepEqual(toIrExpr(anyHigh), {
        kind: "op_call",
        op: "any",
        args: [
          projectsRef,
          {
            kind: "op_lambda",
            params: ["__u3"],
            body: {
              kind: "op_call",
              op: "str_eq",
              args: [
                { kind: "op_var", name: "__u3", path: ["priority"] },
                { kind: "literal_string", value: "high" },
              ],
            },
          },
        ],
      });
      const allActive = model.projects.all((p) => p.active);
      assert.deepEqual(toIrExpr(allActive), {
        kind: "op_call",
        op: "all",
        args: [
          projectsRef,
          {
            kind: "op_lambda",
            params: ["__u4"],
            body: { kind: "op_var", name: "__u4", path: ["active"] },
          },
        ],
      });
      const activeCount = model.projects.count((p) => p.active);
      assert.deepEqual(toIrExpr(activeCount), {
        kind: "op_call",
        op: "count",
        args: [
          projectsRef,
          {
            kind: "op_lambda",
            params: ["__u5"],
            body: { kind: "op_var", name: "__u5", path: ["active"] },
          },
        ],
      });
      const firstOpt = model.projects.get(0).isNone();
      assert.deepEqual(toIrExpr(firstOpt), {
        kind: "op_call",
        op: "is_none",
        args: [
          {
            kind: "op_call",
            op: "get",
            args: [projectsRef, { kind: "literal_number", value: 0 }],
          },
        ],
      });
      assert.deepEqual(toIrExpr(model.featured.meta.owner), {
        kind: "state",
        path: ["featured", "meta", "owner"],
        source: "data",
      });

      // Struct list `.each()` with nested `p.tags.each()` and per-item loop state!
      const { ir, decls } = runWithEvalContext({}, ({ localStates }) => {
        const root = validateAndLowerNode(
          <Column>
            {model.projects.each((p, idx) => (
              <Column>
                <Text>{p.title}</Text>
                <Text>{p.meta.owner}</Text>
                <Text>{idx}</Text>
                {p.tags.each((tag, tagIdx) => {
                  const [selected, setSelected] = useUiState(false, "tagSelected");
                  return (
                    <Row>
                      <Button onClick={setSelected.toggle} data-selected={selected}>
                        {tag}
                      </Button>
                      <Text>{tagIdx}</Text>
                    </Row>
                  );
                })}
              </Column>
            ))}
          </Column>,
        );
        return { ir: root, decls: localStates.decls };
      });

      const forNodes = findNodes(ir, (n) => n.tag === "For");
      assert.equal(forNodes.length, 2);
      // Outer For keeps depth-0 backwards compatibility (no item_var/index_var props)
      assert.equal(forNodes[0]!.props.item_var, undefined);
      assert.equal(forNodes[0]!.props.index_var, undefined);
      // Inner For gets unique item_1 / index_1 loop variables and loop_item each
      assert.deepEqual(forNodes[1]!.props.each, {
        kind: "loop_item",
        var_name: "item",
        path: ["tags"],
      });
      assert.deepEqual(forNodes[1]!.props.item_var, { kind: "string", value: "item_1" });
      assert.deepEqual(forNodes[1]!.props.index_var, { kind: "string", value: "index_1" });

      // Index-only nested For composes outer+inner indices so rows cannot collide.
      const nestedIndexKey = {
        kind: "op_call",
        op: "str_concat",
        args: [
          {
            kind: "op_call",
            op: "str_concat",
            args: [
              {
                kind: "op_call",
                op: "str_fmt",
                args: [
                  { kind: "literal_string", value: "" },
                  { kind: "loop_index", var_name: "index" },
                  { kind: "literal_string", value: "" },
                ],
              },
              { kind: "literal_string", value: "\u001f" },
            ],
          },
          {
            kind: "op_call",
            op: "str_fmt",
            args: [
              { kind: "literal_string", value: "" },
              { kind: "loop_index", var_name: "index_1" },
              { kind: "literal_string", value: "" },
            ],
          },
        ],
      };
      assert.deepEqual(decls, [
        { id: "tag_selected", kind: "bool", initial: false, scoped_by_key: true },
      ]);
      const innerBtn = findNodes(forNodes[1]!, (n) => n.tag === "Button")[0]!;
      assert.deepEqual(innerBtn.props.on_press, {
        kind: "local_action",
        ops: [{ op: "toggle", field: "tag_selected", key_expr: nestedIndexKey }],
      });
      assert.deepEqual(innerBtn.children, [
        { kind: "loop_item", var_name: "item_1", path: [] },
      ]);
      const innerTexts = findNodes(forNodes[1]!, (n) => n.tag === "Text");
      assert.deepEqual(innerTexts[0]!.children, [{ kind: "loop_index", var_name: "index_1" }]);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("NumExpr arithmetic (.add, .sub, .mul, .div, .rem) lowers to draki_ops calls", () => {
    const model = createContractModelProxy<{ a: NumExpr; b: NumExpr }>({
      fields: { a: "num", b: "num" },
    });

    assert.deepEqual(toIrExpr(model.a.add(5)), {
      kind: "op_call",
      op: "num_add",
      args: [
        { kind: "state", path: ["a"], source: "data" },
        { kind: "literal_number", value: 5 },
      ],
    });
    assert.deepEqual(toIrExpr(model.a.sub(model.b)), {
      kind: "op_call",
      op: "num_sub",
      args: [
        { kind: "state", path: ["a"], source: "data" },
        { kind: "state", path: ["b"], source: "data" },
      ],
    });
    assert.deepEqual(toIrExpr(model.a.mul(2).div(3).rem(4)), {
      kind: "op_call",
      op: "num_rem",
      args: [
        {
          kind: "op_call",
          op: "num_div",
          args: [
            {
              kind: "op_call",
              op: "num_mul",
              args: [
                { kind: "state", path: ["a"], source: "data" },
                { kind: "literal_number", value: 2 },
              ],
            },
            { kind: "literal_number", value: 3 },
          ],
        },
        { kind: "literal_number", value: 4 },
      ],
    });
  });

  test("preserves data-* / aria-* / role in IrNode.attrs, supports <ScrollArea onScroll>, and avoids source_guard false positives on local helper params", () => {
    const onScrollAction = createContractAction<[]>("OnScroll");

    const ir = runWithEvalContext({}, () => {
      const [active] = useUiState(true, "active");
      return validateAndLowerNode(
        <ScrollArea
          id="feed"
          onScroll={onScrollAction}
          role="region"
          aria-label="Activity feed"
          data-testid="feed-scroll"
          data-active={active}
        >
          <Button
            role="tab"
            aria-selected={active}
            aria-controls="panel-1"
            data-testid="tab-btn"
            data-a11y-role="tab"
            data-a11y-label="Overview"
          >
            Overview
          </Button>
        </ScrollArea>,
      );
    });

    assert.equal(ir.tag, "ScrollArea");
    assert.deepEqual(ir.props.on_scroll, { kind: "contract_action", variant: "OnScroll" });
    assert.deepEqual(ir.attrs, {
      "data-testid": { kind: "string", value: "feed-scroll" },
      "data-active": { kind: "state", path: ["active"], source: "ui" },
      role: { kind: "string", value: "region" },
      "aria-label": { kind: "string", value: "Activity feed" },
    });
    assert.equal(ir.debug?.testId, "feed-scroll");
    assert.deepEqual(ir.debug?.dataAttrs, ["testid", "active"]);

    const btn = ir.children[0];
    assert.equal(btn?.kind, "node");
    if (btn?.kind === "node") {
      assert.deepEqual(btn.node.attrs, {
        "data-testid": { kind: "string", value: "tab-btn" },
        "data-a11y-role": { kind: "string", value: "tab" },
        "data-a11y-label": { kind: "string", value: "Overview" },
        role: { kind: "string", value: "tab" },
        "aria-selected": { kind: "state", path: ["active"], source: "ui" },
        "aria-controls": { kind: "string", value: "panel-1" },
      });
    }

    // Empty `aria-` attribute throws cleanly
    assert.throws(
      () => validateAndLowerNode(<Container {...({ "aria-": "bad" } as Record<string, unknown>)} />),
      (err: unknown) => err instanceof StaticEvalError && /Empty aria attribute name/.test(err.message),
    );

    // source_guard allows local helper functions with direct params/state/model parameters
    assert.doesNotThrow(() =>
      assertNoDynamicStateBranching(
        `function buildSearchUrl(params: { q?: string; page?: number }): string {
  if (params.q) return "/search?q=" + params.q;
  return params.page ? "/p/" + params.page : "/";
}
const summarizeState = (state: { ready?: boolean }): string =>
  state.ready ? "ready" : "pending";
const formatModel = (model: { name?: string }) => !model.name || model.name ? "ok" : "none";
export default function Page() {
  const url = buildSearchUrl({ q: "rust" });
  const label = summarizeState({ ready: true });
  return <Text>{url} {label} {formatModel({})}</Text>;
}`,
        "helper-params.tsx",
      ),
    );

    // source_guard STILL rejects default export component destructuring `{ state }` / `{ params }`
    assert.throws(
      () =>
        assertNoDynamicStateBranching(
          `export default function Page({ params }: { params: { id: string } }) {
  if (params.id) return <Text>Yes</Text>;
  return <Text>No</Text>;
}`,
          "bad-default.tsx",
        ),
      StaticEvalError,
    );
  });

  test("scopes table-cell state per row and rejects comparisons, aliases, keywords, and mixed calc units", () => {
    const ir = runWithEvalContext({}, () => {
      const [rows] = useUiState(["a", "b"] as const, "rows");
      return validateAndLowerNode(
        <Table
          rows={rows}
          columns={[
            {
              header: "Name",
              render: () => {
                const [open] = useUiState(false, "cellOpen");
                return <Text>{open}</Text>;
              },
            },
          ]}
        />,
      );
    });
    const cell = ir.props.table_spec;
    assert.equal(cell?.kind, "table_spec");
    if (cell?.kind === "table_spec") {
      const text = cell.columns[0]?.cell;
      assert.equal(text?.tag, "Text");
      assert.deepEqual(text?.children[0], {
        kind: "state",
        path: ["cell_open"],
        source: "ui",
        index_var: "index",
      });
    }
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [rows] = useUiState(["a"] as const, "rows");
          validateAndLowerNode(
            <Table
              rows={rows}
              columns={[{ header: "Code", render: () => <QrCode value="https://example.com" /> }]}
            />,
          );
        }),
      (err: unknown) => err instanceof StaticEvalError && /Auto-managed <QrCode>/.test(err.message),
    );

    const rejectGuard = (source: string, pattern: RegExp) => {
      assert.throws(
        () => assertNoDynamicStateBranching(source, "guard.tsx"),
        (err: unknown) => err instanceof StaticEvalError && pattern.test(err.message),
      );
    };
    rejectGuard(
      `export default function Page() {
        const [tab, setTab] = useUiState("home", "tab");
        const isHome = tab === "home";
        return <Text>{isHome}</Text>;
      }`,
      /comparison/,
    );
    rejectGuard(
      `export default function Page() {
        const [tab] = useUiState("home", "tab");
        switch (tab) { default: return <Text>x</Text>; }
      }`,
      /switch/,
    );
    rejectGuard(
      `export default function Page() {
        const [open] = useUiState(false, "open");
        const flag = Boolean(open);
        return <Text>{flag}</Text>;
      }`,
      /Boolean/,
    );
    rejectGuard(
      `export default function Page() {
        const [title] = useUiState("", "title");
        const label = title ?? "untitled";
        return <Text>{label}</Text>;
      }`,
      /nullish/,
    );
    rejectGuard(
      `export default function Page() {
        const [open] = useUiState(false, "open");
        const flag = open;
        if (flag) return <Text>yes</Text>;
        return <Text>no</Text>;
      }`,
      /if/,
    );
    rejectGuard(
      `export default function Page() {
        const [role] = useUiState("user", "role");
        const isAdmin = role.eq("admin");
        return isAdmin ? <Text>yes</Text> : <Text>no</Text>;
      }`,
      /ternary/,
    );
    rejectGuard(
      `export default function Page() {
        const [x, setX]: [BoolExpr, (v: boolean) => void] = useUiState(false);
        if (x) return <Text>yes</Text>;
        return <Text>no</Text>;
      }`,
      /if/,
    );
    assert.doesNotThrow(() =>
      assertNoDynamicStateBranching(
        `export default function Page() {
          const [open, setOpen] = useUiState(false, "open");
          function helper(open: boolean) {
            if (open) return "yes";
            return "no";
          }
          return <Text>{helper(true)}</Text>;
        }`,
        "shadow.tsx",
      ),
    );
    assert.throws(
      () => runWithEvalContext({}, () => { useUiState(false, "type"); }),
      (err: unknown) => err instanceof StaticEvalError && /Rust keyword/.test(err.message),
    );
    assert.throws(
      () => parseCssLength("calc(100% - 20px)"),
      (err: unknown) => err instanceof StaticEvalError && /Mixed-unit calc/.test(err.message),
    );
    assert.deepEqual(parseCssLength("calc(-(10px))"), { kind: "length", mode: "fixed", value: -10 });
  });

  test("EvalSession isolates concurrent async evaluations without leaking context, state, or lambda counters", async () => {
    const ThemeCtx = createContext("default");
    let markAlphaEntered!: () => void;
    const alphaEntered = new Promise<void>((r) => {
      markAlphaEntered = r;
    });
    let releaseAlpha!: () => void;
    const alphaCanResume = new Promise<void>((r) => {
      releaseAlpha = r;
    });

    const alphaPromise = runInEvalSession(async () => {
      const mySession = getActiveEvalSession();
      assert.ok(mySession, "alpha should have an active EvalSession");
      // Allocate first lambda inside alpha's session (__u0) BEFORE yielding
      const firstAlphaLambda = runWithEvalContext({}, () => {
        const [items] = useUiState(["a", "b"] as const, "items");
        return toIrExpr(items.filter((it) => it.eq("alpha")));
      });
      markAlphaEntered();
      await alphaCanResume;

      // After beta has run resetLambdaVarCounter() and allocated its own __u0,
      // alpha's session must still be intact and its next lambda must be __u1.
      assert.equal(getActiveEvalSession(), mySession);
      return runWithEvalContext({}, ({ localStates }) => {
        const [items] = useUiState(["a", "b"] as const, "items");
        const secondAlphaLambda = toIrExpr(items.filter((it) => it.eq("alpha2")));
        const id = useId("box");
        function Reader() {
          const val = useContext(ThemeCtx);
          return <Text>{val}</Text>;
        }
        const ir = validateAndLowerNode(
          <ThemeCtx.Provider value="alpha">
            <Reader />
          </ThemeCtx.Provider>,
        );
        return {
          id,
          decls: localStates.decls.map((d) => d.id),
          textNode: findNodes(ir, (n) => n.tag === "Text")[0]!,
          firstAlphaLambda,
          secondAlphaLambda,
        };
      });
    });

    await alphaEntered;

    const betaResult = await runInEvalSession(async () => {
      resetLambdaVarCounter();
      return runWithEvalContext({}, ({ localStates }) => {
        const [items] = useUiState(["x", "y"] as const, "items");
        const betaLambda = toIrExpr(items.filter((it) => it.eq("beta")));
        const id = useId("box");
        function Reader() {
          const val = useContext(ThemeCtx);
          return <Text>{val}</Text>;
        }
        const ir = validateAndLowerNode(
          <ThemeCtx.Provider value="beta">
            <Reader />
          </ThemeCtx.Provider>,
        );
        return {
          id,
          decls: localStates.decls.map((d) => d.id),
          textNode: findNodes(ir, (n) => n.tag === "Text")[0]!,
          betaLambda,
        };
      });
    });

    releaseAlpha();
    const alphaResult = await alphaPromise;

    assert.deepEqual(alphaResult.decls, ["items"]);
    assert.deepEqual(betaResult.decls, ["items"]);
    assert.equal(alphaResult.id, "box_0");
    assert.equal(betaResult.id, "box_0");
    assert.deepEqual(alphaResult.textNode.children, [{ kind: "text", value: "alpha" }]);
    assert.deepEqual(betaResult.textNode.children, [{ kind: "text", value: "beta" }]);

    assert.equal(alphaResult.firstAlphaLambda.kind, "op_call");
    assert.equal(alphaResult.secondAlphaLambda.kind, "op_call");
    assert.equal(betaResult.betaLambda.kind, "op_call");
    if (
      alphaResult.firstAlphaLambda.kind === "op_call" &&
      alphaResult.secondAlphaLambda.kind === "op_call" &&
      betaResult.betaLambda.kind === "op_call"
    ) {
      const a0 = alphaResult.firstAlphaLambda.args[1];
      const a1 = alphaResult.secondAlphaLambda.args[1];
      const b0 = betaResult.betaLambda.args[1];
      assert.equal(a0?.kind === "op_lambda" ? a0.params[0] : "", "__u0");
      assert.equal(a1?.kind === "op_lambda" ? a1.params[0] : "", "__u1");
      assert.equal(b0?.kind === "op_lambda" ? b0.params[0] : "", "__u0");
    }
  });

  test("useId, useScopedId, defineHook, and withHookScope isolate repeated components and custom hooks", () => {
    const useDisclosure = defineHook("disclosure", (initial = false) => {
      const [open, setOpen] = useUiState(initial, "open");
      const triggerId = useId("trigger");
      return { open, setOpen, triggerId };
    });

    function DualDrawer() {
      const left = useDisclosure(false);
      const right = useDisclosure(true);
      const customId = withHookScope("custom", () => {
        const [flag] = useUiState(false, "flag");
        const id = useId("el");
        return { flag, id };
      });
      return (
        <Column>
          <Input id={left.triggerId} value="" />
          <Button onClick={batch(left.setOpen.toggle, focus(left.triggerId))}>Left</Button>
          <Input id={right.triggerId} value="" />
          <Button onClick={batch(right.setOpen.toggle, focus(right.triggerId))}>Right</Button>
          <Text data-flag={customId.flag}>{customId.id}</Text>
        </Column>
      );
    }

    const res = runWithEvalContext({}, ({ localStates }) => {
      const ir = validateAndLowerNode(
        <Column>
          <DualDrawer />
          <DualDrawer />
        </Column>,
      );
      return { ir, decls: localStates.decls };
    });

    const openDecls = res.decls.filter((d) => d.id.endsWith("open"));
    assert.equal(openDecls.length, 4);
    assert.equal(new Set(openDecls.map((d) => d.id)).size, 4);

    // withHookScope("custom", ...) must also allocate 2 distinct `flag` fields and 2 distinct `el` IDs
    const flagDecls = res.decls.filter((d) => d.id.endsWith("flag"));
    assert.equal(flagDecls.length, 2);
    assert.equal(new Set(flagDecls.map((d) => d.id)).size, 2);
    const customTexts = findNodes(res.ir, (n) => n.tag === "Text");
    assert.equal(customTexts.length, 2);
    const customIds = customTexts.map((n) =>
      n.children[0]?.kind === "text" ? n.children[0].value : "",
    );
    assert.equal(new Set(customIds).size, 2);
    for (const id of customIds) {
      assert.match(id, /^custom_\d+_el_\d+$/);
    }

    const inputs = findNodes(res.ir, (n) => n.tag === "Input");
    assert.equal(inputs.length, 4);
    const inputIds = inputs.map((n) => (n.props.id?.kind === "string" ? n.props.id.value : ""));
    assert.equal(new Set(inputIds).size, 4, "every useId() instance must be unique");
    for (const id of inputIds) {
      assert.match(id, /^[a-z][a-z0-9_]*$/);
    }

    // useId() inside <For> throws a clear StaticEvalError pointing to useScopedId()
    assert.throws(
      () =>
        runWithEvalContext({}, () => {
          const [items] = useUiState(["a", "b"] as const, "items");
          validateAndLowerNode(
            <For each={items}>
              {(item) => {
                const bad = useId("row");
                return <Text>{bad}{item}</Text>;
              }}
            </For>,
          );
        }),
      (err: unknown) => err instanceof StaticEvalError && /useScopedId/.test(err.message),
    );

    // useScopedId() inside keyed <For> and unkeyed <For> composes a unique prefix with loop key / index
    const scopedRes = runWithEvalContext({}, () => {
      const [items] = useUiState(["k1", "k2"] as const, "items");
      return validateAndLowerNode(
        <Column>
          <For each={items} key={(it) => it}>
            {(item) => {
              const rowId = useScopedId("row");
              return <Text data-row-id={rowId}>{item}</Text>;
            }}
          </For>
          <For each={items}>
            {(item) => {
              const idxId = useScopedId("idx");
              return <Text data-idx-id={idxId}>{item}</Text>;
            }}
          </For>
        </Column>,
      );
    });
    const scopedTexts = findNodes(scopedRes, (n) => n.tag === "Text");
    assert.equal(scopedTexts.length, 2);
    assert.deepEqual(scopedTexts[0]!.attrs?.["data-row-id"], {
      kind: "expr",
      expr: {
        kind: "op_call",
        op: "str_concat",
        args: [
          { kind: "literal_string", value: "row_0_" },
          {
            kind: "op_call",
            op: "str_fmt",
            args: [
              { kind: "literal_string", value: "" },
              { kind: "loop_item", var_name: "item", path: [] },
              { kind: "literal_string", value: "" },
            ],
          },
        ],
      },
    });
    assert.deepEqual(scopedTexts[1]!.attrs?.["data-idx-id"], {
      kind: "expr",
      expr: {
        kind: "op_call",
        op: "str_concat",
        args: [
          { kind: "literal_string", value: "idx_1_" },
          {
            kind: "op_call",
            op: "str_fmt",
            args: [
              { kind: "literal_string", value: "" },
              { kind: "loop_index", var_name: "index" },
              { kind: "literal_string", value: "" },
            ],
          },
        ],
      },
    });
  });

  test("clipboard.read and pluginEffect preserve <For> loop scope and Slider promotes nested struct int fields to float", () => {
    const res = runWithEvalContext({}, ({ localStates }) => {
      const [rows] = useUiState(["r1", "r2"] as const, "rows");
      const [settings] = useUiState({ volume: 50, nested: { gain: 10 } }, "settings");
      const ir = validateAndLowerNode(
        <Column>
          <Slider value={settings.volume} min={0} max={100} />
          <Slider value={settings.nested.gain} min={0} max={100} />
          <For each={rows} key={(r) => r}>
            {() => {
              const [clip, setClip] = useUiState("", "clip");
              const [picked, setPicked] = useUiState("", "picked");
              return (
                <Row>
                  <Button onClick={clipboard.read(setClip)}>Paste</Button>
                  <Button onClick={dialog.openFile(setPicked)}>Pick</Button>
                  <Button onClick={pluginEffect("custom", "fetch", ["arg"], setPicked)}>Fetch</Button>
                  <Text>{clip}{picked}</Text>
                </Row>
              );
            }}
          </For>
          <For each={rows}>
            {() => {
              const [idxClip, setIdxClip] = useUiState("", "idxClip");
              return (
                <Row>
                  <Button onClick={clipboard.read(setIdxClip)}>IdxPaste</Button>
                  <Text>{idxClip}</Text>
                </Row>
              );
            }}
          </For>
        </Column>,
      );
      return { ir, decls: localStates.decls };
    });

    const settingsDecl = res.decls.find((d) => d.id === "settings");
    assert.equal(settingsDecl?.kind, "struct");
    if (settingsDecl?.kind === "struct") {
      const vol = settingsDecl.fields.find((f) => f.name === "volume");
      const nested = settingsDecl.fields.find((f) => f.name === "nested");
      const gain = nested?.struct_fields?.find((f) => f.name === "gain");
      assert.equal(vol?.kind, "float");
      assert.equal(gain?.kind, "float");
    }

    const buttons = findNodes(res.ir, (n) => n.tag === "Button");
    assert.equal(buttons.length, 4);
    for (const btn of buttons) {
      assert.equal(btn.props.on_press?.kind, "local_action");
    }
    const keyLoopItem = { kind: "loop_item" as const, var_name: "item", path: [] };
    assert.deepEqual(
      buttons[0]!.props.on_press?.kind === "local_action" ? buttons[0]!.props.on_press.ops[0] : null,
      { op: "clipboard_read", target_field: "clip", target_key_expr: keyLoopItem },
    );
    assert.deepEqual(
      buttons[1]!.props.on_press?.kind === "local_action" ? buttons[1]!.props.on_press.ops[0] : null,
      {
        op: "plugin_effect",
        plugin: "dialog",
        command: "pick_file",
        args: [],
        target_field: "picked",
        target_key_expr: keyLoopItem,
      },
    );
    assert.deepEqual(
      buttons[2]!.props.on_press?.kind === "local_action" ? buttons[2]!.props.on_press.ops[0] : null,
      {
        op: "plugin_effect",
        plugin: "custom",
        command: "fetch",
        args: [{ kind: "string", value: "arg" }],
        target_field: "picked",
        target_key_expr: keyLoopItem,
      },
    );
    assert.deepEqual(
      buttons[3]!.props.on_press?.kind === "local_action" ? buttons[3]!.props.on_press.ops[0] : null,
      { op: "clipboard_read", target_field: "idx_clip", target_index_var: "index" },
    );
  });

  test("source guard catches multiline aliases, <For>/.each() callback branching, and cross-component dynamic props", () => {
    const reject = (src: string, pattern: RegExp) => {
      assert.throws(
        () => assertNoDynamicStateBranching(src, "guard_component.tsx"),
        (err: unknown) => err instanceof StaticEvalError && pattern.test(err.message),
      );
    };

    // Multiline alias & chained multiline alias
    reject(
      `export default function Page() {
        const [open] = useUiState(false, "open");
        const flag =
          open;
        return flag ? <Text>yes</Text> : <Text>no</Text>;
      }`,
      /ternary/,
    );
    reject(
      `export default function Page() {
        const [items] = useUiState(["a"], "items");
        const empty = items
          .isEmpty();
        if (empty) return <Text>empty</Text>;
        return <Text>ok</Text>;
      }`,
      /if/,
    );

    // <For> and .each() callback params
    reject(
      `export default function Page() {
        const [items] = useUiState([{ title: "x", done: false }], "items");
        return <For each={items}>{(item) => item.done ? <Text>Done</Text> : <Text>Todo</Text>}</For>;
      }`,
      /ternary/,
    );
    reject(
      `export default function Page() {
        const [items] = useUiState([{ title: "x", done: false }], "items");
        return <Column>{items.each((entry) => { if (entry.done) return <Text>Done</Text>; return <Text>Todo</Text>; })}</Column>;
      }`,
      /if/,
    );

    // Cross-component dynamic props (inline object type, named interface, direct param)
    reject(
      `function Badge({ active }: { active: BoolInput }) {
        return active ? <Text>On</Text> : <Text>Off</Text>;
      }`,
      /ternary/,
    );
    reject(
      `interface RowProps { selected: BoolExpr; label: string; }
      function RowItem({ selected: isSel }: RowProps) {
        if (isSel) return <Text>Selected</Text>;
        return <Text>Normal</Text>;
      }`,
      /if/,
    );
    reject(
      `const Pill = ({ flag }: { flag: BoolInput }) => !flag ? <Text>Off</Text> : <Text>On</Text>;`,
      /negation/,
    );

    // Compile-time `typeof active === "boolean"` narrowing and optional prop-presence checks remain allowed
    assert.doesNotThrow(() =>
      assertNoDynamicStateBranching(
        `function SafeBadge({ active, subtitle }: { active: BoolInput; subtitle?: StrInput }) {
          const text = typeof active === "boolean" ? String(active) : "Dynamic";
          return (
            <Column>
              <Text>{text}</Text>
              {subtitle ? <Text>{subtitle}</Text> : null}
            </Column>
          );
        }`,
        "safe_badge.tsx",
      ),
    );
  });
});
