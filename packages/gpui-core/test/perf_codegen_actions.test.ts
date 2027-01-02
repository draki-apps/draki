import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import {
  Button,
  Column,
  For,
  Link,
  MouseArea,
  Text,
  batch,
  runWithEvalContext,
  setActiveStylePlugin,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  type AppIrTree,
  type PageIrEntry,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { generateGpuiAppRs } from "../src/index.ts";
import {
  emitGpuiClickClosure,
  emitGpuiMouseDownClosure,
  isStaticActionValue,
  isStaticAppMessageExpr,
} from "../src/emit/actions.ts";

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

type PageIr = PageIrEntry["ir"];

function evalHomePage(withTitle: boolean): PageIr {
  return runWithEvalContext({}, (ctx) => {
    const [count, setCount] = useUiState(0, "count");
    const [query, setQuery] = useUiState("", "query");
    const [items, setItems] = useUiState(["alpha", "beta"], "items");
    const theme = useTheme();
    if (withTitle) useWindowTitle("Count ", count);

    const raw = jsxs(Column, {
      children: [
        jsx(Text, { children: ["Count: ", count] }),
        jsx(Button, { onClick: setCount.inc(1), children: "Inc" }),
        jsx(Button, { onClick: theme.toggle, children: "Theme" }),
        jsx(Button, {
          onClick: batch(setCount.inc(1), setItems.push(query), setQuery.clear),
          children: "Add",
        }),
        jsx(Button, {
          onClick: batch(setCount.inc(1), theme.toggle),
          children: "Combo",
        }),
        jsx(Button, {
          onClick: setQuery(query.toUpper()),
          children: "Upper",
        }),
        jsx(Link, { href: "/blog/hello-world", children: "Blog" }),
        jsx(Link, { href: "/docs/a/b", replace: true, children: "Docs" }),
        jsx(Link, { back: true, children: "Back" }),
        jsx(MouseArea, {
          onClick: setCount.inc(2),
          onRightClick: theme.toggle,
          children: jsx(Text, { children: "Area" }),
        }),
        jsx(For, {
          each: items,
          children: (item, idx) =>
            jsxs(Column, {
              children: [
                jsx(Text, { children: item }),
                jsx(Button, { onClick: setItems.removeAt(idx), children: "Remove" }),
                jsx(Button, { onClick: setQuery(item), children: "Pick" }),
              ],
            }),
        }),
      ],
    });
    const root = validateAndLowerNode(raw);
    return {
      version: 1 as const,
      kind: "page" as const,
      source: "app/page.tsx",
      local_states: ctx.localStates.decls,
      window_title: ctx.localStates.windowTitle,
      root,
    };
  });
}

function evalStaticPage(source: string, label: string): PageIr {
  return runWithEvalContext({}, () => {
    const root = validateAndLowerNode(jsx(Text, { children: label }));
    return { version: 1 as const, kind: "page" as const, source, root };
  });
}

function makeTree(withTitle: boolean): AppIrTree {
  const page = (
    segments: PageIrEntry["segments"],
    variantName: string,
    params: string[],
    ir: PageIr,
  ): PageIrEntry => ({
    segments,
    tsxPath: `/tmp/draki-perf-actions/app/${variantName}/page.tsx`,
    variantName,
    moduleName: `page_${variantName.toLowerCase()}`,
    appMsgVariant: `Page${variantName}`,
    viewFnName: `view_page_${variantName.toLowerCase()}`,
    params,
    layoutIndices: [],
    ir,
  });
  return {
    appDir: "/tmp/draki-perf-actions/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      page([], "Home", [], evalHomePage(withTitle)),
      page(
        [
          { kind: "static", name: "blog" },
          { kind: "dynamic", name: "slug" },
        ],
        "BlogPost",
        ["slug"],
        evalStaticPage("app/blog/[slug]/page.tsx", "Post"),
      ),
      page(
        [
          { kind: "static", name: "docs" },
          { kind: "catch_all", name: "path" },
        ],
        "Docs",
        ["path"],
        evalStaticPage("app/docs/[...path]/page.tsx", "Docs"),
      ),
      page(
        [
          { kind: "static", name: "shop" },
          { kind: "optional_catch_all", name: "rest" },
        ],
        "Shop",
        ["rest"],
        evalStaticPage("app/shop/[[...rest]]/page.tsx", "Shop"),
      ),
    ],
  };
}

