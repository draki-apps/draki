import type { IrNode, IrValue, PrimitiveTag } from "@draki/core";
import {
  diffDarkProps,
  emitBackgroundExpr,
  emitBorder,
  emitColor,
  emitRadius,
  formatFloat,
  readColor,
  readGradient,
  readNumber,
  readRadius,
} from "./primitives.ts";

function buildAdaptiveStyleClosure(
  node: IrNode,
  defaultCall: string,
  hasStatusParam: boolean,
  emitMutLines: (props: Record<string, IrValue>, tag: PrimitiveTag) => string[],
): string {
  const lightLines = emitMutLines(node.props, node.tag);
  const darkDiff = diffDarkProps(node.props, node.dark?.props);
  const darkLines = darkDiff ? emitMutLines(darkDiff, node.tag) : [];
  if (lightLines.length === 0 && darkLines.length === 0) return "";

  const params = hasStatusParam ? "theme: &iced::Theme, status" : "theme: &iced::Theme";
  const bodyParts = [`let mut style = ${defaultCall};`, ...lightLines];
  if (darkLines.length > 0) {
    bodyParts.push(`if theme.extended_palette().is_dark { ${darkLines.join(" ")} }`);
  }
  bodyParts.push("style");
  return `.style(|${params}| { ${bodyParts.join(" ")} })`;
}

export function emitInputStyle(node: IrNode): string {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::text_input::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) lines.push(`style.value = ${emitColor(color)};`);
      const borderColor = readColor(props, "border_color", tag);
      const borderWidth = readNumber(props, "border_width", tag);
      const radius = readRadius(props, "radius", tag);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        lines.push(`style.border = ${emitBorder(borderColor, borderWidth, radius, "style.border")};`);
      }
      return lines;
    },
  );
}

export function emitCheckboxStyle(node: IrNode): string {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::checkbox::primary(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) lines.push(`style.text_color = Some(${emitColor(color)});`);
      const borderColor = readColor(props, "border_color", tag);
      const borderWidth = readNumber(props, "border_width", tag);
      const radius = readRadius(props, "radius", tag);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        lines.push(`style.border = ${emitBorder(borderColor, borderWidth, radius, "style.border")};`);
      }
      return lines;
    },
  );
}

export function emitSwitchStyle(node: IrNode): string {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::toggler::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) lines.push(`style.text_color = Some(${emitColor(color)});`);
      const borderColor = readColor(props, "border_color", tag);
      if (borderColor) lines.push(`style.background_border_color = ${emitColor(borderColor)};`);
      const borderWidth = readNumber(props, "border_width", tag);
      if (borderWidth !== undefined) lines.push(`style.background_border_width = ${formatFloat(borderWidth)};`);
      const radius = readRadius(props, "radius", tag);
      if (radius !== undefined) lines.push(`style.border_radius = Some(${emitRadius(radius)});`);
      return lines;
    },
  );
}

export function emitSliderStyle(node: IrNode): string {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::slider::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.rail.backgrounds.1 = ${emitColor(bg)}.into();`);
      const color = readColor(props, "color", tag);
      if (color) lines.push(`style.rail.backgrounds.0 = ${emitColor(color)}.into();`);
      const borderColor = readColor(props, "border_color", tag);
      if (borderColor) lines.push(`style.handle.border_color = ${emitColor(borderColor)};`);
      const borderWidth = readNumber(props, "border_width", tag);
      if (borderWidth !== undefined) lines.push(`style.handle.border_width = ${formatFloat(borderWidth)};`);
      return lines;
    },
  );
}

export function emitProgressStyle(node: IrNode): string {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::progress_bar::primary(theme)",
    false,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.background = ${emitColor(bg)}.into();`);
      const barExpr = emitBackgroundExpr(
        readColor(props, "color", tag),
        readGradient(props, "gradient", tag),
      );
      if (barExpr) lines.push(`style.bar = ${barExpr};`);
      const borderColor = readColor(props, "border_color", tag);
      const borderWidth = readNumber(props, "border_width", tag);
      const radius = readRadius(props, "radius", tag);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        lines.push(`style.border = ${emitBorder(borderColor, borderWidth, radius, "style.border")};`);
      }
      return lines;
    },
  );
}

export function emitScrollAreaStyle(node: IrNode): string {
  return buildAdaptiveStyleClosure(
    node,
    "iced::widget::scrollable::default(theme, status)",
    true,
    (props, tag) => {
      const lines: string[] = [];
      const bg = readColor(props, "bg", tag);
      if (bg) lines.push(`style.container.background = Some(${emitColor(bg)}.into());`);
      const borderColor = readColor(props, "border_color", tag);
      const borderWidth = readNumber(props, "border_width", tag);
      const radius = readRadius(props, "radius", tag);
      if (borderColor || borderWidth !== undefined || radius !== undefined) {
        lines.push(
          `style.container.border = ${emitBorder(borderColor, borderWidth, radius, "style.container.border")};`,
        );
      }
      return lines;
    },
  );
}
