import {
  StaticEvalError,
  resolveRegisteredLottie,
  type BakedLottieAsset,
  type IrLottieShape,
  type IrNode,
} from "@draki/core";
import { allocWidgetIdExpr, type EmitViewContext } from "./emit/context.ts";
import { emitBoolExpr } from "./emit/messages.ts";
import {
  formatFloat,
  readBool,
  readNumber,
  readString,
} from "./emit/primitives.ts";
import { applyWebStyles } from "./style_emit.ts";

function emitWebRgbaTuple(rgba: [number, number, number, number]): string {
  const r = Math.max(0, Math.min(255, Math.round(rgba[0])));
  const g = Math.max(0, Math.min(255, Math.round(rgba[1])));
  const b = Math.max(0, Math.min(255, Math.round(rgba[2])));
  return `draki_web_core::WebColor::rgba(${r}, ${g}, ${b}, ${formatFloat(rgba[3])})`;
}

function emitShapeLiteral(s: IrLottieShape): string {
  const fillExpr = s.fill ? `Some(${emitWebRgbaTuple(s.fill)})` : "None";
  const strokeExpr = s.stroke ? `Some(${emitWebRgbaTuple(s.stroke)})` : "None";
  const sw = formatFloat(s.stroke_width ?? 1);
  const lc = s.line_cap ?? 0;
  const lj = s.line_join ?? 0;
  return `draki_web_core::WebLottieShape { op_start: ${s.op_start}, op_len: ${s.op_len}, pt_start: ${s.pt_start}, fill: ${fillExpr}, stroke: ${strokeExpr}, stroke_width: ${sw}, line_cap: ${lc}, line_join: ${lj} }`;
}

function emitAssetConst(constName: string, asset: BakedLottieAsset): string {
  const ops = asset.ops.join(", ");
  const pts = asset.pts.map((n) => formatFloat(n)).join(", ");
  const shapes = asset.shapes.map(emitShapeLiteral).join(", ");
  const frames = asset.frames.map(([st, ln]) => `(${st}, ${ln})`).join(", ");
  const timeline = asset.timeline.join(", ");
  return [
    "#[allow(clippy::approx_constant)]",
    `const ${constName}: draki_web_core::WebLottieSpec = draki_web_core::WebLottieSpec { width: ${formatFloat(asset.width)}, height: ${formatFloat(asset.height)}, fps: ${formatFloat(asset.fps)}, ops: &[${ops}], pts: &[${pts}], shapes: &[${shapes}], frames: &[${frames}], timeline: &[${timeline}] };`,
  ].join("\n");
}

export function internLottie(assetId: string, ctx: EmitViewContext): string {
  if (!ctx.lottiePool) {
    throw new StaticEvalError(`Lottie asset "${assetId}" requires an active lottiePool.`);
  }
  const existing = ctx.lottiePool.get(assetId);
  if (existing) return `&${existing}`;
  const name = `LOTTIE_ASSET_${ctx.lottiePool.size}`;
  ctx.lottiePool.set(assetId, name);
  return `&${name}`;
}

export function emitLottiePoolConstants(lottiePool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [assetId, constName] of lottiePool.entries()) {
    const asset = resolveRegisteredLottie(assetId);
    if (!asset) {
      throw new StaticEvalError(`Baked Lottie asset "${assetId}" not found in registry.`);
    }
    lines.push(emitAssetConst(constName, asset));
  }
  return lines;
}

export function emitLottie(node: IrNode, ctx: EmitViewContext): string {
  const src = node.props.src;
  if (!src || src.kind !== "lottie_asset") {
    throw new StaticEvalError(
      `<Lottie> requires a "src" prop bound to localLottie(...), a .json path, or inline Lottie JSON.`,
    );
  }
  const specRef = internLottie(src.asset_id, ctx);
  const looping = readBool(node.props, "loop", "Lottie") ?? true;
  const speed = readNumber(node.props, "speed", "Lottie") ?? 1.0;
  const playingExpr = node.props.playing
    ? emitBoolExpr(node.props.playing, ctx, "playing")
    : "true";
  const explicitId =
    node.props.id?.kind === "string" ? readString(node.props, "id", "Lottie") : undefined;
  const keyExpr = allocWidgetIdExpr("lottie", explicitId, ctx);

  let base = `draki_web_core::lottie(draki_web_core::WebLottieProgram::new(${keyExpr}, ${specRef}).speed(${formatFloat(speed)}).looping(${looping}).playing(${playingExpr}))`;

  const asset = resolveRegisteredLottie(src.asset_id);
  const hasWidth = node.props.width !== undefined;
  const hasHeight = node.props.height !== undefined;
  if (!hasWidth || !hasHeight) {
    const defaultW = asset ? asset.width : 120;
    const defaultH = asset ? asset.height : 120;
    const dimMethods: string[] = [];
    if (!hasWidth) {
      dimMethods.push(`.width(draki_web_core::WebLength::Px(${formatFloat(defaultW)}))`);
    }
    if (!hasHeight) {
      dimMethods.push(`.height(draki_web_core::WebLength::Px(${formatFloat(defaultH)}))`);
    }
    base += `.style(draki_web_core::WebStyle::new()${dimMethods.join("")})`;
  }

  return applyWebStyles(base, node, ctx);
}
