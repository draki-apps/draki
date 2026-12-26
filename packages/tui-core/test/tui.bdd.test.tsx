/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { after } from "node:test";
import { fileURLToPath } from "node:url";
import {
  Button,
  Column,
  Container,
  For,
  Row,
  Show,
  Text,
  batch,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
} from "@draki/core";
import {
  TuiBox,
  TuiGauge,
  TuiList,
  TuiSparkline,
  TuiStatusBar,
  generateTuiAppRs,
  tui,
} from "../src/index.ts";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, "../../..");
const FEATURE_PATH = resolve(REPO_ROOT, "tests/bdd/features/14_tui_engine.feature");
const TUI_BDD_PROJECT_DIR = join(tmpdir(), "draki-tui-bdd");
const TUI_BDD_PRIMITIVES_DIR = join(tmpdir(), "draki-tui-bdd-primitives");
let sharedCargoTargetDir: string | undefined;

after(() => {
  if (sharedCargoTargetDir) {
    rmSync(sharedCargoTargetDir, { recursive: true, force: true });
    sharedCargoTargetDir = undefined;
  }
});

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error) {
    assert.fail(`rustfmt failed to execute: ${res.error.message}`);
  }
  assert.equal(res.status, 0, `Generated Rust failed rustfmt syntax check:\n${res.stderr}`);
}

