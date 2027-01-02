import {
  StaticEvalError,
  type IrNode,
  type ResolvedMotionPose,
} from "@draki/core";
import {
  hasColorTransition,
  internImage,
  internSvg,
  type EmitViewContext,
  type NodeEmitter,
} from "./context.ts";
import {
  emitDataStyleConds,
  emitSvgDataStyleMutations,
} from "./data_style.ts";
import {
  emitDynamicFixedLength,
  emitDynamicHexColor,
  emitDynamicOpacity,
  emitDynamicRotationRadiansExpr,
  emitDynamicScaleFactorExpr,
  wrapWithPreludeLets,
} from "./dynamic_style.ts";
import { emitAsStrExpr, emitBoolExpr } from "./messages.ts";
import {
  colorsEqual,
  emitColor,
  emitLength,
  formatFloat,
  readColor,
  readLength,
  loopItemExpr,
  readNumber,
  readString,
  statePathExpr,
} from "./primitives.ts";
import { emitSingleOrColumnChildren } from "./widgets_basic.ts";

export function emitSvg(node: IrNode, ctx: EmitViewContext): string {
  const xml = readString(node.props, "content", "Svg");
  if (!xml) throw new StaticEvalError(`<Svg> requires a static "content" SVG string.`);
  const handleExpr = internSvg(xml, ctx);
  let expr = `iced::widget::svg(${handleExpr})`;
  const dyn = node.dynamic_styles;

  const width = readLength(node.props, "width", "Svg", ctx.parentAxis);
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;

  const height = readLength(node.props, "height", "Svg", ctx.parentAxis);
  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;

  const color = readColor(node.props, "color", "Svg");
  const rawDarkColor = node.dark?.props ? readColor(node.dark.props, "color", "Svg") : undefined;
  const darkColor =
    rawDarkColor && (!color || !colorsEqual(rawDarkColor, color)) ? rawDarkColor : undefined;
  const colorTransition = hasColorTransition(node) && Boolean(color && darkColor);
  const dataRules = node.data_styles ?? [];
  const dataConds = dataRules.length > 0 ? emitDataStyleConds(dataRules, ctx) : null;
  const dataMut = dataConds
    ? emitSvgDataStyleMutations(dataRules, dataConds.vars, "style")
    : null;
  const hasDataColor = Boolean(dataMut && dataMut.stmts.length > 0);
  const dynDark = node.dynamic_dark_styles;
  const dynHover = node.dynamic_states?.hovered;
  const hasDynColor = Boolean(dyn?.color);
  const hasDynDarkColor = Boolean(dynDark?.color);
  const hasDynHoverColor = Boolean(dynHover?.color);
  const hasAnyDynColor = hasDynColor || hasDynDarkColor || hasDynHoverColor;

  const usedDataIndices = new Set<number>(dataMut?.usedIndices ?? []);
  const opacityStmts: string[] = [];
  if (dataConds) {
    for (let i = 0; i < dataRules.length; i++) {
      const rule = dataRules[i]!;
      const op = rule.props ? readNumber(rule.props, "opacity", "Svg") : undefined;
      if (op !== undefined) {
        opacityStmts.push(`if ${dataConds.vars[i]} { __draki_op = ${formatFloat(op)}; }`);
        usedDataIndices.add(i);
      }
    }
  }

  const dynLets: string[] = [];
  if (dyn?.color) {
    dynLets.push(`let __draki_dyn_color: Option<iced::Color> = ${emitDynamicHexColor(dyn.color, ctx)};`);
  }
  if (dynDark?.color) {
    dynLets.push(
      `let __draki_dyn_dark_color: Option<iced::Color> = ${emitDynamicHexColor(dynDark.color, ctx)};`,
    );
  }
  if (dynHover?.color) {
    dynLets.push(
      `let __draki_dyn_hover_color: Option<iced::Color> = ${emitDynamicHexColor(dynHover.color, ctx)};`,
    );
  }

  if (hasDataColor || hasAnyDynColor) {
    const needsIsDark =
      Boolean(dataMut?.needsIsDark) ||
      (Boolean(darkColor) && !colorTransition) ||
      hasDynDarkColor;
    const baseNeedsTheme = !color && !colorTransition;
    const needsTheme = needsIsDark || baseNeedsTheme;
    const themeParam = needsTheme ? "theme: &iced::Theme" : "_theme: &iced::Theme";
    const statusParam = hasDynHoverColor ? "status" : "_status";
    const lines: string[] = [];
    if (needsIsDark) lines.push("let is_dark = theme.extended_palette().is_dark;");
    if (colorTransition && color && darkColor) {
      lines.push(
        `let mut style = iced::widget::svg::Style { color: Some(draki_lerp_color(${emitColor(color)}, ${emitColor(darkColor)}, anim.dark_t)) };`,
      );
    } else if (darkColor) {
      const lightExpr = color ? emitColor(color) : "theme.palette().text";
      lines.push(
        `let mut style = iced::widget::svg::Style { color: Some(if is_dark { ${emitColor(darkColor)} } else { ${lightExpr} }) };`,
      );
    } else if (color) {
      lines.push(`let mut style = iced::widget::svg::Style { color: Some(${emitColor(color)}) };`);
    } else {
      lines.push("let mut style = iced::widget::svg::Style { color: Some(theme.palette().text) };");
    }
    if (dataMut) lines.push(...dataMut.stmts);
    if (hasDynColor) {
      lines.push("if let Some(__c) = __draki_dyn_color { style.color = Some(__c); }");
    }
    if (hasDynDarkColor) {
      lines.push(
        "if is_dark && let Some(__c) = __draki_dyn_dark_color { style.color = Some(__c); }",
      );
    }
    if (hasDynHoverColor) {
      lines.push(
        "if matches!(status, iced::widget::svg::Status::Hovered) && let Some(__c) = __draki_dyn_hover_color { style.color = Some(__c); }",
      );
    }
    lines.push("style");
    expr += `.style(move |${themeParam}, ${statusParam}| { ${lines.join("\n")} })`;
  } else if (colorTransition && color && darkColor) {
    expr += `.style(move |_theme: &iced::Theme, _status| iced::widget::svg::Style { color: Some(draki_lerp_color(${emitColor(color)}, ${emitColor(darkColor)}, anim.dark_t)) })`;
  } else if (darkColor) {
    const lightExpr = color ? emitColor(color) : "theme.palette().text";
    const body = `iced::widget::svg::Style { color: Some(if theme.extended_palette().is_dark { ${emitColor(darkColor)} } else { ${lightExpr} }) }`;
    const inlineClosure = `|theme: &iced::Theme, _status| ${body}`;
    const arg = ctx.stylePool ? ctx.stylePool.internSvgStyle(inlineClosure, body, true) : inlineClosure;
    expr += `.style(${arg})`;
  } else if (color) {
    const body = `iced::widget::svg::Style { color: Some(${emitColor(color)}) }`;
    const inlineClosure = `|_theme: &iced::Theme, _status| ${body}`;
    const arg = ctx.stylePool ? ctx.stylePool.internSvgStyle(inlineClosure, body, false) : inlineClosure;
    expr += `.style(${arg})`;
  } else {
    const body = "iced::widget::svg::Style { color: Some(theme.palette().text) }";
    const inlineClosure = `|theme: &iced::Theme, _status| ${body}`;
    const arg = ctx.stylePool ? ctx.stylePool.internSvgStyle(inlineClosure, body, true) : inlineClosure;
    expr += `.style(${arg})`;
  }

  const animate = readString(node.props, "animate", "Svg");
  const dynRotRad = emitDynamicRotationRadiansExpr(node, ctx);
  if (animate === "spin" && dynRotRad) {
    expr += `.rotation(iced::Rotation::Floating(iced::Radians(anim.spin_radians() + (${dynRotRad}))))`;
  } else if (animate === "spin") {
    expr += `.rotation(iced::Rotation::Floating(iced::Radians(anim.spin_radians())))`;
  } else if (dynRotRad) {
    expr += `.rotation(iced::Rotation::Floating(iced::Radians(${dynRotRad})))`;
  }

  const activeDataLets =
    dataConds && usedDataIndices.size > 0
      ? dataConds.lets.filter((_, idx) => usedDataIndices.has(idx))
      : [];
  const baseOpacity = readNumber(node.props, "opacity", "Svg");
  if (dyn?.opacity || dynDark?.opacity) {
    const baseOpExpr = dyn?.opacity
      ? emitDynamicOpacity(dyn.opacity, ctx)
      : formatFloat(baseOpacity ?? 1);
    const dynOp = dynDark?.opacity
      ? `if theme_mode.is_dark() { ${emitDynamicOpacity(dynDark.opacity, ctx)} } else { ${baseOpExpr} }`
      : baseOpExpr;
    const opExpr = animate === "pulse" ? `(${dynOp}) * anim.pulse()` : dynOp;
    expr += `.opacity(${opExpr})`;
    return wrapWithPreludeLets(expr, [...activeDataLets, ...dynLets]);
  }
  if (opacityStmts.length > 0) {
    const opExpr = animate === "pulse" ? "__draki_op * anim.pulse()" : "__draki_op";
    expr += `.opacity(${opExpr})`;
    const prelude = [
      ...activeDataLets,
      ...dynLets,
      `let mut __draki_op: f32 = ${formatFloat(baseOpacity ?? 1)};`,
      opacityStmts.join("\n"),
    ];
    return wrapWithPreludeLets(expr, prelude);
  }
  if (animate === "pulse") {
    const factor =
      baseOpacity !== undefined && baseOpacity !== 1
        ? `${formatFloat(baseOpacity)} * anim.pulse()`
        : "anim.pulse()";
    expr += `.opacity(${factor})`;
  } else if (baseOpacity !== undefined && baseOpacity !== 1) {
    expr += `.opacity(${formatFloat(baseOpacity)})`;
  }

  return wrapWithPreludeLets(expr, [...activeDataLets, ...dynLets]);
}

