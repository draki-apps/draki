import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync,
  existsSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  Button,
  Column,
  Container,
  For,
  Link,
  Markdown,
  RichText,
  Row,
  Select,
  Show,
  Span,
  Svg,
  Text,
  batch,
  createContractAction,
  createContractModelProxy,
  runWithEvalContext,
  setActiveStylePlugin,
  useParams,
  useTheme,
  useUiState,
  useWindowTitle,
  validateAndLowerNode,
  type AppIrTree,
  type IrDocument,
  type IrNode,
  type PageIrEntry,
  type ParallelSlotEntry,
  type RouteBoundaryEntry,
  type RustContractSpec,
  type StrExpr,
} from "@draki/core";
import { jsx, jsxs } from "@draki/core/jsx-runtime";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import {
  formatRustCode,
  generateAppRouterRs,
  resetRustfmtCache,
  rustfmtCacheStats,
} from "../src/index.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  assert.ifError(res.error);
  assert.equal(res.status, 0, `Generated Rust failed rustfmt syntax check:\n${res.stderr}`);
}

function countMatches(code: string, re: RegExp): number {
  return Array.from(code.matchAll(re)).length;
}

/** Returns the brace-balanced Rust item block starting at `signature`. */
function sliceRustBlock(code: string, signature: string): string {
  const start = code.indexOf(signature);
  assert.ok(start >= 0, `Missing Rust block signature: ${JSON.stringify(signature)}`);
  const open = code.indexOf("{", start + signature.length - 1);
  let depth = 0;
  for (let i = open; i < code.length; i++) {
    if (code[i] === "{") depth++;
    else if (code[i] === "}") {
      depth--;
      if (depth === 0) return code.slice(start, i + 1);
    }
  }
  assert.fail(`Unbalanced braces for ${JSON.stringify(signature)}`);
}

function stripTsComments(src: string): string {
  return src.replace(/\/\*[\s\S]*?\*\/|\/\/[^\n]*/g, "");
}

function collectTsFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) {
      out.push(...collectTsFiles(full));
    } else if (entry.endsWith(".ts")) {
      out.push(full);
    }
  }
  return out;
}

type PageIr = PageIrEntry["ir"];

function evalPageIr(
  build: () => unknown,
  source = "app/page.tsx",
  allowedParams?: string[],
): PageIr {
  return runWithEvalContext(allowedParams ? { allowedParams } : {}, (ctx) => {
    const root = validateAndLowerNode(build() as Parameters<typeof validateAndLowerNode>[0]);
    return {
      version: 1 as const,
      kind: "page" as const,
      source,
      local_states: ctx.localStates.decls,
      ...(ctx.localStates.windowTitle ? { window_title: ctx.localStates.windowTitle } : {}),
      root,
    };
  });
}

function singlePageTree(
  ir: PageIr,
  opts?: {
    contract?: RustContractSpec;
    layout?: { root: IrNode; local_states?: IrDocument["local_states"] };
  },
): AppIrTree {
  return {
    appDir: "/tmp/draki-iced-perf/app",
    layouts: opts?.layout
      ? [
          {
            segments: [],
            tsxPath: "/tmp/draki-iced-perf/app/layout.tsx",
            moduleName: "layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            viewFnName: "view_layout_root",
            params: [],
            slotNames: [],
            parallelSlotIndices: [],
            ir: {
              version: 1,
              kind: "layout",
              source: "app/layout.tsx",
              root: opts.layout.root,
              ...(opts.layout.local_states ? { local_states: opts.layout.local_states } : {}),
            },
          },
        ]
      : [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: "/tmp/draki-iced-perf/app/page.tsx",
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: opts?.layout ? [0] : [],
        ...(opts?.contract ? { contract: opts.contract } : {}),
        ir,
      },
    ],
  };
}

function emitPage(build: () => unknown, contract?: RustContractSpec): string {
  const ir = evalPageIr(build);
  return generateAppRouterRs(
    singlePageTree(ir, contract ? { contract } : undefined),
    "/tmp/draki-iced-perf/src/generated",
  );
}

/** A `<Show>` arm body with `1 + rows * 4` IR nodes (25 nodes at `rows = 6`). */
function bigArm(i: number, rows = 6): unknown {
  return jsx(Column, {
    class: "gap-2 p-4",
    children: Array.from({ length: rows }, (_, r) =>
      jsxs(Row, {
        class: "gap-1 items-center",
        children: [
          jsx(Text, { class: "text-sm font-bold", children: `Section ${i} row ${r}` }),
          jsx(Text, { class: "text-xs", children: `Body ${i}.${r}` }),
          jsx(Text, { class: "text-xs text-zinc-500", children: `Note ${i}.${r}` }),
        ],
      }),
    ),
  });
}

function showChain(
  cond: (i: number) => unknown,
  arms: number,
  arm: (i: number) => unknown,
): unknown {
  let node: unknown = jsx(Text, { children: "Unknown section" });
  for (let i = arms - 1; i >= 0; i -= 1) {
    node = jsx(Show, { when: cond(i), fallback: node, children: arm(i) });
  }
  return node;
}