describe("@draki/gpui-core perf codegen: lazy actions + zero-alloc route checks", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("isStaticAppMessageExpr accepts only literal/path messages", () => {
    const statics = [
      'AppMessage::Router(RouterMessage::Push(Location::parse("/blog/hello")))',
      "AppMessage::Router(RouterMessage::Back)",
      "AppMessage::Theme(ThemeMessage::Toggle)",
      "AppMessage::PageHome(page_home_msg::Message::IncCount)",
      'AppMessage::Router(RouterMessage::SetError(Some("boom \\"x\\"".to_string())))',
      "AppMessage::Router(RouterMessage::SetLoading(true))",
      'AppMessage::Batch(vec![AppMessage::Theme(ThemeMessage::Toggle), AppMessage::Router(RouterMessage::Replace(Location::parse("/")))])',
      "AppMessage::PageHome(page_home_msg::Message::SetScale(-1.5_f32, 3usize, None))",
    ];
    for (const s of statics) assert.ok(isStaticAppMessageExpr(s), s);
    const dynamics = [
      "AppMessage::PageHome(page_home_msg::Message::RemoveItems(index))",
      "AppMessage::PageHome(page_home_msg::Message::PushItems(state.query.clone()))",
      "AppMessage::PageHome(page_home_msg::Message::Open(item.id.clone()))",
      "AppMessage::PageBlog(Message::Open(params.slug.to_string()))",
      "AppMessage::PageHome(Message::Set(__draki_c0.clone()))",
      "AppMessage::PageHome(Message::Set(theme_mode.is_dark()))",
      "AppMessage::PageHome(Message::Set(router.pathname().to_string()))",
      "AppMessage::PageHome(Message::Set(self::X))",
      "AppMessage::PageHome(Message::Set(Vec::<String>::new()))",
      "AppMessage::PageHome(Message::Set(Foo { a: 1 }))",
      "AppMessage::PageHome(Message::Set(compute(1)))",
      'AppMessage::PageHome(Message::Set(r"x"))',
      "",
    ];
    for (const s of dynamics) assert.ok(!isStaticAppMessageExpr(s), s);

    const lazy = emitGpuiClickClosure("AppMessage::Router(RouterMessage::Back)");
    assert.ok(!lazy.includes("let __draki_msg"));
    assert.ok(lazy.includes("move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(AppMessage::Router(RouterMessage::Back), window, cx)); }"));
    const forcedEager = emitGpuiMouseDownClosure("AppMessage::Router(RouterMessage::Back)", { lazy: false });
    assert.ok(forcedEager.includes("let __draki_msg = AppMessage::Router(RouterMessage::Back);"));
    const eager = emitGpuiClickClosure("AppMessage::PageHome(Message::Remove(index))");
    assert.ok(eager.includes("let __draki_msg = AppMessage::PageHome(Message::Remove(index));"));
    assert.ok(eager.includes("__draki_msg.clone()"));

    assert.equal(isStaticActionValue({ kind: "route_action", action: "push", href: "/x" }), true);
    assert.equal(isStaticActionValue({ kind: "theme_action", action: "toggle" }), true);
    assert.equal(isStaticActionValue({ kind: "local_action", ops: [] }), false);
    assert.equal(
      isStaticActionValue({ kind: "contract_action", variant: "Save", acceptsPayload: true }),
      false,
    );
    assert.equal(
      isStaticActionValue({
        kind: "contract_action",
        variant: "Open",
        args: [{ kind: "state", path: ["slug"] }],
      }),
      false,
    );
    assert.equal(isStaticActionValue({ kind: "combined_action", actions: [] }), false);
    assert.equal(
      isStaticActionValue({
        kind: "combined_action",
        actions: [
          { kind: "theme_action", action: "toggle" },
          { kind: "local_action", ops: [] },
        ],
      }),
      false,
    );
  });

  test("builds static click messages inside the closure, keeps state-dependent ones eager", () => {
    const code = generateGpuiAppRs(makeTree(false), "/tmp/draki-perf-actions/src/generated", {});
    assertValidRustSyntax(code);

    // <Link href> navigation: Location::parse only inside the 'static closure.
    assert.ok(
      code.includes(
        'move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(AppMessage::Router(RouterMessage::Push(Location::parse("/blog/hello-world"))), window, cx)); }',
      ),
    );
    assert.ok(
      code.includes(
        'this.dispatch(AppMessage::Router(RouterMessage::Replace(Location::parse("/docs/a/b"))), window, cx)',
      ),
    );
    assert.ok(!/let __draki_msg = [^;]*Location::parse/.test(code));
    assert.ok(code.includes("this.dispatch(AppMessage::Router(RouterMessage::Back), window, cx)"));
    assert.ok(code.includes("this.dispatch(AppMessage::Theme(ThemeMessage::Toggle), window, cx)"));
    assert.ok(!code.includes("let __draki_msg = AppMessage::Theme("));

    // Unit local actions and static cross-domain batch() are lazy: vec![...] is constructed inside the closure.
    assert.ok(code.includes("this.dispatch(AppMessage::PageHome(page_home::Message::IncCount), window, cx)"));
    assert.match(code, /this\.dispatch\(AppMessage::Batch\(vec!\[/);
    assert.ok(!/let __draki_msg = [^;]*Batch\(vec!\[/.test(code));

    // State-capturing setQuery(query.toUpper()) stays eager (valid 'static closure, never borrows `state` inside `move`).
    assert.match(code, /let __draki_msg = AppMessage::PageHome\([^;]*draki_ops::str_to_upper\([^;]*;/);
    assert.ok(!/this\.dispatch\(AppMessage::PageHome\([^;]*draki_ops::str_to_upper/.test(code));

    // Loop-item / loop-index dependent payloads construct AppMessage lazily inside the click closure (PERF-P0-2).
    assert.doesNotMatch(
      code,
      /let __draki_msg = AppMessage::PageHome\(page_home::Message::SetQuery\(\(item\)/,
    );
    assert.match(
      code,
      /\{ let __draki_app = cx\.entity\(\); let __draki_cap_0 = \(item\)\.to_string\(\); move \|_, window, cx\| \{ __draki_app\.update\(cx, \|this, cx\| this\.dispatch\(AppMessage::PageHome\(page_home::Message::SetQuery\(__draki_cap_0\.clone\(\)\)\), window, cx\)\); \} \}/,
    );
    assert.doesNotMatch(code, /let __draki_msg = AppMessage::PageHome\([^;]*\(index\)\);/);
    assert.ok(
      code.includes(
        "{ let __draki_app = cx.entity(); move |_, window, cx| { __draki_app.update(cx, |this, cx| this.dispatch(AppMessage::PageHome(page_home::Message::RemoveItems(index)), window, cx)); } }",
      ),
    );
  });

  test("emits zero-alloc Route::is_known_pathname and uses it in render()/title()", () => {
    const code = generateGpuiAppRs(makeTree(true), "/tmp/draki-perf-actions/src/generated", {});
    assertValidRustSyntax(code);

    const known = sliceRustFn(code, "pub fn is_known_pathname(pathname: &str) -> bool {");
    assert.ok(!known.includes(".collect"));
    assert.ok(!known.includes("Vec"));
    assert.ok(!known.includes("to_string"));
    assert.ok(known.includes("let mut segments: [&str; 2] = [\"\"; 2];"));
    assert.ok(known.includes("segment_count == 0"));
    assert.ok(known.includes('segment_count == 2 && segments[0] == "blog" && !segments[1].is_empty()'));
    assert.ok(known.includes('segment_count > 1 && segments[0] == "docs" && last_empty.is_none_or(|i| i < 1)'));
    assert.ok(known.includes('segment_count > 0 && segments[0] == "shop" && last_empty.is_none_or(|i| i < 1)'));

    const render = sliceRustFn(code, "fn render(&mut self, window: &mut gpui::Window");
    assert.ok(!render.includes("current_route::<Route>().is_none()"));
    assert.ok(render.includes("Route::is_known_pathname(router.pathname())"));
    // Dynamic title: still resolved through self.title().
    assert.ok(render.includes("let next_title = self.title();"));

    const stateTitle = sliceRustFn(code, "pub fn title(&self) -> String {\n        let router");
    assert.ok(!stateTitle.includes("current_route::<Route>().is_none()"));
    assert.ok(stateTitle.includes("if !Route::is_known_pathname(router.pathname()) {"));

    // Differential rustc check: compile generated `Route` + `is_known_pathname` + `match_pathname`
    // and assert exact behavioral equivalence across tricky paths.
    const routeEnum = sliceRustFn(code, "pub enum Route {");
    const routeImpl = sliceRustFn(code, "impl Route {");
    const drakiRouteImpl = sliceRustFn(code, "impl DrakiRoute for Route {");
    const harnessDir = mkdtempSync(join(tmpdir(), "draki-gpui-route-eq-"));
    try {
      const rsPath = join(harnessDir, "check.rs");
      const binPath = join(harnessDir, process.platform === "win32" ? "check.exe" : "check");
      writeFileSync(
        rsPath,
        [
          "trait DrakiRoute: Sized { fn match_pathname(pathname: &str) -> Option<Self>; fn to_pathname(&self) -> String; }",
          routeEnum,
          routeImpl,
          drakiRouteImpl,
          "fn main() {",
          '  let paths = ["", "/", "//", "/blog", "/blog/", "/blog/hello", "/blog/hello/extra", "/blog//", "/docs", "/docs/", "/docs/a", "/docs/a/b/c", "/docs/a//b", "/shop", "/shop/", "/shop/x", "/shop/x/y", "/shop//x", "/unknown", "/blog-extra/x"];',
          "  for p in paths {",
          '    assert_eq!(Route::is_known_pathname(p), Route::match_pathname(p).is_some(), "mismatch for {p:?}");',
          "  }",
          "}",
        ].join("\n"),
        "utf8",
      );
      const compile = spawnSync("rustc", ["--edition", "2024", rsPath, "-o", binPath], {
        encoding: "utf8",
      });
      assert.equal(compile.status, 0, `rustc failed:\n${compile.stderr}`);
      const run = spawnSync(binPath, [], { encoding: "utf8" });
      assert.equal(run.status, 0, `route equivalence check failed:\n${run.stderr}`);
    } finally {
      rmSync(harnessDir, { recursive: true, force: true });
    }
  });

  test("static-title apps compare the title without a per-frame self.title() allocation", () => {
    const code = generateGpuiAppRs(makeTree(false), "/tmp/draki-perf-actions/src/generated", {
      window: { title: "Perf App" },
    } as Parameters<typeof generateGpuiAppRs>[2]);
    assertValidRustSyntax(code);
    const render = sliceRustFn(code, "fn render(&mut self, window: &mut gpui::Window");
    assert.ok(!render.includes("self.title()"));
    assert.ok(render.includes("match self.title_override.as_deref() {"));
    assert.ok(render.includes('if self.last_title != "Perf App" {'));
    assert.ok(render.includes('window.set_window_title("Perf App");'));
  });
});
