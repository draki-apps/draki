import type { AllowedStyleIrProps } from "@draki/core";

/** Style props forwarded onto DnD primitives via `BaseStyleSugarProps`. */
export const DND_BOX_STYLE_PROPS = [
  "padding",
  "width",
  "height",
  "min_width",
  "min_height",
  "max_width",
  "max_height",
  "flex",
  "flex_shrink",
  "bg",
  "color",
  "border_color",
  "border_width",
  "radius",
] as const;

export type DndBoxStyleIrProp = AllowedStyleIrProps<typeof DND_BOX_STYLE_PROPS>;

export function withDndBoxProps(props: readonly string[]): Set<string> {
  return new Set<string>([...props, ...DND_BOX_STYLE_PROPS]);
}
