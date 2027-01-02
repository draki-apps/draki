/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Column,
  Container,
  Divider,
  Image,
  RichText,
  Row,
  Span,
  Text,
  createContext,
  opener,
  useContext,
  type DrakiChild,
  type DrakiElement,
  type RawFragment,
  type RawHNode,
} from "@draki/core";
import { CodeBlock } from "./code_block.tsx";
import {
  DRAKI_MDX_BR_SYMBOL,
  DRAKI_MDX_CHECKBOX_SYMBOL,
  DRAKI_MDX_CODE_SYMBOL,
  DRAKI_MDX_LI_SYMBOL,
  DRAKI_MDX_TABLE_CELL_SYMBOL,
  DRAKI_MDX_TABLE_ROW_SYMBOL,
  DRAKI_MDX_TABLE_SECTION_SYMBOL,
  extractLanguageFromClassName,
  extractPlainText,
  parseCodeMeta,
  type MdxCheckboxPayload,
  type MdxCodePayload,
  type MdxListItemPayload,
  type MdxTableRowPayload,
  type MdxTableSectionPayload,
} from "./meta.ts";
import {
  resolveProseTokens,
  type ProseColor,
  type ProseOptions,
  type ResolvedProseTokens,
} from "./prose_theme.ts";

const DRAKI_HNODE_SYMBOL = Symbol.for("draki.hnode");
const DRAKI_FRAGMENT_SYMBOL = Symbol.for("draki.fragment");
const DRAKI_BINDING_SYMBOL = Symbol.for("draki.binding");
const DRAKI_MDX_EAGER_SYMBOL = Symbol.for("draki.mdx.eager");

function markMdxEager<T extends (...args: never[]) => unknown>(fn: T): T {
  Object.defineProperty(fn, DRAKI_MDX_EAGER_SYMBOL, {
    value: true,
    enumerable: false,
    configurable: true,
  });
  return fn;
}

export type MdxComponentFn = (props: any) => RawHNode | RawFragment | DrakiChild;
export type MdxComponents = Record<string, MdxComponentFn>;

const MDX_CONFIG_KEY = Symbol.for("draki.mdx.config");
const MDX_STACK_KEY = Symbol.for("draki.mdx.componentStack");

interface MdxGlobalConfig {
  prose: ProseOptions;
  components: MdxComponents;
}

const globalStore = globalThis as Record<symbol, unknown>;

function getMdxConfig(): MdxGlobalConfig {
  return ((globalStore[MDX_CONFIG_KEY] as MdxGlobalConfig | undefined) ??= {
    prose: {},
    components: {},
  });
}

function getComponentStack(): MdxComponents[] {
  return ((globalStore[MDX_STACK_KEY] as MdxComponents[] | undefined) ??= []);
}

/** Sets build-wide default Prose & MDX component options (e.g. from `draki.json`). */
export function configureMdx(options: {
  prose?: ProseOptions;
  components?: MdxComponents;
}): void {
  const cfg = getMdxConfig();
  if (options.prose) cfg.prose = { ...cfg.prose, ...options.prose };
  if (options.components) cfg.components = { ...cfg.components, ...options.components };
}

export function resetMdxConfig(): void {
  globalStore[MDX_CONFIG_KEY] = { prose: {}, components: {} };
  globalStore[MDX_STACK_KEY] = [];
}

/**
 * Provider hook imported by `mdxjs`-compiled `.mdx` modules (`providerImportSource: "@draki/mdx"`).
 * Merges Tailwind-Typography-style Prose defaults, build-wide overrides, active scoped overrides,
 * and caller-provided `components`.
 */
const mdxComponentsContext = createContext<MdxComponents | undefined>(undefined);

export function useMDXComponents(overrides?: MdxComponents): MdxComponents {
  const cfg = getMdxConfig();
  const base = createProseComponents(cfg.prose, cfg.components);
  const stack = getComponentStack();
  const merged: MdxComponents = { ...base };
  for (const frame of stack) Object.assign(merged, frame);
  const fromContext = useContext(mdxComponentsContext);
  if (fromContext) Object.assign(merged, fromContext);
  if (overrides) Object.assign(merged, overrides);
  return merged;
}

/** Runs `fn` with scoped MDX component overrides active for compile-time evaluation. */
export function withMDXComponents<T>(components: MdxComponents, fn: () => T): T {
  const stack = getComponentStack();
  stack.push(components);
  try {
    return fn();
  } finally {
    stack.pop();
  }
}

