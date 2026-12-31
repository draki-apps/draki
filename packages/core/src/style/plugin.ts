import type { FontRef } from "../fonts.ts";
import type { NumInput, StrInput } from "../ops.ts";
import type { InteractionState } from "../types.ts";

/** A single normalized CSS declaration (`property: value`). */
export interface CssDeclaration {
  property: string;
  value: string;
  /** True when the declaration was bundled as a secondary default (e.g. Tailwind's `text-sm` default `line-height`). */
  optional?: boolean;
}

/** Supported selector conditions for native IR lowering. */
export interface CssRuleSelector {
  dark?: boolean;
  state?: InteractionState;
  dataAttr?: string;
  dataValue?: string;
}

/** A single compiled style rule associated with its originating class token. */
export interface CompiledStyleRule {
  token: string;
  selector: CssRuleSelector;
  declarations: CssDeclaration[];
}

/** Batch result returned by a `StylePlugin` for a node's class tokens. */
export interface ResolvedClassStyles {
  /** Base CSS custom properties from `:root` / `@theme` / `@property`. */
  themeVars: ReadonlyMap<string, string>;
  /** Compiled rules in cascade order. */
  rules: CompiledStyleRule[];
  /** Input class tokens that produced no rules (triggers Fail-Fast error). */
  unknownTokens: string[];
}

export interface StylePluginInitOptions {
  projectDir: string;
  /** Optional explicit path to a user stylesheet (e.g. `./app/globals.css`). */
  cssPath?: string;
}

export interface StyleResolveContext {
  /** Registered custom fonts (encoded class name -> font family name). */
  fontClassMap?: ReadonlyMap<string, string>;
}

/** Pluggable compile-time style compiler (e.g. `@draki/tailwind`). */
export interface StylePlugin {
  readonly name: string;
  /** Optional explicit list of engines supported by this style plugin. */
  readonly supportedEngines?: readonly string[];
  resolveTokens(tokens: readonly string[], ctx?: StyleResolveContext): ResolvedClassStyles;
}

/** Module contract exported by a package declaring `"draki": { "stylePlugin": "..." }`. */
export interface StylePluginModule {
  createStylePlugin(options?: StylePluginInitOptions): Promise<StylePlugin> | StylePlugin;
}

/** Standard React-like inline CSS style object accepted by `@draki/core` primitives without plugins. */
export interface DrakiStyleObject {
  width?: NumInput | string;
  height?: NumInput | string;
  minWidth?: NumInput | string;
  maxWidth?: NumInput | string;
  minHeight?: NumInput | string;
  maxHeight?: NumInput | string;
  padding?: NumInput | string;
  paddingTop?: number | string;
  paddingRight?: number | string;
  paddingBottom?: number | string;
  paddingLeft?: number | string;
  paddingInline?: number | string;
  paddingBlock?: number | string;
  gap?: NumInput | string;
  flex?: number | string;
  flexGrow?: number | string;
  flexWrap?: "nowrap" | "wrap";
  alignItems?: "flex-start" | "start" | "center" | "flex-end" | "end";
  justifyContent?: "flex-start" | "start" | "center" | "flex-end" | "end";
  alignContent?: "flex-start" | "start" | "center" | "flex-end" | "end";
  overflow?: "visible" | "hidden" | "clip";
  cursor?: string;
  backgroundColor?: StrInput;
  backgroundImage?: string;
  color?: StrInput;
  border?: string;
  borderWidth?: NumInput | string;
  borderTopWidth?: number | string;
  borderRightWidth?: number | string;
  borderBottomWidth?: number | string;
  borderLeftWidth?: number | string;
  borderColor?: StrInput;
  borderRadius?: NumInput | string;
  borderTopLeftRadius?: number | string;
  borderTopRightRadius?: number | string;
  borderBottomRightRadius?: number | string;
  borderBottomLeftRadius?: number | string;
  boxShadow?: string;
  opacity?: NumInput | string;
  fontSize?: NumInput | string;
  lineHeight?: number | string;
  fontWeight?: number | string;
  fontFamily?: string | FontRef;
  fontStyle?: "normal" | "italic";
  textAlign?: "left" | "start" | "center" | "right" | "end";
  textDecoration?: string;
  textDecorationLine?: string;
  whiteSpace?: "normal" | "nowrap";
  wordBreak?: "normal" | "break-all" | "break-word";
  overflowWrap?: "normal" | "break-word" | "anywhere";
  animation?: string;
  transition?: string;
  transitionProperty?: string;
  transitionDuration?: number | string;
  transitionTimingFunction?: string;
  scale?: NumInput;
  scaleX?: NumInput;
  scaleY?: NumInput;
  rotate?: NumInput;
  translateX?: NumInput;
  translateY?: NumInput;
  transform?: StrInput;
  [customProp: `--${string}`]: string | number | undefined;
}

const ACTIVE_STYLE_PLUGIN_KEY = Symbol.for("draki.style.activePlugin");

interface GlobalPluginSlot {
  plugin: StylePlugin | null;
}

function getSlot(): GlobalPluginSlot {
  const g = globalThis as Record<symbol, GlobalPluginSlot | undefined>;
  let slot = g[ACTIVE_STYLE_PLUGIN_KEY];
  if (!slot) {
    slot = { plugin: null };
    g[ACTIVE_STYLE_PLUGIN_KEY] = slot;
  }
  return slot;
}

export function setActiveStylePlugin(plugin: StylePlugin | null): void {
  getSlot().plugin = plugin;
}

export function getActiveStylePlugin(): StylePlugin | null {
  return getSlot().plugin;
}

export function withStylePlugin<T>(plugin: StylePlugin | null, fn: () => T): T {
  const slot = getSlot();
  const prev = slot.plugin;
  slot.plugin = plugin;
  try {
    return fn();
  } finally {
    slot.plugin = prev;
  }
}
