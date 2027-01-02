#!/usr/bin/env node
import { createRequire } from "node:module";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { rewriteRelativeTsSpecifiers } from "../../../scripts/build-packages.mjs";

const PKG_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const REPO_ROOT = path.resolve(PKG_DIR, "../..");
const require = createRequire(path.join(REPO_ROOT, "packages/core/package.json"));
const esbuild = require("esbuild");
const ts = require("typescript");

const CORE_PRIMITIVES = path.join(REPO_ROOT, "packages/core/src/primitives.ts");
const CORE_INDEX = path.join(REPO_ROOT, "packages/core/src/index.ts");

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

async function buildSelf() {
  const srcDir = path.join(PKG_DIR, "src");
  const distDir = path.join(PKG_DIR, "dist");
  await rm(distDir, { recursive: true, force: true });
  await mkdir(distDir, { recursive: true });

  const entryPoints = (
    await walkFiles(srcDir, (file) => /\.(?:tsx?|mts|cts)$/.test(file) && !file.endsWith(".d.ts"))
  ).sort();

  await esbuild.build({
    absWorkingDir: PKG_DIR,
    entryPoints,
    outdir: distDir,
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

  for (const file of await walkFiles(distDir, (f) => f.endsWith(".js"))) {
    const source = await readFile(file, "utf8");
    const rewritten = rewriteRelativeTsSpecifiers(source);
    if (rewritten !== source) await writeFile(file, rewritten);
  }

  const tsconfigPath = path.join(PKG_DIR, "tsconfig.dist.json");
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
      outDir: distDir,
      rootDir: srcDir,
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
    throw new Error(`tsc --emitDeclarationOnly failed for ${path.basename(PKG_DIR)}\n${formatted}`);
  }

  const srcDeclarations = await walkFiles(srcDir, (file) => file.endsWith(".d.ts"));
  for (const file of srcDeclarations) {
    const rel = path.relative(srcDir, file);
    const target = path.join(distDir, rel);
    await mkdir(path.dirname(target), { recursive: true });
    if (!existsSync(target)) {
      await writeFile(target, await readFile(file));
    }
  }

  for (const file of await walkFiles(distDir, (f) => f.endsWith(".d.ts"))) {
    const source = await readFile(file, "utf8");
    const rewritten = rewriteRelativeTsSpecifiers(source);
    if (rewritten !== source) await writeFile(file, rewritten);
  }

  const files = readdirSync(distDir, { recursive: true })
    .map((entry) => path.join(distDir, String(entry)))
    .filter((file) => file.endsWith(".js") || file.endsWith(".d.ts"));
  const specifierRe = /(?:\bfrom\s+|\bimport\s*\(\s*|\bimport\s+)(['"])(\.\.?\/[^'"]+)\1/g;
  const problems = [];
  for (const file of files) {
    const source = readFileSync(file, "utf8");
    for (const match of source.matchAll(specifierRe)) {
      const spec = match[2];
      if (spec.endsWith(".ts") || spec.endsWith(".tsx") || spec.endsWith(".d.ts")) {
        problems.push(`${path.relative(PKG_DIR, file)}: ${spec}`);
      }
    }
  }
  if (problems.length > 0) {
    throw new Error(`Unrewritten relative TypeScript specifiers:\n${problems.join("\n")}`);
  }
  console.log(`[build] ${path.basename(PKG_DIR)}`);
}

buildSelf().catch((err) => {
  console.error(err instanceof Error ? err.message : err);
  process.exit(1);
});