function isHNode(val: unknown): val is RawHNode {
  return (
    typeof val === "object" &&
    val !== null &&
    (val as Record<symbol, unknown>)[DRAKI_HNODE_SYMBOL] === true
  );
}

function isFragment(val: unknown): val is RawFragment {
  return (
    typeof val === "object" &&
    val !== null &&
    (val as Record<symbol, unknown>)[DRAKI_FRAGMENT_SYMBOL] === true
  );
}

function isBinding(val: unknown): boolean {
  return (
    typeof val === "object" &&
    val !== null &&
    DRAKI_BINDING_SYMBOL in (val as Record<symbol, unknown>)
  );
}

function tagObject<T extends object, P>(target: T, sym: symbol, payload: P): T {
  Object.defineProperty(target, sym, {
    value: payload,
    enumerable: false,
    configurable: true,
  });
  return target;
}

function readTag<P>(target: unknown, sym: symbol): P | undefined {
  if (typeof target !== "object" || target === null) return undefined;
  return (target as Record<symbol, P | undefined>)[sym];
}

function flattenRawChildren(input: unknown, out: unknown[] = []): unknown[] {
  if (input === null || input === undefined || typeof input === "boolean") return out;
  if (Array.isArray(input)) {
    for (const item of input) flattenRawChildren(item, out);
    return out;
  }
  if (isFragment(input)) {
    flattenRawChildren(input.children, out);
    return out;
  }
  out.push(input);
  return out;
}

/**
 * `@mdx-js/mdx` compiles Markdown hard line breaks (`\` or two trailing spaces) into
 * `["line 1", <_components.br />, "\nline 2"]`. Stripping the single leading newline
 * right after `<br />` prevents doubling a single hard break into `"\n\n"`.
 */
function normalizeHardBreakNeighbors(items: readonly unknown[]): unknown[] {
  if (items.length <= 1) return items as unknown[];
  const out: unknown[] = [];
  let afterBr = false;
  for (const item of items) {
    if (afterBr && typeof item === "string") {
      afterBr = false;
      const stripped = item.replace(/^\r?\n/, "");
      if (stripped.length > 0) out.push(stripped);
      continue;
    }
    afterBr = readTag<boolean>(item, DRAKI_MDX_BR_SYMBOL) === true;
    out.push(item);
  }
  return out;
}

function isInlineRichChild(item: unknown): boolean {
  if (typeof item === "string" || typeof item === "number") return true;
  if (isBinding(item)) return true;
  if (isHNode(item) && item.tag === "Span") return true;
  // MDX component nodes (Callout, custom widgets) are block children.
  // Pushing them into <RichText> drops or rejects them; flush the inline
  // buffer and render them beside the surrounding text instead.
  return false;
}

function isWhitespaceOnly(item: unknown): boolean {
  return typeof item === "string" && item.trim().length === 0;
}

/**
 * Trims only leading/trailing pure-whitespace strings around an item list while
 * keeping interior spaces (such as `" "` between `**Bold**` and `*Italic*` in tight lists).
 */
function trimBoundaryWhitespaceItems(items: readonly unknown[]): unknown[] {
  let start = 0;
  let end = items.length;
  while (start < end && isWhitespaceOnly(items[start])) start++;
  while (end > start && isWhitespaceOnly(items[end - 1])) end--;
  return start === 0 && end === items.length ? (items as unknown[]) : items.slice(start, end);
}

/**
 * Renders mixed inline (`string` / binding / `<Span>`) and block widget children safely.
 * Pure inline runs become a single `<RichText>`, while block widgets (e.g. `<Image>`, `<Button>`,
 * nested `<ul>`/`<ol>`/`<blockquote>`/`<CodeBlock>`) render directly inside a `<Column>` without
 * violating `<RichText>` child invariants.
 */
