import {
  StaticEvalError,
  Text,
  batch,
  createContext,
  pluginEffect,
  useContext,
  useUiState,
  type BatchableAction,
  type BoolExpr,
  type CombinedActionBinding,
  type DrakiChild,
  type EffectArgInput,
  type IrExpr,
  type LocalActionBinding,
  type RawComponentNode,
  type RawHNode,
  type StrExpr,
  type StrInput,
  type StringSetter,
  type TextProps,
} from "@draki/core";
import { jsx } from "@draki/core/jsx-runtime";
import {
  codeUnitCompare,
  isCatalogDefinition,
  normalizeDirectionOverrides,
  refreshCatalogIfNeeded,
  type CatalogDefinition,
} from "./catalog.ts";
import {
  buildConcatIr,
  getSymbolicKind,
  isStaticPrimitive,
  litNum,
  litStr,
  makeBoolExprFromIr,
  makeStrExprFromIr,
  opCallExpr,
  valueToIrExpr,
  type DynSegment,
  type I18nParamValue,
} from "./expr.ts";
import {
  parseIcuTemplate,
  pickStaticPluralBranch,
  type IcuToken,
  type PluralBranch,
} from "./icu.ts";
import {
  resolveProjectDefaultCatalog,
  type RegisteredLocale,
  type RegisteredTranslationKey,
} from "./loader.ts";
import {
  FRENCH_LIKE_LANGS,
  INVARIABLE_PLURAL_LANGS,
  MODULO_PLURAL_LANGS,
  RTL_LANGUAGES,
  RTL_SCRIPTS,
  buildExtendedLookupChain,
  canonicalizeLocale,
  parseLocale,
  type PluralCategory,
  type TextDirection,
} from "./locale.ts";

const EXPLICIT_LTR_SCRIPTS: readonly string[] = [
  "Latn",
  "Cyrl",
  "Hans",
  "Hant",
  "Deva",
  "Grek",
  "Kana",
  "Hira",
  "Hang",
];

export type I18nParams = Readonly<Record<string, I18nParamValue>>;

export interface UseI18nOptions<TLocale extends string = string> {
  readonly defaultLocale?: TLocale;
  readonly stateName?: string;
  readonly directionOverrides?: Readonly<Partial<Record<string, TextDirection>>>;
  /**
   * Optional reactive locale expression bound directly to a Rust `#[draki_model]` state field
   * (e.g. `locale: model.effective_locale`) instead of allocating a per-page `useUiState` field.
   */
  readonly locale?: StrExpr<TLocale> | StrExpr<string>;
  /**
   * Optional contract or UI action batched automatically when `i18n.setLocale(...)` is triggered
   * (e.g. `onSetLocale: actions.setLocalePref`).
   */
  readonly onSetLocale?: (locale: string) => BatchableAction;
}

export interface I18nHandle<
  TLocale extends string = string,
  TKey extends string = string,
> {
  readonly locale: StrExpr<TLocale>;
  readonly locales: readonly TLocale[];
  readonly defaultLocale: TLocale;
  readonly isRtl: BoolExpr;
  readonly dir: StrExpr<"rtl" | "ltr">;
  readonly catalog: CatalogDefinition<TLocale, TKey>;
  t(key: TKey, params?: I18nParams): StrExpr;
  setLocale(
    nextLocale: TLocale | (string & {}) | StrExpr<TLocale> | StrExpr<string>,
  ): LocalActionBinding | CombinedActionBinding;
  cycleLocale(locales?: readonly string[]): LocalActionBinding;
  loadCatalogJson(locale: StrInput, json: StrInput): LocalActionBinding;
  loadCatalogYaml(locale: StrInput, yaml: StrInput): LocalActionBinding;
  loadCatalogToml(locale: StrInput, toml: StrInput): LocalActionBinding;
  loadCatalogFile(locale: StrInput, path: StrInput): LocalActionBinding;
  loadLocalesDir(dirPath: StrInput): LocalActionBinding;
  setOverride(locale: StrInput, key: StrInput, template: StrInput): LocalActionBinding;
  removeOverride(locale: StrInput, key: StrInput): LocalActionBinding;
  clearOverrides(locale?: StrInput): LocalActionBinding;
  tDynamic(
    key: StrInput,
    targetSetter: StringSetter,
    params?: Readonly<Record<string, EffectArgInput>>,
  ): LocalActionBinding;
}

