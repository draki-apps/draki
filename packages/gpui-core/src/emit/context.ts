import {
  internSvgPoolIcon,
  nodeClipsChildren,
  resolveRegisteredFont,
  resolveRegisteredImage,
  shouldExternalizeAsset,
  sortSvgPoolEntries,
  type FontFileAsset,
  type ImageFileAsset,
  type IrNode,
  type PageIrEntry,
  type RustContractSpec,
} from "@draki/core";
import type { ViewHoistPool } from "./hoist.ts";
import type { GpuiViewOutliner } from "./outline.ts";
import { minifySvgXml } from "./svg_minify.ts";
import type { AutoMessageCollector } from "../state_emit.ts";
import type { GpuiStylePool } from "../style_dedup.ts";

export { minifySvgXml };

export type ViewMode =
  | {
      kind: "routed_page";
      pages: Pick<PageIrEntry, "segments" | "variantName">[];
      msgPath?: string;
      appMsgVariant?: string;
      stateModPath?: string;
    }
  | {
      kind: "routed_layout";
      pages: Pick<PageIrEntry, "segments" | "variantName">[];
      msgPath?: string;
      appMsgVariant?: string;
      stateModPath?: string;
    };

export class ViewIdCounter {
  private count = 0;
  private readonly scope?: string;

  constructor(scope?: string) {
    this.scope = scope;
  }

  public next(prefix: string): string {
    const id = this.scope
      ? `${this.scope}_draki_${prefix}_${this.count}`
      : `draki_${prefix}_${this.count}`;
    this.count += 1;
    return id;
  }
}

export interface EmitViewContext {
  dataReceiver?: string;
  uiReceiver?: string;
  dataMsgWrap?: (inner: string) => string;
  uiMsgWrap?: (inner: string) => string;
  dataMsgPath?: string;
  uiMsgPath?: string;
  /** Module path containing generated `useUiState` structs (e.g. `page_home` or `page_home_ui`). */
  uiStateModPath?: string;
  batchMsgCtor?: string;
  /** Optional paired Rust `#[draki_model]` contract metadata for type-aware emission. */
  contract?: RustContractSpec;
  mode: ViewMode;
  svgPool?: Map<string, string>;
  imagePool?: Map<string, string>;
  inlineAssetMaxBytes?: number;
  lottiePool?: Map<string, string>;
  motionCurves?: Map<string, string>;
  motionTracks?: Map<string, string>;
  /** Shared mutable flag set to `true` when any emitted node uses a dynamic color style. */
  dynamicColorUsed?: { value: boolean };
  /** Shared mutable flag set to `true` when any emitted node uses a dynamic CSS `transform` string. */
  dynamicTransformUsed?: { value: boolean };
  hoistPool?: ViewHoistPool;
  autoMessages?: AutoMessageCollector;
  idCounter?: ViewIdCounter;
  /** Unique per-unit scope prefix (e.g. `page_home`, `layout_root`, `slot_drawer_0`) preventing InputHost key collisions. */
  unitScope?: string;
  /** Active enclosing `<For>` loop index identifiers for disambiguating GPUI ElementIds. */
  loopIndexVars?: string[];
  /** Parallel to `loopIndexVars`: local `String` key variable name when the enclosing `<For>` has `key={...}`. */
  loopKeyVars?: Array<string | undefined>;
  /** Active enclosing `<For>` loop item identifiers. */
  loopItemVars?: string[];
  loopItemOwned?: boolean;
  loopItemLocalBorrow?: boolean;
  /** Per-loop-variable ownership map so nested `<For>` loops never shadow outer item borrow modes. */
  loopItemOwnedVars?: ReadonlyMap<string, boolean>;
  /** Per-loop-variable Rust element type map (e.g. `usize`, `bool`, `Project`, `UiTasksItem`). */
  loopItemTypes?: ReadonlyMap<string, string>;
  /** True when emitting inside a GPUI `&mut gpui::App` closure (such as `element_tooltip`) rather than `&mut gpui::Context<App>`. */
  inAppCx?: boolean;
  /** Optional capture sink for hoisting dynamic values out of `'static` closures like `element_tooltip`. */
  tooltipCaptures?: Array<{ name: string; init: string }>;
  /** Whether DevTools debug IDs and live style override hooks are emitted into views. */
  devtools?: boolean;
  /** True inside `generateGpuiAppRs` where compact DevTools helper functions & aliases are in scope. */
  compactDevtools?: boolean;
  /** True inside `view_*` / `__draki_view_sub_*` where `let __draki_dark: bool` is bound once per function. */
  darkVarInScope?: boolean;
  /** Global frequency-based static style chain deduplicator across views. */
  stylePool?: GpuiStylePool;
  /** Automatic Debug-mode stack-frame outliner for large views. */
  outliner?: GpuiViewOutliner;
  /** True when inside a local closure/loop binding (e.g. `<Table>` `row`) not tracked in `loopItemVars`. */
  inLocalScope?: boolean;
  /** Current linear single-child wrapper nesting depth within the active Rust function. */
  inlineChainDepth?: number;
  /** Enclosing flex container main axis (`"row"` inside `<Row>`/`<Button>`, `"column"` inside `<Column>`/`<Container>`). */
  parentAxis?: "row" | "column";
}

