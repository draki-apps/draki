import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { after, before, describe, test } from "node:test";
import {
  Column,
  For,
  Show,
  Text,
  runWithEvalContext,
  setActiveStylePlugin,
  useUiState,
  validateAndLowerNode,
  type PageIrEntry,
  type StrExpr,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { generateGpuiAppRs } from "../src/index.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
    return;
  }
  assert.equal(res.status, 0, `Generated Rust failed rustfmt syntax check:\n${res.stderr}`);
}

/** Returns the body of the Rust `fn` whose signature starts with `signature` (brace-balanced). */
function sliceRustFn(code: string, signature: string): string {
  const start = code.indexOf(signature);
  assert.ok(start >= 0, `Missing fn signature: ${JSON.stringify(signature)}`);
  const open = code.indexOf("{", start + signature.length - 1);
  let depth = 0;
  for (let i = open; i < code.length; i++) {
    if (code[i] === "{") depth++;
    else if (code[i] === "}") {
      depth--;
      if (depth === 0) return code.slice(start, i + 1);
    }
  }
  assert.fail(`Unbalanced fn body for ${JSON.stringify(signature)}`);
}

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

type PageIr = PageIrEntry["ir"];

function generateHome(ir: PageIr, slug: string): { code: string; view: string } {
  const code = generateGpuiAppRs(
    {
      appDir: `/tmp/${slug}/app`,
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: `/tmp/${slug}/app/page.tsx`,
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir,
        },
      ],
    },
    `/tmp/${slug}/src/generated`,
  );
  assertValidRustSyntax(code);
  return { code, view: sliceRustFn(code, "fn view_page_home(") };
}

function evalPage(build: () => unknown): PageIr {
  return runWithEvalContext({}, (ctx) => {
    const root = validateAndLowerNode(build() as Parameters<typeof validateAndLowerNode>[0]);
    return {
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: ctx.localStates.decls,
      root,
    };
  });
}