function internMotionCurve(samples: number[], ctx: EmitViewContext): string {
  const key = samples.map((n) => formatFloat(n)).join(", ");
  if (!ctx.motionCurves) return `&[${key}]`;
  const existing = ctx.motionCurves.get(key);
  if (existing) return `&${existing}`;
  const name = `MOTION_CURVE_${ctx.motionCurves.size}`;
  ctx.motionCurves.set(key, name);
  return `&${name}`;
}

function emitOptFloat(v: number | undefined): string {
  return v !== undefined ? `Some(${formatFloat(v)})` : "None";
}

function emitMotionPose(pose: ResolvedMotionPose): string {
  const sx = pose.scale_x ?? pose.scale;
  const sy = pose.scale_y ?? pose.scale;
  const rot = pose.rotate ?? 0;
  const op = pose.opacity ?? 1;
  return `draki_iced_core::motion::DrakiMotionPose { x: ${formatFloat(pose.x)}, y: ${formatFloat(pose.y)}, scale_x: ${formatFloat(sx)}, scale_y: ${formatFloat(sy)}, rotate: ${formatFloat(rot)}, opacity: ${formatFloat(op)}, width: ${emitOptFloat(pose.width)}, height: ${emitOptFloat(pose.height)} }`;
}

function internMotionTrack(poses: ResolvedMotionPose[], ctx: EmitViewContext): string {
  const key = poses.map((p) => emitMotionPose(p)).join(", ");
  if (!ctx.motionTracks) return `&[${key}]`;
  const existing = ctx.motionTracks.get(key);
  if (existing) return `&${existing}`;
  const name = `MOTION_TRACK_${ctx.motionTracks.size}`;
  ctx.motionTracks.set(key, name);
  return `&${name}`;
}