/** Returns whether loop variable `varName` is owned (by value) vs borrowed (`&T`) in `ctx`. */
export function isLoopItemOwned(varName: string, ctx: EmitViewContext): boolean {
  if (ctx.loopItemOwnedVars?.has(varName)) {
    return ctx.loopItemOwnedVars.get(varName)!;
  }
  return Boolean(ctx.loopItemOwned);
}

export type NodeEmitter = (node: IrNode, ctx: EmitViewContext) => string;

/** Resolves loop disambiguators (`__draki_key_N` when keyed, else loop index var). */
function resolveLoopDisambiguators(ctx: EmitViewContext): {
  vars: string[];
  hasKeyVar: boolean;
} {
  const indices = ctx.loopIndexVars ?? [];
  const keyVars = ctx.loopKeyVars ?? [];
  let hasKeyVar = false;
  const vars = indices.map((idx, i) => {
    const kv = keyVars[i];
    if (kv) {
      hasKeyVar = true;
      return kv;
    }
    return idx;
  });
  return { vars, hasKeyVar };
}

/** Formats a compact Draki `uid: u32` into a zero-alloc loop-safe `Into<gpui::ElementId>` expression. */
export function emitDebugUidElementIdExpr(uid: number, ctx: EmitViewContext): string {
  const { vars, hasKeyVar } = resolveLoopDisambiguators(ctx);
  if (vars.length === 0) {
    return ctx.compactDevtools
      ? `__dt_id(${uid})`
      : `draki_gpui_core::devtools::debug_element_id(${uid}u32)`;
  }
  if (vars.length === 1 && !hasKeyVar) {
    return ctx.compactDevtools
      ? `__dt_lid(${uid}, ${vars[0]!})`
      : `draki_gpui_core::devtools::debug_loop_element_id(${uid}u32, ${vars[0]!})`;
  }
  const fmt = `uid:${uid}[${vars.map(() => "{}").join(",")}]`;
  const expr = `gpui::SharedString::from(format!(${JSON.stringify(fmt)}, ${vars.join(", ")}))`;
  if (ctx.tooltipCaptures && hasKeyVar) {
    const name = `__draki_tt_${ctx.tooltipCaptures.length}`;
    ctx.tooltipCaptures.push({ name, init: expr });
    return `${name}.clone()`;
  }
  return expr;
}

/** Emits a lazy closure returning the active `<For>` loop instance key when inside loops. */
export function emitTrackedLoopKeyClosure(ctx: EmitViewContext): string {
  const { vars } = resolveLoopDisambiguators(ctx);
  if (vars.length === 0) return "|| None";
  if (vars.length === 1) {
    return `|| Some(format!("{}", ${vars[0]!}))`;
  }
  const fmt = vars.map(() => "{}").join(",");
  return `|| Some(format!(${JSON.stringify(fmt)}, ${vars.join(", ")}))`;
}

