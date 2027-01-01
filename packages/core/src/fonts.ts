import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { basename, dirname, extname, resolve } from "node:path";
import { inflateSync } from "node:zlib";
import {
  detectCallerDir,
  detectCallerDirFromStack,
  getActiveEvalEntryDir,
} from "./caller_dir.ts";
import { StaticEvalError, type FontStyle } from "./types.ts";

export const DRAKI_FONT_SYMBOL = Symbol.for("draki.font");

export interface FontFileAsset {
  /** Output filename inside `<outDir>/fonts/` (e.g. "jetbrains-mono-latin-400-normal.ttf"). */
  readonly fileName: string;
  /** Standard SFNT (.ttf or .otf) binary bytes ready for native font engines like fontdb/cosmic-text. */
  readonly bytes: Uint8Array;
}

export interface FontRef {
  readonly [DRAKI_FONT_SYMBOL]: true;
  /** Font family name registered in the native font engine (e.g. "JetBrains Mono"). */
  readonly family: string;
  /** Next.js-style utility class token (can be passed directly into `class` / `twMerge` / `cva`). */
  readonly className: string;
  /** Materialized native font binaries (.ttf / .otf) embedded when this font is referenced. */
  readonly files: readonly FontFileAsset[];
}

export interface FontsourceOptions {
  /** Weights to bundle (defaults to `[400]` to keep native binary size small). */
  weights?: readonly number[];
  /** Single subset to bundle (defaults to package `defSubset`, usually `"latin"`). */
  subset?: string;
  /** Multiple subsets to bundle (overrides `subset` when provided). */
  subsets?: readonly string[];
  /** Font styles to bundle (defaults to `["normal"]`). */
  styles?: readonly FontStyle[];
  /** Optional directory to resolve the Fontsource npm package from. */
  resolveFrom?: string;
}

export interface LocalFontOptions {
  /** Font family name matching the font file's internal family metadata. */
  family: string;
  /** One or more paths to `.ttf`, `.otf`, or `.woff` files. */
  files: string | readonly string[];
  /** Optional base directory for resolving relative font file paths. */
  resolveFrom?: string;
}

interface FontsourceMetadata {
  id: string;
  family: string;
  subsets: string[];
  weights: number[];
  styles: string[];
  defSubset?: string;
}

const FONT_REGISTRY = new Map<string, FontRef>();

export function isFontRef(value: unknown): value is FontRef {
  return (
    typeof value === "object" &&
    value !== null &&
    (value as Record<symbol, unknown>)[DRAKI_FONT_SYMBOL] === true
  );
}

export function resolveRegisteredFont(family: string): FontRef | undefined {
  return FONT_REGISTRY.get(family);
}

export function clearRegisteredFonts(): void {
  FONT_REGISTRY.clear();
}

