import { dirname, win32 } from "node:path";
import { fileURLToPath } from "node:url";

const SELF_MARKERS = [
  "/packages/core/src/caller_dir.ts",
  "/@draki/core/src/caller_dir.ts",
];

function stripQueryString(rawPath: string): string {
  const queryIdx = rawPath.indexOf("?");
  return queryIdx === -1 ? rawPath : rawPath.slice(0, queryIdx);
}

function normalizeStackFilePath(raw: string): string | undefined {
  let filePath = stripQueryString(raw.trim());
  if (!filePath || filePath.startsWith("node:") || filePath.startsWith("internal/")) {
    return undefined;
  }
  if (filePath.startsWith("file://")) {
    try {
      filePath = fileURLToPath(filePath);
    } catch {
      return undefined;
    }
  }
  if (!/\.(?:[cm]?[jt]sx?|mdx)$/i.test(filePath)) {
    return undefined;
  }
  return filePath;
}

function dirnameCrossPlatform(filePath: string): string {
  if (/^[A-Za-z]:[\\/]/.test(filePath) || filePath.startsWith("\\\\")) {
    return win32.dirname(filePath);
  }
  return dirname(filePath);
}

/**
 * Extracts the first non-internal caller file's directory from a V8/Node stack trace,
 * supporting POSIX paths, Windows drive/UNC paths (`D:\...`, `\\server\...`), and `file://` URLs.
 */
export function extractCallerDirFromStack(
  stack: string | undefined,
  ignoredMarkers: readonly string[] = [],
): string | undefined {
  if (!stack) return undefined;
  const lines = stack.split("\n").slice(1);
  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed.startsWith("at ")) continue;

    let locPart: string;
    if (trimmed.endsWith(")")) {
      const openIdx = trimmed.indexOf(" (");
      if (openIdx === -1) continue;
      locPart = trimmed.slice(openIdx + 2, -1);
    } else {
      locPart = trimmed.replace(/^at\s+(?:async\s+)?/, "");
    }

    const match = /^(.*):(\d+):(\d+)$/.exec(locPart);
    if (!match) continue;

    const filePath = normalizeStackFilePath(match[1]!);
    if (!filePath) continue;

    const normalizedSlashes = filePath.replace(/\\/g, "/");
    if (
      SELF_MARKERS.some((marker) => normalizedSlashes.includes(marker)) ||
      ignoredMarkers.some((marker) => normalizedSlashes.includes(marker))
    ) {
      continue;
    }
    return dirnameCrossPlatform(filePath);
  }
  return undefined;
}

/** Captures the caller's source directory from the current call stack. */
export function detectCallerDir(ignoredMarkers: readonly string[] = []): string | undefined {
  return extractCallerDirFromStack(new Error().stack, ignoredMarkers);
}
