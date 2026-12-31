#!/usr/bin/env node
/**
 * Compile every workspace package from `src` TypeScript into publishable
 * `dist` ESM (`.js`) plus declaration files (`.d.ts`).
 *
 * Local `package.json` `exports` stay pointed at `./src` so the monorepo can
 * keep running tests through `tsx`. Published tarballs use `publishConfig`.
 */
import { createRequire } from "node:module";
import { existsSync } from "node:fs";
import { mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const PACKAGES_DIR = path.join(REPO_ROOT, "packages");
const require = createRequire(path.join(REPO_ROOT, "packages/core/package.json"));
const esbuild = require("esbuild");
const ts = require("typescript");

const RELATIVE_SPEC = String.raw`(\.\.?\/(?:\\.|[^'"\\\n])+?)`;
const TS_EXT = String.raw`\.(tsx?)`;

function rewriteTsSpecifier(match, prefix, quote, spec, ext) {
  // `./mdx.d.ts` is a declaration-only module. Emit `./mdx.js` so Node and
  // `moduleResolution: nodenext` resolve the sibling `.d.ts`.
  if (ext === "ts" && spec.endsWith(".d")) {
    return `${prefix}${quote}${spec.slice(0, -2)}.js${quote}`;
  }
  return `${prefix}${quote}${spec}.js${quote}`;
}

/** Rewrite relative `.ts` / `.tsx` module specifiers (and `new URL("./x.ts")`) to `.js`. */
export function rewriteRelativeTsSpecifiers(source) {
  const fromRe = new RegExp(String.raw`(\bfrom\s*)(['"])${RELATIVE_SPEC}${TS_EXT}\2`, "g");
  const importCallRe = new RegExp(String.raw`(\bimport\s*\(\s*)(['"])${RELATIVE_SPEC}${TS_EXT}\2`, "g");
  const importSideRe = new RegExp(String.raw`(\bimport\s+)(['"])${RELATIVE_SPEC}${TS_EXT}\2`, "g");
  const urlRe = new RegExp(
    String.raw`(new\s+URL\(\s*)(['"])${RELATIVE_SPEC}${TS_EXT}\2`,
    "g",
  );
  return source
    .replace(fromRe, rewriteTsSpecifier)
    .replace(importCallRe, rewriteTsSpecifier)
    .replace(importSideRe, rewriteTsSpecifier)
    .replace(urlRe, rewriteTsSpecifier);
}

function posix(p) {
  return p.split(path.sep).join("/");
}

async function walkFiles(dir, predicate, acc = []) {
  if (!existsSync(dir)) return acc;
  const entries = await readdir(dir, { withFileTypes: true });
  for (const entry of entries) {
    if (entry.name === "node_modules" || entry.name === "dist" || entry.name.startsWith(".")) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      await walkFiles(full, predicate, acc);
    } else if (predicate(full)) {
      acc.push(full);
    }
  }
  return acc;
}

function listPackages() {
  return readdirSyncSorted(PACKAGES_DIR).filter((name) => {
    return existsSync(path.join(PACKAGES_DIR, name, "package.json"));
  });
}

function readdirSyncSorted(dir) {
  return require("node:fs")
    .readdirSync(dir)
    .filter((name) => !name.startsWith("."))
    .sort();
}

async function compileJavaScript(pkgDir) {
  const srcDir = path.join(pkgDir, "src");
  const entryPoints = (await walkFiles(srcDir, (file) => /\.(?:tsx?|mts|cts)$/.test(file) && !file.endsWith(".d.ts"))).sort();
  if (entryPoints.length === 0) {
    throw new Error(`No TypeScript sources under ${srcDir}`);
  }
  await esbuild.build({
    absWorkingDir: pkgDir,
    entryPoints,
    outdir: path.join(pkgDir, "dist"),
    outbase: srcDir,
    bundle: false,
    format: "esm",
    platform: "neutral",
    target: "es2022",
    jsx: "automatic",
    jsxImportSource: "@draki/core",
    sourcemap: false,
    legalComments: "none",
    logLevel: "warning",
  });

  const jsFiles = await walkFiles(path.join(pkgDir, "dist"), (file) => file.endsWith(".js"));
  for (const file of jsFiles) {
    const source = await readFile(file, "utf8");
    const rewritten = rewriteRelativeTsSpecifiers(source);
    if (rewritten !== source) await writeFile(file, rewritten);
  }
}

const CORE_PRIMITIVES = path.join(REPO_ROOT, "packages/core/src/primitives.ts");
const CORE_INDEX = path.join(REPO_ROOT, "packages/core/src/index.ts");

/**
 * Declaration emit cannot name the unique-symbol brand on `definePrimitive`'s
 * inferred return type across package boundaries (TS4023 / TS2742). Annotate
 * that return type only in memory and re-export it from `@draki/core` so
 * downstream `.d.ts` files can reference `DrakiPrimitiveComponent`.
 */
function overlayForDeclarations(fileName, source) {
  const resolved = path.resolve(fileName);
  if (resolved === CORE_PRIMITIVES) {
    const needle = "export function definePrimitive<TProps>(spec: PrimitiveSpec) {";
    if (!source.includes(needle)) {
      throw new Error("definePrimitive signature changed; update the declaration overlay");
    }
    const branded = `export interface DrakiPrimitiveComponent<TProps> {
  (props: TProps): RawHNode;
  [DRAKI_PRIMITIVE_SYMBOL]: PrimitiveSpec;
}

export function definePrimitive<TProps>(spec: PrimitiveSpec): DrakiPrimitiveComponent<TProps> {`;
    return source.replace(needle, branded);
  }
  if (resolved === CORE_INDEX && !source.includes("DrakiPrimitiveComponent")) {
    return `${source}\nexport type { DrakiPrimitiveComponent } from "./primitives.ts";\n`;
  }
  return source;
}

