import { relative } from "node:path";
import {
  escapeFormatLiteral,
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
  createViewHoistPool,
  emitImagePoolConstants,
  emitLottiePoolConstants,
  emitMotionCurveConstants,
  emitMotionTrackConstants,
  emitOwnedTextChildren,
  emitSvgPoolConstants,
  emitWebNode,
} from "./emit.ts";
import type { ViewHoistPool } from "./emit/hoist.ts";
import { assertIdent, escapeRustString } from "./emit/primitives.ts";
import { emitWebUnitShortcutChecks } from "./shortcuts_emit.ts";
import {
  AutoMessageCollector,
  emitAutoStateModule,
  emitWebEffectRuntime,
} from "./state_emit.ts";

function toPosixPath(p: string): string {
  return p.replace(/\\/g, "/");
}

function paramLocalIdent(param: string): string {
  return `__draki_param_${assertIdent(param, "route param")}`;
}

function paramFieldIdent(param: string): string {
  return `__param_${assertIdent(param, "route param")}`;
}

function safeParamNames(params: readonly string[]): string[] {
  return params.map((p) => assertIdent(p, "route param"));
}

function formatOwnedParamFields(params: readonly string[]): string {
  return params
    .map((p) => {
      const ident = assertIdent(p, "route param");
      return `${ident}: ${paramLocalIdent(ident)}.as_str()`;
    })
    .join(", ");
}

function formatBorrowedParamFields(params: readonly string[]): string {
  return params
    .map((p) => {
      const ident = assertIdent(p, "route param");
      return `${ident}: ${paramLocalIdent(ident)}`;
    })
    .join(", ");
}

function irValueHasLocalAction(val: IrValue): boolean {
  if (val.kind === "local_action") return true;
  if (val.kind === "combined_action") {
    const allLocal = val.actions.every(
      (a) => a.kind === "contract_action" || a.kind === "local_action",
    );
    return (
      (allLocal && val.actions.length > 1) ||
      val.actions.some((a) => a.kind === "local_action")
    );
  }
  if (val.kind === "node") return irHasLocalActions(val.node);
  if (val.kind === "table_spec") {
    return val.columns.some(
      (col) =>
        (col.header_node ? irHasLocalActions(col.header_node) : false) ||
        (col.cell ? irHasLocalActions(col.cell) : false) ||
        (col.static_cells ? col.static_cells.some((c) => irHasLocalActions(c)) : false),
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
  if (segments.length === 0) {
    return { cond: "__draki_segments.is_empty()", extracts: [], paramExprs };
  }

  const last = segments[segments.length - 1]!;
  if (isCatchAllSegment(last)) {
    const lastIdent = assertIdent(last.name, "route param");
    const prefixLen = segments.length - 1;
    const checks: string[] = [];
    const extracts: string[] = [];
    if (last.kind === "catch_all") {
      checks.push(
        prefixLen === 0 ? "!__draki_segments.is_empty()" : `__draki_segments.len() > ${prefixLen}`,
      );
    } else if (prefixLen === 1) {
      checks.push("!__draki_segments.is_empty()");
    } else if (prefixLen > 1) {
      checks.push(`__draki_segments.len() >= ${prefixLen}`);
    }
    for (let i = 0; i < prefixLen; i++) {
      const seg = segments[i]!;
      if (seg.kind === "static") {
        checks.push(`__draki_segments[${i}] == ${escapeRustString(seg.name)}`);
      } else {
        const paramIdent = assertIdent(seg.name, "route param");
        checks.push(`!__draki_segments[${i}].is_empty()`);
        const expr = `__draki_segments[${i}].to_string()`;
        extracts.push(`${paramIdent}: ${expr}`);
        paramExprs.set(paramIdent, expr);
      }
    }
    const tailSlice = prefixLen === 0 ? "__draki_segments" : `__draki_segments[${prefixLen}..]`;
    checks.push(`${tailSlice}.iter().all(|s| !s.is_empty())`);
    const tailExpr = `${tailSlice}.join("/")`;
    extracts.push(`${lastIdent}: ${tailExpr}`);
    paramExprs.set(lastIdent, tailExpr);
    return { cond: checks.join(" && "), extracts, paramExprs };
  }

  const checks = [`__draki_segments.len() == ${segments.length}`];
  const extracts: string[] = [];
  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (seg.kind === "static") {
      checks.push(`__draki_segments[${i}] == ${escapeRustString(seg.name)}`);
    } else {
      const paramIdent = assertIdent(seg.name, "route param");
      checks.push(`!__draki_segments[${i}].is_empty()`);
      const expr = `__draki_segments[${i}].to_string()`;
      extracts.push(`${paramIdent}: ${expr}`);
      paramExprs.set(paramIdent, expr);
    }
  }
  return { cond: checks.join(" && "), extracts, paramExprs };
}

function emitPrefixMatchCondition(
  segments: RouteSegment[],
  neededParams?: ReadonlySet<string>,
): {
  cond: string | null;
  paramBindings: string[];
} {
  if (segments.length === 0) return { cond: null, paramBindings: [] };
  const last = segments[segments.length - 1]!;
  const checks: string[] = [];
  const paramBindings: string[] = [];

  if (isCatchAllSegment(last)) {
    const lastIdent = assertIdent(last.name, "route param");
    const lastLocal = paramLocalIdent(lastIdent);
    const prefixLen = segments.length - 1;
    if (last.kind === "catch_all") {
      checks.push(
        prefixLen === 0 ? "!__draki_segments.is_empty()" : `__draki_segments.len() > ${prefixLen}`,
      );
    } else if (prefixLen === 1) {
      checks.push("!__draki_segments.is_empty()");
    } else if (prefixLen > 1) {
      checks.push(`__draki_segments.len() >= ${prefixLen}`);
    }
    for (let i = 0; i < prefixLen; i++) {
      const seg = segments[i]!;
      if (seg.kind === "static") {
        checks.push(`__draki_segments[${i}] == ${escapeRustString(seg.name)}`);
      } else {
        const pIdent = assertIdent(seg.name, "route param");
        checks.push(`!__draki_segments[${i}].is_empty()`);
        if (!neededParams || neededParams.has(pIdent)) {
          paramBindings.push(`let ${paramLocalIdent(pIdent)} = __draki_segments[${i}];`);
        }
      }
    }
    const tailSlice = prefixLen === 0 ? "__draki_segments" : `__draki_segments[${prefixLen}..]`;
    checks.push(`${tailSlice}.iter().all(|s| !s.is_empty())`);
    if (!neededParams || neededParams.has(lastIdent)) {
      paramBindings.push(
        `let __draki_owned_${lastIdent} = ${tailSlice}.join("/");`,
        `let ${lastLocal} = __draki_owned_${lastIdent}.as_str();`,
      );
    }
    return { cond: checks.join(" && "), paramBindings };
  }

  checks.push(
    segments.length === 1
      ? "!__draki_segments.is_empty()"
      : `__draki_segments.len() >= ${segments.length}`,
  );
  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (seg.kind === "static") {
      checks.push(`__draki_segments[${i}] == ${escapeRustString(seg.name)}`);
    } else {
      const pIdent = assertIdent(seg.name, "route param");
      checks.push(`!__draki_segments[${i}].is_empty()`);
      if (!neededParams || neededParams.has(pIdent)) {
        paramBindings.push(`let ${paramLocalIdent(pIdent)} = __draki_segments[${i}];`);
      }
    }
  }
  return { cond: checks.join(" && "), paramBindings };
}

function emitRouteToPathnameArm(
  page: Pick<PageIrEntry, "segments" | "variantName" | "params">,
): string {
  const variantIdent = assertIdent(page.variantName, "route variant");
  if (page.segments.length === 0) {
    return `            Route::${variantIdent} => "/".to_string(),`;
  }
  const safeParams = safeParamNames(page.params);
  if (safeParams.length === 0) {
    const literalPath = "/" + page.segments.map((s) => s.name).join("/");
    return `            Route::${variantIdent} => ${escapeRustString(literalPath)}.to_string(),`;
  }
  const last = page.segments[page.segments.length - 1]!;
  const bindings = safeParams.map((p) => `${p}: ${paramLocalIdent(p)}`).join(", ");
  if (isCatchAllSegment(last)) {
    const lastLocal = paramLocalIdent(last.name);
    const prefix = page.segments.slice(0, -1);
    const prefixParams = prefix.filter(isParamSegment).map((s) => paramLocalIdent(s.name));
    if (prefix.length === 0) {
      return `            Route::${variantIdent} { ${bindings} } => { let __draki_rest = ${lastLocal}.trim_matches('/'); if __draki_rest.is_empty() { "/".to_string() } else { format!("/{__draki_rest}") } }`;
    }
    if (prefixParams.length === 0) {
      const prefixLiteral = "/" + prefix.map((s) => s.name).join("/");
      const prefixFmt = escapeFormatLiteral(prefixLiteral);
      return `            Route::${variantIdent} { ${bindings} } => { let __draki_rest = ${lastLocal}.trim_matches('/'); if __draki_rest.is_empty() { ${escapeRustString(prefixLiteral)}.to_string() } else { format!(${escapeRustString(`${prefixFmt}/{}`)}, __draki_rest) } }`;
    }
    const prefixFmt =
      "/" +
      prefix
        .map((s) => (s.kind === "static" ? escapeFormatLiteral(s.name) : "{}"))
        .join("/");
    const prefixArgs = prefixParams.join(", ");
    return `            Route::${variantIdent} { ${bindings} } => { let __draki_rest = ${lastLocal}.trim_matches('/'); if __draki_rest.is_empty() { format!(${escapeRustString(prefixFmt)}, ${prefixArgs}) } else { format!(${escapeRustString(`${prefixFmt}/{}`)}, ${prefixArgs}, __draki_rest) } }`;
  }
  const fmt =
    "/" +
    page.segments
      .map((s) => (s.kind === "static" ? escapeFormatLiteral(s.name) : "{}"))
      .join("/");
  const fmtArgs = safeParams.map(paramLocalIdent).join(", ");
  return `            Route::${variantIdent} { ${bindings} } => format!(${escapeRustString(fmt)}, ${fmtArgs}),`;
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
    if (depth >= bestDepth) {
      bestDepth = depth;
      best = b;
    }
  }
  return best;
}

function formatDynamicStatePattern(
  allParams: readonly string[],
  neededParams: readonly string[],
): string {
  if (neededParams.length === 0) return "{ state, .. }";
  const bindings = neededParams
    .map((p) => `${paramFieldIdent(p)}: ${paramLocalIdent(p)}`)
    .join(", ");
  return neededParams.length >= allParams.length
    ? `{ state, ${bindings} }`
    : `{ state, ${bindings}, .. }`;
}

function formatUpdateCallArgs(
  updateParams: readonly string[],
  updateNeedsPathname: boolean,
): string {
  const args = ["__draki_msg", ...updateParams.map((p) => `${paramLocalIdent(p)}.as_str()`)];
  if (updateNeedsPathname) args.push("self.router.pathname()");
  return args.join(", ");
}