export interface TransProps<
  TLocale extends string = string,
  TKey extends string = string,
> extends Omit<TextProps, "children"> {
  readonly i18n?: I18nHandle<TLocale, TKey>;
  readonly id: TKey;
  readonly values?: I18nParams;
}

export type I18nProviderProps<
  TLocale extends string = RegisteredLocale,
  TKey extends string = RegisteredTranslationKey,
> =
  | {
      readonly i18n: I18nHandle<TLocale, TKey>;
      readonly catalog?: undefined;
      readonly children?: DrakiChild;
    }
  | ({
      readonly i18n?: undefined;
      readonly catalog?: CatalogDefinition<TLocale, TKey>;
      readonly children?: DrakiChild;
    } & UseI18nOptions<TLocale>);

const I18nContext = createContext<I18nHandle<any, any> | null>(null);

function normalizeStaticLocaleArg(value: StrInput): StrInput {
  return typeof value === "string" ? canonicalizeLocale(value) : value;
}

function irExprEquals(a: IrExpr, b: IrExpr): boolean {
  if (a === b) return true;
  if (a.kind !== b.kind) return false;
  if (a.kind === "literal_string" && b.kind === "literal_string") {
    return a.value === b.value;
  }
  if (a.kind === "literal_number" && b.kind === "literal_number") {
    return Object.is(a.value, b.value);
  }
  if (a.kind === "literal_bool" && b.kind === "literal_bool") {
    return a.value === b.value;
  }
  return JSON.stringify(a) === JSON.stringify(b);
}

function buildDynamicPluralCondition(
  locale: string,
  category: PluralCategory,
  countExpr: IrExpr,
  offset = 0,
): IrExpr | null {
  const lang = parseLocale(locale).language;
  if (category === "zero") {
    return opCallExpr("num_eq", [countExpr, litNum(offset)]);
  }
  if (INVARIABLE_PLURAL_LANGS.has(lang)) {
    return null;
  }
  if (FRENCH_LIKE_LANGS.has(lang)) {
    if (category === "one") {
      return opCallExpr("and", [
        opCallExpr("num_gt", [countExpr, litNum(offset - 2)]),
        opCallExpr("num_lt", [countExpr, litNum(offset + 2)]),
      ]);
    }
    return null;
  }
  if (lang === "ar") {
    if (category === "one") {
      return opCallExpr("or", [
        opCallExpr("num_eq", [countExpr, litNum(1 + offset)]),
        opCallExpr("num_eq", [countExpr, litNum(-1 + offset)]),
      ]);
    }
    if (category === "two") {
      return opCallExpr("or", [
        opCallExpr("num_eq", [countExpr, litNum(2 + offset)]),
        opCallExpr("num_eq", [countExpr, litNum(-2 + offset)]),
      ]);
    }
    if (category === "few" || category === "many") {
      throw new StaticEvalError(
        `Compile-time plural category "${category}" for locale "${locale}" requires modulo CLDR rules not expressible on a dynamic NumExpr in static draki_ops IR. Use i18n.tDynamic(...) for full runtime CLDR pluralization, or pass a static number.`,
      );
    }
    return null;
  }
  if (MODULO_PLURAL_LANGS.has(lang)) {
    if (category === "one" || category === "few" || category === "many") {
      throw new StaticEvalError(
        `Compile-time plural category "${category}" for locale "${locale}" requires modulo CLDR rules not expressible on a dynamic NumExpr in static draki_ops IR. Use i18n.tDynamic(...) for full runtime CLDR pluralization, or pass a static number.`,
      );
    }
    return null;
  }

  if (category === "one") {
    return opCallExpr("or", [
      opCallExpr("num_eq", [countExpr, litNum(1 + offset)]),
      opCallExpr("num_eq", [countExpr, litNum(-1 + offset)]),
    ]);
  }
  return null;
}

