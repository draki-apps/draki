import {
  emitLottieAssetConst,
  resolveRegisteredLottie,
  StaticEvalError,
  type BakedLottieAsset,
  type IrNode,
} from "@draki/core";
import type { EmitViewContext } from "./emit/context.ts";
import { emitBoolExpr } from "./emit/messages.ts";
import { emitLength, formatFloat, readBool, readLength, readNumber } from "./emit/primitives.ts";

function emitRgbaTuple(rgba: [number, number, number, number]): string {
  return `iced::Color::from_rgba8(${rgba[0]}, ${rgba[1]}, ${rgba[2]}, ${formatFloat(rgba[3])})`;
}

function emitAssetConst(constName: string, asset: BakedLottieAsset): string {
  return emitLottieAssetConst(
    constName,
    asset,
    "draki_iced_core::lottie::DrakiLottieSpec",
    "draki_iced_core::lottie::DrakiLottieShape",
    emitRgbaTuple,
  );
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
  const playingExpr = node.props.playing ? emitBoolExpr(node.props.playing, ctx, "playing") : "true";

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
