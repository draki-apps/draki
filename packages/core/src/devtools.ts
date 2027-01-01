import { isAbsolute, relative, resolve, sep } from "node:path";
import { resolveRegisteredLottie } from "./lottie/bake.ts";
import {
  formatRoutePattern,
  fsSegmentsToPascal,
  segmentsToPascal,
} from "./router/url.ts";
import type {
  AnimationKind,
  AppIrTree,
  IrChartColor,
  IrChartKind,
  IrExpr,
  IrNode,
  IrSourceLocation,
  IrValue,
  LayoutIrEntry,
  ParallelSlotEntry,
  ResolvedMotionPose,
  RouteSegment,
  TransitionKind,
} from "./types.ts";

export type DevToolsEngine = "gpui" | "iced" | "web";

export interface CollectDevToolsManifestOptions {
  engine: DevToolsEngine;
  projectDir?: string;
}

export interface DevToolsSourceLocation {
  file: string;
  absFile?: string;
  line: number;
  col?: number;
}

export interface DevToolsRouteEntry {
  variant: string;
  pattern: string;
  params: string[];
  source: string;
  layoutIds: string[];
  slots: string[];
}

export interface DevToolsLayoutEntry {
  id: string;
  source: string;
  params: string[];
  slots: string[];
}

export interface DevToolsParallelSlotEntry {
  name: string;
  pages: Array<{ pattern: string; source: string }>;
  hasFallback: boolean;
}

export interface DevToolsElementNode {
  id: string;
  testId?: string;
  scope: string;
  tag: string;
  componentStack: string[];
  source?: DevToolsSourceLocation;
  className?: string;
  props: Record<string, string>;
  hasDark: boolean;
  hasHover: boolean;
  dataAttrs: string[];
  children: DevToolsElementNode[];
}

export interface DevToolsMotionSpec {
  nodeId: string;
  scope: string;
  source?: DevToolsSourceLocation;
  componentStack: string[];
  initial: ResolvedMotionPose;
  animate: ResolvedMotionPose;
  exit?: ResolvedMotionPose;
  whileHover?: ResolvedMotionPose;
  whileTap?: ResolvedMotionPose;
  duration: number;
  delay: number;
  repeat: number;
  repeatType: "loop" | "reverse";
  curve: number[];
  spring?: { stiffness: number; damping: number; mass: number };
  clip?: boolean;
  unmountOnExit?: boolean;
  skipInitialEnter?: boolean;
  layout?: boolean;
  layoutId?: string;
  hasKeyframes: boolean;
  orchestratorOnly?: boolean;
}

export interface DevToolsLottieSpec {
  nodeId: string;
  scope: string;
  source?: DevToolsSourceLocation;
  assetId: string;
  width: number;
  height: number;
  fps: number;
  totalFrames: number;
  uniqueFrames: number;
  shapeCount: number;
  opCount: number;
  speed: number;
  looping: boolean;
  playing: boolean | string;
}

export interface DevToolsChartSeriesSpec {
  label: string;
  color: string;
  strokeWidth?: number;
  fillArea: boolean;
  staticValues?: number[];
}

export interface DevToolsChartSpec {
  nodeId: string;
  scope: string;
  source?: DevToolsSourceLocation;
  chartType: IrChartKind;
  labels: string[];
  series: DevToolsChartSeriesSpec[];
  smooth: boolean;
  showGrid: boolean;
  showAxes: boolean;
  showLegend: boolean;
  showTooltip: boolean;
  animate: boolean;
  donutRatio?: number;
  barRadius?: number;
}

export interface DevToolsCssAnimationSpec {
  nodeId: string;
  scope: string;
  tag: string;
  source?: DevToolsSourceLocation;
  animate?: Exclude<AnimationKind, "none">;
  transition?: Exclude<TransitionKind, "none">;
  durationMs?: number;
}

export interface DevToolsManifest {
  version: 1;
  engine: DevToolsEngine;
  routes: DevToolsRouteEntry[];
  layouts: DevToolsLayoutEntry[];
  parallelSlots: DevToolsParallelSlotEntry[];
  elements: DevToolsElementNode[];
  motions: DevToolsMotionSpec[];
  lotties: DevToolsLottieSpec[];
  charts: DevToolsChartSpec[];
  cssAnimations: DevToolsCssAnimationSpec[];
}