describe("@draki/gpui-core perf codegen: op CSE hoisting + borrowed &str fast paths", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("hoists a loop-invariant op used once inside a <For> body before the loop", () => {
    const ir = evalPage(() => {
      const [query] = useUiState("", "query");
      const [flag] = useUiState(false, "flag");
      const [items] = useUiState(["alpha", "beta"], "items");
      return jsx(For, {
        each: items,
        children: (item: StrExpr) =>
          jsxs(Column, {
            children: [
              // Loop-invariant, used once, unconditional -> hoisted before the loop.
              jsx(Text, { children: query.toUpper() }),
              // Depends on the loop item -> must stay inside the loop.
              jsx(Text, { children: item.toLower() }),
              // Loop-invariant but only inside a <Show> guard -> not hoisted.
              jsx(Show, { when: flag, children: jsx(Text, { children: query.concat("!") }) }),
            ],
          }),
      });
    });
    const { view } = generateHome(ir, "draki-gpui-perf-ops-loop");

    const letMatch = view.match(/let (__draki_c\d+) = draki_ops::str_to_upper\(&state\.query\);/);
    assert.ok(letMatch, `expected hoisted str_to_upper binding in:\n${view}`);
    const hoisted = letMatch[1]!;
    const loopStart = view.indexOf("for (index, item) in");
    assert.ok(loopStart > 0, "expected a <For> loop in the view");
    assert.ok(view.indexOf(letMatch[0]) < loopStart, "hoisted binding must precede the loop");
    const loopBody = view.slice(loopStart);
    assert.match(loopBody, new RegExp(`\\b${escapeRegExp(hoisted)}\\b`));
    assert.equal((view.match(/draki_ops::str_to_upper\(/g) ?? []).length, 1);

    // Loop-variant op stays inline in the loop body.
    assert.doesNotMatch(view, /let __draki_c\d+ = draki_ops::str_to_lower/);
    assert.match(loopBody, /draki_ops::str_to_lower\(item\)/);
    // Guarded (<Show>) loop-invariant op stays inline (not evaluated unconditionally).
    assert.doesNotMatch(view, /let __draki_c\d+ = draki_ops::str_concat/);
    assert.match(loopBody, /if state\.flag[\s\S]*draki_ops::str_concat\(&state\.query, "!"\)/);
  });

  test("hoists only the maximal loop-invariant sub-expression of a loop-variant op", () => {
    const ir = evalPage(() => {
      const [query] = useUiState("", "query");
      const [items] = useUiState(["alpha", "beta"], "items");
      return jsx(For, {
        each: items,
        children: (item: StrExpr) =>
          jsx(Show, {
            when: item.containsCi(query.toLower()),
            children: jsx(Text, { children: item }),
          }),
      });
    });
    const { view } = generateHome(ir, "draki-gpui-perf-ops-subexpr");

    const letMatch = view.match(/let (__draki_c\d+) = draki_ops::str_to_lower\(&state\.query\);/);
    assert.ok(letMatch, `expected hoisted str_to_lower binding in:\n${view}`);
    const hoisted = letMatch[1]!;
    const loopBody = view.slice(view.indexOf("for (index, item) in"));
    assert.match(
      loopBody,
      new RegExp(`draki_ops::str_contains_ci\\(item, &${escapeRegExp(hoisted)}\\)`),
    );
    assert.doesNotMatch(view, /let __draki_c\d+ = draki_ops::str_contains_ci/);
  });

  test("emits str_trim as a borrowed .trim() instead of draki_ops::str_trim", () => {
    const ir = evalPage(() => {
      const [name] = useUiState("  Ada  ", "name");
      const [nick] = useUiState("", "nick");
      return jsxs(Column, {
        children: [
          // Owned Text child: single allocation built from the borrowed slice.
          jsx(Text, { children: name.trim() }),
          // `impl AsRef<str>` argument position: zero allocations.
          jsx(Show, {
            when: nick.trim().isEmpty(),
            children: jsx(Text, { children: "Empty" }),
          }),
        ],
      });
    });
    const { view } = generateHome(ir, "draki-gpui-perf-ops-trim");

    assert.doesNotMatch(view, /draki_ops::str_trim/);
    assert.ok(
      view.includes(".child(String::from(AsRef::<str>::as_ref(&state.name).trim()))"),
      `expected owned borrowed-trim Text child in:\n${view}`,
    );
    assert.ok(
      view.includes("draki_ops::str_is_empty(AsRef::<str>::as_ref(&state.nick).trim())"),
      `expected zero-alloc borrowed trim argument in:\n${view}`,
    );
  });

  test("emits select_str with literal arms as an if-expression in &str positions", () => {
    const ir = evalPage(() => {
      const [active] = useUiState(true, "active");
      const [name] = useUiState("", "name");
      return jsxs(Column, {
        children: [
          jsx(Show, {
            when: active.select("A", "B").eq(name),
            children: jsx(Text, { children: "Match" }),
          }),
          jsx(Show, {
            when: active.select(name.trim(), "fallback").isEmpty(),
            children: jsx(Text, { children: "Blank" }),
          }),
          // Owned `String` position keeps a correctly typed owned result.
          jsx(Text, { children: active.select("On", "Off") }),
        ],
      });
    });
    const { view } = generateHome(ir, "draki-gpui-perf-ops-select");

    assert.ok(
      view.includes('draki_ops::str_eq(if state.active { "A" } else { "B" }, &state.name)'),
      `expected zero-alloc select_str if-expression in:\n${view}`,
    );
    assert.ok(
      view.includes(
        'draki_ops::str_is_empty(if state.active { AsRef::<str>::as_ref(&state.name).trim() } else { "fallback" })',
      ),
      `expected borrowed select_str arms in:\n${view}`,
    );
    assert.ok(view.includes('.child(draki_ops::select_str(state.active, "On", "Off"))'));
  });
});
