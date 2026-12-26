import type { DevToolsRouteEntry, IrNode, IrValue, RouteSegment } from "@draki/core";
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

export function irHasLocalActions(node: IrNode): boolean {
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

export function emitSegmentMatchCondition(segments: RouteSegment[]): {
  cond: string;
  extracts: string[];
} {
  if (segments.length === 0) {
    return { cond: "segments.is_empty()", extracts: [] };
  }
  const checks = [`segments.len() == ${segments.length}`];
  const extracts: string[] = [];

  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (seg.kind === "static") {
      checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
    } else {
      checks.push(`!segments[${i}].is_empty()`);
      extracts.push(`${seg.name}: segments[${i}].to_string()`);
    }
  }
  return { cond: checks.join(" && "), extracts };
}

export function emitInitialUrl(segments: RouteSegment[]): string {
  if (segments.length === 0) return "/";
  return (
    "/" +
    segments
      .map((s) => (s.kind === "static" ? s.name : "default"))
      .join("/")
  );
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
}

export interface RouterEmitCollector {
  outDir: string;
  devtools: boolean;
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
  pageStateVariants: string[];
  fromRouteArms: string[];
  pageMountArms: string[];
  animatedPagePatterns: string[];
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
