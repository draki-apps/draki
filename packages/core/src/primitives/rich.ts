import type { ImageRef } from "../images.ts";
import { jsx } from "../jsx-runtime.ts";
import type { BoolInput, ListInput, StrInput } from "../ops.ts";
import { Show, definePrimitive, type BaseStyleSugarProps } from "../primitives.ts";
import { getActiveStylePlugin, type AllowedStyleIrProps } from "../style/plugin.ts";
import type {
  Alignment,
  DrakiChild,
  LengthInput,
  RawComponentNode,
  RawFragment,
  RawHNode,
} from "../types.ts";
import { Container, Opaque, type ContainerProps, type EventHandler } from "./layout.ts";

export type TooltipPosition = "top" | "bottom" | "left" | "right" | "follow";

const TOOLTIP_ALLOWED_PROPS = ["content", "position", "gap", "padding", "delay", "snap"] as const;

export interface TooltipProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof TOOLTIP_ALLOWED_PROPS>> {
  /** Tooltip label text (automatically styled as a rounded card) or custom widget node. */
  content: StrInput | RawHNode | RawFragment | RawComponentNode;
  position?: TooltipPosition;
  gap?: number;
  /** Hover delay in milliseconds before showing the tooltip. */
  delay?: number;
  snap?: boolean;
}

export const Tooltip = definePrimitive<TooltipProps>({
  tag: "Tooltip",
  allowedProps: new Set(TOOLTIP_ALLOWED_PROPS),
});

export type ContentFit = "contain" | "cover" | "fill" | "none" | "scale-down";

const IMAGE_ALLOWED_PROPS = [
  "src",
  "file_path",
  "handle",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "content_fit",
  "opacity",
  "scale",
] as const;

export interface ImageProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof IMAGE_ALLOWED_PROPS>> {
  /** Compile-time local image path or `localImage(...)` reference embedded via `include_bytes!`. */
  src?: string | ImageRef;
  /** Runtime filesystem path loaded by the target (`gpui::img(PathBuf)`, Iced path handle, or a web URL/path string). */
  filePath?: StrInput;
  /** Runtime target image handle bound from Rust state or a loop item. */
  handle?: unknown;
  contentFit?: ContentFit;
  scale?: number;
}

