/**
 * Compile-time target engine metadata and capability flags shared across
 * TSX evaluation (`useEngine` / `useTarget`), primitive lowering (`lowerProps`),
 * and compiler plugins (`createCompilerPlugin` / `EngineEmitHelpers`).
 */
export interface EngineCapabilities {
  nativeQrCode?: boolean;
  nativeMarkdown?: boolean;
  nativeRichText?: boolean;
  nativeSlider?: boolean;
  nativeSelect?: boolean;
  nativeComboBox?: boolean;
  nativeLottie?: boolean;
  nativeBlur?: boolean;
  nativeFocus?: boolean;
  nativeScroll?: boolean;
  nativeTooltipNode?: boolean;
  nativeChart?: boolean;
  nativeMotion?: boolean;
  nativeVirtualScroll?: boolean;
  /** Extensible custom capability flags for third-party engines & plugins. */
  [capability: string]: boolean | undefined;
}

export interface DrakiTargetInfo {
  /** Active target engine identifier (e.g. `"iced"`, `"gpui"`, `"web"`, or a custom engine name). */
  readonly engine: string;
  /** Alias for `engine`. */
  readonly name: string;
  readonly isIced: boolean;
  readonly isGpui: boolean;
  readonly isWeb: boolean;
  /** Resolved compile-time capability flags for the active engine. */
  readonly capabilities: Readonly<EngineCapabilities>;
}

/** Built-in capability profiles for official Draki rendering engines. */
export const DEFAULT_ENGINE_CAPABILITIES: Readonly<
  Record<string, Readonly<EngineCapabilities>>
> = Object.freeze({
  iced: Object.freeze({
    nativeQrCode: true,
    nativeMarkdown: true,
    nativeRichText: true,
    nativeSlider: true,
    nativeSelect: true,
    nativeComboBox: true,
    nativeLottie: true,
    nativeBlur: false,
    nativeFocus: true,
    nativeScroll: true,
    nativeTooltipNode: true,
    nativeChart: true,
    nativeMotion: true,
    nativeVirtualScroll: true,
  }),
  gpui: Object.freeze({
    nativeQrCode: true,
    nativeMarkdown: true,
    nativeRichText: true,
    nativeSlider: true,
    nativeSelect: true,
    nativeComboBox: true,
    nativeLottie: false,
    nativeBlur: true,
    nativeFocus: true,
    nativeScroll: true,
    nativeTooltipNode: true,
    nativeChart: true,
    nativeMotion: true,
    nativeVirtualScroll: true,
  }),
  web: Object.freeze({
    nativeQrCode: true,
    nativeMarkdown: true,
    nativeRichText: true,
    nativeSlider: true,
    nativeSelect: true,
    nativeComboBox: true,
    nativeLottie: true,
    nativeBlur: true,
    nativeFocus: true,
    nativeScroll: true,
    nativeTooltipNode: false,
    nativeChart: true,
    nativeMotion: true,
    nativeVirtualScroll: true,
  }),
});

/** Resolves effective capability flags for `engine`, merging built-in defaults with any explicit overrides. */
export function resolveEngineCapabilities(
  engine?: string,
  overrides?: Readonly<Partial<EngineCapabilities>>,
): Readonly<EngineCapabilities> {
  const normalized = engine?.trim().toLowerCase();
  const base =
    normalized && Object.prototype.hasOwnProperty.call(DEFAULT_ENGINE_CAPABILITIES, normalized)
      ? DEFAULT_ENGINE_CAPABILITIES[normalized]!
      : {};
  if (!overrides) return Object.freeze({ ...base });
  return Object.freeze({ ...base, ...overrides });
}

/** Creates an immutable compile-time {@link DrakiTargetInfo} snapshot for `engine`. */
export function createTargetInfo(
  engine?: string,
  overrides?: Readonly<Partial<EngineCapabilities>>,
): DrakiTargetInfo {
  const resolvedEngine = engine && engine.trim().length > 0 ? engine.trim() : "unknown";
  const lower = resolvedEngine.toLowerCase();
  return Object.freeze({
    engine: resolvedEngine,
    name: resolvedEngine,
    isIced: lower === "iced",
    isGpui: lower === "gpui",
    isWeb: lower === "web",
    capabilities: resolveEngineCapabilities(resolvedEngine, overrides),
  });
}
