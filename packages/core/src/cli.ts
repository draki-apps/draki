#!/usr/bin/env node
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { buildProject, loadDrakiConfig } from "./config.ts";
import { evaluatePageFile } from "./eval.ts";
import { StaticEvalError } from "./types.ts";
import { renderIrToXml } from "./xml.ts";

async function runCli(argv: string[]): Promise<void> {
  const [command, ...rest] = argv;

  if (!command || command === "--help" || command === "-h") {
    console.log(
      [
        "draki — Draki compile-time TSX compiler CLI",
        "",
        "Usage:",
        "  draki build [--config draki.config.ts]",
        "  draki eval --entry <page.tsx> [--kind page|layout] [--xml]",
      ].join("\n"),
    );
    return;
  }

  if (command === "build") {
    let configArg = "draki.config.ts";
    for (let i = 0; i < rest.length; i++) {
      if ((rest[i] === "--config" || rest[i] === "-c") && rest[i + 1]) {
        configArg = rest[++i]!;
      }
    }
    const absConfig = resolve(configArg);
    const projectDir = dirname(absConfig);
    const config = await loadDrakiConfig(absConfig);
    const result = await buildProject(config, projectDir);

    for (const file of result.files) {
      const rel = relative(projectDir, file.path) || file.path;
      console.log(`[draki:${result.targets.join(",")}] generated ${rel}`);
    }
    return;
  }

  if (command === "eval") {
    let entry: string | undefined;
    let kind: "page" | "layout" = "page";
    let xml = false;

    for (let i = 0; i < rest.length; i++) {
      const flag = rest[i];
      if (flag === "--entry" && rest[i + 1]) {
        entry = rest[++i];
      } else if (flag === "--kind" && rest[i + 1]) {
        const k = rest[++i];
        if (k !== "page" && k !== "layout") {
          throw new StaticEvalError(`Invalid --kind "${k}"; expected "page" or "layout".`);
        }
        kind = k;
      } else if (flag === "--xml") {
        xml = true;
      }
    }

    if (!entry) {
      throw new StaticEvalError(`draki eval requires --entry <path.tsx>.`);
    }

    const doc = await evaluatePageFile({ entry, kind });
    console.log(xml ? renderIrToXml(doc.root) : JSON.stringify(doc, null, 2));
    return;
  }

  throw new StaticEvalError(`Unknown command "${command}". Run "draki --help".`);
}

const isMain =
  process.argv[1] !== undefined &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isMain) {
  runCli(process.argv.slice(2)).catch((err) => {
    if (err instanceof StaticEvalError) {
      console.error(`[StaticEvalError] ${err.message}`);
    } else {
      console.error(err);
    }
    process.exit(1);
  });
}