/** Formats a Draki debug node ID into a loop-safe `Into<gpui::ElementId>` expression. */
export function emitDebugElementIdExpr(nodeId: string, ctx: EmitViewContext): string {
  const { vars, hasKeyVar } = resolveLoopDisambiguators(ctx);
  if (vars.length === 0) {
    return `gpui::SharedString::from(${JSON.stringify(nodeId)})`;
  }
  if (vars.length === 1 && !hasKeyVar) {
    return `(${JSON.stringify(nodeId)}, ${vars[0]!})`;
  }
  const fmt = `${nodeId}[${vars.map(() => "{}").join(",")}]`;
  const expr = `gpui::SharedString::from(format!(${JSON.stringify(fmt)}, ${vars.join(", ")}))`;
  if (ctx.tooltipCaptures && hasKeyVar) {
    const name = `__draki_tt_${ctx.tooltipCaptures.length}`;
    ctx.tooltipCaptures.push({ name, init: expr });
    return `${name}.clone()`;
  }
  return expr;
}

/** Emits a `gpui::div()` with a compact debug `ElementId` attached when `ctx.devtools` is enabled. */
export function emitDevToolsDivExpr(node: IrNode, ctx: EmitViewContext): string {
  if (ctx.devtools && node.debug?.uid !== undefined) {
    return `gpui::div().id(${emitDebugUidElementIdExpr(node.debug.uid, ctx)})`;
  }
  return "gpui::div()";
}

/** Wraps a GPUI `Styled` element expression with zero-cost dormant `apply_devtools_style_uid` when `ctx.devtools` is enabled. */
export function wrapDevToolsStyleExpr(
  expr: string,
  node: IrNode,
  ctx: EmitViewContext,
): string {
  if (ctx.devtools && node.debug?.uid !== undefined) {
    return ctx.compactDevtools
      ? `__dt_sty(${expr}, ${node.debug.uid}, devtools_active, devtools_hub)`
      : `draki_gpui_core::devtools::apply_devtools_style_uid(${expr}, ${node.debug.uid}u32, devtools_active, devtools_hub)`;
  }
  return expr;
}

export type TrackedTextInfo =
  | { kind: "none" }
  | { kind: "static"; literal: string }
  | { kind: "dynamic"; closure: string };

/**
 * Emits module-level non-generic DevTools helper functions & aliases so `--devtools` builds
 * avoid monomorphizing `track_node_if_active` + two anonymous closures at every UI node site.
 */
export function emitGpuiCompactDevToolsHelpers(): string[] {
  return [
    "#[allow(unused_imports)]",
    "use draki_gpui_core::devtools::{",
    "    TrackedNodeSpec as __DtSpec, apply_devtools_style_uid as __dt_sty,",
    "    apply_devtools_style_uid_in_place as __dt_sty_mut, debug_element_id as __dt_id,",
    "    debug_loop_element_id as __dt_lid, track_node_if_active as __dt_track_dyn,",
    "};",
    "#[allow(dead_code)]",
    "fn __draki_dt_none() -> Option<String> {",
    "    None",
    "}",
    "#[inline(always)]",
    "#[allow(dead_code)]",
    "fn __draki_dt_node(",
    "    active: bool,",
    "    el: gpui::AnyElement,",
    "    uid: u32,",
    "    test_id: Option<&'static str>,",
    "    tag: &'static str,",
    "    clip_children: bool,",
    "    hub: &draki_gpui_core::draki_devtools::DevToolsHub,",
    ") -> gpui::AnyElement {",
    "    if !active {",
    "        return el;",
    "    }",
    "    __dt_track_dyn(",
    "        true,",
    "        el,",
    "        __DtSpec { uid, test_id, tag, clip_children },",
    "        __draki_dt_none,",
    "        __draki_dt_none,",
    "        hub,",
    "    )",
    "}",
    "#[inline(always)]",
    "#[allow(dead_code, clippy::too_many_arguments)]",
    "fn __draki_dt_text(",
    "    active: bool,",
    "    el: gpui::AnyElement,",
    "    uid: u32,",
    "    test_id: Option<&'static str>,",
    "    tag: &'static str,",
    "    clip_children: bool,",
    "    text: &'static str,",
    "    hub: &draki_gpui_core::draki_devtools::DevToolsHub,",
    ") -> gpui::AnyElement {",
    "    if !active {",
    "        return el;",
    "    }",
    "    __dt_track_dyn(",
    "        true,",
    "        el,",
    "        __DtSpec { uid, test_id, tag, clip_children },",
    "        __draki_dt_none,",
    "        move || Some(text.to_string()),",
    "        hub,",
    "    )",
    "}",
    "#[inline(always)]",
    "#[allow(dead_code)]",
    "fn __dt_n(",
    "    active: bool,",
    "    el: gpui::AnyElement,",
    "    uid: u32,",
    "    tag: &'static str,",
    "    hub: &draki_gpui_core::draki_devtools::DevToolsHub,",
    ") -> gpui::AnyElement {",
    "    __draki_dt_node(active, el, uid, None, tag, false, hub)",
    "}",
    "#[inline(always)]",
    "#[allow(dead_code)]",
    "fn __dt_s(",
    "    active: bool,",
    "    el: gpui::AnyElement,",
    "    uid: u32,",
    "    tag: &'static str,",
    "    text: &'static str,",
    "    hub: &draki_gpui_core::draki_devtools::DevToolsHub,",
    ") -> gpui::AnyElement {",
    "    __draki_dt_text(active, el, uid, None, tag, false, text, hub)",
    "}",
  ];
}