function layoutIdFor(layout: LayoutIrEntry): string {
  return layout.fsSegments
    ? fsSegmentsToPascal(layout.fsSegments, "Root")
    : segmentsToPascal(layout.segments, "Root");
}

function segmentsToPattern(segments: RouteSegment[]): string {
  return formatRoutePattern(segments);
}

function resolveSlotScopes(slots: ParallelSlotEntry[]): string[] {
  const nameCounts = new Map<string, number>();
  for (const slot of slots) {
    nameCounts.set(slot.name, (nameCounts.get(slot.name) ?? 0) + 1);
  }
  return slots.map((slot) =>
    (nameCounts.get(slot.name) ?? 0) > 1 ? `slot:${slot.fieldName}` : `slot:${slot.name}`,
  );
}

function getChildIrNodes(node: IrNode): IrNode[] {
  const out: IrNode[] = [];
  for (const child of node.children) {
    if (child.kind === "node") out.push(child.node);
  }
  for (const val of Object.values(node.props)) {
    if (val.kind === "node") {
      out.push(val.node);
    } else if (val.kind === "table_spec") {
      for (const col of val.columns) {
        if (col.header_node) out.push(col.header_node);
        if (col.cell) out.push(col.cell);
        if (col.static_cells) out.push(...col.static_cells);
      }
    } else if (val.kind === "pane_grid_spec") {
      for (const pane of val.panes) {
        out.push(pane.body);
      }
    }
  }
  return out;
}

function assignScopeNodeIds(
  root: IrNode,
  scope: string,
  counter: { next: number },
): void {
  const id = `${scope}#${counter.next++}`;
  if (root.debug) {
    root.debug.id = id;
  } else {
    root.debug = { id };
  }
  for (const child of getChildIrNodes(root)) {
    assignScopeNodeIds(child, scope, counter);
  }
}

/**
 * Deterministically walks all layouts, pages, and parallel slots in an `AppIrTree`
 * and assigns stable `node.debug.id` values (e.g. `"layout:Root#0"`, `"page:Home#0"`,
 * `"slot:inspector#0"`).
 */
export function assignDebugNodeIds(tree: AppIrTree): void {
  for (const layout of tree.layouts) {
    const scope = `layout:${layoutIdFor(layout)}`;
    assignScopeNodeIds(layout.ir.root, scope, { next: 0 });
  }

  for (const page of tree.pages) {
    const scope = `page:${page.variantName}`;
    assignScopeNodeIds(page.ir.root, scope, { next: 0 });
  }

  const slotScopes = resolveSlotScopes(tree.parallelSlots);
  for (let i = 0; i < tree.parallelSlots.length; i++) {
    const slot = tree.parallelSlots[i]!;
    const scope = slotScopes[i]!;
    const counter = { next: 0 };
    for (const page of slot.pages) {
      assignScopeNodeIds(page.ir.root, scope, counter);
    }
    if (slot.fallback) {
      assignScopeNodeIds(slot.fallback.ir.root, scope, counter);
    }
  }

  for (const boundary of [
    ...(tree.notFoundEntries ?? []),
    ...(tree.loadingEntries ?? []),
    ...(tree.errorEntries ?? []),
  ]) {
    const scope = `boundary:${boundary.fieldName}`;
    assignScopeNodeIds(boundary.ir.root, scope, { next: 0 });
  }
}

function toPosixPath(filePath: string): string {
  return filePath.split(sep).join("/");
}

function normalizePath(filePath: string, projectDir?: string): string {
  if (!projectDir) return filePath;
  const absProject = resolve(projectDir);
  const absTarget = isAbsolute(filePath) ? filePath : resolve(absProject, filePath);
  return toPosixPath(relative(absProject, absTarget));
}

