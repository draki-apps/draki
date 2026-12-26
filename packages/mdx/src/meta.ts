export const DRAKI_MDX_CODE_SYMBOL = Symbol.for("draki.mdx.code");
export const DRAKI_MDX_LI_SYMBOL = Symbol.for("draki.mdx.li");
export const DRAKI_MDX_CHECKBOX_SYMBOL = Symbol.for("draki.mdx.checkbox");
export const DRAKI_MDX_TABLE_CELL_SYMBOL = Symbol.for("draki.mdx.tableCell");
export const DRAKI_MDX_TABLE_ROW_SYMBOL = Symbol.for("draki.mdx.tableRow");
export const DRAKI_MDX_TABLE_SECTION_SYMBOL = Symbol.for("draki.mdx.tableSection");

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

export interface ParsedCodeMeta {
  title?: string;
  showLineNumbers?: boolean;
}

/** Extracts `title="..."`, `filename="..."`, and `showLineNumbers` from a fenced code meta string. */
export function parseCodeMeta(meta?: string): ParsedCodeMeta {
  if (!meta) return {};
  const result: ParsedCodeMeta = {};
  const quoted = /\b(?:title|filename)=["']([^"']+)["']/.exec(meta);
  if (quoted?.[1]) {
    result.title = quoted[1];
  } else {
    const bare = /\b(?:title|filename)=([^\s]+)/.exec(meta);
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
      return token.slice(9).trim();
    }
  }
  return undefined;
}

export function extractPlainText(children: unknown): string {
  if (children === null || children === undefined || typeof children === "boolean") return "";
  if (typeof children === "string" || typeof children === "number") return String(children);
  if (Array.isArray(children)) return children.map(extractPlainText).join("");
  return "";
}
