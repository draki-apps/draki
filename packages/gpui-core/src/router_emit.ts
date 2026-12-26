import { relative } from "node:path";
import {
  StaticEvalError,
  assignDebugNodeIds,
  collectDevToolsManifest,
  comparePrefixSpecificity,
  compareRouteSpecificity,
  isCatchAllSegment,
  isFsSegmentPrefix,
  isParamSegment,
  isSegmentPrefix,
  type AppIrTree,
  type DevToolsManifest,
  type DrakiWindowConfig,
  type IrDocument,
  type IrNode,
  type IrShortcutDecl,
  type IrValue,
  type PageIrEntry,
  type ParallelSlotEntry,
  type RouteBoundaryEntry,
  type RouteSegment,
  type RustContractSpec,
} from "@draki/core";
import { buildCombinedViewFields, emitCombinedStateModule } from "./combined_emit.ts";
import { emitContractRustModule } from "./contract_emit.ts";
import {
  ViewIdCounter,
  collectReferencedFontAssets,
  createViewHoistPool,
  emitGpuiNode,
  emitImagePoolConstants,
  emitOwnedTextChildren,
  emitSvgPoolConstants,
} from "./emit.ts";
import type { ViewHoistPool } from "./emit/hoist.ts";
import {
  AutoMessageCollector,
  emitAutoStateModule,
  emitGpuiEffectRuntime,
} from "./state_emit.ts";
import {
  emitGpuiMotionCurveConstants,
  emitGpuiMotionTrackConstants,
} from "./motion_emit.ts";
import { emitGpuiUnitShortcutChecks } from "./shortcuts_emit.ts";

function toPosixPath(p: string): string {
  return p.replace(/\\/g, "/");
}

function emitRustRawString(content: string): string {
  let hashes = "#";
  while (content.includes(`"${hashes}`)) {
    hashes += "#";
  }
  return `r${hashes}"${content}"${hashes}`;
}

function irValueHasLocalAction(val: IrValue): boolean {
  if (val.kind === "local_action") return true;
  if (val.kind === "combined_action") {
    return val.actions.some((a) => a.kind === "local_action");
  }
  if (val.kind === "node") return irHasLocalActions(val.node);
  if (val.kind === "table_spec") {
    return val.columns.some(
      (col) =>
        (col.header_node ? irHasLocalActions(col.header_node) : false) ||
        (col.cell ? irHasLocalActions(col.cell) : false) ||
        (col.static_cells ? col.static_cells.some((cell) => irHasLocalActions(cell)) : false),
    );
  }
  if (val.kind === "pane_grid_spec") {
    return val.panes.some((pane) => irHasLocalActions(pane.body));
  }
  return false;
}

function irHasLocalActions(node: IrNode, shortcuts?: readonly IrShortcutDecl[]): boolean {
  if (shortcuts && shortcuts.some((s) => irValueHasLocalAction(s.action))) {
    return true;
  }
  for (const val of Object.values(node.props)) {
    if (irValueHasLocalAction(val)) return true;
  }
  for (const child of node.children) {
    if (child.kind === "node" && irHasLocalActions(child.node)) return true;
  }
  return false;
}

function emitSegmentMatchCondition(segments: RouteSegment[]): {
  cond: string;
  extracts: string[];
  paramExprs: Map<string, string>;
} {
  const paramExprs = new Map<string, string>();
  if (segments.length === 0) return { cond: "segments.is_empty()", extracts: [], paramExprs };

  const last = segments[segments.length - 1]!;
  if (isCatchAllSegment(last)) {
    const prefixLen = segments.length - 1;
    const checks: string[] = [];
    const extracts: string[] = [];
    if (last.kind === "catch_all") {
      checks.push(prefixLen === 0 ? "!segments.is_empty()" : `segments.len() > ${prefixLen}`);
    } else if (prefixLen === 1) {
      checks.push("!segments.is_empty()");
    } else if (prefixLen > 1) {
      checks.push(`segments.len() >= ${prefixLen}`);
    }
    for (let i = 0; i < prefixLen; i++) {
      const seg = segments[i]!;
      if (seg.kind === "static") {
        checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
      } else {
        checks.push(`!segments[${i}].is_empty()`);
        const expr = `segments[${i}].to_string()`;
        extracts.push(`${seg.name}: ${expr}`);
        paramExprs.set(seg.name, expr);
      }
    }
    const tailSlice = prefixLen === 0 ? "segments" : `segments[${prefixLen}..]`;
    checks.push(`${tailSlice}.iter().all(|s| !s.is_empty())`);
    const tailExpr = `${tailSlice}.join("/")`;
    extracts.push(`${last.name}: ${tailExpr}`);
    paramExprs.set(last.name, tailExpr);
    return { cond: checks.join(" && "), extracts, paramExprs };
  }

  const checks = [`segments.len() == ${segments.length}`];
  const extracts: string[] = [];
  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (seg.kind === "static") {
      checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
    } else {
      checks.push(`!segments[${i}].is_empty()`);
      const expr = `segments[${i}].to_string()`;
      extracts.push(`${seg.name}: ${expr}`);
      paramExprs.set(seg.name, expr);
    }
  }
  return { cond: checks.join(" && "), extracts, paramExprs };
}

function emitPrefixMatchCondition(segments: RouteSegment[]): {
  cond: string | null;
  paramBindings: string[];
} {
  if (segments.length === 0) return { cond: null, paramBindings: [] };
  const last = segments[segments.length - 1]!;
  const checks: string[] = [];
  const paramBindings: string[] = [];

  if (isCatchAllSegment(last)) {
    const prefixLen = segments.length - 1;
    if (last.kind === "catch_all") {
      checks.push(prefixLen === 0 ? "!segments.is_empty()" : `segments.len() > ${prefixLen}`);
    } else if (prefixLen === 1) {
      checks.push("!segments.is_empty()");
    } else if (prefixLen > 1) {
      checks.push(`segments.len() >= ${prefixLen}`);
    }
    for (let i = 0; i < prefixLen; i++) {
      const seg = segments[i]!;
      if (seg.kind === "static") {
        checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
      } else {
        checks.push(`!segments[${i}].is_empty()`);
        paramBindings.push(`let ${seg.name} = segments[${i}];`);
      }
    }
    const tailSlice = prefixLen === 0 ? "segments" : `segments[${prefixLen}..]`;
    checks.push(`${tailSlice}.iter().all(|s| !s.is_empty())`);
    paramBindings.push(
      `let __draki_${last.name}_owned = ${tailSlice}.join("/");`,
      `let ${last.name} = __draki_${last.name}_owned.as_str();`,
    );
    return { cond: checks.join(" && "), paramBindings };
  }

  checks.push(segments.length === 1 ? "!segments.is_empty()" : `segments.len() >= ${segments.length}`);
  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (seg.kind === "static") {
      checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
    } else {
      checks.push(`!segments[${i}].is_empty()`);
      paramBindings.push(`let ${seg.name} = segments[${i}];`);
    }
  }
  return { cond: checks.join(" && "), paramBindings };
}

function emitRouteToPathnameArm(
  page: Pick<PageIrEntry, "segments" | "variantName" | "params">,
): string {
  if (page.segments.length === 0) {
    return `            Route::${page.variantName} => "/".to_string(),`;
  }
  if (page.params.length === 0) {
    const literalPath = "/" + page.segments.map((s) => s.name).join("/");
    return `            Route::${page.variantName} => ${JSON.stringify(literalPath)}.to_string(),`;
  }

  const last = page.segments[page.segments.length - 1]!;
  const bindings = page.params.join(", ");

  if (isCatchAllSegment(last)) {
    const prefix = page.segments.slice(0, -1);
    const prefixParams = prefix.filter(isParamSegment).map((s) => s.name);
    if (prefix.length === 0) {
      return `            Route::${page.variantName} { ${bindings} } => { let __draki_rest = ${last.name}.trim_matches('/'); if __draki_rest.is_empty() { "/".to_string() } else { format!("/{__draki_rest}") } }`;
    }
    if (prefixParams.length === 0) {
      const prefixLiteral = "/" + prefix.map((s) => s.name).join("/");
      return `            Route::${page.variantName} { ${bindings} } => { let __draki_rest = ${last.name}.trim_matches('/'); if __draki_rest.is_empty() { ${JSON.stringify(prefixLiteral)}.to_string() } else { format!(${JSON.stringify(`${prefixLiteral}/{}`)}, __draki_rest) } }`;
    }
    const prefixFmt = "/" + prefix.map((s) => (s.kind === "static" ? s.name : "{}")).join("/");
    const prefixArgs = prefixParams.join(", ");
    return `            Route::${page.variantName} { ${bindings} } => { let __draki_rest = ${last.name}.trim_matches('/'); if __draki_rest.is_empty() { format!(${JSON.stringify(prefixFmt)}, ${prefixArgs}) } else { format!(${JSON.stringify(`${prefixFmt}/{}`)}, ${prefixArgs}, __draki_rest) } }`;
  }

  const fmt = "/" + page.segments.map((s) => (s.kind === "static" ? s.name : "{}")).join("/");
  return `            Route::${page.variantName} { ${bindings} } => format!(${JSON.stringify(fmt)}, ${bindings}),`;
}

function emitInitialUrl(segments: RouteSegment[]): string {
  const parts: string[] = [];
  for (const s of segments) {
    if (s.kind === "static") parts.push(s.name);
    else if (s.kind === "dynamic" || s.kind === "catch_all") parts.push("default");
  }
  return parts.length === 0 ? "/" : "/" + parts.join("/");
}

function findNearestBoundary(
  page: Pick<PageIrEntry, "segments" | "fsSegments">,
  boundaries: readonly RouteBoundaryEntry[],
): RouteBoundaryEntry | undefined {
  let best: RouteBoundaryEntry | undefined;
  let bestDepth = -1;
  for (const b of boundaries) {
    const matches =
      page.fsSegments && b.fsSegments
        ? isFsSegmentPrefix(b.fsSegments, page.fsSegments)
        : isSegmentPrefix(b.segments, page.segments);
    if (!matches) continue;
    const depth = b.fsSegments ? b.fsSegments.length : b.segments.length;
    if (depth > bestDepth) {
      best = b;
      bestDepth = depth;
    }
  }
  return best;
}

function formatDynamicStatePattern(
  allParams: readonly string[],
  neededParams: readonly string[],
): string {
  if (neededParams.length === 0) return "{ state, .. }";
  return neededParams.length >= allParams.length
    ? `{ state, ${neededParams.join(", ")} }`
    : `{ state, ${neededParams.join(", ")}, .. }`;
}

function formatUpdateCallArgs(
  updateParams: readonly string[],
  updateNeedsPathname: boolean,
): string {
  const args = ["msg", ...updateParams.map((p) => `${p}.as_str()`)];
  if (updateNeedsPathname) args.push("self.router.pathname()");
  return args.join(", ");
}

interface EmittedUnit {
  body: string;
  hoistPool: ViewHoistPool;
  autoMessages?: AutoMessageCollector;
  isCombined: boolean;
  stateModName: string;
  stateType?: string;
  msgModName: string;
  messageType?: string;
  hasState: boolean;
  hasMsg: boolean;
  hasOnMount: boolean;
  hasNewConstructor: boolean;
  updateParams: string[];
  updateNeedsPathname: boolean;
  shortcutCheckLines: string[];
}

interface Collector {
  outDir: string;
  devtools: boolean;
  hasAnyShortcuts: boolean;
  modDecls: string[];
  paramsStructs: string[];
  routeVariants: string[];
  routeMatchBlocks: string[];
  routeToPathArms: string[];
  appMsgVariants: string[];
  layoutStateFields: string[];
  layoutMountExprs: string[];
  layoutHasState: boolean[];
  boundaryStateFields: string[];
  boundaryMountExprs: string[];
  layoutShortcutHelpers: Array<string | undefined>;
  layoutShortcutHelperDefs: string[];
  pageStateVariants: string[];
  fromRouteArms: string[];
  pageMountArms: string[];
  pageActiveLayoutsArms: string[];
  pageActiveSlotsArms: string[];
  shortcutMatchArms: string[];
  updateArms: string[];
  viewArms: string[];
  titleArms: string[];
  defaultTitleExpr?: string;
  viewFns: string[];
  svgPool: Map<string, string>;
  imagePool: Map<string, string>;
  motionCurves: Map<string, string>;
  motionTracks: Map<string, string>;
}

