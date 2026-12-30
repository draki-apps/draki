import {
  resolveRegisteredFont,
  resolveRegisteredImage,
  type FontFileAsset,
  type ImageFileAsset,
  type IrNode,
  type PageIrEntry,
} from "@draki/core";
import type { AutoMessageCollector } from "../state_emit.ts";
import type { ViewHoistPool } from "./hoist.ts";
import { assertIdent, escapeRustString } from "./primitives.ts";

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

  public next(prefix: string): string {
    const id = `draki_${prefix}_${this.count}`;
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
  lottiePool?: Map<string, string>;
  motionCurves?: Map<string, string>;
  motionTracks?: Map<string, string>;
  hoistPool?: ViewHoistPool;
  autoMessages?: AutoMessageCollector;
  idCounter?: ViewIdCounter;
  loopIndexVars?: string[];
  loopItemOwned?: boolean;
  loopItemLocalBorrow?: boolean;
  loopItemOwnedByVar?: ReadonlyMap<string, boolean>;
  devtools?: boolean;
}

export function isLoopItemOwned(varName: string, ctx: EmitViewContext): boolean {
  if (ctx.loopItemOwnedByVar) {
    const owned = ctx.loopItemOwnedByVar.get(varName);
    if (owned !== undefined) return owned;
  }
  return Boolean(ctx.loopItemOwned);
}

export type NodeEmitter = (node: IrNode, ctx: EmitViewContext) => string;

/** Allocates a loop-safe Rust string expression for keying motion controllers and DOM elements. */
export function allocWidgetIdExpr(
  prefix: string,
  explicitId: string | undefined,
  ctx: EmitViewContext,
): string {
  const base = explicitId ?? (ctx.idCounter ? ctx.idCounter.next(prefix) : `draki_${prefix}`);
  const indices = ctx.loopIndexVars ?? [];
  if (indices.length === 0) {
    return escapeRustString(base);
  }
  const safeBase = base.replace(/\{/g, "{{").replace(/\}/g, "}}");
  const fmt = `${safeBase}_${indices.map(() => "{}").join("_")}`;
  const safeIndices = indices.map((v) => assertIdent(v, "loop index"));
  return `format!(${escapeRustString(fmt)}, ${safeIndices.join(", ")})`;
}

export function internSvg(xml: string, ctx: EmitViewContext): string {
  if (!ctx.svgPool) return escapeRustString(xml);
  const existing = ctx.svgPool.get(xml);
  if (existing) return existing;
  const name = `SVG_ICON_${ctx.svgPool.size}`;
  ctx.svgPool.set(xml, name);
  return name;
}

export function internImageDataUri(dataUri: string, ctx: EmitViewContext): string {
  if (!ctx.imagePool) return escapeRustString(dataUri);
  const existing = ctx.imagePool.get(dataUri);
  if (existing) return existing;
  const name = `IMAGE_DATA_${ctx.imagePool.size}`;
  ctx.imagePool.set(dataUri, name);
  return name;
}

export function emitSvgPoolConstants(svgPool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [xml, constName] of svgPool.entries()) {
    lines.push(`const ${constName}: &str = ${escapeRustString(xml)};`);
  }
  return lines;
}

export function emitImagePoolConstants(imagePool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [dataUri, constName] of imagePool.entries()) {
    lines.push(`const ${constName}: &str = ${escapeRustString(dataUri)};`);
  }
  return lines;
}

export function emitMotionCurveConstants(curvePool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [key, constName] of curvePool.entries()) {
    lines.push("#[allow(clippy::approx_constant)]");
    lines.push(`const ${constName}: [f32; 65] = [${key}];`);
  }
  return lines;
}

export function emitMotionTrackConstants(trackPool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [key, constName] of trackPool.entries()) {
    lines.push("#[allow(clippy::approx_constant)]");
    lines.push(`const ${constName}: [draki_web_core::draki_motion::MotionPose; 65] = [${key}];`);
  }
  return lines;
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

export function collectReferencedImageAssets(roots: readonly IrNode[]): ImageFileAsset[] {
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
