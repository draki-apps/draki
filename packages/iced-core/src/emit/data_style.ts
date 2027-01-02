import {
  StaticEvalError,
  type InteractionState,
  type IrDataStyleRule,
  type IrNode,
  type IrValue,
  type PrimitiveTag,
} from "@draki/core";
import type { EmitViewContext } from "./context.ts";
import { emitIrExpr, emitStateReadExpr } from "./expr.ts";
import { emitBoolExpr, emitRouteTextExpr } from "./messages.ts";
import {
  assertIdent,
  emitBackgroundExpr,
  emitColor,
  emitFontStruct,
  emitRadius,
  emitShadow,
  escapeRustString,
  formatFloat,
  isScopedLocalStateInfo,
  loopItemExpr,
  readColor,
  readGradient,
  readNumber,
  readRadius,
  readShadow,
  readString,
  statePathExpr,
} from "./primitives.ts";

export interface DataStyleConds {
  lets: string[];
  vars: string[];
}

export interface DataStyleMutationResult {
  stmts: string[];
  needsIsDark: boolean;
  needsTheme?: boolean;
  usedIndices: Set<number>;
}

function emitDataStyleCondExpr(rule: IrDataStyleRule, ctx: EmitViewContext): string {
  const { cond, attr, value } = rule;

  if (value === undefined) {
    if (cond.kind === "param") {
      return `!params.${assertIdent(cond.name, "route param")}.is_empty()`;
    }
    if (
      cond.kind === "route_pathname" ||
      cond.kind === "route_hash" ||
      cond.kind === "route_query" ||
      cond.kind === "route_error_message" ||
      cond.kind === "theme_name"
    ) {
      return `!${emitRouteTextExpr(cond)}.is_empty()`;
    }
    return emitBoolExpr(cond, ctx, `data-${attr}`);
  }

  const rhs = escapeRustString(value);
  switch (cond.kind) {
    case "state": {
      const scoped = isScopedLocalStateInfo(
        cond.path,
        ctx,
        cond.source,
        cond.index_var,
        cond.key_expr,
      );
      if (scoped) {
        const readExpr = emitStateReadExpr(
          cond.path,
          ctx,
          cond.source,
          cond.index_var,
          cond.key_expr,
        );
        const effKind = scoped.structField ? scoped.structField.kind : scoped.decl.kind;
        return effKind === "string"
          ? `${readExpr} == ${rhs}`
          : `AsRef::<str>::as_ref(&${readExpr}) == ${rhs}`;
      }
      return `AsRef::<str>::as_ref(&${statePathExpr(cond.path, ctx, cond.source)}) == ${rhs}`;
    }
    case "expr": {
      const code = emitIrExpr(cond.expr, ctx);
      return `AsRef::<str>::as_ref(&${code}) == ${rhs}`;
    }
    case "loop_item":
      return `AsRef::<str>::as_ref(&${loopItemExpr(cond.var_name, cond.path)}) == ${rhs}`;
    case "param":
      return `params.${assertIdent(cond.name, "route param")} == ${rhs}`;
    case "route_pathname":
    case "route_hash":
    case "route_query":
    case "route_error_message":
    case "theme_name":
      return `${emitRouteTextExpr(cond)} == ${rhs}`;
    default:
      throw new StaticEvalError(
        `Unsupported dynamic binding "${cond.kind}" for data-[${attr}=${value}].`,
      );
  }
}

export function emitDataStyleConds(
  rules: readonly IrDataStyleRule[],
  ctx: EmitViewContext,
): DataStyleConds {
  const lets: string[] = [];
  const vars: string[] = [];
  for (let i = 0; i < rules.length; i++) {
    const varName = `__draki_d${i}`;
    const condExpr = emitDataStyleCondExpr(rules[i]!, ctx);
    lets.push(`let ${varName}: bool = ${condExpr};`);
    vars.push(varName);
  }
  return { lets, vars };
}

export function wrapWithDataConds(
  expr: string,
  lets: readonly string[],
  usedIndices?: ReadonlySet<number>,
): string {
  const activeLets = usedIndices
    ? lets.filter((_, idx) => usedIndices.has(idx))
    : lets;
  if (activeLets.length === 0) return expr;
  return `{ ${activeLets.join(" ")} ${expr} }`;
}

type StyleFieldMap = Map<string, string>;