function reindentShortcutLines(lines: readonly string[], indent: string): string[] {
  return lines.map((line) => {
    const stripped = line.startsWith("                ") ? line.slice(16) : line.trimStart();
    return `${indent}${stripped}`;
  });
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
  svgPool: Map<string, string>;
  imagePool: Map<string, string>;
  lottiePool: Map<string, string>;
  motionCurves: Map<string, string>;
  motionTracks: Map<string, string>;
  modDecls: string[];
  paramsStructs: string[];
  routeVariants: string[];
  routeMatchBlocks: string[];
  routeToPathArms: string[];
  appMsgVariants: string[];
  layoutStateFields: string[];
  layoutMountExprs: string[];
  layoutHasState: boolean[];
  layoutShortcutHelpers: Array<string | undefined>;
  layoutShortcutHelperDefs: string[];
  boundaryStateFields: string[];
  boundaryMountExprs: string[];
  pageStateVariants: string[];
  fromRouteArms: string[];
  pageMountArms: string[];
  shortcutMatchArms: string[];
  updateArms: string[];
  viewArms: string[];
  devtoolsRouteMetaArms: string[];
  titleArms: string[];
  defaultTitleExpr?: string;
  viewFns: string[];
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
  const { rsPath, contract, ir, modeKind, routeParams, pages } = opts;
  const moduleName = assertIdent(opts.moduleName, "module");
  const appMsgVariant = assertIdent(opts.appMsgVariant, "AppMessage variant");
  const localStates = ir.local_states ?? [];

  if (rsPath && !contract) {
    throw new StaticEvalError(
      `Rust module "${rsPath}" must annotate its state struct with #[draki_model].`,
    );
  }

  const needsUiAutoModule = localStates.length > 0 || irHasLocalActions(ir.root, ir.shortcuts);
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
    lottiePool: col.lottiePool,
    motionCurves: col.motionCurves,
    motionTracks: col.motionTracks,
    hoistPool,
    autoMessages,
    idCounter: new ViewIdCounter(),
    devtools: col.devtools,
  };
  const body = emitWebNode(ir.root, viewCtx);
  const shortcutCheckLines = emitWebUnitShortcutChecks(
    ir.shortcuts,
    { ...viewCtx, hoistPool: undefined },
    "                ",
  );

  let stateModName = moduleName;
  let stateType = contract?.structName ? assertIdent(contract.structName, "contract struct") : undefined;
  let msgModName = contractMod ? contractMod.msgModName : moduleName;
  let messageType = contractMod?.hasMsg ? contractMod.messageType : undefined;
  const dataHasOnMount = Boolean(contractMod?.hasOnMount);
  const dataHasNewConstructor = Boolean(contract?.hasNewConstructor);
  let hasOnMount = dataHasOnMount;
  let updateParams: string[] = [];
  let updateNeedsPathname = false;

  if (isCombined && contract && contractMod && autoMessages && combinedFields) {
    if (rsPath) {
      col.modDecls.push(
        `#[path = ${escapeRustString(toPosixPath(relative(col.outDir, rsPath)))}]\npub mod ${moduleName};`,
      );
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
      col.modDecls.push(
        `#[path = ${escapeRustString(toPosixPath(relative(col.outDir, rsPath)))}]\npub mod ${moduleName};`,
      );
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
  const slotFieldName = assertIdent(slot.fieldName, "slot field");
  const enumName = assertIdent(`${slot.pascalId}SlotState`, "slot state enum");
  const renderFnName = assertIdent(`render_slot_${slotFieldName}`, "slot render fn");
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
    const safeParams = safeParamNames(page.params);
    const variantIdent = assertIdent(page.variantName, "slot route variant");
    const appMsgVariant = assertIdent(page.appMsgVariant, "AppMessage variant");
    const viewFnName = assertIdent(page.viewFnName, "slot view fn");

    const unit = emitUnit(
      {
        moduleName: page.moduleName,
        rsPath: page.rsPath,
        contract: page.contract,
        ir: page.ir,
        modeKind: "routed_page",
        appMsgVariant,
        routeParams: safeParams,
        pages: tree.pages,
      },
      col,
    );

    const paramsType =
      safeParams.length > 0 ? assertIdent(`${slot.pascalId}${variantIdent}Params`, "params struct") : undefined;
    if (paramsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${paramsType}<'a> {`,
          ...safeParams.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }
    if (unit.hasMsg) {
      col.appMsgVariants.push(`    ${appMsgVariant}(${unit.msgModName}::${unit.messageType}),`);
    }

    if (!unit.hasState && safeParams.length === 0) {
      variants.push(`    ${variantIdent},`);
      keyArms.push(
        `            Self::${variantIdent} => ${escapeRustString(variantIdent)}.to_string(),`,
      );
    } else if (!unit.hasState) {
      const fields = safeParams.map((p) => `${paramFieldIdent(p)}: String`).join(", ");
      const bindings = safeParams
        .map((p) => `${paramFieldIdent(p)}: ${paramLocalIdent(p)}`)
        .join(", ");
      const fmtArgs = safeParams.map(paramLocalIdent).join(", ");
      variants.push(`    ${variantIdent} { ${fields} },`);
      keyArms.push(
        `            Self::${variantIdent} { ${bindings} } => format!(${escapeRustString(`${escapeFormatLiteral(variantIdent)}:${safeParams.map(() => "{}").join("/")}`)}, ${fmtArgs}),`,
      );
    } else if (safeParams.length === 0) {
      variants.push(`    ${variantIdent}(${unit.stateModName}::${unit.stateType}),`);
      keyArms.push(
        `            Self::${variantIdent}(_) => ${escapeRustString(variantIdent)}.to_string(),`,
      );
      if (unit.hasMsg) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${appMsgVariant}(__draki_msg) => {`,
            `                if let ${enumName}::${variantIdent}(state) = &mut self.slots.${slotFieldName} {`,
            `                    state.update(${uArgs}).into_web_effect(AppMessage::${appMsgVariant})`,
            "                } else {",
            "                    draki_web_core::WebEffect::None",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          mountArms.push(
            `            Self::${variantIdent}(state) => state.on_mount().into_web_effect(AppMessage::${appMsgVariant}),`,
          );
        }
      }
    } else {
      const fields = safeParams.map((p) => `${paramFieldIdent(p)}: String`).join(", ");
      const bindings = safeParams
        .map((p) => `${paramFieldIdent(p)}: ${paramLocalIdent(p)}`)
        .join(", ");
      const fmtArgs = safeParams.map(paramLocalIdent).join(", ");
      variants.push(
        `    ${variantIdent} { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`,
      );
      keyArms.push(
        `            Self::${variantIdent} { ${bindings}, .. } => format!(${escapeRustString(`${escapeFormatLiteral(variantIdent)}:${safeParams.map(() => "{}").join("/")}`)}, ${fmtArgs}),`,
      );
      if (unit.hasMsg) {
        const uPat = formatDynamicStatePattern(safeParams, unit.updateParams);
        const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${appMsgVariant}(__draki_msg) => {`,
            `                if let ${enumName}::${variantIdent} ${uPat} = &mut self.slots.${slotFieldName} {`,
            `                    state.update(${uArgs}).into_web_effect(AppMessage::${appMsgVariant})`,
            "                } else {",
            "                    draki_web_core::WebEffect::None",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          const mPat = formatDynamicStatePattern(safeParams, []);
          mountArms.push(
            `            Self::${variantIdent} ${mPat} => state.on_mount().into_web_effect(AppMessage::${appMsgVariant}),`,
          );
        }
      }
    }

    const { cond, paramExprs } = emitSegmentMatchCondition(page.segments);
    let constructExpr: string;
    if (!unit.hasState && safeParams.length === 0) {
      constructExpr = `Self::${variantIdent}`;
    } else if (!unit.hasState) {
      const paramFields = safeParams
        .map((p) => `${paramFieldIdent(p)}: ${paramExprs.get(p) ?? "String::new()"}`)
        .join(", ");
      constructExpr = `Self::${variantIdent} { ${paramFields} }`;
    } else if (safeParams.length === 0) {
      constructExpr = `Self::${variantIdent}(${unit.stateModName}::${unit.stateType}::default())`;
    } else {
      const initArgs = safeParams.map((p) => `${paramLocalIdent(p)}.clone()`).join(", ");
      const stateInit = unit.hasNewConstructor
        ? `${unit.stateModName}::${unit.stateType}::new(${initArgs})`
        : `${unit.stateModName}::${unit.stateType}::default()`;
      const bindings = safeParams
        .map((p) => `let ${paramLocalIdent(p)} = ${paramExprs.get(p) ?? "String::new()"};`)
        .join(" ");
      const paramAssigns = safeParams
        .map((p) => `${paramFieldIdent(p)}: ${paramLocalIdent(p)}`)
        .join(", ");
      constructExpr = `{ ${bindings} Self::${variantIdent} { state: ${stateInit}, ${paramAssigns} } }`;
    }
    matchBlocks.push(`        if ${cond} {\n            return ${constructExpr};\n        }`);

    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (paramsType) fnParams.push(`    params: ${paramsType}<'_>,`);
    fnParams.push("    router: &Router,", "    theme_mode: ThemeContext,");
    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${viewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );

    const callArgs: string[] = [];
    if (unit.hasState) callArgs.push("state");
    if (paramsType) {
      callArgs.push(`${paramsType} { ${formatOwnedParamFields(safeParams)} }`);
    }
    callArgs.push("router", "theme_mode");

    const patBindings = safeParams
      .map((p) => `${paramFieldIdent(p)}: ${paramLocalIdent(p)}`)
      .join(", ");
    const pat =
      !unit.hasState && safeParams.length === 0
        ? `${enumName}::${variantIdent}`
        : !unit.hasState
          ? `${enumName}::${variantIdent} { ${patBindings} }`
          : safeParams.length === 0
            ? `${enumName}::${variantIdent}(state)`
            : `${enumName}::${variantIdent} { state, ${patBindings} }`;
    viewArms.push(`        ${pat} => ${viewFnName}(${callArgs.join(", ")}),`);

    if (unit.shortcutCheckLines.length > 0) {
      const paramBind = paramsType
        ? [`            let params = ${paramsType} { ${formatOwnedParamFields(safeParams)} };`]
        : [];
      const bodyLines = reindentShortcutLines(unit.shortcutCheckLines, "            ");
      shortcutArms.push(
        [`        ${pat} => {`, ...paramBind, ...bodyLines, "        }"].join("\n"),
      );
    }
  }

  let fallbackConstruct = "Self::Default";
  if (slot.fallback) {
    const fb = slot.fallback;
    const fbMsgVariant = assertIdent(fb.appMsgVariant, "AppMessage variant");
    const fbViewFnName = assertIdent(fb.viewFnName, "slot fallback view fn");
    const unit = emitUnit(
      {
        moduleName: fb.moduleName,
        rsPath: fb.rsPath,
        contract: fb.contract,
        ir: fb.ir,
        modeKind: "routed_page",
        appMsgVariant: fbMsgVariant,
        pages: tree.pages,
      },
      col,
    );
    if (unit.hasMsg) {
      col.appMsgVariants.push(`    ${fbMsgVariant}(${unit.msgModName}::${unit.messageType}),`);
    }
    if (unit.hasState) {
      variants.push(`    Default(${unit.stateModName}::${unit.stateType}),`);
      keyArms.push(`            Self::Default(_) => "Default".to_string(),`);
      fallbackConstruct = `Self::Default(${unit.stateModName}::${unit.stateType}::default())`;
      if (unit.hasMsg) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        const bodyLines =
          slot.pages.length === 0
            ? [
                `                let ${enumName}::Default(state) = &mut self.slots.${slotFieldName};`,
                `                state.update(${uArgs}).into_web_effect(AppMessage::${fbMsgVariant})`,
              ]
            : [
                `                if let ${enumName}::Default(state) = &mut self.slots.${slotFieldName} {`,
                `                    state.update(${uArgs}).into_web_effect(AppMessage::${fbMsgVariant})`,
                "                } else {",
                "                    draki_web_core::WebEffect::None",
                "                }",
              ];
        col.updateArms.push(
          [`            AppMessage::${fbMsgVariant}(__draki_msg) => {`, ...bodyLines, "            }"].join(
            "\n",
          ),
        );
        if (unit.hasOnMount) {
          mountArms.push(
            `            Self::Default(state) => state.on_mount().into_web_effect(AppMessage::${fbMsgVariant}),`,
          );
        }
      }
    } else {
      variants.push("    Default,");
      keyArms.push(`            Self::Default => "Default".to_string(),`);
    }
    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    fnParams.push("    router: &Router,", "    theme_mode: ThemeContext,");
    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${fbViewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );
    const pat = unit.hasState ? `${enumName}::Default(state)` : `${enumName}::Default`;
    const callArgs = [...(unit.hasState ? ["state"] : []), "router", "theme_mode"].join(", ");
    viewArms.push(`        ${pat} => ${fbViewFnName}(${callArgs}),`);
    if (unit.shortcutCheckLines.length > 0) {
      const bodyLines = reindentShortcutLines(unit.shortcutCheckLines, "            ");
      shortcutArms.push([`        ${pat} => {`, ...bodyLines, "        }"].join("\n"));
    }
  } else {
    variants.push("    Default,");
    keyArms.push(`            Self::Default => "Default".to_string(),`);
    viewArms.push(`        ${enumName}::Default => draki_web_core::empty(),`);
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
    "        let __draki_trimmed = pathname.trim_matches('/');",
    "        let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() { Vec::new() } else { __draki_trimmed.split('/').collect() };",
    ...matchBlocks,
    `        ${fallbackConstruct}`,
    "    }",
    "",
    "    #[allow(unused_variables, unreachable_patterns, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(mountArms.length > 0
      ? ["        match self {", ...mountArms, "            _ => draki_web_core::WebEffect::None,", "        }"]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "",
    "    pub fn sync_for_pathname(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    "        let next = Self::from_pathname(pathname);",
    "        if self.route_key() != next.route_key() {",
    "            *self = next;",
    "            self.on_mount(pathname)",
    "        } else {",
    "            draki_web_core::WebEffect::None",
    "        }",
    "    }",
    "}",
  ].join("\n");

  const renderFnDef = [
    "#[allow(unused_variables)]",
    `fn ${renderFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext) -> draki_web_core::WebNode<AppMessage> {`,
    "    match slot {",
    ...viewArms,
    "    }",
    "}",
  ].join("\n");

  let shortcutMatcherFnName: string | undefined;
  let shortcutMatcherDef: string | undefined;
  if (shortcutArms.length > 0) {
    shortcutMatcherFnName = assertIdent(`match_slot_${slotFieldName}_shortcut`, "slot shortcut fn");
    shortcutMatcherDef = [
      "#[allow(unused_variables, unreachable_patterns, clippy::single_match, clippy::collapsible_match, clippy::collapsible_if, clippy::needless_borrows_for_generic_args)]",
      `fn ${shortcutMatcherFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext, event: draki_web_core::draki_runtime::shortcut::ShortcutKeyEvent, focused_in_input: bool) -> Option<AppMessage> {`,
      "    match slot {",
      ...shortcutArms,
      "        _ => {}",
      "    }",
      "    None",
      "}",
    ].join("\n");
  }

  return {
    fieldName: slotFieldName,
    enumName,
    enumDef,
    renderFnName,
    renderFnDef,
    ...(shortcutMatcherFnName ? { shortcutMatcherFnName, shortcutMatcherDef } : {}),
  };
}