function normalizeSourceLocation(
  source: IrSourceLocation | undefined,
  projectDir?: string,
): DevToolsSourceLocation | undefined {
  if (!source) return undefined;
  const absFile = isAbsolute(source.file)
    ? source.file
    : projectDir
      ? resolve(projectDir, source.file)
      : undefined;
  const file = projectDir && absFile
    ? toPosixPath(relative(resolve(projectDir), absFile))
    : source.file;

  return {
    file,
    ...(absFile ? { absFile } : {}),
    line: source.line,
    ...(source.col !== undefined ? { col: source.col } : {}),
  };
}

function toHexByte(n: number): string {
  return Math.max(0, Math.min(255, Math.round(n)))
    .toString(16)
    .padStart(2, "0");
}

function formatColorHexOrRgba(c: IrChartColor): string {
  if (c.a !== undefined && c.a < 1) {
    return `rgba(${c.r}, ${c.g}, ${c.b}, ${c.a})`;
  }
  return `#${toHexByte(c.r)}${toHexByte(c.g)}${toHexByte(c.b)}`;
}

function summarizeExpr(expr: IrExpr): string {
  switch (expr.kind) {
    case "state": {
      const base = `${expr.source ?? "state"}.${expr.path.join(".")}`;
      if (expr.key_expr) return `${base}[key:${summarizeExpr(expr.key_expr)}]`;
      return expr.index_var ? `${base}[${expr.index_var}]` : base;
    }
    case "loop_item":
      return expr.path.length > 0 ? `${expr.var_name}.${expr.path.join(".")}` : expr.var_name;
    case "loop_index":
      return expr.var_name;
    case "param":
      return `params.${expr.name}`;
    case "literal_bool":
    case "literal_number":
      return String(expr.value);
    case "literal_string":
      return JSON.stringify(expr.value);
    case "literal_string_list":
      return JSON.stringify(expr.values);
    case "literal_struct": {
      const fields = Object.entries(expr.fields)
        .map(([key, value]) => `${key}:${summarizeExpr(value)}`)
        .join(",");
      return expr.struct_name ? `${expr.struct_name}{${fields}}` : `{${fields}}`;
    }
    case "literal_struct_list":
      return `${expr.struct_name ?? "struct"}[${expr.items.length}]`;
    case "method_call":
      return `call:${expr.method}()`;
    case "op_call":
      return `op:${expr.op}()`;
    case "op_lambda":
      return `(${expr.params.join(",")}) => ${summarizeExpr(expr.body)}`;
    case "op_var":
      return expr.path && expr.path.length > 0 ? `${expr.name}.${expr.path.join(".")}` : expr.name;
    case "route_pathname":
      return "route.pathname";
    case "route_hash":
      return "route.hash";
    case "route_query":
      return `query.${expr.key}`;
    case "route_query_has":
      return `has_query(${expr.key})`;
    case "route_is":
      return `route.is(${expr.href})`;
    case "route_starts_with":
      return `route.startsWith(${expr.prefix})`;
    case "route_can_go_back":
      return "route.canGoBack";
    case "route_can_go_forward":
      return "route.canGoForward";
    case "route_is_loading":
      return "route.isLoading";
    case "route_has_error":
      return "route.hasError";
    case "route_error_message":
      return "route.errorMessage";
    case "theme_is_dark":
      return "theme.isDark";
    case "theme_is_light":
      return "theme.isLight";
    case "theme_is_system":
      return "theme.isSystem";
    case "theme_name":
      return "theme.current";
    default:
      return "expr";
  }
}

