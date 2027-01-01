import type {
  CompiledStyleRule,
  CssDeclaration,
  CssRuleSelector,
  InteractionState,
  StylePlugin,
} from "../src/index.ts";

const MOCK_UTILITIES: Record<string, CssDeclaration[]> = {
  "w-full": [{ property: "width", value: "100%" }],
  "h-full": [{ property: "height", value: "100%" }],
  "min-w-0": [{ property: "min-width", value: "0px" }],
  "min-h-0": [{ property: "min-height", value: "0px" }],
  "flex-1": [{ property: "flex", value: "1 1 0%" }],
  "flex-none": [{ property: "flex", value: "none" }],
  "shrink-0": [{ property: "flex-shrink", value: "0" }],
  shrink: [{ property: "flex-shrink", value: "1" }],
  truncate: [
    { property: "overflow", value: "hidden", optional: true },
    { property: "text-overflow", value: "ellipsis" },
    { property: "white-space", value: "nowrap", optional: true },
  ],
  "size-4": [
    { property: "width", value: "16px" },
    { property: "height", value: "16px" },
  ],
  "w-5": [{ property: "width", value: "20px" }],
  "h-5": [{ property: "height", value: "20px" }],
  "w-9": [{ property: "width", value: "36px" }],
  "h-9": [{ property: "height", value: "36px" }],
  "h-[56px]": [{ property: "height", value: "56px" }],
  "p-2": [{ property: "padding", value: "8px" }],
  "p-3": [{ property: "padding", value: "12px" }],
  "p-4": [{ property: "padding", value: "16px" }],
  "p-6": [{ property: "padding", value: "24px" }],
  "p-8": [{ property: "padding", value: "32px" }],
  "gap-2": [{ property: "gap", value: "8px" }],
  "gap-3": [{ property: "gap", value: "12px" }],
  "gap-4": [{ property: "gap", value: "16px" }],
  "text-xs": [{ property: "font-size", value: "12px" }],
  "text-sm": [
    { property: "font-size", value: "14px" },
    { property: "line-height", value: "1.4286", optional: true },
  ],
  "text-base": [
    { property: "font-size", value: "16px" },
    { property: "line-height", value: "1.5", optional: true },
  ],
  "text-lg": [{ property: "font-size", value: "18px" }],
  "leading-6": [{ property: "line-height", value: "24px" }],
  "leading-8": [{ property: "line-height", value: "32px" }],
  "font-normal": [{ property: "font-weight", value: "400" }],
  "font-medium": [{ property: "font-weight", value: "500" }],
  "font-semibold": [{ property: "font-weight", value: "600" }],
  "font-bold": [{ property: "font-weight", value: "700" }],
  "font-mono": [{ property: "font-family", value: "ui-monospace, monospace" }],
  italic: [{ property: "font-style", value: "italic" }],
  underline: [{ property: "text-decoration-line", value: "underline" }],
  "line-through": [{ property: "text-decoration-line", value: "line-through" }],
  "bg-white": [{ property: "background-color", value: "#ffffff" }],
  "bg-transparent": [{ property: "background-color", value: "transparent" }],
  "bg-neutral-800": [{ property: "background-color", value: "#262626" }],
  "bg-neutral-900": [{ property: "background-color", value: "#171717" }],
  "bg-zinc-800": [{ property: "background-color", value: "#27272a" }],
  "bg-blue-500": [{ property: "background-color", value: "#3b82f6" }],
  "bg-blue-600": [{ property: "background-color", value: "#2563eb" }],
  "bg-blue-700": [{ property: "background-color", value: "#1d4ed8" }],
  "bg-emerald-600": [{ property: "background-color", value: "#059669" }],
  "border-indigo-500": [{ property: "border-color", value: "#6366f1" }],
  "text-white": [{ property: "color", value: "#ffffff" }],
  "text-blue-300": [{ property: "color", value: "#93c5fd" }],
  "text-blue-500": [{ property: "color", value: "#3b82f6" }],
  "text-emerald-500": [{ property: "color", value: "#10b981" }],
  "animate-spin": [{ property: "animation", value: "spin 1s linear infinite" }],
  "animate-pulse": [{ property: "animation", value: "pulse 2s infinite" }],
  "transition-all": [{ property: "transition-property", value: "all" }],
  "transition-colors": [{ property: "transition-property", value: "color, background-color" }],
  "transition-none": [{ property: "transition-property", value: "none" }],
  "duration-200": [{ property: "transition-duration", value: "200ms" }],
  "duration-300": [{ property: "transition-duration", value: "300ms" }],
  "ease-out": [{ property: "transition-timing-function", value: "ease-out" }],
};

const STATE_PREFIXES: Record<string, InteractionState> = {
  hover: "hovered",
  active: "pressed",
  disabled: "disabled",
};

function splitVariantPrefixes(token: string): string[] {
  const parts: string[] = [];
  let bracketDepth = 0;
  let start = 0;
  for (let i = 0; i < token.length; i++) {
    const ch = token[i];
    if (ch === "[") bracketDepth++;
    else if (ch === "]") bracketDepth = Math.max(0, bracketDepth - 1);
    else if (ch === ":" && bracketDepth === 0) {
      parts.push(token.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(token.slice(start));
  return parts;
}

/**
 * Minimal dependency-free mock `StylePlugin` used solely inside `@draki/core`'s unit tests
 * so `@draki/core` can verify the `StylePlugin` contract without depending on `@draki/tailwind`.
 */
export const mockStylePlugin: StylePlugin = {
  name: "mock-style-plugin",
  resolveTokens(tokens) {
    const rules: CompiledStyleRule[] = [];
    const unknownTokens: string[] = [];
    const seen = new Set<string>();

    for (const raw of tokens) {
      const token = raw.trim();
      if (!token || seen.has(token)) continue;
      seen.add(token);

      const parts = splitVariantPrefixes(token);
      const base = parts.pop()!;

      const selector: CssRuleSelector = {};
      let badVariant = false;
      for (const prefix of parts) {
        if (prefix === "dark") {
          if (selector.dark) badVariant = true;
          else selector.dark = true;
        } else if (prefix in STATE_PREFIXES) {
          const mapped = STATE_PREFIXES[prefix]!;
          if (selector.state && selector.state !== mapped) badVariant = true;
          else selector.state = mapped;
        } else {
          const dataMatch = /^data-\[([a-zA-Z0-9_-]+)(?:=([^\]]+))?\]$/.exec(prefix);
          if (dataMatch && selector.dataAttr === undefined) {
            selector.dataAttr = dataMatch[1]!;
            if (dataMatch[2] !== undefined) selector.dataValue = dataMatch[2];
          } else {
            badVariant = true;
          }
        }
      }

      if (badVariant) {
        unknownTokens.push(token);
        continue;
      }

      const fontMatch = /^font-\['([^']+)'\]$/.exec(base);
      if (fontMatch) {
        rules.push({
          token,
          selector,
          declarations: [{ property: "font-family", value: `'${fontMatch[1]!.replace(/_/g, " ")}'` }],
        });
        continue;
      }

      const decls = MOCK_UTILITIES[base];
      if (!decls) {
        unknownTokens.push(token);
        continue;
      }

      rules.push({ token, selector, declarations: decls.map((d) => ({ ...d })) });
    }

    return {
      themeVars: new Map(),
      rules,
      unknownTokens,
    };
  },
};