function emitUnit(
  opts: {
    moduleName: string;
    rsPath?: string;
    contract?: RustContractSpec;
    ir: IrDocument;
    modeKind: "routed_page" | "routed_layout";
    appMsgVariant: string;
    routeParams?: readonly string[];
    pages: AppIrTree["pages"];
  },
  col: Collector,
): EmittedUnit {
  const { moduleName, rsPath, contract, ir, modeKind, appMsgVariant, routeParams, pages } = opts;
  const localStates = ir.local_states ?? [];

  if (rsPath && !contract) {
    throw new StaticEvalError(
      `Rust module "${rsPath}" must annotate its state struct with #[draki_model].`,
    );
  }

  const needsUiAutoModule =
    localStates.length > 0 || irHasLocalActions(ir.root, ir.shortcuts);
  const isCombined = Boolean(contract) && needsUiAutoModule;
  const isAutoState = !contract && needsUiAutoModule;
  const autoMessages = isCombined
    ? new AutoMessageCollector(localStates, "UiMessage")
    : isAutoState
      ? new AutoMessageCollector(localStates)
      : undefined;
  const contractMod = contract ? emitContractRustModule(moduleName, contract) : undefined;
  const combinedFields =
    isCombined && contractMod ? buildCombinedViewFields(moduleName, contractMod) : undefined;
  const tentativeMsgPath = combinedFields
    ? `${combinedFields.combinedModName}::Message`
    : isAutoState
      ? `${moduleName}::Message`
      : contractMod?.hasMsg
        ? `${contractMod.msgModName}::${contractMod.messageType}`
        : undefined;

  const hoistPool = createViewHoistPool(ir.root);
  const viewCtx = {
    ...(combinedFields ? combinedFields.ctxFields : {}),
    mode: {
      kind: modeKind,
      pages,
      msgPath: tentativeMsgPath,
      appMsgVariant: tentativeMsgPath ? appMsgVariant : undefined,
      ...(contract ? { stateModPath: moduleName } : {}),
    },
    svgPool: col.svgPool,
    imagePool: col.imagePool,
    motionCurves: col.motionCurves,
    motionTracks: col.motionTracks,
    hoistPool,
    autoMessages,
    idCounter: new ViewIdCounter(moduleName),
    devtools: col.devtools,
  };
  const body = emitGpuiNode(ir.root, viewCtx);
  const shortcutCheckLines = emitGpuiUnitShortcutChecks(
    ir.shortcuts,
    { ...viewCtx, hoistPool: undefined },
    "                ",
  );

  let stateModName = moduleName;
  let stateType = contract?.structName;
  let msgModName = contractMod ? contractMod.msgModName : moduleName;
  let messageType = contractMod?.hasMsg ? contractMod.messageType : undefined;
  const dataHasOnMount = Boolean(contractMod?.hasOnMount);
  const dataHasNewConstructor = Boolean(contract?.hasNewConstructor);
  let hasOnMount = dataHasOnMount;
  let updateParams: string[] = [];
  let updateNeedsPathname = false;

  if (isCombined && contract && contractMod && autoMessages && combinedFields) {
    if (rsPath) {
      col.modDecls.push(`#[path = ${JSON.stringify(toPosixPath(relative(col.outDir, rsPath)))}]\npub mod ${moduleName};`);
    }
    if (contractMod.code.length > 0) col.modDecls.push(contractMod.code);
    const autoMod = emitAutoStateModule(
      combinedFields.uiModName,
      "UiState",
      "UiMessage",
      autoMessages,
    );
    col.modDecls.push(autoMod.code);
    const combinedMod = emitCombinedStateModule({
      moduleName,
      contract,
      contractMod,
      autoMod,
      uiHasAsyncOps: autoMessages.hasAsyncOps,
      dataHasOnMount,
      dataHasNewConstructor,
      routeParams,
    });
    col.modDecls.push(combinedMod.code);
    stateModName = combinedMod.combinedModName;
    msgModName = combinedMod.combinedModName;
    stateType = "State";
    messageType = combinedMod.hasMsg ? "Message" : undefined;
    hasOnMount = combinedMod.hasOnMount;
    updateParams = autoMod.updateParams;
    updateNeedsPathname = autoMod.updateNeedsPathname;
  } else if (contract) {
    if (rsPath) {
      col.modDecls.push(`#[path = ${JSON.stringify(toPosixPath(relative(col.outDir, rsPath)))}]\npub mod ${moduleName};`);
    }
    if (contractMod && contractMod.code.length > 0) col.modDecls.push(contractMod.code);
  } else if (autoMessages) {
    const autoMod = emitAutoStateModule(moduleName, "State", "Message", autoMessages);
    col.modDecls.push(autoMod.code);
    stateType = "State";
    messageType = autoMod.hasMsg ? "Message" : undefined;
    hasOnMount = false;
    updateParams = autoMod.updateParams;
    updateNeedsPathname = autoMod.updateNeedsPathname;
  }

  return {
    body,
    hoistPool,
    autoMessages,
    isCombined,
    stateModName,
    stateType,
    msgModName,
    messageType,
    hasState: Boolean(stateType),
    hasMsg: Boolean(messageType),
    hasOnMount,
    hasNewConstructor: dataHasNewConstructor,
    updateParams,
    updateNeedsPathname,
    shortcutCheckLines,
  };
}

interface EmittedSlot {
  fieldName: string;
  enumName: string;
  enumDef: string;
  renderFnName: string;
  renderFnDef: string;
  shortcutMatcherFnName?: string;
  shortcutMatcherDef?: string;
}