function tokensContainPound(tokens: readonly IcuToken[]): boolean {
  return tokens.some((tok) => {
    if (tok.kind === "pound") return true;
    if (tok.kind === "select") return tok.branches.some((b) => tokensContainPound(b.tokens));
    return false;
  });
}

function compilePluralToken(
  token: Extract<IcuToken, { kind: "plural" }>,
  locale: string,
  params: I18nParams | undefined,
): IrExpr {
  const raw = params?.[token.variable];
  if (typeof raw === "number") {
    const branch = pickStaticPluralBranch(token.branches, locale, raw, token.offset);
    return branch
      ? compileTokensToIr(branch.tokens, locale, params, String(raw - token.offset))
      : litStr("");
  }
  if (raw === undefined) {
    const other = findOtherPluralBranch(token.branches);
    return other ? compileTokensToIr(other.tokens, locale, params, "#") : litStr("");
  }
  if (typeof raw === "string" || typeof raw === "boolean") {
    const num = typeof raw === "string" && raw.trim() !== "" ? Number(raw) : Number.NaN;
    const branch = Number.isFinite(num)
      ? pickStaticPluralBranch(token.branches, locale, num, token.offset)
      : findOtherPluralBranch(token.branches);
    const poundStr = Number.isFinite(num) ? String(num - token.offset) : "#";
    return branch ? compileTokensToIr(branch.tokens, locale, params, poundStr) : litStr("");
  }

  const symbolicKind = getSymbolicKind(raw);
  if (symbolicKind !== "num") {
    throw new StaticEvalError(
      `Compile-time plural block on "${token.variable}" requires a numeric parameter (number or NumExpr), got ${symbolicKind}. Pass a NumExpr or use i18n.tDynamic(...) for runtime string/boolean parsing.`,
    );
  }

  if (token.offset !== 0 && token.branches.some((b) => tokensContainPound(b.tokens))) {
    throw new StaticEvalError(
      `Compile-time plural block on "${token.variable}" combines non-zero offset:${token.offset} with "#" on a dynamic NumExpr. Use i18n.tDynamic(...) for runtime offset "#" subtraction or omit offset.`,
    );
  }

  const countIr = valueToIrExpr(raw);
  const poundSeg: DynSegment = { expr: countIr, guaranteedStr: false };
  const other = findOtherPluralBranch(token.branches);
  let acc = other ? compileTokensToIr(other.tokens, locale, params, poundSeg) : litStr("");

  const exactBranches = token.branches.filter((b) => b.selector.kind === "exact");
  const zeroBranch = token.branches.find(
    (b) => b.selector.kind === "category" && b.selector.category === "zero",
  );
  const nonZeroCategories = token.branches.filter(
    (b) =>
      b.selector.kind === "category" &&
      b.selector.category !== "other" &&
      b.selector.category !== "zero",
  );

  for (let i = nonZeroCategories.length - 1; i >= 0; i -= 1) {
    const branch = nonZeroCategories[i]!;
    if (branch.selector.kind !== "category") continue;
    const cond = buildDynamicPluralCondition(
      locale,
      branch.selector.category,
      countIr,
      token.offset,
    );
    if (!cond) continue;
    const branchIr = compileTokensToIr(branch.tokens, locale, params, poundSeg);
    acc = opCallExpr("select_str", [cond, branchIr, acc]);
  }

  if (zeroBranch) {
    const cond = opCallExpr("num_eq", [countIr, litNum(token.offset)]);
    const branchIr = compileTokensToIr(zeroBranch.tokens, locale, params, poundSeg);
    acc = opCallExpr("select_str", [cond, branchIr, acc]);
  }

  for (let i = exactBranches.length - 1; i >= 0; i -= 1) {
    const branch = exactBranches[i]!;
    if (branch.selector.kind !== "exact") continue;
    const cond = opCallExpr("num_eq", [countIr, litNum(branch.selector.value)]);
    const branchIr = compileTokensToIr(branch.tokens, locale, params, poundSeg);
    acc = opCallExpr("select_str", [cond, branchIr, acc]);
  }

  return acc;
}