function renderMixedInlineOrBlock(
  rawChildren: unknown,
  textClass: string,
  extraRichProps?: { alignX?: "start" | "center" | "end" },
): DrakiElement {
  const alignStyle = extraRichProps?.alignX ? { textAlign: extraRichProps.alignX } : undefined;
  const flat = trimBoundaryWhitespaceItems(
    normalizeHardBreakNeighbors(flattenRawChildren(rawChildren)),
  );
  if (flat.length === 0) {
    return (
      <RichText class={`w-full ${textClass}`.trim()} style={alignStyle}>
        {" "}
      </RichText>
    );
  }

  const allInline = flat.every(isInlineRichChild);
  if (allInline) {
    return (
      <RichText class={`w-full ${textClass}`.trim()} style={alignStyle}>
        {flat as DrakiChild}
      </RichText>
    );
  }

  const blocks: DrakiElement[] = [];
  let inlineBuf: unknown[] = [];

  const flushInline = () => {
    const trimmedInline = trimBoundaryWhitespaceItems(inlineBuf);
    inlineBuf = [];
    if (trimmedInline.length === 0) return;
    blocks.push(
      <RichText class={`w-full ${textClass}`.trim()} style={alignStyle}>
        {trimmedInline as DrakiChild}
      </RichText>,
    );
  };

  for (const item of flat) {
    if (isInlineRichChild(item)) {
      inlineBuf.push(item);
    } else {
      flushInline();
      blocks.push(item as DrakiElement);
    }
  }
  flushInline();

  if (blocks.length === 0) {
    return (
      <RichText class={`w-full ${textClass}`.trim()} style={alignStyle}>
        {" "}
      </RichText>
    );
  }
  if (blocks.length === 1) return blocks[0]!;
  return <Column class="w-full gap-2">{blocks}</Column>;
}

/**
 * Ensures block containers (`wrapper`, `blockquote`) keep block children untouched while
 * safely wrapping any stray inline text, bindings, or `<Span>` runs in `<RichText>`.
 */
function normalizeBlockContainerChildren(
  rawChildren: unknown,
  inlineTextClass: string,
): DrakiElement[] {
  const flat = normalizeHardBreakNeighbors(flattenRawChildren(rawChildren));
  const blocks: DrakiElement[] = [];
  let inlineBuf: unknown[] = [];

  const flushInline = () => {
    const trimmedInline = trimBoundaryWhitespaceItems(inlineBuf);
    inlineBuf = [];
    if (trimmedInline.length === 0) return;
    blocks.push(
      <RichText class={`w-full ${inlineTextClass}`.trim()}>
        {trimmedInline as DrakiChild}
      </RichText>,
    );
  };

  for (const item of flat) {
    if (isInlineRichChild(item)) {
      if (inlineBuf.length === 0 && isWhitespaceOnly(item)) continue;
      inlineBuf.push(item);
    } else {
      flushInline();
      blocks.push(item as DrakiElement);
    }
  }
  flushInline();
  return blocks;
}

function parseCellAlign(props: Record<string, unknown>): "start" | "center" | "end" | undefined {
  let raw: string | undefined;
  const rawStyle = props.style;
  if (typeof rawStyle === "string") {
    const match = /text-align\s*:\s*([a-zA-Z-]+)/i.exec(rawStyle);
    raw = match?.[1]?.toLowerCase();
  } else if (rawStyle && typeof rawStyle === "object") {
    const ta = (rawStyle as { textAlign?: unknown }).textAlign;
    if (typeof ta === "string") raw = ta.trim().toLowerCase();
  }
  if (!raw && typeof props.align === "string") {
    raw = props.align.trim().toLowerCase();
  }
  if (raw === "center") return "center";
  if (raw === "right" || raw === "end") return "end";
  if (raw === "left" || raw === "start") return "start";
  return undefined;
}

function renderListItemRow(
  marker: DrakiElement,
  contentChildren: unknown[],
  t: ResolvedProseTokens,
  key?: number,
): DrakiElement {
  const trimmed = trimBoundaryWhitespaceItems(contentChildren);
  const body = renderMixedInlineOrBlock(trimmed, t.bodyText);
  return (
    <Row key={key} class="w-full gap-2.5 items-start">
      {marker}
      <Column class="flex-1 gap-1.5">{body}</Column>
    </Row>
  );
}

function buildTaskMarker(checked: boolean, palette: ProseColor): DrakiElement {
  return (
    <Container class="pt-1">
      {checked ? (
        <Container class="w-4 h-4 rounded bg-blue-600 dark:bg-blue-500 justify-center content-center">
          <Text class="text-xs font-bold text-white">✓</Text>
        </Container>
      ) : (
        <Container
          class={`w-4 h-4 rounded border border-${palette}-300 dark:border-${palette}-600 bg-white dark:bg-${palette}-900`}
        />
      )}
    </Container>
  );
}

function buildFallbackTableCell(
  content: unknown,
  textClass: string,
  key?: number,
): DrakiElement {
  return tagObject(
    <Container key={key} class="flex-1 px-3 py-2.5">
      {renderMixedInlineOrBlock(content, textClass)}
    </Container>,
    DRAKI_MDX_TABLE_CELL_SYMBOL,
    true,
  );
}

