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

export type ViewMode =
  | {
      kind: "routed_page";
      pages: Pick<PageIrEntry, "segments" | "variantName">[];
      msgPath?: string;
      stateModPath?: string;
    }
  | {
      kind: "routed_layout";
      pages: Pick<PageIrEntry, "segments" | "variantName">[];
      msgPath?: string;
      appMsgVariant?: string;
      stateModPath?: string;
    };

export interface LoopVarInfo {
  owned: boolean;
  localBorrow: boolean;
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
  lottiePool?: Map<string, string>;
  hoistPool?: ViewHoistPool;
  autoMessages?: AutoMessageCollector;
  loopItemOwned?: boolean;
  /** True when loop `item` borrows a function-local hoisted Vec (`let __draki_cN`) so text widgets must clone it. */
  loopItemLocalBorrow?: boolean;
  /** Per-variable borrow/ownership tracking for nested `<For>` loops (`item`, `item_1`, ...). */
  loopVars?: ReadonlyMap<string, LoopVarInfo>;
  /** Enable embedded DevTools element wrappers and live chart instrumentation. */
  devtools?: boolean;
  /** True when the app declares any in-app keyboard shortcuts (wires TextEditor Escape capture). */
  hasAnyShortcuts?: boolean;
  /** True when `<ComboBox>` should be wrapped in `__DrakiComboBoxFocus` for focusable::count(). */
  trackComboBoxFocus?: boolean;
}

export type NodeEmitter = (node: IrNode, ctx: EmitViewContext) => string;

export interface TreeAnimAnalysis {
  hasContinuousAnim: boolean;
  hasColorTransition: boolean;
  transitionDurationMs?: number;
  transitionEase?: string;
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

export function irNodeHasTag(root: IrNode, tag: string): boolean {
  let found = false;
  function visit(n: IrNode): void {
    if (found) return;
    if (n.tag === tag) {
      found = true;
      return;
    }
    visitChildNodes(n, visit);
  }
  visit(root);
  return found;
}

export function irNodeHasDynamicColor(root: IrNode): boolean {
  let found = false;
  function visit(n: IrNode): void {
    if (found) return;
    const dyn = n.dynamic_styles;
    if (dyn && (dyn.bg !== undefined || dyn.color !== undefined || dyn.border_color !== undefined)) {
      found = true;
      return;
    }
    visitChildNodes(n, visit);
  }
  visit(root);
  return found;
}

export function analyzeNodeAnimations(node: IrNode): TreeAnimAnalysis {
  const result: TreeAnimAnalysis = {
    hasContinuousAnim: false,
    hasColorTransition: false,
  };

  function visit(n: IrNode): void {
    const animate = n.props.animate;
    if (
      animate?.kind === "string" &&
      (animate.value === "spin" || animate.value === "pulse" || animate.value === "bounce")
    ) {
      result.hasContinuousAnim = true;
    }

    const transition = n.props.transition;
    if (
      transition?.kind === "string" &&
      (transition.value === "colors" || transition.value === "all")
    ) {
      result.hasColorTransition = true;
      if (result.transitionDurationMs === undefined && n.props.duration?.kind === "number") {
        result.transitionDurationMs = n.props.duration.value;
      }
      if (result.transitionEase === undefined && n.props.ease?.kind === "string") {
        result.transitionEase = n.props.ease.value;
      }
    }

    visitChildNodes(n, visit);
  }

  visit(node);
  return result;
}

export function emitColorLerpHelper(): string[] {
  return [
    "#[allow(dead_code)]",
    "fn draki_lerp_color(a: iced::Color, b: iced::Color, t: f32) -> iced::Color {",
    "    let t = t.clamp(0.0, 1.0);",
    "    iced::Color {",
    "        r: a.r + (b.r - a.r) * t,",
    "        g: a.g + (b.g - a.g) * t,",
    "        b: a.b + (b.b - a.b) * t,",
    "        a: a.a + (b.a - a.a) * t,",
    "    }",
    "}",
  ];
}

export function emitHexColorParserHelper(): string[] {
  return [
    "#[allow(dead_code)]",
    "fn __draki_parse_hex_color(raw: &str) -> Option<iced::Color> {",
    "    let hex = raw.trim().strip_prefix('#')?;",
    "    if !hex.is_ascii() {",
    "        return None;",
    "    }",
    "    match hex.len() {",
    "        3 => {",
    "            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;",
    "            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;",
    "            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;",
    "            Some(iced::Color::from_rgb8(r * 17, g * 17, b * 17))",
    "        }",
    "        4 => {",
    "            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;",
    "            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;",
    "            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;",
    "            let a = u8::from_str_radix(&hex[3..4], 16).ok()?;",
    "            Some(iced::Color::from_rgba8(r * 17, g * 17, b * 17, f32::from(a * 17) / 255.0_f32))",
    "        }",
    "        6 => {",
    "            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;",
    "            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;",
    "            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;",
    "            Some(iced::Color::from_rgb8(r, g, b))",
    "        }",
    "        8 => {",
    "            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;",
    "            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;",
    "            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;",
    "            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;",
    "            Some(iced::Color::from_rgba8(r, g, b, f32::from(a) / 255.0_f32))",
    "        }",
    "        _ => None,",
    "    }",
    "}",
  ];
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
      `static ${constName}: std::sync::LazyLock<iced::widget::image::Handle> = std::sync::LazyLock::new(|| iced::widget::image::Handle::from_bytes(include_bytes!(${JSON.stringify(`images/${fileName}`)}).as_slice()));`,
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

export function internImage(fileName: string, ctx: EmitViewContext): string {
  if (!ctx.imagePool) {
    return `iced::widget::image::Handle::from_bytes(include_bytes!(${JSON.stringify(`images/${fileName}`)}).as_slice())`;
  }
  const existing = ctx.imagePool.get(fileName);
  if (existing) return `${existing}.clone()`;
  const name = `IMG_ASSET_${ctx.imagePool.size}`;
  ctx.imagePool.set(fileName, name);
  return `${name}.clone()`;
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
        for (const file of ref.files) {
          assets.set(file.fileName, file);
        }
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

export function hasColorTransition(node: IrNode): boolean {
  const t = node.props.transition;
  return t?.kind === "string" && (t.value === "colors" || t.value === "all");
}

export function isPulseAnimated(node: IrNode): boolean {
  return node.props.animate?.kind === "string" && node.props.animate.value === "pulse";
}