function compileSelectToken(
  token: Extract<IcuToken, { kind: "select" }>,
  locale: string,
  params: I18nParams | undefined,
  poundReplacement?: string | DynSegment,
): IrExpr {
  const raw = params?.[token.variable];
  if (raw === undefined || isStaticPrimitive(raw)) {
    const key = raw !== undefined ? String(raw) : undefined;
    const branch =
      (key !== undefined ? token.branches.find((b) => b.caseName === key) : undefined) ??
      token.branches.find((b) => b.caseName === "other");
    return branch ? compileTokensToIr(branch.tokens, locale, params, poundReplacement) : litStr("");
  }

  const rawIr = valueToIrExpr(raw);
  const valIr =
    getSymbolicKind(raw) === "str"
      ? rawIr
      : opCallExpr("str_fmt", [litStr(""), rawIr, litStr("")]);
  const other = token.branches.find((b) => b.caseName === "other");
  let acc = other ? compileTokensToIr(other.tokens, locale, params, poundReplacement) : litStr("");
  const cases = token.branches.filter((b) => b.caseName !== "other");
  for (let i = cases.length - 1; i >= 0; i -= 1) {
    const branch = cases[i]!;
    const cond = opCallExpr("str_eq", [valIr, litStr(branch.caseName)]);
    const branchIr = compileTokensToIr(branch.tokens, locale, params, poundReplacement);
    acc = opCallExpr("select_str", [cond, branchIr, acc]);
  }
  return acc;
}

function compileTokensToIr(
  tokens: readonly IcuToken[],
  locale: string,
  params: I18nParams | undefined,
  poundReplacement?: string | DynSegment,
): IrExpr {
  const parts: Array<string | DynSegment> = [];

  for (const token of tokens) {
    switch (token.kind) {
      case "literal":
        parts.push(token.value);
        break;
      case "pound":
        parts.push(poundReplacement ?? "#");
        break;
      case "variable": {
        const param = params?.[token.name];
        if (param === undefined) {
          parts.push(`{${token.name}}`);
        } else if (isStaticPrimitive(param)) {
          parts.push(String(param));
        } else {
          parts.push({
            expr: valueToIrExpr(param),
            guaranteedStr: getSymbolicKind(param) === "str",
          });
        }
        break;
      }
      case "plural":
        pushCompiledExpr(parts, compilePluralToken(token, locale, params));
        break;
      case "select":
        pushCompiledExpr(parts, compileSelectToken(token, locale, params, poundReplacement));
        break;
    }
  }

  return buildConcatIr(parts);
}

function toStrInput(value: StrExpr | IrExpr): StrInput {
  if ("kind" in value) {
    return value.kind === "literal_string" ? value.value : makeStrExprFromIr(value);
  }
  return value;
}

function findOtherPluralBranch(branches: readonly PluralBranch[]): PluralBranch | undefined {
  return branches.find(
    (b) => b.selector.kind === "category" && b.selector.category === "other",
  );
}

function pushCompiledExpr(parts: Array<string | DynSegment>, expr: IrExpr): void {
  if (expr.kind === "literal_string") {
    parts.push(expr.value);
  } else {
    parts.push({ expr, guaranteedStr: true });
  }
}

function resolveCatalogTemplate<TLocale extends string, TKey extends string>(
  catalog: CatalogDefinition<TLocale, TKey>,
  locale: string,
  key: string,
): string | undefined {
  const chain = buildExtendedLookupChain(parseLocale(locale), catalog.defaultLocale);
  for (const candidate of chain) {
    const dict = (catalog.messages as Record<string, Readonly<Record<string, string>>>)[candidate];
    if (dict && Object.prototype.hasOwnProperty.call(dict, key)) {
      return dict[key];
    }
  }
  return undefined;
}

