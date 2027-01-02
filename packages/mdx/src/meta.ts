export const DRAKI_MDX_CODE_SYMBOL = Symbol.for("draki.mdx.code");
export const DRAKI_MDX_LI_SYMBOL = Symbol.for("draki.mdx.li");
export const DRAKI_MDX_CHECKBOX_SYMBOL = Symbol.for("draki.mdx.checkbox");
export const DRAKI_MDX_BR_SYMBOL = Symbol.for("draki.mdx.br");
export const DRAKI_MDX_TABLE_CELL_SYMBOL = Symbol.for("draki.mdx.tableCell");
export const DRAKI_MDX_TABLE_ROW_SYMBOL = Symbol.for("draki.mdx.tableRow");
export const DRAKI_MDX_TABLE_SECTION_SYMBOL = Symbol.for("draki.mdx.tableSection");

const DRAKI_HNODE_SYMBOL = Symbol.for("draki.hnode");
const DRAKI_FRAGMENT_SYMBOL = Symbol.for("draki.fragment");
const DRAKI_COMPONENT_SYMBOL = Symbol.for("draki.component");

export interface MdxCodePayload {
  rawCode: string;
  lang?: string;
  meta?: string;
}

export interface MdxListItemPayload {
  children: unknown[];
  checked?: boolean;
}

export interface MdxCheckboxPayload {
  checked: boolean;
}

export interface MdxTableRowPayload {
  cells: unknown[];
}

export interface MdxTableSectionPayload {
  kind: "thead" | "tbody" | "tfoot";
  rows: unknown[];
}

export interface ParsedCodeMeta {
  title?: string;
  showLineNumbers?: boolean;
}

/** Extracts `title="..."`, `filename="..."`, and `showLineNumbers` from a fenced code meta string. */
export function parseCodeMeta(meta?: string): ParsedCodeMeta {
  if (!meta) return {};
  const result: ParsedCodeMeta = {};
  const quoted = /\b(?:title|filename)=(["'`])((?:\\.|(?!\1)[^\\])+)\1/.exec(meta);
  if (quoted?.[2]) {
    result.title = quoted[2].replace(/\\(["'`\\])/g, "$1");
  } else {
    const bare = /\b(?:title|filename)=([^\s{]+)/.exec(meta);
    if (bare?.[1]) result.title = bare[1];
  }
  if (/\bshowLineNumbers\b/.test(meta)) {
    result.showLineNumbers = true;
  }
  return result;
}

export function extractLanguageFromClassName(className?: string): string | undefined {
  if (!className) return undefined;
  for (const token of className.split(/\s+/)) {
    if (token.startsWith("language-") && token.length > 9) {
      const raw = token.slice(9).trim().toLowerCase();
      const base = /^[a-z0-9_+#.-]+/.exec(raw)?.[0];
      return base && base.length > 0 ? base : undefined;
    }
  }
  return undefined;
}

export function extractPlainText(children: unknown): string {
  if (children === null || children === undefined || typeof children === "boolean") return "";
  if (typeof children === "string" || typeof children === "number") return String(children);
  if (Array.isArray(children)) return children.map(extractPlainText).join("");
  if (typeof children === "object") {
    const rec = children as Record<symbol | string, unknown>;
    if (rec[DRAKI_FRAGMENT_SYMBOL] === true) {
      return extractPlainText(rec.children);
    }
    if (rec[DRAKI_HNODE_SYMBOL] === true) {
      return extractPlainText(rec.rawChildren);
    }
    if (rec[DRAKI_COMPONENT_SYMBOL] === true) {
      const props = rec.props as { children?: unknown } | undefined;
      return extractPlainText(props?.children);
    }
  }
  return "";
}