function collectBoxStyleFields(
  props: Record<string, IrValue> | undefined,
  tag: PrimitiveTag,
  textColorAsOption: boolean,
): StyleFieldMap {
  const map: StyleFieldMap = new Map();
  if (!props) return map;

  const bg = readColor(props, "bg", tag);
  const gradient = readGradient(props, "gradient", tag);
  const bgExpr = emitBackgroundExpr(bg, gradient);
  if (bgExpr) map.set("background", `Some(${bgExpr})`);

  const textColor = readColor(props, "color", tag);
  if (textColor) {
    map.set(
      "text_color",
      textColorAsOption ? `Some(${emitColor(textColor)})` : emitColor(textColor),
    );
  }

  const borderColor = readColor(props, "border_color", tag);
  if (borderColor) map.set("border.color", emitColor(borderColor));

  const borderWidth = readNumber(props, "border_width", tag);
  if (borderWidth !== undefined) map.set("border.width", formatFloat(borderWidth));

  const radius = readRadius(props, "radius", tag);
  if (radius !== undefined) map.set("border.radius", emitRadius(radius));

  const shadow = readShadow(props, "shadow", tag);
  if (shadow) map.set("shadow", emitShadow(shadow));

  const opacity = readNumber(props, "opacity", tag);
  if (opacity !== undefined) map.set("__opacity", formatFloat(opacity));

  return map;
}

function collectColorOnlyFields(
  props: Record<string, IrValue> | undefined,
  tag: PrimitiveTag,
): StyleFieldMap {
  const map: StyleFieldMap = new Map();
  if (!props) return map;
  const color = readColor(props, "color", tag);
  if (color) map.set("color", `Some(${emitColor(color)})`);
  const opacity = readNumber(props, "opacity", tag);
  if (opacity !== undefined) map.set("__opacity", formatFloat(opacity));
  return map;
}

function formatFieldAssignment(
  targetVar: string,
  field: string,
  rhs: string,
  textColorAsOption: boolean,
  isColorOnly: boolean,
): string {
  if (field === "__opacity") {
    if (isColorOnly) {
      return `${targetVar}.color = Some(${targetVar}.color.unwrap_or_else(|| theme.palette().text).scale_alpha(${rhs}));`;
    }
    const textScale = textColorAsOption
      ? `${targetVar}.text_color = ${targetVar}.text_color.map(|c| c.scale_alpha(${rhs}));`
      : `${targetVar}.text_color = ${targetVar}.text_color.scale_alpha(${rhs});`;
    return `{ let __op = ${rhs}; ${targetVar}.background = ${targetVar}.background.map(|bg| bg.scale_alpha(__op)); ${textScale} ${targetVar}.border.color = ${targetVar}.border.color.scale_alpha(__op); }`.replaceAll(rhs, "__op");
  }
  return `${targetVar}.${field} = ${rhs};`;
}

function emitRuleMutation(
  varName: string,
  targetVar: string,
  lightMap: StyleFieldMap,
  darkMap: StyleFieldMap,
  textColorAsOption = false,
  isColorOnly = false,
): { stmt: string | null; needsIsDark: boolean; needsTheme: boolean } {
  const shared: string[] = [];
  const lightOnly: string[] = [];
  const darkOnly: string[] = [];
  let needsTheme = false;

  for (const [field, lightRhs] of lightMap.entries()) {
    if (isColorOnly && field === "__opacity") needsTheme = true;
    const darkRhs = darkMap.get(field);
    if (darkRhs === undefined || darkRhs === lightRhs) {
      shared.push(formatFieldAssignment(targetVar, field, lightRhs, textColorAsOption, isColorOnly));
    } else {
      lightOnly.push(formatFieldAssignment(targetVar, field, lightRhs, textColorAsOption, isColorOnly));
      darkOnly.push(formatFieldAssignment(targetVar, field, darkRhs, textColorAsOption, isColorOnly));
    }
  }
  for (const [field, darkRhs] of darkMap.entries()) {
    if (!lightMap.has(field)) {
      if (isColorOnly && field === "__opacity") needsTheme = true;
      darkOnly.push(formatFieldAssignment(targetVar, field, darkRhs, textColorAsOption, isColorOnly));
    }
  }

  if (shared.length === 0 && lightOnly.length === 0 && darkOnly.length === 0) {
    return { stmt: null, needsIsDark: false, needsTheme: false };
  }
  if (darkOnly.length === 0) {
    return { stmt: `if ${varName} { ${shared.join(" ")} }`, needsIsDark: false, needsTheme };
  }
  if (shared.length === 0 && lightOnly.length === 0) {
    return {
      stmt: `if ${varName} && is_dark { ${darkOnly.join(" ")} }`,
      needsIsDark: true,
      needsTheme,
    };
  }
  const darkBlock =
    lightOnly.length > 0
      ? `if is_dark { ${darkOnly.join(" ")} } else { ${lightOnly.join(" ")} }`
      : `if is_dark { ${darkOnly.join(" ")} }`;
  const body = shared.length > 0 ? `${shared.join(" ")} ${darkBlock}` : darkBlock;
  return { stmt: `if ${varName} { ${body} }`, needsIsDark: true, needsTheme };
}

