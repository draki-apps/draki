import {
  resolveRegisteredFont,
  resolveRegisteredImage,
  type FontFileAsset,
  type ImageFileAsset,
  type IrNode,
  type PageIrEntry,
} from "@draki/core";
import type { ViewHoistPool } from "./hoist.ts";
import type { AutoMessageCollector } from "../state_emit.ts";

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
  batchMsgCtor?: string;
  mode: ViewMode;
  svgPool?: Map<string, string>;
  imagePool?: Map<string, string>;
  motionCurves?: Map<string, string>;
  motionTracks?: Map<string, string>;
  hoistPool?: ViewHoistPool;
  autoMessages?: AutoMessageCollector;
  idCounter?: ViewIdCounter;
  /** Unique per-unit scope prefix (e.g. `page_home`, `layout_root`, `slot_drawer_0`) preventing InputHost key collisions. */
  unitScope?: string;
  /** Active enclosing `<For>` loop index identifiers for disambiguating GPUI ElementIds. */
  loopIndexVars?: string[];
  /** Active enclosing `<For>` loop item identifiers. */
  loopItemVars?: string[];
  loopItemOwned?: boolean;
  loopItemLocalBorrow?: boolean;
  /** Per-loop-variable ownership map so nested `<For>` loops never shadow outer item borrow modes. */
  loopItemOwnedVars?: ReadonlyMap<string, boolean>;
  /** True when emitting inside a GPUI `&mut gpui::App` closure (such as `element_tooltip`) rather than `&mut gpui::Context<App>`. */
  inAppCx?: boolean;
  /** Optional capture sink for hoisting dynamic values out of `'static` closures like `element_tooltip`. */
  tooltipCaptures?: Array<{ name: string; init: string }>;
  /** Whether DevTools debug IDs and live style override hooks are emitted into views. */
  devtools?: boolean;
}

/** Returns whether loop variable `varName` is owned (by value) vs borrowed (`&T`) in `ctx`. */
export function isLoopItemOwned(varName: string, ctx: EmitViewContext): boolean {
  if (ctx.loopItemOwnedVars?.has(varName)) {
    return ctx.loopItemOwnedVars.get(varName)!;
  }
  return Boolean(ctx.loopItemOwned);
}

export type NodeEmitter = (node: IrNode, ctx: EmitViewContext) => string;

/** Formats a Draki debug node ID into a loop-safe `Into<gpui::ElementId>` expression. */
export function emitDebugElementIdExpr(nodeId: string, ctx: EmitViewContext): string {
  const indices = ctx.loopIndexVars ?? [];
  if (indices.length === 0) {
    return `gpui::SharedString::from(${JSON.stringify(nodeId)})`;
  }
  if (indices.length === 1) {
    return `(${JSON.stringify(nodeId)}, ${indices[0]!})`;
  }
  const fmt = `${nodeId}[${indices.map(() => "{}").join(",")}]`;
  return `gpui::SharedString::from(format!(${JSON.stringify(fmt)}, ${indices.join(", ")}))`;
}

/** Emits a `gpui::div()` with a unique debug `ElementId` attached when `ctx.devtools` is enabled. */
export function emitDevToolsDivExpr(node: IrNode, ctx: EmitViewContext): string {
  if (ctx.devtools && node.debug?.id) {
    return `gpui::div().id(${emitDebugElementIdExpr(node.debug.id, ctx)})`;
  }
  return "gpui::div()";
}

/** Wraps a GPUI `Styled` element expression with `apply_devtools_style` when `ctx.devtools` is enabled. */
export function wrapDevToolsStyleExpr(
  expr: string,
  node: IrNode,
  ctx: EmitViewContext,
): string {
  if (ctx.devtools && node.debug?.id) {
    return `draki_gpui_core::devtools::apply_devtools_style(${expr}, ${JSON.stringify(node.debug.id)}, devtools_hub)`;
  }
  return expr;
}

/** Allocates a Rust expression implementing `Into<gpui::ElementId>` that is unique across siblings and `<For>` iterations. */
export function allocElementIdExpr(
  prefix: string,
  explicitId: string | undefined,
  ctx: EmitViewContext,
  debugNodeId?: string,
): string {
  const useDebugId = !explicitId && Boolean(ctx.devtools && debugNodeId);
  const base =
    explicitId ??
    (useDebugId
      ? debugNodeId!
      : ctx.idCounter
        ? ctx.idCounter.next(prefix)
        : `draki_${prefix}`);
  const indices = ctx.loopIndexVars ?? [];
  if (indices.length === 0) {
    return JSON.stringify(base);
  }
  if (indices.length === 1) {
    return `(${JSON.stringify(base)}, ${indices[0]!})`;
  }
  const escapedBase = base.replace(/\{/g, "{{").replace(/\}/g, "}}");
  const fmt = useDebugId
    ? `${escapedBase}[${indices.map(() => "{}").join(",")}]`
    : `${escapedBase}_${indices.map(() => "{}").join("_")}`;
  return `gpui::SharedString::from(format!(${JSON.stringify(fmt)}, ${indices.join(", ")}))`;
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
  const indices = ctx.loopIndexVars ?? [];
  if (indices.length === 0) {
    return JSON.stringify(base);
  }
  const escapedBase = base.replace(/\{/g, "{{").replace(/\}/g, "}}");
  const fmt = `${escapedBase}_${indices.map(() => "{}").join("_")}`;
  return `&format!(${JSON.stringify(fmt)}, ${indices.join(", ")})`;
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
  for (const [xml, constName] of svgPool.entries()) {
    lines.push(`const ${constName}: &[u8] = ${JSON.stringify(xml)}.as_bytes();`);
  }
  return lines;
}

export function emitImagePoolConstants(imagePool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [fileName, constName] of imagePool.entries()) {
    lines.push(
      `static ${constName}: std::sync::LazyLock<std::sync::Arc<gpui::Image>> = std::sync::LazyLock::new(|| draki_gpui_core::image_from_bytes(${JSON.stringify(fileName)}, include_bytes!(${JSON.stringify(`images/${fileName}`)}).as_slice()));`,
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
  if (!ctx.svgPool) return `${JSON.stringify(xml)}.as_bytes()`;
  const existing = ctx.svgPool.get(xml);
  if (existing) return existing;
  const name = `SVG_ICON_${ctx.svgPool.size}`;
  ctx.svgPool.set(xml, name);
  return name;
}

export function internImage(fileName: string, ctx: EmitViewContext): string {
  if (!ctx.imagePool) {
    return `draki_gpui_core::image_from_bytes(${JSON.stringify(fileName)}, include_bytes!(${JSON.stringify(`images/${fileName}`)}).as_slice())`;
  }
  const existing = ctx.imagePool.get(fileName);
  if (existing) return `${existing}.clone()`;
  const name = `IMG_ASSET_${ctx.imagePool.size}`;
  ctx.imagePool.set(fileName, name);
  return `${name}.clone()`;
}