/** Wraps an emitted GPUI `AnyElement` expression with DevTools bounds/text tracking. */
export function wrapGpuiTrackedNode(
  expr: string,
  node: IrNode,
  ctx: EmitViewContext,
  textInfo: TrackedTextInfo,
): string {
  const uid = node.debug?.uid;
  if (!ctx.devtools || uid === undefined) return expr;

  const testIdOpt = node.debug?.testId ? `Some(${JSON.stringify(node.debug.testId)})` : "None";
  const tagLit = JSON.stringify(node.tag);
  const clip = nodeClipsChildren(node);
  const inLoop = (ctx.loopIndexVars?.length ?? 0) > 0;

  if (!ctx.compactDevtools) {
    const loopKeyClosure = emitTrackedLoopKeyClosure(ctx);
    const textClosure =
      textInfo.kind === "none"
        ? "|| None"
        : textInfo.kind === "static"
          ? `|| Some((${textInfo.literal}).to_string())`
          : textInfo.closure;
    return `draki_gpui_core::devtools::track_node_if_active(devtools_active, ${expr}, draki_gpui_core::devtools::TrackedNodeSpec { uid: ${uid}u32, test_id: ${testIdOpt}, tag: ${tagLit}, clip_children: ${clip} }, ${loopKeyClosure}, ${textClosure}, devtools_hub)`;
  }

  if (!inLoop) {
    if (textInfo.kind === "none") {
      return !node.debug?.testId && !clip
        ? `__dt_n(devtools_active, ${expr}, ${uid}, ${tagLit}, devtools_hub)`
        : `__draki_dt_node(devtools_active, ${expr}, ${uid}, ${testIdOpt}, ${tagLit}, ${clip}, devtools_hub)`;
    }
    if (textInfo.kind === "static") {
      return !node.debug?.testId && !clip
        ? `__dt_s(devtools_active, ${expr}, ${uid}, ${tagLit}, ${textInfo.literal}, devtools_hub)`
        : `__draki_dt_text(devtools_active, ${expr}, ${uid}, ${testIdOpt}, ${tagLit}, ${clip}, ${textInfo.literal}, devtools_hub)`;
    }
    return `__dt_track_dyn(devtools_active, ${expr}, __DtSpec { uid: ${uid}, test_id: ${testIdOpt}, tag: ${tagLit}, clip_children: ${clip} }, __draki_dt_none, ${textInfo.closure}, devtools_hub)`;
  }

  const loopKeyClosure = emitTrackedLoopKeyClosure(ctx);
  const textArg =
    textInfo.kind === "none"
      ? "__draki_dt_none"
      : textInfo.kind === "static"
        ? `|| Some(${textInfo.literal}.to_string())`
        : textInfo.closure;
  return `__dt_track_dyn(devtools_active, ${expr}, __DtSpec { uid: ${uid}, test_id: ${testIdOpt}, tag: ${tagLit}, clip_children: ${clip} }, ${loopKeyClosure}, ${textArg}, devtools_hub)`;
}

/** Deterministic 31-bit FNV-1a site discriminator for `base` (fits `usize` on 32-bit targets). */
function elementSiteId(base: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < base.length; i += 1) {
    hash ^= base.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0) & 0x7fffffff;
}

