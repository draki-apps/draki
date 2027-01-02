#!/usr/bin/env node
/**
 * Synchronizes (or verifies with `--check`) all Draki workspace versions across:
 * - root `Cargo.toml` (`[workspace.package]` + `[workspace.dependencies]` `draki-*`)
 * - `.release-please-manifest.json`
 * - `packages/*\/package.json` (`version`, `draki.crates[draki-*]`, `draki.engineCrates[*][draki-*]`)
 * - workspace `gpui` / `iced` engine dependency pins across all `Cargo.toml` manifests
 *   and `packages/*\/package.json` (`draki.crates`, `draki.engineCrates`), anchored to
 *   `crates/draki-gpui-core` and `crates/draki-iced-core`.
 *
 * Usage:
 *   node scripts/sync-draki-versions.mjs                # sync from root Cargo.toml
 *   node scripts/sync-draki-versions.mjs --version 0.2.0 # bump all to 0.2.0
 *   node scripts/sync-draki-versions.mjs --check        # fail if any manifest or engine pin drifted
 */
import { existsSync, readdirSync } from "node:fs";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const DEFAULT_REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

const TRACKED_ENGINE_CRATES = [
  "gpui",
  "gpui_platform",
  "gpui-component",
  "iced",
  "iced_runtime",
];

function parseArgs(argv) {
  let check = false;
  let version = null;
  let root = DEFAULT_REPO_ROOT;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--check") {
      check = true;
    } else if (arg === "--version") {
      version = argv[++i] ?? null;
    } else if (arg.startsWith("--version=")) {
      version = arg.slice("--version=".length);
    } else if (arg === "--root") {
      const val = argv[++i];
      if (!val) throw new Error("Missing path after --root");
      root = path.resolve(val);
    } else if (arg.startsWith("--root=")) {
      root = path.resolve(arg.slice("--root=".length));
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  return { check, version, root };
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

function isCargoDepSection(sectionHeader) {
  return /(?:^|\.)(?:dependencies|dev-dependencies|build-dependencies)$/.test(sectionHeader);
}

function parseCargoEnginePins(tomlRaw) {
  const pins = new Map();
  let currentSection = "";
  for (const rawLine of tomlRaw.split(/\r?\n/)) {
    const line = rawLine.replace(/#.*$/, "").trim();
    if (!line) continue;
    const secMatch = /^\[\[?([^\]]+?)\]?\]$/.exec(line);
    if (secMatch) {
      currentSection = line.startsWith("[[") ? "" : secMatch[1].trim();
      continue;
    }
    if (!isCargoDepSection(currentSection)) continue;

    for (const depName of TRACKED_ENGINE_CRATES) {
      const escaped = depName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      const direct = new RegExp(`^${escaped}\\s*=\\s*"([^"]+)"`).exec(line);
      const table = new RegExp(`^${escaped}\\s*=\\s*\\{[^}]*\\bversion\\s*=\\s*"([^"]+)"`).exec(
        line,
      );
      const ver = direct?.[1] ?? table?.[1] ?? null;
      if (ver !== null) {
        if (!pins.has(depName)) {
          pins.set(depName, new Set());
        }
        pins.get(depName).add(ver);
      }
    }
  }
  return pins;
}

function syncCargoEnginePinsInText(tomlRaw, canonicalPins) {
  const lines = tomlRaw.split("\n");
  let currentSection = "";
  const mismatches = [];

  for (let idx = 0; idx < lines.length; idx++) {
    const stripped = lines[idx].replace(/#.*$/, "").trim();
    if (!stripped) continue;
    const secMatch = /^\[\[?([^\]]+?)\]?\]$/.exec(stripped);
    if (secMatch) {
      currentSection = stripped.startsWith("[[") ? "" : secMatch[1].trim();
      continue;
    }
    if (!isCargoDepSection(currentSection)) continue;

    for (const [depName, expectedVer] of canonicalPins.entries()) {
      const escaped = depName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      const directRe = new RegExp(`^(\\s*${escaped}\\s*=\\s*")([^"]+)(".*)$`);
      const tableRe = new RegExp(
        `^(\\s*${escaped}\\s*=\\s*\\{[^#}]*\\bversion\\s*=\\s*")([^"]+)(".*)$`,
      );
      const dm = directRe.exec(lines[idx]);
      if (dm && dm[2] !== expectedVer) {
        mismatches.push(`${depName}: expected "${expectedVer}", found "${dm[2]}"`);
        lines[idx] = `${dm[1]}${expectedVer}${dm[3]}`;
        continue;
      }
      const tm = tableRe.exec(lines[idx]);
      if (tm && tm[2] !== expectedVer) {
        mismatches.push(`${depName}: expected "${expectedVer}", found "${tm[2]}"`);
        lines[idx] = `${tm[1]}${expectedVer}${tm[3]}`;
      }
    }
  }

  return { nextText: lines.join("\n"), mismatches };
}

function collectWorkspaceCargoTomls(dir, acc = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (
      entry.name.startsWith(".") ||
      entry.name === "target" ||
      entry.name === "node_modules" ||
      entry.name === "dist"
    ) {
      continue;
    }
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      collectWorkspaceCargoTomls(fullPath, acc);
    } else if (entry.isFile() && entry.name === "Cargo.toml") {
      acc.push(fullPath);
    }
  }
  return acc;
}