function summarizeIrValue(key: string, val: IrValue): string {
  switch (val.kind) {
    case "string": {
      if (key === "content" && val.value.length > 120) {
        return `${val.value.slice(0, 117)}...`;
      }
      return val.value;
    }
    case "string_list":
      return `[${val.values.join(", ")}]`;
    case "number":
    case "boolean":
      return String(val.value);
    case "color":
      return formatColorHexOrRgba(val);
    case "gradient":
      return `linear(${val.angle_deg}deg, ${val.stops
        .map((s) => `${formatColorHexOrRgba(s)}@${s.offset}`)
        .join(", ")})`;
    case "image_asset":
      return `image:${val.file_name}`;
    case "length":
      if (val.mode === "fixed") return `${val.value}px`;
      if (val.mode === "portion") return `portion(${val.value})`;
      return val.mode;
    case "padding": {
      const { top, right, bottom, left } = val;
      if (top === right && right === bottom && bottom === left) return String(top);
      if (top === bottom && left === right) return `${top} ${left}`;
      return `${top} ${right} ${bottom} ${left}`;
    }
    case "radius": {
      const { top_left, top_right, bottom_right, bottom_left } = val;
      if (top_left === top_right && top_right === bottom_right && bottom_right === bottom_left) {
        return String(top_left);
      }
      return `${top_left} ${top_right} ${bottom_right} ${bottom_left}`;
    }
    case "shadow":
      return `rgba(${val.r}, ${val.g}, ${val.b}, ${val.a}) ${val.offset_x}px ${val.offset_y}px ${val.blur_radius}px`;
    case "state": {
      const base = `${val.source ?? "state"}.${val.path.join(".")}`;
      if (val.key_expr) return `${base}[key:${summarizeExpr(val.key_expr)}]`;
      return val.index_var ? `${base}[${val.index_var}]` : base;
    }
    case "loop_item":
      return val.path.length > 0 ? `${val.var_name}.${val.path.join(".")}` : val.var_name;
    case "loop_index":
      return val.var_name;
    case "expr":
      return `expr(${summarizeExpr(val.expr)})`;
    case "param":
      return `params.${val.name}`;
    case "route_pathname":
      return "route.pathname";
    case "route_hash":
      return "route.hash";
    case "route_query":
      return `query.${val.key}`;
    case "route_query_has":
      return `has_query(${val.key})`;
    case "route_is":
      return `route.is(${val.href})`;
    case "route_starts_with":
      return `route.startsWith(${val.prefix})`;
    case "route_can_go_back":
      return "route.canGoBack";
    case "route_can_go_forward":
      return "route.canGoForward";
    case "route_is_loading":
      return "route.isLoading";
    case "route_has_error":
      return "route.hasError";
    case "route_error_message":
      return "route.errorMessage";
    case "router_action":
      return `route.${val.action}`;
    case "route_action":
      return val.href ? `route.${val.action}(${val.href})` : `route.${val.action}`;
    case "theme_is_dark":
      return "theme.isDark";
    case "theme_is_light":
      return "theme.isLight";
    case "theme_is_system":
      return "theme.isSystem";
    case "theme_name":
      return "theme.current";
    case "theme_action":
      return `theme.${val.action}`;
    case "contract_action":
      return `action:${val.variant}`;
    case "combined_action":
      return `batch(${val.actions.length})`;
    case "local_action":
      return `local_action(${val.ops.map((op) => op.op).join(", ")})`;
    case "local_setter":
      return `set:${val.field}`;
    case "local_widget_action":
      return `widget:${val.widgetKind}(${val.field})`;
    case "motion":
      return `motion(${val.duration}s, delay=${val.delay}s)`;
    case "table_spec":
      return `table(${val.columns.length} cols)`;
    case "pane_grid_spec":
      return `pane_grid(${val.panes.length} panes)`;
    case "chart_spec":
      return `chart(${val.chart_type}, ${val.series.length} series)`;
    case "lottie_asset":
      return `lottie:${val.asset_id}`;
    case "plugin_data":
      return `plugin:${val.plugin}.${val.type}`;
    case "node":
      return `<${val.node.tag}>`;
  }
}

function summarizeProps(props: Record<string, IrValue>): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [key, val] of Object.entries(props)) {
    out[key] = summarizeIrValue(key, val);
  }
  return out;
}

function hasNonEmptyRecord(rec: Record<string, unknown> | undefined): boolean {
  return Boolean(rec && Object.keys(rec).length > 0);
}