function buildRtlCheckExpr(
  localeExpr: StrExpr,
  catalog: CatalogDefinition<string, string>,
  extraOverrides?: Readonly<Partial<Record<string, TextDirection>>>,
): BoolExpr {
  const mergedOverrides: Record<string, TextDirection> = {
    ...catalog.directionOverrides,
    ...normalizeDirectionOverrides(extraOverrides),
  };

  const localeIr = valueToIrExpr(localeExpr);
  // Sentinel-wrapped canonical tag `^<locale>-` lets `str_contains` match exact BCP-47 prefixes
  // (`^ar-` matches `ar` and `ar-EG`, never `bar` or `en-AR`) and Titlecase scripts (`-Arab-`).
  const taggedLocaleIr = opCallExpr("str_concat", [
    litStr("^"),
    opCallExpr("str_concat", [localeIr, litStr("-")]),
  ]);

  const langChecks = RTL_LANGUAGES.map((lang) =>
    opCallExpr("str_contains", [taggedLocaleIr, litStr(`^${lang}-`)]),
  );
  const rtlScriptChecks = RTL_SCRIPTS.map((script) =>
    opCallExpr("str_contains", [taggedLocaleIr, litStr(`-${script}-`)]),
  );
  const ltrScriptChecks = EXPLICIT_LTR_SCRIPTS.map((script) =>
    opCallExpr("str_contains", [taggedLocaleIr, litStr(`-${script}-`)]),
  );

  const hasRtlLang: IrExpr =
    langChecks.length === 0
      ? { kind: "literal_bool", value: false }
      : langChecks.reduce((lhs, rhs) => opCallExpr("or", [lhs, rhs]));
  const hasRtlScript: IrExpr =
    rtlScriptChecks.length === 0
      ? { kind: "literal_bool", value: false }
      : rtlScriptChecks.reduce((lhs, rhs) => opCallExpr("or", [lhs, rhs]));
  const hasExplicitLtrScript: IrExpr =
    ltrScriptChecks.length === 0
      ? { kind: "literal_bool", value: false }
      : ltrScriptChecks.reduce((lhs, rhs) => opCallExpr("or", [lhs, rhs]));

  // Explicit script subtag takes precedence over language default (e.g. `ar-Latn` -> LTR, `ku-Arab` -> RTL).
  let acc: IrExpr = opCallExpr("or", [
    hasRtlScript,
    opCallExpr("and", [hasRtlLang, opCallExpr("not", [hasExplicitLtrScript])]),
  ]);

  // Apply overrides from least-specific to most-specific so narrower BCP-47 tags win.
  const sortedOverrides = Object.entries(mergedOverrides).sort(([a], [b]) => {
    const aDepth = a.split("-").length;
    const bDepth = b.split("-").length;
    if (aDepth !== bDepth) return aDepth - bDepth;
    return codeUnitCompare(a, b);
  });

  for (const [tag, dir] of sortedOverrides) {
    const matchesTag = opCallExpr("str_contains", [taggedLocaleIr, litStr(`^${tag}-`)]);
    acc =
      dir === "rtl"
        ? opCallExpr("or", [matchesTag, acc])
        : opCallExpr("and", [opCallExpr("not", [matchesTag]), acc]);
  }

  return makeBoolExprFromIr(acc);
}

/**
 * Compile-time zero-JS + dynamic runtime i18n hook built purely on `@draki/core` primitives
 * (`useUiState` or contract `model.*` locale state, `draki_ops`, `batch`, and `pluginEffect("i18n", ...)`).
 *
 * Accepts an explicit `CatalogDefinition` from `defineI18n(...)` (recommended external `locales/` files)
 * or omits `catalog` to auto-discover `<projectDir>/locales` by convention.
 */
export function useI18n<
  TLocale extends string = RegisteredLocale,
  TKey extends string = RegisteredTranslationKey,
