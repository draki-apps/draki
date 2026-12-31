import {
  comparePrefixSpecificity,
  isCatchAllSegment,
  isFsSegmentPrefix,
  isParamSegment,
  isSegmentPrefix,
  type DevToolsRouteEntry,
  type IrNode,
  type IrShortcutDecl,
  type IrValue,
  type PageIrEntry,
  type RouteBoundaryEntry,
  type RouteSegment,
} from "@draki/core";
import { assertIdent } from "../emit/primitives.ts";
import type { TreeAnimAnalysis } from "../emit.ts";

export function paramLocalIdent(param: string): string {
  return `__draki_param_${assertIdent(param, "route param")}`;
}

function escapeFormatLiteral(raw: string): string {
  return raw.replace(/\{/g, "{{").replace(/\}/g, "}}");
}

export function stateVariantParamField(param: string, hasState: boolean): string {
  const ident = assertIdent(param, "route param");
  return hasState && ident === "state" ? "__param_state" : ident;
}

export function sortNotFoundEntries<
  T extends Pick<RouteBoundaryEntry, "segments" | "fsSegments">,
>(entries: readonly T[]): T[] {
  return [...entries].sort((a, b) => {
    const specDiff = comparePrefixSpecificity(a.segments, b.segments);
    if (specDiff !== 0) return specDiff;
    const aFsLen = a.fsSegments ? a.fsSegments.length : a.segments.length;
    const bFsLen = b.fsSegments ? b.fsSegments.length : b.segments.length;
    return aFsLen - bFsLen;
  });
}

export function sortScopedNotFoundEntries<
  T extends Pick<RouteBoundaryEntry, "segments" | "fsSegments">,
>(entries: readonly T[]): T[] {
  return sortNotFoundEntries(entries).filter((e) => e.segments.length > 0);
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

export function irHasLocalActions(node: IrNode, shortcuts?: readonly IrShortcutDecl[]): boolean {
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

export function emitPluginDispatchUpdateArm(
  appMsgVariant: string,
  unit: {
    isCombined: boolean;
    msgModName: string;
    messageType?: string;
    uiModName?: string;
    pluginDispatchVariant?: string;
  },
): string | undefined {
  if (!unit.pluginDispatchVariant || !unit.messageType) return undefined;
  const pat =
    unit.isCombined && unit.uiModName
      ? `AppMessage::${appMsgVariant}(${unit.msgModName}::${unit.messageType}::Ui(${unit.uiModName}::UiMessage::${unit.pluginDispatchVariant}(event, on_result)))`
      : `AppMessage::${appMsgVariant}(${unit.msgModName}::${unit.messageType}::${unit.pluginDispatchVariant}(event, on_result))`;
  const wrapResultExpr =
    unit.isCombined && unit.uiModName
      ? `AppMessage::${appMsgVariant}(${unit.msgModName}::${unit.messageType}::Ui(cb(val)))`
      : `AppMessage::${appMsgVariant}(cb(val))`;
  return [
    `            ${pat} => {`,
    "                if let Some(cb) = on_result {",
    "                    let req_id = __draki_extract_plugin_correlation_id(&event.payload)",
    "                        .unwrap_or_else(|| {",
    "                            let id = self.next_plugin_request_id;",
    "                            self.next_plugin_request_id =",
    "                                self.next_plugin_request_id.wrapping_add(1).max(1);",
    "                            id",
    "                        });",
    "                    let target_win = self.active_update_window;",
    "                    while self.pending_plugin_results.len() >= 256 {",
    "                        let _ = self.pending_plugin_results.remove(0);",
    "                    }",
    "                    self.pending_plugin_results.push((",
    "                        req_id,",
    "                        event.plugin.clone(),",
    "                        target_win,",
    "                        Box::new(move |val| {",
    `                            let msg = ${wrapResultExpr};`,
    "                            if let Some(win_id) = target_win {",
    "                                AppMessage::WindowMessage(win_id, Box::new(msg))",
    "                            } else {",
    "                                msg",
    "                            }",
    "                        }),",
    "                    ));",
    "                }",
    "                self.notify_lifecycle_event(&SystemEvent::Plugin(event));",
    "                iced::Task::none()",
    "            }",
  ].join("\n");
}

export function toPosixPath(p: string): string {
  return p.replace(/\\/g, "/");
}

export interface SegmentMatchEmission {
  cond: string;
  extracts: string[];
  paramExprs: Map<string, string>;
}

export function emitSegmentMatchCondition(segments: RouteSegment[]): SegmentMatchEmission {
  const paramExprs = new Map<string, string>();
  if (segments.length === 0) {
    return { cond: "segments.is_empty()", extracts: [], paramExprs };
  }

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
        const paramIdent = assertIdent(seg.name, "route param");
        checks.push(`!segments[${i}].is_empty()`);
        const expr = `segments[${i}].to_string()`;
        extracts.push(`${paramIdent}: ${expr}`);
        paramExprs.set(paramIdent, expr);
      }
    }

    const lastIdent = assertIdent(last.name, "route param");
    const tailSlice = prefixLen === 0 ? "segments" : `segments[${prefixLen}..]`;
    checks.push(`${tailSlice}.iter().all(|s| !s.is_empty())`);
    const tailExpr = `${tailSlice}.join("/")`;
    extracts.push(`${lastIdent}: ${tailExpr}`);
    paramExprs.set(lastIdent, tailExpr);

    return { cond: checks.join(" && "), extracts, paramExprs };
  }

  const checks = [`segments.len() == ${segments.length}`];
  const extracts: string[] = [];

  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (seg.kind === "static") {
      checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
    } else {
      const paramIdent = assertIdent(seg.name, "route param");
      checks.push(`!segments[${i}].is_empty()`);
      const expr = `segments[${i}].to_string()`;
      extracts.push(`${paramIdent}: ${expr}`);
      paramExprs.set(paramIdent, expr);
    }
  }
  return { cond: checks.join(" && "), extracts, paramExprs };
}

