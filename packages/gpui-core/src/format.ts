import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { accessSync, constants, statSync, type Stats } from "node:fs";
import { delimiter, join } from "node:path";

const RUSTFMT_MAX_BUFFER_BYTES = 32 * 1024 * 1024;
const RUSTFMT_TIMEOUT_MS = 30_000;

/** Maximum number of formatted outputs retained by the in-memory LRU cache. */
const MAX_ENTRIES = 64;

/**
 * Bounded LRU of successful `rustfmt` outputs keyed by the SHA-256 of the raw Rust input
 * plus the identity (path, inode, size, mtime) of the resolved `rustfmt` binary, so a
 * re-emit of identical code skips spawning `rustfmt` while a different/updated binary
 * never serves stale output.
 */
const formatCache = new Map<string, string>();

interface ResolvedRustfmt {
  path: string;
  stats: Stats;
}

function rustfmtCandidateNames(): string[] {
  if (process.platform !== "win32") return ["rustfmt"];
  const exts = (process.env.PATHEXT ?? ".EXE;.CMD;.BAT;.COM")
    .split(";")
    .filter((ext) => ext.length > 0);
  return ["rustfmt", ...exts.map((ext) => `rustfmt${ext.toLowerCase()}`)];
}

/**
 * Resolves the first `rustfmt` regular file on `PATH` without spawning a process.
 * Returning `null` means a spawn would fail with `ENOENT`, so availability is known up front
 * (and re-evaluated cheaply via `stat` when `PATH` or its contents change).
 */
function resolveRustfmt(): ResolvedRustfmt | null {
  const dirs = (process.env.PATH ?? "").split(delimiter).filter((dir) => dir.length > 0);
  const names = rustfmtCandidateNames();
  let firstNonExecutable: ResolvedRustfmt | null = null;
  for (const dir of dirs) {
    for (const name of names) {
      const candidate = join(dir, name);
      try {
        const stats = statSync(candidate);
        if (!stats.isFile()) continue;
        if (process.platform !== "win32") {
          try {
            accessSync(candidate, constants.X_OK);
          } catch {
            if (firstNonExecutable === null) {
              firstNonExecutable = { path: candidate, stats };
            }
            continue;
          }
        }
        return { path: candidate, stats };
      } catch {
        // Not present in this PATH entry.
      }
    }
  }
  return firstNonExecutable;
}

function cacheKey(code: string, bin: ResolvedRustfmt): string {
  const digest = createHash("sha256").update(code).digest("hex");
  const { ino, size, mtimeMs } = bin.stats;
  return `${digest}\0${bin.path}\0${ino}\0${size}\0${mtimeMs}`;
}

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

/** Clears the in-memory `rustfmt` LRU cache (primarily for deterministic tests). */
export function resetRustfmtCache(): void {
  formatCache.clear();
}

/**
 * Format generated Rust code with `rustfmt --edition 2024` when available.
 * Falls back cleanly to the unformatted output if `rustfmt` is not on PATH,
 * and logs a warning to stderr if `rustfmt` fails (e.g. syntax error, timeout, or ENOBUFS).
 *
 * Successful outputs are memoized in a bounded LRU (64 entries) keyed by the SHA-256 of the
 * input and the resolved `rustfmt` binary identity, so warm re-emits skip the ~1.4 s spawn.
 */
export function formatRustCode(code: string): string {
  const bin = resolveRustfmt();
  if (!bin) {
    return code;
  }
  const key = cacheKey(code, bin);
  const cached = cacheGet(key);
  if (cached !== undefined) {
    return cached;
  }

  const res = spawnSync(bin.path, ["--edition", "2024"], {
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
      return code;
    }
    if (err.code !== "EPIPE" || res.status === null) {
      process.stderr.write(
        `[draki] rustfmt failed (${err.code ?? "error"}): ${err.message}${detail}; falling back to unformatted Rust output.\n`,
      );
      return code;
    }
  }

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