function buildTableRowFromCells(cells: unknown[], t: ResolvedProseTokens, key?: number): DrakiElement {
  const safeCells =
    cells.length > 0 ? cells : [buildFallbackTableCell(" ", t.bodyText)];
  return tagObject(
    <Row key={key} class="w-full items-center">
      {safeCells as DrakiChild}
    </Row>,
    DRAKI_MDX_TABLE_ROW_SYMBOL,
    { cells: safeCells } satisfies MdxTableRowPayload,
  );
}

/**
 * Normalizes arbitrary/malformed children inside `<tr>`: keeps `<Th>`/`<Td>` cells as-is
 * and wraps any stray text or non-cell nodes into fallback cells so `<Row>` never crashes.
 */
function normalizeRowCells(rawChildren: unknown, t: ResolvedProseTokens): unknown[] {
  const flat = flattenRawChildren(rawChildren);
  const cells: unknown[] = [];
  let strayBuf: unknown[] = [];

  const flushStray = () => {
    const trimmed = trimBoundaryWhitespaceItems(strayBuf);
    strayBuf = [];
    if (trimmed.length === 0) return;
    cells.push(buildFallbackTableCell(trimmed, t.bodyText));
  };

  for (const item of flat) {
    if (readTag<boolean>(item, DRAKI_MDX_TABLE_CELL_SYMBOL) === true) {
      flushStray();
      cells.push(item);
    } else if (isInlineRichChild(item)) {
      if (strayBuf.length === 0 && isWhitespaceOnly(item)) continue;
      strayBuf.push(item);
    } else {
      flushStray();
      cells.push(buildFallbackTableCell(item, t.bodyText));
    }
  }
  flushStray();
  return cells;
}

/**
 * Normalizes arbitrary/malformed children inside `<thead>`, `<tbody>`, or `<tfoot>`:
 * keeps `<tr>` rows and wraps any orphan `<td>`/`<th>` cells or stray text into a fallback `<tr>`.
 */
function normalizeSectionRows(rawChildren: unknown, t: ResolvedProseTokens): unknown[] {
  const flat = flattenRawChildren(rawChildren);
  const rows: unknown[] = [];
  let orphanItems: unknown[] = [];

  const flushOrphans = () => {
    const orphanCells = normalizeRowCells(orphanItems, t);
    orphanItems = [];
    if (orphanCells.length === 0) return;
    rows.push(buildTableRowFromCells(orphanCells, t));
  };

  for (const item of flat) {
    if (readTag<MdxTableRowPayload>(item, DRAKI_MDX_TABLE_ROW_SYMBOL) !== undefined) {
      flushOrphans();
      rows.push(item);
    } else if (isWhitespaceOnly(item) && orphanItems.length === 0) {
      continue;
    } else {
      orphanItems.push(item);
    }
  }
  flushOrphans();
  return rows;
}

function padRowToColumnCount(
  rowNode: unknown,
  targetCols: number,
  t: ResolvedProseTokens,
  rowKey?: number,
): unknown {
  const payload = readTag<MdxTableRowPayload>(rowNode, DRAKI_MDX_TABLE_ROW_SYMBOL);
  if (!payload) return rowNode;
  if (payload.cells.length >= targetCols && rowKey === undefined) return rowNode;
  const padded = payload.cells.slice();
  while (padded.length < targetCols) {
    padded.push(buildFallbackTableCell(" ", t.bodyText, padded.length));
  }
  return buildTableRowFromCells(padded, t, rowKey);
}

/**
 * Creates a complete Tailwind-Typography-inspired (`@tailwindcss/typography`) MDX component map
 * built exclusively on `@draki/core` primitives + compile-time Shiki `<CodeBlock>`.
 */