export function emitMotion(
  node: IrNode,
  ctx: EmitViewContext,
  emitNode: NodeEmitter,
  unmountKeyExpr?: string,
): string {
  const spec = node.props.motion;
  if (!spec || spec.kind !== "motion") {
    throw new StaticEvalError(`<Motion> missing compiled motion specification.`);
  }
  const child = emitSingleOrColumnChildren(node.children, "Motion", ctx, emitNode);
  if (spec.orchestrator_only) return child;

  const keyframesExpr = spec.keyframes ? `Some(${internMotionTrack(spec.keyframes, ctx)})` : "None";
  const exitExpr = spec.exit ? `Some(${emitMotionPose(spec.exit)})` : "None";
  const whileHoverExpr = spec.while_hover ? `Some(${emitMotionPose(spec.while_hover)})` : "None";
  const whileTapExpr = spec.while_tap ? `Some(${emitMotionPose(spec.while_tap)})` : "None";
  const activeWhenExpr = node.props.when ? emitBoolExpr(node.props.when, ctx, "when") : "true";
  const driverExpr =
    spec.spring && !spec.keyframes
      ? `draki_iced_core::motion::TransitionDriver::Spring(draki_iced_core::motion::SpringParams::new(${formatFloat(spec.spring.stiffness)}, ${formatFloat(spec.spring.damping)}, ${formatFloat(spec.spring.mass)}))`
      : `draki_iced_core::motion::TransitionDriver::Tween { duration: ${formatFloat(spec.duration)}, curve: ${internMotionCurve(spec.curve, ctx)} }`;
  const layoutIdExpr = spec.layout_id ? `Some(${JSON.stringify(spec.layout_id)})` : "None";

  const configExpr = `draki_iced_core::motion::DrakiMotionConfig { initial: ${emitMotionPose(spec.initial)}, animate: ${emitMotionPose(spec.animate)}, exit: ${exitExpr}, while_hover: ${whileHoverExpr}, while_tap: ${whileTapExpr}, driver: ${driverExpr}, delay: ${formatFloat(spec.delay)}, repeat: ${spec.repeat}, reverse: ${spec.repeat_type === "reverse"}, clip: ${Boolean(spec.clip)}, unmount_on_exit: ${Boolean(spec.unmount_on_exit)}, skip_initial_enter: ${Boolean(spec.skip_initial_enter)}, keyframes: ${keyframesExpr}, layout: ${Boolean(spec.layout)}, layout_id: ${layoutIdExpr} }`;
  let expr = `draki_iced_core::motion::DrakiMotion::new(${child}, ${configExpr}, ${activeWhenExpr})`;
  if (unmountKeyExpr) {
    expr += `.with_unmount_key(${unmountKeyExpr})`;
  }
  return expr;
}

