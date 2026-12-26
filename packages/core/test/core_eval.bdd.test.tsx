/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import { generateContractTs, parseRustContract } from "../src/contract.ts";
import { clearRegisteredFonts } from "../src/fonts.ts";
import { assertNoDynamicStateBranching } from "../src/guard.ts";
import { clearRegisteredImages } from "../src/images.ts";
import {
  Column,
  For,
  Image,
  Show,
  StaticEvalError,
  Text,
  batch,
  clearStylePluginCache,
  clipboard,
  createContractAction,
  createContractModelProxy,
  createStateProxy,
  definePrimitive,
  dialog,
  fontsource,
  getActiveStylePlugin,
  localImage,
  notify,
  opener,
  pluginEffect,
  renderIrToXml,
  resolveRegisteredFont,
  resolveRegisteredImage,
  runWithEvalContext,
  screenshot,
  setActiveStylePlugin,
  useMarkdown,
  useParams,
  usePathname,
  useTextEditor,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  windows,
  type BaseStyleSugarProps,
  type IrNode,
  type LocalStateDecl,
  type StrInput,
  type StylePlugin,
} from "../src/index.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const featurePath = resolve(__dirname, "../../../tests/bdd/specs/core_contract_and_ops.feature");

// 1x1 valid PNG bytes for localImage() asset tests
const TINY_PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==",
  "base64",
);

const CustomBox = definePrimitive<BaseStyleSugarProps>({
  tag: "CustomBox",
  allowedProps: new Set(["padding", "width", "height", "bg", "spacing"]),
});

const CustomLabel = definePrimitive<BaseStyleSugarProps>({
  tag: "CustomLabel",
  allowedProps: new Set(["size", "color", "font_family", "font_style"]),
  allowStateChild: true,
  allowWidgetChild: false,
});

const CustomBtn = definePrimitive<
  BaseStyleSugarProps & { onClick?: unknown; onChange?: unknown; disabled?: unknown }
>({
  tag: "CustomBtn",
  allowedProps: new Set(["on_press", "on_change", "disabled", "bg", "color"]),
  allowStateChild: true,
});

interface CoreEvalWorld {
  savedStylePlugin: StylePlugin | null;
  tempDirs: string[];
  ir?: IrNode;
  xml?: string;
  decls?: LocalStateDecl[];
  windowTitle?: unknown;
  contractRsPath?: string;
  contractGenTs?: string;
  contractSpecName?: string;
  contractCombinedIr?: IrNode;
  branchErrors: Array<{
    label: string;
    expectedMessage: RegExp;
    expectedTag?: string;
    err: unknown;
  }>;
  fontFamily?: string;
  fontFileCount?: number;
  imageFileName?: string;
  imageIr?: IrNode;
  effectsIr?: IrNode;
  effectValidationErrors: Array<{
    label: string;
    expectedMessage: RegExp;
    err: unknown;
  }>;
}

