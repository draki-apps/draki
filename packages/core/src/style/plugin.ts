import type { InteractionState } from "../types.ts";

export type {
  AllowedStyleIrProps,
  CrossAxisIrProp,
  CssStyleIrProp,
  DarkVisualIrProp,
  DataTypographyIrProp,
  DataVariantIrProp,
  DrakiCssVarsStyle,
  DrakiLayoutStyle,
  DrakiMotionStyle,
  DrakiStateStyleFor,
  DrakiStyleFor,
  DrakiStyleObject,
  DrakiTextStyle,
  DrakiTransformStyle,
  DrakiVisualStyle,
  StyleKeysForIrProps,
} from "./style_types.ts";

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
