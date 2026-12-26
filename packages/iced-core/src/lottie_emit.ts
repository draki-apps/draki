import {
  StaticEvalError,
  resolveRegisteredLottie,
  type BakedLottieAsset,
  type IrLottieShape,
  type IrNode,
} from "@draki/core";
import type { EmitViewContext } from "./emit/context.ts";
import { emitBoolExpr } from "./emit/messages.ts";
import {
  emitLength,
  formatFloat,
  readBool,
  readLength,
  readNumber,
} from "./emit/primitives.ts";

function emitRgbaTuple(rgba: [number, number, number, number]): string {
  return `iced::Color::from_rgba8(${rgba[0]}, ${rgba[1]}, ${rgba[2]}, ${formatFloat(rgba[3])})`;
}

function emitShapeLiteral(s: IrLottieShape): string {
  const fillExpr = s.fill ? `Some(${emitRgbaTuple(s.fill)})` : "None";
  const strokeExpr = s.stroke ? `Some(${emitRgbaTuple(s.stroke)})` : "None";
  const sw = formatFloat(s.stroke_width ?? 1);
  const lc = s.line_cap ?? 0;
  const lj = s.line_join ?? 0;
  return `draki_iced_core::lottie::DrakiLottieShape { op_start: ${s.op_start}, op_len: ${s.op_len}, pt_start: ${s.pt_start}, fill: ${fillExpr}, stroke: ${strokeExpr}, stroke_width: ${sw}, line_cap: ${lc}, line_join: ${lj} }`;
}

function emitAssetConst(constName: string, asset: BakedLottieAsset): string {
  const ops = asset.ops.join(", ");
  const pts = asset.pts.map((n) => formatFloat(n)).join(", ");
  const shapes = asset.shapes.map(emitShapeLiteral).join(", ");
  const frames = asset.frames.map(([st, ln]) => `(${st}, ${ln})`).join(", ");
  const timeline = asset.timeline.join(", ");
  return `const ${constName}: draki_iced_core::lottie::DrakiLottieSpec = draki_iced_core::lottie::DrakiLottieSpec { width: ${formatFloat(asset.width)}, height: ${formatFloat(asset.height)}, fps: ${formatFloat(asset.fps)}, ops: &[${ops}], pts: &[${pts}], shapes: &[${shapes}], frames: &[${frames}], timeline: &[${timeline}] };`;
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

  const program = `draki_iced_core::lottie::DrakiLottieProgram { spec: ${specRef}, speed: ${formatFloat(speed)}, looping: ${looping}, playing: ${playingExpr} }`;
  let expr = `iced::widget::canvas(${program})`;

  const asset = resolveRegisteredLottie(src.asset_id);
  const defaultW = asset ? asset.width : 120;
  const defaultH = asset ? asset.height : 120;
  const width = readLength(node.props, "width", "Lottie");
  const height = readLength(node.props, "height", "Lottie");
  expr += `.width(${width ? emitLength(width) : `iced::Length::Fixed(${formatFloat(defaultW)})`})`;
  expr += `.height(${height ? emitLength(height) : `iced::Length::Fixed(${formatFloat(defaultH)})`})`;
  return expr;
}
