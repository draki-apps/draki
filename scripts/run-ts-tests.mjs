#!/usr/bin/env node
/**
 * Discover and run the TypeScript / script test suites.
 *
 * Globs, sorted alphabetically:
 * - packages/<name>/test/**\/*.test.ts
 * - packages/<name>/test/**\/*.test.tsx
 * - tests/bdd/*.test.ts
 * - scripts/*.test.mjs
 */
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function posix(p) {
  return p.split(path.sep).join("/");
}

function walk(dir, acc) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === "dist" || entry.name.startsWith(".")) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, acc);
    else acc.push(full);
  }
}

export function discoverTestFiles(root = REPO_ROOT) {
  const files = [];

  const packagesDir = path.join(root, "packages");
  if (existsSync(packagesDir)) {
    for (const name of readdirSync(packagesDir).sort()) {
      const testDir = path.join(packagesDir, name, "test");
      if (!existsSync(testDir)) continue;
      const found = [];
      walk(testDir, found);
      for (const file of found) {
        if (/\.test\.tsx?$/.test(file)) files.push(file);
      }
    }
  }

  const bddDir = path.join(root, "tests", "bdd");
  if (existsSync(bddDir)) {
    for (const name of readdirSync(bddDir).sort()) {
      if (name.endsWith(".test.ts")) files.push(path.join(bddDir, name));
    }
  }

  const scriptsDir = path.join(root, "scripts");
  if (existsSync(scriptsDir)) {
    for (const name of readdirSync(scriptsDir).sort()) {
      if (name.endsWith(".test.mjs")) files.push(path.join(scriptsDir, name));
    }
  }

  return files
    .map((file) => posix(path.relative(root, file)))
    .sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));
}

function isDirectRun() {
  const entry = process.argv[1];
  if (!entry) return false;
  return import.meta.url === pathToFileURL(path.resolve(entry)).href;
}

if (isDirectRun()) {
  const files = discoverTestFiles();
  if (process.argv.includes("--list")) {
    for (const file of files) console.log(file);
    process.exit(0);
  }
  if (files.length === 0) {
    console.error("No TypeScript tests discovered.");
    process.exit(1);
  }
  const result = spawnSync("tsx", ["--test", ...files], {
    cwd: REPO_ROOT,
    stdio: "inherit",
  });
  if (result.error) {
    console.error(
      `error: failed to run tsx (${result.error.message}); ensure tsx is installed and on PATH`,
    );
    process.exit(1);
  }
  process.exit(result.status === null ? 1 : result.status);
}
