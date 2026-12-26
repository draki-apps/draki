import type { FontRef } from "../fonts.ts";
import type { ImageRef } from "../images.ts";
import { jsx } from "../jsx-runtime.ts";
import type { BoolInput, ListInput, StrInput } from "../ops.ts";
import { Show, definePrimitive, type BaseStyleSugarProps } from "../primitives.ts";
import type {
  Alignment,
  DrakiChild,
  FontStyle,
  FontWeight,
  LengthInput,
  PaddingInput,
  RawFragment,
  RawHNode,
} from "../types.ts";
import { Container, Opaque, type EventHandler } from "./layout.ts";

export type TooltipPosition = "top" | "bottom" | "left" | "right" | "follow";

export interface TooltipProps extends BaseStyleSugarProps {
  /** Tooltip label text (automatically styled as a rounded card) or custom widget node. */
  content: StrInput | RawHNode | RawFragment;
  position?: TooltipPosition;
  gap?: number;
  padding?: PaddingInput;
  /** Hover delay in milliseconds before showing the tooltip. */
  delay?: number;
  snap?: boolean;
}

export const Tooltip = definePrimitive<TooltipProps>({
  tag: "Tooltip",
  allowedProps: new Set(["content", "position", "gap", "padding", "delay", "snap"]),
});

export type ContentFit = "contain" | "cover" | "fill" | "none" | "scale-down";

export interface ImageProps extends BaseStyleSugarProps {
  /** Compile-time local image path or `localImage(...)` reference embedded via `include_bytes!`. */
  src?: string | ImageRef;
  /** Runtime target image handle bound from Rust state. */
  handle?: unknown;
  width?: LengthInput;
  height?: LengthInput;
  contentFit?: ContentFit;
  opacity?: number;
  scale?: number;
}

export const Image = definePrimitive<ImageProps>({
  tag: "Image",
  allowedProps: new Set([
    "src",
    "handle",
    "width",
    "height",
    "content_fit",
    "opacity",
    "scale",
  ]),
  allowWidgetChild: false,
});

export interface MarkdownProps extends BaseStyleSugarProps {
  /** Static Markdown text (compiler automatically manages parsed items). */
  content?: string;
  /** Or bind manually to a parsed markdown items field on Rust state. */
  items?: unknown;
  /** Optional handler receiving clicked link URI (`String`). */
  onLinkClick?: EventHandler;
  /** Base paragraph text size in pixels (headings scale automatically). */
  size?: number;
  textSize?: number;
}