export interface PrefixMatchEmission {
  cond: string | null;
  paramBindings: string[];
}

export function emitPrefixMatchCondition(
  segments: RouteSegment[],
  neededParams?: ReadonlySet<string>,
): PrefixMatchEmission {
  if (segments.length === 0) {
    return { cond: null, paramBindings: [] };
  }

  const last = segments[segments.length - 1]!;
  const checks: string[] = [];
  const paramBindings: string[] = [];

  if (isCatchAllSegment(last)) {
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
        const local = paramLocalIdent(seg.name);
        checks.push(`!__draki_segments[${i}].is_empty()`);
        if (!neededParams || neededParams.has(seg.name)) {
          paramBindings.push(`let ${local} = __draki_segments[${i}];`);
        }
      }
    }

    const lastIdent = assertIdent(last.name, "route param");
    const lastLocal = paramLocalIdent(lastIdent);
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
    segments.length === 1 ? "!__draki_segments.is_empty()" : `__draki_segments.len() >= ${segments.length}`,
  );
  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (seg.kind === "static") {
      checks.push(`__draki_segments[${i}] == ${JSON.stringify(seg.name)}`);
    } else {
      const local = paramLocalIdent(seg.name);
      checks.push(`!__draki_segments[${i}].is_empty()`);
      if (!neededParams || neededParams.has(seg.name)) {
        paramBindings.push(`let ${local} = __draki_segments[${i}];`);
      }
    }
  }
  return { cond: checks.join(" && "), paramBindings };
}

export function emitRouteToPathnameArm(
  page: Pick<PageIrEntry, "segments" | "variantName" | "params">,
): string {
  const variantIdent = assertIdent(page.variantName, "route variant");
  if (page.segments.length === 0) {
    return `            Route::${variantIdent} => "/".to_string(),`;
  }
  if (page.params.length === 0) {
    const literalPath = "/" + page.segments.map((s) => s.name).join("/");
    return `            Route::${variantIdent} => ${JSON.stringify(literalPath)}.to_string(),`;
  }

  const last = page.segments[page.segments.length - 1]!;
  const bindings = page.params
    .map((p) => `${assertIdent(p, "route param")}: ${paramLocalIdent(p)}`)
    .join(", ");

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
      return `            Route::${variantIdent} { ${bindings} } => { let __draki_rest = ${lastLocal}.trim_matches('/'); if __draki_rest.is_empty() { ${JSON.stringify(prefixLiteral)}.to_string() } else { format!(${JSON.stringify(`${prefixFmt}/{}`)}, __draki_rest) } }`;
    }
    const prefixFmt =
      "/" + prefix.map((s) => (s.kind === "static" ? escapeFormatLiteral(s.name) : "{}")).join("/");
    const prefixArgs = prefixParams.join(", ");
    return `            Route::${variantIdent} { ${bindings} } => { let __draki_rest = ${lastLocal}.trim_matches('/'); if __draki_rest.is_empty() { format!(${JSON.stringify(prefixFmt)}, ${prefixArgs}) } else { format!(${JSON.stringify(`${prefixFmt}/{}`)}, ${prefixArgs}, __draki_rest) } }`;
  }

  const fmt =
    "/" + page.segments.map((s) => (s.kind === "static" ? escapeFormatLiteral(s.name) : "{}")).join("/");
  const fmtArgs = page.params.map(paramLocalIdent).join(", ");
  return `            Route::${variantIdent} { ${bindings} } => format!(${JSON.stringify(fmt)}, ${fmtArgs}),`;
}

