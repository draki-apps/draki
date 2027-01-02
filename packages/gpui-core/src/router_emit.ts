import { relative } from "node:path";
import {
  escapeFormatLiteral,
  StaticEvalError,
  assignDebugNodeIds,
  collectDevToolsCodeMap,
  comparePrefixSpecificity,
  compareRouteSpecificity,
  escapeRustString,
  formatRoutePattern,
  formatRustBuildIdLiteral,
  isCatchAllSegment,
  resolveInlineAssetMaxBytes,
  shouldExternalizeAsset,
  toPascalCase,
  isFsSegmentPrefix,
  isParamSegment,
  isSegmentPrefix,
  type AppIrTree,
  type DevToolsCodeMap,
  type DrakiWindowConfig,
  type IrChild,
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
  GpuiViewOutliner,
  OUTLINE_ROOT_THRESHOLD,
  SHORTCUT_OUTLINE_CHUNK_SIZE,
  SHORTCUT_OUTLINE_THRESHOLD,
  ViewIdCounter,
  collectReferencedFontAssets,
  createViewHoistPool,
  emitGpuiCompactDevToolsHelpers,
  emitGpuiNode,
  emitGpuiOutlineClosureHelper,
  emitImagePoolConstants,
  emitLottiePoolConstants,
  emitOwnedTextChildren,
  emitSvgPoolConstants,
  estimateIrNodeWeight,
  shouldBoxStateUnit,
  type OutlinerParamSpec,
} from "./emit.ts";
import type { ViewHoistPool } from "./emit/hoist.ts";
import { assertIdent } from "./emit/primitives.ts";
import {
  AutoMessageCollector,
  emitAutoStateModule,
  emitGpuiEffectRuntime,
} from "./state_emit.ts";
import {
  emitGpuiMotionCurveConstants,
  emitGpuiMotionTrackConstants,
} from "./motion_emit.ts";
import {
  emitGpuiShortcutBindingConst,
  emitGpuiUnitShortcutCaptureChecks,
  emitGpuiUnitShortcutCheckBlocks,
} from "./shortcuts_emit.ts";
import { GpuiStylePool } from "./style_dedup.ts";
import { emitDynamicHexColorHelper, emitDynamicTransformHelper } from "./style_emit.ts";

function toPosixPath(p: string): string {
  return p.replace(/\\/g, "/");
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

function opsIncludeWidgetBlur(ops: readonly { op: string }[]): boolean {
  return ops.some((op) => op.op === "widget_blur");
}

function irValueHasWidgetBlur(val: IrValue): boolean {
  if (val.kind === "local_action") return opsIncludeWidgetBlur(val.ops);
  if (val.kind === "combined_action") {
    return val.actions.some(
      (action) => action.kind === "local_action" && opsIncludeWidgetBlur(action.ops),
    );
  }
  if (val.kind === "node") return irNodeHasWidgetBlur(val.node);
  if (val.kind === "table_spec") {
    return val.columns.some(
      (col) =>
        (col.header_node ? irNodeHasWidgetBlur(col.header_node) : false) ||
        (col.cell ? irNodeHasWidgetBlur(col.cell) : false) ||
        (col.static_cells ? col.static_cells.some((cell) => irNodeHasWidgetBlur(cell)) : false),
    );
  }
  if (val.kind === "pane_grid_spec") {
    return val.panes.some((pane) => irNodeHasWidgetBlur(pane.body));
  }
  return false;
}

function shortcutActionHasWidgetBlur(action: IrShortcutDecl["action"]): boolean {
  if (action.kind === "local_action") return opsIncludeWidgetBlur(action.ops);
  if (action.kind === "combined_action") {
    return action.actions.some(
      (inner) => inner.kind === "local_action" && opsIncludeWidgetBlur(inner.ops),
    );
  }
  return false;
}

function irNodeHasWidgetBlur(node: IrNode): boolean {
  for (const val of Object.values(node.props)) {
    if (irValueHasWidgetBlur(val)) return true;
  }
  for (const child of node.children) {
    if (child.kind === "node" && irNodeHasWidgetBlur(child.node)) return true;
  }
  return false;
}

function documentHasWidgetBlur(doc: IrDocument): boolean {
  if (doc.shortcuts?.some((shortcut) => shortcutActionHasWidgetBlur(shortcut.action))) {
    return true;
  }
  return irNodeHasWidgetBlur(doc.root);
}

function appTreeHasWidgetBlur(tree: AppIrTree): boolean {
  const boundaries = [
    ...(tree.notFoundEntries ?? []),
    ...(tree.loadingEntries ?? []),
    ...(tree.errorEntries ?? []),
  ];
  return (
    tree.layouts.some((layout) => documentHasWidgetBlur(layout.ir)) ||
    tree.pages.some((page) => documentHasWidgetBlur(page.ir)) ||
    tree.parallelSlots.some(
      (slot) =>
        slot.pages.some((page) => documentHasWidgetBlur(page.ir)) ||
        (slot.fallback ? documentHasWidgetBlur(slot.fallback.ir) : false),
    ) ||
    boundaries.some((entry) => documentHasWidgetBlur(entry.ir))
  );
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
    assertIdent(last.name, "route param");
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
        assertIdent(seg.name, "route param");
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
      assertIdent(seg.name, "route param");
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
    assertIdent(last.name, "route param");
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
        checks.push(`__draki_segments[${i}] == ${JSON.stringify(seg.name)}`);
      } else {
        assertIdent(seg.name, "route param");
        checks.push(`!__draki_segments[${i}].is_empty()`);
        paramBindings.push(`let __draki_param_${seg.name} = __draki_segments[${i}];`);
      }
    }
    const tailSlice = prefixLen === 0 ? "__draki_segments" : `__draki_segments[${prefixLen}..]`;
    checks.push(`${tailSlice}.iter().all(|s| !s.is_empty())`);
    paramBindings.push(
      `let __draki_param_${last.name}_owned = ${tailSlice}.join("/");`,
      `let __draki_param_${last.name} = __draki_param_${last.name}_owned.as_str();`,
    );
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
      checks.push(`__draki_segments[${i}] == ${JSON.stringify(seg.name)}`);
    } else {
      assertIdent(seg.name, "route param");
      checks.push(`!__draki_segments[${i}].is_empty()`);
      paramBindings.push(`let __draki_param_${seg.name} = __draki_segments[${i}];`);
    }
  }
  return { cond: checks.join(" && "), paramBindings };
}

/**
 * Emits the zero-allocation `Route::is_known_pathname` body lines. Each page condition mirrors
 * {@link emitSegmentMatchCondition} exactly, but reads a fixed-size `[&str; N]` prefix buffer,
 * a segment count, and the index of the last empty segment instead of a collected `Vec<&str>`.
 */
function emitIsKnownPathnameFn(pages: readonly { segments: RouteSegment[] }[]): string[] {
  let bufLen = 0;
  const conds: string[] = [];
  for (const page of pages) {
    const segments = page.segments;
    const checks: string[] = [];
    const last = segments[segments.length - 1];
    if (last && isCatchAllSegment(last)) {
      const prefixLen = segments.length - 1;
      if (last.kind === "catch_all") {
        checks.push(`segment_count > ${prefixLen}`);
      } else if (prefixLen >= 1) {
        checks.push(prefixLen === 1 ? "segment_count > 0" : `segment_count >= ${prefixLen}`);
      }
      for (let i = 0; i < prefixLen; i++) {
        const seg = segments[i]!;
        checks.push(
          seg.kind === "static"
            ? `segments[${i}] == ${JSON.stringify(seg.name)}`
            : `!segments[${i}].is_empty()`,
        );
      }
      bufLen = Math.max(bufLen, prefixLen);
      checks.push(
        prefixLen === 0
          ? "last_empty.is_none()"
          : `last_empty.is_none_or(|i| i < ${prefixLen})`,
      );
    } else {
      checks.push(`segment_count == ${segments.length}`);
      for (let i = 0; i < segments.length; i++) {
        const seg = segments[i]!;
        checks.push(
          seg.kind === "static"
            ? `segments[${i}] == ${JSON.stringify(seg.name)}`
            : `!segments[${i}].is_empty()`,
        );
      }
      bufLen = Math.max(bufLen, segments.length);
    }
    const cond = checks.join(" && ");
    if (!conds.includes(cond)) conds.push(cond);
  }

  const joined = conds.join("\n");
  const needsSegments = joined.includes("segments[");
  const needsCount = joined.includes("segment_count");
  const needsLastEmpty = joined.includes("last_empty");
  const lines = ["    pub fn is_known_pathname(pathname: &str) -> bool {"];
  if (conds.length === 0) {
    lines.push("        let _ = pathname;", "        false", "    }");
    return lines;
  }
  lines.push("        let trimmed = pathname.trim_matches('/');");
  if (needsSegments || needsLastEmpty) {
    if (needsSegments) lines.push(`        let mut segments: [&str; ${bufLen}] = [""; ${bufLen}];`);
    if (needsCount) lines.push("        let mut segment_count = 0usize;");
    if (needsLastEmpty) lines.push("        let mut last_empty: Option<usize> = None;");
    lines.push(
      "        if !trimmed.is_empty() {",
      "            for (i, segment) in trimmed.split('/').enumerate() {",
    );
    if (needsSegments) {
      lines.push(`                if i < ${bufLen} {`, "                    segments[i] = segment;", "                }");
    }
    if (needsLastEmpty) {
      lines.push("                if segment.is_empty() {", "                    last_empty = Some(i);", "                }");
    }
    if (needsCount) lines.push("                segment_count = i + 1;");
    lines.push("            }", "        }");
  } else {
    lines.push(
      "        let segment_count = if trimmed.is_empty() { 0 } else { trimmed.split('/').count() };",
    );
  }
  for (let i = 0; i < conds.length - 1; i++) {
    lines.push(`        if ${conds[i]!} {`, "            return true;", "        }");
  }
  lines.push(`        ${conds[conds.length - 1]!}`, "    }");
  return lines;
}