async function loadCanonicalEnginePins(gpuiCoreToml, icedCoreToml) {
  const gpuiRaw = await readFile(gpuiCoreToml, "utf8");
  const icedRaw = await readFile(icedCoreToml, "utf8");
  const gpuiPins = parseCargoEnginePins(gpuiRaw);
  const icedPins = parseCargoEnginePins(icedRaw);

  const canonical = new Map();
  for (const [sourceLabel, map, required] of [
    ["crates/draki-gpui-core/Cargo.toml", gpuiPins, ["gpui", "gpui_platform", "gpui-component"]],
    ["crates/draki-iced-core/Cargo.toml", icedPins, ["iced", "iced_runtime"]],
  ]) {
    for (const dep of required) {
      const versions = [...(map.get(dep) ?? [])];
      if (versions.length === 0) {
        throw new Error(`Missing canonical "${dep}" version pin in ${sourceLabel}`);
      }
      if (versions.length > 1) {
        throw new Error(
          `Inconsistent internal "${dep}" version pins in ${sourceLabel}: ${versions.join(", ")}`,
        );
      }
      canonical.set(dep, versions[0]);
    }
  }
  return canonical;
}

function updateCrateTable(table, crateReq, canonicalPins, pinMismatches) {
  if (!table || typeof table !== "object") return false;
  let changed = false;
  for (const [crateName, spec] of Object.entries(table)) {
    const expectedVer = isDrakiCrateName(crateName)
      ? crateReq
      : (canonicalPins?.get(crateName) ?? null);
    if (!expectedVer) continue;

    if (typeof spec === "string") {
      if (spec !== expectedVer) {
        if (!isDrakiCrateName(crateName)) {
          pinMismatches.push(`${crateName}: expected "${expectedVer}", found "${spec}"`);
        }
        table[crateName] = expectedVer;
        changed = true;
      }
    } else if (spec && typeof spec === "object" && typeof spec.version === "string") {
      if (spec.version !== expectedVer) {
        if (!isDrakiCrateName(crateName)) {
          pinMismatches.push(`${crateName}: expected "${expectedVer}", found "${spec.version}"`);
        }
        spec.version = expectedVer;
        changed = true;
      }
    }
  }
  return changed;
}

