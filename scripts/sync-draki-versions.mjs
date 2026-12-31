#!/usr/bin/env node
/**
 * Synchronizes (or verifies with `--check`) all Draki workspace versions across:
 * - root `Cargo.toml` (`[workspace.package]` + `[workspace.dependencies]` `draki-*`)
 * - `.release-please-manifest.json`
 * - `packages/*\/package.json` (`version`, `draki.crates[draki-*]`, `draki.engineCrates[*][draki-*]`)
 *
 * Usage:
 *   node scripts/sync-draki-versions.mjs                # sync from root Cargo.toml
 *   node scripts/sync-draki-versions.mjs --version 0.2.0 # bump all to 0.2.0
 *   node scripts/sync-draki-versions.mjs --check        # fail if any manifest drifted
 */
import { existsSync, readdirSync } from "node:fs";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ROOT_CARGO_TOML = path.join(REPO_ROOT, "Cargo.toml");
const RELEASE_MANIFEST = path.join(REPO_ROOT, ".release-please-manifest.json");
const PACKAGES_DIR = path.join(REPO_ROOT, "packages");

function parseArgs(argv) {
  let check = false;
  let version = null;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--check") {
      check = true;
    } else if (arg === "--version") {
      version = argv[++i] ?? null;
    } else if (arg.startsWith("--version=")) {
      version = arg.slice("--version=".length);
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  return { check, version };
}

function crateReqForVersion(semver) {
  const match = /^(\d+)\.(\d+)\.(\d+)(?:-[0-9A-Za-z.-]+)?$/.exec(semver);
  if (!match) {
    throw new Error(`Invalid semver version "${semver}"`);
  }
  const [, major, minor] = match;
  return major === "0" ? `${major}.${minor}` : major;
}

function isDrakiCrateName(name) {
  return name === "draki" || name.startsWith("draki-");
}

function updateCrateTable(table, crateReq) {
  if (!table || typeof table !== "object") return false;
  let changed = false;
  for (const [crateName, spec] of Object.entries(table)) {
    if (!isDrakiCrateName(crateName)) continue;
    if (typeof spec === "string") {
      if (spec !== crateReq) {
        table[crateName] = crateReq;
        changed = true;
      }
    } else if (spec && typeof spec === "object" && typeof spec.version === "string") {
      if (spec.version !== crateReq) {
        spec.version = crateReq;
        changed = true;
      }
    }
  }
  return changed;
}

async function main() {
  const { check, version: explicitVersion } = parseArgs(process.argv.slice(2));
  const cargoRaw = await readFile(ROOT_CARGO_TOML, "utf8");
  const currentMatch = /\[workspace\.package\][\s\S]*?^version\s*=\s*"([^"]+)"/m.exec(cargoRaw);
  if (!currentMatch) {
    throw new Error("Could not find [workspace.package].version in root Cargo.toml");
  }
  const targetVersion = explicitVersion ?? currentMatch[1];
  const crateReq = crateReqForVersion(targetVersion);

  const drifted = [];

  // 1. Root Cargo.toml ([workspace.package] + [workspace.dependencies] draki-*)
  let nextCargo = cargoRaw.replace(
    /(\[workspace\.package\][\s\S]*?^version\s*=\s*")([^"]+)(")/m,
    `$1${targetVersion}$3`,
  );
  nextCargo = nextCargo.replace(
    /^(draki(?:-[a-z0-9-]+)?\s*=\s*\{\s*version\s*=\s*")([^"]+)(")/gm,
    `$1${targetVersion}$3`,
  );
  if (nextCargo !== cargoRaw) {
    drifted.push("Cargo.toml");
    if (!check) await writeFile(ROOT_CARGO_TOML, nextCargo, "utf8");
  }

  // 2. .release-please-manifest.json
  const manifestRaw = await readFile(RELEASE_MANIFEST, "utf8");
  const manifest = JSON.parse(manifestRaw);
  if (manifest["."] !== targetVersion) {
    manifest["."] = targetVersion;
    drifted.push(".release-please-manifest.json");
    if (!check) {
      await writeFile(RELEASE_MANIFEST, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
    }
  }

  // 3. All workspace packages/*/package.json
  const pkgDirs = readdirSync(PACKAGES_DIR)
    .filter((name) => !name.startsWith(".") && existsSync(path.join(PACKAGES_DIR, name, "package.json")))
    .sort();

  for (const name of pkgDirs) {
    const pkgPath = path.join(PACKAGES_DIR, name, "package.json");
    const raw = await readFile(pkgPath, "utf8");
    const pkg = JSON.parse(raw);
    let changed = false;

    if (pkg.version !== targetVersion) {
      pkg.version = targetVersion;
      changed = true;
    }
    if (pkg.draki && typeof pkg.draki === "object") {
      if (updateCrateTable(pkg.draki.crates, crateReq)) changed = true;
      if (pkg.draki.engineCrates && typeof pkg.draki.engineCrates === "object") {
        for (const engineTable of Object.values(pkg.draki.engineCrates)) {
          if (updateCrateTable(engineTable, crateReq)) changed = true;
        }
      }
    }

    if (changed) {
      drifted.push(`packages/${name}/package.json`);
      if (!check) {
        await writeFile(pkgPath, `${JSON.stringify(pkg, null, 2)}\n`, "utf8");
      }
    }
  }

  if (check) {
    if (drifted.length > 0) {
      console.error(
        `Version drift detected (expected ${targetVersion} / crate req "${crateReq}") in:\n  - ${drifted.join("\n  - ")}`,
      );
      process.exit(1);
    }
    console.log(`[versions] all workspace manifests aligned at ${targetVersion} (crate req "${crateReq}")`);
  } else {
    console.log(
      `[versions] synced ${drifted.length} file(s) to ${targetVersion} (crate req "${crateReq}")`,
    );
  }
}

main().catch((err) => {
  console.error(err instanceof Error ? err.message : err);
  process.exit(1);
});