export const Image = definePrimitive<ImageProps>({
  tag: "Image",
  allowedProps: new Set(IMAGE_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const MARKDOWN_ALLOWED_PROPS = [
  "content",
  "source",
  "items",
  "on_link_click",
  "size",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
] as const;

export interface MarkdownProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof MARKDOWN_ALLOWED_PROPS>> {
  /** Static Markdown text (compiler automatically manages parsed items). */
  content?: string;
  /** Static or dynamic Markdown source string parsed on demand across Iced, GPUI, and Web. */
  source?: StrInput;
  /** Or bind manually to a parsed markdown items field on Rust state. */
  items?: unknown;
  /** Optional handler receiving clicked link URI (`String`). */
  onLinkClick?: EventHandler;
}

export const Markdown = definePrimitive<MarkdownProps>({
  tag: "Markdown",
  allowedProps: new Set(MARKDOWN_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const SPAN_ALLOWED_PROPS = [
  "size",
  "weight",
  "font_family",
  "font_style",
  "color",
  "bg",
  "padding",
  "radius",
  "border_color",
  "border_width",
  "underline",
  "strikethrough",
  "href",
  "on_press",
] as const;

export interface SpanProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof SPAN_ALLOWED_PROPS>> {
  /** Internal route path (e.g. `"/docs"`) or external URL (e.g. `"https://..."`). */
  href?: string;
  onClick?: EventHandler;
  onPress?: EventHandler;
}

/** Styled inline text run nested inside `<RichText>`. */
export const Span = definePrimitive<SpanProps>({
  tag: "Span",
  allowedProps: new Set(SPAN_ALLOWED_PROPS),
  allowStateChild: true,
  allowWidgetChild: true,
});

const RICH_TEXT_ALLOWED_PROPS = [
  "size",
  "line_height",
  "wrapping",
  "truncate",
  "clip",
  "weight",
  "font_family",
  "font_style",
  "color",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "align_x",
  "align_y",
  "on_link_click",
] as const;

export interface RichTextProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof RICH_TEXT_ALLOWED_PROPS>> {
  /** Optional handler receiving clicked `<Span href="...">` strings (`String`). */
  onLinkClick?: EventHandler;
}

/**
 * Cross-engine rich inline text primitive (`iced::widget::rich_text` / GPUI `StyledText` & `InteractiveText`).
 * Supports arbitrary mixing of plain text, dynamic bindings, and nested `<Span>` runs with automatic wrapping.
 */
export const RichText = definePrimitive<RichTextProps>({
  tag: "RichText",
  allowedProps: new Set(RICH_TEXT_ALLOWED_PROPS),
  allowStateChild: true,
  allowWidgetChild: true,
});

export type CursorInteraction =
  | "idle"
  | "pointer"
  | "grab"
  | "grabbing"
  | "text"
  | "crosshair"
  | "not-allowed"
  | "zoom-in"
  | "zoom-out";

const MOUSE_AREA_ALLOWED_PROPS = [
  "on_press",
  "on_release",
  "on_double_click",
  "on_right_press",
  "on_middle_press",
  "on_enter",
  "on_exit",
  "cursor",
] as const;

export interface MouseAreaProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof MOUSE_AREA_ALLOWED_PROPS>> {
  onClick?: EventHandler;
  onPress?: EventHandler;
  onRelease?: EventHandler;
  onDoubleClick?: EventHandler;
  onRightClick?: EventHandler;
  onRightPress?: EventHandler;
  onMiddleClick?: EventHandler;
  onMiddlePress?: EventHandler;
  onEnter?: EventHandler;
  onExit?: EventHandler;
}

export const MouseArea = definePrimitive<MouseAreaProps>({
  tag: "MouseArea",
  allowedProps: new Set(MOUSE_AREA_ALLOWED_PROPS),
});

const QR_CODE_ALLOWED_PROPS = ["value", "data", "cell_size", "total_size"] as const;

export interface QrCodeProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof QR_CODE_ALLOWED_PROPS>> {
  /** Static QR payload string (compiler automatically manages QR data). */
  value?: StrInput;
  /** Or bind manually to a target QR data field on Rust state. */
  data?: unknown;
  cellSize?: number;
  totalSize?: number;
}

export const QrCode = definePrimitive<QrCodeProps>({
  tag: "QrCode",
  allowedProps: new Set(QR_CODE_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const TEXT_EDITOR_ALLOWED_PROPS = [
  "initial_value",
  "content",
  "on_action",
  "highlight",
  "highlight_theme",
  "sync_preview",
  "dirty_flag",
  "placeholder",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "padding",
  "size",
  "font_family",
  "font_style",
  "weight",
] as const;

export interface TextEditorProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof TEXT_EDITOR_ALLOWED_PROPS>> {
  /** Initial text (compiler automatically manages editor state and actions). */
  initialValue?: string;
  /** Or bind to a `useTextEditor()` / Rust state editor field. */
  content?: unknown;
  /** Optional handler receiving target text editor actions. */
  onAction?: EventHandler;
  /** Optional syntax highlighting extension (e.g. `"md"`, `"rs"`, `"ts"`, `"json"`). */
  highlight?: string;
  /** Optional syntax highlighting theme, static or bound to state. */
  highlightTheme?: StrInput;
  /** Optional `useMarkdown()` state binding kept automatically in sync on every edit. */
  syncPreview?: unknown;
  /** Optional boolean `useUiState(false)` binding set to `true` on every edit. */
  dirtyFlag?: BoolInput;
  placeholder?: StrInput;
}

export const TextEditor = definePrimitive<TextEditorProps>({
  tag: "TextEditor",
  allowedProps: new Set(TEXT_EDITOR_ALLOWED_PROPS),
  allowWidgetChild: false,
});

const COMBO_BOX_ALLOWED_PROPS = [
  "options",
  "state",
  "value",
  "placeholder",
  "disabled",
  "on_select",
  "on_change",
  "on_query_change",
  "width",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "padding",
] as const;

export interface ComboBoxProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof COMBO_BOX_ALLOWED_PROPS>> {
  /** Static options list (compiler automatically manages combo box state). */
  options?: ListInput<string>;
  /** Or bind manually to a target combo box state field on Rust state. */
  state?: unknown;
  /** Currently selected string value. */
  value?: StrInput;
  placeholder?: StrInput;
  disabled?: BoolInput;
  /** Handler receiving the selected `String`. */
  onSelect?: EventHandler;
  onChange?: EventHandler;
  /** Optional handler receiving typed filter text `String`. */
  onQueryChange?: EventHandler;
}

export const ComboBox = definePrimitive<ComboBoxProps>({
  tag: "ComboBox",
  allowedProps: new Set(COMBO_BOX_ALLOWED_PROPS),
  allowWidgetChild: false,
});

export interface TableColumnDef<TRow = any> {
  header: string | RawHNode | RawFragment | RawComponentNode;
  render: (row: TRow) => RawHNode | RawFragment | RawComponentNode;
  width?: LengthInput;
  alignX?: Alignment;
  alignY?: Alignment;
}

const TABLE_ALLOWED_PROPS = [
  "width",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "padding",
  "padding_x",
  "padding_y",
  "separator",
  "separator_x",
  "separator_y",
] as const;

export interface TableProps<TRow = any>
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof TABLE_ALLOWED_PROPS>> {
  rows: ListInput<TRow>;
  columns: readonly TableColumnDef<TRow>[];
  paddingX?: number;
  paddingY?: number;
  separator?: number;
  separatorX?: number;
  separatorY?: number;
}

/** Native data table primitive. */
export const Table = definePrimitive<TableProps<any>>({
  tag: "Table",
  allowedProps: new Set(TABLE_ALLOWED_PROPS),
  allowWidgetChild: false,
}) as <TRow = any>(props: TableProps<TRow>) => RawHNode;

export interface PaneDef {
  title?: string;
  content: RawHNode | RawFragment | RawComponentNode;
}

const PANE_GRID_ALLOWED_PROPS = [
  "axis",
  "ratio",
  "spacing",
  "width",
  "height",
  "min_width",
  "min_height",
  "flex",
  "flex_shrink",
  "state",
  "on_resize",
  "on_drag",
] as const;

export interface PaneGridProps
  extends BaseStyleSugarProps<AllowedStyleIrProps<typeof PANE_GRID_ALLOWED_PROPS>> {
  panes: readonly PaneDef[];
  axis?: "horizontal" | "vertical";
  ratio?: number;
  spacing?: number;
  /** Optional manual pane state binding (omit for zero-page.rs auto-managed panes). */
  state?: unknown;
  onResize?: EventHandler;
  onDrag?: EventHandler;
}

/** Resizable split-pane layout primitive. */
export const PaneGrid = definePrimitive<PaneGridProps>({
  tag: "PaneGrid",
  allowedProps: new Set(PANE_GRID_ALLOWED_PROPS),
  semanticProps: new Set(["spacing"]),
  allowWidgetChild: false,
});

export interface ModalProps {
  open: BoolInput;
  onClose?: EventHandler;
  backdropClass?: string;
  cardClass?: string;
  backdropStyle?: ContainerProps["style"];
  cardStyle?: ContainerProps["style"];
  children?: DrakiChild;
}

const DEFAULT_MODAL_BACKDROP_CLASS =
  "w-full h-full bg-black/60 justify-center content-center p-6";
const DEFAULT_MODAL_CARD_CLASS =
  "w-full max-w-md p-6 rounded-xl bg-white dark:bg-neutral-900 border border-neutral-200 dark:border-neutral-800 shadow-2xl";

const DEFAULT_MODAL_BACKDROP_STYLE: NonNullable<ContainerProps["style"]> = {
  width: "100%",
  height: "100%",
  backgroundColor: "rgba(0, 0, 0, 0.6)",
  justifyContent: "center",
  alignContent: "center",
  padding: 24,
};

const DEFAULT_MODAL_CARD_STYLE: NonNullable<ContainerProps["style"]> = {
  width: "100%",
  maxWidth: 448,
  padding: 24,
  borderRadius: 12,
  backgroundColor: "#ffffff",
  border: "1px solid #e5e5e5",
  boxShadow: "0 25px 50px -12px rgba(0, 0, 0, 0.25)",
};

/**
 * Ergonomic zero-cost modal overlay composed directly from native `<Show>`,
 * `<Opaque>`, `<MouseArea>`, and `<Container>` (place inside a `<Stack>`).
 */
export function Modal({
  open,
  onClose,
  backdropClass,
  cardClass,
  backdropStyle,
  cardStyle,
  children,
}: ModalProps): RawHNode {
  const hasStylePlugin = getActiveStylePlugin() !== null;
  const resolvedBackdropClass =
    backdropClass ?? (!backdropStyle && hasStylePlugin ? DEFAULT_MODAL_BACKDROP_CLASS : undefined);
  const resolvedBackdropStyle =
    backdropStyle ?? (resolvedBackdropClass === undefined ? DEFAULT_MODAL_BACKDROP_STYLE : undefined);
  const resolvedCardClass =
    cardClass ?? (!cardStyle && hasStylePlugin ? DEFAULT_MODAL_CARD_CLASS : undefined);
  const resolvedCardStyle =
    cardStyle ?? (resolvedCardClass === undefined ? DEFAULT_MODAL_CARD_STYLE : undefined);

  const card = jsx(Opaque, {
    children: jsx(Container, {
      ...(resolvedCardClass ? { class: resolvedCardClass } : {}),
      ...(resolvedCardStyle ? { style: resolvedCardStyle } : {}),
      children,
    }),
  });
  const backdrop = jsx(Container, {
    ...(resolvedBackdropClass ? { class: resolvedBackdropClass } : {}),
    ...(resolvedBackdropStyle ? { style: resolvedBackdropStyle } : {}),
    children: card,
  });
  const interactiveBackdrop = onClose
    ? jsx(MouseArea, { onClick: onClose, children: backdrop })
    : backdrop;
  return jsx(Show, {
    when: open,
    children: jsx(Opaque, { children: interactiveBackdrop }),
  }) as RawHNode;
}
