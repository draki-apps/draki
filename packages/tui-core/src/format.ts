import { spawnSync } from "node:child_process";

const RUSTFMT_MAX_BUFFER_BYTES = 32 * 1024 * 1024;
const RUSTFMT_TIMEOUT_MS = 30_000;

/**
 * Format generated Rust code with `rustfmt --edition 2024` when available.
 * Falls back cleanly to the unformatted emitter output if `rustfmt` is not on PATH,
 * and logs a warning to stderr if `rustfmt` fails (e.g. syntax error, timeout, or ENOBUFS).
 */
export function formatRustCode(code: string): string {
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