export function emitImage(node: IrNode, ctx: EmitViewContext): string {
  const filePath = node.props.file_path;
  const srcProp = node.props.src;
  const handleProp = node.props.handle;
  let handleExpr: string;
  if (filePath) {
    handleExpr = `std::path::PathBuf::from((${emitAsStrExpr(filePath, ctx, '""', true)}).to_string())`;
  } else if (srcProp?.kind === "image_asset") {
    handleExpr = internImage(srcProp.file_name, ctx);
  } else if (handleProp?.kind === "state") {
    handleExpr = `${statePathExpr(handleProp.path, ctx, handleProp.source)}.clone()`;
  } else if (handleProp?.kind === "loop_item") {
    handleExpr = `${loopItemExpr(handleProp.var_name, handleProp.path)}.clone()`;
  } else {
    throw new StaticEvalError(
      `<Image> requires either a static "src" image path/localImage(), filePath, or a "handle" state/loop binding.`,
    );
  }

  let expr = `iced::widget::image(${handleExpr})`;
  const dyn = node.dynamic_styles;
  const width = readLength(node.props, "width", "Image", ctx.parentAxis);
  if (dyn?.width) expr += `.width(${emitDynamicFixedLength(dyn.width, ctx)})`;
  else if (width) expr += `.width(${emitLength(width)})`;
  const height = readLength(node.props, "height", "Image", ctx.parentAxis);
  if (dyn?.height) expr += `.height(${emitDynamicFixedLength(dyn.height, ctx)})`;
  else if (height) expr += `.height(${emitLength(height)})`;

  const fit = readString(node.props, "content_fit", "Image");
  if (fit) {
    const fitMap: Record<string, string> = {
      contain: "Contain",
      cover: "Cover",
      fill: "Fill",
      none: "None",
      "scale-down": "ScaleDown",
    };
    expr += `.content_fit(iced::ContentFit::${fitMap[fit] ?? "Contain"})`;
  }

  const opacity = readNumber(node.props, "opacity", "Image");
  const dynDark = node.dynamic_dark_styles;
  if (dyn?.opacity || dynDark?.opacity) {
    const baseOp = dyn?.opacity ? emitDynamicOpacity(dyn.opacity, ctx) : formatFloat(opacity ?? 1);
    const opExpr = dynDark?.opacity
      ? `if theme_mode.is_dark() { ${emitDynamicOpacity(dynDark.opacity, ctx)} } else { ${baseOp} }`
      : baseOp;
    expr += `.opacity(${opExpr})`;
  } else if (opacity !== undefined && opacity !== 1) {
    expr += `.opacity(${formatFloat(opacity)})`;
  }
  const dynScale = emitDynamicScaleFactorExpr(dyn, dynDark, ctx);
  const scale = readNumber(node.props, "scale", "Image");
  if (dynScale) expr += `.scale(${dynScale})`;
  else if (scale !== undefined) expr += `.scale(${formatFloat(scale)})`;
  const dynRotRad = emitDynamicRotationRadiansExpr(node, ctx);
  if (dynRotRad) expr += `.rotation(iced::Rotation::Floating(iced::Radians(${dynRotRad})))`;
  return expr;
}