function nodeHasDarkStyles(node: IrNode): boolean {
  if (hasNonEmptyRecord(node.dark?.props)) return true;
  if (node.dark?.states) {
    for (const bucket of Object.values(node.dark.states)) {
      if (hasNonEmptyRecord(bucket)) return true;
    }
  }
  if (hasNonEmptyRecord(node.dynamic_dark_styles)) return true;
  if (node.data_styles) {
    for (const rule of node.data_styles) {
      if (hasNonEmptyRecord(rule.dark_props)) return true;
      if (rule.dark_states) {
        for (const bucket of Object.values(rule.dark_states)) {
          if (hasNonEmptyRecord(bucket)) return true;
        }
      }
    }
  }
  return false;
}

function nodeHasHoverStyles(node: IrNode): boolean {
  if (hasNonEmptyRecord(node.states?.hovered)) return true;
  if (hasNonEmptyRecord(node.dark?.states?.hovered)) return true;
  if (hasNonEmptyRecord(node.dynamic_states?.hovered)) return true;
  if (node.data_styles) {
    for (const rule of node.data_styles) {
      if (hasNonEmptyRecord(rule.states?.hovered)) return true;
      if (hasNonEmptyRecord(rule.dark_states?.hovered)) return true;
    }
  }
  return false;
}

function collectNodeDataAttrs(node: IrNode): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const add = (attr: string) => {
    if (!seen.has(attr)) {
      seen.add(attr);
      out.push(attr);
    }
  };
  if (node.debug?.dataAttrs) {
    for (const attr of node.debug.dataAttrs) add(attr);
  }
  if (node.data_styles) {
    for (const rule of node.data_styles) add(rule.attr);
  }
  return out;
}

interface NodeVisitMeta {
  nodeId: string;
  scope: string;
  source?: DevToolsSourceLocation;
  componentStack: string[];
}

function collectMotionSpec(
  node: IrNode,
  meta: NodeVisitMeta,
): DevToolsMotionSpec | undefined {
  if (node.tag !== "Motion" || node.props.motion?.kind !== "motion") return undefined;
  const spec = node.props.motion;
  return {
    nodeId: meta.nodeId,
    scope: meta.scope,
    ...(meta.source ? { source: meta.source } : {}),
    componentStack: [...meta.componentStack],
    initial: { ...spec.initial },
    animate: { ...spec.animate },
    ...(spec.exit ? { exit: { ...spec.exit } } : {}),
    ...(spec.while_hover ? { whileHover: { ...spec.while_hover } } : {}),
    ...(spec.while_tap ? { whileTap: { ...spec.while_tap } } : {}),
    duration: spec.duration,
    delay: spec.delay,
    repeat: spec.repeat,
    repeatType: spec.repeat_type,
    curve: [...spec.curve],
    ...(spec.spring ? { spring: { ...spec.spring } } : {}),
    ...(spec.clip ? { clip: true } : {}),
    ...(spec.unmount_on_exit ? { unmountOnExit: true } : {}),
    ...(spec.skip_initial_enter ? { skipInitialEnter: true } : {}),
    ...(spec.layout ? { layout: true } : {}),
    ...(spec.layout_id ? { layoutId: spec.layout_id } : {}),
    hasKeyframes: Boolean(spec.keyframes && spec.keyframes.length > 0),
    ...(spec.orchestrator_only ? { orchestratorOnly: true } : {}),
  };
}

function collectLottieSpec(
  node: IrNode,
  meta: NodeVisitMeta,
): DevToolsLottieSpec | undefined {
  if (node.tag !== "Lottie" || node.props.src?.kind !== "lottie_asset") return undefined;
  const assetId = node.props.src.asset_id;
  const asset = resolveRegisteredLottie(assetId);
  const speed = node.props.speed?.kind === "number" ? node.props.speed.value : 1;
  const looping = node.props.loop?.kind === "boolean" ? node.props.loop.value : true;
  let playing: boolean | string = true;
  if (node.props.playing) {
    playing =
      node.props.playing.kind === "boolean"
        ? node.props.playing.value
        : summarizeIrValue("playing", node.props.playing);
  }

  return {
    nodeId: meta.nodeId,
    scope: meta.scope,
    ...(meta.source ? { source: meta.source } : {}),
    assetId,
    width: asset?.width ?? 0,
    height: asset?.height ?? 0,
    fps: asset?.fps ?? 0,
    totalFrames: asset?.timeline.length ?? 0,
    uniqueFrames: asset?.frames.length ?? 0,
    shapeCount: asset?.shapes.length ?? 0,
    opCount: asset?.ops.length ?? 0,
    speed,
    looping,
    playing,
  };
}

