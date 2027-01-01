import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { basename, extname, resolve } from "node:path";
import {
  detectCallerDir,
  detectCallerDirFromStack,
  getActiveEvalEntryDir,
} from "./caller_dir.ts";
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
  const ok =
    typeof value === "object" &&
    value !== null &&
    (value as Record<symbol, unknown>)[DRAKI_IMAGE_SYMBOL] === true;
  if (ok) {
    const ref = value as ImageRef;
    if (ref.fileName && ref.asset && !IMAGE_REGISTRY.has(ref.fileName)) {
      IMAGE_REGISTRY.set(ref.fileName, ref.asset);
    }
  }
  return ok;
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

export const detectImageCallerDirFromStack = detectCallerDirFromStack;

export function registerImageFromPath(
  imagePath: string,
  resolveFrom?: string,
): ImageRef {
  if (!imagePath || typeof imagePath !== "string") {
    throw new StaticEvalError(
      `localImage() / <Image src> requires a non-empty file path string.`,
    );
  }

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