describe("@draki/iced-core deterministic perf codegen anti-regression", () => {
  before(async () => {
    await registerTailwindStylePlugin();
  });

  after(() => {
    setActiveStylePlugin(null);
  });

  test("1. formatRustCode caches ENOENT availability, invalidates on PATH change, and bounds its SHA-256 LRU at 64 entries", (t) => {
    if (process.platform === "win32") {
      t.skip("POSIX /bin/sh shim test runs on Unix");
      return;
    }
    const emptyDir = mkdtempSync(join(tmpdir(), "draki-iced-rustfmt-empty-"));
    const v1Dir = mkdtempSync(join(tmpdir(), "draki-iced-rustfmt-v1-"));
    const failDir = mkdtempSync(join(tmpdir(), "draki-iced-rustfmt-fail-"));
    const counterPath = join(v1Dir, "calls.log");
    const origPath = process.env.PATH;
    t.mock.method(process.stderr, "write", () => true);

    const installShimIn = (dir: string, scriptBody: string) => {
      const target = join(dir, "rustfmt");
      rmSync(target, { force: true });
      writeFileSync(target, `#!/bin/sh\n${scriptBody}\n`, "utf8");
      chmodSync(target, 0o755);
    };
    const calls = () =>
      existsSync(counterPath)
        ? readFileSync(counterPath, "utf8").trim().split("\n").filter(Boolean).length
        : 0;

    try {
      // ENOENT availability probe is cached after first miss.
      process.env.PATH = emptyDir;
      resetRustfmtCache();
      assert.equal(formatRustCode("fn a() {}\n"), "fn a() {}\n");
      assert.equal(rustfmtCacheStats().available, false);
      assert.equal(rustfmtCacheStats().spawns, 1);
      assert.equal(formatRustCode("fn b() {}\n"), "fn b() {}\n");
      assert.equal(rustfmtCacheStats().spawns, 1, "cached ENOENT must not respawn");

      // Switch PATH to v1Dir WITHOUT calling resetRustfmtCache(): exercises production
      // `probedPath !== currentPath` probe & cache invalidation.
      installShimIn(v1Dir, `echo call >> "${counterPath}"\nprintf '// v1\\n'\n/bin/cat`);
      process.env.PATH = v1Dir;
      const sample = "fn cached_zero() {}\n";
      assert.equal(formatRustCode(sample), `// v1\n${sample}`);
      assert.equal(rustfmtCacheStats().available, true);
      assert.equal(calls(), 1);
      assert.equal(formatRustCode(sample), `// v1\n${sample}`);
      assert.equal(formatRustCode(sample), `// v1\n${sample}`);
      assert.equal(calls(), 1);
      assert.equal(rustfmtCacheStats().hits, 2);
      assert.equal(rustfmtCacheStats().maxEntries, 64);

      // Bounded LRU (MAX = 64): touch `sample` when full so `entry_1` is evicted instead.
      for (let i = 1; i < 64; i++) {
        assert.equal(formatRustCode(`fn entry_${i}() {}\n`), `// v1\nfn entry_${i}() {}\n`);
      }
      assert.equal(rustfmtCacheStats().size, 64);
      assert.equal(formatRustCode(sample), `// v1\n${sample}`);
      const spawnsBeforeOverflow = calls();
      assert.equal(formatRustCode("fn entry_64() {}\n"), "// v1\nfn entry_64() {}\n");
      assert.equal(rustfmtCacheStats().size, 64);
      assert.equal(calls(), spawnsBeforeOverflow + 1);
      // `sample` was refreshed and stays warm (0 new spawns); `entry_1` was evicted (1 new spawn).
      assert.equal(formatRustCode(sample), `// v1\n${sample}`);
      assert.equal(calls(), spawnsBeforeOverflow + 1);
      assert.equal(formatRustCode("fn entry_1() {}\n"), "// v1\nfn entry_1() {}\n");
      assert.equal(calls(), spawnsBeforeOverflow + 2);

      // Non-zero rustfmt exit falls back to raw input and does NOT cache the failed run.
      installShimIn(failDir, "echo 'syntax error' >&2\nexit 1");
      process.env.PATH = failDir;
      assert.equal(formatRustCode(sample), sample);
      assert.equal(rustfmtCacheStats().available, true);
      assert.equal(rustfmtCacheStats().size, 0, "failed rustfmt run must not enter LRU");
    } finally {
      if (origPath === undefined) delete process.env.PATH;
      else process.env.PATH = origPath;
      resetRustfmtCache();
      rmSync(emptyDir, { recursive: true, force: true });
      rmSync(v1Dir, { recursive: true, force: true });
      rmSync(failDir, { recursive: true, force: true });
    }
  });

  test("2. <Markdown source={...}> has ZERO Box::leak in src/** and compiles real generated single-page & routed views with rustc + drop verification", () => {
    const srcDir = fileURLToPath(new URL("../src", import.meta.url));
    for (const file of collectTsFiles(srcDir)) {
      const codeOnly = stripTsComments(readFileSync(file, "utf8"));
      assert.ok(!codeOnly.includes("Box::leak"), `Forbidden Box::leak found in ${file}`);
    }

    // Single-page app with BOTH static literal source="..." and dynamic source={state.md}.
    const singleCode = emitPage(() => {
      const [md, setMd] = useUiState("# Dynamic\n\nHello", "md");
      return jsxs(Column, {
        children: [
          jsx(Markdown, { source: "# Static Title\n\nParagraph", style: { fontSize: 15 } }),
          jsx(Markdown, { source: md, onLinkClick: setMd }),
        ],
      });
    });
    assertValidRustSyntax(singleCode);
    assert.ok(!singleCode.includes("Box::leak"));
    assert.ok(singleCode.includes("struct __DrakiMarkdownCache"));
    assert.ok(singleCode.includes("self.markdown_cache.reclaim();"));
    assert.ok(singleCode.includes('let __draki_md_source: &str = "# Static Title\\n\\nParagraph";'));
    assert.ok(singleCode.includes("let __draki_md_source: &str = AsRef::<str>::as_ref(&state.md);"));
    assert.ok(singleCode.includes("iced::widget::markdown::view(markdown_cache.get(__draki_md_source),"));

    // Multi-route app with static, dynamic state, and temporary computed <Markdown source={...}>
    // across page, layout, parallel slot, slot fallback, and not-found / loading / error boundaries.
    const layoutEval = runWithEvalContext({}, (ctx) => {
      const [bannerMd] = useUiState("**Layout Banner**", "bannerMd");
      const childSlot = {
        [Symbol.for("draki.hnode")]: true,
        tag: "Slot",
        spec: { tag: "Slot", allowedProps: new Set(["name"]) },
        rawProps: { name: "children" },
        rawChildren: [],
      };
      const sideSlot = {
        [Symbol.for("draki.hnode")]: true,
        tag: "Slot",
        spec: { tag: "Slot", allowedProps: new Set(["name"]) },
        rawProps: { name: "sidebar" },
        rawChildren: [],
      };
      const root = validateAndLowerNode(
        jsxs(Row, {
          children: [
            jsx(Markdown, { source: "# Static Layout Header" }),
            jsx(Markdown, { source: bannerMd }),
            sideSlot,
            childSlot,
          ],
        }) as Parameters<typeof validateAndLowerNode>[0],
        { allowSlot: true, expectedSlots: ["children", "sidebar"] },
      );
      return { root, local_states: ctx.localStates.decls };
    });

    const homeIr = evalPageIr(() => {
      const [docMd, setDocMd] = useUiState("# Home Doc", "docMd");
      return jsxs(Column, {
        children: [
          jsx(Markdown, { source: "Static home note" }),
          jsx(Markdown, { source: docMd, onLinkClick: setDocMd }),
        ],
      });
    }, "app/page.tsx");

    const docsIr = evalPageIr(
      () => {
        const [docsMd] = useUiState("# Docs: ", "docsMd");
        const params = useParams<{ slug: string }>();
        return jsxs(Column, {
          children: [
            jsx(Markdown, { source: "# Static Docs Header" }),
            jsx(Markdown, { source: docsMd.concat(params.slug) }),
          ],
        });
      },
      "app/docs/[slug]/page.tsx",
      ["slug"],
    );

    const slotHomeIr = evalPageIr(() => {
      const [sideMd] = useUiState("*Sidebar active*", "sideMd");
      return jsx(Markdown, { source: sideMd });
    }, "app/@sidebar/page.tsx");

    const slotFallbackIr = evalPageIr(
      () => jsx(Markdown, { source: "_Sidebar fallback_" }),
      "app/@sidebar/default.tsx",
    );

    const notFoundIr = evalPageIr(
      () => jsx(Markdown, { source: "## 404 Not Found" }),
      "app/not-found.tsx",
    );
    const loadingIr = evalPageIr(
      () => jsx(Markdown, { source: "_Loading docs..._" }),
      "app/docs/[slug]/loading.tsx",
    );
    const errorIr = evalPageIr(
      () => {
        const [errMd] = useUiState("**Boundary Error**", "errMd");
        return jsx(Markdown, { source: errMd });
      },
      "app/docs/[slug]/error.tsx",
    );

    const slotEntry: ParallelSlotEntry = {
      slotName: "sidebar",
      fieldName: "sidebar",
      pascalId: "Sidebar",
      ownerLayoutIdx: 0,
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/md-routed/app/@sidebar/page.tsx",
          variantName: "Home",
          moduleName: "slot_sidebar_home",
          appMsgVariant: "SlotSidebarHome",
          viewFnName: "view_slot_sidebar_home",
          params: [],
          layoutIndices: [],
          ir: slotHomeIr,
        },
      ],
      fallback: {
        tsxPath: "/tmp/md-routed/app/@sidebar/default.tsx",
        moduleName: "slot_sidebar_default",
        appMsgVariant: "SlotSidebarDefault",
        viewFnName: "view_slot_sidebar_default",
        ir: slotFallbackIr,
      },
    };

    const makeBoundary = (
      kind: RouteBoundaryEntry["kind"],
      segments: RouteBoundaryEntry["segments"],
      name: string,
      params: string[],
      ir: PageIr,
    ): RouteBoundaryEntry => ({
      kind,
      segments,
      tsxPath: `/tmp/md-routed/app/${name}.tsx`,
      moduleName: `boundary_${name}`,
      fieldName: name,
      appMsgVariant: `Boundary${name[0]!.toUpperCase()}${name.slice(1)}`,
      viewFnName: `view_boundary_${name}`,
      params,
      layoutIndices: [0],
      ir: { ...ir, kind },
    });

    const docsSegs: PageIrEntry["segments"] = [
      { kind: "static", name: "docs" },
      { kind: "dynamic", name: "slug" },
    ];
    const routedTree: AppIrTree = {
      appDir: "/tmp/md-routed/app",
      layouts: [
        {
          segments: [],
          tsxPath: "/tmp/md-routed/app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["sidebar"],
          parallelSlotIndices: [0],
          ir: {
            version: 1,
            kind: "layout",
            source: "app/layout.tsx",
            local_states: layoutEval.local_states,
            root: layoutEval.root,
          },
        },
      ],
      parallelSlots: [slotEntry],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/md-routed/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [0],
          ir: homeIr,
        },
        {
          segments: docsSegs,
          tsxPath: "/tmp/md-routed/app/docs/[slug]/page.tsx",
          variantName: "Docs",
          moduleName: "page_docs",
          appMsgVariant: "PageDocs",
          viewFnName: "view_page_docs",
          params: ["slug"],
          layoutIndices: [0],
          ir: docsIr,
        },
      ],
      notFoundEntries: [makeBoundary("not_found", [], "notfound", [], notFoundIr)],
      loadingEntries: [makeBoundary("loading", docsSegs, "loading", ["slug"], loadingIr)],
      errorEntries: [makeBoundary("error", docsSegs, "error", ["slug"], errorIr)],
    };

    const routedCode = generateAppRouterRs(routedTree, "/tmp/md-routed/src/generated");
    assertValidRustSyntax(routedCode);
    assert.ok(!routedCode.includes("Box::leak"));

    // Verify markdown_cache threading across ALL 8 routed units + render entrypoints.
    const expectedViewFns = [
      "fn view_layout_root<'a>(",
      "fn view_page_home<'a>(",
      "fn view_page_docs<'a>(",
      "fn view_slot_sidebar_home<'a>(",
      "fn view_slot_sidebar_default<'a>(",
      "fn view_boundary_notfound<'a>(",
      "fn view_boundary_loading<'a>(",
      "fn view_boundary_error<'a>(",
    ];
    for (const sig of expectedViewFns) {
      const fnCode = sliceRustBlock(routedCode, sig);
      assert.ok(
        fnCode.includes("markdown_cache: &'a __DrakiMarkdownCache,"),
        `Missing markdown_cache param in ${sig}`,
      );
      assert.ok(fnCode.includes("markdown_cache.get("), `Missing markdown_cache.get in ${sig}`);
    }
    assert.ok(
      sliceRustBlock(routedCode, "fn view_page_docs<'a>(").includes(
        "let __draki_md_owned = draki_ops::str_concat(&state.docs_md, params.slug);",
      ),
    );
    assert.ok(sliceRustBlock(routedCode, "fn render_not_found<'a>(").includes("markdown_cache"));
    assert.ok(sliceRustBlock(routedCode, "fn render_surface<'a>(").includes("markdown_cache"));

    // Slice the REAL generated state modules, params struct, __DrakiMarkdownCache impl, and all
    // 8 emitted view_* functions, compile with `rustc --edition 2024` (#![deny(warnings)]), and
    // execute them with an AtomicUsize Drop counter proving 100% deallocation on reclaim/Drop.
    const cacheBlockStart = routedCode.indexOf("#[allow(dead_code)]\nstruct __DrakiMarkdownSlice");
    const cacheBlockEnd = routedCode.indexOf("#[allow(dead_code)]\ntype __DrakiLifecycleOp");
    assert.ok(cacheBlockStart >= 0 && cacheBlockEnd > cacheBlockStart);
    const cacheImplCode = routedCode.slice(cacheBlockStart, cacheBlockEnd);

    const emittedMods = [
      "pub mod slot_sidebar_home {",
      "pub mod layout_root {",
      "pub mod boundary_error {",
      "pub mod page_home {",
      "pub mod page_docs {",
    ]
      .map((sig) => `#[allow(dead_code)]\n${sliceRustBlock(routedCode, sig)}`)
      .join("\n\n");
    const paramsStructs = [
      "pub struct DocsParams<'a>",
      "pub struct BoundaryLoadingParams<'a>",
      "pub struct BoundaryErrorParams<'a>",
    ]
      .map((sig) => `#[derive(Debug, Clone, Copy)]\n#[allow(dead_code)]\n${sliceRustBlock(routedCode, sig)}`)
      .join("\n\n");
    const emittedViews = expectedViewFns
      .map(
        (sig) =>
          `#[allow(dead_code, unused_variables, clippy::too_many_arguments)]\n${sliceRustBlock(routedCode, sig)}`,
      )
      .join("\n\n");

    const dir = mkdtempSync(join(tmpdir(), "draki-md-rustc-"));
    try {
      const binPath = join(dir, "md_check");
      const rsPath = join(dir, "md_check.rs");
      writeFileSync(
        rsPath,
        `#![deny(warnings)]
use std::sync::atomic::{AtomicUsize, Ordering};

static LIVE_ITEMS: AtomicUsize = AtomicUsize::new(0);

pub mod draki_ops {
    pub fn str_concat(a: impl AsRef<str>, b: impl AsRef<str>) -> String {
        format!("{}{}", a.as_ref(), b.as_ref())
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum ThemeMode { Light, Dark }
#[derive(Clone, Copy)]
pub struct ThemeContext { pub mode: ThemeMode }
#[derive(Clone, Copy)]
pub struct AnimClock;
pub struct Router;
#[derive(Clone)]
#[allow(dead_code)]
pub enum RouteEvent<M> { Local(M), Noop }
#[derive(Clone)]
#[allow(dead_code)]
pub enum AppMessage {
    PageHome(page_home::Message),
    Noop,
}
fn to_iced_theme(mode: ThemeMode) -> iced::Theme {
    match mode { ThemeMode::Light => iced::Theme::Light, ThemeMode::Dark => iced::Theme::Dark }
}

pub mod iced {
    use std::cell::RefCell;
    use std::marker::PhantomData;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use super::LIVE_ITEMS;

    #[derive(Clone, Copy)]
    pub enum Theme { Light, Dark }

    pub struct Element<'a, M>(pub Vec<&'a [widget::markdown::Item]>, PhantomData<fn() -> M>);
    impl<'a, M> Element<'a, M> {
        pub fn map<N>(self, _f: impl Fn(M) -> N + 'a) -> Element<'a, N> {
            Element(self.0, PhantomData)
        }
    }

    pub mod widget {
        use super::*;
        pub struct Column<'a, M>(Vec<&'a [markdown::Item]>, PhantomData<fn() -> M>);
        impl<'a, M> Column<'a, M> {
            pub fn new() -> Self { Self(Vec::new(), PhantomData) }
            pub fn push(mut self, child: impl Into<Element<'a, M>>) -> Self {
                self.0.extend(child.into().0);
                self
            }
        }
        impl<'a, M> From<Column<'a, M>> for Element<'a, M> {
            fn from(c: Column<'a, M>) -> Self { Element(c.0, PhantomData) }
        }
        pub type Row<'a, M> = Column<'a, M>;

        pub mod markdown {
            use super::*;
            // Mirrors iced_widget 0.14: Item contains RefCell<Arc<...>>, so Item is Send + !Sync!
            #[derive(Debug)]
            pub struct Item {
                pub text: String,
                _cache: RefCell<Arc<str>>,
            }
            impl Drop for Item {
                fn drop(&mut self) { LIVE_ITEMS.fetch_sub(1, Ordering::SeqCst); }
            }
            #[derive(Clone, Copy)]
            pub struct Settings;
            impl From<Theme> for Settings { fn from(_: Theme) -> Self { Settings } }
            #[allow(dead_code)]
            impl Settings {
                pub fn with_text_size(_size: f32, _theme: Theme) -> Self { Settings }
            }
            pub fn parse(source: &str) -> impl Iterator<Item = Item> + '_ {
                source.lines().map(|l| {
                    LIVE_ITEMS.fetch_add(1, Ordering::SeqCst);
                    Item { text: l.to_owned(), _cache: RefCell::new(Arc::from(l)) }
                })
            }
            pub fn view<'a>(items: &'a [Item], _s: impl Into<Settings>) -> Element<'a, String> {
                Element(vec![items], PhantomData)
            }
        }
    }
}

${emittedMods}
${paramsStructs}
${cacheImplCode}
${emittedViews}

fn assert_send<T: Send>() {}

fn main() {
    assert_send::<__DrakiMarkdownCache>();
    let mut cache = __DrakiMarkdownCache::default();
    let router = Router;
    let theme = ThemeContext { mode: ThemeMode::Dark };
    let anim = AnimClock;
    let layout_state = layout_root::State::default();
    let home_state = page_home::State::default();
    let docs_state = page_docs::State::default();
    let slot_state = slot_sidebar_home::State::default();
    let err_state = boundary_error::State::default();

    {
        // Execute ALL 8 real generated view_* functions within one 'a borrow frame:
        let side = view_slot_sidebar_home(&slot_state, &router, theme, anim, &cache)
            .map(|_| AppMessage::Noop);
        let home = view_page_home(&home_state, &router, theme, anim, &cache)
            .map(|_| AppMessage::Noop);
        let root_el = view_layout_root(&layout_state, &router, theme, anim, &cache, home, side);
        let docs_el = view_page_docs(
            &docs_state,
            DocsParams { slug: "intro" },
            &router,
            theme,
            anim,
            &cache,
        );
        let fb_el = view_slot_sidebar_default(&router, theme, anim, &cache);
        let nf_el = view_boundary_notfound(&router, theme, anim, &cache);
        let ld_el = view_boundary_loading(BoundaryLoadingParams { slug: "intro" }, &router, theme, anim, &cache);
        let er_el = view_boundary_error(&err_state, BoundaryErrorParams { slug: "intro" }, &router, theme, anim, &cache);

        assert_eq!(docs_el.0[0][0].text, "# Static Docs Header");
        assert_eq!(docs_el.0[1][0].text, "# Docs: intro");
        assert_eq!(fb_el.0[0][0].text, "_Sidebar fallback_");
        assert_eq!(nf_el.0[0][0].text, "## 404 Not Found");
        assert_eq!(ld_el.0[0][0].text, "_Loading docs..._");
        assert_eq!(er_el.0[0][0].text, "**Boundary Error**");
        assert_eq!(root_el.0.len(), 5);

        // Overflow 64-entry LRU in the same 'a frame to verify retired slices stay live:
        let mut held = Vec::new();
        for i in 0..80 {
            let s = format!("# Overflow {i}");
            held.push(cache.get(&s));
        }
        assert_eq!(held[0][0].text, "# Overflow 0");
        assert_eq!(held[79][0].text, "# Overflow 79");
        assert!(cache.entries.borrow().retired.len() >= 16);
    }

    let before_reclaim = LIVE_ITEMS.load(Ordering::SeqCst);
    cache.reclaim();
    let after_reclaim = LIVE_ITEMS.load(Ordering::SeqCst);
    assert!(after_reclaim < before_reclaim, "reclaim() must drop retired slices");
    assert_eq!(cache.entries.borrow().retired.len(), 0);

    drop(cache);
    assert_eq!(LIVE_ITEMS.load(Ordering::SeqCst), 0, "Drop must free 100% of cached Items");
}
`,
        "utf8",
      );
      const compile = spawnSync("rustc", ["--edition", "2024", rsPath, "-o", binPath], {
        encoding: "utf8",
      });
      assert.ifError(compile.error);
      assert.equal(compile.status, 0, `rustc failed on generated markdown views:\n${compile.stderr}`);
      const run = spawnSync(binPath, [], { encoding: "utf8" });
      assert.ifError(run.error);
      assert.equal(run.status, 0, `md_check execution failed:\n${run.stderr}`);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("3. outlines a 45-arm <Show> chain and large single arms into #[inline(never)] helpers while isolating <For> closures, CSE hoist pools, and layout slots", () => {
    const code = emitPage(() => {
      const [section] = useUiState("s0", "section");
      return jsx(Column, {
        class: "w-full h-full",
        children: showChain(
          (i) => section.eq(`s${i}`),
          45,
          (i) => bigArm(i),
        ),
      });
    });
    assertValidRustSyntax(code);

    const helperDefs = countMatches(
      code,
      /#\[inline\(never\)\]\n(?:#\[allow\([^\]]*\)\]\n)+fn __draki_view_sub_page_home_\d+<'a>\(/g,
    );
    assert.ok(
      helperDefs >= 45,
      `expected >= 45 outlined helpers for 45-arm <Show>, got ${helperDefs}`,
    );

    const viewSig =
      /fn view_page_home<'a>\(\n([\s\S]*?)\) -> (iced::Element<'a, [^\n{]+>) \{/.exec(code);
    const helperSig =
      /fn __draki_view_sub_page_home_0<'a>\(\n([\s\S]*?)\) -> (iced::Element<'a, [^\n{]+>) \{/.exec(
        code,
      );
    assert.ok(viewSig && helperSig);
    assert.equal(helperSig[1], viewSig[1]);
    assert.equal(helperSig[2], viewSig[2]);
    assert.ok(code.includes("__draki_view_sub_page_home_0(state, router, theme_mode, anim)"));

    const viewBody = sliceRustBlock(code, "fn view_page_home<'a>(");
    assert.ok(!viewBody.includes("Section 7 row 3"), "inlined arm body must move out of view fn");

    // A single huge arm exceeding OUTLINE_ROOT_THRESHOLD is outlined even in a 1-arm <Show>.
    const singleHuge = emitPage(() => {
      const [open] = useUiState(true, "open");
      return jsx(Column, {
        children: jsx(Show, { when: open, children: bigArm(0, 12) }),
      });
    });
    assertValidRustSyntax(singleHuge);
    assert.ok(
      countMatches(singleHuge, /fn __draki_view_sub_page_home_\d+<'a>\(/g) >= 1,
      "single huge arm must outline",
    );

    // Small chains below OUTLINE_ROOT_THRESHOLD stay inline.
    const manyTinyArms = emitPage(() => {
      const [section] = useUiState("a", "section");
      return jsx(Column, {
        children: showChain(
          (i) => section.eq(`s${i}`),
          6,
          (i) => jsx(Text, { children: `Tiny ${i}` }),
        ),
      });
    });
    assertValidRustSyntax(manyTinyArms);
    assert.ok(!manyTinyArms.includes("__draki_view_sub_"));

    // Locally bound `__draki_d0` temporaries inside an arm DO outline cleanly.
    const locallyBoundDraki = emitPage(() => {
      const [section] = useUiState("s0", "section");
      const [active] = useUiState(false, "active");
      return jsx(Column, {
        children: showChain(
          (i) => section.eq(`s${i}`),
          4,
          (i) =>
            jsx(Container, {
              "data-active": active,
              class: "p-2 bg-zinc-900 data-[active=true]:bg-blue-600",
              children: bigArm(i),
            }),
        ),
      });
    });
    assertValidRustSyntax(locallyBoundDraki);
    assert.ok(
      countMatches(locallyBoundDraki, /fn __draki_view_sub_page_home_\d+<'a>\(/g) >= 4,
      "data-styled arms must outline cleanly",
    );

    // <For>-scoped arms never lift into top-level helpers; instead they isolate via __draki_outline.
    const inLoop = emitPage(() => {
      const [items] = useUiState(["a", "b"], "items");
      const [section] = useUiState("s0", "section");
      return jsx(For, {
        each: items,
        children: () =>
          jsx(Column, {
            children: showChain(
              (i) => section.eq(`s${i}`),
              5,
              (i) => bigArm(i),
            ),
          }),
      });
    });
    assertValidRustSyntax(inLoop);
    // The outer `<For>` itself may be outlined (at most 1 helper), but the 5 inner `<Show>` arms
    // inside the loop MUST use `__draki_outline` rather than lifting into top-level helpers.
    const inLoopTopHelpers = countMatches(inLoop, /fn __draki_view_sub_page_home_\d+<'a>\(/g);
    assert.ok(
      inLoopTopHelpers <= 1,
      `arms inside <For> must not lift into top-level helpers (got ${inLoopTopHelpers})`,
    );
    assert.ok(
      countMatches(inLoop, /__draki_outline\(\|\| -> iced::Element<'a, _> \{/g) >= 5,
      "heavy <Show> arms inside <For> isolate Debug stack via #[inline(never)] __draki_outline",
    );

    // Arms using repeated filter expressions outline with isolated per-helper hoist pools (zero unbound parent __draki_cN).
    const hoisted = emitPage(() => {
      const [items] = useUiState(["alpha", "beta"], "items");
      const [query] = useUiState("", "query");
      const [section] = useUiState("s0", "section");
      const filtered = items.filter((item) => item.containsCi(query));
      return jsxs(Column, {
        children: [
          jsx(Text, { children: filtered.len() }),
          showChain(
            (i) => section.eq(`s${i}`),
            5,
            (i) =>
              i % 2 === 0
                ? jsxs(Column, { children: [bigArm(i), jsx(Text, { children: filtered.len() })] })
                : bigArm(i),
          ),
        ],
      });
    });
    assertValidRustSyntax(hoisted);
    assert.ok(
      countMatches(hoisted, /fn __draki_view_sub_page_home_\d+<'a>\(/g) >= 5,
      "all 5 arms outline safely with per-helper hoist isolation",
    );
    for (const m of hoisted.matchAll(/fn __draki_view_sub_page_home_\d+<'a>\([\s\S]*?\n\}\n/g)) {
      const refs = new Set(m[0].match(/\b__draki_c\d+\b/g) ?? []);
      for (const ident of refs) {
        assert.ok(
          m[0].includes(`let ${ident} =`),
          `outlined helper must never reference unbound parent CSE binding ${ident}`,
        );
      }
    }

    // Layout outlining drops by-value Element slot params and keeps {children} in view_layout_root.
    const layoutIr = runWithEvalContext({}, (ctx) => {
      const [tab] = useUiState("t0", "tab");
      const slot = {
        [Symbol.for("draki.hnode")]: true,
        tag: "Slot",
        spec: { tag: "Slot", allowedProps: new Set(["name"]) },
        rawProps: { name: "children" },
        rawChildren: [],
      };
      const root = validateAndLowerNode(
        jsx(Column, {
          children: showChain(
            (i) => tab.eq(`t${i}`),
            6,
            (i) => (i === 0 ? jsxs(Column, { children: [bigArm(0), slot] }) : bigArm(i)),
          ),
        }) as Parameters<typeof validateAndLowerNode>[0],
        { allowSlot: true, expectedSlots: ["children"] },
      );
      return { root, local_states: ctx.localStates.decls };
    });
    const pageIr = evalPageIr(() => jsx(Text, { children: "home" }));
    const layoutCode = generateAppRouterRs(
      singlePageTree(pageIr, { layout: layoutIr }),
      "/tmp/draki-iced-perf/src/generated",
    );
    assertValidRustSyntax(layoutCode);
    assert.ok(
      countMatches(layoutCode, /fn __draki_view_sub_layout_root_\d+<'a>\(/g) >= 5,
      "non-slot layout arms must outline",
    );
    const layoutHelperSig =
      /fn __draki_view_sub_layout_root_0<'a>\(\n([\s\S]*?)\) -> iced::Element<'a, AppMessage> \{/.exec(
        layoutCode,
      );
    assert.ok(layoutHelperSig);
    assert.ok(!layoutHelperSig[1]!.includes("children: iced::Element"));
    assert.ok(
      /fn view_layout_root<'a>\([\s\S]*?children: iced::Element<'a, AppMessage>,/.test(layoutCode),
    );
    const layoutViewBody = sliceRustBlock(layoutCode, "fn view_layout_root<'a>(");
    assert.match(layoutViewBody, /\.push\(\s*children\s*\)/);
  });

  test("4. static <Svg> icons deduplicate identical XML and separate distinct XML as LazyLock<iced::widget::svg::Handle>", () => {
    const iconCircle = '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>';
    const iconRect = '<svg viewBox="0 0 16 16"><rect width="10" height="10"/></svg>';
    const circleConst = `SVG_ICON_${createHash("sha256").update(iconCircle, "utf8").digest("hex").slice(0, 8).toUpperCase()}`;
    const rectConst = `SVG_ICON_${createHash("sha256").update(iconRect, "utf8").digest("hex").slice(0, 8).toUpperCase()}`;
    const code = emitPage(() =>
      jsxs(Row, {
        children: [
          jsx(Svg, { content: iconCircle, class: "w-4 h-4" }),
          jsx(Svg, { content: iconCircle, class: "w-5 h-5" }),
          jsx(Svg, { content: iconRect, class: "w-4 h-4" }),
        ],
      }),
    );
    assertValidRustSyntax(code);
    const declMatches = [
      ...code.matchAll(
        /static (SVG_ICON_[0-9A-F]{8}): std::sync::LazyLock<iced::widget::svg::Handle> = std::sync::LazyLock::new\(\|\| iced::widget::svg::Handle::from_memory\(/g,
      ),
    ].map((m) => m[1]!);
    assert.deepEqual(declMatches, [circleConst, rectConst].sort());
    const view = sliceRustBlock(code, "fn view_page_home<'a>(");
    assert.equal(countMatches(view, new RegExp(`iced::widget::svg\\(${circleConst}\\.clone\\(\\)\\)`, "g")), 2);
    assert.equal(countMatches(view, new RegExp(`iced::widget::svg\\(${rectConst}\\.clone\\(\\)\\)`, "g")), 1);
    assert.ok(!view.includes("Handle::from_memory"));
  });

  test("5. hoists loop-invariant <For> ops and emits zero-alloc .trim() and select_str if-expressions with safe owned fallbacks", () => {
    const code = emitPage(() => {
      const [query, setQuery] = useUiState("  Ada  ", "query");
      const [nick] = useUiState("", "nick");
      const [flag] = useUiState(false, "flag");
      const [items] = useUiState(["alpha", "beta"], "items");
      return jsxs(Column, {
        children: [
          // Borrowed &str in Text + AsRef<str> op args: zero draki_ops::str_trim calls.
          jsx(Text, { children: query.trim() }),
          jsx(Show, { when: nick.trim().isEmpty(), children: jsx(Text, { children: "Blank" }) }),
          jsx(Text, { children: query.trim().toLower() }),
          // Owned String payload position: single String::from(borrowed.trim()) allocation.
          jsx(Button, { onClick: setQuery(query.trim()), children: "SaveTrim" }),
          // Static & borrowed select_str fast paths + temporary-arm owned fallback.
          jsx(Text, { children: flag.select("Active", "Idle") }),
          jsx(Text, { children: flag.select(query.trim(), "Fallback") }),
          jsx(Text, { children: flag.select(nick.toLower(), "Idle") }),
          jsx(Show, {
            when: flag.select("A", "B").eq(nick),
            children: jsx(Text, { children: "Eq" }),
          }),
          // Loop-invariant CSE hoisting inside <For>.
          jsx(For, {
            each: items,
            children: (item: StrExpr) =>
              jsxs(Row, {
                children: [
                  jsx(Text, { children: nick.toUpper() }),
                  jsx(Show, {
                    when: item.containsCi(query.toLower()),
                    children: jsx(Text, { children: item.toLower() }),
                  }),
                  jsx(Show, {
                    when: flag,
                    children: jsx(Text, { children: nick.concat("!") }),
                  }),
                ],
              }),
          }),
        ],
      });
    });
    assertValidRustSyntax(code);
    const view = sliceRustBlock(code, "fn view_page_home<'a>(");

    assert.ok(!view.includes("draki_ops::str_trim"), `unexpected draki_ops::str_trim in:\n${view}`);
    assert.ok(view.includes("iced::widget::text(AsRef::<str>::as_ref(&state.query).trim())"));
    assert.ok(view.includes("draki_ops::str_is_empty(AsRef::<str>::as_ref(&state.nick).trim())"));
    assert.ok(
      view.includes(
        "iced::widget::text(draki_ops::str_to_lower(AsRef::<str>::as_ref(&state.query).trim()))",
      ),
    );
    assert.ok(view.includes("String::from(AsRef::<str>::as_ref(&state.query).trim())"));
    assert.ok(view.includes('if state.flag { "Active" } else { "Idle" }'));
    assert.ok(
      view.includes(
        'if state.flag { AsRef::<str>::as_ref(&state.query).trim() } else { "Fallback" }',
      ),
    );
    assert.ok(
      view.includes(
        'draki_ops::select_str(state.flag, draki_ops::str_to_lower(&state.nick), "Idle")',
      ),
    );
    assert.ok(view.includes('draki_ops::str_eq(if state.flag { "A" } else { "B" }, &state.nick)'));

    // Loop-invariant `nick.toUpper()` and maximal sub-expression `query.toLower()` precede `.iter().map(`.
    const upperHoist = view.match(/let (__draki_c\d+) = draki_ops::str_to_upper\(&state\.nick\);/);
    const lowerHoist = view.match(/let (__draki_c\d+) = draki_ops::str_to_lower\(&state\.query\);/);
    assert.ok(upperHoist && lowerHoist, `expected hoisted loop-invariant lets in:\n${view}`);
    const iterIdx = view.indexOf("state.items.iter()");
    assert.ok(view.indexOf(upperHoist[0]) < iterIdx);
    assert.ok(view.indexOf(lowerHoist[0]) < iterIdx);
    assert.doesNotMatch(view, /let __draki_c\d+ = draki_ops::str_concat/);
    assert.doesNotMatch(view, /let __draki_c\d+ = draki_ops::str_contains_ci/);
  });

  test("6. defers allocating click actions via .on_press_with(move || ...) while keeping unit/Copy and local-borrow fallbacks on .on_press(...)", () => {
    const page = (
      segments: PageIrEntry["segments"],
      variantName: string,
      ir: PageIr,
    ): PageIrEntry => ({
      segments,
      tsxPath: `/tmp/draki-iced-onpress/app/${variantName}/page.tsx`,
      variantName,
      moduleName: `page_${variantName.toLowerCase()}`,
      appMsgVariant: `Page${variantName}`,
      viewFnName: `view_page_${variantName.toLowerCase()}`,
      params: [],
      layoutIndices: [],
      ir,
    });

    const homeIr = evalPageIr(() => {
      const [count, setCount] = useUiState(0, "count");
      const [draft, setDraft] = useUiState("", "draft");
      const [items, setItems] = useUiState(["alpha", "beta"], "items");
      const theme = useTheme();
      const upperDraft = draft.toUpper();
      return jsxs(Column, {
        children: [
          jsx(Text, { children: count }),
          jsx(Text, { children: upperDraft }),
          // Unit / Copy variants -> eager .on_press(...)
          jsx(Button, { onClick: setCount.inc(1), children: "Inc" }),
          jsx(Button, { onClick: theme.toggle, children: "Theme" }),
          jsx(Link, { back: true, children: "Back" }),
          // Allocating variants -> lazy .on_press_with(move || ...)
          jsx(Link, { href: "/docs", children: "Docs" }),
          jsx(Button, {
            onClick: batch(setCount.inc(1), theme.toggle),
            children: "BatchToggle",
          }),
          jsx(Button, { onClick: setDraft(draft.concat("!")), children: "AppendBang" }),
          // Hoisted local `__draki_c0` capture -> borrow-safety fallback to eager .on_press(...)
          jsx(Button, { onClick: setDraft(upperDraft), children: "UseHoisted" }),
          jsx(For, {
            each: items,
            children: (item: StrExpr, idx) =>
              jsxs(Row, {
                children: [
                  // Copy usize payload -> eager .on_press(...)
                  jsx(Button, { onClick: setItems.removeAt(idx), children: "Del" }),
                  // &'a loop item String clone -> lazy .on_press_with(move || ...)
                  jsx(Button, { onClick: setDraft(item), children: item }),
                  jsx(Link, { href: "/docs", children: "Jump" }),
                ],
              }),
          }),
          // Filtered <For> with local/owned loop item -> borrow-safety fallback to eager .on_press(...)
          jsx(For, {
            each: items.filter((it) => it.containsCi(draft)),
            children: (filteredItem: StrExpr) =>
              jsx(Button, { onClick: setDraft(filteredItem), children: filteredItem }),
          }),
        ],
      });
    });
    const docsIr = evalPageIr(() => jsx(Text, { children: "Docs" }), "app/docs/page.tsx");
    const code = generateAppRouterRs(
      {
        appDir: "/tmp/draki-iced-onpress/app",
        layouts: [],
        parallelSlots: [],
        pages: [page([], "Home", homeIr), page([{ kind: "static", name: "docs" }], "Docs", docsIr)],
      },
      "/tmp/draki-iced-onpress/src/generated",
    );
    assertValidRustSyntax(code);
    const view = sliceRustBlock(code, "fn view_page_home<'a>(");

    // Lazy allocating clicks
    assert.match(
      view,
      /\.on_press_with\(move \|\| RouteEvent::Router\(RouterMessage::Push\(Location::parse\("\/docs"\)\)\)\)/,
    );
    assert.match(view, /\.on_press_with\(move \|\| RouteEvent::Batch\(vec!\[/);
    assert.match(view, /\.on_press_with\(move \|\| RouteEvent::Local\([^)]*draki_ops::str_concat\(/);
    assert.match(
      view,
      /\.on_press_with\(move \|\| RouteEvent::Local\([^)]*AsRef::<str>::as_ref\(&item\)\.to_string\(\)\)\)/,
    );
    assert.doesNotMatch(view, /\.on_press\([^)]*Location::parse/);

    // Eager unit / Copy clicks
    assert.match(view, /\.on_press\(RouteEvent::Local\(page_home::Message::IncCount\)\)/);
    assert.match(view, /\.on_press\(RouteEvent::Theme\(ThemeMessage::Toggle\)\)/);
    assert.match(view, /\.on_press\(RouteEvent::Router\(RouterMessage::Back\)\)/);
    assert.match(
      view,
      /\.on_press\(RouteEvent::Local\(page_home::Message::[A-Za-z0-9_]+\(index\)\)\)/,
    );

    // Borrow-safety eager fallbacks for hoisted `__draki_c*` and local/owned filtered loop items
    assert.match(view, /\.on_press\(RouteEvent::Local\([^)]*__draki_c\d+\.clone\(\)\)\)/);
    assert.doesNotMatch(view, /\.on_press_with\([^)]*__draki_c\d+/);
  });

  test("7. emits non-capturing ZST .style(|theme| ...) if/else branches for single-rule data-[...]: on Container, Button, and Text", () => {
    const code = emitPage(() => {
      const [active, setActive] = useUiState(false, "active");
      return jsxs(Column, {
        children: [
          jsx(Container, {
            "data-active": active,
            class: "p-3 bg-zinc-900 data-[active=true]:bg-blue-600",
            children: jsx(Text, {
              "data-active": active,
              class: "text-zinc-400 data-[active=true]:text-white",
              children: "Label",
            }),
          }),
          jsx(Button, {
            "data-active": active,
            class: "bg-zinc-800 data-[active=true]:bg-emerald-600",
            onClick: setActive.toggle,
            children: "Toggle",
          }),
        ],
      });
    });
    assertValidRustSyntax(code);
    const view = sliceRustBlock(code, "fn view_page_home<'a>(");

    assert.ok(
      !view.includes(".style(move |"),
      `single-rule data-[...]: must not emit move closure:\n${view}`,
    );
    assert.equal(countMatches(view, /let __draki_el = /g), 3);
    assert.match(
      view,
      /if __draki_d0 \{ __draki_el\.style\(\|_theme\| \{ let mut style = [^;]+; style\.background = Some\([^;]+\); style \}\) \} else \{ __draki_el\.style\(\|_theme\| \{ iced::widget::container::Style \{[^}]+\} \}\) \}/,
    );
    assert.match(
      view,
      /if __draki_d0 \{ __draki_el\.style\(\|_theme: &iced::Theme\| \{ let mut style = [^;]+; style\.color = Some\([^;]+\); style \}\) \} else \{ __draki_el\.style\(\|_theme: &iced::Theme\| \{ iced::widget::text::Style \{[^}]+\} \}\) \}/,
    );
    assert.match(
      view,
      /if __draki_d0 \{ __draki_el\.style\(\|_theme, _status\| \{ let mut base = [^;]+; base\.background = Some\([^;]+\); base \}\) \} else \{ __draki_el\.style\(\|_theme, _status\| \{ iced::widget::button::Style \{[^}]+\} \}\) \}/,
    );
  });

  test("8. emits zero-alloc Route::is_known_pathname equivalent to Route::match_pathname across all route kinds and uses it in render_surface and compute_title", () => {
    const mkPage = (
      segments: PageIrEntry["segments"],
      variantName: string,
      params: string[],
      withTitle = false,
    ): PageIrEntry => ({
      segments,
      tsxPath: `/tmp/draki-iced-routes/app/${variantName}/page.tsx`,
      variantName,
      moduleName: `page_${variantName.toLowerCase()}`,
      appMsgVariant: `Page${variantName}`,
      viewFnName: `view_page_${variantName.toLowerCase()}`,
      params,
      layoutIndices: [],
      ir: evalPageIr(() => {
        const [count] = useUiState(0, "count");
        if (withTitle) useWindowTitle("Home ", count);
        return jsx(Text, { children: variantName });
      }),
    });

    const tree: AppIrTree = {
      appDir: "/tmp/draki-iced-routes/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        mkPage([], "Home", [], true),
        mkPage(
          [
            { kind: "static", name: "blog" },
            { kind: "dynamic", name: "slug" },
          ],
          "BlogPost",
          ["slug"],
        ),
        mkPage(
          [
            { kind: "static", name: "docs" },
            { kind: "catch_all", name: "path" },
          ],
          "Docs",
          ["path"],
        ),
        mkPage(
          [
            { kind: "static", name: "shop" },
            { kind: "optional_catch_all", name: "rest" },
          ],
          "Shop",
          ["rest"],
        ),
      ],
    };

    const code = generateAppRouterRs(tree, "/tmp/draki-iced-routes/src/generated");
    assertValidRustSyntax(code);

    const known = sliceRustBlock(code, "pub fn is_known_pathname(pathname: &str) -> bool {");
    assert.ok(!known.includes(".collect"));
    assert.ok(!known.includes("Vec"));
    assert.ok(!known.includes("to_string"));

    const renderSurface = sliceRustBlock(code, "fn render_surface<'a>(");
    assert.ok(!renderSurface.includes("current_route::<Route>()"));
    assert.ok(renderSurface.includes("if !Route::is_known_pathname(router.pathname()) {"));

    const computeTitle = sliceRustBlock(code, "fn compute_title(");
    assert.ok(!computeTitle.includes("current_route::<Route>()"));
    assert.ok(computeTitle.includes("if !Route::is_known_pathname(router.pathname()) {"));

    // Compile the generated `Route` enum + `impl Route` with `rustc` and verify exact behavioral
    // equivalence `Route::is_known_pathname(p) == Route::match_pathname(p).is_some()`.
    const routeEnum = sliceRustBlock(code, "pub enum Route {");
    const routeImpl = sliceRustBlock(code, "impl Route {");
    const dir = mkdtempSync(join(tmpdir(), "draki-route-known-"));
    try {
      const rsPath = join(dir, "route_check.rs");
      const binPath = join(dir, "route_check");
      writeFileSync(
        rsPath,
        `#![deny(warnings)]
#[derive(Debug, Clone, PartialEq, Eq)]
${routeEnum}
#[allow(dead_code)]
${routeImpl}

fn main() {
    let cases = [
        "", "/", "///",
        "/blog", "/blog/", "/blog/hello", "/blog/hello/", "/blog//hello", "/blog/a/b",
        "/docs", "/docs/", "/docs/a", "/docs/a/b/c", "/docs/a//b", "/docs//a",
        "/shop", "/shop/", "/shop/item", "/shop/a/b", "/shop/a//b", "/shop//a",
        "/unknown", "/blogx/1", "/shops/1",
    ];
    for path in cases {
        assert_eq!(
            Route::is_known_pathname(path),
            Route::match_pathname(path).is_some(),
            "Route::is_known_pathname mismatch on {:?}",
            path,
        );
    }
}
`,
        "utf8",
      );
      const compile = spawnSync("rustc", ["--edition", "2024", rsPath, "-o", binPath], {
        encoding: "utf8",
      });
      assert.ifError(compile.error);
      assert.equal(
        compile.status,
        0,
        `rustc failed on Route::is_known_pathname:\n${compile.stderr}`,
      );
      const run = spawnSync(binPath, [], { encoding: "utf8" });
      assert.ifError(run.error);
      assert.equal(run.status, 0, `route_check failed:\n${run.stderr}`);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("9. targeted allocation cleanups: stack [Span; N], borrowed <Select>, borrowed scoped_by_key .get(&str) with numeric fallback, text normalization, and String getter .to_string() elision", () => {
    const model = createContractModelProxy<{
      summary: () => StrExpr;
      hoisted_title: () => StrExpr;
      badge: () => StrExpr;
      count: () => unknown;
    }>({
      getters: {
        summary: { kind: "str" },
        hoisted_title: { kind: "str" },
        badge: { kind: "str" },
        count: { kind: "num" },
      },
    });
    const ping = createContractAction("Ping");

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "PerfData",
      messageName: "PerfMsg",
      enums: [],
      fields: [],
      methods: [
        { name: "summary", kind: "getter", params: [], returnRustType: "String", returnTsType: "string" },
        {
          name: "hoisted_title",
          kind: "getter",
          params: [],
          returnRustType: "String",
          returnTsType: "string",
        },
        {
          name: "badge",
          kind: "getter",
          params: [],
          returnRustType: "&'static str",
          returnTsType: "string",
        },
        { name: "count", kind: "getter", params: [], returnRustType: "usize", returnTsType: "number" },
        { name: "ping", kind: "action", params: [] },
      ],
    };

    const code = emitPage(() => {
      const [options] = useUiState(["Rust", "TypeScript"], "options");
      const [selected, setSelected] = useUiState("Rust", "selected");
      const [rows] = useUiState(
        [
          { id: "row-a", label: "Alpha" },
          { id: "row-b", label: "Beta" },
        ],
        "rows",
      );
      const [numRows] = useUiState(
        [
          { id: 1, label: "One" },
          { id: 2, label: "Two" },
        ],
        "numRows",
      );
      return jsxs(Column, {
        children: [
          // Stack [Span; N] in RichText and decorated Text
          jsxs(RichText, {
            children: [
              jsx(Span, { class: "font-bold", children: "Bold " }),
              jsx(Span, { class: "underline", children: "Under" }),
            ],
          }),
          jsx(Text, { class: "line-through", children: "Old" }),
          // <Select> borrows Some(&state.ui.selected)
          jsx(Select, { options, value: selected, onChange: setSelected }),
          // String-keyed <For> scoped_by_key borrows &str; numeric-keyed <For> safely converts
          jsx(For, {
            each: rows,
            key: (item: { id: unknown }) => item.id,
            children: (item: { label: unknown }) => {
              const [open, setOpen] = useUiState(false, "open");
              return jsx(Button, {
                onClick: setOpen.toggle,
                children: [item.label, open.select(" -", " +")],
              });
            },
          }),
          jsx(For, {
            each: numRows,
            key: (item: { id: unknown }) => item.id,
            children: (item: { label: unknown }) => {
              const [checked, setChecked] = useUiState(false, "checked");
              return jsx(Button, {
                onClick: setChecked.toggle,
                children: [item.label, checked.select(" *", "")],
              });
            },
          }),
          // Empty/adjacent text normalization -> single literal / single child / empty ""
          jsx(Text, { children: ["", "Hello ", "World", ""] }),
          jsx(Text, { children: ["", selected, ""] }),
          jsx(Text, { children: ["", ""] }),
          // Contract String & &'static str getters skip redundant .to_string(); hoisted String getter clones
          jsx(Text, { children: model.summary() }),
          jsx(Text, { children: model.hoisted_title() }),
          jsx(Text, { children: model.hoisted_title() }),
          jsx(Text, { children: model.badge() }),
          jsx(Text, { children: model.count() as StrExpr }),
          jsx(Button, { onClick: ping, children: "Ping" }),
        ],
      });
    }, contract);
    assertValidRustSyntax(code);
    const view = sliceRustBlock(code, "fn view_page_home<'a>(");

    // 1. Stack [Span; N] (no vec![iced::widget::span...])
    assert.ok(!/rich_text[^(\n]*\(vec!\[iced::widget::span/.test(view));
    assert.ok(view.includes('iced::widget::rich_text::<(), _, _, _>([iced::widget::span("Bold ")'));
    assert.ok(
      view.includes(
        'iced::widget::rich_text::<(), _, _, _>([iced::widget::span("Old").strikethrough(true)])',
      ),
    );

    // 2. <Select> borrows state field
    assert.ok(
      view.includes("iced::widget::pick_list(&state.ui.options[..], Some(&state.ui.selected),"),
    );

    // 3. scoped_by_key .get(&str) for string keys; safe &item.id.to_string() for integer keys
    assert.ok(
      view.includes("state.ui.open.get(AsRef::<str>::as_ref(&item.id)).copied().unwrap_or(false)"),
    );
    assert.ok(view.includes("state.ui.checked.get(&item.id.to_string()).copied().unwrap_or(false)"));

    // 4. Empty & adjacent static text children normalized
    assert.ok(view.includes('iced::widget::text("Hello World")'));
    assert.ok(view.includes("iced::widget::text(&state.ui.selected)"));
    assert.ok(view.includes('iced::widget::text("")'));
    assert.ok(!view.includes('format!("Hello World"'));

    // 5. String & &'static str getters skip redundant .to_string(); hoisted String getter clones
    assert.ok(view.includes("iced::widget::text(state.data.summary())"));
    assert.ok(!view.includes("state.data.summary().to_string()"));
    assert.ok(view.includes("let __draki_c0 = state.data.hoisted_title();"));
    assert.equal(countMatches(view, /iced::widget::text\(__draki_c0\.clone\(\)\)/g), 2);
    assert.ok(view.includes("iced::widget::text(state.data.badge())"));
    assert.ok(!view.includes("state.data.badge().to_string()"));
    assert.ok(view.includes("iced::widget::text(state.data.count().to_string())"));
  });
});