function stringifyDevtoolsManifest(manifest: unknown): string {
  const includeAbs = process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS === "1";
  const payload = includeAbs ? manifest : stripDevtoolsAbsFile(manifest);
  return JSON.stringify(payload);
}

function stripDevtoolsAbsFile(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(stripDevtoolsAbsFile);
  if (value !== null && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [key, child] of Object.entries(value as Record<string, unknown>)) {
      if (key === "absFile") continue;
      out[key] = stripDevtoolsAbsFile(child);
    }
    return out;
  }
  return value;
}

export interface WebEmitConfig {
  defaultTheme?: "light" | "dark" | "system";
  window?: DrakiWindowConfig;
  mountSelector?: string;
  useHashRouting?: boolean;
  syncBrowserHistory?: boolean;
  syncSystemTheme?: boolean;
  devtools?: boolean;
  projectDir?: string;
}

/** Generates a complete, compiling `draki-web-core` Rust application module (`mod.rs`). */
export function generateWebAppRs(
  tree: AppIrTree,
  outDir: string,
  config: WebEmitConfig = {},
): string {
  const defaultTheme = config.defaultTheme ?? "dark";
  const windowTitle = config.window?.title;
  const mountSelector = config.mountSelector ?? "#draki-app";
  const useHashRouting = config.useHashRouting ?? false;
  const syncBrowserHistory = config.syncBrowserHistory ?? true;
  const syncSystemTheme = config.syncSystemTheme ?? true;
  const devtools = Boolean(config.devtools);

  if (tree.pages.length === 0) {
    throw new StaticEvalError(`Cannot generate Web app from an AppIrTree with no pages.`);
  }

  let devtoolsManifestJson: string | undefined;
  let devtoolsManifest: ReturnType<typeof collectDevToolsManifest> | undefined;
  if (devtools) {
    assignDebugNodeIds(tree);
    devtoolsManifest = collectDevToolsManifest(tree, {
      engine: "web",
      ...(config.projectDir ? { projectDir: config.projectDir } : {}),
    });
    devtoolsManifestJson = stringifyDevtoolsManifest(devtoolsManifest);
  }

  const allShortcuts = [
    ...tree.layouts.flatMap((l) => l.ir.shortcuts ?? []),
    ...tree.pages.flatMap((p) => p.ir.shortcuts ?? []),
    ...tree.parallelSlots.flatMap((s) => [
      ...s.pages.flatMap((p) => p.ir.shortcuts ?? []),
      ...(s.fallback?.ir.shortcuts ?? []),
    ]),
    ...(tree.notFoundEntries ?? []).flatMap((b) => b.ir.shortcuts ?? []),
    ...(tree.loadingEntries ?? []).flatMap((b) => b.ir.shortcuts ?? []),
    ...(tree.errorEntries ?? []).flatMap((b) => b.ir.shortcuts ?? []),
  ];
  const hasAnyShortcuts = allShortcuts.length > 0;

  const col: Collector = {
    outDir,
    devtools,
    hasAnyShortcuts,
    svgPool: new Map(),
    imagePool: new Map(),
    lottiePool: new Map(),
    motionCurves: new Map(),
    motionTracks: new Map(),
    modDecls: [],
    paramsStructs: [],
    routeVariants: [],
    routeMatchBlocks: [],
    routeToPathArms: [],
    appMsgVariants: [],
    layoutStateFields: [],
    layoutMountExprs: [],
    layoutHasState: [],
    layoutShortcutHelpers: [],
    layoutShortcutHelperDefs: [],
    boundaryStateFields: [],
    boundaryMountExprs: [],
    pageStateVariants: [],
    fromRouteArms: [],
    pageMountArms: [],
    shortcutMatchArms: [],
    updateArms: [],
    viewArms: [],
    devtoolsRouteMetaArms: [],
    titleArms: [],
    viewFns: [],
  };

  const slotMeta = tree.parallelSlots.map((slot) => emitParallelSlot(slot, tree, col));

  for (const layout of tree.layouts) {
    const layoutFieldName = assertIdent(layout.fieldName, "layout field");
    const layoutMsgVariant = assertIdent(layout.appMsgVariant, "AppMessage variant");
    const layoutViewFnName = assertIdent(layout.viewFnName, "layout view fn");
    const layoutParams = safeParamNames(layout.params);

    const unit = emitUnit(
      {
        moduleName: layout.moduleName,
        rsPath: layout.rsPath,
        contract: layout.contract,
        ir: layout.ir,
        modeKind: "routed_layout",
        appMsgVariant: layoutMsgVariant,
        pages: tree.pages,
      },
      col,
    );
    const layoutParamsType =
      layoutParams.length > 0 ? assertIdent(`${layoutMsgVariant}Params`, "params struct") : undefined;
    if (layoutParamsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${layoutParamsType}<'a> {`,
          ...layoutParams.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }
    col.layoutHasState.push(unit.hasState);
    if (unit.hasState) {
      col.layoutStateFields.push(
        `    pub ${layoutFieldName}: ${unit.stateModName}::${unit.stateType},`,
      );
    }

    if (unit.shortcutCheckLines.length > 0) {
      const helperName = assertIdent(`match_layout_${layoutFieldName}_shortcut`, "layout shortcut fn");
      col.layoutShortcutHelpers.push(helperName);
      const stateBind = unit.hasState ? [`        let state = &self.layouts.${layoutFieldName};`] : [];
      const bodyLines = reindentShortcutLines(unit.shortcutCheckLines, "        ");
      const paramsSig = layoutParamsType ? `params: ${layoutParamsType}<'_>, ` : "";
      col.layoutShortcutHelperDefs.push(
        [
          "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
          `    fn ${helperName}(&self, ${paramsSig}event: draki_web_core::draki_runtime::shortcut::ShortcutKeyEvent, focused_in_input: bool) -> Option<AppMessage> {`,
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
      const layoutRecv = `self.layouts.${layoutFieldName}`;
      const titleRaw = emitOwnedTextChildren(layout.ir.window_title, "Text", {
        ...(unit.isCombined
          ? { dataReceiver: `${layoutRecv}.data`, uiReceiver: `${layoutRecv}.ui` }
          : { dataReceiver: layoutRecv, uiReceiver: layoutRecv }),
        mode: { kind: "routed_layout", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      col.defaultTitleExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
    }

    if (unit.updateParams.length > 0) {
      throw new StaticEvalError(
        `Layout "${layout.tsxPath}" cannot bind route params (${unit.updateParams.join(", ")}) inside stateful effects on Web; pass params inside page.tsx or read params directly in JSX.`,
      );
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${layoutMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
      if (unit.hasState) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          `            AppMessage::${layoutMsgVariant}(__draki_msg) => self.layouts.${layoutFieldName}.update(${uArgs}).into_web_effect(AppMessage::${layoutMsgVariant}),`,
        );
        if (unit.hasOnMount) {
          col.layoutMountExprs.push(
            `self.${layoutFieldName}.on_mount().into_web_effect(AppMessage::${layoutMsgVariant})`,
          );
        }
      } else {
        col.updateArms.push(
          `            AppMessage::${layoutMsgVariant}(_) => draki_web_core::WebEffect::None,`,
        );
      }
    }

    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (layoutParamsType) fnParams.push(`    params: ${layoutParamsType}<'_>,`);
    fnParams.push(
      "    router: &Router,",
      "    theme_mode: ThemeContext,",
      "    children: draki_web_core::WebNode<AppMessage>,",
      ...layout.slotNames.map(
        (slotName) => `    ${assertIdent(slotName, "slot name")}: draki_web_core::WebNode<AppMessage>,`,
      ),
    );

    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${layoutViewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );
  }

  interface EmittedWebBoundaryMeta {
    entry: RouteBoundaryEntry;
    fieldName: string;
    appMsgVariant: string;
    viewFnName: string;
    params: string[];
    hasState: boolean;
    paramsType?: string;
    shortcutCheckLines: string[];
  }

  const emitWebBoundaryUnit = (entry: RouteBoundaryEntry): EmittedWebBoundaryMeta => {
    if (entry.contract?.hasNewConstructor) {
      throw new StaticEvalError(
        `Route boundary contract "${entry.rsPath}" cannot define a parameterized constructor new(...); boundary states must implement Default.`,
      );
    }
    const fieldName = assertIdent(entry.fieldName, "boundary field");
    const appMsgVariant = assertIdent(entry.appMsgVariant, "AppMessage variant");
    const viewFnName = assertIdent(entry.viewFnName, "boundary view fn");
    const safeParams = safeParamNames(entry.params);

    const unit = emitUnit(
      {
        moduleName: entry.moduleName,
        rsPath: entry.rsPath,
        contract: entry.contract,
        ir: entry.ir,
        modeKind: "routed_page",
        appMsgVariant,
        routeParams: safeParams,
        pages: tree.pages,
      },
      col,
    );
    if (unit.updateParams.length > 0) {
      throw new StaticEvalError(
        `Route boundary "${entry.tsxPath}" cannot bind route params (${unit.updateParams.join(", ")}) inside stateful effects; move parameterized stateful effects into page.tsx or read params directly in JSX.`,
      );
    }
    const paramsType =
      safeParams.length > 0 ? assertIdent(`${appMsgVariant}Params`, "params struct") : undefined;
    if (paramsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${paramsType}<'a> {`,
          ...safeParams.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }
    if (unit.hasState) {
      col.boundaryStateFields.push(
        `    pub ${fieldName}: ${unit.stateModName}::${unit.stateType},`,
      );
    }
    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
      if (unit.hasState) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          `            AppMessage::${appMsgVariant}(__draki_msg) => self.boundaries.${fieldName}.update(${uArgs}).into_web_effect(AppMessage::${appMsgVariant}),`,
        );
        if (unit.hasOnMount) {
          col.boundaryMountExprs.push(
            `self.${fieldName}.on_mount().into_web_effect(AppMessage::${appMsgVariant})`,
          );
        }
      } else {
        col.updateArms.push(
          `            AppMessage::${appMsgVariant}(_) => draki_web_core::WebEffect::None,`,
        );
      }
    }
    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (paramsType) fnParams.push(`    params: ${paramsType}<'_>,`);
    fnParams.push("    router: &Router,", "    theme_mode: ThemeContext,");
    col.viewFns.push(
      [
        "#[allow(dead_code, unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${viewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );
    return {
      entry,
      fieldName,
      appMsgVariant,
      viewFnName,
      params: safeParams,
      hasState: unit.hasState,
      paramsType,
      shortcutCheckLines: unit.shortcutCheckLines,
    };
  };

  const emitWebBoundaryCall = (
    meta: EmittedWebBoundaryMeta,
    paramRefMode: "owned" | "borrowed",
  ): string => {
    const args: string[] = [];
    if (meta.hasState) args.push(`&boundaries.${meta.fieldName}`);
    if (meta.paramsType) {
      const fields =
        paramRefMode === "owned"
          ? formatOwnedParamFields(meta.params)
          : formatBorrowedParamFields(meta.params);
      args.push(`${meta.paramsType} { ${fields} }`);
    }
    args.push("router", "theme_ctx");
    return `${meta.viewFnName}(${args.join(", ")})`;
  };

  const emitBoundaryOwnShortcutLines = (
    meta: EmittedWebBoundaryMeta,
    paramRefMode: "owned" | "borrowed",
    indent: string,
  ): string[] => {
    if (meta.shortcutCheckLines.length === 0) return [];
    const lines: string[] = [];
    if (meta.hasState) {
      lines.push(`${indent}let state = &self.boundaries.${meta.fieldName};`);
    }
    if (meta.paramsType) {
      const fields =
        paramRefMode === "owned"
          ? formatOwnedParamFields(meta.params)
          : formatBorrowedParamFields(meta.params);
      lines.push(`${indent}let params = ${meta.paramsType} { ${fields} };`);
    }
    lines.push(...reindentShortcutLines(meta.shortcutCheckLines, indent));
    return lines;
  };

  const emitLayoutChainShortcutLines = (
    layoutIndices: readonly number[],
    paramRefMode: "owned" | "borrowed",
    indent: string,
  ): string[] => {
    const lines: string[] = [];
    for (let i = layoutIndices.length - 1; i >= 0; i--) {
      const layoutIdx = layoutIndices[i]!;
      const layout = tree.layouts[layoutIdx]!;
      for (const slotIdx of layout.parallelSlotIndices) {
        const sm = slotMeta[slotIdx]!;
        if (sm.shortcutMatcherFnName) {
          lines.push(
            `${indent}if let Some(msg) = ${sm.shortcutMatcherFnName}(&self.slots.${sm.fieldName}, router, theme_mode, event, focused_in_input) { return Some(msg); }`,
          );
        }
      }
      const layoutHelper = col.layoutShortcutHelpers[layoutIdx];
      if (layoutHelper) {
        if (layout.params.length > 0) {
          const layoutMsgVariant = assertIdent(layout.appMsgVariant, "AppMessage variant");
          const fields =
            paramRefMode === "owned"
              ? formatOwnedParamFields(layout.params)
              : formatBorrowedParamFields(layout.params);
          lines.push(
            `${indent}if let Some(msg) = self.${layoutHelper}(${layoutMsgVariant}Params { ${fields} }, event, focused_in_input) { return Some(msg); }`,
          );
        } else {
          lines.push(
            `${indent}if let Some(msg) = self.${layoutHelper}(event, focused_in_input) { return Some(msg); }`,
          );
        }
      }
    }
    return lines;
  };

  const wrapWebInLayouts = (
    innerExpr: string,
    layoutIndices: readonly number[],
    paramRefMode: "owned" | "borrowed",
  ): string => {
    if (layoutIndices.length === 0) return innerExpr;
    const stmts: string[] = [`let __el = ${innerExpr};`];
    for (let i = layoutIndices.length - 1; i >= 0; i--) {
      const layoutIdx = layoutIndices[i]!;
      const layout = tree.layouts[layoutIdx]!;
      const layoutFieldName = assertIdent(layout.fieldName, "layout field");
      const layoutMsgVariant = assertIdent(layout.appMsgVariant, "AppMessage variant");
      const layoutViewFnName = assertIdent(layout.viewFnName, "layout view fn");
      const slotVars: string[] = [];
      for (const slotIdx of layout.parallelSlotIndices) {
        const sm = slotMeta[slotIdx]!;
        const sv = `__slot_${slotIdx}`;
        stmts.push(`let ${sv} = ${sm.renderFnName}(&slots.${sm.fieldName}, router, theme_ctx);`);
        slotVars.push(sv);
      }
      const callArgs: string[] = [];
      if (col.layoutHasState[layoutIdx]) callArgs.push(`&layouts.${layoutFieldName}`);
      if (layout.params.length > 0) {
        const fields =
          paramRefMode === "owned"
            ? formatOwnedParamFields(layout.params)
            : formatBorrowedParamFields(layout.params);
        callArgs.push(`${layoutMsgVariant}Params { ${fields} }`);
      }
      callArgs.push("router", "theme_ctx", "__el", ...slotVars);
      const callExpr = `${layoutViewFnName}(${callArgs.join(", ")})`;
      stmts.push(i === 0 ? callExpr : `let __el = ${callExpr};`);
    }
    return `{ ${stmts.join(" ")} }`;
  };

  const notFoundMetas = (tree.notFoundEntries ?? []).map(emitWebBoundaryUnit);
  const loadingByEntry = new Map<RouteBoundaryEntry, EmittedWebBoundaryMeta>();
  for (const entry of tree.loadingEntries ?? []) {
    loadingByEntry.set(entry, emitWebBoundaryUnit(entry));
  }
  const errorByEntry = new Map<RouteBoundaryEntry, EmittedWebBoundaryMeta>();
  for (const entry of tree.errorEntries ?? []) {
    errorByEntry.set(entry, emitWebBoundaryUnit(entry));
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
  const rootLayoutIdx = tree.layouts.findIndex((l) =>
    l.fsSegments ? l.fsSegments.length === 0 : l.segments.length === 0,
  );

  const notFoundRenderBody: string[] = [];
  if (scopedNotFounds.length > 0) {
    notFoundRenderBody.push(
      "        let __draki_trimmed = router.pathname().trim_matches('/');",
      "        let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() { Vec::new() } else { __draki_trimmed.split('/').collect() };",
    );
    for (const meta of scopedNotFounds) {
      const { cond, paramBindings } = emitPrefixMatchCondition(meta.entry.segments);
      const wrapped = wrapWebInLayouts(
        emitWebBoundaryCall(meta, "borrowed"),
        meta.entry.layoutIndices,
        "borrowed",
      );
      if (cond) {
        notFoundRenderBody.push(`        if ${cond} {`);
        for (const b of paramBindings) notFoundRenderBody.push(`            ${b}`);
        notFoundRenderBody.push(`            return ${wrapped};`);
        notFoundRenderBody.push("        }");
      } else {
        for (const b of paramBindings) notFoundRenderBody.push(`        ${b}`);
        notFoundRenderBody.push(`        return ${wrapped};`);
      }
    }
  }
  if (rootNotFound) {
    const wrapped = wrapWebInLayouts(
      emitWebBoundaryCall(rootNotFound, "borrowed"),
      rootNotFound.entry.layoutIndices,
      "borrowed",
    );
    notFoundRenderBody.push(`        ${wrapped}`);
  } else {
    const builtIn404 =
      'draki_web_core::container(draki_web_core::column(vec![draki_web_core::text("404 — Page Not Found").style(draki_web_core::WebStyle::new().font_size(24.0_f32).font_weight(700u16)), draki_web_core::text(format!("No route matches \\"{}\\"", router.pathname()))]).style(draki_web_core::WebStyle::new().gap(8.0_f32))).style(draki_web_core::WebStyle::new().padding(draki_web_core::WebSpacing::all(24.0_f32)))';
    notFoundRenderBody.push(
      `        ${rootLayoutIdx >= 0 ? wrapWebInLayouts(builtIn404, [rootLayoutIdx], "borrowed") : builtIn404}`,
    );
  }

  const notFoundShortcutBody: string[] = [];
  if (col.hasAnyShortcuts) {
    let unconditionalScoped = false;
    if (scopedNotFounds.length > 0) {
      notFoundShortcutBody.push(
        "        let __draki_trimmed = router.pathname().trim_matches('/');",
        "        let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() { Vec::new() } else { __draki_trimmed.split('/').collect() };",
      );
      for (const meta of scopedNotFounds) {
        const neededNfParams = new Set<string>();
        if (meta.paramsType && meta.shortcutCheckLines.length > 0) {
          for (const p of meta.params) neededNfParams.add(p);
        }
        for (const layoutIdx of meta.entry.layoutIndices) {
          if (col.layoutShortcutHelpers[layoutIdx]) {
            for (const p of safeParamNames(tree.layouts[layoutIdx]!.params)) {
              neededNfParams.add(p);
            }
          }
        }
        const { cond, paramBindings } = emitPrefixMatchCondition(
          meta.entry.segments,
          neededNfParams,
        );
        const indent = cond ? "            " : "        ";
        const ownLines = emitBoundaryOwnShortcutLines(meta, "borrowed", indent);
        const layoutLines = emitLayoutChainShortcutLines(
          meta.entry.layoutIndices,
          "borrowed",
          indent,
        );
        if (cond) {
          notFoundShortcutBody.push(`        if ${cond} {`);
          for (const b of paramBindings) notFoundShortcutBody.push(`            ${b}`);
          notFoundShortcutBody.push(...ownLines, ...layoutLines, "            return None;", "        }");
        } else {
          for (const b of paramBindings) notFoundShortcutBody.push(`        ${b}`);
          notFoundShortcutBody.push(...ownLines, ...layoutLines, "        return None;");
          unconditionalScoped = true;
          break;
        }
      }
    }
    if (!unconditionalScoped) {
      if (rootNotFound) {
        notFoundShortcutBody.push(
          ...emitBoundaryOwnShortcutLines(rootNotFound, "borrowed", "        "),
          ...emitLayoutChainShortcutLines(
            rootNotFound.entry.layoutIndices,
            "borrowed",
            "        ",
          ),
        );
      } else if (rootLayoutIdx >= 0) {
        notFoundShortcutBody.push(
          ...emitLayoutChainShortcutLines([rootLayoutIdx], "borrowed", "        "),
        );
      }
      notFoundShortcutBody.push("        None");
    }
  }

  const pagesForMatching = [...tree.pages].sort((a, b) =>
    compareRouteSpecificity(a.segments, b.segments),
  );
  for (const page of pagesForMatching) {
    const variantIdent = assertIdent(page.variantName, "route variant");
    const { cond, extracts } = emitSegmentMatchCondition(page.segments);
    const ctor =
      page.params.length === 0
        ? `Route::${variantIdent}`
        : `Route::${variantIdent} { ${extracts.join(", ")} }`;
    col.routeMatchBlocks.push(`        if ${cond} {\n            return Some(${ctor});\n        }`);
  }

  for (let pageIdx = 0; pageIdx < tree.pages.length; pageIdx++) {
    const page = tree.pages[pageIdx]!;
    const variantIdent = assertIdent(page.variantName, "route variant");
    const appMsgVariant = assertIdent(page.appMsgVariant, "AppMessage variant");
    const viewFnName = assertIdent(page.viewFnName, "page view fn");
    const safeParams = safeParamNames(page.params);

    const unit = emitUnit(
      {
        moduleName: page.moduleName,
        rsPath: page.rsPath,
        contract: page.contract,
        ir: page.ir,
        modeKind: "routed_page",
        appMsgVariant,
        routeParams: safeParams,
        pages: tree.pages,
      },
      col,
    );

    const pageParamsType =
      safeParams.length > 0 ? assertIdent(`${variantIdent}Params`, "params struct") : undefined;
    if (pageParamsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${pageParamsType}<'a> {`,
          ...safeParams.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }

    col.routeToPathArms.push(emitRouteToPathnameArm(page));

    if (safeParams.length === 0) {
      col.routeVariants.push(`    ${variantIdent},`);
      if (unit.hasState) {
        col.pageStateVariants.push(
          `    ${variantIdent}(${unit.stateModName}::${unit.stateType}),`,
        );
        col.fromRouteArms.push(
          `            Route::${variantIdent} => Self::${variantIdent}(${unit.stateModName}::${unit.stateType}::default()),`,
        );
        if (unit.hasMsg) {
          const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
          const bodyLines =
            tree.pages.length === 1
              ? [
                  `                let PageState::${variantIdent}(state) = &mut self.page;`,
                  `                state.update(${uArgs}).into_web_effect(AppMessage::${appMsgVariant})`,
                ]
              : [
                  `                if let PageState::${variantIdent}(state) = &mut self.page {`,
                  `                    state.update(${uArgs}).into_web_effect(AppMessage::${appMsgVariant})`,
                  "                } else {",
                  "                    draki_web_core::WebEffect::None",
                  "                }",
                ];
          col.updateArms.push(
            [`            AppMessage::${appMsgVariant}(__draki_msg) => {`, ...bodyLines, "            }"].join(
              "\n",
            ),
          );
          if (unit.hasOnMount) {
            col.pageMountArms.push(
              `            Self::${variantIdent}(state) => state.on_mount().into_web_effect(AppMessage::${appMsgVariant}),`,
            );
          }
        }
      } else {
        col.pageStateVariants.push(`    ${variantIdent},`);
        col.fromRouteArms.push(`            Route::${variantIdent} => Self::${variantIdent},`);
      }
    } else {
      const routeFields = safeParams.map((p) => `${p}: String`).join(", ");
      const routeBindings = safeParams.map((p) => `${p}: ${paramLocalIdent(p)}`).join(", ");
      const stateFields = safeParams.map((p) => `${paramFieldIdent(p)}: String`).join(", ");
      const clones = safeParams.map((p) => `${paramLocalIdent(p)}.clone()`).join(", ");
      const paramAssigns = safeParams
        .map((p) => `${paramFieldIdent(p)}: ${paramLocalIdent(p)}.clone()`)
        .join(", ");

      col.routeVariants.push(`    ${variantIdent} { ${routeFields} },`);
      if (unit.hasState) {
        const stateInit = unit.hasNewConstructor
          ? `${unit.stateModName}::${unit.stateType}::new(${clones})`
          : `${unit.stateModName}::${unit.stateType}::default()`;
        col.pageStateVariants.push(
          `    ${variantIdent} { state: ${unit.stateModName}::${unit.stateType}, ${stateFields} },`,
        );
        col.fromRouteArms.push(
          `            Route::${variantIdent} { ${routeBindings} } => Self::${variantIdent} { state: ${stateInit}, ${paramAssigns} },`,
        );
        if (unit.hasMsg) {
          const uPat = formatDynamicStatePattern(safeParams, unit.updateParams);
          const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
          const bodyLines =
            tree.pages.length === 1
              ? [
                  `                let PageState::${variantIdent} ${uPat} = &mut self.page;`,
                  `                state.update(${uArgs}).into_web_effect(AppMessage::${appMsgVariant})`,
                ]
              : [
                  `                if let PageState::${variantIdent} ${uPat} = &mut self.page {`,
                  `                    state.update(${uArgs}).into_web_effect(AppMessage::${appMsgVariant})`,
                  "                } else {",
                  "                    draki_web_core::WebEffect::None",
                  "                }",
                ];
          col.updateArms.push(
            [`            AppMessage::${appMsgVariant}(__draki_msg) => {`, ...bodyLines, "            }"].join(
              "\n",
            ),
          );
          if (unit.hasOnMount) {
            const mPat = formatDynamicStatePattern(safeParams, []);
            col.pageMountArms.push(
              `            Self::${variantIdent} ${mPat} => state.on_mount().into_web_effect(AppMessage::${appMsgVariant}),`,
            );
          }
        }
      } else {
        col.pageStateVariants.push(`    ${variantIdent} { ${stateFields} },`);
        col.fromRouteArms.push(
          `            Route::${variantIdent} { ${routeBindings} } => Self::${variantIdent} { ${paramAssigns} },`,
        );
      }
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
    }

    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (pageParamsType) fnParams.push(`    params: ${pageParamsType}<'_>,`);
    fnParams.push("    router: &Router,", "    theme_mode: ThemeContext,");

    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${viewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );

    const pageCallArgs: string[] = [];
    if (unit.hasState) pageCallArgs.push("state");
    if (pageParamsType) {
      pageCallArgs.push(`${pageParamsType} { ${formatOwnedParamFields(safeParams)} }`);
    }
    pageCallArgs.push("router", "theme_ctx");
    let innerExpr = `${viewFnName}(${pageCallArgs.join(", ")})`;

    const nearestError = findNearestBoundary(page, tree.errorEntries ?? []);
    const nearestLoading = findNearestBoundary(page, tree.loadingEntries ?? []);
    const errMeta = nearestError ? errorByEntry.get(nearestError) : undefined;
    const loadMeta = nearestLoading ? loadingByEntry.get(nearestLoading) : undefined;
    if (errMeta && loadMeta) {
      innerExpr = `if router.error().is_some() { ${emitWebBoundaryCall(errMeta, "owned")} } else if router.is_loading() { ${emitWebBoundaryCall(loadMeta, "owned")} } else { ${innerExpr} }`;
    } else if (errMeta) {
      innerExpr = `if router.error().is_some() { ${emitWebBoundaryCall(errMeta, "owned")} } else { ${innerExpr} }`;
    } else if (loadMeta) {
      innerExpr = `if router.is_loading() { ${emitWebBoundaryCall(loadMeta, "owned")} } else { ${innerExpr} }`;
    }

    const wrapExpr = wrapWebInLayouts(innerExpr, page.layoutIndices, "owned");

    const patBindings = safeParams
      .map((p) => `${paramFieldIdent(p)}: ${paramLocalIdent(p)}`)
      .join(", ");
    const pat =
      !unit.hasState && safeParams.length === 0
        ? `PageState::${variantIdent}`
        : !unit.hasState
          ? `PageState::${variantIdent} { ${patBindings} }`
          : safeParams.length === 0
            ? `PageState::${variantIdent}(state)`
            : `PageState::${variantIdent} { state, ${patBindings} }`;
    const wildcardPat =
      !unit.hasState && safeParams.length === 0
        ? `PageState::${variantIdent}`
        : safeParams.length === 0
          ? `PageState::${variantIdent}(_)`
          : `PageState::${variantIdent} { .. }`;
    col.viewArms.push(`            ${pat} => ${wrapExpr},`);
    if (devtoolsManifest) {
      const routeEntry = devtoolsManifest.routes[pageIdx];
      const pattern = routeEntry?.pattern ?? "/";
      const layoutExpr =
        routeEntry && routeEntry.layoutIds.length > 0
          ? `vec![${routeEntry.layoutIds.map((id) => `${JSON.stringify(id)}.to_string()`).join(", ")}]`
          : "Vec::new()";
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
      col.devtoolsRouteMetaArms.push(
        `            ${wildcardPat} => (Some(${JSON.stringify(pattern)}.to_string()), ${layoutExpr}, ${slotExpr}),`,
      );
    }

    if (col.hasAnyShortcuts) {
      const armBody: string[] = [];
      let needsPageParams = false;

      const emitPageOwnChecks = (indent: string): string[] => {
        if (unit.shortcutCheckLines.length === 0) return [];
        const lines: string[] = [];
        if (pageParamsType) {
          lines.push(
            `${indent}let params = ${pageParamsType} { ${formatOwnedParamFields(safeParams)} };`,
          );
        }
        lines.push(...reindentShortcutLines(unit.shortcutCheckLines, indent));
        return lines;
      };

      const hasErrorShortcuts = Boolean(errMeta && errMeta.shortcutCheckLines.length > 0);
      const hasLoadingShortcuts = Boolean(loadMeta && loadMeta.shortcutCheckLines.length > 0);
      const hasPageShortcuts = unit.shortcutCheckLines.length > 0;

      const guardPrefix =
        errMeta && !hasErrorShortcuts ? "router.error().is_none()" : undefined;
      const withGuard = (cond?: string): string | undefined =>
        guardPrefix && cond ? `${guardPrefix} && ${cond}` : (guardPrefix ?? cond);

      const branches: Array<{ cond?: string; build: (indent: string) => string[] }> = [];
      if (hasErrorShortcuts && errMeta) {
        if (errMeta.paramsType) needsPageParams = true;
        branches.push({
          cond: "router.error().is_some()",
          build: (indent) => emitBoundaryOwnShortcutLines(errMeta, "owned", indent),
        });
      }
      if (hasLoadingShortcuts && loadMeta) {
        if (loadMeta.paramsType) needsPageParams = true;
        branches.push({
          cond: withGuard("router.is_loading()"),
          build: (indent) => emitBoundaryOwnShortcutLines(loadMeta, "owned", indent),
        });
      }
      if (hasPageShortcuts) {
        const pageCond = loadMeta
          ? hasLoadingShortcuts
            ? guardPrefix
            : withGuard("!router.is_loading()")
          : guardPrefix;
        branches.push({
          cond: pageCond,
          build: (indent) => emitPageOwnChecks(indent),
        });
      }

      if (branches.length === 1 && !branches[0]!.cond) {
        armBody.push(...branches[0]!.build("                "));
      } else if (branches.length > 0) {
        for (let idx = 0; idx < branches.length; idx++) {
          const branch = branches[idx]!;
          if (idx === 0) {
            armBody.push(`                if ${branch.cond} {`);
          } else if (branch.cond) {
            armBody.push(`                } else if ${branch.cond} {`);
          } else {
            armBody.push("                } else {");
          }
          armBody.push(...branch.build("                    "));
        }
        armBody.push("                }");
      }

      for (const layoutIdx of page.layoutIndices) {
        if (col.layoutShortcutHelpers[layoutIdx] && tree.layouts[layoutIdx]!.params.length > 0) {
          needsPageParams = true;
        }
      }
      armBody.push(
        ...emitLayoutChainShortcutLines(page.layoutIndices, "owned", "                "),
      );

      if (armBody.length > 0) {
        const matchPat = hasPageShortcuts || needsPageParams ? pat : wildcardPat;
        col.shortcutMatchArms.push(
          [`            ${matchPat} => {`, ...armBody, "            }"].join("\n"),
        );
      }
    }

    if (page.ir.window_title && page.ir.window_title.length > 0) {
      const titleRaw = emitOwnedTextChildren(page.ir.window_title, "Text", {
        ...(unit.isCombined ? { dataReceiver: "state.data", uiReceiver: "state.ui" } : {}),
        mode: { kind: "routed_page", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      const titleStrExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
      const paramBind = pageParamsType
        ? `let params = ${pageParamsType} { ${formatOwnedParamFields(safeParams)} }; `
        : "";
      col.titleArms.push(`            ${pat} => { ${paramBind}${titleStrExpr} }`);
    }
  }

  const initialPage = tree.pages[0]!;
  const initialPageVariant = assertIdent(initialPage.variantName, "route variant");
  const initialPageParams = safeParamNames(initialPage.params);
  const initialUrl = emitInitialUrl(initialPage.segments);
  const initialFallbackRoute =
    initialPageParams.length === 0
      ? `Route::${initialPageVariant}`
      : `Route::${initialPageVariant} { ${initialPageParams.map((p) => `${p}: String::new()`).join(", ")} }`;

  const initThemePref =
    defaultTheme === "light"
      ? "ThemePreference::Light"
      : defaultTheme === "system"
        ? "ThemePreference::System"
        : "ThemePreference::Dark";
  const initThemeMode = defaultTheme === "light" ? "ThemeMode::Light" : "ThemeMode::Dark";

  const hasExhaustiveTitleArms = col.titleArms.length === tree.pages.length;
  const defaultTitleExpr =
    windowTitle !== undefined
      ? `${escapeRustString(windowTitle)}.to_string()`
      : (col.defaultTitleExpr ?? '"Draki Web App".to_string()');

  const slotStateFields = slotMeta.map((s) => `    pub ${s.fieldName}: ${s.enumName},`);
  const slotInitFields = slotMeta.map(
    (s) => `            ${s.fieldName}: ${s.enumName}::from_pathname(pathname),`,
  );
  const slotMountExprs = slotMeta.map((s) => `self.${s.fieldName}.on_mount(pathname)`);
  const slotSyncExprs = slotMeta.map((s) => `self.${s.fieldName}.sync_for_pathname(pathname)`);

  const svgConsts = emitSvgPoolConstants(col.svgPool);
  const imageConsts = emitImagePoolConstants(col.imagePool);
  const lottieConsts = emitLottiePoolConstants(col.lottiePool);
  const motionCurveConsts = emitMotionCurveConstants(col.motionCurves);
  const motionTrackConsts = emitMotionTrackConstants(col.motionTracks);
  const assetConsts = [
    ...svgConsts,
    ...imageConsts,
    ...lottieConsts,
    ...motionCurveConsts,
    ...motionTrackConsts,
  ];

  return [
    "// @generated by @draki/web-core (Web / DOM / WASM) — DO NOT EDIT.",
    "",
    "#[allow(unused_imports)]",
    "pub use draki_web_core::draki_runtime::{",
    "    AppCommand, AppHandle, AppLifecycle, BootContext, DEFAULT_MAX_REDIRECT_HOPS, DrakiPlugin,",
    "    DrakiRoute, DummySystemEventListener, GuardDecision, HostWindowConfig, Location,",
    "    NavigationResult, PluginError, PluginEvent, RouteEvent, RouteGuard, Router, RouterMessage,",
    "    SystemEvent, SystemEventListener, TargetPlatform, ThemeContext, ThemeMessage, ThemeMode,",
    "    ThemePreference, WindowCommand, WindowHandleRef,",
    "};",
    "#[allow(unused_imports)]",
    "pub use draki_web_core::{",
    "    DEFAULT_WEB_EVENT_CAPACITY, DummyWebEventListener, WEB_ENGINE_NAME, WebApp, WebAppBuilder,",
    "    WebAppConfig, WebApplication, WebController, WebEffect, WebError, WebEvent, WebEventListener,",
    "    WebNode, WebTestDriver,",
    "};",
    ...(devtools && devtoolsManifestJson !== undefined
      ? [
          "",
          "#[allow(dead_code)]",
          `pub const DRAKI_DEVTOOLS_MANIFEST_JSON: &str = ${escapeRustString(devtoolsManifestJson)};`,
        ]
      : []),
    "",
    ...emitWebEffectRuntime(),
    ...(assetConsts.length > 0 ? ["", ...assetConsts] : []),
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
    "        let __draki_trimmed = pathname.trim_matches('/');",
    "        let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() { Vec::new() } else { __draki_trimmed.split('/').collect() };",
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
    "    Batch(Vec<AppMessage>),",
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
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(col.layoutMountExprs.length > 0
      ? [`        draki_web_core::WebEffect::Batch(vec![${col.layoutMountExprs.join(", ")}])`]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "}",
    "",
    "#[derive(Debug, Default)]",
    "pub struct BoundaryStates {",
    ...col.boundaryStateFields,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl BoundaryStates {",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(col.boundaryMountExprs.length > 0
      ? [`        draki_web_core::WebEffect::Batch(vec![${col.boundaryMountExprs.join(", ")}])`]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "}",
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
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(slotMountExprs.length > 0
      ? [`        draki_web_core::WebEffect::Batch(vec![${slotMountExprs.join(", ")}])`]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "    pub fn sync_for_pathname(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(slotSyncExprs.length > 0
      ? [`        draki_web_core::WebEffect::Batch(vec![${slotSyncExprs.join(", ")}])`]
      : ["        draki_web_core::WebEffect::None"]),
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
    "    #[allow(unused_variables, unreachable_patterns, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(col.pageMountArms.length > 0
      ? ["        match self {", ...col.pageMountArms, "            _ => draki_web_core::WebEffect::None,", "        }"]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_resolve_initial_location(",
    "    requested: Location,",
    "    fallback: Location,",
    "    guards: &[std::sync::Arc<dyn RouteGuard>],",
    "    max_redirect_hops: usize,",
    ") -> Location {",
    "    if guards.is_empty() {",
    "        return requested;",
    "    }",
    "    let origin = fallback.clone();",
    "    let mut target = requested;",
    "    let mut hops: usize = 0;",
    "    'resolve: loop {",
    "        for guard in guards {",
    "            match guard.before_navigate(&origin, &target) {",
    "                GuardDecision::Allow => {}",
    "                GuardDecision::Block(_) => {",
    "                    return fallback;",
    "                }",
    "                GuardDecision::Redirect(next) => {",
    "                    hops += 1;",
    "                    if hops > max_redirect_hops {",
    "                        return fallback;",
    "                    }",
    "                    target = Location::parse(&next.to_url());",
    "                    continue 'resolve;",
    "                }",
    "            }",
    "        }",
    "        return target;",
    "    }",
    "}",
    "",
    "/// Headless-testable Web application state (router, theme, layouts, boundaries, slots, active page).",
    "#[derive(Debug)]",
    "pub struct AppState {",
    "    pub router: Router,",
    "    pub theme_pref: ThemePreference,",
    "    pub theme_mode: ThemeMode,",
    "    last_system_theme: Option<ThemeMode>,",
    "    pub layouts: LayoutStates,",
    "    pub boundaries: BoundaryStates,",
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
    "    pub fn new() -> (Self, draki_web_core::WebEffect<AppMessage>) {",
    `        Self::new_with_url(${escapeRustString(initialUrl)})`,
    "    }",
    "",
    "    pub fn new_with_url(url: &str) -> (Self, draki_web_core::WebEffect<AppMessage>) {",
    "        Self::new_with_router_config(url, Vec::new(), None)",
    "    }",
    "",
    "    pub fn new_with_router_config(",
    "        url: &str,",
    "        guards: Vec<std::sync::Arc<dyn RouteGuard>>,",
    "        max_redirect_hops: Option<usize>,",
    "    ) -> (Self, draki_web_core::WebEffect<AppMessage>) {",
    "        let max_hops = max_redirect_hops.unwrap_or(DEFAULT_MAX_REDIRECT_HOPS);",
    "        let resolved = __draki_resolve_initial_location(",
    "            Location::parse(url),",
    `            Location::parse(${escapeRustString(initialUrl)}),`,
    "            &guards,",
    "            max_hops,",
    "        );",
    "        let mut router = Router::new(resolved).with_max_redirect_hops(max_hops);",
    "        for guard in guards {",
    "            router.add_guard(guard);",
    "        }",
    "        let matched_route = router.current_route::<Route>();",
    `        let initial_route = matched_route.clone().unwrap_or(${initialFallbackRoute});`,
    "        let pathname = router.pathname().to_string();",
    "        let mut layouts = LayoutStates::default();",
    "        let mut boundaries = BoundaryStates::default();",
    "        let mut slots = ParallelSlotStates::from_pathname(&pathname);",
    "        let mut page = PageState::from_route(&initial_route);",
    "        let page_fx = if matched_route.is_some() {",
    "            page.on_mount(&pathname)",
    "        } else {",
    "            draki_web_core::WebEffect::None",
    "        };",
    "        let effect = draki_web_core::WebEffect::Batch(vec![",
    "            layouts.on_mount(&pathname),",
    "            boundaries.on_mount(&pathname),",
    "            slots.on_mount(&pathname),",
    "            page_fx,",
    "        ]);",
    "        let state = Self {",
    "            router,",
    `            theme_pref: ${initThemePref},`,
    `            theme_mode: ${initThemeMode},`,
    "            last_system_theme: None,",
    "            layouts,",
    "            boundaries,",
    "            slots,",
    "            page,",
    "        };",
    "        (state, effect)",
    "    }",
    "",
    "    pub fn add_guard(&mut self, guard: std::sync::Arc<dyn RouteGuard>) {",
    "        self.router.add_guard(guard);",
    "    }",
    "",
    "    pub fn sync_system_theme(&mut self, mode: ThemeMode) {",
    "        self.last_system_theme = Some(mode);",
    "        if matches!(self.theme_pref, ThemePreference::System) {",
    "            self.theme_mode = mode;",
    "        }",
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
          ...(col.layoutShortcutHelperDefs.length > 0 ? [""] : []),
          "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
          "    fn match_not_found_shortcut(",
          "        &self,",
          "        event: draki_web_core::draki_runtime::shortcut::ShortcutKeyEvent,",
          "        focused_in_input: bool,",
          "    ) -> Option<AppMessage> {",
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          ...notFoundShortcutBody,
          "    }",
          "",
          "    #[allow(unused_variables, unreachable_patterns, clippy::needless_borrows_for_generic_args, clippy::single_match, clippy::collapsible_match, clippy::collapsible_if)]",
          "    pub fn match_shortcut(",
          "        &self,",
          "        event: draki_web_core::draki_runtime::shortcut::ShortcutKeyEvent,",
          "        focused_in_input: bool,",
          "    ) -> Option<AppMessage> {",
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          "        if router.current_route::<Route>().is_some() {",
          "            match &self.page {",
          ...col.shortcutMatchArms,
          "                _ => {}",
          "            }",
          "        } else if let Some(msg) = self.match_not_found_shortcut(event, focused_in_input) {",
          "            return Some(msg);",
          "        }",
          "        None",
          "    }",
        ]
      : [
          "",
          "    pub fn match_shortcut(",
          "        &self,",
          "        _event: draki_web_core::draki_runtime::shortcut::ShortcutKeyEvent,",
          "        _focused_in_input: bool,",
          "    ) -> Option<AppMessage> {",
          "        None",
          "    }",
        ]),
    "",
    "    #[allow(unused_variables)]",
    "    pub fn title(&self) -> String {",
    "        let router = &self.router;",
    "        let theme_mode = self.theme_context();",
    ...(col.titleArms.length > 0
      ? [
          "        if router.current_route::<Route>().is_none() {",
          `            return ${defaultTitleExpr};`,
          "        }",
          "        match &self.page {",
          ...col.titleArms,
          ...(hasExhaustiveTitleArms ? [] : [`            _ => ${defaultTitleExpr},`]),
          "        }",
        ]
      : [`        ${defaultTitleExpr}`]),
    "    }",
    "",
    "    fn sync_route(&mut self) -> draki_web_core::WebEffect<AppMessage> {",
    "        let pathname = self.router.pathname().to_string();",
    "        let slot_fx = self.slots.sync_for_pathname(&pathname);",
    "        let page_fx = if let Some(route) = self.router.current_route::<Route>() {",
    "            self.page = PageState::from_route(&route);",
    "            self.page.on_mount(&pathname)",
    "        } else {",
    "            draki_web_core::WebEffect::None",
    "        };",
    "        draki_web_core::WebEffect::Batch(vec![slot_fx, page_fx])",
    "    }",
    "",
    "    /// Applies a message to pure state and returns any deferred Web effect.",
    "    #[allow(clippy::unit_arg)]",
    "    pub fn apply(&mut self, msg: AppMessage) -> draki_web_core::WebEffect<AppMessage> {",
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
    "                if changed && self.router.pathname() != prev_pathname { self.sync_route() } else { draki_web_core::WebEffect::None }",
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
    "                        if let Some(sys) = self.last_system_theme {",
    "                            self.theme_mode = sys;",
    "                        }",
    "                    }",
    "                }",
    "                draki_web_core::WebEffect::None",
    "            }",
    "            AppMessage::HostCommand(cmd) => match cmd {",
    "                AppCommand::Navigate(loc) => self.apply(AppMessage::Router(RouterMessage::Push(loc))),",
    "                AppCommand::Replace(loc) => self.apply(AppMessage::Router(RouterMessage::Replace(loc))),",
    "                AppCommand::Back => self.apply(AppMessage::Router(RouterMessage::Back)),",
    "                AppCommand::Forward => self.apply(AppMessage::Router(RouterMessage::Forward)),",
    "                AppCommand::Theme(theme_msg) => self.apply(AppMessage::Theme(theme_msg)),",
    "                AppCommand::Plugin(_) | AppCommand::Window(_) | AppCommand::Exit => draki_web_core::WebEffect::None,",
    "            },",
    "            AppMessage::Batch(msgs) => {",
    "                let mut effects = Vec::new();",
    "                for m in msgs {",
    "                    let fx = self.apply(m);",
    "                    if !matches!(fx, draki_web_core::WebEffect::None) {",
    "                        effects.push(fx);",
    "                    }",
    "                }",
    "                match effects.len() {",
    "                    0 => draki_web_core::WebEffect::None,",
    "                    1 => effects.into_iter().next().unwrap_or(draki_web_core::WebEffect::None),",
    "                    _ => draki_web_core::WebEffect::Batch(effects),",
    "                }",
    "            }",
    "            AppMessage::Noop => draki_web_core::WebEffect::None,",
    ...col.updateArms,
    "        }",
    "    }",
    "}",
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
    "type WebBuilderStep = Box<dyn FnOnce(draki_web_core::WebAppBuilder<App>) -> draki_web_core::WebAppBuilder<App>>;",
    "",
    "/// Fluent Web application builder configuring route guards, lifecycle hooks, plugins, and DOM options.",
    "pub struct AppBuilder {",
    "    app_name: Option<String>,",
    "    app_id: Option<String>,",
    "    title_override: Option<String>,",
    "    mount_selector: String,",
    "    use_hash_routing: bool,",
    "    sync_browser_history: bool,",
    "    sync_system_theme: bool,",
    "    target_platform: Option<TargetPlatform>,",
    "    initial_url: Option<String>,",
    "    guards: Vec<std::sync::Arc<dyn RouteGuard>>,",
    "    max_redirect_hops: Option<usize>,",
    "    steps: Vec<WebBuilderStep>,",
    "}",
    "",
    "impl Default for AppBuilder {",
    "    fn default() -> Self {",
    "        Self {",
    "            app_name: None,",
    "            app_id: None,",
    `            title_override: ${windowTitle !== undefined ? `Some(${escapeRustString(windowTitle)}.to_string())` : "None"},`,
    `            mount_selector: ${escapeRustString(mountSelector)}.to_string(),`,
    `            use_hash_routing: ${useHashRouting},`,
    `            sync_browser_history: ${syncBrowserHistory},`,
    `            sync_system_theme: ${syncSystemTheme},`,
    "            target_platform: None,",
    "            initial_url: None,",
    "            guards: Vec::new(),",
    "            max_redirect_hops: None,",
    "            steps: Vec::new(),",
    "        }",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "impl AppBuilder {",
    "    pub fn app_identity(mut self, name: impl Into<String>, app_id: impl Into<String>) -> Self {",
    "        self.app_name = Some(name.into());",
    "        self.app_id = Some(app_id.into());",
    "        self",
    "    }",
    "",
    "    pub fn app_name(mut self, name: impl Into<String>) -> Self {",
    "        self.app_name = Some(name.into());",
    "        self",
    "    }",
    "",
    "    pub fn app_id(mut self, id: impl Into<String>) -> Self {",
    "        self.app_id = Some(id.into());",
    "        self",
    "    }",
    "",
    "    pub fn title(mut self, title: impl Into<String>) -> Self {",
    "        self.title_override = Some(title.into());",
    "        self",
    "    }",
    "",
    "    pub fn window(mut self, host: HostWindowConfig) -> Self {",
    "        if let Some(title) = host.title {",
    "            self.title_override = Some(title);",
    "        }",
    "        self",
    "    }",
    "",
    "    pub fn mount_selector(mut self, selector: impl Into<String>) -> Self {",
    "        self.mount_selector = selector.into();",
    "        self",
    "    }",
    "",
    "    pub fn use_hash_routing(mut self, enabled: bool) -> Self {",
    "        self.use_hash_routing = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn sync_browser_history(mut self, enabled: bool) -> Self {",
    "        self.sync_browser_history = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn sync_system_theme(mut self, enabled: bool) -> Self {",
    "        self.sync_system_theme = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn target_platform(mut self, target: TargetPlatform) -> Self {",
    "        self.target_platform = Some(target);",
    "        self",
    "    }",
    "",
    "    pub fn initial_url(mut self, url: impl Into<String>) -> Self {",
    "        self.initial_url = Some(url.into());",
    "        self",
    "    }",
    "",
    "    pub fn guard<G: RouteGuard + 'static>(mut self, guard: G) -> Self {",
    "        self.guards.push(std::sync::Arc::new(guard));",
    "        self",
    "    }",
    "",
    "    pub fn add_guard(mut self, guard: std::sync::Arc<dyn RouteGuard>) -> Self {",
    "        self.guards.push(guard);",
    "        self",
    "    }",
    "",
    "    pub fn max_redirect_hops(mut self, max_hops: usize) -> Self {",
    "        self.max_redirect_hops = Some(max_hops);",
    "        self",
    "    }",
    "",
    "    pub fn plugin<P: DrakiPlugin>(mut self, plugin: P) -> Self {",
    "        self.steps.push(Box::new(move |b| b.plugin(plugin)));",
    "        self",
    "    }",
    "",
    "    pub fn plugin_if_supported<P: DrakiPlugin>(mut self, plugin: P) -> Self {",
    "        self.steps.push(Box::new(move |b| b.plugin_if_supported(plugin)));",
    "        self",
    "    }",
    "",
    "    pub fn on_boot<F>(mut self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext) -> Result<(), PluginError> + Send + 'static,",
    "    {",
    "        self.steps.push(Box::new(move |b| b.on_boot(hook)));",
    "        self",
    "    }",
    "",
    "    pub fn on_window_ready<F>(mut self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext, &WindowHandleRef<'_>) -> Result<(), PluginError> + Send + 'static,",
    "    {",
    "        self.steps.push(Box::new(move |b| b.on_window_ready(hook)));",
    "        self",
    "    }",
    "",
    "    pub fn on_event<F>(mut self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext, &SystemEvent) + Send + 'static,",
    "    {",
    "        self.steps.push(Box::new(move |b| b.on_event(hook)));",
    "        self",
    "    }",
    "",
    "    pub fn on_shutdown<F>(mut self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext) + Send + 'static,",
    "    {",
    "        self.steps.push(Box::new(move |b| b.on_shutdown(hook)));",
    "        self",
    "    }",
    "",
    "    pub fn add_system_listener(mut self, listener: std::sync::Arc<dyn SystemEventListener>) -> Self {",
    "        self.steps.push(Box::new(move |b| b.add_system_listener(listener)));",
    "        self",
    "    }",
    "",
    "    pub fn add_web_listener(mut self, listener: std::sync::Arc<dyn WebEventListener>) -> Self {",
    "        self.steps.push(Box::new(move |b| b.add_web_listener(listener)));",
    "        self",
    "    }",
    "",
    "    fn into_web_builder(self, default_target: Option<TargetPlatform>) -> draki_web_core::WebAppBuilder<App> {",
    `        let initial_url = self.initial_url.as_deref().unwrap_or(${escapeRustString(initialUrl)});`,
    "        let mut app = App::new_with_router_config(initial_url, self.guards, self.max_redirect_hops);",
    "        app.title_override = self.title_override.clone();",
    "        let mut builder = draki_web_core::WebAppBuilder::new(app);",
    "        if self.app_name.is_some() || self.app_id.is_some() {",
    "            builder = builder.app_identity(",
    '                self.app_name.unwrap_or_else(|| "Draki Web App".to_string()),',
    '                self.app_id.unwrap_or_else(|| "dev.draki.web".to_string()),',
    "            );",
    "        }",
    "        if let Some(target) = self.target_platform.or(default_target) {",
    "            builder = builder.target_platform(target);",
    "        }",
    "        if let Some(title) = self.title_override {",
    "            builder = builder.title(title);",
    "        }",
    "        builder = builder",
    "            .mount_selector(self.mount_selector)",
    "            .use_hash_routing(self.use_hash_routing)",
    "            .sync_browser_history(self.sync_browser_history)",
    "            .sync_system_theme(self.sync_system_theme);",
    "        for step in self.steps {",
    "            builder = step(builder);",
    "        }",
    "        builder",
    "    }",
    "",
    "    pub fn build(self) -> Result<draki_web_core::WebApp<App>, draki_web_core::WebError> {",
    "        self.into_web_builder(None).build()",
    "    }",
    "",
    "    pub fn run(self) -> Result<(), draki_web_core::WebError> {",
    "        self.into_web_builder(None).run()",
    "    }",
    "",
    "    pub fn into_driver(self) -> Result<draki_web_core::WebTestDriver<App>, draki_web_core::WebError> {",
    "        self.into_web_builder(Some(TargetPlatform::Wasm)).into_driver()",
    "    }",
    "}",
    "",
    "/// Web / DOM / WASM root application hosting [`AppState`].",
    "pub struct App {",
    "    pub state: AppState,",
    "    title_override: Option<String>,",
    "    mount_effect: Option<draki_web_core::WebEffect<AppMessage>>,",
    "}",
    "",
    "impl Default for App {",
    "    fn default() -> Self {",
    "        Self::new()",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "impl App {",
    "    pub fn new() -> Self {",
    "        let (state, effect) = AppState::new();",
    "        Self {",
    "            state,",
    "            title_override: None,",
    "            mount_effect: Some(effect),",
    "        }",
    "    }",
    "",
    "    pub fn new_with_url(url: &str) -> Self {",
    "        let (state, effect) = AppState::new_with_url(url);",
    "        Self {",
    "            state,",
    "            title_override: None,",
    "            mount_effect: Some(effect),",
    "        }",
    "    }",
    "",
    "    pub fn new_with_router_config(",
    "        url: &str,",
    "        guards: Vec<std::sync::Arc<dyn RouteGuard>>,",
    "        max_redirect_hops: Option<usize>,",
    "    ) -> Self {",
    "        let (state, effect) = AppState::new_with_router_config(url, guards, max_redirect_hops);",
    "        Self {",
    "            state,",
    "            title_override: None,",
    "            mount_effect: Some(effect),",
    "        }",
    "    }",
    ...(devtools
      ? [
          "",
          "    pub fn devtools_manifest_json() -> &'static str {",
          "        DRAKI_DEVTOOLS_MANIFEST_JSON",
          "    }",
        ]
      : []),
    "",
    "    pub fn builder() -> AppBuilder {",
    "        AppBuilder::default()",
    "    }",
    "",
    "    pub fn run() -> Result<(), draki_web_core::WebError> {",
    "        Self::builder().run()",
    "    }",
    "",
    "    pub fn into_driver() -> Result<draki_web_core::WebTestDriver<Self>, draki_web_core::WebError> {",
    "        Self::builder().into_driver()",
    "    }",
    "",
    "    pub fn test_driver() -> Result<draki_web_core::WebTestDriver<Self>, draki_web_core::WebError> {",
    "        Self::into_driver()",
    "    }",
    "",
    "    #[allow(unused_variables)]",
    "    fn render_not_found(&self, theme_ctx: ThemeContext) -> draki_web_core::WebNode<AppMessage> {",
    "        let router = &self.state.router;",
    "        let layouts = &self.state.layouts;",
    "        let boundaries = &self.state.boundaries;",
    "        let slots = &self.state.slots;",
    "        let _ = (layouts, boundaries, slots);",
    ...notFoundRenderBody,
    "    }",
    "}",
    "",
    "impl draki_web_core::WebApplication for App {",
    "    type Message = AppMessage;",
    "",
    "    fn title(&self) -> String {",
    "        self.title_override.clone().unwrap_or_else(|| self.state.title())",
    "    }",
    "",
    "    fn on_mount(&mut self) -> draki_web_core::WebEffect<AppMessage> {",
    "        self.mount_effect.take().unwrap_or(draki_web_core::WebEffect::None)",
    "    }",
    "",
    "    fn theme_mode(&self) -> ThemeMode {",
    "        self.state.theme_mode",
    "    }",
    "",
    "    fn theme_preference(&self) -> ThemePreference {",
    "        self.state.theme_pref",
    "    }",
    ...(devtools
      ? [
          "",
          "    fn devtools_manifest_json(&self) -> Option<&'static str> {",
          "        Some(DRAKI_DEVTOOLS_MANIFEST_JSON)",
          "    }",
          "",
          "    fn devtools_router(&self) -> Option<&Router> {",
          "        Some(&self.state.router)",
          "    }",
          "",
          "    fn devtools_route_meta(&self) -> (Option<String>, Vec<String>, Vec<String>) {",
          "        if self.state.router.current_route::<Route>().is_none() {",
          "            return (None, Vec::new(), Vec::new());",
          "        }",
          "        match &self.state.page {",
          ...col.devtoolsRouteMetaArms,
          "        }",
          "    }",
          "",
          "    fn devtools_state_debug(&self) -> (String, String, String) {",
          "        (",
          '            format!("{:#?}", self.state.page),',
          '            format!("{:#?}", self.state.layouts),',
          '            format!("{:#?}", self.state.slots),',
          "        )",
          "    }",
          "",
          "    fn on_devtools_router(&mut self, msg: RouterMessage) -> draki_web_core::WebEffect<AppMessage> {",
          "        self.state.apply(AppMessage::Router(msg))",
          "    }",
        ]
      : []),
    "",
    "    fn sync_system_theme(&mut self, mode: ThemeMode) -> draki_web_core::WebEffect<AppMessage> {",
    "        self.state.sync_system_theme(mode);",
    "        draki_web_core::WebEffect::None",
    "    }",
    "",
    "    fn pathname(&self) -> Option<&str> {",
    "        Some(self.state.router.pathname())",
    "    }",
    "",
    "    fn current_url(&self) -> Option<String> {",
    "        Some(self.state.router.current().to_url())",
    "    }",
    "",
    "    fn on_shortcut_key(",
    "        &mut self,",
    "        event: draki_web_core::draki_runtime::shortcut::ShortcutKeyEvent,",
    "        focused_in_input: bool,",
    "    ) -> Option<draki_web_core::WebEffect<AppMessage>> {",
    "        self.state",
    "            .match_shortcut(event, focused_in_input)",
    "            .map(draki_web_core::WebEffect::Message)",
    "    }",
    "",
    "    fn update(&mut self, msg: AppMessage) -> draki_web_core::WebEffect<AppMessage> {",
    "        self.state.apply(msg)",
    "    }",
    "",
    "    fn on_host_command(&mut self, cmd: AppCommand) -> draki_web_core::WebEffect<AppMessage> {",
    "        match cmd {",
    "            AppCommand::Window(WindowCommand::SetTitle(title)) => {",
    "                self.title_override = Some(title);",
    "                draki_web_core::WebEffect::None",
    "            }",
    "            other => self.state.apply(AppMessage::HostCommand(other)),",
    "        }",
    "    }",
    "",
    "    fn view(&self) -> draki_web_core::WebNode<AppMessage> {",
    "        let theme_ctx = self.state.theme_context();",
    "        let router = &self.state.router;",
    "        if router.current_route::<Route>().is_none() {",
    "            return self.render_not_found(theme_ctx);",
    "        }",
    "        let layouts = &self.state.layouts;",
    "        let boundaries = &self.state.boundaries;",
    "        let slots = &self.state.slots;",
    "        let _ = (layouts, boundaries, slots);",
    "        match &self.state.page {",
    ...col.viewArms,
    "        }",
    "    }",
    "}",
    "",
    ...slotMeta.flatMap((s) => (s.shortcutMatcherDef ? [s.shortcutMatcherDef, ""] : [])),
    ...slotMeta.map((s) => s.renderFnDef),
    "",
    ...col.viewFns,
    "",
  ].join("\n");
}