>(options?: UseI18nOptions<TLocale>): I18nHandle<TLocale, TKey>;
export function useI18n<TLocale extends string, TKey extends string>(
  catalog: CatalogDefinition<TLocale, TKey>,
  options?: UseI18nOptions<TLocale>,
): I18nHandle<TLocale, TKey>;
export function useI18n<TLocale extends string, TKey extends string>(
  catalogOrOptions?: CatalogDefinition<TLocale, TKey> | UseI18nOptions<TLocale>,
  maybeOptions?: UseI18nOptions<TLocale>,
): I18nHandle<TLocale, TKey> {
  const hasExplicitCatalog = isCatalogDefinition(catalogOrOptions);
  const rawCatalog = hasExplicitCatalog
    ? catalogOrOptions
    : (resolveProjectDefaultCatalog() as unknown as CatalogDefinition<TLocale, TKey>);
  const catalog = refreshCatalogIfNeeded(rawCatalog);
  const options: UseI18nOptions<TLocale> = hasExplicitCatalog
    ? (maybeOptions ?? {})
    : ((catalogOrOptions as UseI18nOptions<TLocale> | undefined) ?? {});

  const defaultLocale = (
    options.defaultLocale ? canonicalizeLocale(options.defaultLocale) : catalog.defaultLocale
  ) as TLocale;
  const stateName = options.stateName ?? "locale";

  let localeState: StrExpr;
  let setLocaleUi: StringSetter | undefined;
  if (options.locale !== undefined) {
    if (getSymbolicKind(options.locale) !== "str") {
      throw new StaticEvalError(
        `useI18n(..., { locale }) requires a symbolic StrExpr (such as model.locale or model.effective_locale).`,
      );
    }
    localeState = options.locale as StrExpr;
  } else {
    const [uiState, uiSetter] = useUiState(defaultLocale, stateName);
    localeState = uiState;
    setLocaleUi = uiSetter;
  }

  const locale = localeState as StrExpr<TLocale>;
  const isRtl = buildRtlCheckExpr(localeState, catalog, options.directionOverrides);
  const dir = isRtl.select("rtl", "ltr") as StrExpr<"rtl" | "ltr">;

  const t = (key: TKey, params?: I18nParams): StrExpr => {
    if (typeof key !== "string" || key.length === 0) {
      throw new StaticEvalError(`i18n.t(key) requires a non-empty static translation key.`);
    }
    const activeCatalog = refreshCatalogIfNeeded(catalog);
    const defaultTemplate = resolveCatalogTemplate(activeCatalog, defaultLocale, key);
    if (defaultTemplate === undefined && !activeCatalog.keys.includes(key)) {
      throw new StaticEvalError(
        `Unknown compile-time i18n key "${key}". Add it to your locale files under "${activeCatalog.localesDir ?? "locales"}/" or use i18n.tDynamic("${key}", setter) for runtime-only keys.`,
      );
    }

    const fallbackTemplate = defaultTemplate ?? key;
    const fallbackIr = compileTokensToIr(
      parseIcuTemplate(fallbackTemplate),
      defaultLocale,
      params,
    );

    const nonDefaultLocales = activeCatalog.locales.filter((loc) => loc !== defaultLocale);
    if (nonDefaultLocales.length === 0) {
      return makeStrExprFromIr(fallbackIr);
    }

    let current: StrExpr | IrExpr = fallbackIr;
    for (let i = nonDefaultLocales.length - 1; i >= 0; i -= 1) {
      const loc = nonDefaultLocales[i]!;
      const tpl = resolveCatalogTemplate(activeCatalog, loc, key) ?? fallbackTemplate;
      const branchIr = compileTokensToIr(parseIcuTemplate(tpl), loc, params);
      if (irExprEquals(branchIr, fallbackIr)) {
        continue;
      }
      current = localeState.eq(loc).select(toStrInput(branchIr), toStrInput(current));
    }

    return "kind" in current ? makeStrExprFromIr(current) : current;
  };

  const setLocale = (
    nextLocale: TLocale | (string & {}) | StrExpr<TLocale> | StrExpr<string>,
  ): LocalActionBinding | CombinedActionBinding => {
    const normalized: StrInput =
      typeof nextLocale === "string" ? canonicalizeLocale(nextLocale) : nextLocale;
    const pluginCmd = pluginEffect("i18n", "set_locale", [normalized]);
    if (setLocaleUi !== undefined) {
      return options.onSetLocale
        ? batch(
            setLocaleUi(normalized),
            options.onSetLocale(normalized as unknown as string),
            pluginCmd,
          )
        : batch(setLocaleUi(normalized), pluginCmd);
    }
    return options.onSetLocale
      ? batch(options.onSetLocale(normalized as unknown as string), pluginCmd)
      : pluginCmd;
  };

  const cycleLocale = (locales?: readonly string[]): LocalActionBinding => {
    const list = (locales ?? catalog.locales).map((loc) => canonicalizeLocale(loc));
    if (list.length === 0) {
      throw new StaticEvalError(`i18n.cycleLocale(locales) requires at least one locale.`);
    }
    if (!setLocaleUi) {
      throw new StaticEvalError(
        `i18n.cycleLocale() requires UI-managed locale state; when binding an external contract model locale ({ locale: model.* }), dispatch a Rust contract action instead.`,
      );
    }
    return batch(
      setLocaleUi.cycle(list),
      pluginEffect("i18n", "set_locale", [localeState]),
    );
  };

  const loadCatalogJson = (targetLocale: StrInput, json: StrInput): LocalActionBinding =>
    pluginEffect("i18n", "load_json", [normalizeStaticLocaleArg(targetLocale), json]);

  const loadCatalogYaml = (targetLocale: StrInput, yaml: StrInput): LocalActionBinding =>
    pluginEffect("i18n", "load_yaml", [normalizeStaticLocaleArg(targetLocale), yaml]);

  const loadCatalogToml = (targetLocale: StrInput, toml: StrInput): LocalActionBinding =>
    pluginEffect("i18n", "load_toml", [normalizeStaticLocaleArg(targetLocale), toml]);

  const loadCatalogFile = (targetLocale: StrInput, path: StrInput): LocalActionBinding =>
    pluginEffect("i18n", "load_file", [normalizeStaticLocaleArg(targetLocale), path]);

  const loadLocalesDir = (dirPath: StrInput): LocalActionBinding =>
    pluginEffect("i18n", "load_dir", [dirPath]);

  const setOverride = (
    targetLocale: StrInput,
    key: StrInput,
    template: StrInput,
  ): LocalActionBinding =>
    pluginEffect("i18n", "set_override", [
      normalizeStaticLocaleArg(targetLocale),
      key,
      template,
    ]);

  const removeOverride = (targetLocale: StrInput, key: StrInput): LocalActionBinding =>
    pluginEffect("i18n", "remove_override", [normalizeStaticLocaleArg(targetLocale), key]);

  const clearOverrides = (targetLocale?: StrInput): LocalActionBinding =>
    pluginEffect(
      "i18n",
      "clear_overrides",
      targetLocale !== undefined ? [normalizeStaticLocaleArg(targetLocale)] : [],
    );

  const tDynamic = (
    key: StrInput,
    targetSetter: StringSetter,
    params?: Readonly<Record<string, EffectArgInput>>,
  ): LocalActionBinding => {
    if (typeof key === "string" && (key.includes("\n") || key.includes("\r"))) {
      throw new StaticEvalError(
        `Invalid i18n.tDynamic() key "${key}": newline characters are not permitted in line-delimited resolve payloads.`,
      );
    }
    const args: EffectArgInput[] = [key];
    if (params) {
      for (const [paramName, paramVal] of Object.entries(params)) {
        if (
          paramName.trim().length === 0 ||
          paramName.includes(":") ||
          paramName.includes("\n") ||
          paramName.includes("\r")
        ) {
          throw new StaticEvalError(
            `Invalid i18n.tDynamic() parameter name "${paramName}".`,
          );
        }
        if (typeof paramVal === "string" && (paramVal.includes("\n") || paramVal.includes("\r"))) {
          throw new StaticEvalError(
            `Invalid i18n.tDynamic() parameter "${paramName}": multiline static values are not supported in line-delimited resolve payloads.`,
          );
        }
        const kind = getSymbolicKind(paramVal);
        const typedKey =
          kind === "num"
            ? `${paramName}:num`
            : kind === "bool"
              ? `${paramName}:bool`
              : `${paramName}:str`;
        args.push(typedKey, paramVal);
      }
    }
    return pluginEffect("i18n", "resolve", args, targetSetter);
  };

  return Object.freeze({
    locale,
    locales: catalog.locales,
    defaultLocale,
    isRtl,
    dir,
    catalog,
    t,
    setLocale,
    cycleLocale,
    loadCatalogJson,
    loadCatalogYaml,
    loadCatalogToml,
    loadCatalogFile,
    loadLocalesDir,
    setOverride,
    removeOverride,
    clearOverrides,
    tDynamic,
  });
}