export function createProseComponents(
  options: ProseOptions = {},
  overrides: MdxComponents = {},
): MdxComponents {
  const t = resolveProseTokens(options);

  const heading =
    (cls: string, ptClass: string, bottomDivider = false): MdxComponentFn =>
    ({ children }: { children?: DrakiChild }) => {
      const inner = renderMixedInlineOrBlock(children, cls);
      if (bottomDivider) {
        return (
          <Container
            class={`w-full ${ptClass} pb-2 border-b border-${t.palette}-200 dark:border-${t.palette}-800`}
          >
            {inner}
          </Container>
        );
      }
      return <Container class={`w-full ${ptClass}`}>{inner}</Container>;
    };

  const renderBodyLikeSection = (
    kind: "tbody" | "tfoot",
    rawChildren: unknown,
  ): DrakiElement => {
    const rows = normalizeSectionRows(rawChildren, t);
    const wrappedRows = rows.map((row, idx) =>
      idx < rows.length - 1 ? (
        <Container key={idx} class={`w-full ${t.tableRowBorder}`}>
          {row as DrakiChild}
        </Container>
      ) : (
        <Container key={idx} class="w-full">
          {row as DrakiChild}
        </Container>
      ),
    );
    const node = <Column class="w-full">{wrappedRows}</Column>;
    return tagObject(node, DRAKI_MDX_TABLE_SECTION_SYMBOL, {
      kind,
      rows,
    } satisfies MdxTableSectionPayload);
  };

  const components: MdxComponents = {
    wrapper: ({ children }: { children?: DrakiChild }) => {
      const blocks = normalizeBlockContainerChildren(children, t.bodyText);
      return (
        <Column class={`w-full ${t.maxWidth} ${t.rootGap}`}>
          {blocks as DrakiChild}
        </Column>
      );
    },

    h1: heading(t.h1, "pt-1"),
    h2: heading(t.h2, "pt-4", true),
    h3: heading(t.h3, "pt-3"),
    h4: heading(t.h4, "pt-2"),
    h5: heading(t.h5, "pt-1"),
    h6: heading(t.h6, "pt-1"),

    p: ({ children }: { children?: DrakiChild }) =>
      renderMixedInlineOrBlock(children, t.bodyText),

    strong: ({ children }: { children?: DrakiChild }) => (
      <Span class={`font-bold ${t.headingColor}`}>
        {normalizeHardBreakNeighbors(flattenRawChildren(children)) as DrakiChild}
      </Span>
    ),

    em: ({ children }: { children?: DrakiChild }) => (
      <Span class="italic">
        {normalizeHardBreakNeighbors(flattenRawChildren(children)) as DrakiChild}
      </Span>
    ),

    del: ({ children }: { children?: DrakiChild }) => (
      <Span class={`line-through ${t.mutedText}`}>
        {normalizeHardBreakNeighbors(flattenRawChildren(children)) as DrakiChild}
      </Span>
    ),

    a: ({ href, children }: { href?: string; children?: DrakiChild }) => {
      const cleanHref = typeof href === "string" ? href.trim() : "";
      const isExternal =
        cleanHref.startsWith("http://") ||
        cleanHref.startsWith("https://") ||
        cleanHref.startsWith("mailto:");
      return (
        <Span
          class={`underline ${t.linkText}`}
          href={!isExternal && cleanHref.length > 0 ? cleanHref : undefined}
          onClick={isExternal ? opener.openUrl(cleanHref) : undefined}
        >
          {normalizeHardBreakNeighbors(flattenRawChildren(children)) as DrakiChild}
        </Span>
      );
    },

    br: () => tagObject(<Span>{"\n"}</Span>, DRAKI_MDX_BR_SYMBOL, true),

    code: (props: {
      class?: string;
      className?: string;
      children?: DrakiChild;
      "data-code-meta"?: string;
      "data-code-lang"?: string;
    }) => {
      const lang =
        props["data-code-lang"] ??
        extractLanguageFromClassName(props.className ?? props.class);
      const rawCode = extractPlainText(props.children);
      const meta = props["data-code-meta"];
      const inlineSpan = (
        <Span class={t.inlineCode} style={{ padding: "1px 5px", borderRadius: 4 }}>
          {props.children}
        </Span>
      );
      return tagObject(inlineSpan, DRAKI_MDX_CODE_SYMBOL, {
        rawCode,
        lang,
        ...(meta ? { meta } : {}),
      } satisfies MdxCodePayload);
    },

    pre: ({ children }: { children?: DrakiChild }) => {
      const flat = flattenRawChildren(children).filter((c) => !isWhitespaceOnly(c));
      const first = flat[0];
      const payload = readTag<MdxCodePayload>(first, DRAKI_MDX_CODE_SYMBOL);
      const rawCode = payload ? payload.rawCode : extractPlainText(flat);
      const lang = payload?.lang;
      const parsedMeta = parseCodeMeta(payload?.meta);

      return (
        <CodeBlock
          code={rawCode}
          lang={lang}
          title={parsedMeta.title}
          themes={t.shiki}
          copyable={t.copyableCode}
          showLineNumbers={parsedMeta.showLineNumbers ?? t.showLineNumbers}
          textSizeClass={t.codeTextSize}
          palette={t.palette}
        />
      );
    },

    blockquote: ({ children }: { children?: DrakiChild }) => {
      const blocks = normalizeBlockContainerChildren(children, t.blockquoteText);
      const safeBlocks =
        blocks.length > 0
          ? blocks
          : [
              <RichText class={`w-full ${t.blockquoteText}`.trim()}>
                {" "}
              </RichText>,
            ];
      return (
        <Container class={t.blockquote}>
          <Column class="w-full gap-2">{safeBlocks as DrakiChild}</Column>
        </Container>
      );
    },

    hr: () => (
      <Container class={`w-full ${t.hrPadding}`}>
        <Divider />
      </Container>
    ),

    input: ({ type, checked }: { type?: string; checked?: boolean }) => {
      if (type === "checkbox") {
        const node = buildTaskMarker(Boolean(checked), t.palette);
        return tagObject(node, DRAKI_MDX_CHECKBOX_SYMBOL, {
          checked: Boolean(checked),
        } satisfies MdxCheckboxPayload);
      }
      return <Container />;
    },

    li: ({ children }: { children?: DrakiChild }) => {
      const flat = flattenRawChildren(children);
      let checked: boolean | undefined;
      const rest: unknown[] = [];

      for (const item of flat) {
        const cb = readTag<MdxCheckboxPayload>(item, DRAKI_MDX_CHECKBOX_SYMBOL);
        if (cb !== undefined && checked === undefined) {
          checked = cb.checked;
          continue;
        }
        rest.push(item);
      }

      // Trim a single leading space left right after a GFM `[x] ` checkbox.
      if (checked !== undefined && typeof rest[0] === "string") {
        rest[0] = rest[0].replace(/^\s+/, "");
      }

      const defaultMarker =
        checked !== undefined ? (
          buildTaskMarker(checked, t.palette)
        ) : (
          <Text class={`${t.bodyText} ${t.bulletColor} font-bold`}>•</Text>
        );
      const row = renderListItemRow(defaultMarker, rest, t);
      return tagObject(row, DRAKI_MDX_LI_SYMBOL, {
        children: rest,
        checked,
      } satisfies MdxListItemPayload);
    },

    ul: ({ children }: { children?: DrakiChild }) => {
      const flat = flattenRawChildren(children).filter((c) => !isWhitespaceOnly(c));
      const normalized = flat.map((child, idx) => {
        if (readTag<MdxListItemPayload>(child, DRAKI_MDX_LI_SYMBOL) !== undefined) {
          return child;
        }
        if (isInlineRichChild(child)) {
          const marker = <Text class={`${t.bodyText} ${t.bulletColor} font-bold`}>•</Text>;
          return renderListItemRow(marker, [child], t, idx);
        }
        return child;
      });
      return (
        <Column class={`w-full ${t.listIndent} ${t.listGap}`}>
          {normalized as DrakiChild}
        </Column>
      );
    },

    ol: ({ start = 1, children }: { start?: number; children?: DrakiChild }) => {
      const flat = flattenRawChildren(children).filter((c) => !isWhitespaceOnly(c));
      let index = typeof start === "number" && Number.isFinite(start) ? start : 1;
      const items = flat.map((child, idx) => {
        const meta = readTag<MdxListItemPayload>(child, DRAKI_MDX_LI_SYMBOL);
        if (!meta) {
          if (isInlineRichChild(child)) {
            const num = index++;
            const numMarker = (
              <Text class={`${t.bodyText} ${t.mutedText} font-medium`}>{`${num}.`}</Text>
            );
            return renderListItemRow(numMarker, [child], t, idx);
          }
          return child;
        }
        const num = index++;
        const numText = (
          <Text class={`${t.bodyText} ${t.mutedText} font-medium`}>{`${num}.`}</Text>
        );
        const marker =
          meta.checked !== undefined ? (
            <Row class="gap-1.5 items-start">
              {numText}
              {buildTaskMarker(meta.checked, t.palette)}
            </Row>
          ) : (
            numText
          );
        return renderListItemRow(marker, meta.children, t, idx);
      });
      return (
        <Column class={`w-full ${t.listIndent} ${t.listGap}`}>
          {items as DrakiChild}
        </Column>
      );
    },

    img: ({ src, alt }: { src?: string; alt?: string }) => {
      if (!src || src.startsWith("http://") || src.startsWith("https://")) {
        const label = alt && src ? `${alt} (${src})` : alt || src || "[image]";
        return (
          <Container class={`w-full px-3 py-2 rounded-lg ${t.tableBorder}`}>
            <Text class={`text-sm ${t.mutedText}`}>{label}</Text>
          </Container>
        );
      }
      return (
        <Container class="w-full py-2">
          <Image src={src} contentFit="contain" />
        </Container>
      );
    },

    th: (props: {
      children?: DrakiChild;
      style?: { textAlign?: string } | string;
      align?: string;
    }) => {
      const align = parseCellAlign(props as Record<string, unknown>);
      const alignItems =
        align === "center" ? "items-center" : align === "end" ? "items-end" : "";
      const node = (
        <Container class={`flex-1 px-3 py-2.5 ${alignItems}`.trim()}>
          {renderMixedInlineOrBlock(
            props.children,
            `${t.codeTextSize} font-semibold ${t.headingColor}`,
            { alignX: align },
          )}
        </Container>
      );
      return tagObject(node, DRAKI_MDX_TABLE_CELL_SYMBOL, true);
    },

    td: (props: {
      children?: DrakiChild;
      style?: { textAlign?: string } | string;
      align?: string;
    }) => {
      const align = parseCellAlign(props as Record<string, unknown>);
      const alignItems =
        align === "center" ? "items-center" : align === "end" ? "items-end" : "";
      const node = (
        <Container class={`flex-1 px-3 py-2.5 ${alignItems}`.trim()}>
          {renderMixedInlineOrBlock(props.children, t.bodyText, { alignX: align })}
        </Container>
      );
      return tagObject(node, DRAKI_MDX_TABLE_CELL_SYMBOL, true);
    },

    tr: ({ children }: { children?: DrakiChild }) => {
      const cells = normalizeRowCells(children, t);
      return buildTableRowFromCells(cells, t);
    },

    thead: ({ children }: { children?: DrakiChild }) => {
      const rows = normalizeSectionRows(children, t);
      const node = (
        <Container class={`w-full ${t.tableHeaderBg} ${t.tableRowBorder}`}>
          <Column class="w-full">{rows as DrakiChild}</Column>
        </Container>
      );
      return tagObject(node, DRAKI_MDX_TABLE_SECTION_SYMBOL, {
        kind: "thead",
        rows,
      } satisfies MdxTableSectionPayload);
    },

    tbody: ({ children }: { children?: DrakiChild }) =>
      renderBodyLikeSection("tbody", children),

    tfoot: ({ children }: { children?: DrakiChild }) =>
      renderBodyLikeSection("tfoot", children),

    table: ({ children }: { children?: DrakiChild }) => {
      const flat = flattenRawChildren(children);
      const normalizedEntries: Array<
        | { kind: "section"; payload: MdxTableSectionPayload }
        | { kind: "row"; row: unknown }
      > = [];
      let orphanBuf: unknown[] = [];

      const flushTableOrphans = () => {
        const orphanRows = normalizeSectionRows(orphanBuf, t);
        orphanBuf = [];
        for (const r of orphanRows) {
          normalizedEntries.push({ kind: "row", row: r });
        }
      };

      for (const child of flat) {
        const sec = readTag<MdxTableSectionPayload>(child, DRAKI_MDX_TABLE_SECTION_SYMBOL);
        if (sec !== undefined) {
          flushTableOrphans();
          if (sec.rows.length > 0) {
            normalizedEntries.push({ kind: "section", payload: sec });
          }
          continue;
        }
        if (readTag<MdxTableRowPayload>(child, DRAKI_MDX_TABLE_ROW_SYMBOL) !== undefined) {
          flushTableOrphans();
          normalizedEntries.push({ kind: "row", row: child });
          continue;
        }
        if (isWhitespaceOnly(child) && orphanBuf.length === 0) {
          continue;
        }
        orphanBuf.push(child);
      }
      flushTableOrphans();

      // Determine uniform column width count so ragged malformed rows align cleanly.
      let maxCols = 1;
      for (const entry of normalizedEntries) {
        if (entry.kind === "section") {
          for (const r of entry.payload.rows) {
            const rp = readTag<MdxTableRowPayload>(r, DRAKI_MDX_TABLE_ROW_SYMBOL);
            if (rp && rp.cells.length > maxCols) maxCols = rp.cells.length;
          }
        } else {
          const rp = readTag<MdxTableRowPayload>(entry.row, DRAKI_MDX_TABLE_ROW_SYMBOL);
          if (rp && rp.cells.length > maxCols) maxCols = rp.cells.length;
        }
      }

      if (normalizedEntries.length === 0) {
        return (
          <Container class={`w-full rounded-xl overflow-hidden ${t.tableBorder}`}>
            <Column class="w-full">
              {buildTableRowFromCells([buildFallbackTableCell(" ", t.bodyText)], t)}
            </Column>
          </Container>
        );
      }

      const renderedSections = normalizedEntries.map((entry, idx) => {
        const isLast = idx === normalizedEntries.length - 1;
        if (entry.kind === "section") {
          const paddedRows = entry.payload.rows.map((r, rIdx) =>
            padRowToColumnCount(r, maxCols, t, rIdx),
          );
          if (entry.payload.kind === "thead") {
            return (
              <Container
                key={idx}
                class={`w-full ${t.tableHeaderBg} ${isLast ? "" : t.tableRowBorder}`.trim()}
              >
                <Column class="w-full">{paddedRows as DrakiChild}</Column>
              </Container>
            );
          }
          const wrappedRows = paddedRows.map((row, rIdx) => {
            const needsBorder = rIdx < paddedRows.length - 1 || !isLast;
            return (
              <Container
                key={rIdx}
                class={needsBorder ? `w-full ${t.tableRowBorder}` : "w-full"}
              >
                {row as DrakiChild}
              </Container>
            );
          });
          return (
            <Column key={idx} class="w-full">
              {wrappedRows}
            </Column>
          );
        }

        const paddedRow = padRowToColumnCount(entry.row, maxCols, t);
        return (
          <Container key={idx} class={isLast ? "w-full" : `w-full ${t.tableRowBorder}`}>
            {paddedRow as DrakiChild}
          </Container>
        );
      });

      return (
        <Container class={`w-full rounded-xl overflow-hidden ${t.tableBorder}`}>
          <Column class="w-full">{renderedSections as DrakiChild}</Column>
        </Container>
      );
    },
  };

  for (const fn of Object.values(components)) {
    if (typeof fn === "function") markMdxEager(fn);
  }

  return { ...components, ...overrides };
}

