import {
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
import type { TreeAnimAnalysis } from "../emit.ts";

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
        (col.static_cells ? col.static_cells.some(irHasLocalActions) : false),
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
    "                    let target_win = self.active_update_window;",
    "                    self.pending_plugin_results.push((",
    "                        event.plugin.clone(),",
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

export interface PrefixMatchEmission {
  cond: string | null;
  paramBindings: string[];
}

export function emitPrefixMatchCondition(segments: RouteSegment[]): PrefixMatchEmission {
  if (segments.length === 0) {
    return { cond: null, paramBindings: [] };
  }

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

export function emitRouteToPathnameArm(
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
): string {
  if (neededParams.length === 0) return "{ state, .. }";
  const allBound = neededParams.length >= allParams.length;
  return allBound
    ? `{ state, ${neededParams.join(", ")} }`
    : `{ state, ${neededParams.join(", ")}, .. }`;
}

export function formatUpdateCallArgs(
  updateParams: readonly string[],
  updateNeedsPathname: boolean,
): string {
  const args = ["msg", ...updateParams.map((p) => `${p}.as_str()`)];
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
  inputIdsFnName?: string;
  inputIdsFnDef?: string;
}

export interface EmittedBoundaryMeta {
  entry: RouteBoundaryEntry;
  hasState: boolean;
  hasMsg: boolean;
  hasContinuousAnim: boolean;
  paramsType?: string;
}

export interface EmittedBoundaries {
  loadingByEntry: Map<RouteBoundaryEntry, EmittedBoundaryMeta>;
  errorByEntry: Map<RouteBoundaryEntry, EmittedBoundaryMeta>;
  notFoundRenderBody: string[];
  hasAnimatedNotFound: boolean;
  hasAnimatedLoading: boolean;
  hasAnimatedError: boolean;
}

export interface RouterEmitCollector {
  outDir: string;
  devtools: boolean;
  hasAnyShortcuts: boolean;
  trackShortcutInputs: boolean;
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
  layoutMountExprs: string[];
  layoutHasState: boolean[];
  layoutHasContinuousAnim: boolean[];
  boundaryStateFields: string[];
  boundaryMountExprs: string[];
  layoutShortcutHelpers: Array<string | undefined>;
  layoutShortcutHelperDefs: string[];
  layoutInputIds: string[][];
  pageStateVariants: string[];
  fromRouteArms: string[];
  pageMountArms: string[];
  animatedPagePatterns: string[];
  shortcutMatchArms: string[];
  shortcutInputIdArms: string[];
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
