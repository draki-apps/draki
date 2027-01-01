import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  For,
  GPUI_CONTRACT_EMIT,
  Input,
  StaticEvalError,
  Text,
  batch,
  blur,
  clipboard,
  createContractModelProxy,
  dialog,
  emitContractRustModule,
  opener,
  pluginEffect,
  runWithEvalContext,
  structSchema,
  useParams,
  useSearchParams,
  useShortcut,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  type AppIrTree,
  type ListExpr,
  type NumExpr,
  type RustContractSpec,
  type StrExpr,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { generateGpuiAppRs } from "../src/index.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    throw new Error(`Failed to invoke rustfmt syntax validator: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `rustfmt failed to parse generated Rust:\n${res.stderr}`);
}

function sliceRustBlock(code: string, startMarker: string, endMarker: string): string {
  const start = code.indexOf(startMarker);
  assert.ok(start >= 0, `missing marker: ${startMarker}`);
  const end = code.indexOf(endMarker, start + startMarker.length);
  assert.ok(end > start, `missing end marker ${endMarker} after ${startMarker}`);
  return code.slice(start, end);
}

describe("GPUI Cross-Engine Runtime, Router, State & Shortcut Parity (Wave 1B)", () => {
  test("B-04: rejects returnsTask contract methods on GPUI with StaticEvalError in both contract and full router codegen", () => {
    const taskContract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "HomeState",
      messageName: "Message",
      enums: [],
      fields: [],
      methods: [
        {
          name: "spawn_sync",
          kind: "action",
          params: [],
          returnsTask: true,
        },
      ],
    };

    assert.throws(
      () => emitContractRustModule("page_home", taskContract, GPUI_CONTRACT_EMIT),
      (err) =>
        err instanceof StaticEvalError &&
        /spawn_sync/.test(err.message) &&
        /GPUI/.test(err.message) &&
        /then/.test(err.message),
    );

    const pageIr = runWithEvalContext({ engine: "gpui" }, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      root: validateAndLowerNode(jsx(Text, { children: "Home" })),
    }));

    assert.throws(
      () =>
        generateGpuiAppRs(
          {
            appDir: "/tmp/app",
            layouts: [],
            parallelSlots: [],
            pages: [
              {
                segments: [],
                tsxPath: "app/page.tsx",
                rsPath: "app/page.rs",
                variantName: "Home",
                moduleName: "page_home",
                appMsgVariant: "PageHome",
                viewFnName: "view_page_home",
                params: [],
                layoutIndices: [],
                contract: taskContract,
                ir: pageIr,
              },
            ],
          },
          "/tmp/src/generated",
        ),
      (err) => err instanceof StaticEvalError && /spawn_sync/.test(err.message),
    );
  });

  test("B-01 & B-23: allows on_plugin_event to receive *:error/*:failed events, guards 404 routes, validates handler signatures, and uses AtomicU64 + draki_runtime helpers", () => {
    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "HomeState",
      messageName: "Message",
      enums: [],
      fields: [],
      methods: [
        {
          name: "on_updater_error",
          kind: "action",
          params: [{ name: "err", rustType: "String", tsType: "string" }],
          onPluginEvent: { plugin: "updater", kind: "error" },
        },
        {
          name: "on_secret_failed",
          kind: "action",
          params: [],
          onPluginEvent: { plugin: "secret-store", kind: "failed" },
        },
      ],
    };

    const pageIr = runWithEvalContext({ engine: "gpui" }, (ctx) => {
      const [token, setToken] = useUiState("", "token");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Button, {
                onClick: pluginEffect("secret-store", "get", ["api_token"], setToken),
                children: "Load",
              }),
              jsx(Text, { children: token }),
            ],
          }),
        ),
      };
    });

    const tree: AppIrTree = {
      appDir: "/tmp/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "app/page.tsx",
          rsPath: "app/page.rs",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          contract,
          ir: pageIr,
        },
      ],
    };

    const rs = generateGpuiAppRs(tree, "/tmp/src/generated");
    assertValidRustSyntax(rs);

    // Rejects invalid on_plugin_event signatures (non-String parameter).
    const badContract: RustContractSpec = {
      ...contract,
      methods: [
        {
          name: "bad_handler",
          kind: "action",
          params: [{ name: "code", rustType: "i32", tsType: "number" }],
          onPluginEvent: { plugin: "updater", kind: "error" },
        },
      ],
    };
    assert.throws(
      () =>
        generateGpuiAppRs(
          {
            ...tree,
            pages: [{ ...tree.pages[0]!, contract: badContract }],
          },
          "/tmp/src/generated",
        ),
      (err) => err instanceof StaticEvalError && /one String parameter/.test(err.message),
    );

    const handleCmdBlock = sliceRustBlock(
      rs,
      "pub fn handle_host_command(",
      "pub fn dispatch(",
    );
    assert.ok(handleCmdBlock.includes("} else if !draki_runtime::is_plugin_result_kind(&reply.kind) {"));
    assert.ok(handleCmdBlock.includes("if self.state.router.current_route::<Route>().is_some() {"));
    assert.match(
      handleCmdBlock,
      /\(PageState::Home\(_\), "updater", "error"\) => \{[\s\S]*?OnUpdaterError\(reply\.payload\.clone\(\)\)/,
    );
    assert.match(
      handleCmdBlock,
      /\(PageState::Home\(_\), "secret-store", "failed"\) => \{[\s\S]*?OnSecretFailed/,
    );
    assert.ok(
      handleCmdBlock.includes(
        "if !draki_runtime::is_plugin_error_kind(&reply.kind)\n                        && draki_gpui_core::dispatch_plugin_event_hooks(",
      ),
    );

    // B-23: Process-wide AtomicU64 request ID and draki_runtime matching/parsing helpers.
    assert.ok(rs.includes("static __DRAKI_NEXT_PLUGIN_REQUEST_ID: std::sync::atomic::AtomicU64"));
    assert.ok(!rs.includes("next_plugin_request_id:"));
    assert.ok(rs.includes("draki_runtime::extract_plugin_correlation_id(payload)"));
    assert.ok(
      rs.includes("draki_runtime::plugin_event_matches_command(&reply.kind, &entry.command)"),
    );
    assert.ok(rs.includes("draki_runtime::parse_plugin_result_payload(trimmed)"));
    assert.match(
      rs,
      /if trimmed\.is_empty\(\) \|\| trimmed == "null" \{\s*return None;\s*\}/,
    );
  });

  test("B-02, B-38 & plugin payloads/effects: ListExpr.map Clone::clone and scoped .to_string()/.to_vec(), searchParams fallback, unwrap_or, negative float get guard, and payload encoders", () => {
    const itemSchema = structSchema({
      label: "string",
      tags: "string[]",
      score: "int",
    });

    const numContract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "NumState",
      messageName: "Message",
      enums: [],
      fields: [{ name: "nums", rustType: "Vec<i32>", tsType: "number[]" }],
      methods: [],
    };
    const model = createContractModelProxy<{ nums: ListExpr<NumExpr> }>({
      fields: { nums: "list_num" },
    });

    const pageIr = runWithEvalContext({ engine: "gpui" }, (ctx) => {
      const [items] = useUiState([{ label: "one", tags: ["a", "b"], score: 7 }], {
        name: "items",
        schema: itemSchema,
      });
      const [outPath, setOutPath] = useUiState("", "out_path");
      const [negIdx] = useUiState(-2.5, "neg_idx");

      const sp = useSearchParams();
      const tab = sp.get("tab", "overview");
      const mappedScalars = model.nums.map((x) => x);
      const firstOrZero = model.nums.get(0).unwrapOr(0);
      const negVal = model.nums.get(negIdx).unwrapOr(99);

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Text, { children: tab }),
              jsx(Text, { children: mappedScalars.len() }),
              jsx(Text, { children: firstOrZero }),
              jsx(Text, { children: negVal }),
              jsx(Text, { children: outPath }),
              jsx(For, {
                each: items as unknown as ListExpr<{ label: StrExpr; tags: ListExpr<StrExpr> }>,
                children: (row) => {
                  const [scopedNote] = useUiState("note", "scoped_note");
                  const [scopedTags] = useUiState<string[]>(["s"], "scoped_tags");
                  const mappedScopedNotes = row.tags.map((_t) => scopedNote);
                  const mappedScopedTags = row.tags.map((_t) => scopedTags);
                  return jsxs(Column, {
                    children: [
                      jsx(Text, { children: row.label }),
                      jsx(Text, { children: mappedScopedNotes.len() }),
                      jsx(Text, { children: mappedScopedTags.len() }),
                    ],
                  });
                },
              }),
              jsx(Button, {
                onClick: batch(
                  opener.revealPath("/tmp/build.log"),
                  dialog.pickFiles(setOutPath, { title: "Pick files", directory: "/tmp" }),
                  dialog.pickFolder(setOutPath, { directory: "/tmp" }),
                  dialog.message("Info notice"),
                  dialog.message("Saved notice", setOutPath),
                  dialog.message("Build notice", "Completed", setOutPath),
                  dialog.message(
                    "Confirm deploy",
                    { description: "Proceed?", level: "warning", buttons: "yesNo" },
                    setOutPath,
                  ),
                  dialog.message(
                    { title: "Ready", description: "Done", level: "info", buttons: "okCancel" },
                    setOutPath,
                  ),
                  pluginEffect("secret-store", "set", ["api_key", "secret"], setOutPath),
                  pluginEffect("secret-store", "get", ["api_key"], setOutPath),
                  pluginEffect("secret-store", "has", ["api_key"], setOutPath),
                  pluginEffect("secret-store", "delete", ["api_key"]),
                  pluginEffect("autostart", "enable", []),
                  pluginEffect("autostart", "disable", []),
                  pluginEffect("autostart", "query", [], setOutPath),
                  pluginEffect("updater", "check", [], setOutPath),
                  pluginEffect("updater", "download_and_install", []),
                  pluginEffect("updater", "check_and_install", []),
                ),
                children: "Run",
              }),
            ],
          }),
        ),
      };
    });

    const rs = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "app/page.tsx",
            rsPath: "app/page.rs",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            contract: numContract,
            ir: pageIr,
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(rs);

    const viewFnStart = rs.indexOf("fn view_page_home(");
    assert.ok(viewFnStart > 0);
    const viewFnBlock = rs.slice(viewFnStart);
    // B-02: bare op_var uses Clone::clone; loop-scoped string/list inside map lambda uses .to_string() / .to_vec().
    assert.ok(viewFnBlock.includes("Clone::clone(__u0)"));
    assert.ok(
      viewFnBlock.includes(
        'draki_ops::map(&item.tags, |__u1| (state.ui.scoped_note.get(&index).map(|s| s.as_str()).unwrap_or("note")).to_string())',
      ),
    );
    assert.ok(
      viewFnBlock.includes(
        'draki_ops::map(&item.tags, |__u2| (state.ui.scoped_tags.get(&index).cloned().unwrap_or_else(|| vec!["s".to_string()])).to_vec())',
      ),
    );

    // B-38: useSearchParams().get(key, fallback), unwrap_or, and negative float get guard.
    assert.match(
      viewFnBlock,
      /draki_ops::select_str\(\s*router\.query\("tab"\)\.is_some\(\),\s*router\.query\("tab"\)\.unwrap_or\(""\),\s*"overview",?\s*\)/,
    );
    assert.ok(viewFnBlock.includes("draki_ops::unwrap_or("));
    assert.match(rs, /if idx < 0\.0 \|\| !idx\.is_finite\(\) \{\s*None\s*\}/);

    // Payloads & effects.
    const uiMod = sliceRustBlock(rs, "pub mod page_home_ui {", "pub mod page_home_combined {");
    assert.ok(uiMod.includes('"reveal_path"'));
    assert.ok(uiMod.includes('"pick_files"'));
    assert.ok(uiMod.includes('"pick_folder"'));
    assert.ok(uiMod.includes('"message"'));
    assert.ok(uiMod.includes('{{\\"title\\":{},\\"directory\\":{}}}'));
    assert.ok(uiMod.includes('{{\\"title\\":{},\\"description\\":{},\\"level\\":{},\\"buttons\\":{}}}'));
    assert.ok(uiMod.includes('{{\\"key\\":{},\\"value\\":{}}}'));
    assert.ok(uiMod.includes('"secret-store"'));
    assert.ok(uiMod.includes('"autostart"'));
    assert.ok(uiMod.includes('"updater"'));
  });

  test("B-27: resolves not-found.tsx useWindowTitle with zero page titles and passes baseParams into parallel slot default.tsx", () => {
    const slotDefaultContract: RustContractSpec = {
      rsPath: "app/orgs/[org]/@aside/default.rs",
      genTsPath: "app/orgs/[org]/@aside/.draki/default.gen.ts",
      structName: "AsideDefaultState",
      messageName: "Message",
      enums: [],
      fields: [],
      hasNewConstructor: true,
      methods: [{ name: "boot_aside", kind: "action", params: [], onMount: true }],
    };

    const orgLayoutIr = runWithEvalContext({ engine: "gpui" }, () => {
      const root = validateAndLowerNode(jsx(Column, { children: [jsx(Text, { children: "Shell" })] }));
      root.children.push(
        {
          kind: "node",
          node: { tag: "Slot", props: { name: { kind: "string", value: "children" } }, children: [] },
        },
        {
          kind: "node",
          node: { tag: "Slot", props: { name: { kind: "string", value: "aside" } }, children: [] },
        },
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/orgs/[org]/layout.tsx",
        slot_names: ["aside"],
        root,
      };
    });

    const asideDefaultIr = runWithEvalContext({ engine: "gpui" }, () => {
      const params = useParams<{ org: string }>();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/orgs/[org]/@aside/default.tsx",
        root: validateAndLowerNode(jsx(Text, { children: params.org })),
      };
    });

    const orgPageIr = runWithEvalContext({ engine: "gpui" }, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/orgs/[org]/page.tsx",
      root: validateAndLowerNode(jsx(Text, { children: "Org" })),
    }));

    const notFoundIr = runWithEvalContext({ engine: "gpui" }, (ctx) => {
      useWindowTitle("GPUI 404 Title");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/not-found.tsx",
        window_title: ctx.localStates.windowTitle,
        root: validateAndLowerNode(jsx(Text, { children: "Missing" })),
      };
    });

    const rs = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [
          {
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            tsxPath: "app/orgs/[org]/layout.tsx",
            moduleName: "layout_org",
            fieldName: "org_layout",
            appMsgVariant: "LayoutOrg",
            viewFnName: "view_layout_org",
            slotNames: ["aside"],
            parallelSlotIndices: [0],
            params: ["org"],
            ir: orgLayoutIr,
          },
        ],
        parallelSlots: [
          {
            name: "aside",
            layoutIndex: 0,
            baseSegments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            fieldName: "org_aside",
            pascalId: "OrgAside",
            pages: [],
            fallback: {
              tsxPath: "app/orgs/[org]/@aside/default.tsx",
              rsPath: "app/orgs/[org]/@aside/default.rs",
              moduleName: "slot_org_aside_default",
              appMsgVariant: "SlotOrgAsideDefault",
              viewFnName: "view_slot_org_aside_default",
              contract: slotDefaultContract,
              ir: asideDefaultIr,
            },
          },
        ],
        notFoundEntries: [
          {
            kind: "not_found",
            segments: [],
            tsxPath: "app/not-found.tsx",
            moduleName: "nf_root",
            fieldName: "nf_root",
            appMsgVariant: "NfRoot",
            viewFnName: "view_nf_root",
            params: [],
            layoutIndices: [],
            ir: notFoundIr,
          },
        ],
        pages: [
          {
            segments: [
              { kind: "static", name: "orgs" },
              { kind: "dynamic", name: "org" },
            ],
            tsxPath: "app/orgs/[org]/page.tsx",
            variantName: "OrgsOrg",
            moduleName: "page_orgs_org",
            appMsgVariant: "PageOrgsOrg",
            viewFnName: "view_page_orgs_org",
            params: ["org"],
            layoutIndices: [0],
            ir: orgPageIr,
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(rs);

    const titleBlock = sliceRustBlock(rs, "pub fn title(&self) -> String {", "fn sync_route(");
    assert.ok(titleBlock.includes("if !Route::is_known_pathname(router.pathname()) {"));
    assert.ok(titleBlock.includes('"GPUI 404 Title"'));

    const slotBlock = sliceRustBlock(
      rs,
      "pub enum OrgAsideSlotState {",
      "pub struct ParallelSlotStates",
    );
    assert.ok(slotBlock.includes("Inactive,"));
    assert.ok(slotBlock.includes("Default { state: slot_org_aside_default::AsideDefaultState, __param_org: String }"));
    assert.ok(slotBlock.includes('format!("Default:{}", __draki_param_org)'));
    assert.ok(slotBlock.includes("slot_org_aside_default::AsideDefaultState::new("));
  });

  test("B-06, B-07, B-08, B-09, B-10, B-11, B-13, B-24: zero-shortcut history nav, capture/bubble shortcut split, theme sync, pre-mount guards, and queued clipboard follow-ups", () => {
    const zeroShortcutIr = runWithEvalContext({ engine: "gpui" }, (ctx) => {
      const [clip, setClip] = useUiState("", "clip");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Input, { id: "q", value: clip, onChange: setClip }),
              jsx(Button, {
                onClick: batch(clipboard.write("hello"), clipboard.read(setClip), blur()),
                children: "Sync",
              }),
            ],
          }),
        ),
      };
    });

    const zeroRs = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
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
            ir: zeroShortcutIr,
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(zeroRs);

    // B-06: Zero-shortcut app handles Alt+ArrowLeft/Right in bubble phase with !ev.is_held, exact ALT, and !has_focused_input, without shortcut boilerplate.
    assert.ok(zeroRs.includes("if ev.is_held {"));
    assert.ok(
      zeroRs.includes(
        "if !mods.alt || mods.control || mods.shift || mods.platform || mods.function {",
      ),
    );
    assert.ok(zeroRs.includes('"left" | "arrowleft" => Some(AppMessage::Router(RouterMessage::Back))'));
    assert.ok(
      zeroRs.includes('"right" | "arrowright" => Some(AppMessage::Router(RouterMessage::Forward))'),
    );
    assert.ok(zeroRs.includes("!this.inputs.has_focused_input(window, cx)"));
    assert.ok(!zeroRs.includes("match_shortcut"));
    assert.ok(!zeroRs.includes("intercept_keystrokes"));

    // B-09 & B-11: system_theme on AppState, SetSystem updates theme_mode, multi-window theme sync & live appearance observer.
    assert.ok(zeroRs.includes("pub system_theme: ThemeMode,"));
    assert.match(
      zeroRs,
      /ThemeMessage::SetSystem => \{\s*self\.theme_pref = ThemePreference::System;\s*self\.theme_mode = self\.system_theme;\s*\}/,
    );
    assert.ok(zeroRs.includes("draki_gpui_core::boot::register_window_theme_listener("));
    assert.ok(zeroRs.includes("draki_gpui_core::boot::broadcast_theme_to_other_windows("));
    assert.ok(zeroRs.includes("cx.observe_window_appearance(window,"));

    // B-10: route_guards installed BEFORE state.mount() in App::new_inner.
    const newInner = sliceRustBlock(zeroRs, "fn new_inner(", "pub fn window_label(");
    const guardAddIdx = newInner.indexOf("state.router.add_guard(");
    const mountIdx = newInner.indexOf("let effect = state.mount();");
    assert.ok(guardAddIdx > 0 && mountIdx > guardAddIdx);

    // B-13 & B-24: BlurInput command + queued ClipboardRead follow-ups drained iteratively in dispatch.
    assert.ok(zeroRs.includes("AppCommand::Window(WindowCommand::BlurInput) => {"));
    assert.ok(zeroRs.includes("self.queued_follow_ups.push_back(cb(text));"));
    assert.ok(
      zeroRs.includes("while let Some(step_msg) = current.take().or_else(|| self.queued_follow_ups.pop_front())"),
    );

    // B-07 & B-08: Capture vs bubble shortcut split, valid Option<bool> -> bool return type, and all-modifier pruning.
    const shortcutIr = runWithEvalContext({ engine: "gpui" }, (ctx) => {
      const [modalOpen, setModalOpen] = useUiState(true, "modal_open");
      useShortcut("Escape", setModalOpen(false));
      useShortcut("CmdOrCtrl+S", setModalOpen(true), { allowInInput: true });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: "Shortcuts" })),
      };
    });

    const scRs = generateGpuiAppRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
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
            ir: shortcutIr,
          },
        ],
      },
      "/tmp/src/generated",
    );
    assertValidRustSyntax(scRs);

    const captureOptFn = sliceRustBlock(
      scRs,
      "fn should_capture_shortcut_opt(",
      "pub fn should_capture_shortcut(",
    );
    assert.ok(captureOptFn.includes("-> Option<bool> {"));
    assert.ok(captureOptFn.includes("return Some(true);"));
    assert.ok(captureOptFn.includes("return Some(false);"));

    const pubCaptureFn = sliceRustBlock(
      scRs,
      "pub fn should_capture_shortcut(",
      "fn sync_route(",
    );
    assert.ok(pubCaptureFn.includes("-> bool {"));
    assert.ok(!pubCaptureFn.includes("return Some("));
    assert.ok(
      pubCaptureFn.includes("self.should_capture_shortcut_opt(event, input_focused).unwrap_or(false)"),
    );

    assert.ok(scRs.includes("cx.observe_keystrokes(move |this, ev, window, cx| {"));
    assert.ok(scRs.includes("&& ev.action.is_none()"));
    assert.ok(scRs.includes("draki_gpui_core::shortcut::keystroke_shortcut_key(&ev.keystroke)"));
    assert.ok(scRs.includes("active_mods.contains(*held_mods)"));
  });
});
