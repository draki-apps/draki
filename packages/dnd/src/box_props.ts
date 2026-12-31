/** Style props forwarded onto DnD primitives via `BaseStyleSugarProps`. */
export const DND_BOX_STYLE_PROPS = [
  "padding",
  "width",
  "height",
  "max_width",
  "max_height",
  "bg",
  "color",
  "border_color",
  "border_width",
  "radius",
] as const;

export function withDndBoxProps(props: readonly string[]): Set<string> {
  return new Set<string>([...props, ...DND_BOX_STYLE_PROPS]);
}
