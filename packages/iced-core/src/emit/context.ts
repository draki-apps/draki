import {
  internSvgPoolIcon,
  resolveRegisteredFont,
  resolveRegisteredImage,
  shouldExternalizeAsset,
  sortSvgPoolEntries,
  type FontFileAsset,
  type ImageFileAsset,
  type IrExpr,
  type IrNode,
  type PageIrEntry,
  type RustContractSpec,
} from "@draki/core";
import type { AutoMessageCollector } from "../state_emit.ts";
import type { ViewHoistPool } from "./hoist.ts";
import type { IcedViewOutliner } from "./outline.ts";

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
  /** Resolved Rust element type (e.g. `String`, `UiRow`) when statically known. */
  rustType?: string;
}

export interface EmitViewContext {
  dataReceiver?: string;
  uiReceiver?: string;
  dataMsgWrap?: (inner: string) => string;
  uiMsgWrap?: (inner: string) => string;
  dataMsgPath?: string;
  uiMsgPath?: string;
  /** Module path owning generated pure-TSX UI state & struct types (e.g. `page_home` or `page_home_ui`). */
  uiModPath?: string;
  /** Paired Rust `#[draki_model]` contract metadata, if present on this unit. */
  contract?: RustContractSpec;
  batchMsgCtor?: string;
  mode: ViewMode;
  svgPool?: Map<string, string>;
  imagePool?: Map<string, string>;
  inlineAssetMaxBytes?: number;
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
  /** Active enclosing `<For>` loop index identifiers for runtime DevTools loop-key disambiguation. */
  loopIndexVars?: string[];
  /** Parallel to `loopIndexVars`: key expression when the enclosing `<For>` declares `key={...}`. */
  loopKeyExprs?: Array<IrExpr | undefined>;
  /** Enable embedded DevTools element wrappers and live chart instrumentation. */
  devtools?: boolean;
  /** True when the app declares any in-app keyboard shortcuts (wires TextEditor Escape capture). */
  hasAnyShortcuts?: boolean;
  /** True when `<ComboBox>` should be wrapped in `__DrakiComboBoxFocus` for focusable::count(). */
  trackComboBoxFocus?: boolean;
  /** Automatic Debug-mode stack-frame outliner for large views. */
  outliner?: IcedViewOutliner;
  /** True when inside a local closure binding (e.g. `<Table>` `row`) not tracked in `loopVars`. */
  inLocalScope?: boolean;
  /** Current linear single-child wrapper nesting depth within the active Rust function. */
  inlineChainDepth?: number;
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

/** True when `root` contains a `<Markdown>` widget using `source` / `content` (rather than `items`). */
export function irNodeHasMarkdownSource(root: IrNode): boolean {
  let found = false;
  function visit(n: IrNode): void {
    if (found) return;
    if (
      n.tag === "Markdown" &&
      !n.props.items &&
      Boolean(n.props.source ?? n.props.content)
    ) {
      found = true;
      return;
    }
    visitChildNodes(n, visit);
  }
  visit(root);
  return found;
}

function recordHasDynamicColor(
  rec: Record<string, import("@draki/core").IrValue> | undefined,
): boolean {
  return Boolean(
    rec && (rec.bg !== undefined || rec.color !== undefined || rec.border_color !== undefined),
  );
}

export function irNodeHasDynamicColor(root: IrNode): boolean {
  let found = false;
  function visit(n: IrNode): void {
    if (found) return;
    if (
      recordHasDynamicColor(n.dynamic_styles) ||
      recordHasDynamicColor(n.dynamic_dark_styles) ||
      (n.dynamic_states && Object.values(n.dynamic_states).some(recordHasDynamicColor))
    ) {
      found = true;
      return;
    }
    visitChildNodes(n, visit);
  }
  visit(root);
  return found;
}

export function irNodeHasDynamicTransformString(root: IrNode): boolean {
  let found = false;
  function visit(n: IrNode): void {
    if (found) return;
    if (
      n.dynamic_styles?.transform !== undefined ||
      n.dynamic_dark_styles?.transform !== undefined ||
      (n.dynamic_states &&
        Object.values(n.dynamic_states).some((s) => s?.transform !== undefined))
    ) {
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

export function emitCssTransformParserHelper(): string[] {
  return [
    "#[allow(dead_code)]",
    "fn __draki_parse_css_transform(raw: &str) -> (f32, f32, f32, f32) {",
    "    let mut tx: f32 = 0.0_f32;",
    "    let mut ty: f32 = 0.0_f32;",
    "    let mut scale: f32 = 1.0_f32;",
    "    let mut rot_deg: f32 = 0.0_f32;",
    "    let parse_px = |s: &str| -> Option<f32> {",
    "        let t = s.trim();",
    '        let num = t.strip_suffix("px").unwrap_or(t);',
    "        num.trim().parse::<f32>().ok().filter(|v| v.is_finite())",
    "    };",
    "    let parse_angle_deg = |s: &str| -> Option<f32> {",
    "        let t = s.trim();",
    '        if let Some(n) = t.strip_suffix("deg") {',
    "            n.trim().parse::<f32>().ok().filter(|v| v.is_finite())",
    '        } else if let Some(n) = t.strip_suffix("rad") {',
    "            n.trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(f32::to_degrees)",
    '        } else if let Some(n) = t.strip_suffix("turn") {',
    "            n.trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v * 360.0_f32)",
    "        } else {",
    "            t.parse::<f32>().ok().filter(|v| v.is_finite())",
    "        }",
    "    };",
    "    let mut rest = raw;",
    "    while let Some(open) = rest.find('(') {",
    "        let fn_name = rest[..open]",
    "            .trim()",
    "            .rsplit(|c: char| c.is_whitespace() || c == ';')",
    "            .next()",
    '            .unwrap_or("");',
    "        let after_open = &rest[open + 1..];",
    "        let Some(close) = after_open.find(')') else {",
    "            break;",
    "        };",
    "        let args_str = &after_open[..close];",
    "        rest = &after_open[close + 1..];",
    "        match fn_name {",
    '            "translateX" | "translatex" => {',
    "                if let Some(v) = parse_px(args_str) {",
    "                    tx += v;",
    "                }",
    "            }",
    '            "translateY" | "translatey" => {',
    "                if let Some(v) = parse_px(args_str) {",
    "                    ty += v;",
    "                }",
    "            }",
    '            "translate" => {',
    "                let mut parts = args_str.split(',');",
    "                if let Some(x) = parts.next().and_then(parse_px) {",
    "                    tx += x;",
    "                }",
    "                if let Some(y) = parts.next().and_then(parse_px) {",
    "                    ty += y;",
    "                }",
    "            }",
    '            "scale" => {',
    "                let mut parts = args_str.split(',');",
    "                if let Some(sx) = parts.next().and_then(parse_px) {",
    "                    let sy = parts.next().and_then(parse_px).unwrap_or(sx);",
    "                    scale *= (sx.max(0.001_f32) * sy.max(0.001_f32)).sqrt();",
    "                }",
    "            }",
    '            "scaleX" | "scalex" | "scaleY" | "scaley" => {',
    "                if let Some(s) = parse_px(args_str) {",
    "                    scale *= s.max(0.001_f32).sqrt();",
    "                }",
    "            }",
    '            "rotate" => {',
    "                if let Some(d) = parse_angle_deg(args_str) {",
    "                    rot_deg += d;",
    "                }",
    "            }",
    "            _ => {}",
    "        }",
    "    }",
    "    (tx, ty, scale, rot_deg)",
    "}",
  ];
}

export function emitSvgPoolConstants(svgPool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [xml, constName] of sortSvgPoolEntries(svgPool)) {
    lines.push(
      `static ${constName}: std::sync::LazyLock<iced::widget::svg::Handle> = std::sync::LazyLock::new(|| iced::widget::svg::Handle::from_memory(${JSON.stringify(xml)}.as_bytes()));`,
    );
  }
  return lines;
}

function emitIcedImageLoadExpr(fileName: string, externalize: boolean): string {
  if (!externalize) {
    return `iced::widget::image::Handle::from_bytes(include_bytes!(${JSON.stringify(`images/${fileName}`)}).as_slice())`;
  }
  const relResPath = JSON.stringify(`draki-assets/images/${fileName}`);
  return `{ #[cfg(not(target_arch = "wasm32"))] { let __p = draki_runtime::resource_path(${relResPath}); let __b = std::fs::read(&__p).unwrap_or_else(|e| panic!("failed to read bundled image {}: {e}", __p.display())); iced::widget::image::Handle::from_bytes(__b) } #[cfg(target_arch = "wasm32")] { iced::widget::image::Handle::from_bytes(include_bytes!(${relResPath}).as_slice()) } }`;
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
      `static ${constName}: std::sync::LazyLock<iced::widget::image::Handle> = std::sync::LazyLock::new(|| ${emitIcedImageLoadExpr(fileName, externalize)});`,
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
    const asset = resolveRegisteredImage(fileName);
    const externalize = Boolean(
      asset && shouldExternalizeAsset(asset.bytes.byteLength, ctx.inlineAssetMaxBytes),
    );
    return emitIcedImageLoadExpr(fileName, externalize);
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
  if (!ctx.svgPool) {
    return `iced::widget::svg::Handle::from_memory(${JSON.stringify(xml)}.as_bytes())`;
  }
  return `${internSvgPoolIcon(xml, ctx.svgPool)}.clone()`;
}

export function hasColorTransition(node: IrNode): boolean {
  const t = node.props.transition;
  return t?.kind === "string" && (t.value === "colors" || t.value === "all");
}

export function isPulseAnimated(node: IrNode): boolean {
  return node.props.animate?.kind === "string" && node.props.animate.value === "pulse";
}
