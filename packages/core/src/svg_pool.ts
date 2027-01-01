import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { StaticEvalError } from "./types/base.ts";

/**
 * Interns an SVG XML payload into a content-hashed `SVG_ICON_<SHA256_8>` pool entry.
 *
 * Content-addressing ensures adding, removing, or reordering icons across routes never
 * renumbers unrelated `SVG_ICON_*` symbols or shifts their `static_svg` cache keys.
 * If two distinct SVGs ever collide on the 8-hex-character prefix, the identifier
 * deterministically widens by 4 hex digits at a time (up to 64 hex chars), falling back
 * to `_2`, `_3`, ... suffixes only on full-digest collisions.
 */
export function internSvgPoolIcon(
  xml: string,
  svgPool: Map<string, string>,
  digestFn?: (xml: string) => string,
): string {
  const existing = svgPool.get(xml);
  if (existing) {
    return existing;
  }

  const rawDigest = (
    digestFn ? digestFn(xml) : createHash("sha256").update(xml, "utf8").digest("hex")
  ).toUpperCase();
  const hex = /^[0-9A-F]{8,}$/.test(rawDigest)
    ? rawDigest
    : createHash("sha256").update(rawDigest, "utf8").digest("hex").toUpperCase();

  const usedNames = new Set<string>(svgPool.values());
  for (let len = 8; len <= hex.length; len = Math.min(hex.length, len + 4)) {
    const candidate = `SVG_ICON_${hex.slice(0, len)}`;
    if (!usedNames.has(candidate)) {
      svgPool.set(xml, candidate);
      return candidate;
    }
    if (len === hex.length) {
      break;
    }
  }

  let suffix = 2;
  while (true) {
    const candidate = `SVG_ICON_${hex}_${suffix}`;
    if (!usedNames.has(candidate)) {
      svgPool.set(xml, candidate);
      return candidate;
    }
    suffix += 1;
  }
}

/**
 * Returns `[xml, constName]` entries sorted lexicographically by `constName` so emitted
 * `.rodata` layout is completely invariant to page/component traversal order.
 */
export function sortSvgPoolEntries(
  svgPool: ReadonlyMap<string, string>,
): Array<[string, string]> {
  return Array.from(svgPool.entries()).sort((a, b) =>
    a[1] < b[1] ? -1 : a[1] > b[1] ? 1 : 0,
  );
}

/**
 * Validates and normalizes an optional `bundle.inlineAssetMaxBytes` threshold.
 */
export function parseInlineAssetMaxBytes(
  value: unknown,
  contextLabel = "bundle.inlineAssetMaxBytes",
): number | undefined {
  if (value === undefined || value === null) {
    return undefined;
  }
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    !Number.isInteger(value) ||
    value < 0
  ) {
    throw new StaticEvalError(
      `Invalid "${contextLabel}": expected a non-negative integer byte threshold.`,
    );
  }
  return value;
}

export interface ResolveInlineAssetMaxBytesOptions {
  explicit?: number | undefined;
  contextValue?: number | undefined;
  projectDir?: string | undefined;
  engine?: string | undefined;
}

/**
 * Resolves the effective `bundle.inlineAssetMaxBytes` threshold from explicit target options,
 * `EmitContext`, or `<projectDir>/draki.json` (`targets.<engine>.bundle.inlineAssetMaxBytes`
 * overriding `bundle.inlineAssetMaxBytes`).
 *
 * Returns `undefined` when unconfigured (preserving 100% backward-compatible inlining) or when
 * `bundle.targets` exclusively targets `"wasm"`.
 */
export function resolveInlineAssetMaxBytes(
  options: ResolveInlineAssetMaxBytesOptions,
): number | undefined {
  const explicit = parseInlineAssetMaxBytes(options.explicit);
  if (explicit !== undefined) {
    return explicit;
  }
  const fromCtx = parseInlineAssetMaxBytes(options.contextValue);
  if (fromCtx !== undefined) {
    return fromCtx;
  }
  if (!options.projectDir) {
    return undefined;
  }

  const drakiJsonPath = join(options.projectDir, "draki.json");
  if (!existsSync(drakiJsonPath)) {
    return undefined;
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(readFileSync(drakiJsonPath, "utf8"));
  } catch {
    return undefined;
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return undefined;
  }

  const rootObj = parsed as Record<string, unknown>;
  const rootBundle =
    rootObj.bundle && typeof rootObj.bundle === "object" && !Array.isArray(rootObj.bundle)
      ? (rootObj.bundle as Record<string, unknown>)
      : undefined;

  let engineBundle: Record<string, unknown> | undefined;
  if (
    options.engine &&
    rootObj.targets &&
    typeof rootObj.targets === "object" &&
    !Array.isArray(rootObj.targets)
  ) {
    const engineEntry = (rootObj.targets as Record<string, unknown>)[options.engine];
    if (engineEntry && typeof engineEntry === "object" && !Array.isArray(engineEntry)) {
      const ovBundle = (engineEntry as Record<string, unknown>).bundle;
      if (ovBundle && typeof ovBundle === "object" && !Array.isArray(ovBundle)) {
        engineBundle = ovBundle as Record<string, unknown>;
      }
    }
  }

  const configuredTargets =
    Array.isArray(engineBundle?.targets) && engineBundle.targets.length > 0
      ? engineBundle.targets
      : Array.isArray(rootBundle?.targets) && rootBundle.targets.length > 0
        ? rootBundle.targets
        : undefined;

  if (
    configuredTargets &&
    configuredTargets.every(
      (item) => typeof item === "string" && item.trim().toLowerCase() === "wasm",
    )
  ) {
    return undefined;
  }

  if (engineBundle && "inlineAssetMaxBytes" in engineBundle) {
    return parseInlineAssetMaxBytes(
      engineBundle.inlineAssetMaxBytes,
      `targets.${options.engine}.bundle.inlineAssetMaxBytes`,
    );
  }
  if (rootBundle && "inlineAssetMaxBytes" in rootBundle) {
    return parseInlineAssetMaxBytes(
      rootBundle.inlineAssetMaxBytes,
      "bundle.inlineAssetMaxBytes",
    );
  }
  return undefined;
}

/**
 * Returns `true` when an asset of `byteLength` bytes exceeds `inlineAssetMaxBytes` and should
 * be emitted under `draki-assets/` for runtime loading via `draki_runtime::resource_path(...)`.
 */
export function shouldExternalizeAsset(
  byteLength: number,
  inlineAssetMaxBytes: number | undefined,
): boolean {
  return inlineAssetMaxBytes !== undefined && byteLength > inlineAssetMaxBytes;
}