async function main() {
  const { check, version: explicitVersion, root: repoRoot } = parseArgs(process.argv.slice(2));
  const rootCargoToml = path.join(repoRoot, "Cargo.toml");
  const releaseManifest = path.join(repoRoot, ".release-please-manifest.json");
  const packagesDir = path.join(repoRoot, "packages");
  const gpuiCoreToml = path.join(repoRoot, "crates", "draki-gpui-core", "Cargo.toml");
  const icedCoreToml = path.join(repoRoot, "crates", "draki-iced-core", "Cargo.toml");

  const cargoRaw = await readFile(rootCargoToml, "utf8");
  const currentMatch = /\[workspace\.package\][\s\S]*?^version\s*=\s*"([^"]+)"/m.exec(cargoRaw);
  if (!currentMatch) {
    throw new Error("Could not find [workspace.package].version in root Cargo.toml");
  }
  const targetVersion = explicitVersion ?? currentMatch[1];
  const crateReq = crateReqForVersion(targetVersion);
  const canonicalEnginePins = await loadCanonicalEnginePins(gpuiCoreToml, icedCoreToml);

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
    if (!check) await writeFile(rootCargoToml, nextCargo, "utf8");
  }

  // 2. .release-please-manifest.json
  const manifestRaw = await readFile(releaseManifest, "utf8");
  const manifest = JSON.parse(manifestRaw);
  if (manifest["."] !== targetVersion) {
    manifest["."] = targetVersion;
    drifted.push(".release-please-manifest.json");
    if (!check) {
      await writeFile(releaseManifest, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
    }
  }

  // 3. All workspace packages/*/package.json (draki-* + gpui/iced engineCrates pins)
  const pkgDirs = readdirSync(packagesDir)
    .filter(
      (name) => !name.startsWith(".") && existsSync(path.join(packagesDir, name, "package.json")),
    )
    .sort();

  for (const name of pkgDirs) {
    const pkgPath = path.join(packagesDir, name, "package.json");
    const raw = await readFile(pkgPath, "utf8");
    const pkg = JSON.parse(raw);
    let changed = false;
    const pinMismatches = [];

    if (pkg.version !== targetVersion) {
      pkg.version = targetVersion;
      changed = true;
    }
    if (pkg.draki && typeof pkg.draki === "object") {
      if (updateCrateTable(pkg.draki.crates, crateReq, canonicalEnginePins, pinMismatches)) {
        changed = true;
      }
      if (pkg.draki.engineCrates && typeof pkg.draki.engineCrates === "object") {
        for (const engineTable of Object.values(pkg.draki.engineCrates)) {
          if (updateCrateTable(engineTable, crateReq, canonicalEnginePins, pinMismatches)) {
            changed = true;
          }
        }
      }
    }

    if (changed) {
      const detail = pinMismatches.length > 0 ? ` (${pinMismatches.join("; ")})` : "";
      drifted.push(`packages/${name}/package.json${detail}`);
      if (!check) {
        await writeFile(pkgPath, `${JSON.stringify(pkg, null, 2)}\n`, "utf8");
      }
    }
  }

  // 4. All workspace Cargo.toml files: validate gpui / iced engine pins
  const cargoTomls = collectWorkspaceCargoTomls(repoRoot).sort();
  for (const tomlPath of cargoTomls) {
    const relPath = path.relative(repoRoot, tomlPath).split(path.sep).join("/");
    const raw = await readFile(tomlPath, "utf8");
    const { nextText, mismatches } = syncCargoEnginePinsInText(raw, canonicalEnginePins);
    if (mismatches.length > 0) {
      drifted.push(`${relPath} (${mismatches.join("; ")})`);
      if (!check) {
        await writeFile(tomlPath, nextText, "utf8");
      }
    }
  }

  const gpuiSummary = `gpui="${canonicalEnginePins.get("gpui")}", gpui-component="${canonicalEnginePins.get("gpui-component")}"`;
  const icedSummary = `iced="${canonicalEnginePins.get("iced")}"`;

  if (check) {
    if (drifted.length > 0) {
      console.error(
        `Version or engine pin drift detected (expected ${targetVersion} / crate req "${crateReq}", ${gpuiSummary}, ${icedSummary}) in:\n  - ${drifted.join("\n  - ")}`,
      );
      process.exit(1);
    }
    console.log(
      `[versions] all workspace manifests aligned at ${targetVersion} (crate req "${crateReq}", ${gpuiSummary}, ${icedSummary})`,
    );
  } else {
    console.log(
      `[versions] synced ${drifted.length} file(s) to ${targetVersion} (crate req "${crateReq}", ${gpuiSummary}, ${icedSummary})`,
    );
  }
}

main().catch((err) => {
  console.error(err instanceof Error ? err.message : err);
  process.exit(1);
});