function emitRouteToPathnameArm(
  page: Pick<PageIrEntry, "segments" | "variantName" | "params">,
): string {
  const variantIdent = assertIdent(page.variantName, "route variant");
  const safeParams = page.params.map((param) => assertIdent(param, "route param"));
  if (page.segments.length === 0) {
    return `            Route::${variantIdent} => "/".to_string(),`;
  }
  if (safeParams.length === 0) {
    const literalPath = "/" + page.segments.map((s) => s.name).join("/");
    return `            Route::${variantIdent} => ${JSON.stringify(literalPath)}.to_string(),`;
  }

  const last = page.segments[page.segments.length - 1]!;
  const bindings = safeParams.join(", ");

  if (isCatchAllSegment(last)) {
    const prefix = page.segments.slice(0, -1);
    const prefixParams = prefix.filter(isParamSegment).map((s) => s.name);
    const lastIdent = assertIdent(last.name, "route param");
    if (prefix.length === 0) {
      return `            Route::${variantIdent} { ${bindings} } => { let __draki_rest = ${lastIdent}.trim_matches('/'); if __draki_rest.is_empty() { "/".to_string() } else { format!("/{__draki_rest}") } }`;
    }
    if (prefixParams.length === 0) {
      const prefixLiteral = "/" + prefix.map((s) => s.name).join("/");
      const prefixFmt = escapeFormatLiteral(prefixLiteral);
      return `            Route::${variantIdent} { ${bindings} } => { let __draki_rest = ${lastIdent}.trim_matches('/'); if __draki_rest.is_empty() { ${JSON.stringify(prefixLiteral)}.to_string() } else { format!(${JSON.stringify(`${prefixFmt}/{}`)}, __draki_rest) } }`;
    }
    const prefixFmt =
      "/" + prefix.map((s) => (s.kind === "static" ? escapeFormatLiteral(s.name) : "{}")).join("/");
    const prefixArgs = prefixParams.map((name) => assertIdent(name, "route param")).join(", ");
    return `            Route::${variantIdent} { ${bindings} } => { let __draki_rest = ${lastIdent}.trim_matches('/'); if __draki_rest.is_empty() { format!(${JSON.stringify(prefixFmt)}, ${prefixArgs}) } else { format!(${JSON.stringify(`${prefixFmt}/{}`)}, ${prefixArgs}, __draki_rest) } }`;
  }

  const fmt =
    "/" + page.segments.map((s) => (s.kind === "static" ? escapeFormatLiteral(s.name) : "{}")).join("/");
  return `            Route::${variantIdent} { ${bindings} } => format!(${JSON.stringify(fmt)}, ${bindings}),`;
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

function extractStaticWindowTitle(children: readonly IrChild[] | undefined): string | undefined {
  if (!children || children.length === 0) return undefined;
  if (!children.every((c) => c.kind === "text")) return undefined;
  return children.map((c) => c.value).join("");
}

function formatDynamicStatePattern(
  allParams: readonly string[],
  neededParams: readonly string[],
): string {
  if (neededParams.length === 0) return "{ state, .. }";
  const bindings = neededParams.map((p) => `__param_${p}: __draki_param_${p}`).join(", ");
  return neededParams.length >= allParams.length
    ? `{ state, ${bindings} }`
    : `{ state, ${bindings}, .. }`;
}

function formatUpdateCallArgs(
  updateParams: readonly string[],
  updateNeedsPathname: boolean,
): string {
  const args = ["msg", ...updateParams.map((p) => `__draki_param_${p}.as_str()`)];
  if (updateNeedsPathname) args.push("self.router.pathname()");
  return args.join(", ");
}

function validateRouteParams(params: readonly string[]): void {
  for (const p of params) {
    assertIdent(p, "route param");
  }
}

function formatParamTupleType(count: number): string {
  return count === 1 ? "String" : `(${Array.from({ length: count }, () => "String").join(", ")})`;
}

function formatParamTupleExpr(exprs: readonly string[]): string {
  return exprs.length === 1 ? exprs[0]! : `(${exprs.join(", ")})`;
}

interface EmittedUnit {
  body: string;
  hoistPool: ViewHoistPool;
  outliner?: GpuiViewOutliner;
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
  shortcutCheckBlocks: string[][];
  shortcutCaptureCheckLines: string[];
}

interface EmittedLayoutShortcutHelper {
  fnName: string;
  captureFnName: string;
  paramsType?: string;
  params: readonly string[];
}

interface EmittedDynamicLayoutMeta {
  layoutIdx: number;
  fieldName: string;
  appMsgVariant: string;
  params: readonly string[];
  dynamicStateType: string;
  stateModName: string;
  stateType: string;
  hasNewConstructor: boolean;
  hasMsg: boolean;
  hasOnMount: boolean;
  boxState: boolean;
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
  layoutDynamicStateDefs: string[];
  dynamicLayoutMetas: EmittedDynamicLayoutMeta[];
  layoutStateFields: string[];
  layoutMountExprs: string[];
  layoutHasState: boolean[];
  layoutIsDynamicState: boolean[];
  boundaryStateFields: string[];
  boundaryMountExprs: string[];
  boundaryShortcutHelperDefs: string[];
  boundaryShortcutCaptureHelperDefs: string[];
  layoutShortcutHelpers: Array<EmittedLayoutShortcutHelper | undefined>;
  layoutShortcutHelperDefs: string[];
  layoutShortcutCaptureHelperDefs: string[];
  pageShortcutHelperDefs: string[];
  pageStateVariants: string[];
  fromRouteArms: string[];
  pageMountArms: string[];
  devtoolsRouteMetaArms: string[];
  shortcutMatchArms: string[];
  shortcutCaptureMatchArms: string[];
  updateArms: string[];
  viewArms: string[];
  titleArms: string[];
  defaultTitleExpr?: string;
  viewFns: string[];
  svgPool: Map<string, string>;
  imagePool: Map<string, string>;
  lottiePool: Map<string, string>;
  motionCurves: Map<string, string>;
  motionTracks: Map<string, string>;
  dynamicColorUsed: { value: boolean };
  dynamicTransformUsed: { value: boolean };
  stylePool: GpuiStylePool;
  needsOutlineClosureHelper: boolean;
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
  const uiStateModPath = combinedFields
    ? combinedFields.uiModName
    : isAutoState
      ? moduleName
      : undefined;
  const unitHasState = Boolean(contract || needsUiAutoModule);
  const unitHasParams = Boolean(routeParams && routeParams.length > 0);
  const outlinerSpecs: OutlinerParamSpec[] = [
    ...(unitHasState ? [{ ident: "state", callArg: "state" }] : []),
    ...(unitHasParams ? [{ ident: "params", callArg: "params" }] : []),
    { ident: "router", callArg: "router" },
    { ident: "theme_mode", callArg: "theme_mode" },
    { ident: "__draki_dark", callArg: "__draki_dark", decl: "    __draki_dark: bool," },
    { ident: "inputs", callArg: "inputs" },
    { ident: "window", callArg: "window" },
    { ident: "cx", callArg: "cx" },
    ...(col.devtools
      ? [
          { ident: "devtools_hub", callArg: "devtools_hub" },
          { ident: "devtools_active", callArg: "devtools_active" },
        ]
      : []),
  ];
  const outliner =
    estimateIrNodeWeight(ir.root) > OUTLINE_ROOT_THRESHOLD
      ? new GpuiViewOutliner(moduleName, outlinerSpecs)
      : undefined;
  const viewCtx = {
    ...(combinedFields ? combinedFields.ctxFields : {}),
    ...(uiStateModPath ? { uiStateModPath } : {}),
    ...(contract ? { contract } : {}),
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
    dynamicColorUsed: col.dynamicColorUsed,
    dynamicTransformUsed: col.dynamicTransformUsed,
    hoistPool,
    outliner,
    autoMessages,
    idCounter: new ViewIdCounter(moduleName),
    unitScope: moduleName,
    devtools: col.devtools,
    compactDevtools: col.devtools,
    darkVarInScope: true,
    stylePool: col.stylePool,
  };
  const body = emitGpuiNode(ir.root, viewCtx);
  if (outliner?.needsClosureHelper) {
    col.needsOutlineClosureHelper = true;
  }
  const shortcutCtx = {
    ...viewCtx,
    hoistPool: undefined,
    outliner: undefined,
    compactDevtools: false,
    darkVarInScope: false,
    stylePool: undefined,
  };
  const shortcutCheckBlocks = emitGpuiUnitShortcutCheckBlocks(
    ir.shortcuts,
    shortcutCtx,
    "                ",
  );
  const shortcutCheckLines = shortcutCheckBlocks.flat();
  const shortcutCaptureCheckLines = emitGpuiUnitShortcutCaptureChecks(
    ir.shortcuts,
    shortcutCtx,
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
    outliner,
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
    shortcutCheckBlocks,
    shortcutCaptureCheckLines,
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
  shortcutCaptureMatcherFnName?: string;
  shortcutCaptureMatcherDef?: string;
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
  const shortcutCaptureArms: string[] = [];

  const sortedSlotPages = [...slot.pages].sort((a, b) =>
    compareRouteSpecificity(a.segments, b.segments),
  );
  for (const page of sortedSlotPages) {
    validateRouteParams(page.params);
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
      const fields = page.params.map((p) => `__param_${p}: String`).join(", ");
      const patBindings = page.params.map((p) => `__param_${p}: __draki_param_${p}`).join(", ");
      const fmtArgs = page.params.map((p) => `__draki_param_${p}`).join(", ");
      variants.push(`    ${page.variantName} { ${fields} },`);
      keyArms.push(
        `            Self::${page.variantName} { ${patBindings} } => format!(${JSON.stringify(`${page.variantName}:${page.params.map(() => "{}").join("/")}`)}, ${fmtArgs}),`,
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
      const fields = page.params.map((p) => `__param_${p}: String`).join(", ");
      const patBindings = page.params.map((p) => `__param_${p}: __draki_param_${p}`).join(", ");
      const fmtArgs = page.params.map((p) => `__draki_param_${p}`).join(", ");
      variants.push(`    ${page.variantName} { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`);
      keyArms.push(
        `            Self::${page.variantName} { ${patBindings}, .. } => format!(${JSON.stringify(`${page.variantName}:${page.params.map(() => "{}").join("/")}`)}, ${fmtArgs}),`,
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

    const { cond, paramExprs } = emitSegmentMatchCondition(page.segments);
    let constructExpr: string;
    if (!unit.hasState && page.params.length === 0) {
      constructExpr = `Self::${page.variantName}`;
    } else if (!unit.hasState) {
      const paramFields = page.params
        .map((p) => `__param_${p}: ${paramExprs.get(p) ?? "String::new()"}`)
        .join(", ");
      constructExpr = `Self::${page.variantName} { ${paramFields} }`;
    } else if (page.params.length === 0) {
      constructExpr = `Self::${page.variantName}(${unit.stateModName}::${unit.stateType}::default())`;
    } else {
      const initArgs = page.params.map((p) => `__draki_param_${p}.clone()`).join(", ");
      const stateInit = unit.hasNewConstructor
        ? `${unit.stateModName}::${unit.stateType}::new(${initArgs})`
        : `${unit.stateModName}::${unit.stateType}::default()`;
      const bindings = page.params
        .map((p) => `let __draki_param_${p} = ${paramExprs.get(p) ?? "String::new()"};`)
        .join(" ");
      const paramAssigns = page.params.map((p) => `__param_${p}: __draki_param_${p}`).join(", ");
      constructExpr = `{ ${bindings} Self::${page.variantName} { state: ${stateInit}, ${paramAssigns} } }`;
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
        ? [
            "    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,",
            "    devtools_active: bool,",
          ]
        : []),
    );
    {
      const __hoistLets = unit.hoistPool.emitLetStatements("    ");
      const __needsDark = /\b__draki_dark\b/.test(`${__hoistLets.join("\n")}\n${unit.body}`);
      col.viewFns.push(
        [
          "#[inline(never)]",
          "#[allow(unused_variables)]",
          `fn ${page.viewFnName}(`,
          ...fnParams,
          ") -> gpui::AnyElement {",
          ...(__needsDark ? ["    let __draki_dark = theme_mode.is_dark();"] : []),
          ...__hoistLets,
          `    ${unit.body}`,
          "}",
        ].join("\n"),
      );
    }
    if (unit.outliner) {
      col.viewFns.push(...unit.outliner.materializeHelperFns(fnParams));
    }

    const callArgs: string[] = [];
    if (unit.hasState) callArgs.push("state");
    if (paramsType) {
      callArgs.push(
        `${paramsType} { ${page.params.map((p) => `${p}: __draki_param_${p}.as_str()`).join(", ")} }`,
      );
    }
    callArgs.push(
      "router",
      "theme_mode",
      "inputs",
      "window",
      "cx",
      ...(col.devtools ? ["devtools_hub", "devtools_active"] : []),
    );

    const patBindings = page.params.map((p) => `__param_${p}: __draki_param_${p}`).join(", ");
    const pat =
      !unit.hasState && page.params.length === 0
        ? `${enumName}::${page.variantName}`
        : !unit.hasState
          ? `${enumName}::${page.variantName} { ${patBindings} }`
          : page.params.length === 0
            ? `${enumName}::${page.variantName}(state)`
            : `${enumName}::${page.variantName} { state, ${patBindings} }`;
    viewArms.push(`        ${pat} => ${page.viewFnName}(${callArgs.join(", ")}),`);
    if (unit.shortcutCheckLines.length > 0) {
      const paramBind = paramsType
        ? [
            `            let params = ${paramsType} { ${page.params.map((p) => `${p}: __draki_param_${p}.as_str()`).join(", ")} };`,
          ]
        : [];
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("    ") ? line.slice(4) : line,
      );
      shortcutArms.push(
        [`        ${pat} => {`, ...paramBind, ...bodyLines, "        }"].join("\n"),
      );
      const captureLines = unit.shortcutCaptureCheckLines.map((line) =>
        line.startsWith("    ") ? line.slice(4) : line,
      );
      shortcutCaptureArms.push(
        [`        ${pat} => {`, ...paramBind, ...captureLines, "        }"].join("\n"),
      );
    }
  }

  let fallbackConstruct = "Self::Default";
  if (slot.fallback) {
    const fb = slot.fallback;
    const baseSegments = slot.baseSegments ?? [];
    const baseParams = baseSegments.filter(isParamSegment).map((s) => s.name);
    validateRouteParams(baseParams);
    const unit = emitUnit(
      {
        moduleName: fb.moduleName,
        rsPath: fb.rsPath,
        contract: fb.contract,
        ir: fb.ir,
        modeKind: "routed_page",
        appMsgVariant: fb.appMsgVariant,
        ...(baseParams.length > 0 ? { routeParams: baseParams } : {}),
        pages: tree.pages,
      },
      col,
    );
    const allowedBaseParams = new Set(baseParams);
    for (const paramName of unit.updateParams) {
      if (!allowedBaseParams.has(paramName)) {
        throw new StaticEvalError(
          `Slot fallback "${fb.tsxPath}" binds unknown route param "${paramName}" in stateful effects; available base params: ${baseParams.join(", ") || "(none)"}.`,
        );
      }
    }
    const fbParamsType =
      baseParams.length > 0 ? `${slot.pascalId}DefaultParams` : undefined;
    if (fbParamsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${fbParamsType}<'a> {`,
          ...baseParams.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }
    if (unit.hasMsg) {
      col.appMsgVariants.push(`    ${fb.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`);
    }
    if (baseParams.length === 0) {
      if (unit.hasState) {
        variants.push(`    Default(${unit.stateModName}::${unit.stateType}),`);
        keyArms.push(`            Self::Default(_) => "Default".to_string(),`);
        fallbackConstruct = `Self::Default(${unit.stateModName}::${unit.stateType}::default())`;
        if (unit.hasMsg) {
          const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
          const bodyLines =
            slot.pages.length === 0
              ? [
                  `                let ${enumName}::Default(state) = &mut self.slots.${slot.fieldName};`,
                  `                state.update(${uArgs}).into_gpui_effect(AppMessage::${fb.appMsgVariant})`,
                ]
              : [
                  `                if let ${enumName}::Default(state) = &mut self.slots.${slot.fieldName} {`,
                  `                    state.update(${uArgs}).into_gpui_effect(AppMessage::${fb.appMsgVariant})`,
                  "                } else {",
                  "                    GpuiEffect::None",
                  "                }",
                ];
          col.updateArms.push(
            [`            AppMessage::${fb.appMsgVariant}(msg) => {`, ...bodyLines, "            }"].join(
              "\n",
            ),
          );
          if (unit.hasOnMount) {
            mountArms.push(
              `            Self::Default(state) => state.on_mount().into_gpui_effect(AppMessage::${fb.appMsgVariant}),`,
            );
          }
        }
      } else {
        variants.push("    Default,");
        keyArms.push(`            Self::Default => "Default".to_string(),`);
        if (unit.hasMsg) {
          col.updateArms.push(`            AppMessage::${fb.appMsgVariant}(_) => GpuiEffect::None,`);
        }
      }
    } else {
      variants.push("    Inactive,");
      keyArms.push(`            Self::Inactive => "__inactive__".to_string(),`);
      viewArms.push(`        ${enumName}::Inactive => gpui::div().into_any_element(),`);
      const fields = baseParams.map((p) => `__param_${p}: String`).join(", ");
      const patBindings = baseParams.map((p) => `__param_${p}: __draki_param_${p}`).join(", ");
      const fmtArgs = baseParams.map((p) => `__draki_param_${p}`).join(", ");
      const keyFmt = JSON.stringify(`Default:${baseParams.map(() => "{}").join("/")}`);
      if (unit.hasState) {
        variants.push(`    Default { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`);
        keyArms.push(
          `            Self::Default { ${patBindings}, .. } => format!(${keyFmt}, ${fmtArgs}),`,
        );
        if (unit.hasMsg) {
          const uPat = formatDynamicStatePattern(baseParams, unit.updateParams);
          const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
          col.updateArms.push(
            [
              `            AppMessage::${fb.appMsgVariant}(msg) => {`,
              `                if let ${enumName}::Default ${uPat} = &mut self.slots.${slot.fieldName} {`,
              `                    state.update(${uArgs}).into_gpui_effect(AppMessage::${fb.appMsgVariant})`,
              "                } else {",
              "                    GpuiEffect::None",
              "                }",
              "            }",
            ].join("\n"),
          );
          if (unit.hasOnMount) {
            const mPat = formatDynamicStatePattern(baseParams, []);
            mountArms.push(
              `            Self::Default ${mPat} => state.on_mount().into_gpui_effect(AppMessage::${fb.appMsgVariant}),`,
            );
          }
        }
      } else {
        variants.push(`    Default { ${fields} },`);
        keyArms.push(
          `            Self::Default { ${patBindings} } => format!(${keyFmt}, ${fmtArgs}),`,
        );
      }
      const { cond, paramBindings } = emitPrefixMatchCondition(baseSegments);
      const paramAssigns = baseParams
        .map((p) => `__param_${p}: __draki_param_${p}.to_string()`)
        .join(", ");
      const defaultCtor = unit.hasState
        ? (() => {
            const stateInit = unit.hasNewConstructor
              ? `${unit.stateModName}::${unit.stateType}::new(${baseParams.map((p) => `__draki_param_${p}.to_string()`).join(", ")})`
              : `${unit.stateModName}::${unit.stateType}::default()`;
            return `Self::Default { state: ${stateInit}, ${paramAssigns} }`;
          })()
        : `Self::Default { ${paramAssigns} }`;
      fallbackConstruct = cond
        ? `{ let __draki_segments = &segments; if ${cond} { ${paramBindings.join(" ")} ${defaultCtor} } else { Self::Inactive } }`
        : `{ let __draki_segments = &segments; ${paramBindings.join(" ")} ${defaultCtor} }`;
    }
    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (fbParamsType) fnParams.push(`    params: ${fbParamsType}<'_>,`);
    fnParams.push(
      "    router: &Router,",
      "    theme_mode: ThemeContext,",
      "    inputs: &mut draki_gpui_core::InputHost,",
      "    window: &mut gpui::Window,",
      "    cx: &mut gpui::Context<App>,",
      ...(col.devtools
        ? [
            "    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,",
            "    devtools_active: bool,",
          ]
        : []),
    );
    {
      const __hoistLets = unit.hoistPool.emitLetStatements("    ");
      const __needsDark = /\b__draki_dark\b/.test(`${__hoistLets.join("\n")}\n${unit.body}`);
      col.viewFns.push(
        [
          "#[inline(never)]",
          "#[allow(unused_variables)]",
          `fn ${fb.viewFnName}(`,
          ...fnParams,
          ") -> gpui::AnyElement {",
          ...(__needsDark ? ["    let __draki_dark = theme_mode.is_dark();"] : []),
          ...__hoistLets,
          `    ${unit.body}`,
          "}",
        ].join("\n"),
      );
    }
    if (unit.outliner) {
      col.viewFns.push(...unit.outliner.materializeHelperFns(fnParams));
    }
    if (baseParams.length === 0) {
      const pat = unit.hasState ? `${enumName}::Default(state)` : `${enumName}::Default`;
      const callArgs = [
        ...(unit.hasState ? ["state"] : []),
        "router",
        "theme_mode",
        "inputs",
        "window",
        "cx",
        ...(col.devtools ? ["devtools_hub", "devtools_active"] : []),
      ].join(", ");
      viewArms.push(`        ${pat} => ${fb.viewFnName}(${callArgs}),`);
      if (unit.shortcutCheckLines.length > 0) {
        const bodyLines = unit.shortcutCheckLines.map((line) =>
          line.startsWith("    ") ? line.slice(4) : line,
        );
        shortcutArms.push([`        ${pat} => {`, ...bodyLines, "        }"].join("\n"));
        const captureLines = unit.shortcutCaptureCheckLines.map((line) =>
          line.startsWith("    ") ? line.slice(4) : line,
        );
        shortcutCaptureArms.push([`        ${pat} => {`, ...captureLines, "        }"].join("\n"));
      }
    } else {
      const patBindings = baseParams.map((p) => `__param_${p}: __draki_param_${p}`).join(", ");
      const ownedParamFields = baseParams
        .map((p) => `${p}: __draki_param_${p}.as_str()`)
        .join(", ");
      const pat = unit.hasState
        ? `${enumName}::Default { state, ${patBindings} }`
        : `${enumName}::Default { ${patBindings} }`;
      const callArgs = [
        ...(unit.hasState ? ["state"] : []),
        `${fbParamsType!} { ${ownedParamFields} }`,
        "router",
        "theme_mode",
        "inputs",
        "window",
        "cx",
        ...(col.devtools ? ["devtools_hub", "devtools_active"] : []),
      ].join(", ");
      viewArms.push(`        ${pat} => ${fb.viewFnName}(${callArgs}),`);
      if (unit.shortcutCheckLines.length > 0) {
        const bodyLines = unit.shortcutCheckLines.map((line) =>
          line.startsWith("    ") ? line.slice(4) : line,
        );
        shortcutArms.push(
          [
            `        ${pat} => {`,
            `            let params = ${fbParamsType!} { ${ownedParamFields} };`,
            ...bodyLines,
            "        }",
          ].join("\n"),
        );
        const captureLines = unit.shortcutCaptureCheckLines.map((line) =>
          line.startsWith("    ") ? line.slice(4) : line,
        );
        shortcutCaptureArms.push(
          [
            `        ${pat} => {`,
            `            let params = ${fbParamsType!} { ${ownedParamFields} };`,
            ...captureLines,
            "        }",
          ].join("\n"),
        );
      }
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
      ? [
          "        match self {",
          ...mountArms,
          ...(mountArms.length < variants.length ? ["            _ => GpuiEffect::None,"] : []),
          "        }",
        ]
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
    `fn ${renderFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext, inputs: &mut draki_gpui_core::InputHost, window: &mut gpui::Window, cx: &mut gpui::Context<App>${col.devtools ? ", devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub, devtools_active: bool" : ""}) -> gpui::AnyElement {`,
    "    match slot {",
    ...viewArms,
    "    }",
    "}",
  ].join("\n");

  let shortcutMatcherFnName: string | undefined;
  let shortcutMatcherDef: string | undefined;
  let shortcutCaptureMatcherFnName: string | undefined;
  let shortcutCaptureMatcherDef: string | undefined;
  if (shortcutArms.length > 0) {
    shortcutMatcherFnName = `match_slot_${slot.fieldName}_shortcut`;
    shortcutMatcherDef = [
      "#[allow(unused_variables, unreachable_patterns, clippy::needless_borrows_for_generic_args, clippy::single_match, clippy::collapsible_match, clippy::collapsible_if)]",
      `fn ${shortcutMatcherFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext, event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
      "    match slot {",
      ...shortcutArms,
      "        _ => {}",
      "    }",
      "    None",
      "}",
    ].join("\n");
    shortcutCaptureMatcherFnName = `should_capture_slot_${slot.fieldName}_shortcut`;
    shortcutCaptureMatcherDef = [
      "#[allow(unused_variables, unreachable_patterns, clippy::needless_borrows_for_generic_args, clippy::single_match, clippy::collapsible_match, clippy::collapsible_if)]",
      `fn ${shortcutCaptureMatcherFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext, event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<bool> {`,
      "    match slot {",
      ...shortcutCaptureArms,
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
    ...(shortcutCaptureMatcherFnName
      ? { shortcutCaptureMatcherFnName, shortcutCaptureMatcherDef }
      : {}),
  };
}

interface EmittedGpuiBoundaryMeta {
  entry: RouteBoundaryEntry;
  hasState: boolean;
  isCombined: boolean;
  autoMessages?: AutoMessageCollector;
  paramsType?: string;
  shortcutHelperFnName?: string;
  shortcutCaptureHelperFnName?: string;
}

function emitGpuiBoundaryUnit(
  entry: RouteBoundaryEntry,
  tree: AppIrTree,
  col: Collector,
): EmittedGpuiBoundaryMeta {
  validateRouteParams(entry.params);
  if (entry.contract?.hasNewConstructor && entry.params.length > 0) {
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
    const rawType = `${unit.stateModName}::${unit.stateType}`;
    const fieldType = shouldBoxStateUnit(entry.ir, entry.contract) ? `Box<${rawType}>` : rawType;
    col.boundaryStateFields.push(`    pub ${entry.fieldName}: ${fieldType},`);
  }

  let shortcutHelperFnName: string | undefined;
  let shortcutCaptureHelperFnName: string | undefined;
  if (unit.shortcutCheckLines.length > 0) {
    shortcutHelperFnName = `match_boundary_${entry.fieldName}_shortcut`;
    shortcutCaptureHelperFnName = `should_capture_boundary_${entry.fieldName}_shortcut`;
    const stateBind = unit.hasState
      ? [`        let state = &self.boundaries.${entry.fieldName};`]
      : [];
    const paramsSig = paramsType ? `params: ${paramsType}<'_>, ` : "";
    const bodyLines = unit.shortcutCheckLines.map((line) =>
      line.startsWith("        ") ? line.slice(8) : line,
    );
    col.boundaryShortcutHelperDefs.push(
      [
        "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
        `    fn ${shortcutHelperFnName}(&self, ${paramsSig}event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
        "        let router = &self.router;",
        "        let theme_mode = self.theme_context();",
        ...stateBind,
        ...bodyLines,
        "        None",
        "    }",
      ].join("\n"),
    );
    const captureBodyLines = unit.shortcutCaptureCheckLines.map((line) =>
      line.startsWith("        ") ? line.slice(8) : line,
    );
    col.boundaryShortcutCaptureHelperDefs.push(
      [
        "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
        `    fn ${shortcutCaptureHelperFnName}(&self, ${paramsSig}event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<bool> {`,
        "        let router = &self.router;",
        "        let theme_mode = self.theme_context();",
        ...stateBind,
        ...captureBodyLines,
        "        None",
        "    }",
      ].join("\n"),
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
      ? [
          "    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,",
          "    devtools_active: bool,",
        ]
      : []),
  );

  {
    const __hoistLets = unit.hoistPool.emitLetStatements("    ");
    const __needsDark = /\b__draki_dark\b/.test(`${__hoistLets.join("\n")}\n${unit.body}`);
    col.viewFns.push(
      [
        "#[inline(never)]",
        "#[allow(dead_code, unused_variables)]",
        `fn ${entry.viewFnName}(`,
        ...fnParams,
        ") -> gpui::AnyElement {",
        ...(__needsDark ? ["    let __draki_dark = theme_mode.is_dark();"] : []),
        ...__hoistLets,
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );
  }
  if (unit.outliner) {
    col.viewFns.push(...unit.outliner.materializeHelperFns(fnParams));
  }

  return {
    entry,
    hasState: unit.hasState,
    isCombined: unit.isCombined,
    autoMessages: unit.autoMessages,
    paramsType,
    shortcutHelperFnName,
    shortcutCaptureHelperFnName,
  };
}

function emitGpuiBoundaryShortcutCallExpr(
  meta: EmittedGpuiBoundaryMeta,
  paramRefMode: "owned" | "borrowed",
  captureMode = false,
): string | undefined {
  const fnName = captureMode ? meta.shortcutCaptureHelperFnName : meta.shortcutHelperFnName;
  if (!fnName) return undefined;
  const args: string[] = [];
  if (meta.paramsType) {
    const fields = meta.entry.params
      .map((p) =>
        paramRefMode === "owned"
          ? `${p}: __draki_param_${p}.as_str()`
          : `${p}: __draki_param_${p}`,
      )
      .join(", ");
    args.push(`${meta.paramsType} { ${fields} }`);
  }
  args.push("event", "input_focused");
  return `self.${fnName}(${args.join(", ")})`;
}

function emitGpuiLayoutAndSlotShortcutChecks(
  layoutIndices: readonly number[],
  tree: AppIrTree,
  slotMeta: readonly EmittedSlot[],
  col: Collector,
  paramRefMode: "owned" | "borrowed",
  indent: string,
  captureMode = false,
): string[] {
  const lines: string[] = [];
  const bindVar = captureMode ? "cap" : "msg";
  for (let i = layoutIndices.length - 1; i >= 0; i--) {
    const layoutIdx = layoutIndices[i]!;
    const layout = tree.layouts[layoutIdx]!;
    for (const slotIdx of layout.parallelSlotIndices) {
      const sm = slotMeta[slotIdx]!;
      const slotFn = captureMode ? sm.shortcutCaptureMatcherFnName : sm.shortcutMatcherFnName;
      if (slotFn) {
        lines.push(
          `${indent}if let Some(${bindVar}) = ${slotFn}(&self.slots.${sm.fieldName}, router, theme_mode, event, input_focused) { return Some(${bindVar}); }`,
        );
      }
    }
    const layoutHelper = col.layoutShortcutHelpers[layoutIdx];
    if (layoutHelper) {
      const args: string[] = [];
      if (layoutHelper.paramsType) {
        const fields = layoutHelper.params
          .map((p) =>
            paramRefMode === "owned"
              ? `${p}: __draki_param_${p}.as_str()`
              : `${p}: __draki_param_${p}`,
          )
          .join(", ");
        args.push(`${layoutHelper.paramsType} { ${fields} }`);
      }
      args.push("event", "input_focused");
      const helperFn = captureMode ? layoutHelper.captureFnName : layoutHelper.fnName;
      lines.push(
        `${indent}if let Some(${bindVar}) = self.${helperFn}(${args.join(", ")}) { return Some(${bindVar}); }`,
      );
    }
  }
  return lines;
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
      .map((p) =>
        paramRefMode === "owned"
          ? `${p}: __draki_param_${p}.as_str()`
          : `${p}: __draki_param_${p}`,
      )
      .join(", ");
    args.push(`${paramsType} { ${fields} }`);
  }
  args.push(
    "router",
    "theme_ctx",
    "inputs",
    "window",
    "cx",
    ...(col.devtools ? ["devtools_hub", "devtools_active"] : []),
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
        `let ${sv} = ${sm.renderFnName}(&slots.${sm.fieldName}, router, theme_ctx, inputs, window, cx${col.devtools ? ", devtools_hub, devtools_active" : ""});`,
      );
      slotVars.push(sv);
    }
    const callArgs: string[] = [];
    const isDynamicState = col.layoutIsDynamicState[layoutIdx];
    if (col.layoutHasState[layoutIdx]) {
      callArgs.push(isDynamicState ? "&__layout_entry.state" : `&layouts.${layout.fieldName}`);
    }
    if (layout.params.length > 0) {
      const fields = layout.params
        .map((p) =>
          paramRefMode === "owned"
            ? `${p}: __draki_param_${p}.as_str()`
            : `${p}: __draki_param_${p}`,
        )
        .join(", ");
      callArgs.push(`${layout.appMsgVariant}Params { ${fields} }`);
    }
    callArgs.push(
      "router",
      "theme_ctx",
      "inputs",
      "window",
      "cx",
      ...(col.devtools ? ["devtools_hub", "devtools_active"] : []),
      "__el",
      ...slotVars,
    );
    const rawCallExpr = `${layout.viewFnName}(${callArgs.join(", ")})`;
    const callExpr = isDynamicState
      ? `if let Some(__layout_entry) = &layouts.${layout.fieldName} { ${rawCallExpr} } else { __el }`
      : rawCallExpr;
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
  /** Emit Draki DevTools build ID, compact inspector node UIDs, style overrides, and live bridge. */
  devtools?: boolean;
  /** Project root directory used to normalize TSX source paths in the sidecar DevTools CodeMap. */
  projectDir?: string;
  /** Optional byte threshold above which binary assets emit to `draki-assets/` + `draki_runtime::resource_path(...)`. */
  inlineAssetMaxBytes?: number;
}

function formatGpuiF32(n: number): string {
  if (Number.isNaN(n)) return "f32::NAN";
  if (n === Infinity) return "f32::INFINITY";
  if (n === -Infinity) return "f32::NEG_INFINITY";
  if (Object.is(n, -0)) return "0.0_f32";
  if (!Number.isFinite(Math.fround(n))) return n > 0 ? "f32::INFINITY" : "f32::NEG_INFINITY";
  const text = String(n);
  if (text.includes(".") || text.includes("e") || text.includes("E")) return `${text}_f32`;
  return `${text}.0_f32`;
}

interface PluginEventPageMeta {
  pagePat: string;
  moduleName: string;
  appMsgVariant: string;
  contract?: RustContractSpec;
  isCombined: boolean;
  msgModName: string;
  messageType?: string;
}

function isOwnedStringRustType(rustType: string): boolean {
  const norm = rustType.trim().replace(/\s+/g, "").replace(/^::/, "");
  return norm === "String" || norm === "std::string::String" || norm === "alloc::string::String";
}

/** Page-scoped plugin event arms. Empty when no page subscribes, preserving the legacy hook path. */
function emitVisiblePagePluginEventLines(pages: readonly PluginEventPageMeta[]): string[] {
  interface Group {
    pat: string;
    plugin: string;
    kind: string;
    dispatches: string[];
  }
  const groups: Group[] = [];
  const indexByKey = new Map<string, number>();

  for (const page of pages) {
    const contract = page.contract;
    if (!contract) continue;
    for (const method of contract.methods) {
      const spec = method.onPluginEvent;
      if (!spec) continue;
      if (method.kind === "getter" || !page.messageType) {
        throw new StaticEvalError(
          `Method "${method.name}" in ${contract.rsPath} uses #[draki(on_plugin_event = "${spec.plugin}:${spec.kind}")] but cannot be dispatched as a page message.`,
        );
      }
      const takesPayload = method.params.length > 0;
      if (
        method.params.length > 1 ||
        (takesPayload && !isOwnedStringRustType(method.params[0]!.rustType))
      ) {
        throw new StaticEvalError(
          `Method "${method.name}" in ${contract.rsPath} uses #[draki(on_plugin_event = "${spec.plugin}:${spec.kind}")] and must take no parameters or one String parameter.`,
        );
      }
      const variant = assertIdent(toPascalCase(method.name), "plugin event action");
      const appMsg = assertIdent(page.appMsgVariant, "app message variant");
      const modIdent = assertIdent(page.moduleName, "page module");
      const outerType = assertIdent(page.messageType, "page message");
      const dataMod = page.isCombined ? `${modIdent}_msg` : page.msgModName;
      const dataType = page.isCombined
        ? assertIdent(contract.messageName, "contract message")
        : outerType;
      const payload = takesPayload ? "(reply.payload.clone())" : "";
      const dataMsg = `${dataMod}::${dataType}::${variant}${payload}`;
      const message = page.isCombined
        ? `AppMessage::${appMsg}(${page.msgModName}::${outerType}::Data(${dataMsg}))`
        : `AppMessage::${appMsg}(${dataMsg})`;
      const key = `${page.pagePat}\0${spec.plugin}\0${spec.kind}`;
      let groupIdx = indexByKey.get(key);
      if (groupIdx === undefined) {
        groupIdx = groups.length;
        indexByKey.set(key, groupIdx);
        groups.push({ pat: page.pagePat, plugin: spec.plugin, kind: spec.kind, dispatches: [] });
      }
      groups[groupIdx]!.dispatches.push(`self.dispatch(${message}, window, cx);`);
    }
  }

  if (groups.length === 0) {
    return [
      "                } else if !draki_runtime::is_plugin_result_kind(&reply.kind)",
      "                    && !draki_runtime::is_plugin_error_kind(&reply.kind)",
      "                    && draki_gpui_core::dispatch_plugin_event_hooks(&reply.plugin, &reply.kind, &reply.payload)",
      "                {",
      "                    cx.notify();",
      "                }",
    ];
  }

  const lines = [
    "                } else if !draki_runtime::is_plugin_result_kind(&reply.kind) {",
    "                    let handled = if self.state.router.current_route::<Route>().is_some() {",
    "                        match (&self.state.page, reply.plugin.as_str(), reply.kind.as_str()) {",
  ];
  for (const group of groups) {
    lines.push(
      `                            (${group.pat}, ${escapeRustString(group.plugin)}, ${escapeRustString(group.kind)}) => {`,
    );
    for (const dispatch of group.dispatches) {
      lines.push(`                                ${dispatch}`);
    }
    lines.push("                                true");
    lines.push("                            }");
  }
  lines.push(
    "                            _ => false,",
    "                        }",
    "                    } else {",
    "                        false",
    "                    };",
    "                    if !draki_runtime::is_plugin_error_kind(&reply.kind)",
    "                        && draki_gpui_core::dispatch_plugin_event_hooks(&reply.plugin, &reply.kind, &reply.payload)",
    "                        && !handled",
    "                    {",
    "                        cx.notify();",
    "                    }",
    "                }",
  );
  return lines;
}

function emitFocusInputCommandLines(focusField: string): string[] {
  return [
    "            AppCommand::Window(WindowCommand::FocusInput { id }) => {",
    "                self.inputs.focus_by_id(&id, window, cx);",
    "                cx.notify();",
    "            }",
    "            AppCommand::Window(WindowCommand::Target { label, command })",
    "                if label == self.window_label",
    "                    && matches!(command.as_ref(), WindowCommand::FocusInput { .. }) =>",
    "            {",
    "                if let WindowCommand::FocusInput { id } = *command {",
    "                    self.inputs.focus_by_id(&id, window, cx);",
    "                    cx.notify();",
    "                }",
    "            }",
    "            AppCommand::Window(WindowCommand::BlurInput) => {",
    `                window.focus(&self.${focusField}, cx);`,
    "                cx.notify();",
    "            }",
    "            AppCommand::Window(WindowCommand::Target { label, command })",
    "                if label == self.window_label",
    "                    && matches!(command.as_ref(), WindowCommand::BlurInput) =>",
    "            {",
    `                window.focus(&self.${focusField}, cx);`,
    "                cx.notify();",
    "            }",
    "            AppCommand::Window(WindowCommand::ScrollToItem { id, index }) => {",
    "                self.inputs.scroll_to_item(&id, index);",
    "                cx.notify();",
    "            }",
    "            AppCommand::Window(WindowCommand::Target { label, command })",
    "                if label == self.window_label",
    "                    && matches!(command.as_ref(), WindowCommand::ScrollToItem { .. }) =>",
    "            {",
    "                if let WindowCommand::ScrollToItem { id, index } = *command {",
    "                    self.inputs.scroll_to_item(&id, index);",
    "                    cx.notify();",
    "                }",
    "            }",
  ];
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
  const accessory = win?.accessory ?? false;
  const excludeFromSwitcher = win?.excludeFromSwitcher ?? false;
  const devtools = config.devtools ?? false;
  const inlineAssetMaxBytes = resolveInlineAssetMaxBytes({
    explicit: config.inlineAssetMaxBytes,
    projectDir: config.projectDir,
    engine: "gpui",
  });

  let devtoolsCodeMap: DevToolsCodeMap | undefined;
  if (devtools) {
    assignDebugNodeIds(tree);
    devtoolsCodeMap = collectDevToolsCodeMap(tree, {
      engine: "gpui",
      projectDir: config.projectDir,
    });
  }

  const notFoundEntries = tree.notFoundEntries ?? [];
  const loadingEntries = tree.loadingEntries ?? [];
  const errorEntries = tree.errorEntries ?? [];

  const hasAnyShortcuts =
    tree.layouts.some((l) => (l.ir.shortcuts?.length ?? 0) > 0) ||
    tree.pages.some((p) => (p.ir.shortcuts?.length ?? 0) > 0) ||
    tree.parallelSlots.some(
      (s) =>
        s.pages.some((p) => (p.ir.shortcuts?.length ?? 0) > 0) ||
        (s.fallback?.ir.shortcuts?.length ?? 0) > 0,
    ) ||
    notFoundEntries.some((b) => (b.ir.shortcuts?.length ?? 0) > 0) ||
    loadingEntries.some((b) => (b.ir.shortcuts?.length ?? 0) > 0) ||
    errorEntries.some((b) => (b.ir.shortcuts?.length ?? 0) > 0);
  const declaredShortcutConsts: string[] = [];
  if (hasAnyShortcuts) {
    const seenBindings = new Set<string>();
    const pushShortcuts = (decls: readonly IrShortcutDecl[] | undefined): void => {
      if (!decls) return;
      for (const d of decls) {
        const c = emitGpuiShortcutBindingConst(d);
        if (!seenBindings.has(c)) {
          seenBindings.add(c);
          declaredShortcutConsts.push(`    ${c},`);
        }
      }
    };
    for (const l of tree.layouts) pushShortcuts(l.ir.shortcuts);
    for (const p of tree.pages) pushShortcuts(p.ir.shortcuts);
    for (const s of tree.parallelSlots) {
      for (const p of s.pages) pushShortcuts(p.ir.shortcuts);
      pushShortcuts(s.fallback?.ir.shortcuts);
    }
    for (const b of notFoundEntries) pushShortcuts(b.ir.shortcuts);
    for (const b of loadingEntries) pushShortcuts(b.ir.shortcuts);
    for (const b of errorEntries) pushShortcuts(b.ir.shortcuts);
  }
  const hasBlurFocus = appTreeHasWidgetBlur(tree);
  const hasShortcutFocus = hasAnyShortcuts || hasBlurFocus;
  const focusField = hasShortcutFocus ? "shortcut_focus" : "nav_focus";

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
    layoutDynamicStateDefs: [],
    dynamicLayoutMetas: [],
    layoutStateFields: [],
    layoutMountExprs: [],
    layoutHasState: [],
    layoutIsDynamicState: [],
    boundaryStateFields: [],
    boundaryMountExprs: [],
    boundaryShortcutHelperDefs: [],
    boundaryShortcutCaptureHelperDefs: [],
    layoutShortcutHelpers: [],
    layoutShortcutHelperDefs: [],
    layoutShortcutCaptureHelperDefs: [],
    pageShortcutHelperDefs: [],
    pageStateVariants: [],
    fromRouteArms: [],
    pageMountArms: [],
    devtoolsRouteMetaArms: [],
    shortcutMatchArms: [],
    shortcutCaptureMatchArms: [],
    updateArms: [],
    viewArms: [],
    titleArms: [],
    viewFns: [],
    svgPool: new Map<string, string>(),
    imagePool: new Map<string, string>(),
    lottiePool: new Map<string, string>(),
    motionCurves: new Map<string, string>(),
    motionTracks: new Map<string, string>(),
    dynamicColorUsed: { value: false },
    dynamicTransformUsed: { value: false },
    stylePool: new GpuiStylePool(),
    needsOutlineClosureHelper: false,
  };

  // 1. Parallel slots
  const slotMeta = tree.parallelSlots.map((slot) => emitParallelSlot(slot, tree, col));

  // 2. Layouts
  for (let layoutIdx = 0; layoutIdx < tree.layouts.length; layoutIdx++) {
    const layout = tree.layouts[layoutIdx]!;
    validateRouteParams(layout.params);
    const unit = emitUnit(
      {
        moduleName: layout.moduleName,
        rsPath: layout.rsPath,
        contract: layout.contract,
        ir: layout.ir,
        modeKind: "routed_layout",
        appMsgVariant: layout.appMsgVariant,
        routeParams: layout.params,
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
    const isDynamicState = unit.hasState && layout.params.length > 0;
    const boxLayoutState = shouldBoxStateUnit(layout.ir, layout.contract);
    const dynamicStateType = isDynamicState ? `${layout.appMsgVariant}State` : undefined;
    col.layoutHasState.push(unit.hasState);
    col.layoutIsDynamicState.push(isDynamicState);
    if (isDynamicState && dynamicStateType && unit.stateType) {
      col.layoutDynamicStateDefs.push(
        [
          "#[derive(Debug)]",
          `pub struct ${dynamicStateType} {`,
          `    pub state: ${unit.stateModName}::${unit.stateType},`,
          ...layout.params.map((p) => `    pub __param_${p}: String,`),
          "}",
        ].join("\n"),
      );
      const optInner = boxLayoutState ? `Box<${dynamicStateType}>` : dynamicStateType;
      col.layoutStateFields.push(`    pub ${layout.fieldName}: Option<${optInner}>,`);
      col.dynamicLayoutMetas.push({
        layoutIdx,
        fieldName: layout.fieldName,
        appMsgVariant: layout.appMsgVariant,
        params: layout.params,
        dynamicStateType,
        stateModName: unit.stateModName,
        stateType: unit.stateType,
        hasNewConstructor: unit.hasNewConstructor,
        hasMsg: unit.hasMsg,
        hasOnMount: unit.hasOnMount,
        boxState: boxLayoutState,
      });
    } else if (unit.hasState) {
      const rawType = `${unit.stateModName}::${unit.stateType}`;
      const fieldType = boxLayoutState ? `Box<${rawType}>` : rawType;
      col.layoutStateFields.push(`    pub ${layout.fieldName}: ${fieldType},`);
    }

    if (unit.shortcutCheckLines.length > 0) {
      const helperName = `match_layout_${layout.fieldName}_shortcut`;
      const captureHelperName = `should_capture_layout_${layout.fieldName}_shortcut`;
      col.layoutShortcutHelpers.push({
        fnName: helperName,
        captureFnName: captureHelperName,
        paramsType: layoutParamsType,
        params: layout.params,
      });
      const stateBind = isDynamicState
        ? [
            `        let Some(__layout_entry) = &self.layouts.${layout.fieldName} else {`,
            "            return None;",
            "        };",
            "        let state = &__layout_entry.state;",
          ]
        : unit.hasState
          ? [`        let state = &self.layouts.${layout.fieldName};`]
          : [];
      const paramsSig = layoutParamsType ? `params: ${layoutParamsType}<'_>, ` : "";
      const bodyLines = unit.shortcutCheckLines.map((line) =>
        line.startsWith("        ") ? line.slice(8) : line,
      );
      col.layoutShortcutHelperDefs.push(
        [
          "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
          `    fn ${helperName}(&self, ${paramsSig}event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          ...stateBind,
          ...bodyLines,
          "        None",
          "    }",
        ].join("\n"),
      );
      const captureBodyLines = unit.shortcutCaptureCheckLines.map((line) =>
        line.startsWith("        ") ? line.slice(8) : line,
      );
      col.layoutShortcutCaptureHelperDefs.push(
        [
          "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
          `    fn ${captureHelperName}(&self, ${paramsSig}event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<bool> {`,
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          ...stateBind,
          ...captureBodyLines,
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
      const layoutRecv = `self.layouts.${layout.fieldName}`;
      const titleRaw = emitOwnedTextChildren(layout.ir.window_title, "Text", {
        ...(unit.isCombined
          ? { dataReceiver: `${layoutRecv}.data`, uiReceiver: `${layoutRecv}.ui` }
          : { dataReceiver: layoutRecv, uiReceiver: layoutRecv }),
        mode: { kind: "routed_layout", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      col.defaultTitleExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${layout.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
      if (unit.hasState) {
        const allowedLayoutParams = new Set(layout.params);
        for (const paramName of unit.updateParams) {
          if (!allowedLayoutParams.has(paramName)) {
            throw new StaticEvalError(
              `Layout "${layout.tsxPath}" binds unknown route param "${paramName}" in stateful effects; available layout params: ${layout.params.join(", ") || "(none)"}.`,
            );
          }
        }
      }
      if (isDynamicState) {
        const uArgs = [
          "msg",
          ...unit.updateParams.map((p) => `__entry.__param_${p}.as_str()`),
          ...(unit.updateNeedsPathname ? ["self.router.pathname()"] : []),
        ].join(", ");
        col.updateArms.push(
          [
            `            AppMessage::${layout.appMsgVariant}(msg) => {`,
            `                if let Some(__entry) = &mut self.layouts.${layout.fieldName} {`,
            `                    __entry.state.update(${uArgs}).into_gpui_effect(AppMessage::${layout.appMsgVariant})`,
            "                } else {",
            "                    GpuiEffect::None",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          col.layoutMountExprs.push(
            `if let Some(__entry) = &mut self.${layout.fieldName} { __entry.state.on_mount().into_gpui_effect(AppMessage::${layout.appMsgVariant}) } else { GpuiEffect::None }`,
          );
        }
      } else if (unit.hasState) {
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

    const helperFnParams: string[] = [];
    if (unit.hasState) helperFnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (layoutParamsType) helperFnParams.push(`    params: ${layoutParamsType}<'_>,`);
    helperFnParams.push(
      "    router: &Router,",
      "    theme_mode: ThemeContext,",
      "    inputs: &mut draki_gpui_core::InputHost,",
      "    window: &mut gpui::Window,",
      "    cx: &mut gpui::Context<App>,",
      ...(col.devtools
        ? [
            "    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,",
            "    devtools_active: bool,",
          ]
        : []),
    );
    const fnParams: string[] = [
      ...helperFnParams,
      "    children: gpui::AnyElement,",
      ...layout.slotNames.map((slotName) => `    ${slotName}: gpui::AnyElement,`),
    ];

    {
      const __hoistLets = unit.hoistPool.emitLetStatements("    ");
      const __needsDark = /\b__draki_dark\b/.test(`${__hoistLets.join("\n")}\n${unit.body}`);
      col.viewFns.push(
        [
          "#[inline(never)]",
          "#[allow(unused_variables)]",
          `fn ${layout.viewFnName}(`,
          ...fnParams,
          ") -> gpui::AnyElement {",
          ...(__needsDark ? ["    let __draki_dark = theme_mode.is_dark();"] : []),
          ...__hoistLets,
          `    ${unit.body}`,
          "}",
        ].join("\n"),
      );
    }
    if (unit.outliner) {
      col.viewFns.push(...unit.outliner.materializeHelperFns(helperFnParams));
    }
  }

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
  const rootLayoutIdx = tree.layouts.findIndex((l) =>
    l.fsSegments ? l.fsSegments.length === 0 : l.segments.length === 0,
  );

  const notFoundRenderBody: string[] = [];
  if (scopedNotFounds.length > 0) {
    notFoundRenderBody.push(
      "    let __draki_trimmed = router.pathname().trim_matches('/');",
      "    let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() { Vec::new() } else { __draki_trimmed.split('/').collect() };",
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
    if (rootLayoutIdx >= 0) {
      notFoundRenderBody.push(`    let __not_found: gpui::AnyElement = ${builtIn404};`);
      const wrapped = wrapGpuiInLayouts("__not_found", [rootLayoutIdx], tree, slotMeta, col, "borrowed");
      notFoundRenderBody.push(`    ${wrapped}`);
    } else {
      notFoundRenderBody.push(`    ${builtIn404}`);
    }
  }

  const notFoundShortcutBody: string[] = [];
  const notFoundShortcutCaptureBody: string[] = [];
  if (hasAnyShortcuts) {
    const buildNotFoundShortcutLines = (captureMode: boolean): string[] => {
      const out: string[] = [];
      const bindVar = captureMode ? "cap" : "msg";
      if (scopedNotFounds.length > 0) {
        out.push(
          "        let __draki_trimmed = router.pathname().trim_matches('/');",
          "        let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() { Vec::new() } else { __draki_trimmed.split('/').collect() };",
        );
        for (const meta of scopedNotFounds) {
          const { cond, paramBindings } = emitPrefixMatchCondition(meta.entry.segments);
          const nfCall = emitGpuiBoundaryShortcutCallExpr(meta, "borrowed", captureMode);
          const layoutLines = emitGpuiLayoutAndSlotShortcutChecks(
            meta.entry.layoutIndices,
            tree,
            slotMeta,
            col,
            "borrowed",
            cond ? "            " : "        ",
            captureMode,
          );
          if (cond) {
            out.push(`        if ${cond} {`);
            for (const b of paramBindings) {
              out.push(`            ${b}`);
            }
            if (nfCall) {
              out.push(
                `            if let Some(${bindVar}) = ${nfCall} { return Some(${bindVar}); }`,
              );
            }
            out.push(...layoutLines);
            out.push("            return None;");
            out.push("        }");
          } else {
            for (const b of paramBindings) {
              out.push(`        ${b}`);
            }
            if (nfCall) {
              out.push(`        if let Some(${bindVar}) = ${nfCall} { return Some(${bindVar}); }`);
            }
            out.push(...layoutLines);
            out.push("        return None;");
          }
        }
      }

      if (rootNotFound) {
        const nfCall = emitGpuiBoundaryShortcutCallExpr(rootNotFound, "borrowed", captureMode);
        if (nfCall) {
          out.push(`        if let Some(${bindVar}) = ${nfCall} { return Some(${bindVar}); }`);
        }
        out.push(
          ...emitGpuiLayoutAndSlotShortcutChecks(
            rootNotFound.entry.layoutIndices,
            tree,
            slotMeta,
            col,
            "borrowed",
            "        ",
            captureMode,
          ),
        );
      } else if (rootLayoutIdx >= 0) {
        out.push(
          ...emitGpuiLayoutAndSlotShortcutChecks(
            [rootLayoutIdx],
            tree,
            slotMeta,
            col,
            "borrowed",
            "        ",
            captureMode,
          ),
        );
      }
      return out;
    };

    notFoundShortcutBody.push(...buildNotFoundShortcutLines(false));
    notFoundShortcutCaptureBody.push(...buildNotFoundShortcutLines(true));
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

  const totalPageShortcuts = tree.pages.reduce(
    (sum, p) => sum + (p.ir.shortcuts?.length ?? 0),
    0,
  );
  const pluginEventPages: PluginEventPageMeta[] = [];
  for (let pageIdx = 0; pageIdx < tree.pages.length; pageIdx++) {
    const page = tree.pages[pageIdx]!;
    validateRouteParams(page.params);
    const boxPageState = shouldBoxStateUnit(page.ir, page.contract);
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
        const rawStateType = `${unit.stateModName}::${unit.stateType}`;
        const stateVariantType = boxPageState ? `Box<${rawStateType}>` : rawStateType;
        const stateCtor = boxPageState ? "Box::default()" : `${rawStateType}::default()`;
        col.pageStateVariants.push(`    ${page.variantName}(${stateVariantType}),`);
        col.fromRouteArms.push(
          `            Route::${page.variantName} => Self::${page.variantName}(${stateCtor}),`,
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
        if (unit.hasMsg) {
          col.updateArms.push(`            AppMessage::${page.appMsgVariant}(_) => GpuiEffect::None,`);
        }
      }
    } else {
      const routeFields = page.params.map((p) => `${p}: String`).join(", ");
      const stateFields = page.params.map((p) => `__param_${p}: String`).join(", ");
      const routePatBindings = page.params.map((p) => `${p}: __draki_param_${p}`).join(", ");
      const clones = page.params.map((p) => `__draki_param_${p}.clone()`).join(", ");
      const paramAssigns = page.params
        .map((p) => `__param_${p}: __draki_param_${p}.clone()`)
        .join(", ");

      col.routeVariants.push(`    ${page.variantName} { ${routeFields} },`);
      if (unit.hasState) {
        const rawStateType = `${unit.stateModName}::${unit.stateType}`;
        const stateVariantType = boxPageState ? `Box<${rawStateType}>` : rawStateType;
        const stateInit = unit.hasNewConstructor
          ? boxPageState
            ? `Box::new(${rawStateType}::new(${clones}))`
            : `${rawStateType}::new(${clones})`
          : boxPageState
            ? "Box::default()"
            : `${rawStateType}::default()`;
        col.pageStateVariants.push(
          `    ${page.variantName} { state: ${stateVariantType}, ${stateFields} },`,
        );
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${routePatBindings} } => Self::${page.variantName} { state: ${stateInit}, ${paramAssigns} },`,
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
        col.pageStateVariants.push(`    ${page.variantName} { ${stateFields} },`);
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${routePatBindings} } => Self::${page.variantName} { ${paramAssigns} },`,
        );
        if (unit.hasMsg) {
          col.updateArms.push(`            AppMessage::${page.appMsgVariant}(_) => GpuiEffect::None,`);
        }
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
        ? [
            "    devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub,",
            "    devtools_active: bool,",
          ]
        : []),
    );

    {
      const __hoistLets = unit.hoistPool.emitLetStatements("    ");
      const __needsDark = /\b__draki_dark\b/.test(`${__hoistLets.join("\n")}\n${unit.body}`);
      col.viewFns.push(
        [
          "#[inline(never)]",
          "#[allow(unused_variables)]",
          `fn ${page.viewFnName}(`,
          ...fnParams,
          ") -> gpui::AnyElement {",
          ...(__needsDark ? ["    let __draki_dark = theme_mode.is_dark();"] : []),
          ...__hoistLets,
          `    ${unit.body}`,
          "}",
        ].join("\n"),
      );
    }
    if (unit.outliner) {
      col.viewFns.push(...unit.outliner.materializeHelperFns(fnParams));
    }

    const pageCallArgs: string[] = [];
    if (unit.hasState) pageCallArgs.push("state");
    if (pageParamsType) {
      pageCallArgs.push(
        `${pageParamsType} { ${page.params.map((p) => `${p}: __draki_param_${p}.as_str()`).join(", ")} }`,
      );
    }
    pageCallArgs.push(
      "router",
      "theme_ctx",
      "inputs",
      "window",
      "cx",
      ...(col.devtools ? ["devtools_hub", "devtools_active"] : []),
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

    const pagePatBindings = page.params.map((p) => `__param_${p}: __draki_param_${p}`).join(", ");
    const pat =
      !unit.hasState && page.params.length === 0
        ? `PageState::${page.variantName}`
        : !unit.hasState
          ? `PageState::${page.variantName} { ${pagePatBindings} }`
          : page.params.length === 0
            ? `PageState::${page.variantName}(state)`
            : `PageState::${page.variantName} { state, ${pagePatBindings} }`;
    const wildPat =
      !unit.hasState && page.params.length === 0
        ? `PageState::${page.variantName}`
        : !unit.hasState
          ? `PageState::${page.variantName} { .. }`
          : page.params.length === 0
            ? `PageState::${page.variantName}(_)`
            : `PageState::${page.variantName} { .. }`;
    pluginEventPages.push({
      pagePat: wildPat,
      moduleName: page.moduleName,
      appMsgVariant: page.appMsgVariant,
      contract: page.contract,
      isCombined: unit.isCombined,
      msgModName: unit.msgModName,
      messageType: unit.messageType,
    });
    col.viewArms.push(`            ${pat} => ${wrapExpr},`);

    if (col.hasAnyShortcuts) {
      const buildPageShortcutArmBody = (captureMode: boolean): {
        armBody: string[];
        needsPageOrParamBindings: boolean;
      } => {
        const armBody: string[] = [];
        const bindVar = captureMode ? "cap" : "msg";
        const checkLines = captureMode
          ? unit.shortcutCaptureCheckLines
          : unit.shortcutCheckLines;
        const errShortcutCall = errorMeta
          ? emitGpuiBoundaryShortcutCallExpr(errorMeta, "owned", captureMode)
          : undefined;
        const loadShortcutCall = loadingMeta
          ? emitGpuiBoundaryShortcutCallExpr(loadingMeta, "owned", captureMode)
          : undefined;
        const pageShortcutLines: string[] = [];
        const shouldOutlinePageShortcuts =
          !captureMode &&
          (unit.shortcutCheckBlocks.length >= SHORTCUT_OUTLINE_THRESHOLD ||
            (totalPageShortcuts >= SHORTCUT_OUTLINE_THRESHOLD &&
              unit.shortcutCheckBlocks.length > 0));
        if (shouldOutlinePageShortcuts) {
          if (pageParamsType) {
            pageShortcutLines.push(
              `                let params = ${pageParamsType} { ${page.params.map((p) => `${p}: __draki_param_${p}.as_str()`).join(", ")} };`,
            );
          }
          const stateSig = unit.hasState
            ? `state: &${unit.stateModName}::${unit.stateType}, `
            : "";
          const paramsSig = pageParamsType ? `params: ${pageParamsType}<'_>, ` : "";
          const callPrefix = [
            ...(unit.hasState ? ["state"] : []),
            ...(pageParamsType ? ["params"] : []),
            "event",
            "input_focused",
          ].join(", ");
          for (
            let ci = 0;
            ci < unit.shortcutCheckBlocks.length;
            ci += SHORTCUT_OUTLINE_CHUNK_SIZE
          ) {
            const chunkIdx = Math.floor(ci / SHORTCUT_OUTLINE_CHUNK_SIZE);
            const chunkFn = `match_page_${page.moduleName}_shortcut_${chunkIdx}`;
            const chunkBody = unit.shortcutCheckBlocks
              .slice(ci, ci + SHORTCUT_OUTLINE_CHUNK_SIZE)
              .flat()
              .map((line) => (line.startsWith("        ") ? line.slice(8) : line));
            col.pageShortcutHelperDefs.push(
              [
                "    #[inline(never)]",
                "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::too_many_arguments)]",
                `    fn ${chunkFn}(&self, ${stateSig}${paramsSig}event: draki_runtime::shortcut::ShortcutKeyEvent, input_focused: bool) -> Option<AppMessage> {`,
                "        let router = &self.router;",
                "        let theme_mode = self.theme_context();",
                ...chunkBody,
                "        None",
                "    }",
              ].join("\n"),
            );
            pageShortcutLines.push(
              `                if let Some(msg) = self.${chunkFn}(${callPrefix}) { return Some(msg); }`,
            );
          }
        } else {
          if (pageParamsType && checkLines.length > 0) {
            pageShortcutLines.push(
              `                let params = ${pageParamsType} { ${page.params.map((p) => `${p}: __draki_param_${p}.as_str()`).join(", ")} };`,
            );
          }
          pageShortcutLines.push(...checkLines);
        }

        const indentPageLines = (lines: readonly string[]): string[] =>
          lines.map((line) => `    ${line}`);

        if (errShortcutCall || loadShortcutCall || pageShortcutLines.length > 0) {
          if (errorMeta && loadingMeta) {
            armBody.push("                if router.error().is_some() {");
            if (errShortcutCall) {
              armBody.push(
                `                    if let Some(${bindVar}) = ${errShortcutCall} { return Some(${bindVar}); }`,
              );
            }
            armBody.push("                } else if router.is_loading() {");
            if (loadShortcutCall) {
              armBody.push(
                `                    if let Some(${bindVar}) = ${loadShortcutCall} { return Some(${bindVar}); }`,
              );
            }
            armBody.push("                } else {");
            armBody.push(...indentPageLines(pageShortcutLines));
            armBody.push("                }");
          } else if (errorMeta) {
            armBody.push("                if router.error().is_some() {");
            if (errShortcutCall) {
              armBody.push(
                `                    if let Some(${bindVar}) = ${errShortcutCall} { return Some(${bindVar}); }`,
              );
            }
            armBody.push("                } else {");
            armBody.push(...indentPageLines(pageShortcutLines));
            armBody.push("                }");
          } else if (loadingMeta) {
            armBody.push("                if router.is_loading() {");
            if (loadShortcutCall) {
              armBody.push(
                `                    if let Some(${bindVar}) = ${loadShortcutCall} { return Some(${bindVar}); }`,
              );
            }
            armBody.push("                } else {");
            armBody.push(...indentPageLines(pageShortcutLines));
            armBody.push("                }");
          } else {
            armBody.push(...pageShortcutLines);
          }
        }

        armBody.push(
          ...emitGpuiLayoutAndSlotShortcutChecks(
            page.layoutIndices,
            tree,
            slotMeta,
            col,
            "owned",
            "                ",
            captureMode,
          ),
        );

        const needsPageOrParamBindings =
          checkLines.length > 0 ||
          Boolean(errShortcutCall && errorMeta?.paramsType) ||
          Boolean(loadShortcutCall && loadingMeta?.paramsType) ||
          page.layoutIndices.some((idx) => Boolean(col.layoutShortcutHelpers[idx]?.paramsType));
        return { armBody, needsPageOrParamBindings };
      };

      const { armBody, needsPageOrParamBindings } = buildPageShortcutArmBody(false);
      if (armBody.length > 0) {
        const matchPat = needsPageOrParamBindings ? pat : wildPat;
        col.shortcutMatchArms.push(
          [`            ${matchPat} => {`, ...armBody, "            }"].join("\n"),
        );
      }
      const captureBuilt = buildPageShortcutArmBody(true);
      if (captureBuilt.armBody.length > 0) {
        const matchPat = captureBuilt.needsPageOrParamBindings ? pat : wildPat;
        col.shortcutCaptureMatchArms.push(
          [`            ${matchPat} => {`, ...captureBuilt.armBody, "            }"].join("\n"),
        );
      }
    }

    if (devtoolsCodeMap) {
      const routeEntry = devtoolsCodeMap.routes[pageIdx];
      const pattern = routeEntry?.pattern ?? formatRoutePattern(page.segments);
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
        `            ${wildPat} => (Some(${JSON.stringify(pattern)}.to_string()), ${layoutExpr}, ${slotExpr}),`,
      );
    }

    if (page.ir.window_title && page.ir.window_title.length > 0) {
      const titleRaw = emitOwnedTextChildren(page.ir.window_title, "Text", {
        ...(unit.isCombined ? { dataReceiver: "state.data", uiReceiver: "state.ui" } : {}),
        mode: { kind: "routed_page", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      const titleStrExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
      const paramBind = pageParamsType
        ? `let params = ${pageParamsType} { ${page.params.map((p) => `${p}: __draki_param_${p}.as_str()`).join(", ")} }; `
        : "";
      col.titleArms.push(`            ${pat} => { ${paramBind}${titleStrExpr} }`);
    }
  }

  const layoutResolverDefs: string[] = [];
  const layoutFromPathnameStmts: string[] = [];
  const layoutSyncStmts: string[] = [];
  for (const dyn of col.dynamicLayoutMetas) {
    const retType = formatParamTupleType(dyn.params.length);
    const patExpr = formatParamTupleExpr(dyn.params.map((p) => `__draki_param_${p}`));
    const stateInit = dyn.hasNewConstructor
      ? `${dyn.stateModName}::${dyn.stateType}::new(${dyn.params.map((p) => `__draki_param_${p}.clone()`).join(", ")})`
      : `${dyn.stateModName}::${dyn.stateType}::default()`;
    const paramAssigns = dyn.params.map((p) => `__param_${p}: __draki_param_${p}`).join(", ");
    const sameParamsCond = dyn.params
      .map((p) => `__cur.__param_${p} == __draki_param_${p}`)
      .join(" && ");
    const mountPush =
      dyn.hasMsg && dyn.hasOnMount
        ? [
            `                if let Some(__entry) = &mut self.${dyn.fieldName} {`,
            `                    __fx.push(__entry.state.on_mount().into_gpui_effect(AppMessage::${dyn.appMsgVariant}));`,
            "                }",
          ]
        : [];

    const matchingPages = tree.pages.filter((p) => p.layoutIndices.includes(dyn.layoutIdx));
    const routeMatchArms = matchingPages.map((p) => {
      const binds = dyn.params.map((name) => `${name}: __draki_param_${name}`).join(", ");
      const rest = p.params.length > dyn.params.length ? ", .." : "";
      const tupleVal = formatParamTupleExpr(dyn.params.map((name) => `__draki_param_${name}.clone()`));
      return `                Route::${p.variantName} { ${binds}${rest} } => Some(${tupleVal}),`;
    });
    const matchedRouteBody =
      routeMatchArms.length === 0
        ? ["            None"]
        : [
            "            match __draki_route {",
            ...routeMatchArms,
            ...(routeMatchArms.length < tree.pages.length ? ["                _ => None,"] : []),
            "            }",
          ];

    const lastMatchingNfIdx = scopedNotFounds.reduce(
      (last, meta, idx) => (meta.entry.layoutIndices.includes(dyn.layoutIdx) ? idx : last),
      -1,
    );
    const notFoundBody: string[] = [];
    if (lastMatchingNfIdx >= 0) {
      notFoundBody.push(
        "            let __draki_trimmed = pathname.trim_matches('/');",
        "            let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() { Vec::new() } else { __draki_trimmed.split('/').collect() };",
      );
      for (let i = 0; i <= lastMatchingNfIdx; i++) {
        const meta = scopedNotFounds[i]!;
        const { cond, paramBindings } = emitPrefixMatchCondition(meta.entry.segments);
        const includesLayout = meta.entry.layoutIndices.includes(dyn.layoutIdx);
        const retExpr = includesLayout
          ? `Some(${formatParamTupleExpr(dyn.params.map((name) => `__draki_param_${name}.to_string()`))})`
          : "None";
        if (cond) {
          notFoundBody.push(`            if ${cond} {`);
          if (includesLayout) {
            for (const b of paramBindings) {
              notFoundBody.push(`                ${b}`);
            }
          }
          notFoundBody.push(`                return ${retExpr};`);
          notFoundBody.push("            }");
        } else {
          if (includesLayout) {
            for (const b of paramBindings) {
              notFoundBody.push(`            ${b}`);
            }
          }
          notFoundBody.push(`            return ${retExpr};`);
        }
      }
      notFoundBody.push("            None");
    } else {
      notFoundBody.push("            None");
    }

    const resolverBody =
      routeMatchArms.length === 0 && lastMatchingNfIdx < 0
        ? ["        None"]
        : [
            "        if let Some(__draki_route) = route {",
            ...matchedRouteBody,
            "        } else {",
            ...notFoundBody,
            "        }",
          ];

    layoutResolverDefs.push(
      [
        "    #[allow(unused_variables, clippy::single_match, clippy::collapsible_if)]",
        `    fn __resolve_${dyn.fieldName}_params(route: Option<&Route>, pathname: &str) -> Option<${retType}> {`,
        ...resolverBody,
        "    }",
      ].join("\n"),
    );

    const dynCtor = dyn.boxState
      ? `Some(Box::new(${dyn.dynamicStateType} { state: ${stateInit}, ${paramAssigns} }))`
      : `Some(${dyn.dynamicStateType} { state: ${stateInit}, ${paramAssigns} })`;
    layoutFromPathnameStmts.push(
      [
        `        if let Some(${patExpr}) = Self::__resolve_${dyn.fieldName}_params(__draki_route.as_ref(), pathname) {`,
        `            this.${dyn.fieldName} = ${dynCtor};`,
        "        }",
      ].join("\n"),
    );

    layoutSyncStmts.push(
      [
        `        if let Some(${patExpr}) = Self::__resolve_${dyn.fieldName}_params(__draki_route.as_ref(), pathname) {`,
        `            let __same_params = matches!(&self.${dyn.fieldName}, Some(__cur) if ${sameParamsCond});`,
        "            if !__same_params {",
        `                self.${dyn.fieldName} = ${dynCtor};`,
        ...mountPush,
        "            }",
        "        } else {",
        `            self.${dyn.fieldName} = None;`,
        "        }",
      ].join("\n"),
    );
  }

  const initialPage = tree.pages[0]!;
  const initialUrl = emitInitialUrl(initialPage.segments);
  const initialFallbackRoute =
    initialPage.params.length === 0
      ? `Route::${initialPage.variantName}`
      : `Route::${initialPage.variantName} { ${initialPage.params.map((p) => `${p}: String::new()`).join(", ")} }`;

  const svgConsts = emitSvgPoolConstants(col.svgPool);
  const imageConsts = emitImagePoolConstants(col.imagePool, { inlineAssetMaxBytes });
  const lottieConsts = emitLottiePoolConstants(col.lottiePool);
  const motionConsts = emitGpuiMotionCurveConstants(col.motionCurves);
  const motionTrackConsts = emitGpuiMotionTrackConstants(col.motionTracks);
  const hexColorHelperLines = col.dynamicColorUsed.value ? emitDynamicHexColorHelper() : [];
  const transformHelperLines = col.dynamicTransformUsed.value ? emitDynamicTransformHelper() : [];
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
  const fontIncludeLines = collectReferencedFontAssets(allIrRoots).map((asset) => {
    if (shouldExternalizeAsset(asset.bytes.byteLength, inlineAssetMaxBytes)) {
      const relResPath = JSON.stringify(`draki-assets/fonts/${asset.fileName}`);
      return `            { #[cfg(not(target_arch = "wasm32"))] { let __p = draki_runtime::resource_path(${relResPath}); std::borrow::Cow::Owned(std::fs::read(&__p).unwrap_or_else(|e| panic!("failed to read bundled font {}: {e}", __p.display()))) } #[cfg(target_arch = "wasm32")] { std::borrow::Cow::Borrowed(include_bytes!(${relResPath}).as_slice()) } },`;
    }
    return `            std::borrow::Cow::Borrowed(include_bytes!(${JSON.stringify(`fonts/${asset.fileName}`)}).as_slice()),`;
  });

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
  const emitBoundaryTitleExpr = (meta: EmittedGpuiBoundaryMeta): string | undefined => {
    if (!meta.entry.ir.window_title || meta.entry.ir.window_title.length === 0) {
      return undefined;
    }
    const boundaryRecv = `self.boundaries.${meta.entry.fieldName}`;
    const raw = emitOwnedTextChildren(meta.entry.ir.window_title, "Text", {
      ...(meta.hasState
        ? meta.isCombined
          ? { dataReceiver: `${boundaryRecv}.data`, uiReceiver: `${boundaryRecv}.ui` }
          : { dataReceiver: boundaryRecv, uiReceiver: boundaryRecv }
        : {}),
      mode: { kind: "routed_page", pages: tree.pages },
      autoMessages: meta.autoMessages,
    });
    return raw.startsWith("format!(") ? raw : `(${raw}).to_string()`;
  };
  const anyNotFoundHasTitle = sortedNotFounds.some((m) =>
    Boolean(m.entry.ir.window_title && m.entry.ir.window_title.length > 0),
  );
  // Without per-page or not-found title arms, `title()` always yields `defaultTitleExpr`; when
  // that is a plain string literal, `render()` compares against it directly without allocating.
  const staticTitleLiteral =
    col.titleArms.length === 0 && !anyNotFoundHasTitle
      ? /^\(?("(?:[^"\\]|\\.)*")\)?\.to_string\(\)$/.exec(defaultTitleExpr)?.[1]
      : undefined;
  const notFoundTitleLines: string[] = [];
  if (anyNotFoundHasTitle) {
    let unconditionalScopedNfTitle = false;
    if (scopedNotFounds.length > 0) {
      notFoundTitleLines.push(
        "            let __draki_trimmed = router.pathname().trim_matches('/');",
        "            let __draki_segments: Vec<&str> = if __draki_trimmed.is_empty() { Vec::new() } else { __draki_trimmed.split('/').collect() };",
      );
      for (const meta of scopedNotFounds) {
        const nfTitle = emitBoundaryTitleExpr(meta);
        const { cond, paramBindings } = emitPrefixMatchCondition(meta.entry.segments);
        const retLines: string[] = [];
        if (nfTitle !== undefined) {
          if (meta.paramsType) {
            const fields = meta.entry.params
              .map((p) => `${p}: __draki_param_${p}`)
              .join(", ");
            retLines.push(`let params = ${meta.paramsType} { ${fields} };`);
          }
          retLines.push(`return ${nfTitle};`);
        } else {
          retLines.push(`return ${defaultTitleExpr};`);
        }
        if (cond) {
          notFoundTitleLines.push(`            if ${cond} {`);
          if (nfTitle !== undefined && meta.paramsType) {
            for (const b of paramBindings) notFoundTitleLines.push(`                ${b}`);
          }
          for (const r of retLines) notFoundTitleLines.push(`                ${r}`);
          notFoundTitleLines.push("            }");
        } else {
          if (nfTitle !== undefined && meta.paramsType) {
            for (const b of paramBindings) notFoundTitleLines.push(`            ${b}`);
          }
          for (const r of retLines) notFoundTitleLines.push(`            ${r}`);
          unconditionalScopedNfTitle = true;
          break;
        }
      }
    }
    if (!unconditionalScopedNfTitle) {
      const rootNfTitle = rootNotFound ? emitBoundaryTitleExpr(rootNotFound) : undefined;
      notFoundTitleLines.push(`            return ${rootNfTitle ?? defaultTitleExpr};`);
    }
  } else {
    notFoundTitleLines.push(`            return ${defaultTitleExpr};`);
  }
  const rootLayoutEntry = rootLayoutIdx >= 0 ? tree.layouts[rootLayoutIdx] : undefined;
  const initialPageHasTitle = Boolean(initialPage.ir.window_title?.length);
  const staticInitialPageTitle = extractStaticWindowTitle(initialPage.ir.window_title);
  const staticRootLayoutTitle = extractStaticWindowTitle(rootLayoutEntry?.ir.window_title);
  const hasDynamicInitialTitle = initialPageHasTitle
    ? staticInitialPageTitle === undefined
    : Boolean(rootLayoutEntry?.ir.window_title?.length && staticRootLayoutTitle === undefined);
  const staticInitialTitle =
    staticInitialPageTitle ?? staticRootLayoutTitle ?? windowTitle ?? "Draki App";
  const hasDynamicLayoutStates = col.layoutDynamicStateDefs.length > 0;

  const slotStateFields = slotMeta.map((s) => `    pub ${s.fieldName}: ${s.enumName},`);
  const slotInitFields = slotMeta.map(
    (s) => `            ${s.fieldName}: ${s.enumName}::from_pathname(pathname),`,
  );
  const slotMountExprs = slotMeta.map((s) => `self.${s.fieldName}.on_mount(pathname)`);
  const slotSyncExprs = slotMeta.map((s) => `self.${s.fieldName}.sync_for_pathname(pathname)`);
  const manifestConsts = devtoolsCodeMap
    ? [
        `const DRAKI_DEVTOOLS_BUILD_ID: u64 = ${formatRustBuildIdLiteral(devtoolsCodeMap.buildId)};`,
        "",
      ]
    : [];

  const pluginEventTail = emitVisiblePagePluginEventLines(pluginEventPages);
  const resolvedViewFns = col.viewFns.map((fn) => col.stylePool.resolveCode(fn));
  const styleHelperDefs = col.stylePool.emitHelperDefinitions();

  return [
    "// @generated by @draki/gpui-core (GPUI 0.3 + gpui-component 1.1) — DO NOT EDIT.",
    "#![allow(clippy::clone_on_copy, clippy::needless_borrows_for_generic_args, clippy::too_many_arguments, clippy::unnecessary_cast, clippy::useless_conversion, clippy::vec_init_then_push)]",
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
    ...(devtools ? [...emitGpuiCompactDevToolsHelpers(), ""] : []),
    ...manifestConsts,
    ...svgConsts,
    ...(svgConsts.length > 0 ? [""] : []),
    ...imageConsts,
    ...(imageConsts.length > 0 ? [""] : []),
    ...lottieConsts,
    ...(lottieConsts.length > 0 ? [""] : []),
    ...motionConsts,
    ...(motionConsts.length > 0 ? [""] : []),
    ...motionTrackConsts,
    ...(motionTrackConsts.length > 0 ? [""] : []),
    ...hexColorHelperLines,
    ...(hexColorHelperLines.length > 0 ? [""] : []),
    ...transformHelperLines,
    ...(transformHelperLines.length > 0 ? [""] : []),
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
    ...emitIsKnownPathnameFn(tree.pages),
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
    "impl AppMessage {",
    "    fn contains_theme_msg(&self) -> bool {",
    "        match self {",
    "            Self::Theme(_) | Self::HostCommand(AppCommand::Theme(_)) => true,",
    "            Self::Batch(items) => items.iter().any(Self::contains_theme_msg),",
    "            _ => false,",
    "        }",
    "    }",
    "",
    "    #[inline]",
    "    fn may_mutate_router(&self) -> bool {",
    "        match self {",
    "            AppMessage::Router(_) | AppMessage::HostCommand(_) => true,",
    "            AppMessage::Batch(items) => items.iter().any(Self::may_mutate_router),",
    "            _ => false,",
    "        }",
    "    }",
    "}",
    ...(hasAnyShortcuts
      ? [
          "",
          "#[allow(dead_code)]",
          "const DRAKI_DECLARED_SHORTCUTS: &[draki_runtime::shortcut::ShortcutBinding] = &[",
          ...declaredShortcutConsts,
          "];",
          "",
          "#[inline]",
          "fn __draki_is_declared_shortcut(shortcut: draki_runtime::shortcut::Shortcut) -> bool {",
          "    if shortcut",
          "        == draki_runtime::shortcut::Shortcut::new(",
          "            draki_runtime::shortcut::ShortcutModifiers::ALT,",
          "            draki_runtime::shortcut::KeyCode::ArrowLeft,",
          "        )",
          "        || shortcut",
          "            == draki_runtime::shortcut::Shortcut::new(",
          "                draki_runtime::shortcut::ShortcutModifiers::ALT,",
          "                draki_runtime::shortcut::KeyCode::ArrowRight,",
          "            )",
          "    {",
          "        return true;",
          "    }",
          "    DRAKI_DECLARED_SHORTCUTS",
          "        .iter()",
          "        .any(|binding| binding.matches_key(shortcut))",
          "}",
        ]
      : []),
    "",
    ...col.layoutDynamicStateDefs,
    ...(col.layoutDynamicStateDefs.length > 0 ? [""] : []),
    "#[derive(Debug, Default)]",
    "pub struct LayoutStates {",
    ...col.layoutStateFields,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl LayoutStates {",
    ...layoutResolverDefs,
    ...(layoutResolverDefs.length > 0 ? [""] : []),
    "    #[allow(unused_variables)]",
    "    pub fn from_pathname(pathname: &str) -> Self {",
    ...(hasDynamicLayoutStates
      ? [
          "        let __draki_route = Route::match_pathname(pathname);",
          "        let mut this = Self::default();",
          ...layoutFromPathnameStmts,
          "        this",
        ]
      : ["        Self::default()"]),
    "    }",
    "",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> GpuiEffect<AppMessage> {",
    ...(col.layoutMountExprs.length > 0
      ? [`        GpuiEffect::Batch(vec![${col.layoutMountExprs.join(", ")}])`]
      : ["        GpuiEffect::None"]),
    "    }",
    "",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn sync_for_pathname(&mut self, pathname: &str) -> GpuiEffect<AppMessage> {",
    ...(hasDynamicLayoutStates
      ? [
          "        let __draki_route = Route::match_pathname(pathname);",
          "        let mut __fx: Vec<GpuiEffect<AppMessage>> = Vec::new();",
          ...layoutSyncStmts,
          "        if __fx.is_empty() { GpuiEffect::None } else { GpuiEffect::Batch(__fx) }",
        ]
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
      ? [
          "        match self {",
          ...col.pageMountArms,
          ...(col.pageMountArms.length < col.pageStateVariants.length
            ? ["            _ => GpuiEffect::None,"]
            : []),
          "        }",
        ]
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
    "    pub system_theme: ThemeMode,",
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
    "    fn new_unmounted_with_url(initial_url: &str) -> Self {",
    "        let router = Router::new(Location::parse(initial_url));",
    `        let initial_route = router.current_route::<Route>().unwrap_or(${initialFallbackRoute});`,
    "        let pathname = router.pathname().to_string();",
    "        let layouts = LayoutStates::from_pathname(&pathname);",
    ...(hasBoundaryState ? ["        let boundaries = BoundaryStates::default();"] : []),
    "        let slots = ParallelSlotStates::from_pathname(&pathname);",
    "        let page = PageState::from_route(&initial_route);",
    "        Self {",
    "            router,",
    `            theme_pref: ${initThemePref},`,
    `            theme_mode: ${initThemeMode},`,
    `            system_theme: ${initThemeMode},`,
    "            layouts,",
    ...(hasBoundaryState ? ["            boundaries,"] : []),
    "            slots,",
    "            page,",
    "        }",
    "    }",
    "",
    "    fn mount(&mut self) -> GpuiEffect<AppMessage> {",
    "        let pathname = self.router.pathname().to_string();",
    "        let page_fx = if self.router.current_route::<Route>().is_some() {",
    "            self.page.on_mount(&pathname)",
    "        } else {",
    "            GpuiEffect::None",
    "        };",
    "        GpuiEffect::Batch(vec![",
    "            self.layouts.on_mount(&pathname),",
    ...(hasBoundaryState ? ["            self.boundaries.on_mount(&pathname),"] : []),
    "            self.slots.on_mount(&pathname),",
    "            page_fx,",
    "        ])",
    "    }",
    "",
    "    pub fn new() -> (Self, GpuiEffect<AppMessage>) {",
    `        Self::new_with_url(${JSON.stringify(initialUrl)})`,
    "    }",
    "",
    "    pub fn new_with_url(initial_url: &str) -> (Self, GpuiEffect<AppMessage>) {",
    "        let mut state = Self::new_unmounted_with_url(initial_url);",
    "        let effect = state.mount();",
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
          ...col.boundaryShortcutHelperDefs,
          ...(col.boundaryShortcutHelperDefs.length > 0 ? [""] : []),
          ...col.layoutShortcutHelperDefs,
          ...(col.layoutShortcutHelperDefs.length > 0 ? [""] : []),
          ...col.pageShortcutHelperDefs,
          ...(col.pageShortcutHelperDefs.length > 0 ? [""] : []),
          "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
          "    fn match_not_found_shortcut(",
          "        &self,",
          "        event: draki_runtime::shortcut::ShortcutKeyEvent,",
          "        input_focused: bool,",
          "    ) -> Option<AppMessage> {",
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          ...notFoundShortcutBody,
          "        None",
          "    }",
          "",
          "    #[allow(unused_variables, unreachable_patterns, clippy::needless_borrows_for_generic_args, clippy::single_match, clippy::collapsible_match, clippy::collapsible_if)]",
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
          "        } else if let Some(msg) = self.match_not_found_shortcut(event, input_focused) {",
          "            return Some(msg);",
          "        }",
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
    ...(col.titleArms.length > 0 || anyNotFoundHasTitle
      ? [
          "        if !Route::is_known_pathname(router.pathname()) {",
          ...notFoundTitleLines,
          "        }",
          ...(col.titleArms.length > 0
            ? [
                "        match &self.page {",
                ...col.titleArms,
                ...(hasExhaustiveTitleArms ? [] : [`            _ => ${defaultTitleExpr},`]),
                "        }",
              ]
            : [`        ${defaultTitleExpr}`]),
        ]
      : [`        ${defaultTitleExpr}`]),
    "    }",
    "",
    ...(hasAnyShortcuts
      ? [
          ...col.boundaryShortcutCaptureHelperDefs,
          ...(col.boundaryShortcutCaptureHelperDefs.length > 0 ? [""] : []),
          ...col.layoutShortcutCaptureHelperDefs,
          ...(col.layoutShortcutCaptureHelperDefs.length > 0 ? [""] : []),
          "    #[allow(unused_variables, clippy::needless_borrows_for_generic_args)]",
          "    fn should_capture_not_found_shortcut(",
          "        &self,",
          "        event: draki_runtime::shortcut::ShortcutKeyEvent,",
          "        input_focused: bool,",
          "    ) -> Option<bool> {",
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          ...notFoundShortcutCaptureBody,
          "        None",
          "    }",
          "",
          "    #[allow(unused_variables, unreachable_patterns, clippy::needless_borrows_for_generic_args, clippy::single_match, clippy::collapsible_match, clippy::collapsible_if)]",
          "    fn should_capture_shortcut_opt(",
          "        &self,",
          "        event: draki_runtime::shortcut::ShortcutKeyEvent,",
          "        input_focused: bool,",
          "    ) -> Option<bool> {",
          "        let router = &self.router;",
          "        let theme_mode = self.theme_context();",
          "        if router.current_route::<Route>().is_some() {",
          "            match &self.page {",
          ...col.shortcutCaptureMatchArms,
          "                _ => {}",
          "            }",
          "        } else {",
          "            return self.should_capture_not_found_shortcut(event, input_focused);",
          "        }",
          "        None",
          "    }",
          "",
          "    pub fn should_capture_shortcut(",
          "        &self,",
          "        event: draki_runtime::shortcut::ShortcutKeyEvent,",
          "        input_focused: bool,",
          "    ) -> bool {",
          "        self.should_capture_shortcut_opt(event, input_focused).unwrap_or(false)",
          "    }",
          "",
        ]
      : []),
    "    fn sync_route(&mut self, prev_route: Option<Route>) -> GpuiEffect<AppMessage> {",
    "        let pathname = self.router.pathname().to_string();",
    "        let layout_fx = self.layouts.sync_for_pathname(&pathname);",
    "        let slot_fx = self.slots.sync_for_pathname(&pathname);",
    "        let next_route = self.router.current_route::<Route>();",
    "        let page_fx = if next_route != prev_route {",
    "            if let Some(route) = next_route {",
    "                self.page = PageState::from_route(&route);",
    "                self.page.on_mount(&pathname)",
    "            } else {",
    "                GpuiEffect::None",
    "            }",
    "        } else {",
    "            GpuiEffect::None",
    "        };",
    "        GpuiEffect::Batch(vec![layout_fx, slot_fx, page_fx])",
    "    }",
    "",
    "    /// Applies a message to pure state and returns any deferred GPUI effect.",
    "    #[allow(clippy::unit_arg)]",
    "    pub fn apply(&mut self, msg: AppMessage) -> GpuiEffect<AppMessage> {",
    "        match msg {",
    "            AppMessage::Router(router_msg) => {",
    "                let prev_route = self.router.current_route::<Route>();",
    "                let prev_pathname = self.router.pathname().to_string();",
    "                let changed = match router_msg {",
    "                    RouterMessage::Push(loc) => self.router.navigate_checked(loc).did_navigate(),",
    "                    RouterMessage::Replace(loc) => self.router.replace_checked(loc).did_navigate(),",
    "                    RouterMessage::Back => self.router.back_checked().did_navigate(),",
    "                    RouterMessage::Forward => self.router.forward_checked().did_navigate(),",
    "                    RouterMessage::Jump(index) => self.router.jump_to_checked(index).did_navigate(),",
    "                    RouterMessage::SetLoading(loading) => {",
    "                        if self.router.is_loading() != loading {",
    "                            self.router.set_loading(loading);",
    "                            __draki_mark_dirty();",
    "                        }",
    "                        false",
    "                    }",
    "                    RouterMessage::SetError(err) => {",
    "                        if self.router.error() != err.as_deref() {",
    "                            self.router.set_error(err);",
    "                            __draki_mark_dirty();",
    "                        }",
    "                        false",
    "                    }",
    "                    RouterMessage::ClearError => {",
    "                        if self.router.error().is_some() {",
    "                            self.router.clear_error();",
    "                            __draki_mark_dirty();",
    "                        }",
    "                        false",
    "                    }",
    "                };",
    "                if changed {",
    "                    __draki_mark_dirty();",
    "                }",
    "                if changed && (self.router.pathname() != prev_pathname || self.router.current_route::<Route>() != prev_route) {",
    "                    self.sync_route(prev_route)",
    "                } else {",
    "                    GpuiEffect::None",
    "                }",
    "            }",
    "            AppMessage::Theme(theme_msg) => {",
    "                let prev_pref = self.theme_pref;",
    "                let prev_mode = self.theme_mode;",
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
    "                        self.theme_mode = self.system_theme;",
    "                    }",
    "                }",
    "                if self.theme_pref != prev_pref {",
    "                    draki_gpui_core::set_current_theme_preference(self.theme_pref);",
    "                }",
    "                if self.theme_pref != prev_pref || self.theme_mode != prev_mode {",
    "                    __draki_mark_dirty();",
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
    "            AppMessage::Batch(msgs) => {",
    "                let effects: Vec<GpuiEffect<AppMessage>> = msgs",
    "                    .into_iter()",
    "                    .map(|m| self.apply(m))",
    "                    .collect();",
    "                if effects.is_empty() {",
    "                    GpuiEffect::None",
    "                } else {",
    "                    GpuiEffect::Batch(effects)",
    "                }",
    "            }",
    "            AppMessage::Noop => GpuiEffect::None,",
    ...col.updateArms,
    "        }",
    "    }",
    "",
    "    /// Applies a message and returns `(effect, dirty)` so no-op dispatches can skip `cx.notify()`.",
    "    pub fn apply_tracked(&mut self, msg: AppMessage) -> (GpuiEffect<AppMessage>, bool) {",
    "        __DRAKI_DIRTY.store(false, std::sync::atomic::Ordering::Relaxed);",
    "        let fx = self.apply(msg);",
    "        let dirty = __DRAKI_DIRTY.swap(false, std::sync::atomic::Ordering::Relaxed) || !fx.is_none();",
    "        (fx, dirty)",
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
    "const __DRAKI_MAX_PENDING_PLUGIN_RESULTS: usize = 256;",
    "",
    "#[allow(dead_code)]",
    "static __DRAKI_NEXT_PLUGIN_REQUEST_ID: std::sync::atomic::AtomicU64 =",
    "    std::sync::atomic::AtomicU64::new(1);",
    "",
    "#[allow(dead_code)]",
    "fn __draki_next_plugin_request_id() -> String {",
    "    __DRAKI_NEXT_PLUGIN_REQUEST_ID",
    "        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)",
    "        .to_string()",
    "}",
    "",
    "#[allow(dead_code)]",
    "struct __DrakiPendingPluginResult {",
    "    id: String,",
    "    plugin: String,",
    "    command: String,",
    "    callback: __DrakiPluginResultCb,",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_is_plugin_result_kind(kind: &str) -> bool {",
    "    draki_runtime::is_plugin_result_kind(kind)",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_is_plugin_error_kind(kind: &str) -> bool {",
    "    draki_runtime::is_plugin_error_kind(kind)",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_extract_plugin_correlation_id(payload: &str) -> Option<String> {",
    "    draki_runtime::extract_plugin_correlation_id(payload)",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_match_pending_plugin_result(",
    "    pending: &[__DrakiPendingPluginResult],",
    "    reply: &PluginEvent,",
    ") -> Option<usize> {",
    "    if let Some(req_id) = __draki_extract_plugin_correlation_id(&reply.payload) {",
    "        return pending",
    "            .iter()",
    "            .position(|entry| entry.id == req_id && entry.plugin == reply.plugin);",
    "    }",
    "    pending.iter().position(|entry| {",
    "        entry.plugin == reply.plugin",
    "            && draki_runtime::plugin_event_matches_command(&reply.kind, &entry.command)",
    "    })",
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
    "#[allow(dead_code)]",
    "fn __draki_parse_plugin_result_payload(payload: &str) -> Option<String> {",
    "    let trimmed = payload.trim();",
    '    if trimmed.is_empty() || trimmed == "null" {',
    "        return None;",
    "    }",
    "    Some(draki_runtime::parse_plugin_result_payload(trimmed))",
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
    "    exclude_from_switcher: bool,",
    "    guards: Vec<std::sync::Arc<dyn RouteGuard>>,",
    "}",
    "",
    "#[allow(clippy::needless_update)]",
    "impl Default for AppBuilder {",
    "    fn default() -> Self {",
    "        Self {",
    "            lifecycle: std::sync::Mutex::new(__DrakiGpuiPendingLifecycle::new()),",
    `            exclude_from_switcher: ${excludeFromSwitcher},`,
    "            guards: Vec::new(),",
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
    "    pub fn exclude_from_switcher(mut self, enabled: bool) -> Self {",
    "        self.exclude_from_switcher = enabled;",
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
    "    fn with_lifecycle_op(&self, op: impl FnOnce(&mut AppLifecycle) + Send + 'static) {",
    "        let mut op = Some(op);",
    "        let shared = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            if let Some(s) = &pending.materialized {",
    "                Some(std::sync::Arc::clone(s))",
    "            } else {",
    '                pending.ops.push(Box::new(op.take().expect("lifecycle op populated")));',
    "                None",
    "            }",
    "        };",
    "        if let Some(s) = shared {",
    '            (op.take().expect("lifecycle op populated"))(&mut s.lock().expect("gpui app lifecycle mutex poisoned"));',
    "        }",
    "    }",
    "",
    "    pub fn on_boot<F>(self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext) -> Result<(), PluginError> + Send + 'static,",
    "    {",
    "        self.with_lifecycle_op(move |lc| { lc.on_boot(hook); });",
    "        self",
    "    }",
    "",
    "    pub fn on_window_ready<F>(self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext, &WindowHandleRef<'_>) -> Result<(), PluginError> + Send + 'static,",
    "    {",
    "        self.with_lifecycle_op(move |lc| { lc.on_window_ready(hook); });",
    "        self",
    "    }",
    "",
    "    pub fn on_event<F>(self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext, &SystemEvent) + Send + 'static,",
    "    {",
    "        self.with_lifecycle_op(move |lc| { lc.on_event(hook); });",
    "        self",
    "    }",
    "",
    "    pub fn on_shutdown<F>(self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext) + Send + 'static,",
    "    {",
    "        self.with_lifecycle_op(move |lc| { lc.on_shutdown(hook); });",
    "        self",
    "    }",
    "",
    "    pub fn add_listener(self, listener: std::sync::Arc<dyn SystemEventListener>) -> Self {",
    "        self.with_lifecycle_op(move |lc| { lc.add_listener(listener); });",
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
    "    pub fn handle(&self) -> AppHandle {",
    "        let shared = {",
    '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
    "            pending.materialize()",
    "        };",
    '        let guard = shared.lock().expect("gpui app lifecycle mutex poisoned");',
    "        guard.handle()",
    "    }",
    "",
    ...(hasDynamicInitialTitle
      ? [
          "    fn build_window_config_with_fallback(&self, fallback_title: &str) -> draki_gpui_core::WindowConfig {",
          "        let app_id = {",
          '            let pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
          "            pending.app_id.clone()",
          "        };",
          "        draki_gpui_core::WindowConfig::from_host_config(&self.window, fallback_title)",
          "            .app_id(app_id)",
          `            .default_theme(${initThemeMode})`,
          `            .accessory(${accessory})`,
          "            .exclude_from_switcher(self.exclude_from_switcher)",
          ...(fontIncludeLines.length > 0
            ? ["            .embedded_fonts(vec![", ...fontIncludeLines, "            ])"]
            : []),
          "    }",
          "",
          "    pub fn build_window_config(&self) -> draki_gpui_core::WindowConfig {",
          "        let fallback = if self.window.title.is_some() {",
          "            String::new()",
          "        } else {",
          `            AppState::new_unmounted_with_url(${JSON.stringify(initialUrl)}).title()`,
          "        };",
          "        self.build_window_config_with_fallback(&fallback)",
          "    }",
          "",
          "    pub fn run(self) {",
          "        let primary_initial_state = if self.window.title.is_none() {",
          `            Some(AppState::new_unmounted_with_url(${JSON.stringify(initialUrl)}))`,
          "        } else {",
          "            None",
          "        };",
          "        let fallback_title = primary_initial_state",
          "            .as_ref()",
          "            .map(AppState::title)",
          "            .unwrap_or_default();",
          "        let config = self.build_window_config_with_fallback(&fallback_title);",
          "        let primary_initial_state = std::cell::RefCell::new(primary_initial_state);",
          "        let primary_title_override = self.window.title.clone();",
          "        let route_guards = self.guards;",
          "        let shared = {",
          '            let mut pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
          "            pending.materialize()",
          "        };",
          "        let view_lifecycle = std::sync::Arc::clone(&shared);",
          "        draki_gpui_core::run_multi_window_app(",
          "            config,",
          "            shared,",
          "            move |open_ctx, window, cx| {",
          "                let is_primary = open_ctx.label == PRIMARY_WINDOW_LABEL;",
          "                let title_override = if is_primary {",
          "                    open_ctx.title_override.or_else(|| primary_title_override.clone())",
          "                } else {",
          "                    open_ctx.title_override",
          "                };",
          "                let prebuilt_state = if is_primary && open_ctx.initial_route.is_none() {",
          "                    primary_initial_state.borrow_mut().take()",
          "                } else {",
          "                    None",
          "                };",
          "                App::new_for_window(",
          "                    window,",
          "                    cx,",
          "                    std::sync::Arc::clone(&view_lifecycle),",
          "                    open_ctx.label,",
          "                    open_ctx.initial_route.as_deref(),",
          "                    title_override,",
          "                    &route_guards,",
          "                    prebuilt_state,",
          "                )",
          "            },",
          "            App::handle_host_command,",
          "        );",
          "    }",
        ]
      : [
          "    pub fn build_window_config(&self) -> draki_gpui_core::WindowConfig {",
          "        let app_id = {",
          '            let pending = self.lifecycle.lock().expect("gpui app builder mutex poisoned");',
          "            pending.app_id.clone()",
          "        };",
          `        draki_gpui_core::WindowConfig::from_host_config(&self.window, ${JSON.stringify(staticInitialTitle)})`,
          "            .app_id(app_id)",
          `            .default_theme(${initThemeMode})`,
          `            .accessory(${accessory})`,
          "            .exclude_from_switcher(self.exclude_from_switcher)",
          ...(fontIncludeLines.length > 0
            ? ["            .embedded_fonts(vec![", ...fontIncludeLines, "            ])"]
            : []),
          "    }",
          "",
          "    pub fn run(self) {",
          "        let config = self.build_window_config();",
          "        let primary_title_override = self.window.title.clone();",
          "        let route_guards = self.guards;",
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
          "                    &route_guards,",
          "                )",
          "            },",
          "            App::handle_host_command,",
          "        );",
          "    }",
        ]),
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
    "    pending_plugin_results: Vec<__DrakiPendingPluginResult>,",
    "    queued_follow_ups: std::collections::VecDeque<AppMessage>,",
    "    is_dispatching: bool,",
    ...(hasAnyShortcuts
      ? [
          "    shortcut_focus: gpui::FocusHandle,",
          "    held_shortcut_keys: std::collections::HashMap<draki_gpui_core::KeyCode, draki_gpui_core::ShortcutModifiers>,",
          "    shortcut_consumed_keydown: bool,",
          "    pending_bubble_shortcut: Option<AppMessage>,",
          "    _shortcut_sub: gpui::Subscription,",
          "    _shortcut_bubble_sub: gpui::Subscription,",
          "    _shortcut_activation_sub: gpui::Subscription,",
          "    _shortcut_focus_sub: gpui::Subscription,",
          "    _shortcut_focus_out_sub: gpui::Subscription,",
        ]
      : [`    ${focusField}: gpui::FocusHandle,`]),
    ...(devtools
      ? [
          "    devtools: draki_gpui_core::devtools::GpuiDevTools,",
          "    devtools_hub: std::sync::Arc<draki_gpui_core::draki_devtools::DevToolsHub>,",
          "    devtools_poller_running: bool,",
        ]
      : []),
    "}",
    "",
    "#[allow(dead_code, clippy::too_many_arguments)]",
    "impl App {",
    "    pub fn builder() -> AppBuilder {",
    "        AppBuilder::default()",
    "    }",
    "",
    "    pub fn new(window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> Self {",
    ...(hasDynamicInitialTitle
      ? [
          "        Self::new_inner(window, cx, None, PRIMARY_WINDOW_LABEL.to_string(), None, None, &[], None)",
        ]
      : [
          "        Self::new_inner(window, cx, None, PRIMARY_WINDOW_LABEL.to_string(), None, None, &[])",
        ]),
    "    }",
    "",
    "    fn new_for_window(",
    "        window: &mut gpui::Window,",
    "        cx: &mut gpui::Context<Self>,",
    "        lifecycle: std::sync::Arc<std::sync::Mutex<AppLifecycle>>,",
    "        window_label: String,",
    "        initial_route: Option<&str>,",
    "        title_override: Option<String>,",
    "        route_guards: &[std::sync::Arc<dyn RouteGuard>],",
    ...(hasDynamicInitialTitle ? ["        prebuilt_state: Option<AppState>,"] : []),
    "    ) -> Self {",
    ...(hasDynamicInitialTitle
      ? [
          "        Self::new_inner(window, cx, Some(lifecycle), window_label, initial_route, title_override, route_guards, prebuilt_state)",
        ]
      : [
          "        Self::new_inner(window, cx, Some(lifecycle), window_label, initial_route, title_override, route_guards)",
        ]),
    "    }",
    "",
    "    fn new_inner(",
    "        window: &mut gpui::Window,",
    "        cx: &mut gpui::Context<Self>,",
    "        lifecycle: Option<std::sync::Arc<std::sync::Mutex<AppLifecycle>>>,",
    "        window_label: String,",
    "        initial_route: Option<&str>,",
    "        title_override: Option<String>,",
    "        route_guards: &[std::sync::Arc<dyn RouteGuard>],",
    ...(hasDynamicInitialTitle ? ["        prebuilt_state: Option<AppState>,"] : []),
    "    ) -> Self {",
    ...(hasDynamicInitialTitle
      ? [
          "        let mut state = if let Some(prebuilt) = prebuilt_state {",
          "            prebuilt",
          "        } else {",
          `            AppState::new_unmounted_with_url(initial_route.unwrap_or(${JSON.stringify(initialUrl)}))`,
          "        };",
        ]
      : [
          `        let mut state = AppState::new_unmounted_with_url(initial_route.unwrap_or(${JSON.stringify(initialUrl)}));`,
        ]),
    "        for guard in route_guards {",
    "            state.router.add_guard(std::sync::Arc::clone(guard));",
    "        }",
    "        let effect = state.mount();",
    "        state.system_theme = draki_gpui_core::from_window_appearance(window.appearance());",
    "        if let Some(shared_pref) = draki_gpui_core::current_theme_preference() {",
    "            state.theme_pref = shared_pref;",
    "            match shared_pref {",
    "                ThemePreference::Light => state.theme_mode = ThemeMode::Light,",
    "                ThemePreference::Dark => state.theme_mode = ThemeMode::Dark,",
    "                ThemePreference::System => state.theme_mode = state.system_theme,",
    "            }",
    "        }",
    "        if matches!(state.theme_pref, ThemePreference::System) {",
    "            state.theme_mode = draki_gpui_core::sync_system_theme(Some(window), cx);",
    "            state.system_theme = state.theme_mode;",
    "        } else {",
    "            draki_gpui_core::apply_theme(state.theme_mode, Some(window), cx);",
    "        }",
    "        let __theme_window_id = window.window_handle().window_id();",
    "        let __theme_weak = cx.weak_entity();",
    "        draki_gpui_core::boot::register_window_theme_listener(",
    "            __theme_window_id,",
    "            move |pref, mode, sys_mode, cx| {",
    "                if let Some(entity) = __theme_weak.upgrade() {",
    "                    entity.update(cx, |app, cx| {",
    "                        app.state.theme_pref = pref;",
    "                        app.state.theme_mode = mode;",
    "                        app.state.system_theme = sys_mode;",
    ...(devtools ? ["                        app.sync_devtools();"] : []),
    "                        cx.notify();",
    "                    });",
    "                }",
    "            },",
    "        );",
    "        cx.observe_window_appearance(window, |this, window, cx| {",
    "            let next_sys = draki_gpui_core::from_window_appearance(window.appearance());",
    "            this.state.system_theme = next_sys;",
    "            if matches!(this.state.theme_pref, ThemePreference::System) {",
    "                let prev = this.state.theme_mode;",
    "                let resolved = draki_gpui_core::sync_system_theme(Some(window), cx);",
    "                this.state.theme_mode = resolved;",
    "                this.state.system_theme = resolved;",
    "                if resolved != prev {",
    "                    draki_gpui_core::boot::broadcast_theme_to_other_windows(",
    "                        Some(window.window_handle().window_id()),",
    "                        this.state.theme_pref,",
    "                        resolved,",
    "                        resolved,",
    "                        cx,",
    "                    );",
    "                    this.notify_lifecycle_event(&SystemEvent::ThemeChanged(resolved));",
    "                }",
    ...(devtools ? ["                this.sync_devtools_window(window);"] : []),
    "                cx.notify();",
    "            }",
    "        })",
    "        .detach();",
    "        let last_title = title_override.clone().unwrap_or_else(|| state.title());",
    "        window.set_window_title(&last_title);",
    ...(devtools
      ? [
          "        let devtools = if window_label == PRIMARY_WINDOW_LABEL",
          "            && !draki_gpui_core::devtools::has_shared_lease()",
          "        {",
          "            draki_gpui_core::devtools::GpuiDevTools::with_build_id(&last_title, DRAKI_DEVTOOLS_BUILD_ID)",
          "        } else {",
          "            draki_gpui_core::devtools::GpuiDevTools::attach_shared_with_build_id(&last_title, DRAKI_DEVTOOLS_BUILD_ID)",
          "        };",
          "        let devtools_hub = std::sync::Arc::clone(devtools.hub());",
        ]
      : []),
    ...(hasAnyShortcuts
      ? [
          "        let shortcut_focus = cx.focus_handle().tab_stop(false);",
          "        window.focus(&shortcut_focus, cx);",
          "        let __shortcut_window_id = window.window_handle().window_id();",
          "        let __shortcut_app = cx.weak_entity();",
          "        let _shortcut_sub = cx.intercept_keystrokes(move |ev, window, cx| {",
          "            if window.window_handle().window_id() != __shortcut_window_id {",
          "                return;",
          "            }",
          "            let Some(entity) = __shortcut_app.upgrade() else {",
          "                return;",
          "            };",
          "            let Some(mut key_event) = draki_gpui_core::shortcut::keystroke_to_shortcut_event(&ev.keystroke, false) else {",
          "                let needs_reset = {",
          "                    let app = entity.read(cx);",
          "                    app.shortcut_consumed_keydown || app.pending_bubble_shortcut.is_some()",
          "                };",
          "                if needs_reset {",
          "                    entity.update(cx, |app, _cx| {",
          "                        app.shortcut_consumed_keydown = false;",
          "                        app.pending_bubble_shortcut = None;",
          "                    });",
          "                }",
          "                return;",
          "            };",
          "            if !__draki_is_declared_shortcut(key_event.shortcut) {",
          "                let needs_reset = {",
          "                    let app = entity.read(cx);",
          "                    app.shortcut_consumed_keydown || app.pending_bubble_shortcut.is_some()",
          "                };",
          "                if needs_reset {",
          "                    entity.update(cx, |app, _cx| {",
          "                        app.shortcut_consumed_keydown = false;",
          "                        app.pending_bubble_shortcut = None;",
          "                    });",
          "                }",
          "                return;",
          "            }",
          "            let (matched, should_capture) = entity.update(cx, |app, cx| {",
          "                let prev_mods = app",
          "                    .held_shortcut_keys",
          "                    .insert(key_event.shortcut.key(), key_event.shortcut.modifiers());",
          "                let is_repeat = prev_mods == Some(key_event.shortcut.modifiers());",
          "                key_event.repeat = is_repeat;",
          "                let input_focused = app.inputs.has_focused_input(window, cx);",
          "                let matched = app.state.match_shortcut(key_event, input_focused);",
          "                let should_capture = matched.is_some()",
          "                    && app.state.should_capture_shortcut(key_event, input_focused);",
          "                app.shortcut_consumed_keydown = should_capture;",
          "                app.pending_bubble_shortcut = None;",
          "                (matched, should_capture)",
          "            });",
          "            if let Some(msg) = matched {",
          "                if should_capture {",
          "                    cx.stop_propagation();",
          "                    window.prevent_default();",
          "                    entity.update(cx, |app, cx| {",
          "                        app.dispatch(msg, window, cx);",
          "                    });",
          "                } else {",
          "                    entity.update(cx, |app, _cx| {",
          "                        app.pending_bubble_shortcut = Some(msg);",
          "                    });",
          "                }",
          "            }",
          "        });",
          "        let _shortcut_bubble_sub = cx.observe_keystrokes(move |this, ev, window, cx| {",
          "            if window.window_handle().window_id() != __shortcut_window_id {",
          "                return;",
          "            }",
          "            if let Some(msg) = this.pending_bubble_shortcut.take()",
          "                && ev.action.is_none()",
          "            {",
          "                window.prevent_default();",
          "                this.dispatch(msg, window, cx);",
          "            }",
          "        });",
          "        let _shortcut_activation_sub = cx.observe_window_activation(window, |this, window, _cx| {",
          "            if !window.is_window_active() {",
          "                this.held_shortcut_keys.clear();",
          "                this.shortcut_consumed_keydown = false;",
          "                this.pending_bubble_shortcut = None;",
          "            }",
          "        });",
          "        let _shortcut_focus_sub = cx.on_focus_lost(window, |this, window, cx| {",
          "            this.shortcut_consumed_keydown = false;",
          "            this.pending_bubble_shortcut = None;",
          "            if window.focused(cx).is_none()",
          "                && let Some(target) = window.focus_lost_restore_target(cx)",
          "                && this.shortcut_focus.contains(&target, window)",
          "            {",
          "                window.focus(&target, cx);",
          "                window.defer(cx, |window, _| window.refresh());",
          "            }",
          "        });",
          "        let _shortcut_focus_out_sub = cx.on_focus_out(&shortcut_focus, window, |this, _ev, window, cx| {",
          "            this.shortcut_consumed_keydown = false;",
          "            this.pending_bubble_shortcut = None;",
          "            if window.focused(cx).is_some() && !this.shortcut_focus.contains_focused(window, cx) {",
          "                this.held_shortcut_keys.clear();",
          "            }",
          "        });",
        ]
      : [
          `        let ${focusField} = cx.focus_handle().tab_stop(false);`,
          `        window.focus(&${focusField}, cx);`,
          "        cx.on_focus_lost(window, |this, window, cx| {",
          "            if window.focused(cx).is_none()",
          "                && let Some(target) = window.focus_lost_restore_target(cx)",
          `                && this.${focusField}.contains(&target, window)`,
          "            {",
          "                window.focus(&target, cx);",
          "                window.defer(cx, |window, _| window.refresh());",
          "            }",
          "        })",
          "        .detach();",
        ]),
    "        let mut app = Self {",
    "            state,",
    "            inputs: draki_gpui_core::InputHost::new(),",
    "            window_label,",
    "            last_title,",
    "            title_override,",
    "            lifecycle,",
    "            pending_plugin_results: Vec::new(),",
    "            queued_follow_ups: std::collections::VecDeque::new(),",
    "            is_dispatching: false,",
    ...(hasAnyShortcuts
      ? [
          "            shortcut_focus,",
          "            held_shortcut_keys: std::collections::HashMap::new(),",
          "            shortcut_consumed_keydown: false,",
          "            pending_bubble_shortcut: None,",
          "            _shortcut_sub,",
          "            _shortcut_bubble_sub,",
          "            _shortcut_activation_sub,",
          "            _shortcut_focus_sub,",
          "            _shortcut_focus_out_sub,",
        ]
      : [`            ${focusField},`]),
    ...(devtools
      ? [
          "            devtools,",
          "            devtools_hub,",
          "            devtools_poller_running: false,",
        ]
      : []),
    "        };",
    ...(devtools ? ["        app.sync_devtools_window(window);"] : []),
    "        app.run_effect(effect, Some(window), cx);",
    "        while let Some(follow_up) = app.queued_follow_ups.pop_front() {",
    "            app.dispatch(follow_up, window, cx);",
    "        }",
    ...(devtools
      ? [
          "        app.sync_devtools_window(window);",
          "        app.start_devtools_poller(window, cx);",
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
          "        self.sync_devtools_inner(None);",
          "    }",
          "",
          "    fn sync_devtools_window(&self, window: &gpui::Window) {",
          "        let viewport = window.viewport_size();",
          "        self.sync_devtools_inner(Some((",
          "            window.is_window_active(),",
          "            f32::from(viewport.width),",
          "            f32::from(viewport.height),",
          "        )));",
          "    }",
          "",
          "    fn sync_devtools_inner(&self, window_metrics: Option<(bool, f32, f32)>) {",
          "        if !self.devtools_hub.is_active() {",
          "            return;",
          "        }",
          "        let page_debug = format!(\"{:#?}\", self.state.page);",
          "        let (focused, viewport_width, viewport_height) = window_metrics.unwrap_or_else(|| {",
          "            let existing_live = self.devtools_hub.live_windows();",
          "            let focused = existing_live.focused_window.as_deref() == Some(self.window_label.as_str());",
          "            let (vw, vh) = existing_live",
          "                .windows",
          "                .iter()",
          "                .find(|w| w.label == self.window_label)",
          "                .map(|w| (w.viewport_width, w.viewport_height))",
          "                .unwrap_or((0.0, 0.0));",
          "            (focused, vw, vh)",
          "        });",
          "        self.devtools_hub.upsert_window_info(",
          "            draki_gpui_core::draki_devtools::LiveWindowInfo {",
          "                label: self.window_label.clone(),",
          "                title: self.last_title.clone(),",
          "                route: self.state.router.current().to_url(),",
          "                visible: true,",
          "                focused,",
          "                viewport_width,",
          "                viewport_height,",
          "                frame_seq: 0,",
          "                page_state_debug: page_debug.clone(),",
          "            },",
          "        );",
          "        self.devtools_hub.update_theme(self.state.theme_mode, self.state.theme_pref);",
          "        let should_sync_snapshot = if self.window_label == PRIMARY_WINDOW_LABEL {",
          "            true",
          "        } else {",
          "            let live = self.devtools_hub.live_windows();",
          "            if live.windows.iter().any(|w| w.label == PRIMARY_WINDOW_LABEL) {",
          "                false",
          "            } else if let Some(ref focused_label) = live.focused_window",
          "                && live.windows.iter().any(|w| w.label == *focused_label)",
          "            {",
          "                focused_label == &self.window_label",
          "            } else {",
          "                live.windows",
          "                    .first()",
          "                    .is_some_and(|w| w.label == self.window_label)",
          "            }",
          "        };",
          "        if should_sync_snapshot {",
          "            let (matched, active_layouts, active_slots): (Option<String>, Vec<String>, Vec<String>) =",
          "                if Route::is_known_pathname(self.state.router.pathname()) {",
          "                    match &self.state.page {",
          ...col.devtoolsRouteMetaArms,
          "                    }",
          "                } else {",
          "                    (None, Vec::new(), Vec::new())",
          "                };",
          "            self.devtools_hub.update_router(&self.state.router, matched, active_layouts, active_slots);",
          "            self.devtools_hub.update_state(",
          "                page_debug,",
          "                format!(\"{:#?}\", self.state.layouts),",
          "                format!(\"{:#?}\", self.state.slots),",
          "            );",
          "        }",
          "    }",
          "",
          "    #[inline(never)]",
          "    fn poll_devtools_tick(",
          "        app: &mut Self,",
          "        window: &mut gpui::Window,",
          "        cx: &mut gpui::Context<Self>,",
          "        had_active_overlay: &mut bool,",
          "        poll_duration: &mut std::time::Duration,",
          "    ) {",
          "        app.sync_devtools_window(window);",
          "        let cmds = app.devtools_hub.drain_commands_for_window(&app.window_label);",
          "        let mut needs_refresh = false;",
          "        for cmd in cmds {",
          "            match draki_gpui_core::devtools::map_command(cmd) {",
          "                draki_gpui_core::devtools::GpuiDevToolsAction::Router(rm) => {",
          "                    app.dispatch(AppMessage::Router(rm), window, cx);",
          "                }",
          "                draki_gpui_core::devtools::GpuiDevToolsAction::Theme(tm) => {",
          "                    app.dispatch(AppMessage::Theme(tm), window, cx);",
          "                }",
          "                draki_gpui_core::devtools::GpuiDevToolsAction::Input(input_ev) => {",
          "                    draki_gpui_core::recorder::inject_input(window, cx, input_ev);",
          "                    needs_refresh = true;",
          "                }",
          "                draki_gpui_core::devtools::GpuiDevToolsAction::FocusWindow => {",
          "                    cx.activate(true);",
          "                    window.activate_window();",
          "                    app.devtools_hub.set_focused_window_label(&app.window_label);",
          "                    needs_refresh = true;",
          "                }",
          "                draki_gpui_core::devtools::GpuiDevToolsAction::CloseWindow => {",
          "                    window.remove_window();",
          "                    return;",
          "                }",
          "                draki_gpui_core::devtools::GpuiDevToolsAction::FocusInput(id) => {",
          "                    window.activate_window();",
          "                    app.inputs.focus_by_id(&id, window, cx);",
          "                    needs_refresh = true;",
          "                }",
          "                draki_gpui_core::devtools::GpuiDevToolsAction::ClickNode { test_id, button } => {",
          "                    draki_gpui_core::recorder::inject_click_node(",
          "                        window,",
          "                        cx,",
          "                        &app.devtools_hub,",
          "                        &app.window_label,",
          "                        &test_id,",
          "                        button,",
          "                    );",
          "                    needs_refresh = true;",
          "                }",
          "                draki_gpui_core::devtools::GpuiDevToolsAction::TypeInto { test_id, text, clear } => {",
          "                    window.activate_window();",
          "                    let focused = app.inputs.focus_by_id(&test_id, window, cx);",
          "                    draki_gpui_core::recorder::inject_type_into_node(",
          "                        window,",
          "                        cx,",
          "                        &app.devtools_hub,",
          "                        &app.window_label,",
          "                        &test_id,",
          "                        text,",
          "                        clear,",
          "                        !focused,",
          "                    );",
          "                    needs_refresh = true;",
          "                }",
          "                draki_gpui_core::devtools::GpuiDevToolsAction::Refresh => {",
          "                    needs_refresh = true;",
          "                }",
          "            }",
          "        }",
          "        app.devtools.sync_recorder_for_window(window, &app.window_label, &app.last_title);",
          "        let _ = app.devtools.capture_gpu_frame_for_window_if_due(window, &app.window_label);",
          "        app.devtools.fulfill_screenshot_requests(window, &app.window_label, &app.last_title);",
          "        let active_session = app.devtools_hub.is_overlay_enabled()",
          "            || app.devtools_hub.is_recording()",
          "            || app.devtools_hub.has_pending_screenshot_requests();",
          "        *poll_duration = if active_session {",
          "            std::time::Duration::from_millis(25)",
          "        } else {",
          "            std::time::Duration::from_millis(50)",
          "        };",
          "        let has_active_overlay = if app.devtools_hub.is_overlay_enabled()",
          "            || app.devtools_hub.is_recording()",
          "        {",
          "            let overlay = app.devtools_hub.live_pointer_overlay();",
          "            !overlay.trail.is_empty()",
          "                || !overlay.ripples.is_empty()",
          "                || !overlay.recent_keys.is_empty()",
          "        } else {",
          "            false",
          "        };",
          "        if has_active_overlay || *had_active_overlay {",
          "            needs_refresh = true;",
          "        }",
          "        *had_active_overlay = has_active_overlay;",
          "        if needs_refresh {",
          "            window.refresh();",
          "            cx.notify();",
          "        }",
          "    }",
          "",
          "    fn start_devtools_poller(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) {",
          "        if self.devtools_poller_running || !self.devtools.should_poll() {",
          "            return;",
          "        }",
          "        self.devtools_poller_running = true;",
          "        let poller_guard = self.devtools_hub.register_live_poller();",
          "        cx.spawn_in(window, async move |this, cx| {",
          "            let _poller_guard = poller_guard;",
          "            let mut had_active_overlay = false;",
          "            let mut poll_duration = std::time::Duration::from_millis(50);",
          "            loop {",
          "                cx.background_executor().timer(poll_duration).await;",
          "                let Some(entity) = this.upgrade() else {",
          "                    break;",
          "                };",
          "                let mut keep_polling = true;",
          "                let updated = entity.update_in(cx, |app, window, cx| {",
          "                    if !app.devtools.should_poll() {",
          "                        app.devtools_poller_running = false;",
          "                        keep_polling = false;",
          "                        return;",
          "                    }",
          "                    Self::poll_devtools_tick(app, window, cx, &mut had_active_overlay, &mut poll_duration);",
          "                });",
          "                if updated.is_err() || !keep_polling {",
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
    ...emitFocusInputCommandLines(focusField),
    "            AppCommand::Plugin(reply) => {",
    "                let result_msg = if __draki_is_plugin_result_kind(&reply.kind) {",
    "                    __draki_match_pending_plugin_result(&self.pending_plugin_results, &reply).map(|idx| {",
    "                        let entry = self.pending_plugin_results.remove(idx);",
    "                        (entry.callback)(__draki_parse_plugin_result_payload(&reply.payload))",
    "                    })",
    "                } else if __draki_is_plugin_error_kind(&reply.kind) {",
    "                    if let Some(idx) = __draki_match_pending_plugin_result(&self.pending_plugin_results, &reply) {",
    "                        let _ = self.pending_plugin_results.remove(idx);",
    "                    }",
    "                    None",
    "                } else {",
    "                    None",
    "                };",
    "                if let Some(next_msg) = result_msg {",
    "                    self.dispatch(next_msg, window, cx);",
    ...pluginEventTail,
    "            }",
    "            other => self.dispatch(AppMessage::HostCommand(other), window, cx),",
    "        }",
    "    }",
    "",
    "    pub fn dispatch(&mut self, msg: AppMessage, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) {",
    "        self.dispatch_inner(msg, Some(window), cx);",
    "    }",
    "",
    "    fn dispatch_async(&mut self, msg: AppMessage, cx: &mut gpui::Context<Self>) {",
    "        self.dispatch_inner(msg, None, cx);",
    "    }",
    "",
    "    fn dispatch_inner(&mut self, msg: AppMessage, mut window: Option<&mut gpui::Window>, cx: &mut gpui::Context<Self>) {",
    "        if self.is_dispatching {",
    "            self.queued_follow_ups.push_back(msg);",
    "            return;",
    "        }",
    "        self.is_dispatching = true;",
    "        let mut dirty = false;",
    "        let mut current = Some(msg);",
    "        while let Some(step_msg) = current.take().or_else(|| self.queued_follow_ups.pop_front()) {",
    ...(devtools
      ? [
          "            let __dt_active = self.devtools_hub.is_active();",
          "            let __dt_trace = if __dt_active {",
          "                let __dt_kind = match &step_msg {",
          "                    AppMessage::Router(_) | AppMessage::HostCommand(AppCommand::Navigate(_) | AppCommand::Replace(_) | AppCommand::Back | AppCommand::Forward) => \"router\",",
          "                    AppMessage::Theme(_) | AppMessage::HostCommand(AppCommand::Theme(_)) => \"theme\",",
          "                    _ => \"action\",",
          "                };",
          "                Some((std::time::Instant::now(), __dt_kind, format!(\"{step_msg:?}\"), self.state.router.current().to_url()))",
          "            } else {",
          "                None",
          "            };",
        ]
      : []),
    "            let prev_path = if step_msg.may_mutate_router() {",
    "                Some(self.state.router.pathname().to_string())",
    "            } else {",
    "                None",
    "            };",
    "            let prev_theme = self.state.theme_mode;",
    "            let is_theme_msg = step_msg.contains_theme_msg();",
    "            let (effect, mut step_dirty) = self.state.apply_tracked(step_msg);",
    "            if is_theme_msg && (step_dirty || matches!(self.state.theme_pref, ThemePreference::System)) {",
    "                if matches!(self.state.theme_pref, ThemePreference::System) {",
    "                    self.state.theme_mode = draki_gpui_core::sync_system_theme(window.as_deref_mut(), cx);",
    "                    self.state.system_theme = self.state.theme_mode;",
    "                    if self.state.theme_mode != prev_theme {",
    "                        step_dirty = true;",
    "                    }",
    "                } else {",
    "                    draki_gpui_core::apply_theme(self.state.theme_mode, window.as_deref_mut(), cx);",
    "                }",
    "                if step_dirty {",
    "                    draki_gpui_core::boot::broadcast_theme_to_other_windows(",
    "                        window.as_deref().map(|w| w.window_handle().window_id()),",
    "                        self.state.theme_pref,",
    "                        self.state.theme_mode,",
    "                        self.state.system_theme,",
    "                        cx,",
    "                    );",
    "                }",
    "            }",
    "            if let Some(prev_path) = prev_path",
    "                && self.state.router.pathname() != prev_path",
    "            {",
    "                let next_path = self.state.router.pathname().to_string();",
    "                step_dirty = true;",
    "                self.notify_lifecycle_event(&SystemEvent::RouteChanged { pathname: next_path });",
    "            }",
    "            if self.state.theme_mode != prev_theme {",
    "                step_dirty = true;",
    "                self.notify_lifecycle_event(&SystemEvent::ThemeChanged(self.state.theme_mode));",
    "            }",
    "            dirty |= step_dirty;",
    ...(devtools
      ? [
          "            if let Some((__dt_start, __dt_kind, __dt_label, __dt_route_before)) = __dt_trace {",
          "                let __dt_route_after = self.state.router.current().to_url();",
          "                let __dt_elapsed_us = u64::try_from(__dt_start.elapsed().as_micros()).unwrap_or(u64::MAX);",
          "                self.devtools.hub().record_action(__dt_kind, __dt_label, __dt_elapsed_us, __dt_route_before, __dt_route_after);",
          "                if let Some(w) = window.as_deref() {",
          "                    self.sync_devtools_window(w);",
          "                } else {",
          "                    self.sync_devtools();",
          "                }",
          "            }",
        ]
      : []),
    "            self.run_effect(effect, window.as_deref_mut(), cx);",
    "        }",
    "        self.is_dispatching = false;",
    "        if dirty {",
    "            cx.notify();",
    "        }",
    "    }",
    "",
    "    fn run_effect(&mut self, effect: GpuiEffect<AppMessage>, window: Option<&mut gpui::Window>, cx: &mut gpui::Context<Self>) {",
    "        match effect {",
    "            GpuiEffect::None => {}",
    "            GpuiEffect::ClipboardWrite(text) => {",
    "                if let Some(__hub) = draki_runtime::mock_io::global_hub() {",
    "                    __hub.clipboard_write(&text);",
    "                } else {",
    "                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));",
    "                }",
    "            }",
    "            GpuiEffect::ClipboardRead(cb) => {",
    "                let text = if let Some(__hub) = draki_runtime::mock_io::global_hub() {",
    "                    let __v = __hub.clipboard_read();",
    "                    if __v.is_empty() { None } else { Some(__v) }",
    "                } else {",
    "                    cx.read_from_clipboard().and_then(|item| item.text())",
    "                };",
    "                self.queued_follow_ups.push_back(cb(text));",
    "                let _ = window;",
    "            }",
    "            GpuiEffect::Focus(id) => {",
    "                if let Some(win) = window {",
    "                    self.inputs.focus_by_id(&id, win, cx);",
    "                }",
    "            }",
    "            GpuiEffect::FocusNext => {",
    "                if let Some(win) = window {",
    "                    draki_gpui_core::InputHost::focus_next(win, cx);",
    "                }",
    "            }",
    "            GpuiEffect::FocusPrevious => {",
    "                if let Some(win) = window {",
    "                    draki_gpui_core::InputHost::focus_previous(win, cx);",
    "                }",
    "            }",
    "            GpuiEffect::Blur => {",
    "                if let Some(win) = window {",
    `                    win.focus(&self.${focusField}, cx);`,
    "                }",
    "            }",
    "            GpuiEffect::SnapToEnd(id) => {",
    "                self.inputs.snap_to_end(&id);",
    "                cx.notify();",
    "            }",
    "            GpuiEffect::PluginEffect { event, on_result } => {",
    "                if let Some(cb) = on_result {",
    "                    let req_id = draki_runtime::extract_plugin_correlation_id(&event.payload)",
    "                        .unwrap_or_else(__draki_next_plugin_request_id);",
    "                    if self.pending_plugin_results.len() >= __DRAKI_MAX_PENDING_PLUGIN_RESULTS {",
    "                        self.pending_plugin_results.remove(0);",
    "                    }",
    "                    self.pending_plugin_results.push(__DrakiPendingPluginResult {",
    "                        id: req_id,",
    "                        plugin: event.plugin.clone(),",
    "                        command: event.kind.clone(),",
    "                        callback: cb,",
    "                    });",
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
    "        Self::builder().run();",
    "    }",
    "}",
    "",
    "impl gpui::Render for App {",
    "    fn render(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {",
    "        self.inputs.begin_frame();",
    ...(staticTitleLiteral !== undefined
      ? [
          "        match self.title_override.as_deref() {",
          "            Some(title) => {",
          "                if title != self.last_title {",
          "                    window.set_window_title(title);",
          "                    self.last_title = title.to_string();",
          "                }",
          "            }",
          "            None => {",
          `                if self.last_title != ${staticTitleLiteral} {`,
          `                    window.set_window_title(${staticTitleLiteral});`,
          `                    self.last_title = ${staticTitleLiteral}.to_string();`,
          "                }",
          "            }",
          "        }",
        ]
      : [
          "        let next_title = self.title();",
          "        if next_title != self.last_title {",
          "            window.set_window_title(&next_title);",
          "            self.last_title = next_title;",
          "        }",
        ]),
    ...(devtools
      ? [
          "        if self.devtools_hub.is_active() && !self.devtools_poller_running {",
          "            self.sync_devtools_window(window);",
          "            self.start_devtools_poller(window, cx);",
          "        }",
        ]
      : []),
    "        let theme_ctx = self.state.theme_context();",
    "        let router = &self.state.router;",
    "        let layouts = &self.state.layouts;",
    ...(hasBoundaryState ? ["        let boundaries = &self.state.boundaries;"] : []),
    "        let slots = &self.state.slots;",
    "        let inputs = &mut self.inputs;",
    ...(devtools
      ? [
          "        let devtools_hub = self.devtools_hub.as_ref();",
          "        let devtools_active = devtools_hub.is_active();",
        ]
      : []),
    ...(hasBoundaryState
      ? ["        let _ = (layouts, boundaries, slots);"]
      : ["        let _ = (layouts, slots);"]),
    "        let root_el = if !Route::is_known_pathname(router.pathname()) {",
    `            render_not_found(router, theme_ctx, layouts, ${hasBoundaryState ? "boundaries, " : ""}slots, inputs, window, cx${devtools ? ", devtools_hub, devtools_active" : ""})`,
    "        } else {",
    "            match &self.state.page {",
    ...col.viewArms,
    "            }",
    "        };",
    "        let _ = self.inputs.end_frame();",
    ...(hasAnyShortcuts && devtools
      ? [
          "        let root_el = gpui::div().size_full().track_focus(&self.shortcut_focus).child(root_el).into_any_element();",
          "        let root_el = if devtools_active {",
          "            draki_gpui_core::recorder::wrap_root_with_recorder_for_window(",
          "                root_el,",
          "                std::sync::Arc::clone(&self.devtools_hub),",
          "                &self.window_label,",
          "            ).into_any_element()",
          "        } else {",
          "            root_el",
          "        };",
        ]
      : []),
    ...(hasAnyShortcuts
      ? [
          "        gpui::div()",
          "            .size_full()",
          ...(!devtools ? ["            .track_focus(&self.shortcut_focus)"] : []),
          "            .capture_key_down(cx.listener(|this, _ev: &gpui::KeyDownEvent, window, cx| {",
          "                if this.shortcut_consumed_keydown {",
          "                    this.shortcut_consumed_keydown = false;",
          "                    cx.stop_propagation();",
          "                    window.prevent_default();",
          "                }",
          "            }))",
          "            .capture_key_up(cx.listener(|this, ev: &gpui::KeyUpEvent, _window, _cx| {",
          "                if !this.held_shortcut_keys.is_empty()",
          "                    && let Some(code) = draki_gpui_core::shortcut::keystroke_shortcut_key(&ev.keystroke)",
          "                {",
          "                    this.held_shortcut_keys.remove(&code);",
          "                }",
          "                this.pending_bubble_shortcut = None;",
          "            }))",
          "            .on_modifiers_changed(cx.listener(|this, ev: &gpui::ModifiersChangedEvent, _window, _cx| {",
          "                let mut active_mods = draki_gpui_core::ShortcutModifiers::NONE;",
          "                if ev.modifiers.control {",
          "                    active_mods.insert(draki_gpui_core::ShortcutModifiers::CONTROL);",
          "                }",
          "                if ev.modifiers.shift {",
          "                    active_mods.insert(draki_gpui_core::ShortcutModifiers::SHIFT);",
          "                }",
          "                if ev.modifiers.alt {",
          "                    active_mods.insert(draki_gpui_core::ShortcutModifiers::ALT);",
          "                }",
          "                if ev.modifiers.platform {",
          "                    active_mods.insert(draki_gpui_core::ShortcutModifiers::META);",
          "                }",
          "                this.held_shortcut_keys",
          "                    .retain(|_, held_mods| active_mods.contains(*held_mods));",
          "            }))",
          "            .child(root_el)",
          "            .into_any_element()",
        ]
      : [
          `        ${devtools ? "let nav_root = " : ""}gpui::div()`,
          "            .size_full()",
          `            .track_focus(&self.${focusField})`,
          "            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {",
          "                if ev.is_held {",
          "                    return;",
          "                }",
          "                let mods = &ev.keystroke.modifiers;",
          "                if !mods.alt || mods.control || mods.shift || mods.platform || mods.function {",
          "                    return;",
          "                }",
          "                let nav_msg = match ev.keystroke.key.as_str() {",
          '                    "left" | "arrowleft" => Some(AppMessage::Router(RouterMessage::Back)),',
          '                    "right" | "arrowright" => Some(AppMessage::Router(RouterMessage::Forward)),',
          "                    _ => None,",
          "                };",
          "                if let Some(msg) = nav_msg",
          "                    && !this.inputs.has_focused_input(window, cx)",
          "                {",
          "                    window.prevent_default();",
          "                    this.dispatch(msg, window, cx);",
          "                }",
          "            }))",
          "            .child(root_el)",
          `            .into_any_element()${devtools ? ";" : ""}`,
          ...(devtools
            ? [
                "        if devtools_active {",
                "            draki_gpui_core::recorder::wrap_root_with_recorder_for_window(",
                "                nav_root,",
                "                std::sync::Arc::clone(&self.devtools_hub),",
                "                &self.window_label,",
                "            ).into_any_element()",
                "        } else {",
                "            nav_root",
                "        }",
              ]
            : []),
        ]),
    "    }",
    "}",
    "",
    "#[allow(unused_variables, clippy::too_many_arguments)]",
    `fn render_not_found(router: &Router, theme_ctx: ThemeContext, layouts: &LayoutStates, ${hasBoundaryState ? "boundaries: &BoundaryStates, " : ""}slots: &ParallelSlotStates, inputs: &mut draki_gpui_core::InputHost, window: &mut gpui::Window, cx: &mut gpui::Context<App>${devtools ? ", devtools_hub: &draki_gpui_core::draki_devtools::DevToolsHub, devtools_active: bool" : ""}) -> gpui::AnyElement {`,
    ...notFoundRenderBody,
    "}",
    "",
    ...slotMeta.flatMap((s) => (s.shortcutMatcherDef ? [s.shortcutMatcherDef, ""] : [])),
    ...slotMeta.flatMap((s) =>
      s.shortcutCaptureMatcherDef ? [s.shortcutCaptureMatcherDef, ""] : [],
    ),
    ...slotMeta.map((s) => s.renderFnDef),
    "",
    ...(col.needsOutlineClosureHelper ? [...emitGpuiOutlineClosureHelper(), ""] : []),
    ...(styleHelperDefs.length > 0 ? [...styleHelperDefs, ""] : []),
    ...resolvedViewFns,
    "",
  ].join("\n");
}