function collectChartSpec(
  node: IrNode,
  meta: NodeVisitMeta,
): DevToolsChartSpec | undefined {
  if (node.tag !== "Chart" || node.props.chart_spec?.kind !== "chart_spec") return undefined;
  const spec = node.props.chart_spec;
  return {
    nodeId: meta.nodeId,
    scope: meta.scope,
    ...(meta.source ? { source: meta.source } : {}),
    chartType: spec.chart_type,
    labels: spec.labels ? [...spec.labels] : [],
    series: spec.series.map((s) => ({
      label: s.label,
      color: formatColorHexOrRgba(s.color),
      ...(s.stroke_width !== undefined ? { strokeWidth: s.stroke_width } : {}),
      fillArea: Boolean(s.fill_area),
      ...(s.values
        ? {
            staticValues: s.values.filter(
              (v): v is number => typeof v === "number" && Number.isFinite(v),
            ),
          }
        : {}),
    })),
    smooth: Boolean(spec.smooth),
    showGrid: Boolean(spec.show_grid),
    showAxes: Boolean(spec.show_axes),
    showLegend: Boolean(spec.show_legend),
    showTooltip: Boolean(spec.show_tooltip),
    animate: Boolean(spec.animate),
    ...(spec.donut_ratio !== undefined ? { donutRatio: spec.donut_ratio } : {}),
    ...(spec.bar_radius !== undefined ? { barRadius: spec.bar_radius } : {}),
  };
}

function collectCssAnimationSpec(
  node: IrNode,
  meta: NodeVisitMeta,
): DevToolsCssAnimationSpec | undefined {
  const rawAnimate = node.props.animate?.kind === "string" ? node.props.animate.value : undefined;
  const animate =
    rawAnimate === "spin" || rawAnimate === "pulse" || rawAnimate === "bounce"
      ? rawAnimate
      : undefined;

  const rawTransition =
    node.props.transition?.kind === "string" ? node.props.transition.value : undefined;
  const transition =
    rawTransition === "colors" || rawTransition === "all" ? rawTransition : undefined;

  if (!animate && !transition) return undefined;

  const durationMs = node.props.duration?.kind === "number" ? node.props.duration.value : undefined;
  return {
    nodeId: meta.nodeId,
    scope: meta.scope,
    tag: node.tag,
    ...(meta.source ? { source: meta.source } : {}),
    ...(animate ? { animate } : {}),
    ...(transition ? { transition } : {}),
    ...(durationMs !== undefined ? { durationMs } : {}),
  };
}

interface CollectAccumulator {
  projectDir?: string;
  motions: DevToolsMotionSpec[];
  lotties: DevToolsLottieSpec[];
  charts: DevToolsChartSpec[];
  cssAnimations: DevToolsCssAnimationSpec[];
}

function walkElementTree(
  node: IrNode,
  scope: string,
  acc: CollectAccumulator,
): DevToolsElementNode {
  const nodeId = node.debug?.id ?? `${scope}#0`;
  const componentStack = node.debug?.componentStack ? [...node.debug.componentStack] : [];
  const source = normalizeSourceLocation(node.debug?.source, acc.projectDir);
  const meta: NodeVisitMeta = { nodeId, scope, source, componentStack };

  const motion = collectMotionSpec(node, meta);
  if (motion) acc.motions.push(motion);

  const lottie = collectLottieSpec(node, meta);
  if (lottie) acc.lotties.push(lottie);

  const chart = collectChartSpec(node, meta);
  if (chart) acc.charts.push(chart);

  const cssAnim = collectCssAnimationSpec(node, meta);
  if (cssAnim) acc.cssAnimations.push(cssAnim);

  const children = getChildIrNodes(node).map((child) => walkElementTree(child, scope, acc));

  return {
    id: nodeId,
    ...(node.debug?.testId ? { testId: node.debug.testId } : {}),
    scope,
    tag: node.tag,
    componentStack,
    ...(source ? { source } : {}),
    ...(node.debug?.className ? { className: node.debug.className } : {}),
    props: summarizeProps(node.props),
    hasDark: nodeHasDarkStyles(node),
    hasHover: nodeHasHoverStyles(node),
    dataAttrs: collectNodeDataAttrs(node),
    children,
  };
}