function runIsolatedCargoProbe(opts: {
  probeName: string;
  generatedRs: string;
  testBodyRs: string;
}): void {
  const tuiCratePath = join(REPO_ROOT, "plugins/draki-tui-core");
  const opsCratePath = join(REPO_ROOT, "crates/draki-ops");
  const lockfile = join(REPO_ROOT, "Cargo.lock");

  if (!sharedCargoTargetDir) {
    sharedCargoTargetDir = mkdtempSync(join(tmpdir(), "draki-tui-bdd-target-"));
  }

  const scratch = mkdtempSync(join(tmpdir(), `draki-tui-bdd-${opts.probeName}-`));
  try {
    mkdirSync(join(scratch, "src/generated"), { recursive: true });
    if (existsSync(lockfile)) {
      copyFileSync(lockfile, join(scratch, "Cargo.lock"));
    }
    writeFileSync(
      join(scratch, "Cargo.toml"),
      [
        "[package]",
        `name = ${JSON.stringify(`draki-tui-bdd-${opts.probeName}`)}`,
        'version = "0.1.0"',
        'edition = "2024"',
        "",
        "[dependencies]",
        `draki-tui-core = { path = ${JSON.stringify(tuiCratePath)} }`,
        `draki-ops = { path = ${JSON.stringify(opsCratePath)} }`,
        "",
      ].join("\n"),
    );
    writeFileSync(join(scratch, "src/generated/mod.rs"), opts.generatedRs);
    writeFileSync(
      join(scratch, "src/lib.rs"),
      `#![deny(warnings)]\npub mod generated;\n\n${opts.testBodyRs}\n`,
    );

    const cargoArgs = existsSync(lockfile)
      ? ["test", "--offline", "--quiet"]
      : ["test", "--quiet"];
    const res = spawnSync("cargo", cargoArgs, {
      cwd: scratch,
      env: {
        ...process.env,
        CARGO_TARGET_DIR: sharedCargoTargetDir,
      },
      encoding: "utf8",
    });
    if (res.error) {
      assert.fail(`Failed to spawn cargo: ${res.error.message}`);
    }
    assert.equal(
      res.status,
      0,
      `TUI Rust probe (${opts.probeName}) failed:\nSTDOUT:\n${res.stdout}\nSTDERR:\n${res.stderr}`,
    );
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

interface TuiBddWorld {
  appTree?: AppIrTree;
  generatedRs?: string;
  primitivesTree?: AppIrTree;
  primitivesRs?: string;
}

function executeStep(world: TuiBddWorld, step: BddStep): void {
  switch (step.text) {
    case "a Draki TSX App Router tree using core primitives, useUiState, batch, draki_ops, and TUI primitives": {
      const homeDoc = runWithEvalContext({}, (ctx) => {
        const [count, setCount] = useUiState(0, "count");
        const [query, setQuery] = useUiState("api", "query");
        const [services, setServices] = useUiState(["api", "worker", "cron"], "services");
        const [selected, setSelected] = useUiState("api", "selected");
        const filtered = services.filter((s) => s.containsCi(query));

        const root = validateAndLowerNode(
          <Container>
            <Column>
              <Row>
                <Text>
                  Count={count} Matches={filtered.len()}
                </Text>
                <Button onClick={batch(setCount.inc(1), setServices.push("scheduler"), setQuery.clear)}>
                  Add Service
                </Button>
              </Row>
              <TuiBox title="Telemetry" borderType="rounded">
                <TuiGauge value={75} min={0} max={100} label="CPU 75%" />
                <TuiSparkline title="Load" values="2,5,8,4,9" max={10} />
                <TuiList
                  title="Services"
                  options={["api", "worker", "cron"]}
                  selected={selected}
                  highlightSymbol="> "
                  onSelect={setSelected}
                />
              </TuiBox>
              <Show when={filtered.len().gt(0)} fallback={<Text>Empty</Text>}>
                <For each={filtered}>{(item) => <Text>{item}</Text>}</For>
              </Show>
              <TuiStatusBar left="NORMAL" center={selected} right="q: quit" />
            </Column>
          </Container>,
        );

        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/page.tsx",
          local_states: ctx.localStates.decls,
          root,
        };
      });

      world.appTree = {
        appDir: join(TUI_BDD_PROJECT_DIR, "app"),
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: join(TUI_BDD_PROJECT_DIR, "app", "page.tsx"),
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: homeDoc,
          },
        ],
      };
      return;
    }

    case 'I emit Rust code with `tui()` from "@draki/tui-core"': {
      assert.ok(world.appTree, "appTree must be initialized");
      const target = tui({ outDir: "./src/generated", format: true });
      assert.equal(target.name, "tui");
      const emitted = target.emitAppRouter(world.appTree, { projectDir: TUI_BDD_PROJECT_DIR });
      assert.equal(emitted.length, 1);
      world.generatedRs = String(emitted[0]!.content);
      return;
    }

    case "the target produces a formatted Rust module targeting `draki_tui_core`, `draki_runtime`, and `draki_ops`": {
      const code = world.generatedRs!;
      assertValidRustSyntax(code);
      assert.ok(code.includes("draki_tui_core::"), "expected draki_tui_core references");
      assert.ok(
        code.includes("DrakiPlugin") &&
          code.includes("BootContext") &&
          code.includes("SystemEvent") &&
          code.includes("AppHandle"),
        "expected draki_runtime lifecycle types imported via draki_tui_core",
      );
      assert.ok(code.includes("draki_ops::"), "expected draki_ops calls");
      return;
    }

    case "the generated module exposes `App`, `AppBuilder`, `AppMessage`, `Route`, `App::builder()`, `App::run()`, and `App::test_driver()`": {
      const code = world.generatedRs!;
      for (const symbol of [
        "pub struct App",
        "pub struct AppBuilder",
        "pub enum AppMessage",
        "pub enum Route",
        "pub fn builder()",
        "pub fn run(",
        "pub fn test_driver(",
      ]) {
        assert.ok(code.includes(symbol), `missing expected generated symbol "${symbol}"`);
      }
      return;
    }

    case "the generated Rust code compiles cleanly without warnings": {
      runIsolatedCargoProbe({
        probeName: "compile-clean",
        generatedRs: world.generatedRs!,
        testBodyRs: `
#[cfg(test)]
mod tests {
    use crate::generated::App;

    #[test]
    fn generated_app_compiles_and_renders_headlessly() {
        let mut driver = App::test_driver();
        driver.render(80, 24).unwrap();
        let buf = driver.buffer_text();
        assert!(buf.contains("Telemetry"), "buf:\\n{buf}");
        assert!(buf.contains("CPU 75%"), "buf:\\n{buf}");
    }
}
`,
      });
      return;
    }

    case "a screen composed of `<TuiBox>`, `<TuiList>`, `<TuiGauge>`, `<TuiSparkline>`, and `<TuiStatusBar>`": {
      const doc = runWithEvalContext({}, (ctx) => {
        const [selected, setSelected] = useUiState("api", "selected");
        const root = validateAndLowerNode(
          <Column>
            <TuiBox title="Cluster Panel" borderType="rounded">
              <TuiGauge value={75} min={0} max={100} label="CPU 75%" />
              <TuiSparkline title="Traffic" values="1,3,7,5,9,4" max={10} />
              <TuiList
                title="Services"
                options={["api", "worker", "cron"]}
                selected={selected}
                highlightSymbol="> "
                onSelect={setSelected}
              />
            </TuiBox>
            <TuiStatusBar left="NORMAL" center={selected} right="q: quit" />
          </Column>,
        );
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/page.tsx",
          local_states: ctx.localStates.decls,
          root,
        };
      });

      world.primitivesTree = {
        appDir: join(TUI_BDD_PRIMITIVES_DIR, "app"),
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: join(TUI_BDD_PRIMITIVES_DIR, "app", "page.tsx"),
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: doc,
          },
        ],
      };
      return;
    }

    case "rendered in `TuiTestDriver`": {
      const code = generateTuiAppRs(
        world.primitivesTree!,
        join(TUI_BDD_PRIMITIVES_DIR, "src", "generated"),
      );
      assertValidRustSyntax(code);
      world.primitivesRs = code;
      return;
    }

    case "the buffer displays the titled border box, selectable list items with highlight symbol, labeled gauge ratio, sparkline blocks, and three-column status bar": {
      const code = world.primitivesRs!;
      assert.ok(code.includes('draki_tui_core::tui_box(Some(("Cluster Panel").to_string())'));
      assert.ok(code.includes("draki_tui_core::tui_gauge("));
      assert.ok(code.includes("draki_tui_core::tui_sparkline("));
      assert.ok(code.includes("draki_tui_core::tui_list("));
      assert.ok(code.includes('.highlight_symbol("> ")'));
      assert.ok(code.includes("draki_tui_core::tui_status_bar("));
      return;
    }

    case "pressing `Down` on the focused `TuiList` advances the selection": {
      runIsolatedCargoProbe({
        probeName: "primitives-down",
        generatedRs: world.primitivesRs!,
        testBodyRs: `
#[cfg(test)]
mod tests {
    use draki_tui_core::crossterm::event::{KeyCode, KeyModifiers};
    use crate::generated::App;

    #[test]
    fn tui_primitives_render_and_down_advances_list_selection() {
        let mut driver = App::test_driver();
        driver.render(80, 24).unwrap();
        let buf = driver.buffer_text();
        assert!(buf.contains("Cluster Panel"), "missing TuiBox title:\\n{buf}");
        assert!(buf.contains('╭') || buf.contains('┌'), "missing box border:\\n{buf}");
        assert!(buf.contains("> api") && buf.contains("worker") && buf.contains("cron"), "missing list:\\n{buf}");
        assert!(buf.contains("CPU 75%"), "missing gauge:\\n{buf}");
        assert!(buf.contains("Traffic") && buf.chars().any(|c| ('▁'..='█').contains(&c)), "missing sparkline:\\n{buf}");
        assert!(buf.contains("NORMAL") && buf.contains("api") && buf.contains("q: quit"), "missing status bar:\\n{buf}");

        driver.send_key(KeyCode::Tab, KeyModifiers::NONE).unwrap();
        driver.send_key(KeyCode::Down, KeyModifiers::NONE).unwrap();
        let after = driver.buffer_text();
        assert!(after.contains("> worker"), "Down must advance TuiList selection:\\n{after}");
    }
}
`,
      });
      return;
    }

    default:
      throw new Error(`Unmatched TypeScript BDD step on line ${step.line}: ${step.text}`);
  }
}

defineFeatureSuite<TuiBddWorld>(FEATURE_PATH, () => ({}), executeStep, undefined, { tag: "ts" });