export function emitInitialUrl(segments: RouteSegment[]): string {
  const parts: string[] = [];
  for (const s of segments) {
    if (s.kind === "static") {
      parts.push(s.name);
    } else if (s.kind === "dynamic" || s.kind === "catch_all") {
      parts.push("default");
    }
  }
  return parts.length === 0 ? "/" : "/" + parts.join("/");
}

export function findNearestBoundary(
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

export function formatDynamicStatePattern(
  allParams: readonly string[],
  neededParams: readonly string[],
  hasState = true,
): string {
  if (neededParams.length === 0) return "{ state, .. }";
  const bindings = neededParams
    .map((p) => `${stateVariantParamField(p, hasState)}: ${paramLocalIdent(p)}`)
    .join(", ");
  const allBound = neededParams.length >= allParams.length;
  return allBound ? `{ state, ${bindings} }` : `{ state, ${bindings}, .. }`;
}

export function formatUpdateCallArgs(
  updateParams: readonly string[],
  updateNeedsPathname: boolean,
): string {
  const args = ["__draki_msg", ...updateParams.map((p) => `${paramLocalIdent(p)}.as_str()`)];
  if (updateNeedsPathname) args.push("self.router.pathname()");
  return args.join(", ");
}

export interface EmittedSlotMeta {
  fieldName: string;
  enumName: string;
  enumDef: string;
  renderFnName: string;
  renderFnDef: string;
  animatedVariantPatterns: string[];
  shortcutMatcherFnName?: string;
  shortcutMatcherDef?: string;
}

export interface EmittedBoundaryMeta {
  entry: RouteBoundaryEntry;
  hasState: boolean;
  hasMsg: boolean;
  hasContinuousAnim: boolean;
  paramsType?: string;
  shortcutCheckLines: string[];
}

export interface EmittedBoundaries {
  loadingByEntry: Map<RouteBoundaryEntry, EmittedBoundaryMeta>;
  errorByEntry: Map<RouteBoundaryEntry, EmittedBoundaryMeta>;
  notFoundRenderBody: string[];
  notFoundShortcutBody: string[];
  hasAnimatedNotFound: boolean;
  hasAnimatedLoading: boolean;
  hasAnimatedError: boolean;
}

export interface RouterEmitCollector {
  outDir: string;
  devtools: boolean;
  hasAnyShortcuts: boolean;
  trackShortcutInputs: boolean;
  hasAnyComboBox: boolean;
  hasDynamicStatefulLayout: boolean;
  allShortcuts: IrShortcutDecl[];
  devtoolsRoutes?: Map<string, DevToolsRouteEntry>;
  devtoolsRouteMetaArms: string[];
  modDecls: string[];
  paramsStructs: string[];
  routeVariants: string[];
  routeMatchBlocks: string[];
  routeToPathArms: string[];
  appMsgVariants: string[];
  layoutStateFields: string[];
  layoutDynamicKeyFields: string[];
  layoutDynamicKeyHelperDefs: string[];
  layoutDynamicInitExprs: string[];
  layoutDynamicSyncBlocks: string[];
  layoutMountExprs: string[];
  layoutHasState: boolean[];
  layoutHasContinuousAnim: boolean[];
  boundaryStateFields: string[];
  boundaryMountExprs: string[];
  layoutShortcutHelpers: Array<string | undefined>;
  layoutShortcutHelperDefs: string[];
  pageStateVariants: string[];
  fromRouteArms: string[];
  pageMountArms: string[];
  animatedPagePatterns: string[];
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
  lottiePool: Map<string, string>;
  recordTransitionConfig: (info: TreeAnimAnalysis) => void;
}