/** Allocates a Rust expression implementing `Into<gpui::ElementId>` that is unique across siblings and `<For>` iterations. */
export function allocElementIdExpr(
  prefix: string,
  explicitId: string | undefined,
  ctx: EmitViewContext,
  debugNodeId?: string | number,
): string {
  if (!explicitId && ctx.devtools && typeof debugNodeId === "number") {
    return emitDebugUidElementIdExpr(debugNodeId, ctx);
  }
  const useDebugId = !explicitId && Boolean(ctx.devtools && typeof debugNodeId === "string");
  const base =
    explicitId ??
    (useDebugId
      ? (debugNodeId as string)
      : ctx.idCounter
        ? ctx.idCounter.next(prefix)
        : `draki_${prefix}`);
  const { vars, hasKeyVar } = resolveLoopDisambiguators(ctx);
  if (vars.length === 0) {
    return JSON.stringify(base);
  }
  if (vars.length === 1 && !hasKeyVar) {
    return `(${JSON.stringify(base)}, ${vars[0]!})`;
  }
  if (!useDebugId && vars.length === 2 && !hasKeyVar) {
    // Zero-alloc `ElementId::NamedInteger`: pack both loop indices into one `u64`.
    return `(${JSON.stringify(base)}, ((${vars[0]!} as u64) << 32) | ((${vars[1]!} as u32) as u64))`;
  }
  if (!useDebugId && vars.length === 1 && hasKeyVar) {
    // Zero-format `ElementId::NamedInteger(key, site)`: the per-site integer keeps IDs of
    // different elements sharing one `<For key>` distinct without `format!`.
    const expr = `(${vars[0]!}.clone(), ${elementSiteId(base)}usize)`;
    if (ctx.tooltipCaptures) {
      const name = `__draki_tt_${ctx.tooltipCaptures.length}`;
      ctx.tooltipCaptures.push({ name, init: expr });
      return `${name}.clone()`;
    }
    return expr;
  }
  const escapedBase = base.replace(/\{/g, "{{").replace(/\}/g, "}}");
  const fmt = useDebugId
    ? `${escapedBase}[${vars.map(() => "{}").join(",")}]`
    : `${escapedBase}_${vars.map(() => "{}").join("_")}`;
  const expr = `gpui::SharedString::from(format!(${JSON.stringify(fmt)}, ${vars.join(", ")}))`;
  if (ctx.tooltipCaptures && hasKeyVar) {
    const name = `__draki_tt_${ctx.tooltipCaptures.length}`;
    ctx.tooltipCaptures.push({ name, init: expr });
    return `${name}.clone()`;
  }
  return expr;
}

/** Allocates a Rust `&str` expression for keying `InputHost` entries uniquely. */
export function allocInputKeyExpr(
  prefix: string,
  explicitId: string | undefined,
  ctx: EmitViewContext,
): string {
  let base: string;
  if (explicitId) {
    base = ctx.unitScope ? `${ctx.unitScope}_${explicitId}` : explicitId;
  } else if (ctx.idCounter) {
    base = ctx.idCounter.next(prefix);
  } else {
    base = ctx.unitScope ? `${ctx.unitScope}_draki_${prefix}` : `draki_${prefix}`;
  }
  const { vars, hasKeyVar } = resolveLoopDisambiguators(ctx);
  if (vars.length === 0) {
    return JSON.stringify(base);
  }
  const escapedBase = base.replace(/\{/g, "{{").replace(/\}/g, "}}");
  const fmt = `${escapedBase}_${vars.map(() => "{}").join("_")}`;
  const fmtExpr = `format!(${JSON.stringify(fmt)}, ${vars.join(", ")})`;
  if (ctx.tooltipCaptures && hasKeyVar) {
    const name = `__draki_tt_${ctx.tooltipCaptures.length}`;
    ctx.tooltipCaptures.push({ name, init: fmtExpr });
    return `${name}.as_str()`;
  }
  return `&${fmtExpr}`;
}

function visitChildNodes(n: IrNode, visit: (child: IrNode) => void): void {
  for (const val of Object.values(n.props)) {
    if (val.kind === "node") {
      visit(val.node);
    } else if (val.kind === "table_spec") {
      for (const col of val.columns) {
        if (col.header_node) visit(col.header_node);
        if (col.cell) visit(col.cell);
        if (col.static_cells) {
          for (const c of col.static_cells) visit(c);
        }
      }
    } else if (val.kind === "pane_grid_spec") {
      for (const pane of val.panes) visit(pane.body);
    }
  }
  for (const child of n.children) {
    if (child.kind === "node") visit(child.node);
  }
}