export function encodeFontClassName(family: string): string {
  const escaped = family.trim().replace(/'/g, "\\'").replace(/\s+/g, "_");
  return `font-['${escaped}']`;
}

/**
 * Losslessly decode a WOFF 1.0 font buffer into standard SFNT (.ttf or .otf) bytes
 * using Node's built-in zlib (zero external dependencies).
 */
export function decodeWoffToSfnt(woff: Uint8Array): {
  bytes: Uint8Array;
  ext: ".ttf" | ".otf";
} {
  const buf = Buffer.from(woff.buffer, woff.byteOffset, woff.byteLength);
  if (buf.length < 44) {
    throw new StaticEvalError(`Invalid WOFF font: buffer too short (${buf.length} bytes).`);
  }

  const signature = buf.readUInt32BE(0);
  if (signature !== 0x774f4646 /* 'wOFF' */) {
    throw new StaticEvalError(
      `Invalid WOFF signature: expected 0x774F4646 ('wOFF'), got 0x${signature.toString(16)}.`,
    );
  }

  const flavor = buf.readUInt32BE(4);
  const numTables = buf.readUInt16BE(12);
  const ext: ".ttf" | ".otf" = flavor === 0x4f54544f /* 'OTTO' */ ? ".otf" : ".ttf";

  if (buf.length < 44 + numTables * 20) {
    throw new StaticEvalError(`Truncated WOFF table directory.`);
  }

  interface TableEntry {
    tag: number;
    origChecksum: number;
    origLength: number;
    data: Buffer;
  }

  const tables: TableEntry[] = [];
  for (let i = 0; i < numTables; i++) {
    const entryOffset = 44 + i * 20;
    const tag = buf.readUInt32BE(entryOffset);
    const offset = buf.readUInt32BE(entryOffset + 4);
    const compLength = buf.readUInt32BE(entryOffset + 8);
    const origLength = buf.readUInt32BE(entryOffset + 12);
    const origChecksum = buf.readUInt32BE(entryOffset + 16);

    if (offset + compLength > buf.length) {
      throw new StaticEvalError(`Corrupted WOFF table bounds for table #${i}.`);
    }

    const slice = buf.subarray(offset, offset + compLength);
    const data = compLength < origLength ? inflateSync(slice) : Buffer.from(slice);
    if (data.length !== origLength) {
      throw new StaticEvalError(
        `WOFF table #${i} decompressed to ${data.length} bytes, expected ${origLength}.`,
      );
    }

    tables.push({ tag, origChecksum, origLength, data });
  }

  // SFNT table records must be sorted ascending by 4-byte tag.
  tables.sort((a, b) => a.tag - b.tag);

  // Compute SFNT offset table binary-search parameters.
  let maxPow2 = 1;
  let entrySelector = 0;
  while (maxPow2 * 2 <= numTables) {
    maxPow2 *= 2;
    entrySelector += 1;
  }
  const searchRange = maxPow2 * 16;
  const rangeShift = numTables * 16 - searchRange;

  const headerSize = 12 + numTables * 16;
  let totalSize = headerSize;
  const tableOffsets: number[] = [];
  for (const t of tables) {
    tableOffsets.push(totalSize);
    totalSize += (t.origLength + 3) & ~3;
  }

  const out = Buffer.alloc(totalSize);
  out.writeUInt32BE(flavor, 0);
  out.writeUInt16BE(numTables, 4);
  out.writeUInt16BE(searchRange, 6);
  out.writeUInt16BE(entrySelector, 8);
  out.writeUInt16BE(rangeShift, 10);

  for (let i = 0; i < numTables; i++) {
    const t = tables[i]!;
    const recOffset = 12 + i * 16;
    const dataOffset = tableOffsets[i]!;
    out.writeUInt32BE(t.tag, recOffset);
    out.writeUInt32BE(t.origChecksum, recOffset + 4);
    out.writeUInt32BE(dataOffset, recOffset + 8);
    out.writeUInt32BE(t.origLength, recOffset + 12);
    t.data.copy(out, dataOffset);
  }

  return { bytes: new Uint8Array(out.buffer, out.byteOffset, out.byteLength), ext };
}

export const detectFontCallerDirFromStack = detectCallerDirFromStack;

function resolveFontsourceMetadataPath(
  packageName: string,
  resolveFrom?: string,
): string {
  const candidateDirs = Array.from(
    new Set(
      [
        resolveFrom,
        detectCallerDir(),
        getActiveEvalEntryDir(),
        process.cwd(),
      ].filter((d): d is string => Boolean(d)),
    ),
  );

  for (const dir of candidateDirs) {
    try {
      const req = createRequire(resolve(dir, "package.json"));
      return req.resolve(`${packageName}/metadata.json`);
    } catch {
      // Try next candidate base directory.
    }
  }

  throw new StaticEvalError(
    `Could not resolve Fontsource package "${packageName}". ` +
      `Install it as a devDependency (e.g. \`pnpm add -D ${packageName}\`).`,
  );
}

function sanitizeAssetFileName(name: string): string {
  return name.toLowerCase().replace(/[^a-z0-9._-]+/g, "-");
}

function loadFontFileAsset(absPath: string, desiredStem?: string): FontFileAsset {
  if (!existsSync(absPath)) {
    throw new StaticEvalError(`Font file not found: "${absPath}".`);
  }
  const raw = readFileSync(absPath);
  const rawExt = extname(absPath).toLowerCase();
  const stem = desiredStem ?? basename(absPath, rawExt);

  if (rawExt === ".woff") {
    const decoded = decodeWoffToSfnt(raw);
    return {
      fileName: sanitizeAssetFileName(`${stem}${decoded.ext}`),
      bytes: decoded.bytes,
    };
  }
  if (rawExt === ".ttf" || rawExt === ".otf") {
    return {
      fileName: sanitizeAssetFileName(`${stem}${rawExt}`),
      bytes: new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength),
    };
  }
  throw new StaticEvalError(
    `Unsupported font file format "${rawExt}" in "${absPath}". Supported formats: .woff, .ttf, .otf.`,
  );
}

function registerFontRef(family: string, files: FontFileAsset[]): FontRef {
  const existing = FONT_REGISTRY.get(family);
  const mergedFiles = new Map<string, FontFileAsset>();
  if (existing) {
    for (const f of existing.files) mergedFiles.set(f.fileName, f);
  }
  for (const f of files) {
    mergedFiles.set(f.fileName, f);
  }

  const ref: FontRef = Object.freeze({
    [DRAKI_FONT_SYMBOL]: true as const,
    family,
    className: encodeFontClassName(family),
    files: Object.freeze(Array.from(mergedFiles.values())),
  });
  FONT_REGISTRY.set(family, ref);
  return ref;
}

const ALLOWED_FONTSOURCE_OPTION_KEYS = new Set([
  "weights",
  "subset",
  "subsets",
  "styles",
  "resolveFrom",
]);

const FONTSOURCE_KEY_TYPO_HINTS: Readonly<Record<string, string>> = {
  weight: "weights",
  style: "styles",
};

const ALLOWED_LOCAL_FONT_OPTION_KEYS = new Set(["family", "files", "resolveFrom"]);

/**
 * Load a `@fontsource/*` npm package at compile time, decoding selected `.woff`
 * subsets/weights losslessly into native `.ttf`/`.otf` assets for zero-network builds.
 */