function emitParallelSlot(
  slot: ParallelSlotEntry,
  tree: AppIrTree,
  col: Collector,
): EmittedSlot {
  const enumName = `${slot.pascalId}SlotState`;
  const renderFnName = `render_slot_${slot.fieldName}`;
  const variants: string[] = [];
  const keyArms: string[] = [];
  const matchBlocks: string[] = [];
  const viewArms: string[] = [];
  const mountArms: string[] = [];
  const shortcutArms: string[] = [];

  const sortedSlotPages = [...slot.pages].sort((a, b) =>
    compareRouteSpecificity(a.segments, b.segments),
  );
  for (const page of sortedSlotPages) {
    const unit = emitUnit(
      {
        moduleName: page.moduleName,
        rsPath: page.rsPath,
        contract: page.contract,
        ir: page.ir,
        modeKind: "routed_page",
        appMsgVariant: page.appMsgVariant,
        routeParams: page.params,
        pages: tree.pages,
      },
      col,
    );

    const paramsType =
      page.params.length > 0 ? `${slot.pascalId}${page.variantName}Params` : undefined;
    if (paramsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${paramsType}<'a> {`,
          ...page.params.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }
    if (unit.hasMsg) {
      col.appMsgVariants.push(`    ${page.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`);
    }

    if (!unit.hasState && page.params.length === 0) {
      variants.push(`    ${page.variantName},`);
      keyArms.push(`            Self::${page.variantName} => ${JSON.stringify(page.variantName)}.to_string(),`);
    } else if (!unit.hasState) {
      const fields = page.params.map((p) => `${p}: String`).join(", ");
      const bindings = page.params.join(", ");
      variants.push(`    ${page.variantName} { ${fields} },`);
      keyArms.push(
        `            Self::${page.variantName} { ${bindings} } => format!(${JSON.stringify(`${page.variantName}:${page.params.map(() => "{}").join("/")}`)}, ${bindings}),`,
      );
    } else if (page.params.length === 0) {
      variants.push(`    ${page.variantName}(${unit.stateModName}::${unit.stateType}),`);
      keyArms.push(`            Self::${page.variantName}(_) => ${JSON.stringify(page.variantName)}.to_string(),`);
      if (unit.hasMsg) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${page.appMsgVariant}(msg) => {`,
            `                if let ${enumName}::${page.variantName}(state) = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_gpui_effect(AppMessage::${page.appMsgVariant})`,
            "                } else {",
            "                    GpuiEffect::None",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          mountArms.push(
            `            Self::${page.variantName}(state) => state.on_mount().into_gpui_effect(AppMessage::${page.appMsgVariant}),`,
          );
        }
      }
    } else {
      const fields = page.params.map((p) => `${p}: String`).join(", ");
      const bindings = page.params.join(", ");
      variants.push(`    ${page.variantName} { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`);
      keyArms.push(
        `            Self::${page.variantName} { ${bindings}, .. } => format!(${JSON.stringify(`${page.variantName}:${page.params.map(() => "{}").join("/")}`)}, ${bindings}),`,
      );
      if (unit.hasMsg) {
        const uPat = formatDynamicStatePattern(page.params, unit.updateParams);
        const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${page.appMsgVariant}(msg) => {`,
            `                if let ${enumName}::${page.variantName} ${uPat} = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_gpui_effect(AppMessage::${page.appMsgVariant})`,
            "                } else {",
            "                    GpuiEffect::None",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          const mPat = formatDynamicStatePattern(page.params, []);
          mountArms.push(
            `            Self::${page.variantName} ${mPat} => state.on_mount().into_gpui_effect(AppMessage::${page.appMsgVariant}),`,
          );
        }
      }
    }

    const { cond, extracts, paramExprs } = emitSegmentMatchCondition(page.segments);
    let constructExpr: string;
    if (!unit.hasState && page.params.length === 0) {
      constructExpr = `Self::${page.variantName}`;
    } else if (!unit.hasState) {
      constructExpr = `Self::${page.variantName} { ${extracts.join(", ")} }`;
    } else if (page.params.length === 0) {
      constructExpr = `Self::${page.variantName}(${unit.stateModName}::${unit.stateType}::default())`;
    } else {
      const initArgs = page.params.map((p) => `${p}.clone()`).join(", ");
      const stateInit = unit.hasNewConstructor
        ? `${unit.stateModName}::${unit.stateType}::new(${initArgs})`
        : `${unit.stateModName}::${unit.stateType}::default()`;
      const bindings = page.params
        .map((p) => `let ${p} = ${paramExprs.get(p) ?? "String::new()"};`)
        .join(" ");
      constructExpr = `{ ${bindings} Self::${page.variantName} { state: ${stateInit}, ${page.params.join(", ")} } }`;
    }
    matchBlocks.push(`        if ${cond} {\n            return ${constructExpr};\n        }`);

    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (paramsType) fnParams.push(`    params: ${paramsType}<'_>,`);
    fnParams.push(
      "    router: &Router,",
      "    theme_mode: ThemeContext,",
      "    inputs: &mut draki_gpui_core::InputHost,",
      "    window: &mut gpui::Window,",
      "    cx: &mut gpui::Context<App>,",
      ...(col.devtools
        ? ["    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,"]
        : []),
    );
    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast, clippy::too_many_arguments)]",
        `fn ${page.viewFnName}(`,
        ...fnParams,
        ") -> gpui::AnyElement {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );

    const callArgs: string[] = [];
    if (unit.hasState) callArgs.push("state");
    if (paramsType) {
      callArgs.push(`${paramsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }`);
    }
    callArgs.push(
      "router",
      "theme_mode",
      "inputs",
      "window",
      "cx",
      ...(col.devtools ? ["devtools_hub"] : []),
    );

    const pat =
      !unit.hasState && page.params.length === 0
        ? `${enumName}::${page.variantName}`
        : !unit.hasState
          ? `${enumName}::${page.variantName} { ${page.params.join(", ")} }`
          : page.params.length === 0
            ? `${enumName}::${page.variantName}(state)`
            : `${enumName}::${page.variantName} { state, ${page.params.join(", ")} }`;
    viewArms.push(`        ${pat} => ${page.viewFnName}(${callArgs.join(", ")}),`);
    if (unit.shortcutCheckLines.length > 0) {
      const paramBind = paramsType
        ? [`            let params = ${paramsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} };`]
        : [];
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("    ") ? line.slice(4) : line,
      );
      shortcutArms.push(
        [`        ${pat} => {`, ...paramBind, ...bodyLines, "        }"].join("\n"),
      );
    }
  }

  let fallbackConstruct = "Self::Default";
  if (slot.fallback) {
    const fb = slot.fallback;
    const unit = emitUnit(
      {
        moduleName: fb.moduleName,
        rsPath: fb.rsPath,
        contract: fb.contract,
        ir: fb.ir,
        modeKind: "routed_page",
        appMsgVariant: fb.appMsgVariant,
        pages: tree.pages,
      },
      col,
    );
    if (unit.hasMsg) {
      col.appMsgVariants.push(`    ${fb.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`);
    }
    if (unit.hasState) {
      variants.push(`    Default(${unit.stateModName}::${unit.stateType}),`);
      keyArms.push(`            Self::Default(_) => "Default".to_string(),`);
      fallbackConstruct = `Self::Default(${unit.stateModName}::${unit.stateType}::default())`;
      if (unit.hasMsg) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${fb.appMsgVariant}(msg) => {`,
            `                if let ${enumName}::Default(state) = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_gpui_effect(AppMessage::${fb.appMsgVariant})`,
            "                } else {",
            "                    GpuiEffect::None",
            "                }",
            "            }",
          ].join("\n"),
        );
      }
    } else {
      variants.push("    Default,");
      keyArms.push(`            Self::Default => "Default".to_string(),`);
    }
    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    fnParams.push(
      "    router: &Router,",
      "    theme_mode: ThemeContext,",
      "    inputs: &mut draki_gpui_core::InputHost,",
      "    window: &mut gpui::Window,",
      "    cx: &mut gpui::Context<App>,",
      ...(col.devtools
        ? ["    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,"]
        : []),
    );
    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast, clippy::too_many_arguments)]",
        `fn ${fb.viewFnName}(`,
        ...fnParams,
        ") -> gpui::AnyElement {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );
    const pat = unit.hasState ? `${enumName}::Default(state)` : `${enumName}::Default`;
    const callArgs = [
      ...(unit.hasState ? ["state"] : []),
      "router",
      "theme_mode",
      "inputs",
      "window",
      "cx",
      ...(col.devtools ? ["devtools_hub"] : []),
    ].join(", ");
    viewArms.push(`        ${pat} => ${fb.viewFnName}(${callArgs}),`);
    if (unit.shortcutCheckLines.length > 0) {
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("    ") ? line.slice(4) : line,
      );
      shortcutArms.push([`        ${pat} => {`, ...bodyLines, "        }"].join("\n"));
    }
  } else {
    variants.push("    Default,");
    keyArms.push(`            Self::Default => "Default".to_string(),`);
    viewArms.push(`        ${enumName}::Default => gpui::div().into_any_element(),`);
  }

  const enumDef = [
    "#[derive(Debug)]",
    "#[allow(clippy::large_enum_variant)]",
    `pub enum ${enumName} {`,
    ...variants,
    "}",
    "",
    `impl ${enumName} {`,
    "    fn route_key(&self) -> String {",
    "        match self {",
    ...keyArms,
    "        }",
    "    }",
    "",
    "    #[allow(unused_variables)]",
    "    pub fn from_pathname(pathname: &str) -> Self {",
    "        let trimmed = pathname.trim_matches('/');",
    "        let segments: Vec<&str> = if trimmed.is_empty() { Vec::new() } else { trimmed.split('/').collect() };",
    ...matchBlocks,
    `        ${fallbackConstruct}`,
    "    }",
    "",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> GpuiEffect<AppMessage> {",
    ...(mountArms.length > 0
      ? ["        match self {", ...mountArms, "            _ => GpuiEffect::None,", "        }"]
      : ["        GpuiEffect::None"]),
    "    }",
    "",
    "    pub fn sync_for_pathname(&mut self, pathname: &str) -> GpuiEffect<AppMessage> {",
    "        let next = Self::from_pathname(pathname);",
    "        if self.route_key() != next.route_key() {",
    "            *self = next;",
    "            self.on_mount(pathname)",
    "        } else {",
    "            GpuiEffect::None",
    "        }",
    "    }",
    "}",
  ].join("\n");

  const renderFnDef = [
    "#[allow(unused_variables, clippy::too_many_arguments)]",
    `fn ${renderFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext, inputs: &mut draki_gpui_core::InputHost, window: &mut gpui::Window, cx: &mut gpui::Context<App>${col.devtools ? ", devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub" : ""}) -> gpui::AnyElement {`,
    "    match slot {",
    ...viewArms,
    "    }",
    "}",
  ].join("\n");

  let shortcutMatcherFnName: string | undefined;
  let shortcutMatcherDef: string | undefined;
  if (shortcutArms.length > 0) {
    shortcutMatcherFnName = `match_slot_${slot.fieldName}_shortcut`;
    shortcutMatcherDef = [
      "#[allow(unused_variables, unreachable_patterns, clippy::needless_borrows_for_generic_args)]",
      `fn ${shortcutMatcherFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext, event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
      "    match slot {",
      ...shortcutArms,
      "        _ => {}",
      "    }",
      "    None",
      "}",
    ].join("\n");
  }

  return {
    fieldName: slot.fieldName,
    enumName,
    enumDef,
    renderFnName,
    renderFnDef,
    ...(shortcutMatcherFnName ? { shortcutMatcherFnName, shortcutMatcherDef } : {}),
  };
}

interface EmittedGpuiBoundaryMeta {
  entry: RouteBoundaryEntry;
  hasState: boolean;
  paramsType?: string;
}

function emitGpuiBoundaryUnit(
  entry: RouteBoundaryEntry,
  tree: AppIrTree,
  col: Collector,
): EmittedGpuiBoundaryMeta {
  if (entry.contract?.hasNewConstructor) {
    throw new StaticEvalError(
      `Route boundary contract "${entry.rsPath}" cannot define a parameterized constructor new(...); boundary states must implement Default.`,
    );
  }
  const unit = emitUnit(
    {
      moduleName: entry.moduleName,
      rsPath: entry.rsPath,
      contract: entry.contract,
      ir: entry.ir,
      modeKind: "routed_page",
      appMsgVariant: entry.appMsgVariant,
      routeParams: entry.params,
      pages: tree.pages,
    },
    col,
  );
  if (unit.updateParams.length > 0) {
    throw new StaticEvalError(
      `Route boundary "${entry.tsxPath}" cannot bind route params (${unit.updateParams.join(", ")}) inside stateful effects; move parameterized stateful effects into page.tsx or read params directly in JSX.`,
    );
  }

  const paramsType = entry.params.length > 0 ? `${entry.appMsgVariant}Params` : undefined;
  if (paramsType) {
    col.paramsStructs.push(
      [
        "#[derive(Debug, Clone, Copy)]",
        "#[allow(dead_code)]",
        `pub struct ${paramsType}<'a> {`,
        ...entry.params.map((p) => `    pub ${p}: &'a str,`),
        "}",
      ].join("\n"),
    );
  }

  if (unit.hasState) {
    col.boundaryStateFields.push(
      `    pub ${entry.fieldName}: ${unit.stateModName}::${unit.stateType},`,
    );
  }

  if (unit.hasMsg) {
    col.appMsgVariants.push(
      `    ${entry.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
    );
    if (unit.hasState) {
      const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
      col.updateArms.push(
        `            AppMessage::${entry.appMsgVariant}(msg) => self.boundaries.${entry.fieldName}.update(${uArgs}).into_gpui_effect(AppMessage::${entry.appMsgVariant}),`,
      );
      if (unit.hasOnMount) {
        col.boundaryMountExprs.push(
          `self.${entry.fieldName}.on_mount().into_gpui_effect(AppMessage::${entry.appMsgVariant})`,
        );
      }
    } else {
      col.updateArms.push(`            AppMessage::${entry.appMsgVariant}(_) => GpuiEffect::None,`);
    }
  }

  const fnParams: string[] = [];
  if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
  if (paramsType) fnParams.push(`    params: ${paramsType}<'_>,`);
  fnParams.push(
    "    router: &Router,",
    "    theme_mode: ThemeContext,",
    "    inputs: &mut draki_gpui_core::InputHost,",
    "    window: &mut gpui::Window,",
    "    cx: &mut gpui::Context<App>,",
    ...(col.devtools
      ? ["    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,"]
      : []),
  );

  col.viewFns.push(
    [
      "#[allow(dead_code, unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast, clippy::too_many_arguments)]",
      `fn ${entry.viewFnName}(`,
      ...fnParams,
      ") -> gpui::AnyElement {",
      ...unit.hoistPool.emitLetStatements("    "),
      `    ${unit.body}`,
      "}",
    ].join("\n"),
  );

  return { entry, hasState: unit.hasState, paramsType };
}

function emitGpuiBoundaryCallExpr(
  meta: EmittedGpuiBoundaryMeta,
  col: Collector,
  paramRefMode: "owned" | "borrowed",
): string {
  const { entry, hasState, paramsType } = meta;
  const args: string[] = [];
  if (hasState) args.push(`&boundaries.${entry.fieldName}`);
  if (paramsType) {
    const fields = entry.params
      .map((p) => (paramRefMode === "owned" ? `${p}: ${p}.as_str()` : p))
      .join(", ");
    args.push(`${paramsType} { ${fields} }`);
  }
  args.push(
    "router",
    "theme_ctx",
    "inputs",
    "window",
    "cx",
    ...(col.devtools ? ["devtools_hub"] : []),
  );
  return `${entry.viewFnName}(${args.join(", ")})`;
}

function wrapGpuiInLayouts(
  innerExpr: string,
  layoutIndices: readonly number[],
  tree: AppIrTree,
  slotMeta: readonly EmittedSlot[],
  col: Collector,
  paramRefMode: "owned" | "borrowed",
): string {
  if (layoutIndices.length === 0) return innerExpr;
  const stmts: string[] = [`let __el = ${innerExpr};`];
  for (let i = layoutIndices.length - 1; i >= 0; i--) {
    const layoutIdx = layoutIndices[i]!;
    const layout = tree.layouts[layoutIdx]!;
    const slotVars: string[] = [];
    for (const slotIdx of layout.parallelSlotIndices) {
      const sm = slotMeta[slotIdx]!;
      const sv = `__slot_${slotIdx}`;
      stmts.push(
        `let ${sv} = ${sm.renderFnName}(&slots.${sm.fieldName}, router, theme_ctx, inputs, window, cx${col.devtools ? ", devtools_hub" : ""});`,
      );
      slotVars.push(sv);
    }
    const callArgs: string[] = [];
    if (col.layoutHasState[layoutIdx]) callArgs.push(`&layouts.${layout.fieldName}`);
    if (layout.params.length > 0) {
      const fields = layout.params
        .map((p) => (paramRefMode === "owned" ? `${p}: ${p}.as_str()` : p))
        .join(", ");
      callArgs.push(`${layout.appMsgVariant}Params { ${fields} }`);
    }
    callArgs.push(
      "router",
      "theme_ctx",
      "inputs",
      "window",
      "cx",
      ...(col.devtools ? ["devtools_hub"] : []),
      "__el",
      ...slotVars,
    );
    const callExpr = `${layout.viewFnName}(${callArgs.join(", ")})`;
    if (i === 0) {
      stmts.push(callExpr);
    } else {
      stmts.push(`let __el = ${callExpr};`);
    }
  }
  return `{ ${stmts.join(" ")} }`;
}

export interface GpuiEmitConfig {
  defaultTheme?: "light" | "dark" | "system";
  /** Declarative initial window settings from `draki.json`. */
  window?: DrakiWindowConfig;
  windowWidth?: number;
  windowHeight?: number;
  transparentTitlebar?: boolean;
  blurredBackground?: boolean;
  /** Emit Draki DevTools manifest, inspector node IDs, style overrides, and live bridge. */
  devtools?: boolean;
  /** Project root directory used to normalize TSX source paths in the DevTools manifest. */
  projectDir?: string;
}

function formatGpuiF32(n: number): string {
  return Number.isInteger(n) ? `${n}.0_f32` : `${n}_f32`;
}

/** Generates a complete, compiling GPUI 0.3 + `gpui-component 1.1` Rust application module (`mod.rs`). */
export function generateGpuiAppRs(
  tree: AppIrTree,
  outDir: string,
  config: GpuiEmitConfig = {},
): string {
  const defaultTheme = config.defaultTheme ?? "dark";
  const win = config.window;
  const windowTitle = win?.title;
  const windowWidth = win?.width ?? config.windowWidth ?? 1280;
  const windowHeight = win?.height ?? config.windowHeight ?? 820;
  const minSize =
    win?.minWidth !== undefined && win?.minHeight !== undefined
      ? ([win.minWidth, win.minHeight] as const)
      : undefined;
  const decorations = win?.decorations ?? true;
  const resizable = win?.resizable ?? true;
  const alwaysOnTop = win?.alwaysOnTop ?? false;
  const transparentTitlebar = win?.transparentTitlebar ?? config.transparentTitlebar ?? true;
  const blurredBackground = win?.blurredBackground ?? config.blurredBackground ?? true;
  const devtools = config.devtools ?? false;

  let devtoolsManifest: DevToolsManifest | undefined;
  if (devtools) {
    assignDebugNodeIds(tree);
    devtoolsManifest = collectDevToolsManifest(tree, {
      engine: "gpui",
      projectDir: config.projectDir,
    });
  }

  const hasAnyShortcuts =
    tree.layouts.some((l) => (l.ir.shortcuts?.length ?? 0) > 0) ||
    tree.pages.some((p) => (p.ir.shortcuts?.length ?? 0) > 0) ||
    tree.parallelSlots.some(
      (s) =>
        s.pages.some((p) => (p.ir.shortcuts?.length ?? 0) > 0) ||
        (s.fallback?.ir.shortcuts?.length ?? 0) > 0,
    );

  const col: Collector = {
    outDir,
    devtools,
    hasAnyShortcuts,
    modDecls: [],
    paramsStructs: [],
    routeVariants: [],
    routeMatchBlocks: [],
    routeToPathArms: [],
    appMsgVariants: [],
    layoutStateFields: [],
    layoutMountExprs: [],
    layoutHasState: [],
    boundaryStateFields: [],
    boundaryMountExprs: [],
    layoutShortcutHelpers: [],
    layoutShortcutHelperDefs: [],
    pageStateVariants: [],
    fromRouteArms: [],
    pageMountArms: [],
    pageActiveLayoutsArms: [],
    pageActiveSlotsArms: [],
    shortcutMatchArms: [],
    updateArms: [],
    viewArms: [],
    titleArms: [],
    viewFns: [],
    svgPool: new Map<string, string>(),
    imagePool: new Map<string, string>(),
    motionCurves: new Map<string, string>(),
    motionTracks: new Map<string, string>(),
  };

  // 1. Parallel slots
  const slotMeta = tree.parallelSlots.map((slot) => emitParallelSlot(slot, tree, col));

  // 2. Layouts
  for (const layout of tree.layouts) {
    const unit = emitUnit(
      {
        moduleName: layout.moduleName,
        rsPath: layout.rsPath,
        contract: layout.contract,
        ir: layout.ir,
        modeKind: "routed_layout",
        appMsgVariant: layout.appMsgVariant,
        pages: tree.pages,
      },
      col,
    );
    const layoutParamsType =
      layout.params.length > 0 ? `${layout.appMsgVariant}Params` : undefined;
    if (layoutParamsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${layoutParamsType}<'a> {`,
          ...layout.params.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }
    col.layoutHasState.push(unit.hasState);
    if (unit.hasState) {
      col.layoutStateFields.push(
        `    pub ${layout.fieldName}: ${unit.stateModName}::${unit.stateType},`,
      );
    }

    if (unit.shortcutCheckLines.length > 0) {
      const helperName = `match_layout_${layout.fieldName}_shortcut`;
      col.layoutShortcutHelpers.push(helperName);
      const stateBind = unit.hasState
        ? [`        let state = &self.layouts.${layout.fieldName};`]
        : [];
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("        ") ? line.slice(8) : line,
      );
      col.layoutShortcutHelperDefs.push(
        [
          "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
          `    fn ${helperName}(&self, event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          ...stateBind,
          ...bodyLines,
          "        None",
          "    }",
        ].join("\n"),
      );
    } else {
      col.layoutShortcutHelpers.push(undefined);
    }

    const isTrueRootLayout = layout.fsSegments
      ? layout.fsSegments.length === 0
      : layout.segments.length === 0;
    if (isTrueRootLayout && layout.ir.window_title && layout.ir.window_title.length > 0) {
      const titleRaw = emitOwnedTextChildren(layout.ir.window_title, "Text", {
        ...(unit.isCombined ? { dataReceiver: "state.data", uiReceiver: "state.ui" } : {}),
        mode: { kind: "routed_layout", pages: tree.pages },
        autoMessages: unit.autoMessages,
      }).replace(/\bstate\./g, `self.layouts.${layout.fieldName}.`);
      col.defaultTitleExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${layout.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
      if (unit.hasState) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          `            AppMessage::${layout.appMsgVariant}(msg) => self.layouts.${layout.fieldName}.update(${uArgs}).into_gpui_effect(AppMessage::${layout.appMsgVariant}),`,
        );
        if (unit.hasOnMount) {
          col.layoutMountExprs.push(
            `self.${layout.fieldName}.on_mount().into_gpui_effect(AppMessage::${layout.appMsgVariant})`,
          );
        }
      } else {
        col.updateArms.push(`            AppMessage::${layout.appMsgVariant}(_) => GpuiEffect::None,`);
      }
    }

    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (layoutParamsType) fnParams.push(`    params: ${layoutParamsType}<'_>,`);
    fnParams.push(
      "    router: &Router,",
      "    theme_mode: ThemeContext,",
      "    inputs: &mut draki_gpui_core::InputHost,",
      "    window: &mut gpui::Window,",
      "    cx: &mut gpui::Context<App>,",
      ...(col.devtools
        ? ["    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,"]
        : []),
      "    children: gpui::AnyElement,",
      ...layout.slotNames.map((slotName) => `    ${slotName}: gpui::AnyElement,`),
    );

    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast, clippy::too_many_arguments)]",
        `fn ${layout.viewFnName}(`,
        ...fnParams,
        ") -> gpui::AnyElement {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );
  }

  const notFoundEntries = tree.notFoundEntries ?? [];
  const loadingEntries = tree.loadingEntries ?? [];
  const errorEntries = tree.errorEntries ?? [];

  const notFoundMetas = notFoundEntries.map((entry) => emitGpuiBoundaryUnit(entry, tree, col));
  const loadingByEntry = new Map<RouteBoundaryEntry, EmittedGpuiBoundaryMeta>();
  for (const entry of loadingEntries) {
    loadingByEntry.set(entry, emitGpuiBoundaryUnit(entry, tree, col));
  }
  const errorByEntry = new Map<RouteBoundaryEntry, EmittedGpuiBoundaryMeta>();
  for (const entry of errorEntries) {
    errorByEntry.set(entry, emitGpuiBoundaryUnit(entry, tree, col));
  }

  const sortedNotFounds = [...notFoundMetas].sort((a, b) => {
    const specDiff = comparePrefixSpecificity(a.entry.segments, b.entry.segments);
    if (specDiff !== 0) return specDiff;
    const aFsLen = a.entry.fsSegments ? a.entry.fsSegments.length : a.entry.segments.length;
    const bFsLen = b.entry.fsSegments ? b.entry.fsSegments.length : b.entry.segments.length;
    return aFsLen - bFsLen;
  });

  const scopedNotFounds = sortedNotFounds.filter((m) => m.entry.segments.length > 0);
  const rootNotFound = sortedNotFounds.find((m) => m.entry.segments.length === 0);

  const notFoundRenderBody: string[] = [];
  if (scopedNotFounds.length > 0) {
    notFoundRenderBody.push(
      "    let trimmed = router.pathname().trim_matches('/');",
      "    let segments: Vec<&str> = if trimmed.is_empty() { Vec::new() } else { trimmed.split('/').collect() };",
    );
    for (const meta of scopedNotFounds) {
      const { cond, paramBindings } = emitPrefixMatchCondition(meta.entry.segments);
      const innerExpr = emitGpuiBoundaryCallExpr(meta, col, "borrowed");
      const wrapped = wrapGpuiInLayouts(
        innerExpr,
        meta.entry.layoutIndices,
        tree,
        slotMeta,
        col,
        "borrowed",
      );
      if (cond) {
        notFoundRenderBody.push(`    if ${cond} {`);
        for (const b of paramBindings) {
          notFoundRenderBody.push(`        ${b}`);
        }
        notFoundRenderBody.push(`        return ${wrapped};`);
        notFoundRenderBody.push("    }");
      } else {
        for (const b of paramBindings) {
          notFoundRenderBody.push(`    ${b}`);
        }
        notFoundRenderBody.push(`    return ${wrapped};`);
      }
    }
  }

  if (rootNotFound) {
    const innerExpr = emitGpuiBoundaryCallExpr(rootNotFound, col, "borrowed");
    const wrapped = wrapGpuiInLayouts(
      innerExpr,
      rootNotFound.entry.layoutIndices,
      tree,
      slotMeta,
      col,
      "borrowed",
    );
    notFoundRenderBody.push(`    ${wrapped}`);
  } else {
    const builtIn404 = [
      "gpui::div()",
      "        .flex()",
      "        .flex_col()",
      "        .size_full()",
      "        .p(gpui::px(24.0_f32))",
      "        .gap(gpui::px(8.0_f32))",
      '        .child(gpui::div().text_size(gpui::px(24.0_f32)).child("404 — Page Not Found"))',
      '        .child(gpui::div().text_size(gpui::px(14.0_f32)).child(format!("No route matches \\"{}\\"", router.pathname())))',
      "        .into_any_element()",
    ].join("\n");
    const rootLayoutIdx = tree.layouts.findIndex((l) =>
      l.fsSegments ? l.fsSegments.length === 0 : l.segments.length === 0,
    );
    if (rootLayoutIdx >= 0) {
      notFoundRenderBody.push(`    let __not_found: gpui::AnyElement = ${builtIn404};`);
      const wrapped = wrapGpuiInLayouts("__not_found", [rootLayoutIdx], tree, slotMeta, col, "borrowed");
      notFoundRenderBody.push(`    ${wrapped}`);
    } else {
      notFoundRenderBody.push(`    ${builtIn404}`);
    }
  }

  // 3. Pages
  const pagesForMatching = [...tree.pages].sort((a, b) =>
    compareRouteSpecificity(a.segments, b.segments),
  );
  for (const page of pagesForMatching) {
    const { cond, extracts } = emitSegmentMatchCondition(page.segments);
    const ctor =
      page.params.length === 0
        ? `Route::${page.variantName}`
        : `Route::${page.variantName} { ${extracts.join(", ")} }`;
    col.routeMatchBlocks.push(`        if ${cond} {\n            return Some(${ctor});\n        }`);
  }

  for (let pageIdx = 0; pageIdx < tree.pages.length; pageIdx++) {
    const page = tree.pages[pageIdx]!;
    const unit = emitUnit(
      {
        moduleName: page.moduleName,
        rsPath: page.rsPath,
        contract: page.contract,
        ir: page.ir,
        modeKind: "routed_page",
        appMsgVariant: page.appMsgVariant,
        routeParams: page.params,
        pages: tree.pages,
      },
      col,
    );

    const pageParamsType = page.params.length > 0 ? `${page.variantName}Params` : undefined;
    if (pageParamsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${pageParamsType}<'a> {`,
          ...page.params.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }

    col.routeToPathArms.push(emitRouteToPathnameArm(page));

    if (page.params.length === 0) {
      col.routeVariants.push(`    ${page.variantName},`);
      if (unit.hasState) {
        col.pageStateVariants.push(
          `    ${page.variantName}(${unit.stateModName}::${unit.stateType}),`,
        );
        col.fromRouteArms.push(
          `            Route::${page.variantName} => Self::${page.variantName}(${unit.stateModName}::${unit.stateType}::default()),`,
        );
        if (unit.hasMsg) {
          const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
          const bodyLines =
            tree.pages.length === 1
              ? [
                  `                let PageState::${page.variantName}(state) = &mut self.page;`,
                  `                state.update(${uArgs}).into_gpui_effect(AppMessage::${page.appMsgVariant})`,
                ]
              : [
                  `                if let PageState::${page.variantName}(state) = &mut self.page {`,
                  `                    state.update(${uArgs}).into_gpui_effect(AppMessage::${page.appMsgVariant})`,
                  "                } else {",
                  "                    GpuiEffect::None",
                  "                }",
                ];
          col.updateArms.push(
            [`            AppMessage::${page.appMsgVariant}(msg) => {`, ...bodyLines, "            }"].join(
              "\n",
            ),
          );
          if (unit.hasOnMount) {
            col.pageMountArms.push(
              `            Self::${page.variantName}(state) => state.on_mount().into_gpui_effect(AppMessage::${page.appMsgVariant}),`,
            );
          }
        }
      } else {
        col.pageStateVariants.push(`    ${page.variantName},`);
        col.fromRouteArms.push(`            Route::${page.variantName} => Self::${page.variantName},`);
      }
    } else {
      const fields = page.params.map((p) => `${p}: String`).join(", ");
      const bindings = page.params.join(", ");
      const clones = page.params.map((p) => `${p}.clone()`).join(", ");
      const paramAssigns = page.params.map((p) => `${p}: ${p}.clone()`).join(", ");

      col.routeVariants.push(`    ${page.variantName} { ${fields} },`);
      if (unit.hasState) {
        const stateInit = unit.hasNewConstructor
          ? `${unit.stateModName}::${unit.stateType}::new(${clones})`
          : `${unit.stateModName}::${unit.stateType}::default()`;
        col.pageStateVariants.push(
          `    ${page.variantName} { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`,
        );
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${bindings} } => Self::${page.variantName} { state: ${stateInit}, ${paramAssigns} },`,
        );
        if (unit.hasMsg) {
          const uPat = formatDynamicStatePattern(page.params, unit.updateParams);
          const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
          const bodyLines =
            tree.pages.length === 1
              ? [
                  `                let PageState::${page.variantName} ${uPat} = &mut self.page;`,
                  `                state.update(${uArgs}).into_gpui_effect(AppMessage::${page.appMsgVariant})`,
                ]
              : [
                  `                if let PageState::${page.variantName} ${uPat} = &mut self.page {`,
                  `                    state.update(${uArgs}).into_gpui_effect(AppMessage::${page.appMsgVariant})`,
                  "                } else {",
                  "                    GpuiEffect::None",
                  "                }",
                ];
          col.updateArms.push(
            [`            AppMessage::${page.appMsgVariant}(msg) => {`, ...bodyLines, "            }"].join(
              "\n",
            ),
          );
          if (unit.hasOnMount) {
            const mPat = formatDynamicStatePattern(page.params, []);
            col.pageMountArms.push(
              `            Self::${page.variantName} ${mPat} => state.on_mount().into_gpui_effect(AppMessage::${page.appMsgVariant}),`,
            );
          }
        }
      } else {
        col.pageStateVariants.push(`    ${page.variantName} { ${fields} },`);
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${bindings} } => Self::${page.variantName} { ${paramAssigns} },`,
        );
      }
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${page.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
    }

    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (pageParamsType) fnParams.push(`    params: ${pageParamsType}<'_>,`);
    fnParams.push(
      "    router: &Router,",
      "    theme_mode: ThemeContext,",
      "    inputs: &mut draki_gpui_core::InputHost,",
      "    window: &mut gpui::Window,",
      "    cx: &mut gpui::Context<App>,",
      ...(col.devtools
        ? ["    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,"]
        : []),
    );

    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast, clippy::too_many_arguments)]",
        `fn ${page.viewFnName}(`,
        ...fnParams,
        ") -> gpui::AnyElement {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );

    const pageCallArgs: string[] = [];
    if (unit.hasState) pageCallArgs.push("state");
    if (pageParamsType) {
      pageCallArgs.push(
        `${pageParamsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }`,
      );
    }
    pageCallArgs.push(
      "router",
      "theme_ctx",
      "inputs",
      "window",
      "cx",
      ...(col.devtools ? ["devtools_hub"] : []),
    );
    let innerExpr = `${page.viewFnName}(${pageCallArgs.join(", ")})`;

    const nearestError = findNearestBoundary(page, errorEntries);
    const nearestLoading = findNearestBoundary(page, loadingEntries);
    const errorMeta = nearestError ? errorByEntry.get(nearestError) : undefined;
    const loadingMeta = nearestLoading ? loadingByEntry.get(nearestLoading) : undefined;

    if (errorMeta && loadingMeta) {
      const errCall = emitGpuiBoundaryCallExpr(errorMeta, col, "owned");
      const loadCall = emitGpuiBoundaryCallExpr(loadingMeta, col, "owned");
      innerExpr = `if router.error().is_some() { ${errCall} } else if router.is_loading() { ${loadCall} } else { ${innerExpr} }`;
    } else if (errorMeta) {
      const errCall = emitGpuiBoundaryCallExpr(errorMeta, col, "owned");
      innerExpr = `if router.error().is_some() { ${errCall} } else { ${innerExpr} }`;
    } else if (loadingMeta) {
      const loadCall = emitGpuiBoundaryCallExpr(loadingMeta, col, "owned");
      innerExpr = `if router.is_loading() { ${loadCall} } else { ${innerExpr} }`;
    }

    const wrapExpr = wrapGpuiInLayouts(
      innerExpr,
      page.layoutIndices,
      tree,
      slotMeta,
      col,
      "owned",
    );

    const pat =
      !unit.hasState && page.params.length === 0
        ? `PageState::${page.variantName}`
        : !unit.hasState
          ? `PageState::${page.variantName} { ${page.params.join(", ")} }`
          : page.params.length === 0
            ? `PageState::${page.variantName}(state)`
            : `PageState::${page.variantName} { state, ${page.params.join(", ")} }`;
    const wildPat =
      !unit.hasState && page.params.length === 0
        ? `PageState::${page.variantName}`
        : !unit.hasState
          ? `PageState::${page.variantName} { .. }`
          : page.params.length === 0
            ? `PageState::${page.variantName}(_)`
            : `PageState::${page.variantName} { .. }`;
    col.viewArms.push(`            ${pat} => ${wrapExpr},`);

    if (col.hasAnyShortcuts) {
      const armBody: string[] = [];
      if (pageParamsType && unit.shortcutCheckLines.length > 0) {
        armBody.push(
          `                let params = ${pageParamsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} };`,
        );
      }
      armBody.push(...unit.shortcutCheckLines);
      for (let i = page.layoutIndices.length - 1; i >= 0; i--) {
        const layoutIdx = page.layoutIndices[i]!;
        const layout = tree.layouts[layoutIdx]!;
        for (const slotIdx of layout.parallelSlotIndices) {
          const sm = slotMeta[slotIdx]!;
          if (sm.shortcutMatcherFnName) {
            armBody.push(
              `                if let Some(msg) = ${sm.shortcutMatcherFnName}(&self.slots.${sm.fieldName}, router, theme_mode, event, input_focused) { return Some(msg); }`,
            );
          }
        }
        const layoutHelper = col.layoutShortcutHelpers[layoutIdx];
        if (layoutHelper) {
          armBody.push(
            `                if let Some(msg) = self.${layoutHelper}(event, input_focused) { return Some(msg); }`,
          );
        }
      }
      if (armBody.length > 0) {
        const matchPat = unit.shortcutCheckLines.length > 0 ? pat : wildPat;
        col.shortcutMatchArms.push(
          [`            ${matchPat} => {`, ...armBody, "            }"].join("\n"),
        );
      }
    }

    if (devtoolsManifest) {
      const routeEntry = devtoolsManifest.routes[pageIdx];
      const layoutExpr =
        routeEntry && routeEntry.layoutIds.length > 0
          ? `vec![${routeEntry.layoutIds.map((id) => `${JSON.stringify(id)}.to_string()`).join(", ")}]`
          : "Vec::new()";
      col.pageActiveLayoutsArms.push(`            ${wildPat} => ${layoutExpr},`);

      const slotExprItems: string[] = [];
      for (const layoutIdx of page.layoutIndices) {
        const layout = tree.layouts[layoutIdx];
        if (!layout) continue;
        for (const slotIdx of layout.parallelSlotIndices) {
          const slot = tree.parallelSlots[slotIdx];
          const sm = slotMeta[slotIdx];
          if (slot && sm) {
            slotExprItems.push(
              `format!("{}={}", ${JSON.stringify(slot.name)}, self.state.slots.${sm.fieldName}.route_key())`,
            );
          }
        }
      }
      const slotExpr =
        slotExprItems.length > 0 ? `vec![${slotExprItems.join(", ")}]` : "Vec::new()";
      col.pageActiveSlotsArms.push(`            ${wildPat} => ${slotExpr},`);
    }

    if (page.ir.window_title && page.ir.window_title.length > 0) {
      const titleRaw = emitOwnedTextChildren(page.ir.window_title, "Text", {
        ...(unit.isCombined ? { dataReceiver: "state.data", uiReceiver: "state.ui" } : {}),
        mode: { kind: "routed_page", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      const titleStrExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
      const paramBind = pageParamsType
        ? `let params = ${pageParamsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }; `
        : "";
      col.titleArms.push(`            ${pat} => { ${paramBind}${titleStrExpr} }`);
    }
  }

  const initialPage = tree.pages[0]!;
  const initialUrl = emitInitialUrl(initialPage.segments);
  const initialFallbackRoute =
    initialPage.params.length === 0
      ? `Route::${initialPage.variantName}`
      : `Route::${initialPage.variantName} { ${initialPage.params.map((p) => `${p}: String::new()`).join(", ")} }`;

  const svgConsts = emitSvgPoolConstants(col.svgPool);
  const imageConsts = emitImagePoolConstants(col.imagePool);
  const motionConsts = emitGpuiMotionCurveConstants(col.motionCurves);
  const motionTrackConsts = emitGpuiMotionTrackConstants(col.motionTracks);
  const allIrRoots = [
    ...tree.layouts.map((l) => l.ir.root),
    ...tree.pages.map((p) => p.ir.root),
    ...tree.parallelSlots.flatMap((s) => [
      ...s.pages.map((p) => p.ir.root),
      ...(s.fallback ? [s.fallback.ir.root] : []),
    ]),
    ...notFoundEntries.map((b) => b.ir.root),
    ...loadingEntries.map((b) => b.ir.root),
    ...errorEntries.map((b) => b.ir.root),
  ];
  const hasBoundaryState = col.boundaryStateFields.length > 0;
  const fontIncludeLines = collectReferencedFontAssets(allIrRoots).map(
    (asset) =>
      `            std::borrow::Cow::Borrowed(include_bytes!(${JSON.stringify(`fonts/${asset.fileName}`)}).as_slice()),`,
  );

  const initThemePref =
    defaultTheme === "light"
      ? "ThemePreference::Light"
      : defaultTheme === "system"
        ? "ThemePreference::System"
        : "ThemePreference::Dark";
  const initThemeMode = defaultTheme === "light" ? "ThemeMode::Light" : "ThemeMode::Dark";

  const hasExhaustiveTitleArms = col.titleArms.length === tree.pages.length;
  const fallbackTitleExpr =
    windowTitle !== undefined
      ? `${JSON.stringify(windowTitle)}.to_string()`
      : '"Draki App".to_string()';
  const defaultTitleExpr = col.defaultTitleExpr ?? fallbackTitleExpr;
  const rootLayoutIdx = tree.layouts.findIndex((l) =>
    l.fsSegments ? l.fsSegments.length === 0 : l.segments.length === 0,
  );
  const rootLayoutShortcutHelper =
    rootLayoutIdx >= 0 ? col.layoutShortcutHelpers[rootLayoutIdx] : undefined;
  const rootNotFoundEntry = notFoundEntries.find((b) =>
    b.fsSegments ? b.fsSegments.length === 0 : b.segments.length === 0,
  );
  const notFoundTitleExpr =
    rootNotFoundEntry?.ir.window_title && rootNotFoundEntry.ir.window_title.length > 0
      ? (() => {
          const raw = emitOwnedTextChildren(rootNotFoundEntry.ir.window_title, "Text", {
            mode: { kind: "routed_page", pages: tree.pages },
          });
          return raw.startsWith("format!(") ? raw : `(${raw}).to_string()`;
        })()
      : defaultTitleExpr;

  const slotStateFields = slotMeta.map((s) => `    pub ${s.fieldName}: ${s.enumName},`);
  const slotInitFields = slotMeta.map(
    (s) => `            ${s.fieldName}: ${s.enumName}::from_pathname(pathname),`,
  );
  const slotMountExprs = slotMeta.map((s) => `self.${s.fieldName}.on_mount(pathname)`);
  const slotSyncExprs = slotMeta.map((s) => `self.${s.fieldName}.sync_for_pathname(pathname)`);
  const manifestConsts = devtoolsManifest
    ? [
        `const DRAKI_DEVTOOLS_MANIFEST_JSON: &str = ${emitRustRawString(JSON.stringify(devtoolsManifest))};`,
        "",
      ]
    : [];

  return [
    "// @generated by @draki/gpui-core (GPUI 0.3 + gpui-component 1.1) — DO NOT EDIT.",
    "",
    "#[allow(unused_imports)]",
    "use gpui::prelude::*;",
    "#[allow(unused_imports)]",
    "use gpui_component::{Disableable as _, Selectable as _, button::ButtonVariants as _};",
    "",
    "#[allow(unused_imports)]",
    "pub use draki_gpui_core::{",
    "    AnimClock, AppCommand, AppHandle, AppLifecycle, BootContext, DEFAULT_MAX_REDIRECT_HOPS,",
    "    DrakiPlugin, DrakiRoute, DummySystemEventListener, EngineKind, GuardDecision,",
    "    HostWindowConfig, Location, NavigationResult, PRIMARY_WINDOW_LABEL, PluginError, PluginEvent,",
    "    RouteEvent, RouteGuard, Router, RouterMessage, SystemEvent, SystemEventListener,",
    "    TargetPlatform, ThemeContext, ThemeMessage, ThemeMode, ThemePreference, WindowCommand,",
    "    WindowHandleRef, WindowOpenOptions,",
    "};",
    "",
    ...manifestConsts,
    ...svgConsts,
    ...(svgConsts.length > 0 ? [""] : []),
    ...imageConsts,
    ...(imageConsts.length > 0 ? [""] : []),
    ...motionConsts,
    ...(motionConsts.length > 0 ? [""] : []),
    ...motionTrackConsts,
    ...(motionTrackConsts.length > 0 ? [""] : []),
    ...emitGpuiEffectRuntime(),
    "",
    ...col.modDecls,
    "",
    ...col.paramsStructs,
    "",
    "#[derive(Debug, Clone, PartialEq, Eq)]",
    "pub enum Route {",
    ...col.routeVariants,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl Route {",
    "    pub fn match_pathname(pathname: &str) -> Option<Self> {",
    "        let trimmed = pathname.trim_matches('/');",
    "        let segments: Vec<&str> = if trimmed.is_empty() { Vec::new() } else { trimmed.split('/').collect() };",
    ...col.routeMatchBlocks,
    "        None",
    "    }",
    "",
    "    pub fn to_pathname(&self) -> String {",
    "        match self {",
    ...col.routeToPathArms,
    "        }",
    "    }",
    "}",
    "",
    "impl DrakiRoute for Route {",
    "    fn match_pathname(pathname: &str) -> Option<Self> {",
    "        Self::match_pathname(pathname)",
    "    }",
    "    fn to_pathname(&self) -> String {",
    "        Self::to_pathname(self)",
    "    }",
    "}",
    "",
    "#[derive(Debug, Clone)]",
    "#[allow(dead_code, clippy::large_enum_variant)]",
    "pub enum AppMessage {",
    "    Router(RouterMessage),",
    "    Theme(ThemeMessage),",
    "    HostCommand(AppCommand),",
    "    Noop,",
    ...col.appMsgVariants,
    "}",
    "",
    "#[derive(Debug, Default)]",
    "pub struct LayoutStates {",
    ...col.layoutStateFields,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl LayoutStates {",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> GpuiEffect<AppMessage> {",
    ...(col.layoutMountExprs.length > 0
      ? [`        GpuiEffect::Batch(vec![${col.layoutMountExprs.join(", ")}])`]
      : ["        GpuiEffect::None"]),
    "    }",
    "}",
    ...(hasBoundaryState
      ? [
          "",
          "#[derive(Debug, Default)]",
          "pub struct BoundaryStates {",
          ...col.boundaryStateFields,
          "}",
          "",
          "#[allow(dead_code)]",
          "impl BoundaryStates {",
          "    #[allow(unused_variables, clippy::unit_arg)]",
          "    pub fn on_mount(&mut self, pathname: &str) -> GpuiEffect<AppMessage> {",
          ...(col.boundaryMountExprs.length > 0
            ? [`        GpuiEffect::Batch(vec![${col.boundaryMountExprs.join(", ")}])`]
            : ["        GpuiEffect::None"]),
          "    }",
          "}",
        ]
      : []),
    "",
    ...slotMeta.map((s) => s.enumDef),
    "",
    "#[derive(Debug)]",
    "pub struct ParallelSlotStates {",
    ...slotStateFields,
    "}",
    "",
    "#[allow(unused_variables, dead_code)]",
    "impl ParallelSlotStates {",
    "    #[allow(unused_variables)]",
    "    pub fn from_pathname(pathname: &str) -> Self {",
    "        Self {",
    ...slotInitFields,
    "        }",
    "    }",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> GpuiEffect<AppMessage> {",
    ...(slotMountExprs.length > 0
      ? [`        GpuiEffect::Batch(vec![${slotMountExprs.join(", ")}])`]
      : ["        GpuiEffect::None"]),
    "    }",
    "    pub fn sync_for_pathname(&mut self, pathname: &str) -> GpuiEffect<AppMessage> {",
    ...(slotSyncExprs.length > 0
      ? [`        GpuiEffect::Batch(vec![${slotSyncExprs.join(", ")}])`]
      : ["        GpuiEffect::None"]),
    "    }",
    "}",
    "",
    "#[derive(Debug)]",
    "#[allow(clippy::large_enum_variant)]",
    "pub enum PageState {",
    ...col.pageStateVariants,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl PageState {",
    "    pub fn from_route(route: &Route) -> Self {",
    "        match route {",
    ...col.fromRouteArms,
    "        }",
    "    }",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> GpuiEffect<AppMessage> {",
    ...(col.pageMountArms.length > 0
      ? ["        match self {", ...col.pageMountArms, "            _ => GpuiEffect::None,", "        }"]
      : ["        GpuiEffect::None"]),
    "    }",
    "}",
    "",
    "/// Headless-testable application state (router, theme, layouts, slots, active page).",
    "#[derive(Debug)]",
    "pub struct AppState {",
    "    pub router: Router,",
    "    pub theme_pref: ThemePreference,",
    "    pub theme_mode: ThemeMode,",
    "    pub layouts: LayoutStates,",
    ...(hasBoundaryState ? ["    pub boundaries: BoundaryStates,"] : []),
    "    pub slots: ParallelSlotStates,",
    "    pub page: PageState,",
    "}",
    "",
    "impl Default for AppState {",
    "    fn default() -> Self {",
    "        Self::new().0",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "impl AppState {",
    "    pub fn new() -> (Self, GpuiEffect<AppMessage>) {",
    `        Self::new_with_url(${JSON.stringify(initialUrl)})`,
    "    }",
    "",
    "    pub fn new_with_url(initial_url: &str) -> (Self, GpuiEffect<AppMessage>) {",
    "        let router = Router::new(Location::parse(initial_url));",
    `        let initial_route = router.current_route::<Route>().unwrap_or(${initialFallbackRoute});`,
    "        let pathname = router.pathname().to_string();",
    "        let mut layouts = LayoutStates::default();",
    ...(hasBoundaryState ? ["        let mut boundaries = BoundaryStates::default();"] : []),
    "        let mut slots = ParallelSlotStates::from_pathname(&pathname);",
    "        let mut page = PageState::from_route(&initial_route);",
    "        let effect = GpuiEffect::Batch(vec![",
    "            layouts.on_mount(&pathname),",
    ...(hasBoundaryState ? ["            boundaries.on_mount(&pathname),"] : []),
    "            slots.on_mount(&pathname),",
    "            page.on_mount(&pathname),",
    "        ]);",
    "        let state = Self {",
    "            router,",
    `            theme_pref: ${initThemePref},`,
    `            theme_mode: ${initThemeMode},`,
    "            layouts,",
    ...(hasBoundaryState ? ["            boundaries,"] : []),
    "            slots,",
    "            page,",
    "        };",
    "        (state, effect)",
    "    }",
    "",
    "    pub fn theme_context(&self) -> ThemeContext {",
    "        ThemeContext {",
    "            mode: self.theme_mode,",
    "            preference: self.theme_pref,",
    "        }",
    "    }",
    ...(hasAnyShortcuts
      ? [
          "",
          ...col.layoutShortcutHelperDefs,
          "",
          "    #[allow(unused_variables, unreachable_patterns, clippy::needless_borrows_for_generic_args)]",
          "    pub fn match_shortcut(",
          "        &self,",
          "        event: draki_runtime::shortcut::ShortcutKeyEvent,",
          "        input_focused: bool,",
          "    ) -> Option<AppMessage> {",
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          "        if router.current_route::<Route>().is_some() {",
          "            match &self.page {",
          ...col.shortcutMatchArms,
          "                _ => {}",
          "            }",
          ...(rootLayoutShortcutHelper
            ? [
                "        } else if let Some(msg) = self." +
                  rootLayoutShortcutHelper +
                  "(event, input_focused) {",
                "            return Some(msg);",
                "        }",
              ]
            : ["        }"]),
          "        if !input_focused && !event.captured && !event.repeat {",
          "            if event.shortcut == draki_runtime::shortcut::Shortcut::new(",
          "                draki_runtime::shortcut::ShortcutModifiers::ALT,",
          "                draki_runtime::shortcut::KeyCode::ArrowLeft,",
          "            ) {",
          "                return Some(AppMessage::Router(RouterMessage::Back));",
          "            }",
          "            if event.shortcut == draki_runtime::shortcut::Shortcut::new(",
          "                draki_runtime::shortcut::ShortcutModifiers::ALT,",
          "                draki_runtime::shortcut::KeyCode::ArrowRight,",
          "            ) {",
          "                return Some(AppMessage::Router(RouterMessage::Forward));",
          "            }",
          "        }",
          "        None",
          "    }",
        ]
      : []),
    "",
    "    #[allow(unused_variables)]",
    "    pub fn title(&self) -> String {",
    "        let router = &self.router;",
    "        let theme_mode = self.theme_context();",
    ...(col.titleArms.length > 0
      ? [
          "        if router.current_route::<Route>().is_none() {",
          `            return ${notFoundTitleExpr};`,
          "        }",
          "        match &self.page {",
          ...col.titleArms,
          ...(hasExhaustiveTitleArms ? [] : [`            _ => ${defaultTitleExpr},`]),
          "        }",
        ]
      : [`        ${defaultTitleExpr}`]),
    "    }",
    "",
    "    fn sync_route(&mut self) -> GpuiEffect<AppMessage> {",
    "        let pathname = self.router.pathname().to_string();",
    "        let slot_fx = self.slots.sync_for_pathname(&pathname);",
    "        let page_fx = if let Some(route) = self.router.current_route::<Route>() {",
    "            self.page = PageState::from_route(&route);",
    "            self.page.on_mount(&pathname)",
    "        } else {",
    "            GpuiEffect::None",
    "        };",
    "        GpuiEffect::Batch(vec![slot_fx, page_fx])",
    "    }",
    "",
    "    /// Applies a message to pure state and returns any deferred GPUI effect.",
    "    #[allow(clippy::unit_arg)]",
    "    pub fn apply(&mut self, msg: AppMessage) -> GpuiEffect<AppMessage> {",
    "        match msg {",
    "            AppMessage::Router(router_msg) => {",
    "                let prev_pathname = self.router.pathname().to_string();",
    "                let changed = match router_msg {",
    "                    RouterMessage::Push(loc) => self.router.navigate_checked(loc).did_navigate(),",
    "                    RouterMessage::Replace(loc) => self.router.replace_checked(loc).did_navigate(),",
    "                    RouterMessage::Back => self.router.back_checked().did_navigate(),",
    "                    RouterMessage::Forward => self.router.forward_checked().did_navigate(),",
    "                    RouterMessage::Jump(index) => self.router.jump_to_checked(index).did_navigate(),",
    "                    RouterMessage::SetLoading(loading) => {",
    "                        self.router.set_loading(loading);",
    "                        false",
    "                    }",
    "                    RouterMessage::SetError(err) => {",
    "                        self.router.set_error(err);",
    "                        false",
    "                    }",
    "                    RouterMessage::ClearError => {",
    "                        self.router.clear_error();",
    "                        false",
    "                    }",
    "                };",
    "                if changed && self.router.pathname() != prev_pathname { self.sync_route() } else { GpuiEffect::None }",
    "            }",
    "            AppMessage::Theme(theme_msg) => {",
    "                match theme_msg {",
    "                    ThemeMessage::Toggle => {",
    "                        self.theme_mode.toggle();",
    "                        self.theme_pref = if self.theme_mode.is_dark() { ThemePreference::Dark } else { ThemePreference::Light };",
    "                    }",
    "                    ThemeMessage::SetLight => {",
    "                        self.theme_pref = ThemePreference::Light;",
    "                        self.theme_mode = ThemeMode::Light;",
    "                    }",
    "                    ThemeMessage::SetDark => {",
    "                        self.theme_pref = ThemePreference::Dark;",
    "                        self.theme_mode = ThemeMode::Dark;",
    "                    }",
    "                    ThemeMessage::SetSystem => {",
    "                        self.theme_pref = ThemePreference::System;",
    "                    }",
    "                }",
    "                GpuiEffect::None",
    "            }",
            "            AppMessage::HostCommand(cmd) => match cmd {",
            "                AppCommand::Navigate(loc) => self.apply(AppMessage::Router(RouterMessage::Push(loc))),",
            "                AppCommand::Replace(loc) => self.apply(AppMessage::Router(RouterMessage::Replace(loc))),",
            "                AppCommand::Back => self.apply(AppMessage::Router(RouterMessage::Back)),",
            "                AppCommand::Forward => self.apply(AppMessage::Router(RouterMessage::Forward)),",
            "                AppCommand::Theme(theme_msg) => self.apply(AppMessage::Theme(theme_msg)),",
            "                AppCommand::Plugin(event) => GpuiEffect::PluginEffect { event, on_result: None },",
            "                AppCommand::Window(_) | AppCommand::Exit => GpuiEffect::None,",
            "            },",
            "            AppMessage::Noop => GpuiEffect::None,",
    ...col.updateArms,
    "        }",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "type __DrakiGpuiLifecycleOp = Box<dyn FnOnce(&mut AppLifecycle) + Send>;",
    "",
    "#[allow(dead_code)]",
    "type __DrakiPluginResultCb = Box<dyn FnOnce(Option<String>) -> AppMessage>;",
    "",
    "#[allow(dead_code)]",
    "fn __draki_json_string(raw: &str) -> String {",
    "    let mut out = String::with_capacity(raw.len() + 2);",
    "    out.push('\"');",
    "    for ch in raw.chars() {",
    "        match ch {",
    '            \'"\' => out.push_str("\\\\\\""),',
    '            \'\\\\\' => out.push_str("\\\\\\\\"),',
    '            \'\\n\' => out.push_str("\\\\n"),',
    '            \'\\r\' => out.push_str("\\\\r"),',
    '            \'\\t\' => out.push_str("\\\\t"),',
    "            c if (c as u32) < 0x20 => {",
    "                use std::fmt::Write as _;",
    '                let _ = write!(&mut out, "\\\\u{:04x}", c as u32);',
    "            }",
    "            c => out.push(c),",
    "        }",
    "    }",
    "    out.push('\"');",
    "    out",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_is_plugin_result_kind(kind: &str) -> bool {",
    '    matches!(kind, "result" | "picked" | "saved" | "captured") || kind.ends_with("_result")',
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_is_plugin_error_kind(kind: &str) -> bool {",
    '    matches!(kind, "error" | "failed") || kind.ends_with("_error")',
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_parse_plugin_result_payload(payload: &str) -> Option<String> {",
    '    if payload.is_empty() || payload == "null" {',
    "        return None;",
    "    }",
    "    if payload.len() >= 2 && payload.starts_with('\"') && payload.ends_with('\"') {",
    "        let mut out = String::with_capacity(payload.len() - 2);",
    "        let mut chars = payload[1..payload.len() - 1].chars();",
    "        while let Some(ch) = chars.next() {",
    "            if ch == '\\\\' {",
    "                match chars.next() {",
    "                    Some('\"') => out.push('\"'),",
    "                    Some('\\\\') => out.push('\\\\'),",
    "                    Some('/') => out.push('/'),",
    "                    Some('n') => out.push('\\n'),",
    "                    Some('r') => out.push('\\r'),",
    "                    Some('t') => out.push('\\t'),",
    "                    Some(other) => {",
    "                        out.push('\\\\');",
    "                        out.push(other);",
    "                    }",
    "                    None => out.push('\\\\'),",
    "                }",
    "            } else {",
    "                out.push(ch);",
    "            }",
    "        }",
    "        return Some(out);",
    "    }",
    "    Some(payload.to_string())",
    "}",
    "",
    "#[allow(dead_code)]",
    "struct __DrakiGpuiPendingLifecycle {",
    "    app_name: String,",
    "    app_id: String,",
    "    registered_plugins: Vec<&'static str>,",
    "    ops: Vec<__DrakiGpuiLifecycleOp>,",
    "    materialized: Option<std::sync::Arc<std::sync::Mutex<AppLifecycle>>>,",
    "}",
    "",
    "#[allow(dead_code)]",
    "impl __DrakiGpuiPendingLifecycle {",
    "    fn new() -> Self {",
    "        Self {",
    '            app_name: "Draki App".to_string(),',
    '            app_id: "dev.draki.app".to_string(),',
    "            registered_plugins: Vec::new(),",
    "            ops: Vec::new(),",
    "            materialized: None,",
    "        }",
    "    }",
    "",
    "    fn materialize(&mut self) -> std::sync::Arc<std::sync::Mutex<AppLifecycle>> {",
    "        if let Some(existing) = &self.materialized {",
    "            return std::sync::Arc::clone(existing);",
    "        }",
    "        let mut lifecycle = AppLifecycle::new(",
    "            self.app_name.clone(),",
    "            self.app_id.clone(),",
    "            EngineKind::Gpui,",
    "        );",
    "        for op in self.ops.drain(..) {",
    "            op(&mut lifecycle);",
    "        }",
    "        let shared = std::sync::Arc::new(std::sync::Mutex::new(lifecycle));",
    "        self.materialized = Some(std::sync::Arc::clone(&shared));",
    "        shared",
    "    }",
    "}",
    "",
    "/// Fluent GPUI host builder configuring lifecycle hooks, plugins, and window settings.",
    "pub struct AppBuilder {",
    "    lifecycle: std::sync::Mutex<__DrakiGpuiPendingLifecycle>,",
    "    window: HostWindowConfig,",
    "}",
    "",
    "#[allow(clippy::needless_update)]",
    "impl Default for AppBuilder {",
    "    fn default() -> Self {",
    "        Self {",
    "            lifecycle: std::sync::Mutex::new(__DrakiGpuiPendingLifecycle::new()),",
    "            window: HostWindowConfig {",
    ...(windowTitle !== undefined
      ? [`                title: Some(${JSON.stringify(windowTitle)}.to_string()),`]
      : []),
    `                width: ${formatGpuiF32(windowWidth)},`,
    `                height: ${formatGpuiF32(windowHeight)},`,
    ...(minSize
      ? [`                min_size: Some((${formatGpuiF32(minSize[0])}, ${formatGpuiF32(minSize[1])})),`]
      : []),
    `                decorations: ${decorations},`,
    `                resizable: ${resizable},`,
    `                always_on_top: ${alwaysOnTop},`,
    `                transparent_titlebar: ${transparentTitlebar},`,
    `                blurred_background: ${blurredBackground},`,
    "                ..HostWindowConfig::default()",
    "            },",
    "        }",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "impl AppBuilder {",
    "    pub fn app_name(self, name: impl Into<String>) -> Self {",
    "        {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            assert!(",
    "                pending.materialized.is_none(),",
    '                "AppBuilder::app_name() must be called before handle()"',
    "            );",
    "            pending.app_name = name.into();",
    "        }",
    "        self",
    "    }",
    "",
    "    pub fn app_id(self, id: impl Into<String>) -> Self {",
    "        {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            assert!(",
    "                pending.materialized.is_none(),",
    '                "AppBuilder::app_id() must be called before handle()"',
    "            );",
    "            pending.app_id = id.into();",
    "        }",
    "        self",
    "    }",
    "",
    "    pub fn window_size(mut self, width: f32, height: f32) -> Self {",
    "        self.window.width = width;",
    "        self.window.height = height;",
    "        self",
    "    }",
    "",
    "    pub fn min_size(mut self, width: f32, height: f32) -> Self {",
    "        self.window.min_size = Some((width, height));",
    "        self",
    "    }",
    "",
    "    pub fn title(mut self, title: impl Into<String>) -> Self {",
    "        self.window.title = Some(title.into());",
    "        self",
    "    }",
    "",
    "    pub fn decorations(mut self, enabled: bool) -> Self {",
    "        self.window.decorations = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn resizable(mut self, enabled: bool) -> Self {",
    "        self.window.resizable = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn always_on_top(mut self, enabled: bool) -> Self {",
    "        self.window.always_on_top = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn transparent_titlebar(mut self, enabled: bool) -> Self {",
    "        self.window.transparent_titlebar = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn blurred_background(mut self, enabled: bool) -> Self {",
    "        self.window.blurred_background = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn window_config(&self) -> &HostWindowConfig {",
    "        &self.window",
    "    }",
    "",
    "    pub fn plugin<P: DrakiPlugin>(self, plugin: P) -> Result<Self, PluginError> {",
    "        let mut plugin = Some(plugin);",
    "        let materialized = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            if let Some(shared) = &pending.materialized {",
    "                Some(std::sync::Arc::clone(shared))",
    "            } else {",
    '                let p = plugin.take().expect("plugin option populated");',
    "                let name = p.name();",
    "                if pending.registered_plugins.contains(&name) {",
    "                    return Err(PluginError::DuplicatePlugin { name });",
    "                }",
    "                let target = TargetPlatform::current();",
    "                if !p.supported_targets().contains(&target) {",
    "                    return Err(PluginError::UnsupportedPlatform { plugin: name, target });",
    "                }",
    "                pending.registered_plugins.push(name);",
    "                pending.ops.push(Box::new(move |lc| {",
    "                    let _ = lc.register_plugin(p);",
    "                }));",
    "                None",
    "            }",
    "        };",
    "        if let Some(shared) = materialized {",
    '            let p = plugin.take().expect("plugin option populated");',
    '            shared.lock().expect("gpui app lifecycle mutex poisoned").register_plugin(p)?;',
    "        }",
    "        Ok(self)",
    "    }",
    "",
    "    pub fn plugin_if_supported<P: DrakiPlugin>(self, plugin: P) -> Result<Self, PluginError> {",
    "        if !plugin.supported_targets().contains(&TargetPlatform::current()) {",
    "            return Ok(self);",
    "        }",
    "        self.plugin(plugin)",
    "    }",
    "",
    "    pub fn on_boot<F>(self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext) -> Result<(), PluginError> + Send + 'static,",
    "    {",
    "        let mut hook = Some(hook);",
    "        let materialized = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            if let Some(shared) = &pending.materialized {",
    "                Some(std::sync::Arc::clone(shared))",
    "            } else {",
    '                let h = hook.take().expect("hook option populated");',
    "                pending.ops.push(Box::new(move |lc| {",
    "                    lc.on_boot(h);",
    "                }));",
    "                None",
    "            }",
    "        };",
    "        if let Some(shared) = materialized {",
    '            let h = hook.take().expect("hook option populated");',
    '            shared.lock().expect("gpui app lifecycle mutex poisoned").on_boot(h);',
    "        }",
    "        self",
    "    }",
    "",
    "    pub fn on_window_ready<F>(self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext, &WindowHandleRef<'_>) -> Result<(), PluginError> + Send + 'static,",
    "    {",
    "        let mut hook = Some(hook);",
    "        let materialized = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            if let Some(shared) = &pending.materialized {",
    "                Some(std::sync::Arc::clone(shared))",
    "            } else {",
    '                let h = hook.take().expect("hook option populated");',
    "                pending.ops.push(Box::new(move |lc| {",
    "                    lc.on_window_ready(h);",
    "                }));",
    "                None",
    "            }",
    "        };",
    "        if let Some(shared) = materialized {",
    '            let h = hook.take().expect("hook option populated");',
    '            shared.lock().expect("gpui app lifecycle mutex poisoned").on_window_ready(h);',
    "        }",
    "        self",
    "    }",
    "",
    "    pub fn on_event<F>(self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext, &SystemEvent) + Send + 'static,",
    "    {",
    "        let mut hook = Some(hook);",
    "        let materialized = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            if let Some(shared) = &pending.materialized {",
    "                Some(std::sync::Arc::clone(shared))",
    "            } else {",
    '                let h = hook.take().expect("hook option populated");',
    "                pending.ops.push(Box::new(move |lc| {",
    "                    lc.on_event(h);",
    "                }));",
    "                None",
    "            }",
    "        };",
    "        if let Some(shared) = materialized {",
    '            let h = hook.take().expect("hook option populated");',
    '            shared.lock().expect("gpui app lifecycle mutex poisoned").on_event(h);',
    "        }",
    "        self",
    "    }",
    "",
    "    pub fn on_shutdown<F>(self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext) + Send + 'static,",
    "    {",
    "        let mut hook = Some(hook);",
    "        let materialized = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            if let Some(shared) = &pending.materialized {",
    "                Some(std::sync::Arc::clone(shared))",
    "            } else {",
    '                let h = hook.take().expect("hook option populated");',
    "                pending.ops.push(Box::new(move |lc| {",
    "                    lc.on_shutdown(h);",
    "                }));",
    "                None",
    "            }",
    "        };",
    "        if let Some(shared) = materialized {",
    '            let h = hook.take().expect("hook option populated");',
    '            shared.lock().expect("gpui app lifecycle mutex poisoned").on_shutdown(h);',
    "        }",
    "        self",
    "    }",
    "",
    "    pub fn add_listener(self, listener: std::sync::Arc<dyn SystemEventListener>) -> Self {",
    "        let mut listener = Some(listener);",
    "        let materialized = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            if let Some(shared) = &pending.materialized {",
    "                Some(std::sync::Arc::clone(shared))",
    "            } else {",
    '                let l = listener.take().expect("listener option populated");',
    "                pending.ops.push(Box::new(move |lc| {",
    "                    lc.add_listener(l);",
    "                }));",
    "                None",
    "            }",
    "        };",
    "        if let Some(shared) = materialized {",
    '            let l = listener.take().expect("listener option populated");',
    '            shared.lock().expect("gpui app lifecycle mutex poisoned").add_listener(l);',
    "        }",
    "        self",
    "    }",
    "",
    "    pub fn handle(&self) -> AppHandle {",
    "        let shared = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            pending.materialize()",
    "        };",
    '        let guard = shared.lock().expect("gpui app lifecycle mutex poisoned");',
    "        guard.handle()",
    "    }",
    "",
    "    pub fn build_window_config(&self) -> draki_gpui_core::WindowConfig {",
    "        let initial_state = AppState::default();",
    "        let app_id = {",
    '            let pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            pending.app_id.clone()",
    "        };",
    "        draki_gpui_core::WindowConfig::from_host_config(&self.window, initial_state.title())",
    "            .app_id(app_id)",
    `            .default_theme(${initThemeMode})`,
    ...(fontIncludeLines.length > 0
      ? ["            .embedded_fonts(vec![", ...fontIncludeLines, "            ])"]
      : []),
    "    }",
    "",
    "    pub fn run(self) {",
    "        let config = self.build_window_config();",
    "        let primary_title_override = self.window.title.clone();",
    "        let shared = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            pending.materialize()",
    "        };",
    "        let view_lifecycle = std::sync::Arc::clone(&shared);",
    "        draki_gpui_core::run_multi_window_app(",
    "            config,",
    "            shared,",
    "            move |open_ctx, window, cx| {",
    "                let title_override = if open_ctx.label == PRIMARY_WINDOW_LABEL {",
    "                    open_ctx.title_override.or_else(|| primary_title_override.clone())",
    "                } else {",
    "                    open_ctx.title_override",
    "                };",
    "                App::new_for_window(",
    "                    window,",
    "                    cx,",
    "                    std::sync::Arc::clone(&view_lifecycle),",
    "                    open_ctx.label,",
    "                    open_ctx.initial_route.as_deref(),",
    "                    title_override,",
    "                )",
    "            },",
    "            App::handle_host_command,",
    "        );",
    "    }",
    "}",
    "",
    "/// GPUI 0.3 root view entity hosting [`AppState`] and persistent `gpui-component` inputs.",
    "pub struct App {",
    "    pub state: AppState,",
    "    inputs: draki_gpui_core::InputHost,",
    "    window_label: String,",
    "    last_title: String,",
    "    title_override: Option<String>,",
    "    lifecycle: Option<std::sync::Arc<std::sync::Mutex<AppLifecycle>>>,",
    "    pending_plugin_results: Vec<(String, __DrakiPluginResultCb)>,",
    ...(hasAnyShortcuts ? ["    _shortcut_sub: gpui::Subscription,"] : []),
    ...(devtools
      ? [
          "    devtools: Option<draki_gpui_core::devtools::GpuiDevTools>,",
          "    devtools_hub: std::sync::Arc<draki_gpui_core::draki_devtools::DevToolsHub>,",
        ]
      : []),
    "}",
    "",
    "#[allow(dead_code)]",
    "impl App {",
    "    pub fn builder() -> AppBuilder {",
    "        AppBuilder::default()",
    "    }",
    "",
    "    pub fn new(window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> Self {",
    "        Self::new_inner(window, cx, None, PRIMARY_WINDOW_LABEL.to_string(), None, None)",
    "    }",
    "",
    "    fn new_for_window(",
    "        window: &mut gpui::Window,",
    "        cx: &mut gpui::Context<Self>,",
    "        lifecycle: std::sync::Arc<std::sync::Mutex<AppLifecycle>>,",
    "        window_label: String,",
    "        initial_route: Option<&str>,",
    "        title_override: Option<String>,",
    "    ) -> Self {",
    "        Self::new_inner(window, cx, Some(lifecycle), window_label, initial_route, title_override)",
    "    }",
    "",
    "    fn new_inner(",
    "        window: &mut gpui::Window,",
    "        cx: &mut gpui::Context<Self>,",
    "        lifecycle: Option<std::sync::Arc<std::sync::Mutex<AppLifecycle>>>,",
    "        window_label: String,",
    "        initial_route: Option<&str>,",
    "        title_override: Option<String>,",
    "    ) -> Self {",
    "        let (mut state, effect) = match initial_route {",
    "            Some(url) => AppState::new_with_url(url),",
    "            None => AppState::new(),",
    "        };",
    "        if matches!(state.theme_pref, ThemePreference::System) {",
    "            state.theme_mode = draki_gpui_core::sync_system_theme(Some(window), cx);",
    "        } else {",
    "            draki_gpui_core::apply_theme(state.theme_mode, Some(window), cx);",
    "        }",
    "        let last_title = title_override.clone().unwrap_or_else(|| state.title());",
    "        window.set_window_title(&last_title);",
    ...(devtools
      ? [
          "        let devtools = (window_label == PRIMARY_WINDOW_LABEL).then(|| {",
          "            draki_gpui_core::devtools::GpuiDevTools::new(&last_title, DRAKI_DEVTOOLS_MANIFEST_JSON)",
          "        });",
          "        let devtools_hub = devtools",
          "            .as_ref()",
          "            .map(|d| std::sync::Arc::clone(d.hub()))",
          "            .unwrap_or_else(|| {",
          "                draki_gpui_core::draki_devtools::DevToolsHub::new(\"gpui\", &last_title, DRAKI_DEVTOOLS_MANIFEST_JSON)",
          "            });",
        ]
      : []),
    ...(hasAnyShortcuts
      ? [
          "        let __shortcut_window_id = window.window_handle().window_id();",
          "        let __shortcut_app = cx.weak_entity();",
          "        let _shortcut_sub = cx.intercept_keystrokes(move |ev, window, cx| {",
          "            if window.window_handle().window_id() != __shortcut_window_id {",
          "                return;",
          "            }",
          "            let Some(key_event) = draki_gpui_core::shortcut::keystroke_to_shortcut_event(&ev.keystroke, false) else {",
          "                return;",
          "            };",
          "            let Some(entity) = __shortcut_app.upgrade() else {",
          "                return;",
          "            };",
          "            let matched = {",
          "                let app = entity.read(cx);",
          "                let input_focused = app.inputs.has_focused_input(window, cx);",
          "                app.state.match_shortcut(key_event, input_focused)",
          "            };",
          "            if let Some(msg) = matched {",
          "                cx.stop_propagation();",
          "                window.prevent_default();",
          "                entity.update(cx, |app, cx| {",
          "                    app.dispatch(msg, window, cx);",
          "                });",
          "            }",
          "        });",
        ]
      : []),
    "        let mut app = Self {",
    "            state,",
    "            inputs: draki_gpui_core::InputHost::new(),",
    "            window_label,",
    "            last_title,",
    "            title_override,",
    "            lifecycle,",
    "            pending_plugin_results: Vec::new(),",
    ...(hasAnyShortcuts ? ["            _shortcut_sub,"] : []),
    ...(devtools ? ["            devtools,", "            devtools_hub,"] : []),
    "        };",
    ...(devtools ? ["        app.sync_devtools();"] : []),
    "        app.run_effect(effect, Some(window), cx);",
    ...(devtools
      ? [
          "        app.sync_devtools();",
          "        if app.devtools.is_some() {",
          "            app.start_devtools_poller(window, cx);",
          "        }",
        ]
      : []),
    "        app",
    "    }",
    "",
    "    pub fn window_label(&self) -> &str {",
    "        &self.window_label",
    "    }",
    "",
    ...(devtools
      ? [
          "    fn sync_devtools(&self) {",
          "        let Some(devtools) = &self.devtools else {",
          "            return;",
          "        };",
          "        let matched = self.state.router.current_route::<Route>().map(|r| format!(\"{r:?}\"));",
          "        let (active_layouts, active_slots): (Vec<String>, Vec<String>) = if matched.is_some() {",
          "            (",
          "                match &self.state.page {",
          ...col.pageActiveLayoutsArms,
          "                },",
          "                match &self.state.page {",
          ...col.pageActiveSlotsArms,
          "                },",
          "            )",
          "        } else {",
          "            (Vec::new(), Vec::new())",
          "        };",
          "        devtools.hub().update_router(&self.state.router, matched, active_layouts, active_slots);",
          "        devtools.hub().update_theme(self.state.theme_mode, self.state.theme_pref);",
          "        devtools.hub().update_state(",
          "            format!(\"{:#?}\", self.state.page),",
          "            format!(\"{:#?}\", self.state.layouts),",
          "            format!(\"{:#?}\", self.state.slots),",
          "        );",
          "    }",
          "",
          "    fn start_devtools_poller(&self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) {",
          "        cx.spawn_in(window, async move |this, cx| {",
          "            let mut had_active_overlay = false;",
          "            let mut poll_duration = std::time::Duration::from_millis(50);",
          "            loop {",
          "                cx.background_executor().timer(poll_duration).await;",
          "                let Some(entity) = this.upgrade() else {",
          "                    break;",
          "                };",
          "                let updated = entity.update_in(cx, |app, window, cx| {",
          "                    let Some(devtools) = &app.devtools else {",
          "                        return;",
          "                    };",
          "                    let cmds = devtools.hub().drain_commands();",
          "                    let mut needs_refresh = false;",
          "                    for cmd in cmds {",
          "                        match draki_gpui_core::devtools::map_command(cmd) {",
          "                            draki_gpui_core::devtools::GpuiDevToolsAction::Router(rm) => {",
          "                                app.dispatch(AppMessage::Router(rm), window, cx);",
          "                            }",
          "                            draki_gpui_core::devtools::GpuiDevToolsAction::Theme(tm) => {",
          "                                app.dispatch(AppMessage::Theme(tm), window, cx);",
          "                            }",
          "                            draki_gpui_core::devtools::GpuiDevToolsAction::Input(input_ev) => {",
          "                                draki_gpui_core::recorder::inject_input(window, input_ev);",
          "                            }",
          "                            draki_gpui_core::devtools::GpuiDevToolsAction::Refresh => {",
          "                                needs_refresh = true;",
          "                            }",
          "                        }",
          "                    }",
          "                    if let Some(devtools) = &app.devtools {",
          "                        devtools.sync_recorder(&app.last_title);",
          "                        let _ = devtools.capture_gpu_frame_if_due(window);",
          "                        let active_session = devtools.hub().is_overlay_enabled()",
          "                            || devtools.hub().is_recording();",
          "                        poll_duration = if active_session {",
          "                            std::time::Duration::from_millis(25)",
          "                        } else {",
          "                            std::time::Duration::from_millis(50)",
          "                        };",
          "                        let has_active_overlay = if active_session {",
          "                            let overlay = devtools.hub().live_pointer_overlay();",
          "                            !overlay.trail.is_empty()",
          "                                || !overlay.ripples.is_empty()",
          "                                || !overlay.recent_keys.is_empty()",
          "                        } else {",
          "                            false",
          "                        };",
          "                        if has_active_overlay || had_active_overlay {",
          "                            needs_refresh = true;",
          "                        }",
          "                        had_active_overlay = has_active_overlay;",
          "                    }",
          "                    if needs_refresh {",
          "                        window.refresh();",
          "                        cx.notify();",
          "                    }",
          "                });",
          "                if updated.is_err() {",
          "                    break;",
          "                }",
          "            }",
          "        })",
          "        .detach();",
          "    }",
          "",
        ]
      : []),
    "    pub fn title(&self) -> String {",
    "        self.title_override.clone().unwrap_or_else(|| self.state.title())",
    "    }",
    "",
    "    fn notify_lifecycle_event(&self, event: &SystemEvent) {",
    "        if let Some(lifecycle) = &self.lifecycle {",
    "            let mut guard = lifecycle",
    "                .lock()",
    '                .expect("gpui app lifecycle mutex poisoned");',
    "            guard.dispatch_event(event);",
    "        }",
    "    }",
    "",
    "    pub fn handle_host_command(&mut self, cmd: AppCommand, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) {",
    "        match cmd {",
    "            AppCommand::Window(WindowCommand::SetTitle(title)) => {",
    "                self.title_override = Some(title.clone());",
    "                self.last_title = title.clone();",
    "                window.set_window_title(&title);",
    "                cx.notify();",
    "            }",
    "            AppCommand::Plugin(reply) => {",
    "                let result_msg = if __draki_is_plugin_result_kind(&reply.kind) {",
    "                    self.pending_plugin_results",
    "                        .iter()",
    "                        .position(|(plugin, _)| plugin == &reply.plugin)",
    "                        .map(|idx| {",
    "                            let (_, cb) = self.pending_plugin_results.remove(idx);",
    "                            cb(__draki_parse_plugin_result_payload(&reply.payload))",
    "                        })",
    "                } else if __draki_is_plugin_error_kind(&reply.kind) {",
    "                    if let Some(idx) = self",
    "                        .pending_plugin_results",
    "                        .iter()",
    "                        .position(|(plugin, _)| plugin == &reply.plugin)",
    "                    {",
    "                        let _ = self.pending_plugin_results.remove(idx);",
    "                    }",
    "                    None",
    "                } else {",
    "                    None",
    "                };",
    "                if let Some(next_msg) = result_msg {",
    "                    self.dispatch(next_msg, window, cx);",
    "                }",
    "            }",
    "            other => self.dispatch(AppMessage::HostCommand(other), window, cx),",
    "        }",
    "    }",
    "",
    "    pub fn dispatch(&mut self, msg: AppMessage, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) {",
    ...(devtools
      ? [
          "        let __dt_start = std::time::Instant::now();",
          "        let __dt_kind = match &msg {",
          "            AppMessage::Router(_) | AppMessage::HostCommand(AppCommand::Navigate(_) | AppCommand::Replace(_) | AppCommand::Back | AppCommand::Forward) => \"router\",",
          "            AppMessage::Theme(_) | AppMessage::HostCommand(AppCommand::Theme(_)) => \"theme\",",
          "            _ => \"action\",",
          "        };",
          "        let __dt_label = format!(\"{msg:?}\");",
          "        let __dt_route_before = self.state.router.current().to_url();",
        ]
      : []),
    "        let prev_path = self.state.router.pathname().to_string();",
    "        let prev_theme = self.state.theme_mode;",
    "        let is_theme_msg = matches!(msg, AppMessage::Theme(_) | AppMessage::HostCommand(AppCommand::Theme(_)));",
    "        let effect = self.state.apply(msg);",
    "        if is_theme_msg {",
    "            if matches!(self.state.theme_pref, ThemePreference::System) {",
    "                self.state.theme_mode = draki_gpui_core::sync_system_theme(Some(window), cx);",
    "            } else {",
    "                draki_gpui_core::apply_theme(self.state.theme_mode, Some(window), cx);",
    "            }",
    "        }",
    "        let next_path = self.state.router.pathname().to_string();",
    "        if next_path != prev_path {",
    "            self.notify_lifecycle_event(&SystemEvent::RouteChanged { pathname: next_path });",
    "        }",
    "        if self.state.theme_mode != prev_theme {",
    "            self.notify_lifecycle_event(&SystemEvent::ThemeChanged(self.state.theme_mode));",
    "        }",
    ...(devtools
      ? [
          "        let __dt_route_after = self.state.router.current().to_url();",
          "        let __dt_elapsed_us = u64::try_from(__dt_start.elapsed().as_micros()).unwrap_or(u64::MAX);",
          "        if let Some(devtools) = &self.devtools {",
          "            devtools.hub().record_action(__dt_kind, __dt_label, __dt_elapsed_us, __dt_route_before, __dt_route_after);",
          "        }",
          "        self.sync_devtools();",
        ]
      : []),
    "        self.run_effect(effect, Some(window), cx);",
    "        cx.notify();",
    "    }",
    "",
    "    fn dispatch_async(&mut self, msg: AppMessage, cx: &mut gpui::Context<Self>) {",
    ...(devtools
      ? [
          "        let __dt_start = std::time::Instant::now();",
          "        let __dt_kind = match &msg {",
          "            AppMessage::Router(_) | AppMessage::HostCommand(AppCommand::Navigate(_) | AppCommand::Replace(_) | AppCommand::Back | AppCommand::Forward) => \"router\",",
          "            AppMessage::Theme(_) | AppMessage::HostCommand(AppCommand::Theme(_)) => \"theme\",",
          "            _ => \"action\",",
          "        };",
          "        let __dt_label = format!(\"{msg:?}\");",
          "        let __dt_route_before = self.state.router.current().to_url();",
        ]
      : []),
    "        let prev_path = self.state.router.pathname().to_string();",
    "        let prev_theme = self.state.theme_mode;",
    "        let is_theme_msg = matches!(msg, AppMessage::Theme(_) | AppMessage::HostCommand(AppCommand::Theme(_)));",
    "        let effect = self.state.apply(msg);",
    "        if is_theme_msg {",
    "            if matches!(self.state.theme_pref, ThemePreference::System) {",
    "                self.state.theme_mode = draki_gpui_core::sync_system_theme(None, cx);",
    "            } else {",
    "                draki_gpui_core::apply_theme(self.state.theme_mode, None, cx);",
    "            }",
    "        }",
    "        let next_path = self.state.router.pathname().to_string();",
    "        if next_path != prev_path {",
    "            self.notify_lifecycle_event(&SystemEvent::RouteChanged { pathname: next_path });",
    "        }",
    "        if self.state.theme_mode != prev_theme {",
    "            self.notify_lifecycle_event(&SystemEvent::ThemeChanged(self.state.theme_mode));",
    "        }",
    ...(devtools
      ? [
          "        let __dt_route_after = self.state.router.current().to_url();",
          "        let __dt_elapsed_us = u64::try_from(__dt_start.elapsed().as_micros()).unwrap_or(u64::MAX);",
          "        if let Some(devtools) = &self.devtools {",
          "            devtools.hub().record_action(__dt_kind, __dt_label, __dt_elapsed_us, __dt_route_before, __dt_route_after);",
          "        }",
          "        self.sync_devtools();",
        ]
      : []),
    "        self.run_effect(effect, None, cx);",
    "        cx.notify();",
    "    }",
    "",
    "    fn run_effect(&mut self, effect: GpuiEffect<AppMessage>, window: Option<&mut gpui::Window>, cx: &mut gpui::Context<Self>) {",
    "        match effect {",
    "            GpuiEffect::None => {}",
    "            GpuiEffect::ClipboardWrite(text) => {",
    "                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));",
    "            }",
    "            GpuiEffect::ClipboardRead(cb) => {",
    "                let text = cx.read_from_clipboard().and_then(|item| item.text());",
    "                let next_msg = cb(text);",
    "                if let Some(w) = window {",
    "                    self.dispatch(next_msg, w, cx);",
    "                } else {",
    "                    self.dispatch_async(next_msg, cx);",
    "                }",
    "            }",
    "            GpuiEffect::PluginEffect { event, on_result } => {",
    "                if let Some(cb) = on_result {",
    "                    self.pending_plugin_results.push((event.plugin.clone(), cb));",
    "                }",
    "                self.notify_lifecycle_event(&SystemEvent::Plugin(event));",
    "            }",
    "            GpuiEffect::Spawn(fut) => {",
    "                cx.spawn(async move |this, cx| {",
    "                    let next_msg = fut.await;",
    "                    let _ = this.update(cx, |app, cx| app.dispatch_async(next_msg, cx));",
    "                })",
    "                .detach();",
    "            }",
    "            GpuiEffect::Batch(items) => {",
    "                let mut win = window;",
    "                for item in items {",
    "                    self.run_effect(item, win.as_deref_mut(), cx);",
    "                }",
    "            }",
    "        }",
    "    }",
    "",
    "    pub fn run() {",
    "        let config = Self::builder().build_window_config();",
    "        draki_gpui_core::run_app(config, App::new);",
    "    }",
    "}",
    "",
    "impl gpui::Render for App {",
    "    fn render(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {",
    "        self.inputs.begin_frame();",
    "        let next_title = self.title();",
    "        if next_title != self.last_title {",
    "            window.set_window_title(&next_title);",
    "            self.last_title = next_title;",
    "        }",
    "        let theme_ctx = self.state.theme_context();",
    "        let router = &self.state.router;",
    "        let layouts = &self.state.layouts;",
    ...(hasBoundaryState ? ["        let boundaries = &self.state.boundaries;"] : []),
    "        let slots = &self.state.slots;",
    "        let inputs = &mut self.inputs;",
    ...(devtools ? ["        let devtools_hub = self.devtools_hub.as_ref();"] : []),
    ...(hasBoundaryState
      ? ["        let _ = (layouts, boundaries, slots);"]
      : ["        let _ = (layouts, slots);"]),
    ...(devtools
      ? [
          "        let root_el = if router.current_route::<Route>().is_none() {",
          `            render_not_found(router, theme_ctx, layouts, ${hasBoundaryState ? "boundaries, " : ""}slots, inputs, window, cx, devtools_hub)`,
          "        } else {",
          "            match &self.state.page {",
          ...col.viewArms,
          "            }",
          "        };",
          "        if let Some(devtools) = &self.devtools {",
          "            draki_gpui_core::recorder::wrap_root_with_recorder(root_el, std::sync::Arc::clone(devtools.hub())).into_any_element()",
          "        } else {",
          "            root_el.into_any_element()",
          "        }",
        ]
      : [
          "        if router.current_route::<Route>().is_none() {",
          `            return render_not_found(router, theme_ctx, layouts, ${hasBoundaryState ? "boundaries, " : ""}slots, inputs, window, cx);`,
          "        }",
          "        match &self.state.page {",
          ...col.viewArms,
          "        }",
        ]),
    "    }",
    "}",
    "",
    "#[allow(unused_variables, clippy::too_many_arguments)]",
    `fn render_not_found(router: &Router, theme_ctx: ThemeContext, layouts: &LayoutStates, ${hasBoundaryState ? "boundaries: &BoundaryStates, " : ""}slots: &ParallelSlotStates, inputs: &mut draki_gpui_core::InputHost, window: &mut gpui::Window, cx: &mut gpui::Context<App>${devtools ? ", devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub" : ""}) -> gpui::AnyElement {`,
    ...notFoundRenderBody,
    "}",
    "",
    ...slotMeta.flatMap((s) => (s.shortcutMatcherDef ? [s.shortcutMatcherDef, ""] : [])),
    ...slotMeta.map((s) => s.renderFnDef),
    "",
    ...col.viewFns,
    "",
  ].join("\n");
}