async function emitDeclarations(pkgDir) {
  const tsconfigPath = path.join(pkgDir, "tsconfig.dist.json");
  const config = {
    compilerOptions: {
      target: "ES2022",
      module: "ESNext",
      moduleResolution: "bundler",
      jsx: "react-jsx",
      jsxImportSource: "@draki/core",
      strict: true,
      skipLibCheck: true,
      declaration: true,
      emitDeclarationOnly: true,
      outDir: path.join(pkgDir, "dist"),
      rootDir: path.join(pkgDir, "src"),
      rewriteRelativeImportExtensions: true,
      allowImportingTsExtensions: true,
      types: ["node"],
      typeRoots: [
        path.join(REPO_ROOT, "node_modules/@types"),
        path.join(REPO_ROOT, "node_modules/.pnpm/node_modules/@types"),
      ],
    },
    include: ["src/**/*.ts", "src/**/*.tsx", "src/**/*.d.ts"],
  };
  await writeFile(tsconfigPath, `${JSON.stringify(config, null, 2)}\n`);
  let parsed;
  try {
    parsed = ts.getParsedCommandLineOfConfigFile(tsconfigPath, {}, ts.sys);
  } finally {
    await rm(tsconfigPath, { force: true });
  }
  if (!parsed) throw new Error(`Failed to parse declaration config for ${path.basename(pkgDir)}`);
  const host = ts.createCompilerHost(parsed.options, true);
  const readSource = host.getSourceFile.bind(host);
  host.getSourceFile = (fileName, languageVersion, onError, shouldCreateNewSourceFile) => {
    const sourceFile = readSource(fileName, languageVersion, onError, shouldCreateNewSourceFile);
    if (!sourceFile) return sourceFile;
    const next = overlayForDeclarations(fileName, sourceFile.text);
    if (next === sourceFile.text) return sourceFile;
    return ts.createSourceFile(fileName, next, languageVersion, true, sourceFile.scriptKind);
  };
  const program = ts.createProgram({
    rootNames: parsed.fileNames,
    options: parsed.options,
    host,
  });
  const diagnostics = ts.getPreEmitDiagnostics(program).concat(program.emit().diagnostics);
  const errors = diagnostics.filter((diag) => diag.category === ts.DiagnosticCategory.Error);
  if (errors.length > 0) {
    const formatted = ts.formatDiagnosticsWithColorAndContext(errors, {
      getCurrentDirectory: () => REPO_ROOT,
      getCanonicalFileName: (fileName) => fileName,
      getNewLine: () => "\n",
    });
    throw new Error(`tsc --emitDeclarationOnly failed for ${path.basename(pkgDir)}\n${formatted}`);
  }

  const srcDeclarations = await walkFiles(path.join(pkgDir, "src"), (file) => file.endsWith(".d.ts"));
  for (const file of srcDeclarations) {
    const rel = path.relative(path.join(pkgDir, "src"), file);
    const target = path.join(pkgDir, "dist", rel);
    await mkdir(path.dirname(target), { recursive: true });
    if (!existsSync(target)) {
      await writeFile(target, await readFile(file));
    }
  }

  const dtsFiles = await walkFiles(path.join(pkgDir, "dist"), (file) => file.endsWith(".d.ts"));
  for (const file of dtsFiles) {
    const source = await readFile(file, "utf8");
    const rewritten = rewriteRelativeTsSpecifiers(source);
    if (rewritten !== source) await writeFile(file, rewritten);
  }
}

function assertCleanSpecifiers(pkgDir) {
  const distDir = path.join(pkgDir, "dist");
  const files = require("node:fs")
    .readdirSync(distDir, { recursive: true })
    .map((entry) => path.join(distDir, String(entry)))
    .filter((file) => file.endsWith(".js") || file.endsWith(".d.ts"));
  const specifierRe = /(?:\bfrom\s+|\bimport\s*\(\s*|\bimport\s+)(['"])(\.\.?\/[^'"]+)\1/g;
  const problems = [];
  for (const file of files) {
    const source = require("node:fs").readFileSync(file, "utf8");
    for (const match of source.matchAll(specifierRe)) {
      const spec = match[2];
      if (spec.endsWith(".ts") || spec.endsWith(".tsx") || spec.endsWith(".d.ts")) {
        problems.push(`${posix(path.relative(pkgDir, file))}: ${spec}`);
      }
    }
  }
  if (problems.length > 0) {
    throw new Error(`Unrewritten relative TypeScript specifiers in ${path.basename(pkgDir)}:\n${problems.join("\n")}`);
  }
}

async function buildPackage(name) {
  const pkgDir = path.join(PACKAGES_DIR, name);
  const distDir = path.join(pkgDir, "dist");
  await rm(distDir, { recursive: true, force: true });
  await mkdir(distDir, { recursive: true });
  await compileJavaScript(pkgDir);
  await emitDeclarations(pkgDir);
  assertCleanSpecifiers(pkgDir);
  console.log(`[build] ${name}`);
}

async function main() {
  const packages = listPackages();
  if (packages.length === 0) {
    throw new Error(`No packages found in ${PACKAGES_DIR}`);
  }
  for (const name of packages) {
    await buildPackage(name);
  }
  console.log(`[build] compiled ${packages.length} packages`);
}

const isDirectRun =
  process.argv[1] !== undefined && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;

if (isDirectRun) {
  main().catch((err) => {
    console.error(err instanceof Error ? err.message : err);
    process.exit(1);
  });
}
