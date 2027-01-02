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
import type { ProseColor } from "./prose_theme.ts";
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
  /** Neutral color palette for chrome borders, header bar, and line numbers (default: `"neutral"`). */
  palette?: ProseColor;
}

function normalizeHexForClass(hex?: string): string | undefined {
  if (!hex) return undefined;
  const clean = hex.trim();
  if (
    /^#[0-9a-fA-F]{3,4}$/.test(clean) ||
    /^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/.test(clean)
  ) {
    return clean;
  }
  return undefined;
}

interface StyledTokenRun {
  kind: "span";
  classes: string;
  text: string;
  canAbsorbWs: boolean;
}

type CoalescedPiece = { kind: "plain"; text: string } | StyledTokenRun;

function classifyShikiToken(
  tok: HighlightedToken,
  normLightFg: string | undefined,
  normDarkFg: string | undefined,
): { classes: string; canAbsorbWs: boolean } | null {
  const hasDecor = Boolean(tok.bold || tok.italic || tok.underline || tok.strikethrough);
  const hasLineDecor = Boolean(tok.underline || tok.strikethrough);
  if (tok.text.trim().length === 0 && !hasLineDecor) {
    return null;
  }

  const light = normalizeHexForClass(tok.lightColor);
  const dark = normalizeHexForClass(tok.darkColor);
  const effLight = light?.toLowerCase();
  const effDark = (dark ?? light)?.toLowerCase();
  const isDefaultFg =
    !hasDecor &&
    effLight !== undefined &&
    effLight === normLightFg &&
    effDark === (normDarkFg ?? normLightFg);
  if (isDefaultFg) {
    return null;
  }

  const classes: string[] = [];
  if (light) classes.push(`text-[${light}]`);
  if (dark && dark !== light) classes.push(`dark:text-[${dark}]`);
  if (tok.bold) classes.push("font-bold");
  if (tok.italic) classes.push("italic");
  if (tok.underline) classes.push("underline");
  if (tok.strikethrough) classes.push("line-through");
  if (classes.length === 0) return null;

  return {
    classes: classes.join(" "),
    canAbsorbWs: !hasLineDecor,
  };
}

function coalesceTokenStream(
  tokens: ReadonlyArray<HighlightedToken | string>,
  normLightFg: string | undefined,
  normDarkFg: string | undefined,
): Array<DrakiElement | string> {
  const pieces: CoalescedPiece[] = [];
  const pushPlain = (txt: string) => {
    if (txt.length === 0) return;
    const prev = pieces[pieces.length - 1];
    if (prev && prev.kind === "plain") {
      prev.text += txt;
    } else {
      pieces.push({ kind: "plain", text: txt });
    }
  };

  for (let i = 0; i < tokens.length; i++) {
    const entry = tokens[i]!;
    if (typeof entry === "string") {
      pushPlain(entry);
      continue;
    }
    if (entry.text.length === 0) continue;

    const styled = classifyShikiToken(entry, normLightFg, normDarkFg);
    if (!styled) {
      // Absorb pure whitespace between two identically styled non-underlined spans.
      const prev = pieces[pieces.length - 1];
      if (
        prev &&
        prev.kind === "span" &&
        prev.canAbsorbWs &&
        entry.text.trim().length === 0 &&
        i + 1 < tokens.length &&
        typeof tokens[i + 1] !== "string"
      ) {
        const nextStyled = classifyShikiToken(
          tokens[i + 1] as HighlightedToken,
          normLightFg,
          normDarkFg,
        );
        if (nextStyled && nextStyled.classes === prev.classes) {
          prev.text += entry.text;
          continue;
        }
      }
      pushPlain(entry.text);
      continue;
    }

    const prev = pieces[pieces.length - 1];
    if (prev && prev.kind === "span" && prev.classes === styled.classes) {
      prev.text += entry.text;
    } else {
      pieces.push({
        kind: "span",
        classes: styled.classes,
        text: entry.text,
        canAbsorbWs: styled.canAbsorbWs,
      });
    }
  }

  let spanKey = 0;
  return pieces.map((p) =>
    p.kind === "plain" ? (
      p.text
    ) : (
      <Span key={spanKey++} class={p.classes}>
        {p.text}
      </Span>
    ),
  );
}