function emitMutationsForRules(
  rules: readonly IrDataStyleRule[],
  vars: readonly string[],
  targetVar: string,
  collectLight: (rule: IrDataStyleRule) => StyleFieldMap,
  collectDark: (rule: IrDataStyleRule) => StyleFieldMap,
  textColorAsOption = false,
  isColorOnly = false,
): DataStyleMutationResult {
  const stmts: string[] = [];
  let needsIsDark = false;
  let needsTheme = false;
  const usedIndices = new Set<number>();

  for (let i = 0; i < rules.length; i++) {
    const rule = rules[i]!;
    const { stmt, needsIsDark: ruleNeedsDark, needsTheme: ruleNeedsTheme } = emitRuleMutation(
      vars[i]!,
      targetVar,
      collectLight(rule),
      collectDark(rule),
      textColorAsOption,
      isColorOnly,
    );
    if (stmt) {
      stmts.push(stmt);
      usedIndices.add(i);
      if (ruleNeedsDark) needsIsDark = true;
      if (ruleNeedsTheme) needsTheme = true;
    }
  }
  return { stmts, needsIsDark, needsTheme, usedIndices };
}

export function emitButtonDataStyleMutations(
  rules: readonly IrDataStyleRule[],
  vars: readonly string[],
  tag: PrimitiveTag,
  targetVar = "base",
): DataStyleMutationResult {
  return emitMutationsForRules(
    rules,
    vars,
    targetVar,
    (r) => collectBoxStyleFields(r.props, tag, false),
    (r) => collectBoxStyleFields(r.dark_props, tag, false),
  );
}

export function emitButtonStateDataMutations(
  rules: readonly IrDataStyleRule[],
  vars: readonly string[],
  tag: PrimitiveTag,
  stateKey: InteractionState,
  targetVar = "s",
): DataStyleMutationResult {
  return emitMutationsForRules(
    rules,
    vars,
    targetVar,
    (r) => collectBoxStyleFields(r.states?.[stateKey], tag, false),
    (r) => collectBoxStyleFields(r.dark_states?.[stateKey], tag, false),
  );
}

export function emitContainerDataStyleMutations(
  rules: readonly IrDataStyleRule[],
  vars: readonly string[],
  targetVar = "style",
): DataStyleMutationResult {
  return emitMutationsForRules(
    rules,
    vars,
    targetVar,
    (r) => collectBoxStyleFields(r.props, "Container", true),
    (r) => collectBoxStyleFields(r.dark_props, "Container", true),
    true,
    false,
  );
}

export function emitTextDataStyleMutations(
  rules: readonly IrDataStyleRule[],
  vars: readonly string[],
  targetVar = "style",
): DataStyleMutationResult {
  return emitMutationsForRules(
    rules,
    vars,
    targetVar,
    (r) => collectColorOnlyFields(r.props, "Text"),
    (r) => collectColorOnlyFields(r.dark_props, "Text"),
    false,
    true,
  );
}

export function emitSvgDataStyleMutations(
  rules: readonly IrDataStyleRule[],
  vars: readonly string[],
  targetVar = "style",
): DataStyleMutationResult {
  return emitMutationsForRules(
    rules,
    vars,
    targetVar,
    (r) => collectColorOnlyFields(r.props, "Svg"),
    (r) => collectColorOnlyFields(r.dark_props, "Svg"),
    false,
    true,
  );
}
/**
 * Split the mutation statements of a *single* `data-[...]:` rule into what runs when the
 * condition holds (`whenTrue`) vs. nothing (`whenFalse`), so the `if __draki_dN` branch can be
 * hoisted outside `.style(...)` and both closures capture nothing (zero-sized -> `Box::new`
 * performs no heap allocation). Returns `undefined` for any statement shape it cannot split.
 */
