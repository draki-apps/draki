import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";

const RUSTFMT_MAX_BUFFER_BYTES = 32 * 1024 * 1024;
const RUSTFMT_TIMEOUT_MS = 30_000;
const MAX_ENTRIES = 64;

/** `null` = not probed yet, `false` = `rustfmt` is not on PATH (cached after first ENOENT). */
let rustfmtAvailable: boolean | null = null;
/** PATH the availability probe / cache entries were computed under (re-probe when it changes). */
let probedPath: string | undefined;

/** Bounded LRU keyed by SHA-256 of the raw Rust input (Map preserves insertion order). */
const formatCache = new Map<string, string>();
let spawnCount = 0;
let cacheHits = 0;

function cacheGet(key: string): string | undefined {
  const hit = formatCache.get(key);
  if (hit === undefined) return undefined;
  formatCache.delete(key);
  formatCache.set(key, hit);
  return hit;
}

function cacheSet(key: string, value: string): void {
  formatCache.delete(key);
  formatCache.set(key, value);
  while (formatCache.size > MAX_ENTRIES) {
    const oldest = formatCache.keys().next().value;
    if (oldest === undefined) break;
    formatCache.delete(oldest);
  }
}

/** Diagnostics for tests: how many times `rustfmt` was spawned / served from cache. */
export function rustfmtCacheStats(): {
  spawns: number;
  hits: number;
  size: number;
  maxEntries: number;
  available: boolean | null;
} {
  return {
    spawns: spawnCount,
    hits: cacheHits,
    size: formatCache.size,
    maxEntries: MAX_ENTRIES,
    available: rustfmtAvailable,
  };
}

/** Reset the cache and availability probe (tests only). */
export function resetRustfmtCache(): void {
  formatCache.clear();
  rustfmtAvailable = null;
  probedPath = undefined;
  spawnCount = 0;
  cacheHits = 0;
}

/**
 * Format generated Rust code with `rustfmt --edition 2024` when available.
 * Falls back cleanly to the unformatted emitter output if `rustfmt` is not on PATH
 * (probed once, then cached), and logs a warning to stderr if `rustfmt` fails
 * (e.g. syntax error, timeout, or ENOBUFS). Successful results are memoised in a
 * bounded LRU so identical inputs never respawn `rustfmt`.
 */
export function formatRustCode(code: string): string {
  const currentPath = process.env.PATH ?? "";
  if (probedPath !== currentPath) {
    // A different PATH may resolve a different `rustfmt` binary: drop stale state.
    probedPath = currentPath;
    rustfmtAvailable = null;
    formatCache.clear();
  }
  if (rustfmtAvailable === false) return code;

  const key = createHash("sha256").update(code).digest("hex");
  const cached = cacheGet(key);
  if (cached !== undefined) {
    cacheHits += 1;
    return cached;
  }

  spawnCount += 1;
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
    maxBuffer: RUSTFMT_MAX_BUFFER_BYTES,
    timeout: RUSTFMT_TIMEOUT_MS,
  });

  const stderr = typeof res.stderr === "string" ? res.stderr.trim() : "";
  const detail = stderr.length > 0 ? `: ${stderr.slice(0, 500)}` : "";

  if (res.error) {
    const err = res.error as NodeJS.ErrnoException;
    if (err.code === "ENOENT") {
      rustfmtAvailable = false;
      return code;
    }
    if (err.code !== "EPIPE" || res.status === null) {
      process.stderr.write(
        `[draki] rustfmt failed (${err.code ?? "error"}): ${err.message}${detail}; falling back to unformatted Rust output.\n`,
      );
      return code;
    }
  }
  rustfmtAvailable = true;

  if (res.status === 0 && typeof res.stdout === "string" && res.stdout.length > 0) {
    cacheSet(key, res.stdout);
    return res.stdout;
  }

  if (res.status !== 0) {
    const statusDesc =
      res.status !== null ? `exit code ${res.status}` : `signal ${res.signal ?? "unknown"}`;
    process.stderr.write(
      `[draki] rustfmt failed (${statusDesc})${detail}; falling back to unformatted Rust output.\n`,
    );
  }

  return code;
}