export function fontsource(
  packageName: string,
  options: FontsourceOptions = {},
): FontRef {
  if (!packageName || typeof packageName !== "string") {
    throw new StaticEvalError(`fontsource() requires a package name string (e.g. "@fontsource/jetbrains-mono").`);
  }
  if (options === null || typeof options !== "object" || Array.isArray(options)) {
    throw new StaticEvalError(`fontsource("${packageName}") options must be a plain object.`);
  }
  for (const key of Object.keys(options)) {
    if (!ALLOWED_FONTSOURCE_OPTION_KEYS.has(key)) {
      const hint = FONTSOURCE_KEY_TYPO_HINTS[key];
      const suggestion = hint ? ` Did you mean "${hint}"?` : "";
      throw new StaticEvalError(
        `Unknown option "${key}" passed to fontsource("${packageName}").${suggestion} ` +
          `Allowed options: ${Array.from(ALLOWED_FONTSOURCE_OPTION_KEYS).join(", ")}.`,
      );
    }
  }

  const metadataPath = resolveFontsourceMetadataPath(packageName, options.resolveFrom);
  const pkgDir = dirname(metadataPath);
  const metadata = JSON.parse(readFileSync(metadataPath, "utf8")) as FontsourceMetadata;

  const subsets = options.subsets
    ? [...options.subsets]
    : [options.subset ?? metadata.defSubset ?? "latin"];
  const weights = options.weights && options.weights.length > 0 ? [...options.weights] : [400];
  const styles: FontStyle[] =
    options.styles && options.styles.length > 0 ? [...options.styles] : ["normal"];

  const assets: FontFileAsset[] = [];
  for (const subset of subsets) {
    if (!metadata.subsets.includes(subset)) {
      throw new StaticEvalError(
        `Fontsource package "${packageName}" does not include subset "${subset}". Available: ${metadata.subsets.join(", ")}.`,
      );
    }
    for (const weight of weights) {
      if (!metadata.weights.includes(weight)) {
        throw new StaticEvalError(
          `Fontsource package "${packageName}" does not include weight ${weight}. Available: ${metadata.weights.join(", ")}.`,
        );
      }
      for (const style of styles) {
        if (!metadata.styles.includes(style)) {
          throw new StaticEvalError(
            `Fontsource package "${packageName}" does not include style "${style}". Available: ${metadata.styles.join(", ")}.`,
          );
        }
        const stem = `${metadata.id}-${subset}-${weight}-${style}`;
        const woffPath = resolve(pkgDir, "files", `${stem}.woff`);
        const ttfPath = resolve(pkgDir, "files", `${stem}.ttf`);
        const otfPath = resolve(pkgDir, "files", `${stem}.otf`);

        const chosenPath = existsSync(ttfPath)
          ? ttfPath
          : existsSync(otfPath)
            ? otfPath
            : existsSync(woffPath)
              ? woffPath
              : null;

        if (!chosenPath) {
          throw new StaticEvalError(
            `Fontsource package "${packageName}" is missing a .woff/.ttf/.otf file for "${stem}". ` +
              `(Note: @fontsource-variable/* only ships .woff2; use the standard @fontsource/* package or localFont().)`,
          );
        }
        assets.push(loadFontFileAsset(chosenPath, stem));
      }
    }
  }

  return registerFontRef(metadata.family, assets);
}

/**
 * Load one or more local `.ttf`, `.otf`, or `.woff` font files at compile time.
 */
export function localFont(options: LocalFontOptions): FontRef {
  if (!options || typeof options !== "object" || Array.isArray(options)) {
    throw new StaticEvalError(`localFont() requires an options object with "family" and "files".`);
  }
  for (const key of Object.keys(options)) {
    if (!ALLOWED_LOCAL_FONT_OPTION_KEYS.has(key)) {
      throw new StaticEvalError(
        `Unknown option "${key}" passed to localFont(). Allowed options: ${Array.from(ALLOWED_LOCAL_FONT_OPTION_KEYS).join(", ")}.`,
      );
    }
  }
  if (!options.family || typeof options.family !== "string") {
    throw new StaticEvalError(`localFont() requires a non-empty "family" name.`);
  }
  const candidateDirs = Array.from(
    new Set(
      [
        options.resolveFrom,
        detectCallerDir(),
        getActiveEvalEntryDir(),
        process.cwd(),
      ].filter((d): d is string => Boolean(d)),
    ),
  );
  const fileList = Array.isArray(options.files) ? options.files : [options.files];
  if (fileList.length === 0) {
    throw new StaticEvalError(`localFont("${options.family}") requires at least one font file path.`);
  }

  const assets = fileList.map((filePath) => {
    let absPath: string | undefined;
    for (const dir of candidateDirs) {
      const candidate = resolve(dir, filePath);
      if (existsSync(candidate)) {
        absPath = candidate;
        break;
      }
    }
    if (!absPath) {
      throw new StaticEvalError(
        `Font file "${filePath}" not found (searched from ${candidateDirs.join(", ")}).`,
      );
    }
    return loadFontFileAsset(absPath);
  });
  return registerFontRef(options.family, assets);
}