/**
 * Provides an `I18nHandle` to descendant components (`useI18nContext()` and `<Trans id="..." />`)
 * using compile-time `@draki/core` Context. Accepts an existing `i18n` handle, an explicit `catalog`,
 * or omits both to auto-load external locale files from `<projectDir>/locales`.
 */
export function I18nProvider<
  TLocale extends string = RegisteredLocale,
  TKey extends string = RegisteredTranslationKey,
>(props: I18nProviderProps<TLocale, TKey>): RawComponentNode {
  const hookOpts: UseI18nOptions<TLocale> =
    props.i18n !== undefined
      ? {}
      : {
          ...(props.defaultLocale !== undefined ? { defaultLocale: props.defaultLocale } : {}),
          ...(props.stateName !== undefined ? { stateName: props.stateName } : {}),
          ...(props.directionOverrides !== undefined
            ? { directionOverrides: props.directionOverrides }
            : {}),
          ...(props.locale !== undefined ? { locale: props.locale } : {}),
          ...(props.onSetLocale !== undefined ? { onSetLocale: props.onSetLocale } : {}),
        };
  const handle =
    props.i18n !== undefined
      ? props.i18n
      : props.catalog !== undefined
        ? useI18n(props.catalog, hookOpts)
        : useI18n<TLocale, TKey>(hookOpts);
  return jsx(I18nContext.Provider, {
    value: handle,
    children: props.children,
  }) as RawComponentNode;
}