/** Concise Tailwind-Typography-style shorthand for `createProseComponents`. */
export function prose(
  sizeOrOptions?: ProseOptions["size"] | ProseOptions,
  overrides?: MdxComponents,
): MdxComponents {
  if (typeof sizeOrOptions === "string") {
    return createProseComponents({ size: sizeOrOptions }, overrides);
  }
  return createProseComponents(sizeOrOptions, overrides);
}

export interface ProseProps extends ProseOptions {
  /**
   * Imported MDX component function (`import Guide from "./guide.mdx"; <Prose content={Guide} size="lg" />`).
   * Passes scoped Tailwind Typography components directly into the MDX document before eager JSX evaluation.
   */
  content?: (props: { components?: MdxComponents }) => DrakiElement;
  /** Optional custom MDX component overrides (e.g. `{ Callout, h1: CustomH1 }`). */
  components?: MdxComponents;
  /** Additional container classes (e.g. `"p-6"`). */
  class?: string;
  className?: string;
  children?: DrakiChild | ((components: MdxComponents) => DrakiElement);
}

/**
 * Tailwind-Typography-inspired `<Prose>` wrapper for MDX documents.
 *
 * - `<Prose size="lg" color="slate" content={Guide} />` injects the exact scale & color tokens into every MDX element.
 * - `<Prose size="lg">{(components) => <Guide components={components} />}</Prose>` works identically via render prop.
 * - `<Prose><Guide /></Prose>` also works cleanly using project default Prose tokens.
 */