export const Markdown = definePrimitive<MarkdownProps>({
  tag: "Markdown",
  allowedProps: new Set(["content", "items", "on_link_click", "size"]),
  allowWidgetChild: false,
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

export interface MouseAreaProps extends BaseStyleSugarProps {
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
  cursor?: CursorInteraction;
}

export const MouseArea = definePrimitive<MouseAreaProps>({
  tag: "MouseArea",
  allowedProps: new Set([
    "on_press",
    "on_release",
    "on_double_click",
    "on_right_press",
    "on_middle_press",
    "on_enter",
    "on_exit",
    "cursor",
  ]),
});

export interface QrCodeProps extends BaseStyleSugarProps {
  /** Static QR payload string (compiler automatically manages QR data). */
  value?: StrInput;
  /** Or bind manually to a target QR data field on Rust state. */
  data?: unknown;
  cellSize?: number;
  totalSize?: number;
}

export const QrCode = definePrimitive<QrCodeProps>({
  tag: "QrCode",
  allowedProps: new Set(["value", "data", "cell_size", "total_size"]),
  allowWidgetChild: false,
});

export interface TextEditorProps extends BaseStyleSugarProps {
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
  height?: LengthInput;
  padding?: PaddingInput;
  size?: number;
  font?: FontRef | string;
  fontFamily?: FontRef | string;
  fontStyle?: FontStyle;
  weight?: FontWeight;
}

export const TextEditor = definePrimitive<TextEditorProps>({
  tag: "TextEditor",
  allowedProps: new Set([
    "initial_value",
    "content",
    "on_action",
    "highlight",
    "highlight_theme",
    "sync_preview",
    "dirty_flag",
    "placeholder",
    "height",
    "padding",
    "size",
    "font_family",
    "font_style",
    "weight",
  ]),
  allowWidgetChild: false,
});

export interface ComboBoxProps extends BaseStyleSugarProps {
  /** Static options list (compiler automatically manages combo box state). */
  options?: ListInput<string>;
  /** Or bind manually to a target combo box state field on Rust state. */
  state?: unknown;
  /** Currently selected string value. */
  value?: StrInput;
  placeholder?: StrInput;
  /** Handler receiving the selected `String`. */
  onSelect?: EventHandler;
  onChange?: EventHandler;
  /** Optional handler receiving typed filter text `String`. */
  onQueryChange?: EventHandler;
  width?: LengthInput;
  padding?: PaddingInput;
}

export const ComboBox = definePrimitive<ComboBoxProps>({
  tag: "ComboBox",
  allowedProps: new Set([
    "options",
    "state",
    "value",
    "placeholder",
    "on_select",
    "on_change",
    "on_query_change",
    "width",
    "padding",
  ]),
  allowWidgetChild: false,
});

export interface TableColumnDef<TRow = any> {
  header: string | RawHNode | RawFragment;
  render: (row: TRow) => RawHNode | RawFragment;
  width?: LengthInput;
  alignX?: Alignment;
  alignY?: Alignment;
}

export interface TableProps<TRow = any> extends BaseStyleSugarProps {
  rows: ListInput<TRow>;
  columns: readonly TableColumnDef<TRow>[];
  width?: LengthInput;
  padding?: PaddingInput;
  paddingX?: number;
  paddingY?: number;
  separator?: number;
  separatorX?: number;
  separatorY?: number;
}

/** Native data table primitive. */
export const Table = definePrimitive<TableProps<any>>({
  tag: "Table",
  allowedProps: new Set([
    "width",
    "padding",
    "padding_x",
    "padding_y",
    "separator",
    "separator_x",
    "separator_y",
  ]),
  allowWidgetChild: false,
}) as <TRow = any>(props: TableProps<TRow>) => RawHNode;

export interface PaneDef {
  title?: string;
  content: RawHNode | RawFragment;
}

export interface PaneGridProps extends BaseStyleSugarProps {
  panes: readonly PaneDef[];
  axis?: "horizontal" | "vertical";
  ratio?: number;
  spacing?: number;
  width?: LengthInput;
  height?: LengthInput;
  /** Optional manual pane state binding (omit for zero-page.rs auto-managed panes). */
  state?: unknown;
  onResize?: EventHandler;
  onDrag?: EventHandler;
}

/** Resizable split-pane layout primitive. */
export const PaneGrid = definePrimitive<PaneGridProps>({
  tag: "PaneGrid",
  allowedProps: new Set([
    "axis",
    "ratio",
    "spacing",
    "width",
    "height",
    "state",
    "on_resize",
    "on_drag",
  ]),
  allowWidgetChild: false,
});

export interface ModalProps {
  open: BoolInput;
  onClose?: EventHandler;
  backdropClass?: string;
  cardClass?: string;
  children?: DrakiChild;
}

/**
 * Ergonomic zero-cost modal overlay composed directly from native `<Show>`,
 * `<Opaque>`, `<MouseArea>`, and `<Container>` (place inside a `<Stack>`).
 */
export function Modal({
  open,
  onClose,
  backdropClass = "w-full h-full bg-black/60 justify-center content-center p-6",
  cardClass = "w-full max-w-md p-6 rounded-xl bg-white dark:bg-neutral-900 border border-neutral-200 dark:border-neutral-800 shadow-2xl",
  children,
}: ModalProps): RawHNode {
  const card = jsx(Opaque, {
    children: jsx(Container, { class: cardClass, children }),
  });
  const backdrop = jsx(Container, { class: backdropClass, children: card });
  const interactiveBackdrop = onClose
    ? jsx(MouseArea, { onClick: onClose, children: backdrop })
    : backdrop;
  return jsx(Show, {
    when: open,
    children: jsx(Opaque, { children: interactiveBackdrop }),
  });
}
