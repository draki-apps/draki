import { spawnSync } from "node:child_process";

const RUSTFMT_MAX_BUFFER_BYTES = 32 * 1024 * 1024;
const RUSTFMT_TIMEOUT_MS = 30_000;

/**
 * Format generated Rust code with `rustfmt --edition 2024` when available.
 * Falls back cleanly to the unformatted output ONLY if `rustfmt` is not installed (`ENOENT`).
 * Throws an Error containing `rustfmt` stderr when formatting fails or exits non-zero.
 */
export function formatRustCode(code: string): string {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
    maxBuffer: RUSTFMT_MAX_BUFFER_BYTES,
    timeout: RUSTFMT_TIMEOUT_MS,
  });

  if (res.error) {
    const err = res.error as Error & { code?: string };
    if (err.code === "ENOENT") {
      return code;
    }
    if (err.code !== "EPIPE" || res.status === null) {
      throw new Error(`rustfmt failed (${err.code ?? "error"}): ${err.message}`);
    }
  }

  if (res.status === 0 && typeof res.stdout === "string") {
    return res.stdout.length > 0 || code.trim().length === 0 ? res.stdout : code;
  }

  const stderr = typeof res.stderr === "string" ? res.stderr.trim() : "";
  const statusDesc =
    res.status !== null ? `exit code ${res.status}` : `signal ${res.signal ?? "unknown"}`;
  const detail = stderr.length > 0 ? `:\n${stderr}` : "";
  throw new Error(`rustfmt failed with ${statusDesc}${detail}`);
}