export function Prose({
  size,
  color,
  maxWidth,
  shiki,
  copyableCode,
  showLineNumbers,
  content: Content,
  components,
  class: cls,
  className,
  children,
}: ProseProps): DrakiElement {
  const globalCfg = getMdxConfig();
  const opts: ProseOptions = {
    ...globalCfg.prose,
    ...(size ? { size } : {}),
    ...(color ? { color } : {}),
    ...(maxWidth !== undefined ? { maxWidth } : {}),
    ...(shiki ? { shiki } : {}),
    ...(copyableCode !== undefined ? { copyableCode } : {}),
    ...(showLineNumbers !== undefined ? { showLineNumbers } : {}),
  };
  const resolved = resolveProseTokens(opts);
  const proseMap = createProseComponents(opts, {
    ...globalCfg.components,
    ...(components ?? {}),
  });
  const extraClass = [cls, className].filter(Boolean).join(" ");

  let body: DrakiChild;
  if (Content) {
    body = withMDXComponents(proseMap, () => Content({ components: proseMap })) as DrakiChild;
  } else if (typeof children === "function") {
    body = withMDXComponents(proseMap, () => children(proseMap)) as DrakiChild;
  } else {
    body = withMDXComponents(proseMap, () => children) as DrakiChild;
  }

  return (
    <mdxComponentsContext.Provider value={proseMap}>
      <Container class={`w-full ${resolved.maxWidth} ${extraClass}`.trim()}>
        <Column class={`w-full ${resolved.rootGap}`}>{body}</Column>
      </Container>
    </mdxComponentsContext.Provider>
  );
}