export function emitSvgPoolConstants(svgPool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [xml, constName] of sortSvgPoolEntries(svgPool)) {
    const minXml = minifySvgXml(xml);
    lines.push(`const ${constName}: &[u8] = ${JSON.stringify(minXml)}.as_bytes();`);
  }
  return lines;
}

function emitGpuiImageLoadExpr(fileName: string, externalize: boolean): string {
  if (!externalize) {
    return `draki_gpui_core::image_from_bytes(${JSON.stringify(fileName)}, include_bytes!(${JSON.stringify(`images/${fileName}`)}).as_slice())`;
  }
  const relResPath = JSON.stringify(`draki-assets/images/${fileName}`);
  return `{ #[cfg(not(target_arch = "wasm32"))] { let __p = draki_runtime::resource_path(${relResPath}); let __b = std::fs::read(&__p).unwrap_or_else(|e| panic!("failed to read bundled image {}: {e}", __p.display())); draki_gpui_core::image_from_bytes(${JSON.stringify(fileName)}, &__b) } #[cfg(target_arch = "wasm32")] { draki_gpui_core::image_from_bytes(${JSON.stringify(fileName)}, include_bytes!(${relResPath}).as_slice()) } }`;
}

export function emitImagePoolConstants(
  imagePool: Map<string, string>,
  options?: { inlineAssetMaxBytes?: number | undefined },
): string[] {
  const lines: string[] = [];
  for (const [fileName, constName] of imagePool.entries()) {
    const asset = resolveRegisteredImage(fileName);
    const externalize = Boolean(
      asset && shouldExternalizeAsset(asset.bytes.byteLength, options?.inlineAssetMaxBytes),
    );
    lines.push(
      `static ${constName}: std::sync::LazyLock<std::sync::Arc<gpui::Image>> = std::sync::LazyLock::new(|| ${emitGpuiImageLoadExpr(fileName, externalize)});`,
    );
  }
  return lines;
}

export function collectReferencedImageAssets(
  roots: readonly IrNode[],
): ImageFileAsset[] {
  const assets = new Map<string, ImageFileAsset>();
  function visit(n: IrNode): void {
    const src = n.props.src;
    if (src?.kind === "image_asset" && !assets.has(src.file_name)) {
      const asset = resolveRegisteredImage(src.file_name);
      if (asset) assets.set(asset.fileName, asset);
    }
    visitChildNodes(n, visit);
  }
  for (const root of roots) visit(root);
  return Array.from(assets.values());
}

export function collectReferencedFontAssets(roots: readonly IrNode[]): FontFileAsset[] {
  const seenFamilies = new Set<string>();
  const assets = new Map<string, FontFileAsset>();
  function visit(n: IrNode): void {
    const family = n.props.font_family;
    if (family?.kind === "string" && !seenFamilies.has(family.value)) {
      seenFamilies.add(family.value);
      const ref = resolveRegisteredFont(family.value);
      if (ref) {
        for (const file of ref.files) assets.set(file.fileName, file);
      }
    }
    visitChildNodes(n, visit);
  }
  for (const root of roots) visit(root);
  return Array.from(assets.values());
}

export function internSvg(xml: string, ctx: EmitViewContext): string {
  const minXml = minifySvgXml(xml);
  if (!ctx.svgPool) return `${JSON.stringify(minXml)}.as_bytes()`;
  return internSvgPoolIcon(minXml, ctx.svgPool);
}

export function internImage(fileName: string, ctx: EmitViewContext): string {
  if (!ctx.imagePool) {
    const asset = resolveRegisteredImage(fileName);
    const externalize = Boolean(
      asset && shouldExternalizeAsset(asset.bytes.byteLength, ctx.inlineAssetMaxBytes),
    );
    return emitGpuiImageLoadExpr(fileName, externalize);
  }
  const existing = ctx.imagePool.get(fileName);
  if (existing) return `${existing}.clone()`;
  const name = `IMG_ASSET_${ctx.imagePool.size}`;
  ctx.imagePool.set(fileName, name);
  return `${name}.clone()`;
}
