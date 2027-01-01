import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { describe, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import {
  BARREL_IMPORT_MODULE_THRESHOLD,
  buildProject,
  bundleWithEsbuild,
  discoverAndEvaluateAppTree,
  extractNodeModulesPackageName,
  resetBarrelImportWarnings,
  type BarrelImportDiagnostic,
  type DrakiTarget,
} from "../src/index.ts";

const THIS_DIR = dirname(fileURLToPath(import.meta.url));
const CORE_INDEX_URL = pathToFileURL(resolve(THIS_DIR, "../src/index.ts")).href;
const CORE_JSX_URL = pathToFileURL(resolve(THIS_DIR, "../src/jsx-runtime.ts")).href;

const REACT_SVG_ICON_BODY = (label: string) =>
  [
    'const REACT_EL = Symbol.for("react.transitional.element");',
    `export function ${label}() {`,
    "  return {",
    "    $$typeof: REACT_EL,",
    '    type: "svg",',
    '    props: { viewBox: "0 0 24 24", children: { $$typeof: REACT_EL, type: "path", props: { d: "M2 12h20" } } },',
    "  };",
    "}",
    `export default ${label};`,
  ].join("\n");

/**
 * Writes a synthetic icon barrel package under `<projectDir>/node_modules/<pkgName>`
 * with `moduleCount` total ESM files (`index.js` + `moduleCount - 1` icon leaf modules)
 * and zero network access.
 */
function scaffoldSyntheticIconBarrel(
  projectDir: string,
  pkgName: string,
  moduleCount: number,
  options: { subpathDir?: string; sideEffects?: boolean } = {},
): void {
  const pkgDir = join(projectDir, "node_modules", ...pkgName.split("/"));
  const subDir = options.subpathDir ?? "dist/ssr";
  const iconsDir = join(pkgDir, ...subDir.split("/"));
  mkdirSync(iconsDir, { recursive: true });

  const leafCount = Math.max(1, moduleCount - 1);
  const reExports: string[] = [];
  for (let i = 0; i < leafCount; i++) {
    const iconName = `Icon${i}`;
    writeFileSync(join(iconsDir, `${iconName}.js`), REACT_SVG_ICON_BODY(iconName));
    reExports.push(`export { ${iconName} } from "./${subDir}/${iconName}.js";`);
  }

  writeFileSync(
    join(pkgDir, "package.json"),
    JSON.stringify(
      {
        name: pkgName,
        version: "0.0.0-synthetic",
        type: "module",
        main: "./index.js",
        ...(options.sideEffects !== undefined ? { sideEffects: options.sideEffects } : {}),
      },
      null,
      2,
    ),
  );
  writeFileSync(join(pkgDir, "index.js"), `${reExports.join("\n")}\n`);
}

function writeTestProjectScaffold(dir: string): void {
  mkdirSync(join(dir, "app"), { recursive: true });
  writeFileSync(
    join(dir, "package.json"),
    JSON.stringify({ name: "barrel-diag-fixture", private: true, type: "module" }),
  );
}

function renderIconPageSource(importStmt: string, iconIdent: string): string {
  return [
    `import { Column } from ${JSON.stringify(CORE_INDEX_URL)};`,
    `import { jsx } from ${JSON.stringify(CORE_JSX_URL)};`,
    importStmt,
    "export default function Page() {",
    `  return jsx(Column, { children: jsx(${iconIdent}, {}) });`,
    "}",
  ].join("\n");
}

describe("esbuild icon-barrel import diagnostics", () => {
  test("extractNodeModulesPackageName handles hoisted, scoped, pnpm virtual-store, nested, and Windows paths", () => {
    assert.equal(
      extractNodeModulesPackageName("/app/node_modules/lucide-react/dist/esm/icons/check.js"),
      "lucide-react",
    );
    assert.equal(
      extractNodeModulesPackageName(
        "/app/node_modules/@phosphor-icons/react/dist/ssr/Check.mjs",
      ),
      "@phosphor-icons/react",
    );
    assert.equal(
      extractNodeModulesPackageName(
        "/app/node_modules/.pnpm/@phosphor-icons+react@2.1.7_react@19.3.1/node_modules/@phosphor-icons/react/dist/index.mjs",
      ),
      "@phosphor-icons/react",
    );
    assert.equal(
      extractNodeModulesPackageName(
        "/app/node_modules/ui-kit/node_modules/@tabler/icons-react/dist/esm/icons/IconCheck.mjs",
      ),
      "@tabler/icons-react",
    );
    assert.equal(
      extractNodeModulesPackageName(
        "C:\\work\\app\\node_modules\\react-icons\\fi\\index.mjs",
      ),
      "react-icons",
    );
    assert.equal(extractNodeModulesPackageName("node_modules/acme-icons/index.js"), "acme-icons");
    assert.equal(extractNodeModulesPackageName("/app/src/components/Icon.tsx"), null);
    assert.equal(extractNodeModulesPackageName("/app/node_modules/.cache/meta.json"), null);
  });

  test("triggers actionable subpath import warnings for known icon barrels and arbitrary >= 80 module packages", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-barrel-trigger-"));
    try {
      resetBarrelImportWarnings();
      writeTestProjectScaffold(dir);

      scaffoldSyntheticIconBarrel(dir, "@phosphor-icons/react", 85, {
        subpathDir: "dist/ssr",
        sideEffects: false,
      });
      scaffoldSyntheticIconBarrel(dir, "lucide-react", 82, {
        subpathDir: "dist/esm/icons",
        sideEffects: false,
      });
      scaffoldSyntheticIconBarrel(dir, "@tabler/icons-react", 81, {
        subpathDir: "dist/esm/icons",
      });
      scaffoldSyntheticIconBarrel(dir, "acme-mega-kit", BARREL_IMPORT_MODULE_THRESHOLD);

      const pagePath = join(dir, "app/page.tsx");
      writeFileSync(
        pagePath,
        [
          `import { Column } from ${JSON.stringify(CORE_INDEX_URL)};`,
          `import { jsx, jsxs } from ${JSON.stringify(CORE_JSX_URL)};`,
          'import { Icon0 as PhosphorIcon } from "@phosphor-icons/react";',
          'import { Icon1 as LucideIcon } from "lucide-react";',
          'import { Icon2 as TablerIcon } from "@tabler/icons-react";',
          'import { Icon3 as AcmeIcon } from "acme-mega-kit";',
          "export default function Page() {",
          "  return jsxs(Column, {",
          "    children: [jsx(PhosphorIcon, {}), jsx(LucideIcon, {}), jsx(TablerIcon, {}), jsx(AcmeIcon, {})],",
          "  });",
          "}",
        ].join("\n"),
      );

      const captured: Array<{ warning: string; diag: BarrelImportDiagnostic }> = [];
      const artifact = await bundleWithEsbuild({
        entry: pagePath,
        warnedBarrelPackages: new Set(),
        onBarrelWarning: (warning, diag) => {
          captured.push({ warning, diag });
        },
      });

      assert.equal(artifact.barrelDiagnostics.length, 4);
      assert.equal(captured.length, 4);

      const byPkg = new Map(captured.map((c) => [c.diag.packageName, c]));

      const phosphor = byPkg.get("@phosphor-icons/react");
      assert.ok(phosphor);
      assert.equal(phosphor.diag.moduleCount, 85);
      assert.equal(phosphor.diag.knownIconPackage, true);
      assert.ok(phosphor.diag.unusedModuleCount >= 80);
      assert.equal(phosphor.diag.entry, "app/page.tsx");
      assert.match(phosphor.warning, /@phosphor-icons\/react\/dist\/ssr\/<Icon>/);

      const lucide = byPkg.get("lucide-react");
      assert.ok(lucide);
      assert.equal(lucide.diag.moduleCount, 82);
      assert.equal(lucide.diag.knownIconPackage, true);
      assert.match(lucide.warning, /lucide-react\/dist\/esm\/icons\/<icon-kebab>/);

      const tabler = byPkg.get("@tabler/icons-react");
      assert.ok(tabler);
      assert.equal(tabler.diag.moduleCount, 81);
      assert.equal(tabler.diag.knownIconPackage, true);
      assert.match(tabler.warning, /@tabler\/icons-react\/dist\/esm\/icons\/Icon<Name>\.mjs/);

      const acme = byPkg.get("acme-mega-kit");
      assert.ok(acme);
      assert.equal(acme.diag.moduleCount, BARREL_IMPORT_MODULE_THRESHOLD);
      assert.equal(acme.diag.knownIconPackage, false);
      assert.match(acme.warning, /acme-mega-kit\/<subpath>/);
    } finally {
      resetBarrelImportWarnings();
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("does not trigger when using direct subpath imports or packages below the 80-module threshold", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-barrel-nontrigger-"));
    try {
      resetBarrelImportWarnings();
      writeTestProjectScaffold(dir);

      // Huge 120-module barrel exists on disk, but route imports directly from subpath!
      scaffoldSyntheticIconBarrel(dir, "@phosphor-icons/react", 120, {
        subpathDir: "dist/ssr",
        sideEffects: false,
      });
      // Boundary control: 79 modules (< 80) imported via barrel must NOT trigger.
      scaffoldSyntheticIconBarrel(dir, "below-threshold-icons", BARREL_IMPORT_MODULE_THRESHOLD - 1);

      const pagePath = join(dir, "app/page.tsx");
      writeFileSync(
        pagePath,
        [
          `import { Column } from ${JSON.stringify(CORE_INDEX_URL)};`,
          `import { jsx, jsxs } from ${JSON.stringify(CORE_JSX_URL)};`,
          'import { Icon0 } from "@phosphor-icons/react/dist/ssr/Icon0.js";',
          'import { Icon1 } from "below-threshold-icons";',
          "export default function Page() {",
          "  return jsxs(Column, { children: [jsx(Icon0, {}), jsx(Icon1, {})] });",
          "}",
        ].join("\n"),
      );

      const warnings: string[] = [];
      const artifact = await bundleWithEsbuild({
        entry: pagePath,
        warnedBarrelPackages: new Set(),
        onBarrelWarning: (msg) => warnings.push(msg),
      });

      assert.deepEqual(artifact.barrelDiagnostics, []);
      assert.deepEqual(warnings, []);
    } finally {
      resetBarrelImportWarnings();
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("deduplicates barrel warnings once per package per build across multiple routes and targets", async () => {
    const dir = mkdtempSync(join(tmpdir(), "draki-barrel-dedup-"));
    const origWarn = console.warn;
    try {
      resetBarrelImportWarnings();
      writeTestProjectScaffold(dir);
      mkdirSync(join(dir, "app/settings"), { recursive: true });
      mkdirSync(join(dir, "app/profile"), { recursive: true });

      scaffoldSyntheticIconBarrel(dir, "@phosphor-icons/react", 84, { sideEffects: false });
      scaffoldSyntheticIconBarrel(dir, "react-icons", 82, { sideEffects: false });

      writeFileSync(
        join(dir, "app/page.tsx"),
        renderIconPageSource('import { Icon0 } from "@phosphor-icons/react";', "Icon0"),
      );
      writeFileSync(
        join(dir, "app/settings/page.tsx"),
        [
          `import { Column } from ${JSON.stringify(CORE_INDEX_URL)};`,
          `import { jsx, jsxs } from ${JSON.stringify(CORE_JSX_URL)};`,
          'import { Icon1 } from "@phosphor-icons/react";',
          'import { Icon2 } from "react-icons";',
          "export default function SettingsPage() {",
          "  return jsxs(Column, { children: [jsx(Icon1, {}), jsx(Icon2, {})] });",
          "}",
        ].join("\n"),
      );
      writeFileSync(
        join(dir, "app/profile/page.tsx"),
        [
          `import { Column } from ${JSON.stringify(CORE_INDEX_URL)};`,
          `import { jsx, jsxs } from ${JSON.stringify(CORE_JSX_URL)};`,
          'import { Icon3 } from "@phosphor-icons/react";',
          'import { Icon4 } from "react-icons";',
          "export default function ProfilePage() {",
          "  return jsxs(Column, { children: [jsx(Icon3, {}), jsx(Icon4, {})] });",
          "}",
        ].join("\n"),
      );

      const emitted: string[] = [];
      console.warn = (...args: unknown[]) => {
        emitted.push(args.map(String).join(" "));
      };

      const stubTargetA: DrakiTarget = {
        name: "iced",
        emitAppRouter: () => [{ path: join(dir, "src/gen-a/mod.rs"), content: "// a\n" }],
      };
      const stubTargetB: DrakiTarget = {
        name: "gpui",
        emitAppRouter: () => [{ path: join(dir, "src/gen-b/mod.rs"), content: "// b\n" }],
      };

      // Build 1 evaluates 3 routes across 2 targets (6 route bundles total) -> at most 1 warning per package!
      await buildProject(
        {
          appDir: "./app",
          target: [stubTargetA, stubTargetB],
        },
        dir,
      );

      const phosphorWarningsBuild1 = emitted.filter((w) => w.includes('"@phosphor-icons/react"'));
      const reactIconsWarningsBuild1 = emitted.filter((w) => w.includes('"react-icons"'));
      assert.equal(
        phosphorWarningsBuild1.length,
        1,
        `expected exactly 1 warning for @phosphor-icons/react across multi-route multi-target build, got ${phosphorWarningsBuild1.length}`,
      );
      assert.equal(
        reactIconsWarningsBuild1.length,
        1,
        `expected exactly 1 warning for react-icons across multi-route multi-target build, got ${reactIconsWarningsBuild1.length}`,
      );

      // Direct `discoverAndEvaluateAppTree` also deduplicates across all 3 routes in its own build scope.
      emitted.length = 0;
      await discoverAndEvaluateAppTree(join(dir, "app"));
      assert.equal(emitted.filter((w) => w.includes('"@phosphor-icons/react"')).length, 1);
      assert.equal(emitted.filter((w) => w.includes('"react-icons"')).length, 1);
    } finally {
      console.warn = origWarn;
      resetBarrelImportWarnings();
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
