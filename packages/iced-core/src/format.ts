import { spawnSync } from "node:child_process";

/**
 * Format generated Rust code with `rustfmt --edition 2024` when available.
 * Falls back cleanly to the unformatted emitter output if `rustfmt` is not on PATH.
 */
export function formatRustCode(code: string): string {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.status === 0 && typeof res.stdout === "string" && res.stdout.length > 0) {
    return res.stdout;
  }
  return code;
}