function buildHighlightedLineSpans(
  lines: HighlightedToken[][],
  textSizeClass: string,
  showLineNumbers: boolean,
  fgClass: string,
  palette: ProseColor,
  normLightFg?: string,
  normDarkFg?: string,
): DrakiElement {
  if (showLineNumbers) {
    const gutterWidth = Math.max(24, String(lines.length).length * 10 + 8);
    return (
      <Column class="w-full gap-0.5">
        {lines.map((line, idx) => {
          const children = coalesceTokenStream(line, normLightFg, normDarkFg);
          return (
            <Row key={idx} class="w-full gap-3 items-start">
              <Text
                style={{ width: gutterWidth }}
                class={`font-mono ${textSizeClass} leading-relaxed text-right text-${palette}-400 dark:text-${palette}-600`}
              >
                {String(idx + 1)}
              </Text>
              <RichText
                class={`w-full font-mono ${textSizeClass} leading-relaxed ${fgClass}`}
              >
                {children.length > 0 ? children : " "}
              </RichText>
            </Row>
          );
        })}
      </Column>
    );
  }

  const flatStream: Array<HighlightedToken | string> = [];
  for (let i = 0; i < lines.length; i++) {
    for (const tok of lines[i]!) flatStream.push(tok);
    if (i < lines.length - 1) flatStream.push("\n");
  }
  const allChildren = coalesceTokenStream(flatStream, normLightFg, normDarkFg);

  return (
    <RichText class={`w-full font-mono ${textSizeClass} leading-relaxed ${fgClass}`}>
      {allChildren.length > 0 ? allChildren : " "}
    </RichText>
  );
}

function buildPlainCodeBody(
  code: string,
  textSizeClass: string,
  showLineNumbers: boolean,
  fgClass: string,
  palette: ProseColor,
): DrakiElement {
  if (showLineNumbers) {
    const rawLines = code.split("\n");
    const gutterWidth = Math.max(24, String(rawLines.length).length * 10 + 8);
    return (
      <Column class="w-full gap-0.5">
        {rawLines.map((line, idx) => (
          <Row key={idx} class="w-full gap-3 items-start">
            <Text
              style={{ width: gutterWidth }}
              class={`font-mono ${textSizeClass} leading-relaxed text-right text-${palette}-400 dark:text-${palette}-600`}
            >
              {String(idx + 1)}
            </Text>
            <RichText
              class={`w-full font-mono ${textSizeClass} leading-relaxed ${fgClass}`}
            >
              {line.length > 0 ? line : " "}
            </RichText>
          </Row>
        ))}
      </Column>
    );
  }

  return (
    <RichText class={`w-full font-mono ${textSizeClass} leading-relaxed ${fgClass}`}>
      {code.length > 0 ? code : " "}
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
  palette = "neutral",
}: CodeBlockProps): DrakiElement {
  const trimmedCode = code.replace(/\r\n/g, "\n").replace(/\n$/, "");
  const highlighted = highlightCodeSync(trimmedCode, lang, themes);

  const lightBg = normalizeHexForClass(highlighted?.lightBg);
  const darkBg = normalizeHexForClass(highlighted?.darkBg);
  const lightFg = normalizeHexForClass(highlighted?.lightFg);
  const darkFg = normalizeHexForClass(highlighted?.darkFg);

  const bodyBgClass = `${lightBg ? `bg-[${lightBg}]` : `bg-${palette}-50`} ${
    darkBg ? `dark:bg-[${darkBg}]` : `dark:bg-${palette}-900`
  }`;
  const fgClass = `${lightFg ? `text-[${lightFg}]` : `text-${palette}-800`} ${
    darkFg ? `dark:text-[${darkFg}]` : `dark:text-${palette}-200`
  }`;

  const displayLabel = title ?? (lang ? lang.toLowerCase() : undefined);
  const showHeader = Boolean(displayLabel || copyable);

  const codeBody = highlighted
    ? buildHighlightedLineSpans(
        highlighted.lines,
        textSizeClass,
        showLineNumbers,
        fgClass,
        palette,
        lightFg?.toLowerCase(),
        darkFg?.toLowerCase(),
      )
    : buildPlainCodeBody(trimmedCode, textSizeClass, showLineNumbers, fgClass, palette);

  return (
    <Container
      class={`w-full rounded-xl border border-${palette}-200 dark:border-${palette}-800 overflow-hidden ${bodyBgClass}`}
    >
      <Column class="w-full">
        {showHeader ? (
          <Container class={`w-full px-4 py-2 bg-${palette}-100/80 dark:bg-${palette}-900/90 border-b border-${palette}-200 dark:border-${palette}-800`}>
            <Row class="w-full items-center gap-2">
              {title ? (
                <Text class={`font-mono text-xs font-medium text-${palette}-700 dark:text-${palette}-300`}>
                  {title}
                </Text>
              ) : null}
              {lang && title ? (
                <Container class={`px-1.5 py-0.5 rounded bg-${palette}-200/70 dark:bg-${palette}-800`}>
                  <Text class={`font-mono text-xs text-${palette}-600 dark:text-${palette}-400`}>
                    {lang.toLowerCase()}
                  </Text>
                </Container>
              ) : lang ? (
                <Text class={`font-mono text-xs font-medium text-${palette}-500 dark:text-${palette}-400`}>
                  {lang.toLowerCase()}
                </Text>
              ) : null}
              <Spacer />
              {copyable ? (
                <Button
                  onClick={clipboard.write(trimmedCode)}
                  class={`px-2 py-1 rounded-md text-xs font-medium text-${palette}-600 dark:text-${palette}-300 bg-white dark:bg-${palette}-800 border border-${palette}-200 dark:border-${palette}-700 hover:bg-${palette}-50 dark:hover:bg-${palette}-700`}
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
