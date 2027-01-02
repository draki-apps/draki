import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  ComboBox,
  For,
  Input,
  StaticEvalError,
  Text,
  batch,
  blur,
  clipboard,
  createContractAction,
  createContractModelProxy,
  dialog,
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
import { emitContractRustModule } from "../src/contract_emit.ts";
import { createIcedEmitHelpers } from "../src/emit/plugin_helpers.ts";
import { formatRustCode, generateAppRouterRs } from "../src/index.ts";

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

describe("Iced Cross-Engine Runtime, Router, State & Shortcut Parity (Wave 1B)", () => {
  test("B-01 & B-23: dispatches on_plugin_event across primary and secondary windows (including *:error/*:failed) and matches pending plugin results via draki_runtime", () => {
    const homeContract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "HomeState",
      messageName: "Message",
      enums: [],
      fields: [],
      methods: [
        {
          name: "on_sync_tick",
          kind: "action",
          params: [{ name: "payload", rustType: "String", tsType: "string" }],
          onPluginEvent: { plugin: "multi-window", kind: "broadcast" },
        },
        {
          name: "on_update_error",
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

    const homeIr = runWithEvalContext({ engine: "iced" }, (ctx) => {
      const [secretVal, setSecretVal] = useUiState("", "secret_val");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Button, {
                onClick: pluginEffect("secret-store", "get", ["api_token"], setSecretVal),
                children: "Load Token",
              }),
              jsx(Text, { children: secretVal }),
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
          contract: homeContract,
          ir: homeIr,
        },
      ],
    };

    const plainRs = formatRustCode(generateAppRouterRs(tree, "/tmp/out"));
    const devtoolsRs = formatRustCode(generateAppRouterRs(tree, "/tmp/out", { devtools: true }));
    assertValidRustSyntax(plainRs);
    assertValidRustSyntax(devtoolsRs);

    const helperStart = plainRs.indexOf("fn __draki_page_plugin_event_messages(");
    assert.ok(helperStart > 0);
    const helperBlock = plainRs.slice(helperStart);
    assert.match(
      helperBlock,
      /\(PageState::Home\(_\), "multi-window", "broadcast"\) =>\s*\{?\s*vec!\[AppMessage::PageHome\(page_home_combined::Message::Data\(\s*page_home_msg::Message::OnSyncTick\(reply\.payload\.clone\(\)\),\s*\)\)\]/,
    );
    assert.match(
      helperBlock,
      /\(PageState::Home\(_\), "updater", "error"\) =>\s*\{?\s*vec!\[AppMessage::PageHome\(page_home_combined::Message::Data\(\s*page_home_msg::Message::OnUpdateError\(reply\.payload\.clone\(\)\),\s*\)\)\]/,
    );
    assert.match(
      helperBlock,
      /\(PageState::Home\(_\), "secret-store", "failed"\) =>\s*\{?\s*vec!\[AppMessage::PageHome\(\s*page_home_combined::Message::Data\(\s*page_home_msg::Message::OnSecretFailed,?\s*\),?\s*\)\]/,
    );

    // Rejects invalid on_plugin_event signatures (getters or non-String parameters).
    const badContract: RustContractSpec = {
      ...homeContract,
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
        generateAppRouterRs(
          {
            ...tree,
            pages: [{ ...tree.pages[0]!, contract: badContract }],
          },
          "/tmp/out",
        ),
      (err) => err instanceof StaticEvalError && /one String parameter/.test(err.message),
    );

    // B-01: Primary & secondary windows both receive non-result plugin events when on a matched route.
    const pluginCmdBlock = sliceRustBlock(
      devtoolsRs,
      "AppCommand::Plugin(event) => {",
      "AppCommand::Exit =>",
    );
    assert.match(
      pluginCmdBlock,
      /!self\.primary_window_closed\s*&&\s*self\.router\.current_route::<Route>\(\)\.is_some\(\)/,
    );
    assert.ok(pluginCmdBlock.includes("for (&win_id, sec) in &self.secondary_windows"));
    assert.ok(pluginCmdBlock.includes("sec.router.current_route::<Route>().is_some()"));
    assert.match(
      pluginCmdBlock,
      /draki_iced_core::dispatch_plugin_event_hooks\(\s*&event\.plugin,\s*&event\.kind,\s*&event\.payload,?\s*\)/,
    );
    assert.ok(!plainRs.includes("draki_iced_core::"));

    // B-23: Process-wide AtomicU64 request IDs and shared draki_runtime matching/parsing helpers.
    assert.ok(plainRs.includes("static __DRAKI_NEXT_PLUGIN_REQUEST_ID: std::sync::atomic::AtomicU64"));
    assert.ok(plainRs.includes("command: event.kind.clone()"));
    assert.ok(plainRs.includes("draki_runtime::extract_plugin_correlation_id(payload)"));
    assert.ok(
      plainRs.includes("draki_runtime::plugin_event_matches_command(&reply.kind, &entry.command)"),
    );
    assert.ok(plainRs.includes("draki_runtime::parse_plugin_result_payload(trimmed)"));
    assert.match(
      plainRs,
      /if trimmed\.is_empty\(\) \|\| trimmed == "null" \{\s*return None;\s*\}/,
    );
  });

  test("B-03, B-04, B-26, B-38 & plugin payloads/effects: Copy/string_list loop_item args, searchParams fallback, unwrap_or, negative float get guard, and payload encoders", () => {
    const rowSchema = structSchema({
      code: "int",
      tags: "string[]",
    });
    const actionContract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "ActionState",
      messageName: "Message",
      enums: [],
      fields: [
        { name: "nums", rustType: "Vec<i32>", tsType: "number[]" },
        { name: "tag_groups", rustType: "Vec<Vec<String>>", tsType: "string[][]" },
      ],
      methods: [
        {
          name: "pick_scalar",
          kind: "action",
          params: [{ name: "n", rustType: "i32", tsType: "number" }],
        },
        {
          name: "pick_tags",
          kind: "action",
          params: [{ name: "tags", rustType: "Vec<String>", tsType: "string[]" }],
        },
        {
          name: "bg_refresh",
          kind: "action",
          params: [],
          returnsTask: true,
        },
      ],
    };

    // B-04: Iced supports returnsTask (.discard()).
    const contractMod = emitContractRustModule("page_home", actionContract);
    assert.ok(contractMod.code.includes("self.bg_refresh().discard()"));

    // B-26: EngineEmitHelpers.emitStringListExpr supports loop_item string lists.
    const emitHelpers = createIcedEmitHelpers(
      {
        mode: { kind: "routed_page", msgPath: "Message" },
        loopVars: new Map([["item_0", { owned: false, localBorrow: false }]]),
      },
      () => "iced::widget::Space::new()",
    );
    assert.equal(
      emitHelpers.emitStringListExpr({
        kind: "loop_item",
        var_name: "item_0",
        path: ["tags"],
      }),
      "item_0.tags.iter().map(|s| s.to_string()).collect::<Vec<String>>()",
    );

    const model = createContractModelProxy<{
      nums: ListExpr<NumExpr>;
      tag_groups: ListExpr<ListExpr<StrExpr>>;
    }>({
      fields: {
        nums: "list_num",
        tag_groups: "list_str_list" as never,
      },
    });
    const pickScalar = createContractAction<[number]>("PickScalar", { payload: true });
    const pickTags = createContractAction<[readonly string[]]>("PickTags", { payload: true });

    const pageIr = runWithEvalContext({ engine: "iced" }, (ctx) => {
      const [rows] = useUiState([{ code: 1, tags: ["txt"] }], {
        name: "rows",
        schema: rowSchema,
      });
      const [selectedRow, setSelectedRow] = useUiState(
        { code: 0, tags: ["init"] },
        { name: "selected_row", schema: rowSchema },
      );
      const [lastNum, setLastNum] = useUiState(0, "last_num");
      const [savedPath, setSavedPath] = useUiState("", "saved_path");
      const [pickedFiles, setPickedFiles] = useUiState("", "picked_files");
      const [pickedDir, setPickedDir] = useUiState("", "picked_dir");
      const [dialogAck, setDialogAck] = useUiState("", "dialog_ack");
      const [negIdx] = useUiState(-1.5, "neg_idx");

      const sp = useSearchParams();
      const tabWithDefault = sp.get("tab", "overview");
      const tabWithoutDefault = sp.get("tab");
      const firstOrFallback = model.nums.get(0).unwrapOr(99);
      const negLookup = model.nums.get(negIdx).unwrapOr(42);
      const mappedCodes = rows.map((r) => r.code);

      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Text, { children: tabWithDefault }),
              jsx(Text, { children: tabWithoutDefault }),
              jsx(Text, { children: firstOrFallback }),
              jsx(Text, { children: negLookup }),
              jsx(Text, { children: lastNum }),
              jsx(Text, { children: selectedRow.tags.len() }),
              jsx(Text, { children: mappedCodes.len() }),
              jsx(Text, { children: savedPath }),
              jsx(Text, { children: pickedFiles }),
              jsx(Text, { children: pickedDir }),
              jsx(Text, { children: dialogAck }),
              jsx(For, {
                each: model.nums,
                children: (n) =>
                  jsx(Button, {
                    onClick: batch(
                      pickScalar(n as unknown as number),
                      setLastNum(n as unknown as number),
                    ),
                    children: "Scalar",
                  }),
              }),
              jsx(For, {
                each: rows as unknown as ListExpr<{ code: NumExpr; tags: ListExpr<StrExpr> }>,
                children: (row) =>
                  jsx(Button, {
                    onClick: batch(
                      pickTags(row.tags as unknown as readonly string[]),
                      setSelectedRow.setField("tags", row.tags as unknown as string[]),
                    ),
                    children: "RowTags",
                  }),
              }),
              jsx(For, {
                each: model.tag_groups,
                children: (exts) =>
                  jsx(Button, {
                    onClick: batch(
                      pickTags(exts as unknown as readonly string[]),
                      setSelectedRow.setField("tags", exts as unknown as string[]),
                    ),
                    children: "GroupTags",
                  }),
              }),
              jsx(Button, {
                onClick: batch(
                  opener.revealPath("/tmp/report.pdf"),
                  dialog.pickFiles(setPickedFiles, { title: "Choose files", directory: "/tmp" }),
                  dialog.pickFolder(setPickedDir, { directory: "/tmp" }),
                  dialog.message("Simple notice"),
                  dialog.message("Confirm notice", setDialogAck),
                  dialog.message("Build finished", "All checks green", setDialogAck),
                  dialog.message(
                    "Deploy ready",
                    { description: "Ship now?", level: "warning", buttons: "yesNo" },
                    setDialogAck,
                  ),
                  dialog.message(
                    { title: "Full options", description: "Done", level: "info", buttons: "okCancel" },
                    setDialogAck,
                  ),
                  pluginEffect("secret-store", "set", ["token", "abc"]),
                  pluginEffect("secret-store", "get", ["token"], setSavedPath),
                  pluginEffect("secret-store", "has", ["token"]),
                  pluginEffect("secret-store", "delete", ["token"]),
                  pluginEffect("autostart", "enable", []),
                  pluginEffect("autostart", "disable", []),
                  pluginEffect("autostart", "query", [], setDialogAck),
                  pluginEffect("updater", "check", [], setDialogAck),
                  pluginEffect("updater", "download_and_install", ["https://example.com/pkg"]),
                  pluginEffect("updater", "check_and_install", []),
                ),
                children: "Effects",
              }),
            ],
          }),
        ),
      };
    });

    const rs = formatRustCode(
      generateAppRouterRs(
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
              contract: actionContract,
              ir: pageIr,
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(rs);

    const viewStart = rs.indexOf("fn view_page_home");
    assert.ok(viewStart > 0);
    const viewBlock = rs.slice(viewStart);
    // B-03: Copy scalar & string_list loop_item compile cleanly via Clone::clone / (*item) / .to_vec().
    assert.ok(viewBlock.includes("Clone::clone(item)"));
    assert.ok(viewBlock.includes("(*item) as i32"));
    assert.ok(viewBlock.includes("item.tags.to_vec()"));
    assert.ok(viewBlock.includes("item.to_vec()"));

    // B-38: useSearchParams().get(key, fallback) lowers via router.query("tab").is_some() select.
    assert.match(
      viewBlock,
      /if router\.query\("tab"\)\.is_some\(\)\s*\{\s*router\.query\("tab"\)\.unwrap_or\(""\)\s*\}\s*else\s*\{\s*"overview"\s*\}/,
    );
    // B-38: OptionExpr.unwrapOr and negative float index guard.
    assert.ok(viewBlock.includes("draki_ops::unwrap_or("));
    assert.match(rs, /if idx < 0\.0 \|\| !idx\.is_finite\(\) \{\s*None\s*\}/);

    // Plugin payloads & new effect helpers.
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
    assert.ok(uiMod.includes('"download_and_install"'));
    assert.ok(uiMod.includes('"check_and_install"'));
  });

  test("B-05, B-25 & B-27: dynamic stateful layouts (Option<State>, ::new, mounted guard), not-found.tsx window title, parallel slot default.tsx baseParams, and outer-to-inner mount order", () => {
    const orgLayoutContract: RustContractSpec = {
      rsPath: "app/orgs/[org]/layout.rs",
      genTsPath: "app/orgs/[org]/.draki/layout.gen.ts",
      structName: "OrgLayoutState",
      messageName: "Message",
      enums: [],
      fields: [{ name: "org_title", rustType: "String", tsType: "string" }],
      hasNewConstructor: true,
      methods: [{ name: "load_org", kind: "action", params: [], onMount: true }],
    };

    const slotFallbackContract: RustContractSpec = {
      rsPath: "app/orgs/[org]/@panel/default.rs",
      genTsPath: "app/orgs/[org]/@panel/.draki/default.gen.ts",
      structName: "PanelDefaultState",
      messageName: "Message",
      enums: [],
      fields: [],
      hasNewConstructor: true,
      methods: [{ name: "init_panel", kind: "action", params: [], onMount: true }],
    };

    const pageContract: RustContractSpec = {
      rsPath: "app/orgs/[org]/page.rs",
      genTsPath: "app/orgs/[org]/.draki/page.gen.ts",
      structName: "OrgPageState",
      messageName: "Message",
      enums: [],
      fields: [],
      methods: [{ name: "load_page", kind: "action", params: [], onMount: true }],
    };

    const orgLayoutIr = runWithEvalContext({ engine: "iced" }, (ctx) => {
      const params = useParams<{ org: string }>();
      const [badge, setBadge] = useUiState("", "badge");
      const root = validateAndLowerNode(
        jsxs(Column, {
          children: [
            jsx(Button, { onClick: setBadge(params.org), children: params.org }),
            jsx(Text, { children: badge }),
          ],
        }),
      );
      root.children.push(
        {
          kind: "node",
          node: { tag: "Slot", props: { name: { kind: "string", value: "children" } }, children: [] },
        },
        {
          kind: "node",
          node: { tag: "Slot", props: { name: { kind: "string", value: "panel" } }, children: [] },
        },
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/orgs/[org]/layout.tsx",
        slot_names: ["panel"],
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const panelDefaultIr = runWithEvalContext({ engine: "iced" }, (ctx) => {
      const params = useParams<{ org: string }>();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/orgs/[org]/@panel/default.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(jsx(Text, { children: params.org })),
      };
    });

    const orgPageIr = runWithEvalContext({ engine: "iced" }, (ctx) => {
      const params = useParams<{ org: string }>();
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/orgs/[org]/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(jsx(Text, { children: params.org })),
      };
    });

    const homePageIr = runWithEvalContext({ engine: "iced" }, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      root: validateAndLowerNode(jsx(Text, { children: "Home" })),
    }));

    const notFoundIr = runWithEvalContext({ engine: "iced" }, (ctx) => {
      useWindowTitle("Missing Workspace — 404");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/not-found.tsx",
        window_title: ctx.localStates.windowTitle,
        root: validateAndLowerNode(jsx(Text, { children: "Not Found" })),
      };
    });

    const tree: AppIrTree = {
      appDir: "/tmp/app",
      layouts: [
        {
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "app/orgs/[org]/layout.tsx",
          rsPath: "app/orgs/[org]/layout.rs",
          moduleName: "layout_org",
          fieldName: "org_layout",
          appMsgVariant: "LayoutOrg",
          viewFnName: "view_layout_org",
          slotNames: ["panel"],
          parallelSlotIndices: [0],
          params: ["org"],
          contract: orgLayoutContract,
          ir: orgLayoutIr,
        },
      ],
      parallelSlots: [
        {
          name: "panel",
          layoutIndex: 0,
          baseSegments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          fieldName: "org_panel",
          pascalId: "OrgPanel",
          pages: [],
          fallback: {
            tsxPath: "app/orgs/[org]/@panel/default.tsx",
            rsPath: "app/orgs/[org]/@panel/default.rs",
            moduleName: "slot_org_panel_default",
            appMsgVariant: "SlotOrgPanelDefault",
            viewFnName: "view_slot_org_panel_default",
            contract: slotFallbackContract,
            ir: panelDefaultIr,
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
          segments: [],
          tsxPath: "app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: homePageIr,
        },
        {
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "app/orgs/[org]/page.tsx",
          rsPath: "app/orgs/[org]/page.rs",
          variantName: "OrgsOrg",
          moduleName: "page_orgs_org",
          appMsgVariant: "PageOrgsOrg",
          viewFnName: "view_page_orgs_org",
          params: ["org"],
          layoutIndices: [0],
          contract: pageContract,
          ir: orgPageIr,
        },
      ],
    };

    const rs = formatRustCode(generateAppRouterRs(tree, "/tmp/out"));
    assertValidRustSyntax(rs);

    // B-05: Option<LayoutOrgDynamicState>, ::new(org), None unmount, and mounted update guard.
    assert.ok(rs.includes("pub org_layout: Option<LayoutOrgDynamicState>"));
    assert.ok(rs.includes("layout_org_combined::State::new(__draki_param_org.clone())"));
    assert.ok(rs.includes("self.org_layout = None;"));
    assert.match(
      rs,
      /AppMessage::LayoutOrg\(__draki_msg\) => \{\s*if let Some\(__entry\) = &mut self\.layouts\.org_layout/,
    );

    // B-27: not-found.tsx title resolves on unmatched routes even with zero page titles.
    const nfTitleFn = sliceRustBlock(rs, "fn __draki_not_found_title(", "fn view_page_home");
    assert.ok(nfTitleFn.includes('"Missing Workspace — 404"'));
    assert.ok(rs.includes("__draki_not_found_title(router, theme_mode, layouts)"));

    // B-27: parallel slot default.tsx under dynamic layout tracks baseParams in Default & route_key.
    const slotEnum = sliceRustBlock(rs, "pub enum OrgPanelSlotState", "pub struct ParallelSlotStates");
    assert.ok(slotEnum.includes("Inactive,"));
    assert.ok(slotEnum.includes("Default {"));
    assert.ok(slotEnum.includes("org: String"));
    assert.ok(slotEnum.includes('format!("__default__:{}", __draki_param_org)'));
    assert.ok(rs.includes("slot_org_panel_default::PanelDefaultState::new("));

    // B-25: Standardized outer-to-inner mount order on boot, secondary window open, and router nav.
    const bootBlock = sliceRustBlock(rs, "pub fn boot()", "pub const DEFAULT_FONT");
    assert.ok(
      bootBlock.indexOf("app.layouts.on_mount(") < bootBlock.indexOf("app.slots.on_mount(") &&
        bootBlock.indexOf("app.slots.on_mount(") < bootBlock.indexOf("page_mount,"),
    );
    const routerNavBlock = sliceRustBlock(
      rs,
      "AppMessage::Router(router_msg) => {",
      "AppMessage::Theme(theme_msg) =>",
    );
    assert.ok(
      routerNavBlock.indexOf("self.layouts.sync_for_pathname(") <
        routerNavBlock.indexOf("self.slots.sync_for_pathname(") &&
        routerNavBlock.indexOf("self.slots.sync_for_pathname(") <
          routerNavBlock.indexOf("self.page.on_mount("),
    );
  });

  test("B-06, B-07, B-10, B-12, B-13, B-22, B-24, B-28, B-29, B-30: shortcuts, blur/focus ops, clipboard chaining, and multi-window lifecycle guards", () => {
    const zeroShortcutPage = runWithEvalContext({ engine: "iced" }, (ctx) => {
      const [clipVal, setClipVal] = useUiState("", "clip_val");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(
          jsxs(Column, {
            children: [
              jsx(Input, { id: "search", value: clipVal, onChange: setClipVal }),
              jsx(Button, {
                onClick: batch(clipboard.write("alpha"), clipboard.read(setClipVal), blur()),
                children: "CopyReadBlur",
              }),
            ],
          }),
        ),
      };
    });

    const zeroShortcutRs = formatRustCode(
      generateAppRouterRs(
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
              ir: zeroShortcutPage,
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(zeroShortcutRs);

    // B-06: Zero-shortcut app routes Alt+ArrowLeft/Right through guarded, window-scoped WindowHistoryNav.
    assert.ok(zeroShortcutRs.includes("WindowHistoryNav(iced::window::Id, bool)"));
    assert.ok(zeroShortcutRs.includes("if status != iced::event::Status::Ignored"));
    assert.ok(zeroShortcutRs.includes("repeat: false"));
    assert.match(
      zeroShortcutRs,
      /modifiers\.alt\(\)\s*&&\s*!modifiers\.control\(\)\s*&&\s*!modifiers\.shift\(\)\s*&&\s*!modifiers\.logo\(\)/,
    );
    assert.ok(!zeroShortcutRs.includes("match_shortcut"));

    // B-24: Sequential clipboard tasks in batch() chain via .chain(...) instead of racing in Task::batch.
    assert.match(zeroShortcutRs, /iced::clipboard::write\([\s\S]*?\.chain\([\s\S]*?iced::clipboard::read\(\)/);

    // B-13 & B-22: widget_blur and WindowCommand::FocusInput / BlurInput emit real focus/unfocus ops.
    assert.ok(zeroShortcutRs.includes("__draki_unfocus_all__"));
    assert.ok(zeroShortcutRs.includes("iced::widget::operation::focus("));
    assert.match(
      zeroShortcutRs,
      /WindowCommand::FocusInput \{ id \} => \{\s*if target_id\.is_some\(\) \|\| \(is_primary && !primary_closed\) \{\s*iced::widget::operation::focus\(iced::widget::Id::from\(id\)\)/,
    );
    assert.match(
      zeroShortcutRs,
      /WindowCommand::BlurInput => \{\s*if target_id\.is_some\(\) \|\| \(is_primary && !primary_closed\)/,
    );

    // B-10, B-12, B-30: secondary window route guards, WindowBlurred, primary_window_closed oldest() guard, and "main" reopen.
    assert.ok(zeroShortcutRs.includes("sec_router.add_guard(std::sync::Arc::clone(guard));"));
    assert.ok(zeroShortcutRs.includes("iced::Event::Window(iced::window::Event::Unfocused)"));
    assert.ok(zeroShortcutRs.includes("SystemEvent::WindowBlurred { window_id: label }"));
    assert.match(
      zeroShortcutRs,
      /fn __draki_for_target_window\([\s\S]*?if primary_closed && target_id\.is_none\(\) \{\s*iced::Task::none\(\)/,
    );
    assert.match(
      zeroShortcutRs,
      /AppCommand::Navigate\(loc\) => \{\s*if self\.primary_window_closed \{\s*iced::Task::none\(\)/,
    );
    assert.ok(zeroShortcutRs.includes("if opts.label == PRIMARY_WINDOW_LABEL {"));

    // B-07, B-28, B-29: allowInInput-only app with ComboBox probes focus, wraps __DrakiShortcutCapture, and guards dead keys/IME.
    const shortcutComboIr = runWithEvalContext({ engine: "iced" }, (ctx) => {
      const [choice, setChoice] = useUiState("a", "choice");
      useShortcut("Alt+P", setChoice("p"), { allowInInput: true });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(
          jsx(ComboBox, {
            options: ["a", "b"],
            value: choice,
            onSelect: setChoice,
          }),
        ),
      };
    });

    const shortcutRs = formatRustCode(
      generateAppRouterRs(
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
              ir: shortcutComboIr,
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(shortcutRs);

    assert.ok(shortcutRs.includes("struct __DrakiShortcutCapture<"));
    assert.ok(shortcutRs.includes("struct __DrakiShortcutWindowState"));
    assert.ok(!shortcutRs.includes("__DRAKI_ICED_IME_ACTIVE"));
    assert.ok(
      shortcutRs.includes(
        "static __DRAKI_ICED_IME_WINDOWS: std::sync::Mutex<std::collections::BTreeSet<iced::window::Id>>",
      ),
    );
    assert.ok(shortcutRs.includes("fn __draki_iced_key_event_for_window("));
    assert.ok(shortcutRs.includes("fn __draki_iced_update_ime_state_for_window("));
    assert.ok(
      shortcutRs.includes("__DrakiShortcutCapture::new(el, |key_ev| self.match_shortcut(key_ev, true))"),
    );
    assert.ok(shortcutRs.includes("ShortcutFocusResolved("));
    assert.ok(shortcutRs.includes("iced::Event::InputMethod(iced::advanced::input_method::Event::Preedit("));
    assert.match(
      shortcutRs,
      /iced::keyboard::Key::Unidentified => \{\s*if has_cmd_or_alt_mod && !is_windows_altgr \{/,
    );
    assert.ok(shortcutRs.includes("__DrakiComboBoxFocus::new("));
  });

  test("per-window IME tracking isolates active Preedit suppression across multiple Iced windows", () => {
    const shortcutIr = runWithEvalContext({ engine: "iced" }, (ctx) => {
      const [fired, setFired] = useUiState(0, "fired");
      useShortcut("Alt+P", setFired(1), { allowInInput: true });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: fired })),
      };
    });

    const rs = formatRustCode(
      generateAppRouterRs(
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
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(rs);

    // Verify per-window IME lifecycle rules in emitted Rust helpers:
    // 1. Preedit inserts/removes only the target `window_id`.
    const imeFn = sliceRustBlock(
      rs,
      "fn __draki_iced_update_ime_state_for_window(",
      "fn __draki_iced_parse_key_event(",
    );
    assert.ok(imeFn.includes("active.remove(&window_id);"), imeFn);
    assert.ok(imeFn.includes("active.insert(window_id);"), imeFn);
    assert.ok(
      imeFn.includes("iced::window::Event::Unfocused | iced::window::Event::Closed"),
      imeFn,
    );
    assert.ok(imeFn.includes("__draki_iced_clear_ime_for_window(window_id);"), imeFn);

    // 2. Key parsing checks only `__draki_iced_is_ime_active(window_id)`.
    const parseFn = sliceRustBlock(
      rs,
      "fn __draki_iced_parse_key_event_for_window(",
      "struct __DrakiShortcutWindowState",
    );
    assert.ok(parseFn.includes("if __draki_iced_is_ime_active(window_id) {"), parseFn);

    // 3. Per-window widget tree state updates its own `win_id` and cleans up on Drop.
    const dropBlock = sliceRustBlock(
      rs,
      "impl Drop for __DrakiShortcutWindowState",
      "struct __DrakiShortcutCapture",
    );
    assert.ok(dropBlock.includes("__draki_iced_clear_ime_for_window(self.window_id);"), dropBlock);

    const captureUpdate = sliceRustBlock(
      rs,
      "fn update(",
      "fn mouse_interaction(",
    );
    assert.match(
      captureUpdate,
      /let win_id = tree\s*\.state\s*\.downcast_ref::<__DrakiShortcutWindowState>\(\)\s*\.window_id;/,
    );
    assert.ok(
      captureUpdate.includes("__draki_set_active_event_window(Some(win_id));"),
      captureUpdate,
    );
    assert.ok(
      captureUpdate.includes("__draki_iced_update_ime_state_for_window(win_id, event);"),
      captureUpdate,
    );
    assert.ok(
      captureUpdate.includes("__draki_iced_parse_key_event_for_window(win_id, event, false)"),
      captureUpdate,
    );
  });
});