/** Reads the nearest enclosing `<I18nProvider>` handle. */
export function useI18nContext<
  TLocale extends string = RegisteredLocale,
  TKey extends string = RegisteredTranslationKey,
>(): I18nHandle<TLocale, TKey> {
  const ctx = useContext(I18nContext);
  if (!ctx) {
    throw new StaticEvalError(
      `useI18nContext() must be called inside an <I18nProvider>.`,
    );
  }
  return ctx as I18nHandle<TLocale, TKey>;
}

/**
 * Declarative translated text component built purely on `@draki/core`'s `<Text>`.
 * Uses the explicit `i18n` prop when provided, or reads from the enclosing `<I18nProvider>`.
 */
export function Trans<
  TLocale extends string = RegisteredLocale,
  TKey extends string = RegisteredTranslationKey,
>({ i18n, id, values, ...textProps }: TransProps<TLocale, TKey>): RawHNode {
  const resolved = i18n ?? (useContext(I18nContext) as I18nHandle<TLocale, TKey> | null);
  if (!resolved) {
    throw new StaticEvalError(
      `<Trans id="${id}"> requires an "i18n" prop or an enclosing <I18nProvider>.`,
      { tag: "Trans" },
    );
  }
  return jsx(Text, {
    ...textProps,
    children: resolved.t(id, values),
  }) as RawHNode;
}