/**
 * Assigns deterministic debug node IDs across `tree` and collects a complete,
 * JSON-serializable DevTools manifest covering routes, layouts, parallel slots,
 * element trees, `<Motion>`, `<Lottie>`, `<Chart>`, and CSS animation specs.
 */
export function collectDevToolsManifest(
  tree: AppIrTree,
  options: CollectDevToolsManifestOptions,
): DevToolsManifest {
  assignDebugNodeIds(tree);

  const projectDir = options.projectDir;
  const layoutIds = tree.layouts.map((layout) => layoutIdFor(layout));

  const layouts: DevToolsLayoutEntry[] = tree.layouts.map((layout, idx) => ({
    id: layoutIds[idx]!,
    source: normalizePath(layout.tsxPath, projectDir),
    params: [...layout.params],
    slots: [...layout.slotNames],
  }));

  const routes: DevToolsRouteEntry[] = tree.pages.map((page) => {
    const activeLayoutIds = page.layoutIndices
      .map((idx) => layoutIds[idx])
      .filter((id): id is string => Boolean(id));
    const slots: string[] = [];
    const seenSlots = new Set<string>();
    for (const lIdx of page.layoutIndices) {
      const layout = tree.layouts[lIdx];
      if (!layout) continue;
      for (const slotName of layout.slotNames) {
        if (!seenSlots.has(slotName)) {
          seenSlots.add(slotName);
          slots.push(slotName);
        }
      }
    }
    return {
      variant: page.variantName,
      pattern: segmentsToPattern(page.segments),
      params: [...page.params],
      source: normalizePath(page.tsxPath, projectDir),
      layoutIds: activeLayoutIds,
      slots,
    };
  });

  const parallelSlots: DevToolsParallelSlotEntry[] = tree.parallelSlots.map((slot) => ({
    name: slot.name,
    pages: slot.pages.map((p) => ({
      pattern: segmentsToPattern(p.segments),
      source: normalizePath(p.tsxPath, projectDir),
    })),
    hasFallback: Boolean(slot.fallback),
  }));

  const acc: CollectAccumulator = {
    projectDir,
    motions: [],
    lotties: [],
    charts: [],
    cssAnimations: [],
  };

  const elements: DevToolsElementNode[] = [];

  for (let i = 0; i < tree.layouts.length; i++) {
    const layout = tree.layouts[i]!;
    const scope = `layout:${layoutIds[i]!}`;
    elements.push(walkElementTree(layout.ir.root, scope, acc));
  }

  for (const page of tree.pages) {
    const scope = `page:${page.variantName}`;
    elements.push(walkElementTree(page.ir.root, scope, acc));
  }

  const slotScopes = resolveSlotScopes(tree.parallelSlots);
  for (let i = 0; i < tree.parallelSlots.length; i++) {
    const slot = tree.parallelSlots[i]!;
    const scope = slotScopes[i]!;
    for (const page of slot.pages) {
      elements.push(walkElementTree(page.ir.root, scope, acc));
    }
    if (slot.fallback) {
      elements.push(walkElementTree(slot.fallback.ir.root, scope, acc));
    }
  }

  for (const boundary of [
    ...(tree.notFoundEntries ?? []),
    ...(tree.loadingEntries ?? []),
    ...(tree.errorEntries ?? []),
  ]) {
    const scope = `boundary:${boundary.fieldName}`;
    elements.push(walkElementTree(boundary.ir.root, scope, acc));
  }

  return {
    version: 1,
    engine: options.engine,
    routes,
    layouts,
    parallelSlots,
    elements,
    motions: acc.motions,
    lotties: acc.lotties,
    charts: acc.charts,
    cssAnimations: acc.cssAnimations,
  };
}
