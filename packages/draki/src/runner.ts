import { realpathSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runRunner } from "@draki/core/runner";

export * from "@draki/core/runner";

function isExecutedDirectly(): boolean {
  const entry = process.argv[1];
  if (!entry) return false;
  try {
    return realpathSync(entry) === realpathSync(fileURLToPath(import.meta.url));
  } catch {
    return resolve(entry) === fileURLToPath(import.meta.url);
  }
}

if (isExecutedDirectly()) {
  runRunner(process.argv.slice(2)).catch((err: unknown) => {
    if (err instanceof Error && err.name === "StaticEvalError") {
      console.error(`[StaticEvalError] ${err.message}`);
    } else {
      console.error(err);
    }
    process.exit(1);
  });
}
