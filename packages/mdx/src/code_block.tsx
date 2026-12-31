/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Button,
  Column,
  Container,
  RichText,
  Row,
  Spacer,
  Span,
  Text,
  clipboard,
  type DrakiElement,
} from "@draki/core";
import {
  highlightCodeSync,
  type HighlightedToken,
  type ShikiThemeConfig,
} from "./shiki.ts";

export interface CodeBlockProps {
  /** Raw source code to highlight at compile time via Shiki. */
  code: string;
  /** Optional language identifier (e.g. `"rust"`, `"tsx"`, `"ts"`, `"bash"`). */
  lang?: string;
  /** Optional filename / title displayed in the code block header bar. */
  title?: string;
  /** Override dual-theme Shiki themes for this code block. */
  themes?: ShikiThemeConfig;
  /** Show a native clipboard Copy button in the header (default: `true`). */
  copyable?: boolean;
  /** Display 1-based line numbers on the left (default: `false`). */
  showLineNumbers?: boolean;
  /** Tailwind font-size utility for code content (default: `"text-sm"`). */
  textSizeClass?: string;
}

function normalizeHexForClass(hex?: string): string | undefined {
  if (!hex) return undefined;
  const clean = hex.trim();
  if (/^#[0-9a-fA-F]{3}$/.test(clean) || /^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/.test(clean)) {
    return clean;
  }
  return undefined;
}

function buildTokenSpan(tok: HighlightedToken, key: number): DrakiElement {
  const light = normalizeHexForClass(tok.lightColor);
  const dark = normalizeHexForClass(tok.darkColor);
  const classes: string[] = [];
  if (light) classes.push(`text-[${light}]`);
  if (dark && dark !== light) classes.push(`dark:text-[${dark}]`);
  if (tok.bold) classes.push("font-bold");
  if (tok.italic) classes.push("italic");
  if (tok.underline) classes.push("underline");
  if (tok.strikethrough) classes.push("line-through");

  return (
    <Span
      key={key}
      class={classes.length > 0 ? classes.join(" ") : undefined}
    >
      {tok.text}
    </Span>
  );
}

function buildHighlightedLineSpans(
  lines: HighlightedToken[][],
  textSizeClass: string,
  showLineNumbers: boolean,
  fgClass: string,
): DrakiElement {
  if (showLineNumbers) {
    const gutterWidth = Math.max(24, String(lines.length).length * 10 + 8);
    return (
      <Column class="w-full gap-0.5">
        {lines.map((line, idx) => (
          <Row key={idx} class="w-full gap-3 items-start">
            <Text
              style={{ width: gutterWidth }}
              class={`font-mono ${textSizeClass} leading-relaxed text-right text-neutral-400 dark:text-neutral-600`}
            >
              {String(idx + 1)}
            </Text>
            <RichText
              class={`w-full font-mono ${textSizeClass} leading-relaxed ${fgClass}`}
            >
              {line.length > 0
                ? line.map((tok, tIdx) => buildTokenSpan(tok, tIdx))
                : " "}
            </RichText>
          </Row>
        ))}
      </Column>
    );
  }

  const allChildren: Array<DrakiElement | string> = [];
  let spanKey = 0;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    for (const tok of line) {
      allChildren.push(buildTokenSpan(tok, spanKey++));
    }
    if (i < lines.length - 1) {
      allChildren.push("\n");
    }
  }

  return (
    <RichText class={`w-full font-mono ${textSizeClass} leading-relaxed ${fgClass}`}>
      {allChildren.length > 0 ? allChildren : " "}
    </RichText>
  );
}

/**
 * Compile-time Shiki syntax-highlighted code block component.
 * Compiles every syntax token into static dual-theme `<RichText>` + `<Span>` IR nodes
 * with zero runtime syntax-highlighting cost on both Iced and GPUI.
 */
export function CodeBlock({
  code,
  lang,
  title,
  themes,
  copyable = true,
  showLineNumbers = false,
  textSizeClass = "text-sm",
}: CodeBlockProps): DrakiElement {
  const trimmedCode = code.replace(/\n$/, "");
  const highlighted = highlightCodeSync(trimmedCode, lang, themes);

  const lightBg = normalizeHexForClass(highlighted?.lightBg);
  const darkBg = normalizeHexForClass(highlighted?.darkBg);
  const lightFg = normalizeHexForClass(highlighted?.lightFg);
  const darkFg = normalizeHexForClass(highlighted?.darkFg);

  const bodyBgClass =
    lightBg && darkBg
      ? `bg-[${lightBg}] dark:bg-[${darkBg}]`
      : "bg-neutral-50 dark:bg-neutral-900";
  const fgClass =
    lightFg && darkFg
      ? `text-[${lightFg}] dark:text-[${darkFg}]`
      : "text-neutral-800 dark:text-neutral-200";

  const displayLabel = title ?? (lang ? lang.toLowerCase() : undefined);
  const showHeader = Boolean(displayLabel || copyable);

  const codeBody = highlighted ? (
    buildHighlightedLineSpans(highlighted.lines, textSizeClass, showLineNumbers, fgClass)
  ) : (
    <RichText class={`w-full font-mono ${textSizeClass} leading-relaxed ${fgClass}`}>
      {trimmedCode.length > 0 ? trimmedCode : " "}
    </RichText>
  );

  return (
    <Container
      class={`w-full rounded-xl border border-neutral-200 dark:border-neutral-800 overflow-hidden ${bodyBgClass}`}
    >
      <Column class="w-full">
        {showHeader ? (
          <Container class="w-full px-4 py-2 bg-neutral-100/80 dark:bg-neutral-900/90 border-b border-neutral-200 dark:border-neutral-800">
            <Row class="w-full items-center gap-2">
              {title ? (
                <Text class="font-mono text-xs font-medium text-neutral-700 dark:text-neutral-300">
                  {title}
                </Text>
              ) : null}
              {lang && title ? (
                <Container class="px-1.5 py-0.5 rounded bg-neutral-200/70 dark:bg-neutral-800">
                  <Text class="font-mono text-xs text-neutral-600 dark:text-neutral-400">
                    {lang.toLowerCase()}
                  </Text>
                </Container>
              ) : lang ? (
                <Text class="font-mono text-xs font-medium text-neutral-500 dark:text-neutral-400">
                  {lang.toLowerCase()}
                </Text>
              ) : null}
              <Spacer />
              {copyable ? (
                <Button
                  onClick={clipboard.write(trimmedCode)}
                  class="px-2 py-1 rounded-md text-xs font-medium text-neutral-600 dark:text-neutral-300 bg-white dark:bg-neutral-800 border border-neutral-200 dark:border-neutral-700 hover:bg-neutral-50 dark:hover:bg-neutral-700"
                >
                  Copy
                </Button>
              ) : null}
            </Row>
          </Container>
        ) : null}
        <Container class="w-full px-4 py-3.5">{codeBody}</Container>
      </Column>
    </Container>
  );
}