defineFeatureSuite<CoreEvalWorld>(
  featurePath,
  () => {
    const savedStylePlugin = getActiveStylePlugin();
    setActiveStylePlugin(mockStylePlugin);
    return {
      savedStylePlugin,
      tempDirs: [],
      branchErrors: [],
      effectValidationErrors: [],
    };
  },
  async (world: CoreEvalWorld, step: BddStep) => {
    const text = step.text;

    switch (text) {
      case "custom primitives registered with definePrimitive() and a symbolic state proxy": {
        assert.ok(CustomBox && CustomLabel && CustomBtn);
        return;
      }
      case "nested JSX with fragments, class styles, and symbolic children is lowered": {
        const state = createStateProxy<{ title: string; subtitle: string }>();
        const raw = (
          <CustomBox class="p-4 w-full bg-neutral-900">
            <>
              <CustomLabel class="text-lg text-white">{state.title}</CustomLabel>
              <CustomLabel class="text-sm text-blue-500">{state.subtitle}</CustomLabel>
            </>
          </CustomBox>
        );
        world.ir = validateAndLowerNode(raw);
        return;
      }
      case "the resulting IR tree flattens fragments and preserves lowered props and symbolic children": {
        const ir = world.ir;
        assert.ok(ir);
        assert.equal(ir.tag, "CustomBox");
        assert.deepEqual(ir.props.padding, {
          kind: "padding",
          top: 16,
          right: 16,
          bottom: 16,
          left: 16,
        });
        assert.deepEqual(ir.props.width, { kind: "length", mode: "fill" });
        assert.equal(ir.children.length, 2);
        assert.equal(ir.children[0]?.kind, "node");
        assert.equal(ir.children[1]?.kind, "node");
        if (ir.children[0]?.kind === "node") {
          assert.equal(ir.children[0].node.tag, "CustomLabel");
          assert.deepEqual(ir.children[0].node.children, [
            { kind: "state", path: ["title"] },
          ]);
        }
        return;
      }

      case "a component using useUiState for bool, string, number, and string_list state": {
        return;
      }
      case "batch() combines multiple local UI setters into one handler": {
        const out = runWithEvalContext({}, ({ localStates }) => {
          const [open, setOpen] = useUiState(true, "open");
          const [draft, setDraft] = useUiState("", "draft");
          const [count, setCount] = useUiState(0, "count");
          const [items, setItems] = useUiState(["alpha"] as const, "items");
          const node = validateAndLowerNode(
            <CustomBox>
              <Show when={open}>
                <CustomLabel>{draft}</CustomLabel>
              </Show>
              <CustomLabel>{count}</CustomLabel>
              <CustomBtn
                onClick={batch(
                  setItems.push(draft),
                  setDraft.clear,
                  setCount.inc(1),
                  setOpen.toggle,
                )}
              >
                Commit
              </CustomBtn>
            </CustomBox>,
          );
          return { ir: node, decls: localStates.decls };
        });
        world.ir = out.ir;
        world.decls = out.decls;
        return;
      }
      case "local state declarations and ordered local_action ops are recorded cleanly": {
        assert.deepEqual(world.decls, [
          { id: "open", kind: "bool", initial: true },
          { id: "draft", kind: "string", initial: "" },
          { id: "count", kind: "int", initial: 0 },
          { id: "items", kind: "string_list", initial: ["alpha"] },
        ]);
        const btn = world.ir?.children[2];
        assert.equal(btn?.kind, "node");
        if (btn?.kind === "node") {
          assert.equal(btn.node.props.on_press?.kind, "local_action");
          if (btn.node.props.on_press?.kind === "local_action") {
            assert.deepEqual(
              btn.node.props.on_press.ops.map((o) => o.op),
              ["push_from", "clear_string", "inc", "toggle"],
            );
          }
        }
        return;
      }

      case "a Rust page.rs contract with #[draki_enum], #[draki_model], and #[draki_actions]": {
        const dir = await mkdtemp(join(tmpdir(), "draki-core-bdd-contract-"));
        world.tempDirs.push(dir);
        const rsPath = join(dir, "page.rs");
        await writeFile(
          rsPath,
          `use draki_contract::{draki_actions, draki_enum, draki_model};

#[draki_enum]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    Editor,
    #[default]
    Split,
    Preview,
}

#[draki_model]
#[derive(Debug, Default)]
pub struct State {
    #[draki(toggle)]
    pub sidebar_open: bool,
    #[draki(set)]
    pub view_mode: ViewMode,
    pub files: Vec<String>,
}

#[draki_actions]
impl State {
    pub fn is_split(&self) -> bool { self.view_mode == ViewMode::Split }
    pub fn create_file(&mut self, name: String) { self.files.push(name); }
    #[draki(on_mount, then = "on_saved")]
    pub fn save(&mut self) -> impl std::future::Future<Output = Result<String, String>> + Send + 'static {
        async move { Ok("ok".to_string()) }
    }
    pub fn on_saved(&mut self, _res: Result<String, String>) {}
}
`,
          "utf8",
        );
        world.contractRsPath = rsPath;
        return;
      }
      case "parseRustContract and generateContractTs run and a symbolic contract proxy is lowered with batch()": {
        assert.ok(world.contractRsPath);
        const genPath = join(dirname(world.contractRsPath), ".draki", "page.gen.ts");
        const spec = await parseRustContract(world.contractRsPath, genPath);
        assert.ok(spec);
        world.contractSpecName = spec.structName;
        world.contractGenTs = generateContractTs(spec);

        const model = createContractModelProxy<{
          view_mode: "editor" | "split" | "preview";
          is_split(): boolean;
        }>({ fields: { view_mode: "str" }, getters: { is_split: {} } });
        const createFile = createContractAction<[name: StrInput]>("CreateFile");
        const setViewMode = createContractAction<[value: "editor" | "split" | "preview"]>(
          "SetViewMode",
          { payload: true, enumType: "ViewMode" },
        );

        world.contractCombinedIr = runWithEvalContext({}, () => {
          const [draft, setDraft] = useUiState("", "draft");
          return validateAndLowerNode(
            <CustomBox>
              <Show when={model.is_split()}>
                <CustomLabel>{model.view_mode}</CustomLabel>
              </Show>
              <CustomBtn onClick={setViewMode("preview")} onChange={setViewMode}>
                Mode
              </CustomBtn>
              <CustomBtn onClick={batch(createFile(draft), setDraft.clear)}>Create</CustomBtn>
            </CustomBox>,
          );
        });
        return;
      }
      case "generated TypeScript bindings, contract_action props, and mixed combined_action batches match the Rust contract": {
        assert.equal(world.contractSpecName, "State");
        assert.ok(world.contractGenTs);
        assert.match(world.contractGenTs, /export type ViewMode = "editor" \| "split" \| "preview";/);
        assert.match(
          world.contractGenTs,
          /toggleSidebarOpen: createContractAction<\[\]>\("ToggleSidebarOpen"\)/,
        );
        assert.match(
          world.contractGenTs,
          /setViewMode: createContractAction<\[value: StrInput<ViewMode>\]>\("SetViewMode", \{ payload: true, enumType: "ViewMode" \}\)/,
        );
        assert.doesNotMatch(world.contractGenTs, /onSaved:/);

        const ir = world.contractCombinedIr;
        assert.ok(ir);
        const modeBtn = ir.children[1];
        assert.equal(modeBtn?.kind, "node");
        if (modeBtn?.kind === "node") {
          assert.deepEqual(modeBtn.node.props.on_press, {
            kind: "contract_action",
            variant: "SetViewMode",
            args: [{ kind: "literal_string", value: "preview" }],
            enumType: "ViewMode",
          });
          assert.deepEqual(modeBtn.node.props.on_change, {
            kind: "contract_action",
            variant: "SetViewMode",
            acceptsPayload: true,
            enumType: "ViewMode",
          });
        }
        const createBtn = ir.children[2];
        assert.equal(createBtn?.kind, "node");
        if (createBtn?.kind === "node") {
          assert.equal(createBtn.node.props.on_press?.kind, "combined_action");
          if (createBtn.node.props.on_press?.kind === "combined_action") {
            assert.equal(createBtn.node.props.on_press.actions[0]?.kind, "contract_action");
            assert.equal(createBtn.node.props.on_press.actions[1]?.kind, "local_action");
          }
        }
        return;
      }

      case "symbolic UI and list expressions": {
        return;
      }
      case "Show with fallback, fluent BoolExpr.branch(), For, and ListExpr.each() are lowered": {
        const state = createStateProxy<{ records: { title: string }[] }>();
        world.ir = runWithEvalContext({}, () => {
          const [loading] = useUiState(false, "loading");
          const [items, setItems] = useUiState(["alpha", "beta"], "items");
          return validateAndLowerNode(
            <CustomBox>
              <Show when={loading} fallback={<CustomLabel>Ready</CustomLabel>}>
                <CustomLabel>Loading</CustomLabel>
              </Show>
              {loading.not().branch(<CustomLabel>Count: {items.len()}</CustomLabel>)}
              <For each={state.records}>{(rec) => <CustomLabel>{rec.title}</CustomLabel>}</For>
              {items.each((item, idx) => (
                <CustomBtn onClick={setItems.removeAt(idx)}>
                  #{idx} {item}
                </CustomBtn>
              ))}
            </CustomBox>,
          );
        });
        return;
      }
      case "Show, For, op_call expressions, loop_item bindings, and indexed remove_at actions are emitted in IR": {
        const ir = world.ir;
        assert.ok(ir);
        assert.equal(ir.children.length, 4);

        const show0 = ir.children[0];
        assert.equal(show0?.kind, "node");
        if (show0?.kind === "node") {
          assert.equal(show0.node.tag, "Show");
          assert.equal(show0.node.props.fallback?.kind, "node");
        }

        const branch1 = ir.children[1];
        assert.equal(branch1?.kind, "node");
        if (branch1?.kind === "node") {
          assert.equal(branch1.node.tag, "Show");
          assert.deepEqual(branch1.node.props.when, {
            kind: "expr",
            expr: {
              kind: "op_call",
              op: "not",
              args: [{ kind: "state", path: ["loading"], source: "ui" }],
            },
          });
        }

        const for2 = ir.children[2];
        assert.equal(for2?.kind, "node");
        if (for2?.kind === "node") {
          assert.equal(for2.node.tag, "For");
          const body = for2.node.children[0];
          assert.equal(body?.kind, "node");
          if (body?.kind === "node") {
            assert.deepEqual(body.node.children, [
              { kind: "loop_item", var_name: "item", path: ["title"] },
            ]);
          }
        }

        const each3 = ir.children[3];
        assert.equal(each3?.kind, "node");
        if (each3?.kind === "node") {
          assert.equal(each3.node.tag, "For");
          const rowBtn = each3.node.children[0];
          assert.equal(rowBtn?.kind, "node");
          if (rowBtn?.kind === "node") {
            assert.deepEqual(rowBtn.node.props.on_press, {
              kind: "local_action",
              ops: [{ op: "remove_at", field: "items", index_var: "index" }],
            });
          }
        }
        return;
      }

      case "symbolic state proxies and TSX sources containing forbidden runtime JS branching": {
        world.branchErrors = [];
        return;
      }
      case "static evaluation guards and JSX lowering run on each forbidden pattern": {
        const state = createStateProxy<{ count: number; name: string }>();
        const cases: Array<{
          label: string;
          expectedMessage: RegExp;
          expectedTag?: string;
          run: () => unknown;
        }> = [
          {
            label: "ternary",
            expectedMessage: /Static guard violation in page\.tsx: detected JS ternary expression/,
            run: () =>
              assertNoDynamicStateBranching(
                "export default function P({ state }) { return state.open ? <Text>A</Text> : <Text>B</Text>; }",
                "page.tsx",
              ),
          },
          {
            label: "logical &&",
            expectedMessage: /Static guard violation in page\.tsx: detected JS logical branching/,
            run: () =>
              assertNoDynamicStateBranching(
                "export default function P({ state }) { return state.open && <Text>A</Text>; }",
                "page.tsx",
              ),
          },
          {
            label: "negation !",
            expectedMessage: /Static guard violation in page\.tsx: detected JS boolean negation/,
            run: () =>
              assertNoDynamicStateBranching(
                "export default function P() { return !model.ready; }",
                "page.tsx",
              ),
          },
          {
            label: "if-statement",
            expectedMessage: /Static guard violation in page\.tsx: detected JS 'if' statement branching/,
            run: () =>
              assertNoDynamicStateBranching(
                "export default function P({ state }) { if (state.flag) return <Text>A</Text>; return <Text>B</Text>; }",
                "page.tsx",
              ),
          },
          {
            label: "number coercion",
            expectedMessage: /Illegal compile-time operation on symbolic state "state\.count"/,
            run: () => (state.count as unknown as number) + 1,
          },
          {
            label: "string coercion",
            expectedMessage: /Illegal compile-time operation on symbolic state "state\.name"/,
            run: () => `Hello ${state.name}`,
          },
          {
            label: "raw HTML",
            expectedMessage: /Intrinsic HTML element <div> is not supported by draki/,
            expectedTag: "div",
            run: () => {
              // @ts-expect-error raw HTML element is forbidden
              return <div>nope</div>;
            },
          },
        ];
        for (const c of cases) {
          try {
            c.run();
            world.branchErrors.push({
              label: c.label,
              expectedMessage: c.expectedMessage,
              expectedTag: c.expectedTag,
              err: undefined,
            });
          } catch (err) {
            world.branchErrors.push({
              label: c.label,
              expectedMessage: c.expectedMessage,
              expectedTag: c.expectedTag,
              err,
            });
          }
        }
        return;
      }
      case "every ternary, logical &&, negation !, if-statement, string/number coercion, and raw HTML tag throws StaticEvalError": {
        assert.equal(world.branchErrors.length, 7);
        for (const { label, expectedMessage, expectedTag, err } of world.branchErrors) {
          assert.ok(
            err instanceof StaticEvalError,
            `expected StaticEvalError for "${label}", got ${String(err)}`,
          );
          assert.match(err.message, expectedMessage, `unexpected error message for "${label}"`);
          if (expectedTag !== undefined) {
            assert.equal(err.tag, expectedTag, `unexpected error tag for "${label}"`);
          }
        }
        return;
      }

      case "a component invoking useTheme, useWindowTitle, useTextEditor, and useMarkdown": {
        return;
      }
      case "the component is evaluated inside runWithEvalContext": {
        const out = runWithEvalContext({ allowedParams: ["doc"] }, ({ localStates }) => {
          const theme = useTheme();
          const params = useParams<{ doc: string }>();
          useWindowTitle("Editor · ", params.doc);
          const editor = useTextEditor("# Notes", "editor");
          const preview = useMarkdown("# Notes", "preview");
          void editor;
          void preview;

          const node = validateAndLowerNode(
            <CustomBox>
              <CustomLabel>{theme.current}</CustomLabel>
              <Show when={theme.isDark}>
                <CustomBtn onClick={theme.setLight}>Light</CustomBtn>
              </Show>
              <CustomBtn onClick={theme.toggle}>Toggle</CustomBtn>
            </CustomBox>,
          );
          return {
            ir: node,
            xml: renderIrToXml(node),
            decls: localStates.decls,
            windowTitle: localStates.windowTitle,
          };
        });
        world.ir = out.ir;
        world.xml = out.xml;
        world.decls = out.decls;
        world.windowTitle = out.windowTitle;
        return;
      }
      case "theme expressions/actions, window title segments, and text_editor / markdown_items state declarations are lowered": {
        assert.ok(world.xml);
        assert.match(world.xml, /<ThemeName \/>/);
        assert.match(world.xml, /when="theme\.is_dark"/);
        assert.match(world.xml, /on_press="Theme::set_light"/);
        assert.match(world.xml, /on_press="Theme::toggle"/);
        assert.deepEqual(world.windowTitle, [
          { kind: "text", value: "Editor · " },
          { kind: "param", name: "doc" },
        ]);
        assert.ok(world.decls?.some((d) => d.id === "editor" && d.kind === "text_editor"));
        assert.ok(world.decls?.some((d) => d.id === "preview" && d.kind === "markdown_items"));
        return;
      }

      case "a @fontsource/jetbrains-mono font and a temporary local PNG image": {
        const dir = await mkdtemp(join(tmpdir(), "draki-core-bdd-img-"));
        world.tempDirs.push(dir);
        await writeFile(join(dir, "banner.png"), TINY_PNG);
        return;
      }
      case "fontsource() and localImage() register assets and are referenced in JSX": {
        const demoDir = resolve(__dirname, "../../../examples/app-router-demo");
        const mono = fontsource("@fontsource/jetbrains-mono", {
          weights: [400, 700],
          subset: "latin",
          resolveFrom: demoDir,
        });
        world.fontFamily = mono.family;
        world.fontFileCount = mono.files.length;
        for (const f of mono.files) {
          assert.match(f.fileName, /\.ttf$/);
          assert.equal(f.bytes[0], 0x00);
          assert.equal(f.bytes[1], 0x01);
          assert.equal(f.bytes[2], 0x00);
          assert.equal(f.bytes[3], 0x00);
        }

        const imgDir = world.tempDirs[world.tempDirs.length - 1]!;
        const img = localImage("./banner.png", { resolveFrom: imgDir });
        world.imageFileName = img.fileName;

        world.imageIr = validateAndLowerNode(
          <Column>
            <CustomLabel style={{ fontFamily: mono }}>Mono</CustomLabel>
            <Image src={img} />
          </Column>,
        );
        return;
      }
      case "TrueType SFNT bytes and hashed image assets are registered and lowered into IR props": {
        assert.equal(world.fontFamily, "JetBrains Mono");
        assert.equal(world.fontFileCount, 2);
        assert.ok(resolveRegisteredFont("JetBrains Mono"));
        assert.ok(world.imageFileName && /^banner-[0-9a-f]{8}\.png$/.test(world.imageFileName));
        const regImg = resolveRegisteredImage(world.imageFileName);
        assert.ok(regImg);
        assert.deepEqual(Buffer.from(regImg.bytes), TINY_PNG);

        const labelNode = world.imageIr?.children[0];
        const imgNode = world.imageIr?.children[1];
        assert.equal(labelNode?.kind, "node");
        assert.equal(imgNode?.kind, "node");
        if (labelNode?.kind === "node") {
          assert.deepEqual(labelNode.node.props.font_family, {
            kind: "string",
            value: "JetBrains Mono",
          });
        }
        if (imgNode?.kind === "node") {
          assert.deepEqual(imgNode.node.props.src, {
            kind: "image_asset",
            file_name: world.imageFileName,
          });
        }
        return;
      }

      case "a component binding clipboard, dialog, opener, notify, screenshot, windows, and custom pluginEffect handlers": {
        world.effectValidationErrors = [];
        return;
      }
      case "the component is evaluated and invalid pluginEffect inputs are tested": {
        world.effectsIr = runWithEvalContext({ allowedParams: ["slug"] }, () => {
          const [textVal, setTextVal] = useUiState("hello", "textVal");
          const [flag, setFlag] = useUiState(false, "flag");
          const params = useParams<{ slug: string }>();
          const pathname = usePathname();
          void flag;

          const badEffectCases: Array<{
            label: string;
            expectedMessage: RegExp;
            run: () => unknown;
          }> = [
            {
              label: "empty plugin id",
              expectedMessage:
                /pluginEffect\(plugin, command\) requires a non-empty alphanumeric\/hyphen\/underscore plugin identifier/,
              run: () => pluginEffect("", "cmd"),
            },
            {
              label: "invalid command name",
              expectedMessage: /pluginEffect\("valid", command\) requires a non-empty command name/,
              run: () => pluginEffect("valid", "bad cmd!"),
            },
            {
              label: "pluginEffect non-string setter",
              expectedMessage:
                /pluginEffect\("dialog", "pick_file"\) targetSetter requires a string useUiState\(""\) setter/,
              run: () => pluginEffect("dialog", "pick_file", [], setFlag as never),
            },
            {
              label: "clipboard.read non-string setter",
              expectedMessage: /clipboard\.read\(setter\) requires a string useUiState\(""\) setter/,
              run: () => clipboard.read(setFlag as never),
            },
            {
              label: "windows.list non-string setter",
              expectedMessage:
                /pluginEffect\("multi-window", "list"\) targetSetter requires a string useUiState\(""\) setter/,
              run: () => windows.list(setFlag as never),
            },
          ];
          for (const bad of badEffectCases) {
            try {
              bad.run();
              world.effectValidationErrors.push({
                label: bad.label,
                expectedMessage: bad.expectedMessage,
                err: undefined,
              });
            } catch (err) {
              world.effectValidationErrors.push({
                label: bad.label,
                expectedMessage: bad.expectedMessage,
                err,
              });
            }
          }

          return validateAndLowerNode(
            <CustomBox>
              <CustomBtn onClick={batch(clipboard.write(textVal), clipboard.read(setTextVal))}>
                Clip
              </CustomBtn>
              <CustomBtn onClick={dialog.openFile(setTextVal)}>Open</CustomBtn>
              <CustomBtn onClick={dialog.saveFile(setTextVal)}>Save</CustomBtn>
              <CustomBtn onClick={opener.openUrl("https://draki.dev")}>Docs</CustomBtn>
              <CustomBtn onClick={notify("Saved", pathname)}>Notify</CustomBtn>
              <CustomBtn onClick={screenshot.capturePrimary(setTextVal)}>Shot</CustomBtn>
              <CustomBtn
                onClick={windows.open(
                  { label: "inspector", route: "/inspect", width: 500, height: 400 },
                  setTextVal,
                )}
              >
                Win
              </CustomBtn>
              <CustomBtn
                onClick={pluginEffect("telemetry", "track", [params.slug, 7, true], setTextVal)}
              >
                Track
              </CustomBtn>
            </CustomBox>,
          );
        });
        return;
      }
      case "all valid effects lower to structured local_action ops and invalid identifiers or non-string setters throw StaticEvalError": {
        const ir = world.effectsIr;
        assert.ok(ir);
        const opsOf = (idx: number) => {
          const c = ir.children[idx];
          assert.equal(c?.kind, "node");
          assert.equal(c.node.props.on_press?.kind, "local_action");
          return c.node.props.on_press.ops;
        };

        assert.deepEqual(opsOf(0), [
          { op: "clipboard_write", value: { kind: "state", field: "text_val" } },
          { op: "clipboard_read", target_field: "text_val" },
        ]);
        assert.equal(opsOf(1)[0]?.op, "plugin_effect");
        assert.deepEqual(opsOf(1)[0], {
          op: "plugin_effect",
          plugin: "dialog",
          command: "pick_file",
          args: [],
          target_field: "text_val",
        });
        assert.deepEqual(opsOf(2)[0], {
          op: "plugin_effect",
          plugin: "dialog",
          command: "save_file",
          args: [],
          target_field: "text_val",
        });
        assert.deepEqual(opsOf(3)[0], {
          op: "plugin_effect",
          plugin: "opener",
          command: "open_url",
          args: [{ kind: "string", value: "https://draki.dev" }],
        });
        assert.deepEqual(opsOf(4)[0], {
          op: "plugin_effect",
          plugin: "notification",
          command: "send",
          args: [{ kind: "string", value: "Saved" }, { kind: "route_pathname" }],
        });
        assert.deepEqual(opsOf(5)[0], {
          op: "plugin_effect",
          plugin: "screenshot",
          command: "capture_primary",
          args: [],
          target_field: "text_val",
        });
        assert.equal(
          opsOf(6)[0]?.op === "plugin_effect" && opsOf(6)[0].plugin,
          "multi-window",
        );
        assert.deepEqual(opsOf(7)[0], {
          op: "plugin_effect",
          plugin: "telemetry",
          command: "track",
          args: [
            { kind: "param", name: "slug" },
            { kind: "number", value: 7 },
            { kind: "boolean", value: true },
          ],
          target_field: "text_val",
        });

        assert.equal(world.effectValidationErrors.length, 5);
        for (const { label, expectedMessage, err } of world.effectValidationErrors) {
          assert.ok(
            err instanceof StaticEvalError,
            `expected StaticEvalError for "${label}", got ${String(err)}`,
          );
          assert.match(err.message, expectedMessage, `unexpected error message for "${label}"`);
        }
        return;
      }

      default:
        throw new Error(`Unhandled BDD step on line ${step.line}: ${text}`);
    }
  },
  async (world) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
    clearRegisteredImages();
    clearRegisteredFonts();
    for (const dir of world.tempDirs) {
      await rm(dir, { recursive: true, force: true });
    }
  },
  { tag: "@core-ts" },
);
