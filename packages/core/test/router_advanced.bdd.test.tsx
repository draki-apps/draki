/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { defineFeatureSuite, tableMaps, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import { generateGpuiAppRs } from "../../gpui-core/src/index.ts";
import { generateAppRouterRs } from "../../iced-core/src/index.ts";
import {
  StaticEvalError,
  clearStylePluginCache,
  getActiveStylePlugin,
  matchHrefToRoute,
  setActiveStylePlugin,
  type AppIrTree,
  type StylePlugin,
} from "../src/index.ts";
import { discoverAndEvaluateAppTree } from "../src/router.ts";
import { mockStylePlugin } from "./mock_style_plugin.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const featurePath = resolve(__dirname, "../../../tests/bdd/features/13_app_router_advanced.feature");
const coreEntry = resolve(__dirname, "../src/index.ts");
const jsxEntry = resolve(__dirname, "../src/jsx-runtime.ts");

function layoutModule(label: string): string {
  return `import { Column, Text } from ${JSON.stringify(coreEntry)};
import { jsx, jsxs } from ${JSON.stringify(jsxEntry)};
export default function Layout({ children }: { children: unknown }) {
  return jsxs(Column, { children: [jsx(Text, { children: ${JSON.stringify(label)} }), children] });
}
`;
}

function pageModule(label: string): string {
  return `import { Text } from ${JSON.stringify(coreEntry)};
import { jsx } from ${JSON.stringify(jsxEntry)};
export default function Page() {
  return jsx(Text, { children: ${JSON.stringify(label)} });
}
`;
}

function paramPageModule(paramName: string): string {
  return `import { Text, useParams } from ${JSON.stringify(coreEntry)};
import { jsx } from ${JSON.stringify(jsxEntry)};
export default function Page() {
  const params = useParams<{ ${paramName}: string }>();
  return jsx(Text, { children: params.${paramName} });
}
`;
}

function errorBoundaryModule(): string {
  return `import { Button, Column, Text, useRoute } from ${JSON.stringify(coreEntry)};
import { jsx, jsxs } from ${JSON.stringify(jsxEntry)};
export default function DocsError() {
  const route = useRoute();
  return jsxs(Column, {
    children: [
      jsx(Text, { children: route.errorMessage }),
      jsx(Button, { onClick: route.clearError, children: "Retry" }),
    ],
  });
}
`;
}

async function writeAppFile(rootDir: string, relFile: string, content: string): Promise<void> {
  const full = join(rootDir, relFile);
  await mkdir(dirname(full), { recursive: true });
  await writeFile(full, content, "utf8");
}

function extractBlock(rs: string, marker: string, nextMarker: string): string {
  const start = rs.indexOf(marker);
  assert.ok(start >= 0, `expected Rust block marker: ${marker}`);
  const end = rs.indexOf(nextMarker, start + marker.length);
  return end > start ? rs.slice(start, end) : rs.slice(start);
}

function assertValidRustSyntax(code: string, label: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(`rustfmt failed to spawn for ${label}: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `${label} failed rustfmt syntax check:\n${res.stderr}`);
}

interface RouterAdvancedWorld {
  savedStylePlugin: StylePlugin | null;
  rootDir?: string;
  appDir?: string;
  tree?: AppIrTree;
  generatedRs?: string;
  generatedGpuiRs?: string;
  discoveryError?: unknown;
  lastUnmatchedPath?: string;
}

async function ensureAppDir(world: RouterAdvancedWorld): Promise<string> {
  if (!world.rootDir) {
    world.rootDir = await mkdtemp(join(tmpdir(), "draki-router-adv-bdd-"));
    world.appDir = join(world.rootDir, "app");
    await mkdir(world.appDir, { recursive: true });
  }
  return world.rootDir;
}

const ROUTER_BOUNDARY_HANDLERS = {
  Iced: {
    setLoading:
      /RouterMessage::SetLoading\(loading\)\s*=>\s*\{\s*self\.router\.set_loading\(loading\);\s*false\s*\}/,
    setError:
      /RouterMessage::SetError\(err\)\s*=>\s*\{\s*self\.router\.set_error\(err\);\s*false\s*\}/,
    clearError:
      /RouterMessage::ClearError\s*=>\s*\{\s*self\.router\.clear_error\(\);\s*false\s*\}/,
  },
  GPUI: {
    setLoading:
      /RouterMessage::SetLoading\(loading\)\s*=>\s*\{\s*if self\.router\.is_loading\(\) != loading \{\s*self\.router\.set_loading\(loading\);\s*__draki_mark_dirty\(\);\s*\}\s*false\s*\}/,
    setError:
      /RouterMessage::SetError\(err\)\s*=>\s*\{\s*if self\.router\.error\(\) != err\.as_deref\(\) \{\s*self\.router\.set_error\(err\);\s*__draki_mark_dirty\(\);\s*\}\s*false\s*\}/,
    clearError:
      /RouterMessage::ClearError\s*=>\s*\{\s*if self\.router\.error\(\)\.is_some\(\) \{\s*self\.router\.clear_error\(\);\s*__draki_mark_dirty\(\);\s*\}\s*false\s*\}/,
  },
} as const;

defineFeatureSuite<RouterAdvancedWorld>(
  featurePath,
  () => {
    const savedStylePlugin = getActiveStylePlugin();
    setActiveStylePlugin(mockStylePlugin);
    return { savedStylePlugin };
  },
  async (world: RouterAdvancedWorld, step: BddStep) => {
    const text = step.text;

    // 1. Single catch-all / optional catch-all file
    const paramFileMatch = text.match(
      /^an app directory with "([^"]+)" reading "params\.([a-zA-Z0-9_]+)"$/,
    );
    if (paramFileMatch) {
      const rootDir = await ensureAppDir(world);
      await writeAppFile(rootDir, paramFileMatch[1]!, paramPageModule(paramFileMatch[2]!));
      return;
    }

    if (text === "the app is compiled and routes are matched") {
      assert.ok(world.appDir && world.rootDir);
      world.tree = await discoverAndEvaluateAppTree(world.appDir);
      world.generatedRs = generateAppRouterRs(world.tree, join(world.rootDir, "out"), {
        devtools: false,
      });
      return;
    }

    const matchVariantSlug = text.match(
      /^"([^"]+)" matches variant "([^"]+)" with slug "([^"]*)"$/,
    );
    if (matchVariantSlug) {
      assert.ok(world.tree && world.generatedRs);
      const [, href, variant, expectedSlug] = matchVariantSlug;
      const matched = matchHrefToRoute(href!, world.tree.pages);
      assert.deepEqual(matched, {
        variantName: variant!,
        params: [["slug", expectedSlug!]],
      });
      assert.ok(world.generatedRs.includes(`Route::${variant!} {`));
      return;
    }

    const doesNotMatch = text.match(/^"([^"]+)" does not match "([^"]+)"$/);
    if (doesNotMatch) {
      assert.ok(world.tree && world.generatedRs);
      const [, href, variant] = doesNotMatch;
      const matched = matchHrefToRoute(href!, world.tree.pages);
      assert.ok(matched === null || matched.variantName !== variant);
      // Confirm generated Rust requires strictly > 1 segment for `/docs/[...slug]`.
      assert.ok(world.generatedRs.includes("segments.len() > 1"));
      return;
    }

    if (text === 'Route::to_pathname reconstructs "/docs/getting-started/install"') {
      assert.ok(world.generatedRs);
      const toPathBlock = extractBlock(
        world.generatedRs,
        "pub fn to_pathname(&self) -> String {",
        "impl DrakiRoute for Route",
      );
      assert.ok(toPathBlock.includes("Route::DocsCatchAllSlug { slug: __draki_param_slug }"));
      assert.ok(toPathBlock.includes('format!("/docs/{}", __draki_rest)'));
      return;
    }

    if (text === 'Route::to_pathname for slug "" returns "/docs" without a trailing slash') {
      assert.ok(world.generatedRs);
      const toPathBlock = extractBlock(
        world.generatedRs,
        "pub fn to_pathname(&self) -> String {",
        "impl DrakiRoute for Route",
      );
      assert.ok(toPathBlock.includes("Route::DocsOptionalCatchAllSlug { slug: __draki_param_slug }"));
      assert.ok(toPathBlock.includes('if __draki_rest.is_empty() { "/docs".to_string() }'));
      return;
    }

    if (text === 'Route::to_pathname for slug "api/v2/auth" returns "/docs/api/v2/auth"') {
      assert.ok(world.generatedRs);
      const toPathBlock = extractBlock(
        world.generatedRs,
        "pub fn to_pathname(&self) -> String {",
        "impl DrakiRoute for Route",
      );
      assert.ok(toPathBlock.includes('format!("/docs/{}", __draki_rest)'));
      return;
    }

    // 3. Non-terminal catch-all rejection
    const nestedCatchAll = text.match(/^an app directory with nested segment "([^"]+)"$/);
    if (nestedCatchAll) {
      const rootDir = await ensureAppDir(world);
      await writeAppFile(rootDir, nestedCatchAll[1]!, pageModule("NestedBad"));
      return;
    }

    if (text === "app discovery runs") {
      assert.ok(world.appDir);
      try {
        world.tree = await discoverAndEvaluateAppTree(world.appDir);
        world.discoveryError = undefined;
      } catch (err) {
        world.discoveryError = err;
      }
      return;
    }

    if (text === "discovery fails with a StaticEvalError stating catch-all segments must be terminal") {
      assert.ok(world.discoveryError instanceof StaticEvalError);
      assert.match(world.discoveryError.message, /must be the terminal segment/);
      return;
    }

    // 4 & 5. Table-driven app directory setup
    if (text === "an app directory containing:") {
      const rootDir = await ensureAppDir(world);
      for (const row of tableMaps(step)) {
        const relFile = row.file!;
        if (relFile.endsWith("/layout.tsx")) {
          await writeAppFile(rootDir, relFile, layoutModule(relFile));
        } else if (relFile.includes("[slug]") || relFile.includes("[...slug]")) {
          await writeAppFile(rootDir, relFile, paramPageModule("slug"));
        } else {
          await writeAppFile(rootDir, relFile, pageModule(relFile));
        }
      }
      return;
    }

    if (text === "pathnames are matched in TypeScript and generated Rust") {
      assert.ok(world.appDir && world.rootDir);
      world.tree = await discoverAndEvaluateAppTree(world.appDir);
      world.generatedRs = generateAppRouterRs(world.tree, join(world.rootDir, "out"), {
        devtools: false,
      });
      // Confirm generated Rust match_pathname checks static -> dynamic -> catch_all -> optional_catch_all in exact order.
      const matchBlock = extractBlock(
        world.generatedRs,
        "pub fn match_pathname(pathname: &str) -> Option<Self> {",
        "pub fn to_pathname",
      );
      const iStatic = matchBlock.indexOf("Route::DocsIntro");
      const iDyn = matchBlock.indexOf("Route::DocsSlug");
      const iCatch = matchBlock.indexOf("Route::DocsCatchAllSlug");
      const iOpt = matchBlock.indexOf("Route::DocsOptionalCatchAllSlug");
      assert.ok(
        iStatic > 0 && iDyn > iStatic && iCatch > iDyn && iOpt > iCatch,
        `Rust match_pathname precedence out of order: static=${iStatic}, dyn=${iDyn}, catch=${iCatch}, opt=${iOpt}`,
      );
      return;
    }

    const precedenceMatch = text.match(
      /^"([^"]+)" matches the (?:static|dynamic|catch-all|optional catch-all) route "([^"]+)"$/,
    );
    if (precedenceMatch) {
      assert.ok(world.tree);
      const [, href, expectedVariant] = precedenceMatch;
      const matched = matchHrefToRoute(href!, world.tree.pages);
      assert.equal(matched?.variantName, expectedVariant!);
      return;
    }

    if (text === "app discovery and codegen run") {
      assert.ok(world.appDir && world.rootDir);
      world.tree = await discoverAndEvaluateAppTree(world.appDir);
      world.generatedRs = generateAppRouterRs(world.tree, join(world.rootDir, "out"), {
        devtools: false,
      });
      return;
    }

    const groupResolveMatch = text.match(
      /^"([^"]+)" resolves to "([^"]+)" wrapped only in root and "\(([^)]+)\)" layouts$/,
    );
    if (groupResolveMatch) {
      assert.ok(world.tree && world.generatedRs);
      const [, href, expectedFile, groupName] = groupResolveMatch;
      const matched = matchHrefToRoute(href!, world.tree.pages);
      assert.ok(matched);
      const page = world.tree.pages.find((p) => p.variantName === matched.variantName);
      assert.ok(page);
      assert.ok(page.tsxPath.replace(/\\/g, "/").endsWith(expectedFile!));
      assert.deepEqual(
        page.layoutIndices.map((idx) => world.tree!.layouts[idx]!.moduleName),
        ["layout_root", `layout_group_${groupName!}`],
      );
      return;
    }

    if (text === 'neither "(marketing)" nor "(app)" appears in matched URL pathnames') {
      assert.ok(world.tree && world.generatedRs);
      const toPathBlock = extractBlock(
        world.generatedRs,
        "pub fn to_pathname(&self) -> String {",
        "impl DrakiRoute for Route",
      );
      assert.ok(!toPathBlock.includes("(marketing)"));
      assert.ok(!toPathBlock.includes("(app)"));
      assert.ok(toPathBlock.includes('"/about"'));
      assert.ok(toPathBlock.includes('"/dashboard"'));
      return;
    }

    // 6. Colliding group routes
    const collidingMatch = text.match(
      /^an app directory containing "([^"]+)" and "([^"]+)"$/,
    );
    if (collidingMatch) {
      const rootDir = await ensureAppDir(world);
      await writeAppFile(rootDir, collidingMatch[1]!, pageModule("A"));
      await writeAppFile(rootDir, collidingMatch[2]!, pageModule("B"));
      return;
    }

    const dupErrMatch = text.match(
      /^discovery fails with a StaticEvalError reporting the duplicate route URL pattern "([^"]+)"$/,
    );
    if (dupErrMatch) {
      assert.ok(world.discoveryError instanceof StaticEvalError);
      assert.ok(
        world.discoveryError.message.includes(`Duplicate route URL pattern "${dupErrMatch[1]!}"`),
        `unexpected error: ${world.discoveryError.message}`,
      );
      return;
    }

    // 7. Special not-found boundaries
    if (text === 'an app directory with "app/not-found.tsx" and "app/docs/not-found.tsx"') {
      const rootDir = await ensureAppDir(world);
      await writeAppFile(rootDir, "app/page.tsx", pageModule("Home"));
      await writeAppFile(rootDir, "app/not-found.tsx", pageModule("RootNotFound"));
      await writeAppFile(rootDir, "app/docs/not-found.tsx", pageModule("DocsNotFound"));
      world.tree = await discoverAndEvaluateAppTree(join(rootDir, "app"));
      world.generatedRs = generateAppRouterRs(world.tree, join(rootDir, "out"), {
        devtools: false,
      });
      return;
    }

    // 8. Built-in 404 fallback
    if (text === 'an app directory without any "not-found.tsx" file') {
      const rootDir = await ensureAppDir(world);
      await writeAppFile(rootDir, "app/page.tsx", pageModule("Home"));
      world.tree = await discoverAndEvaluateAppTree(join(rootDir, "app"));
      world.generatedRs = generateAppRouterRs(world.tree, join(rootDir, "out"), {
        devtools: false,
      });
      return;
    }

    const navUnmatched = text.match(/^the router navigates to unmatched pathname "([^"]+)"$/);
    if (navUnmatched) {
      world.lastUnmatchedPath = navUnmatched[1]!;
      return;
    }

    if (text === "Route::match_pathname returns None") {
      assert.ok(world.tree && world.lastUnmatchedPath);
      assert.equal(matchHrefToRoute(world.lastUnmatchedPath, world.tree.pages), null);
      return;
    }

    if (text === 'the nearest "app/docs/not-found.tsx" boundary is rendered') {
      assert.ok(world.tree && world.generatedRs);
      const nfDocsIdx = world.generatedRs.indexOf("view_not_found_docs(");
      const nfRootIdx = world.generatedRs.indexOf("view_not_found_root(");
      assert.ok(
        nfDocsIdx > 0 && nfRootIdx > nfDocsIdx,
        "expected docs not-found boundary to be checked before root not-found",
      );
      assert.ok(world.generatedRs.includes('segments[0] == "docs"'));
      return;
    }

    if (text === 'the root "app/not-found.tsx" boundary is rendered') {
      assert.ok(world.generatedRs);
      assert.ok(world.generatedRs.includes("view_not_found_root("));
      return;
    }

    if (text === "the built-in 404 fallback view is rendered") {
      assert.ok(world.generatedRs);
      assert.ok(world.generatedRs.includes("404 — Page Not Found"));
      assert.ok(!world.generatedRs.includes("view_not_found_root"));
      return;
    }

    // 9. Loading and error boundaries (@rust @ts)
    if (
      text ===
      'an app directory with "app/layout.tsx", "app/docs/loading.tsx", "app/docs/error.tsx", and "app/docs/page.tsx"'
    ) {
      const rootDir = await ensureAppDir(world);
      await writeAppFile(rootDir, "app/layout.tsx", layoutModule("RootLayout"));
      await writeAppFile(rootDir, "app/docs/loading.tsx", pageModule("DocsLoading"));
      await writeAppFile(rootDir, "app/docs/error.tsx", errorBoundaryModule());
      await writeAppFile(rootDir, "app/docs/page.tsx", pageModule("DocsPage"));
      return;
    }

    if (
      text ===
      '"app/docs/error.tsx" displays "route.errorMessage" and binds a retry button to "route.clearError"'
    ) {
      assert.ok(world.appDir && world.rootDir);
      world.tree = await discoverAndEvaluateAppTree(world.appDir);
      world.generatedRs = generateAppRouterRs(world.tree, join(world.rootDir, "out-iced"), {
        devtools: false,
      });
      world.generatedGpuiRs = generateGpuiAppRs(world.tree, join(world.rootDir, "out-gpui"), {
        devtools: false,
      });
      assertValidRustSyntax(world.generatedRs, "Iced router boundaries");
      assertValidRustSyntax(world.generatedGpuiRs, "GPUI router boundaries");

      for (const [engine, rs] of [
        ["Iced", world.generatedRs],
        ["GPUI", world.generatedGpuiRs],
      ] as const) {
        assert.match(rs, /fn view_error_docs(?:<'a>)?\(/, `${engine}: missing view_error_docs`);
        assert.match(rs, /fn view_loading_docs(?:<'a>)?\(/, `${engine}: missing view_loading_docs`);
        assert.ok(rs.includes("RouterMessage::ClearError"), `${engine}: missing RouterMessage::ClearError`);
        assert.ok(rs.includes("router.error()"), `${engine}: missing router.error() binding`);
        assert.ok(rs.includes("router.is_loading()"), `${engine}: missing router.is_loading() check`);
      }
      return;
    }

    if (text === 'RouterMessage::SetLoading(true) is dispatched while on "/docs"') {
      assert.ok(world.generatedRs && world.generatedGpuiRs);
      for (const [engine, rs] of [
        ["Iced", world.generatedRs],
        ["GPUI", world.generatedGpuiRs],
      ] as const) {
        assert.match(
          rs,
          ROUTER_BOUNDARY_HANDLERS[engine].setLoading,
          `${engine}: missing RouterMessage::SetLoading handler`,
        );
      }
      return;
    }

    if (text === '"router.is_loading()" is true and "app/docs/loading.tsx" renders inside active layouts') {
      assert.ok(world.generatedRs && world.generatedGpuiRs);
      assert.match(
        world.generatedRs,
        /view_layout_root\([\s\S]*if router\.error\(\)\.is_some\(\) \{[\s\S]*view_error_docs\([\s\S]*\} else if router\.is_loading\(\) \{[\s\S]*view_loading_docs\(/,
        "Iced: loading boundary must render inside view_layout_root",
      );
      assert.match(
        world.generatedGpuiRs,
        /let __el = if router\.error\(\)\.is_some\(\) \{[\s\S]*view_error_docs\([\s\S]*\} else if router\.is_loading\(\) \{[\s\S]*view_loading_docs\([\s\S]*view_layout_root\([\s\S]*__el/,
        "GPUI: loading boundary must render inside view_layout_root",
      );
      return;
    }

    if (text === 'RouterMessage::SetError(Some("Failed to load")) is dispatched while loading is still true') {
      assert.ok(world.generatedRs && world.generatedGpuiRs);
      for (const [engine, rs] of [
        ["Iced", world.generatedRs],
        ["GPUI", world.generatedGpuiRs],
      ] as const) {
        assert.match(
          rs,
          ROUTER_BOUNDARY_HANDLERS[engine].setError,
          `${engine}: missing RouterMessage::SetError handler`,
        );
      }
      return;
    }

    if (
      text ===
      '"router.error()" is Some("Failed to load") and "app/docs/error.tsx" takes precedence over loading'
    ) {
      assert.ok(world.generatedRs && world.generatedGpuiRs);
      for (const [engine, rs] of [
        ["Iced", world.generatedRs],
        ["GPUI", world.generatedGpuiRs],
      ] as const) {
        const errCheckIdx = rs.indexOf("if router.error().is_some()");
        const loadCheckIdx = rs.indexOf("else if router.is_loading()", errCheckIdx);
        assert.ok(
          errCheckIdx > 0 && loadCheckIdx > errCheckIdx,
          `${engine}: expected router.error().is_some() to be checked before router.is_loading()`,
        );
        const errBranch = rs.slice(errCheckIdx, loadCheckIdx);
        assert.ok(
          errBranch.includes("view_error_docs("),
          `${engine}: error branch must invoke view_error_docs`,
        );
        const loadBranchEnd = rs.indexOf("} else {", loadCheckIdx);
        assert.ok(loadBranchEnd > loadCheckIdx, `${engine}: missing fallback page branch after loading`);
        const loadBranch = rs.slice(loadCheckIdx, loadBranchEnd);
        assert.ok(
          loadBranch.includes("view_loading_docs("),
          `${engine}: loading branch must invoke view_loading_docs`,
        );
      }
      return;
    }

    if (
      text ===
      'the user triggers "route.clearError" (RouterMessage::ClearError) and RouterMessage::SetLoading(false)'
    ) {
      assert.ok(world.generatedRs && world.generatedGpuiRs);
      for (const [engine, rs] of [
        ["Iced", world.generatedRs],
        ["GPUI", world.generatedGpuiRs],
      ] as const) {
        assert.match(
          rs,
          ROUTER_BOUNDARY_HANDLERS[engine].clearError,
          `${engine}: missing RouterMessage::ClearError handler`,
        );
        assert.match(
          rs,
          ROUTER_BOUNDARY_HANDLERS[engine].setLoading,
          `${engine}: missing RouterMessage::SetLoading(false) handler`,
        );
      }
      return;
    }

    if (
      text ===
      '"router.error()" becomes None, "router.is_loading()" becomes false, and "app/docs/page.tsx" renders normally'
    ) {
      assert.ok(world.generatedRs && world.generatedGpuiRs);
      for (const [engine, rs] of [
        ["Iced", world.generatedRs],
        ["GPUI", world.generatedGpuiRs],
      ] as const) {
        const errCheckIdx = rs.indexOf("if router.error().is_some()");
        const loadCheckIdx = rs.indexOf("else if router.is_loading()", errCheckIdx);
        const elseIdx = rs.indexOf("} else {", loadCheckIdx);
        assert.ok(elseIdx > loadCheckIdx, `${engine}: missing normal page fallback branch`);
        const pageViewIdx = rs.indexOf("view_page_docs(", elseIdx);
        assert.ok(
          pageViewIdx > elseIdx,
          `${engine}: normal page view_page_docs must render in the else branch after error and loading checks`,
        );
      }
      return;
    }

    throw new Error(`Unhandled BDD step on line ${step.line}: ${text}`);
  },
  async (world) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
    if (world.rootDir) {
      await rm(world.rootDir, { recursive: true, force: true });
    }
  },
  { tag: "@ts" },
);