export function splitSingleRuleDataStmts(
  stmts: readonly string[],
  varName: string,
): string[] | undefined {
  if (stmts.length === 0) return undefined;
  const whenTrue: string[] = [];
  const plain = new RegExp(`^if ${varName} \\{ ([\\s\\S]*) \\}$`);
  const darkOnly = new RegExp(`^if ${varName} && is_dark \\{ ([\\s\\S]*) \\}$`);
  for (const stmt of stmts) {
    const dm = darkOnly.exec(stmt);
    if (dm) {
      whenTrue.push(`if is_dark { ${dm[1]} }`);
      continue;
    }
    const pm = plain.exec(stmt);
    if (!pm) return undefined;
    whenTrue.push(pm[1]!);
  }
  return whenTrue;
}

/**
 * `{ let __draki_el = <expr>; if <cond> { __draki_el<styleTrue> } else { __draki_el<styleFalse> } }`
 * where both `.style(...)` closures are non-capturing.
 */
export function emitBranchedStyle(
  expr: string,
  condVar: string,
  styleTrue: string,
  styleFalse: string,
): string {
  return `{ let __draki_el = ${expr}; if ${condVar} { __draki_el${styleTrue} } else { __draki_el${styleFalse} } }`;
}

export interface DataTypographyResult {
  sizeExpr: string | null;
  fontExpr: string | null;
  lets: string[];
}

/** Resolves `data-[...]:` typography overrides (`size`, `weight`, `font_style`) for `Text` / `RichText` / `Input`. */
export function resolveDataTypography(
  node: IrNode,
  ctx: EmitViewContext,
  baseSize?: number,
): DataTypographyResult {
  const rules = node.data_styles ?? [];
  if (rules.length === 0) {
    return { sizeExpr: null, fontExpr: null, lets: [] };
  }
  const hasSizeOverride = rules.some(
    (r) => readNumber(r.props ?? {}, "size", node.tag) !== undefined,
  );
  const hasFontOverride = rules.some((r) => {
    const rProps = r.props ?? {};
    return (
      readString(rProps, "weight", node.tag) !== undefined ||
      readString(rProps, "font_style", node.tag) !== undefined ||
      readString(rProps, "font_family", node.tag) !== undefined
    );
  });
  if (!hasSizeOverride && !hasFontOverride) {
    return { sizeExpr: null, fontExpr: null, lets: [] };
  }

  const conds = emitDataStyleConds(rules, ctx);
  const used = new Set<number>();

  let sizeExpr: string | null = null;
  if (hasSizeOverride) {
    const init = baseSize !== undefined ? formatFloat(baseSize) : "14.0_f32";
    const arms: string[] = [`let mut __draki_sz = ${init};`];
    for (let i = 0; i < rules.length; i++) {
      const sz = readNumber(rules[i]!.props ?? {}, "size", node.tag);
      if (sz !== undefined) {
        used.add(i);
        arms.push(`if ${conds.vars[i]!} { __draki_sz = ${formatFloat(sz)}; }`);
      }
    }
    sizeExpr = `{ ${arms.join("\n")} __draki_sz }`;
  }

  let fontExpr: string | null = null;
  if (hasFontOverride) {
    const baseFont = emitFontStruct(node.props, node.tag) ?? "iced::Font::DEFAULT";
    const arms: string[] = [`let mut __draki_font = ${baseFont};`];
    for (let i = 0; i < rules.length; i++) {
      const rProps = rules[i]!.props ?? {};
      const merged: Record<string, IrValue> = { ...node.props, ...rProps };
      const hasAnyFont =
        readString(rProps, "weight", node.tag) !== undefined ||
        readString(rProps, "font_style", node.tag) !== undefined ||
        readString(rProps, "font_family", node.tag) !== undefined;
      if (hasAnyFont) {
        const fExpr = emitFontStruct(merged, node.tag);
        if (fExpr) {
          used.add(i);
          arms.push(`if ${conds.vars[i]!} { __draki_font = ${fExpr}; }`);
        }
      }
    }
    fontExpr = `{ ${arms.join("\n")} __draki_font }`;
  }

  const lets = conds.lets.filter((_, idx) => used.has(idx));
  return { sizeExpr, fontExpr, lets };
}
