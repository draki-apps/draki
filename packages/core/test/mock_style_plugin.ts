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
  "size-4": [
    { property: "width", value: "16px" },
    { property: "height", value: "16px" },
  ],
  "w-5": [{ property: "width", value: "20px" }],
  "h-5": [{ property: "height", value: "20px" }],
  "p-2": [{ property: "padding", value: "8px" }],
  "p-3": [{ property: "padding", value: "12px" }],
  "p-4": [{ property: "padding", value: "16px" }],
  "p-6": [{ property: "padding", value: "24px" }],
  "p-8": [{ property: "padding", value: "32px" }],
  "gap-2": [{ property: "gap", value: "8px" }],
  "gap-3": [{ property: "gap", value: "12px" }],
  "gap-4": [{ property: "gap", value: "16px" }],
  "text-xs": [{ property: "font-size", value: "12px" }],
  "text-sm": [{ property: "font-size", value: "14px" }],
  "text-lg": [{ property: "font-size", value: "18px" }],
  "font-bold": [{ property: "font-weight", value: "700" }],
  italic: [{ property: "font-style", value: "italic" }],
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

/**
 * Minimal dependency-free mock `StylePlugin` used solely inside `@draki/core`'s unit tests
 * so `@draki/core` can verify the `StylePlugin` contract without depending on `@draki/tailwind`.
 */
export const mockStylePlugin: StylePlugin = {
  name: "mock-style-plugin",
  resolveTokens(tokens) {
    const rules: CompiledStyleRule[] = [];
    const unknownTokens: string[] = [];

    for (const token of tokens) {
      const parts = token.split(":");
      const base = parts.pop()!;

      const selector: CssRuleSelector = {};
      let badVariant = false;
      for (const prefix of parts) {
        if (prefix === "dark") {
          selector.dark = true;
        } else if (prefix in STATE_PREFIXES) {
          selector.state = STATE_PREFIXES[prefix];
        } else {
          const dataMatch = /^data-\[([a-zA-Z0-9_-]+)(?:=([^\]]+))?\]$/.exec(prefix);
          if (dataMatch) {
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

      rules.push({ token, selector, declarations: decls });
    }

    return {
      themeVars: new Map([
        ["--brand", "#006cec"],
        ["--dark-brand", "#1e89fd"],
      ]),
      rules,
      unknownTokens,
    };
  },
};
