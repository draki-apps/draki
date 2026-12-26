import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { basename, dirname, extname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { StaticEvalError } from "./types.ts";

export const DRAKI_IMAGE_SYMBOL = Symbol.for("draki.image");

export interface ImageFileAsset {
  /** Output filename inside `<outDir>/images/` (e.g. "draki-banner-a1b2c3d4.png"). */
  readonly fileName: string;
  /** Raw encoded image bytes (PNG, JPEG, WebP, GIF, etc.) for `include_bytes!`. */
  readonly bytes: Uint8Array;
}

export interface ImageRef {
  readonly [DRAKI_IMAGE_SYMBOL]: true;
  /** Registered asset filename inside `<outDir>/images/`. */
  readonly fileName: string;
  /** Raw image file bytes embedded when this image is referenced. */
  readonly asset: ImageFileAsset;
}

const IMAGE_REGISTRY = new Map<string, ImageFileAsset>();

const SUPPORTED_IMAGE_EXTS = new Set([
  ".png",
  ".jpg",
  ".jpeg",
  ".webp",
  ".gif",
  ".bmp",
  ".ico",
]);

export function isImageRef(value: unknown): value is ImageRef {
  return (
    typeof value === "object" &&
    value !== null &&
    (value as Record<symbol, unknown>)[DRAKI_IMAGE_SYMBOL] === true
  );
}

export function resolveRegisteredImage(fileName: string): ImageFileAsset | undefined {
  return IMAGE_REGISTRY.get(fileName);
}

export function clearRegisteredImages(): void {
  IMAGE_REGISTRY.clear();
}

function sanitizeAssetStem(name: string): string {
  return name.toLowerCase().replace(/[^a-z0-9._-]+/g, "-");
}

function detectImageCallerDir(): string | undefined {
  const stack = new Error().stack;
  if (!stack) return undefined;
  const lines = stack.split("\n").slice(2);
  for (const line of lines) {
    const match =
      /(?:file:\/\/)?(\/[^\s):?]+\.[cm]?[jt]sx?)(?:\?[^\s):]+)?:\d+:\d+/.exec(line) ??
      /\((file:\/\/[^\s):?]+)(?:\?[^\s):]+)?:\d+:\d+\)/.exec(line);
    if (!match) continue;
    let filePath = match[1]!;
    if (filePath.startsWith("file://")) {
      try {
        filePath = fileURLToPath(filePath);
      } catch {
        continue;
      }
    }
    if (
      filePath.includes("/packages/core/src/images.ts") ||
      filePath.includes("/packages/core/src/guard.ts")
    ) {
      continue;
    }
    return dirname(filePath);
  }
  return undefined;
}

export function registerImageFromPath(
  imagePath: string,
  resolveFrom?: string,
): ImageRef {
  if (!imagePath || typeof imagePath !== "string") {
    throw new StaticEvalError(
      `localImage() / <Image src> requires a non-empty file path string.`,
    );
  }

  const candidateDirs = [
    resolveFrom,
    detectImageCallerDir(),
    process.cwd(),
  ].filter((d): d is string => Boolean(d));

  let absPath: string | undefined;
  for (const dir of candidateDirs) {
    const candidate = resolve(dir, imagePath);
    if (existsSync(candidate)) {
      absPath = candidate;
      break;
    }
  }

  if (!absPath) {
    throw new StaticEvalError(
      `Image file "${imagePath}" not found (searched from ${candidateDirs.join(", ")}).`,
    );
  }

  const ext = extname(absPath).toLowerCase();
  if (!SUPPORTED_IMAGE_EXTS.has(ext)) {
    throw new StaticEvalError(
      `Unsupported image format "${ext}" for "${imagePath}". Supported: ${Array.from(SUPPORTED_IMAGE_EXTS).join(", ")}.`,
    );
  }

  const raw = readFileSync(absPath);
  const bytes = new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength);
  const hash = createHash("sha256").update(bytes).digest("hex").slice(0, 8);
  const stem = sanitizeAssetStem(basename(absPath, ext));
  const fileName = `${stem}-${hash}${ext}`;

  const asset: ImageFileAsset = Object.freeze({ fileName, bytes });
  IMAGE_REGISTRY.set(fileName, asset);

  return Object.freeze({
    [DRAKI_IMAGE_SYMBOL]: true as const,
    fileName,
    asset,
  });
}

/**
 * Load a local raster image (.png, .jpg, .webp, .gif, ...) at compile time
 * so it is copied into `<outDir>/images/` and embedded via `include_bytes!`.
 */
export function localImage(
  imagePath: string,
  options?: { resolveFrom?: string },
): ImageRef {
  return registerImageFromPath(imagePath, options?.resolveFrom);
}
