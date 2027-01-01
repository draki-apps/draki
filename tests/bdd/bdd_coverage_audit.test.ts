import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import { parseGherkinFeature } from "./ts-harness.ts";

const THIS_DIR = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(THIS_DIR, "../..");

function listSubdirs(relDir: string): string[] {
  const abs = join(REPO_ROOT, relDir);
  return readdirSync(abs)
    .filter((entry) => {
      const full = join(abs, entry);
      return !entry.startsWith(".") && statSync(full).isDirectory();
    })
    .sort();
}

function collectFeatureFiles(relDir: string): string[] {
  const results: string[] = [];
  const walk = (absDir: string) => {
    for (const entry of readdirSync(absDir)) {
      if (entry === "node_modules" || entry === "target" || entry.startsWith(".")) continue;
      const full = join(absDir, entry);
      const st = statSync(full);
      if (st.isDirectory()) {
        walk(full);
      } else if (entry.endsWith(".feature")) {
        results.push(relative(REPO_ROOT, full).replaceAll("\\", "/"));
      }
    }
  };
  const root = join(REPO_ROOT, relDir);
  if (existsSync(root)) walk(root);
  return results.sort();
}

function listRustBddFiles(crateRelPath: string): string[] {
  const testsDir = join(REPO_ROOT, crateRelPath, "tests");
  if (!existsSync(testsDir)) return [];
  return readdirSync(testsDir)
    .filter((f) => f.startsWith("bdd") && f.endsWith(".rs"))
    .map((f) => `${crateRelPath}/tests/${f}`)
    .sort();
}

function listTsBddFiles(pkgRelPath: string): string[] {
  const testDir = join(REPO_ROOT, pkgRelPath, "test");
  if (!existsSync(testDir)) return [];
  return readdirSync(testDir)
    .filter((f) => f.endsWith(".bdd.test.tsx") || f.endsWith(".bdd.test.ts"))
    .map((f) => `${pkgRelPath}/test/${f}`)
    .sort();
}

function stripCodeComments(source: string): string {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:])\/\/.*$/gm, "$1");
}

const PLACEHOLDER_ASSERT_RES: readonly RegExp[] = [
  /assert!\(\s*true\s*\)/,
  /assert\.ok\(\s*true\s*\)/,
  /(^|[^\w.])assert\(\s*true\s*\)/,
];

const REAL_ASSERT_RE =
  /assert(?:!|_eq!|_ne!|\.(?:equal|deepEqual|deepStrictEqual|strictEqual|notEqual|notStrictEqual|ok|match|doesNotMatch|throws|doesNotThrow|fail|rejects))\b/;

function withoutPlaceholderAsserts(code: string): string {
  return code
    .replace(/assert!\(\s*true\s*\)/g, "")
    .replace(/assert\.ok\(\s*true\s*\)/g, "")
    .replace(/(^|[^\w.])assert\(\s*true\s*\)/g, "$1");
}

function findPlaceholderSteps(rel: string, code: string): string[] {
  const problems: string[] = [];
  for (const pattern of PLACEHOLDER_ASSERT_RES) {
    if (pattern.test(code)) problems.push(`${rel}: placeholder assertion ${pattern}`);
  }

  for (const match of code.matchAll(
    /#\[test\][\s\S]{0,240}?fn\s+([A-Za-z0-9_]+)\s*(?:<[^>{]*>)?\s*\([^)]*\)\s*(?:->\s*[^{]+)?\{\s*\}/g,
  )) {
    problems.push(`${rel}: empty/comment-only Rust test fn ${match[1]}`);
  }

  for (const match of code.matchAll(
    /\b(?:test|it)\(\s*(["'\`])((?:\\.|(?!\1).)*?)\1\s*,\s*(?:async\s*)?(?:\([^)]*\)|[A-Za-z_][\w]*)\s*=>\s*\{\s*\}/g,
  )) {
    problems.push(`${rel}: empty/comment-only test callback "${match[2]}"`);
  }

  const emptyArms = [
    ...code.matchAll(/"([^"\n]+)"\s*=>\s*\{\s*\}/g),
    ...code.matchAll(/case\s+(["'\`])([^"'\`\n]+)\1\s*:\s*(?:\{\s*(?:break\s*;)?\s*\}|break\s*;)/g),
  ].map((match) => match[2] ?? match[1]!);
  const hasNonEmptyArm =
    /"[^"\n]+"\s*=>\s*\{(?!\s*\})/.test(code) ||
    /case\s+["'\`][^"'\`\n]+["'\`]\s*:\s*\{(?!\s*(?:break\s*;)?\s*\})/.test(code);
  if (emptyArms.length > 0 && !hasNonEmptyArm && !REAL_ASSERT_RE.test(withoutPlaceholderAsserts(code))) {
    for (const arm of emptyArms) {
      problems.push(`${rel}: empty/comment-only scenario step "${arm}"`);
    }
  }

  for (const match of code.matchAll(/"([^"\n]+)"\s*=>\s*\{\s*assert!\(\s*true\s*\)\s*;?\s*\}/g)) {
    problems.push(`${rel}: placeholder step "${match[1]}"`);
  }
  return problems;
}

function assertRunnersHaveNoPlaceholderSteps(runners: string[]): void {
  for (const rel of runners) {
    const code = stripCodeComments(readFileSync(join(REPO_ROOT, rel), "utf8"));
    const problems = findPlaceholderSteps(rel, code);
    assert.deepEqual(
      problems,
      [],
      `${rel} contains empty or placeholder BDD steps:\n${problems.join("\n")}`,
    );
  }
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function featureIsExecuted(code: string, basename: string): boolean {
  if (!code.includes(basename)) return false;
  const executes =
    /(?:defineFeatureSuite|run_feature_with_tag|run_feature|executeStep|execute_step|\.steps\b|for\s+(?:const\s+)?step\b)/.test(
      code,
    );
  if (!executes) return false;

  const escaped = escapeRegExp(basename);
  const direct = new RegExp(
    `(?:defineFeatureSuite|parse_feature_scenarios|parseFeatureScenarios|parse_feature_file|parse_feature|include_str!|read_to_string|readFileSync|resolve_workspace_file|resolve|join)\\s*(?:<[^>\\n]*>)?\\s*\\([\\s\\S]{0,800}${escaped}`,
  );
  if (direct.test(code)) return true;

  const ids = new Set<string>();
  let from = 0;
  while (from < code.length) {
    const idx = code.indexOf(basename, from);
    if (idx === -1) break;
    const before = code.slice(Math.max(0, idx - 500), idx);
    const bindings = [
      ...before.matchAll(/(?:const|let|var)\s+([A-Za-z_][A-Za-z0-9_]*)\s*=/g),
      ...before.matchAll(/\blet\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=/g),
    ];
    const id = bindings.at(-1)?.[1];
    if (id) ids.add(id);
    from = idx + basename.length;
  }

  for (const id of ids) {
    const used = new RegExp(
      `(?:defineFeatureSuite|parse_feature_scenarios|parseFeatureScenarios|parse_feature_file|parse_feature|readFileSync|read_to_string|include_str!)\\s*(?:<[^>\\n]*>)?\\s*\\(\\s*&?\\s*${id}\\b`,
    );
    if (used.test(code)) return true;
  }
  return false;
}

function assertEverySpecLoadedByRunners(
  unitLabel: string,
  specs: string[],
  runners: string[],
  loaderPattern: RegExp,
): void {
  assertRunnersHaveNoPlaceholderSteps(runners);
  const runnerSources = runners.map((rel) => ({
    rel,
    code: stripCodeComments(readFileSync(join(REPO_ROOT, rel), "utf8")),
  }));

  for (const spec of specs) {
    const specPath = join(REPO_ROOT, spec);
    assert.ok(existsSync(specPath), `Missing Gherkin spec for ${unitLabel}: ${spec}`);
    const parsed = parseGherkinFeature(readFileSync(specPath, "utf8"));
    assert.ok(parsed.scenarios.length > 0, `Feature ${spec} has zero scenarios`);
    const basename = spec.split("/").pop()!;
    const loaded = runnerSources.some(
      ({ code }) =>
        code.includes(basename) && loaderPattern.test(code) && featureIsExecuted(code, basename),
    );
    assert.ok(
      loaded,
      `${unitLabel}: registered spec "${spec}" is not executed by a step runner in [${runners.join(", ")}] (a comment mention is not enough)`,
    );
  }
}

const RUST_LOADER_RE = /(?:parse_feature_file|parse_feature|include_str!|read_to_string)/;
const TS_LOADER_RE = /(?:defineFeatureSuite|parseGherkinFeature|readFileSync)/;

/**
 * Authoritative mapping from every workspace crate/plugin/package to its Gherkin spec(s).
 * If a new plugin, crate, or package is added to the repository, this audit fails until
 * executable BDD specs and runners are registered for it.
 */
const PLUGIN_SPECS: Record<string, string[]> = {
  "draki-plugin-a11y": ["tests/bdd/features/12_a11y_plugin.feature"],
  "draki-plugin-autostart": ["tests/bdd/specs/plugin_autostart.feature"],
  "draki-plugin-clipboard": ["tests/bdd/specs/plugin_clipboard.feature"],
  "draki-plugin-deep-link": ["tests/bdd/specs/plugin_deep_link.feature"],
  "draki-plugin-dialog": ["tests/bdd/specs/plugin_dialog.feature"],
  "draki-plugin-dnd": [
    "plugins/draki-plugin-dnd/tests/features/drag_lifecycle_and_sensors.feature",
    "plugins/draki-plugin-dnd/tests/features/collision_and_modifiers.feature",
    "plugins/draki-plugin-dnd/tests/features/sortable_and_plugin_integration.feature",
    "packages/dnd/test/features/web_engine_codegen.feature",
  ],
  "draki-plugin-global-hotkey": ["tests/bdd/specs/plugin_global_hotkey.feature"],
  "draki-plugin-i18n": ["tests/bdd/features/11_i18n_dynamic.feature"],
  "draki-plugin-menu": ["tests/bdd/features/09_menu_plugin.feature"],
  "draki-plugin-multi-window": ["tests/bdd/specs/plugin_multi_window.feature"],
  "draki-plugin-notification": ["tests/bdd/specs/plugin_notification.feature"],
  "draki-plugin-opener": ["tests/bdd/specs/plugin_opener.feature"],
  "draki-plugin-screenshot": ["tests/bdd/specs/plugin_screenshot.feature"],
  "draki-plugin-secret-store": ["tests/bdd/specs/plugin_secret_store.feature"],
  "draki-plugin-single-instance": ["tests/bdd/specs/plugin_single_instance.feature"],
  "draki-plugin-tray": ["tests/bdd/specs/plugin_tray.feature"],
  "draki-plugin-updater": ["tests/bdd/specs/plugin_updater.feature"],
  "draki-plugin-virtual": ["tests/bdd/features/10_virtual_list.feature"],
  "draki-plugin-window": ["tests/bdd/specs/plugin_window.feature"],
};

const CORE_CRATE_SPECS: Record<string, string[]> = {
  draki: ["tests/bdd/specs/core_facade.feature"],
  "draki-bundler": ["tests/bdd/specs/core_cli_and_bundler.feature"],
  "draki-chart": ["tests/bdd/specs/core_motion_and_chart.feature"],
  "draki-cli": ["tests/bdd/specs/core_cli_and_bundler.feature"],
  "draki-contract": ["tests/bdd/specs/core_contract_and_ops.feature"],
  "draki-devtools": ["tests/bdd/specs/core_devtools.feature"],
  "draki-gpui-core": [
    "tests/bdd/specs/core_engines_iced_gpui_web.feature",
    "tests/bdd/features/15_in_app_shortcuts.feature",
  ],
  "draki-iced-core": ["tests/bdd/specs/core_engines_iced_gpui_web.feature"],
  "draki-motion": ["tests/bdd/specs/core_motion_and_chart.feature"],
  "draki-ops": ["tests/bdd/specs/core_contract_and_ops.feature"],
  "draki-runtime": [
    "tests/bdd/specs/core_runtime.feature",
    "tests/bdd/features/13_app_router_advanced.feature",
    "tests/bdd/features/15_in_app_shortcuts.feature",
  ],
  "draki-web-core": ["tests/bdd/specs/core_engines_iced_gpui_web.feature"],
};

const TS_PACKAGE_SPECS: Record<string, string[]> = {
  a11y: ["tests/bdd/features/12_a11y_plugin.feature"],
  chart: ["tests/bdd/specs/core_motion_and_chart.feature"],
  core: [
    "tests/bdd/specs/core_contract_and_ops.feature",
    "tests/bdd/specs/core_devtools.feature",
    "tests/bdd/features/13_app_router_advanced.feature",
    "tests/bdd/features/15_in_app_shortcuts.feature",
  ],
  dnd: [
    "packages/dnd/test/features/compiler_extension_and_primitives.feature",
    "packages/dnd/test/features/dual_engine_codegen.feature",
    "packages/dnd/test/features/web_engine_codegen.feature",
  ],
  draki: ["tests/bdd/specs/core_facade.feature"],
  "gpui-core": ["tests/bdd/specs/core_engines_iced_gpui_web.feature"],
  "gpui-kit": ["tests/bdd/specs/core_tailwind_mdx_and_kits.feature"],
  i18n: ["tests/bdd/features/11_i18n_dynamic.feature"],
  "iced-core": ["tests/bdd/specs/core_engines_iced_gpui_web.feature"],
  mdx: ["tests/bdd/specs/core_tailwind_mdx_and_kits.feature"],
  menu: ["tests/bdd/features/09_menu_plugin.feature"],
  motion: ["tests/bdd/specs/core_motion_and_chart.feature"],
  tailwind: ["tests/bdd/specs/core_tailwind_mdx_and_kits.feature"],
  ui: ["tests/bdd/specs/core_tailwind_mdx_and_kits.feature"],
  virtual: ["tests/bdd/features/10_virtual_list.feature"],
  "web-core": ["tests/bdd/specs/core_engines_iced_gpui_web.feature"],
};

function featureTags(rel: string): string[] {
  return parseGherkinFeature(readFileSync(join(REPO_ROOT, rel), "utf8")).tags;
}

function isLiveE2eFeature(rel: string): boolean {
  const tags = featureTags(rel);
  return tags.includes("@showcase") || tags.includes("@multi-window");
}

describe("Draki workspace-wide BDD coverage completeness audit", () => {
  test("every .feature file in the repository parses strictly cleanly and no headless spec is orphaned", () => {
    const bddFeatures = collectFeatureFiles("tests/bdd/features");
    const showcaseFeatures = bddFeatures.filter(isLiveE2eFeature);
    const headlessFeatures = [
      ...bddFeatures.filter((rel) => !isLiveE2eFeature(rel)),
      ...collectFeatureFiles("tests/bdd/specs"),
      ...collectFeatureFiles("plugins"),
      ...collectFeatureFiles("packages"),
    ];
    assert.ok(
      featureTags("tests/bdd/features/16_web_showcase_e2e.feature").includes("@showcase"),
      "Expected tests/bdd/features/16_web_showcase_e2e.feature to carry @showcase tag",
    );
    assert.ok(
      featureTags("tests/bdd/features/17_devtools_cross_backend.feature").includes("@showcase"),
      "Expected tests/bdd/features/17_devtools_cross_backend.feature to carry @showcase tag",
    );
    assert.ok(
      featureTags("tests/bdd/features/18_multi_window_devtools.feature").includes("@multi-window"),
      "Expected tests/bdd/features/18_multi_window_devtools.feature to carry @multi-window tag",
    );
    const allFeatureFiles = [
      ...showcaseFeatures,
      ...headlessFeatures,
      ...collectFeatureFiles("tests/bdd/multi-window/features"),
    ];
    assert.ok(allFeatureFiles.length >= 40, `Expected >= 40 feature files, found ${allFeatureFiles.length}`);

    let totalScenarios = 0;
    for (const rel of allFeatureFiles) {
      const source = readFileSync(join(REPO_ROOT, rel), "utf8");
      const parsed = parseGherkinFeature(source);
      assert.ok(parsed.scenarios.length > 0, `Feature ${rel} has zero scenarios`);
      totalScenarios += parsed.scenarios.length;
    }
    assert.ok(totalScenarios >= 250, `Expected >= 250 total BDD scenarios, found ${totalScenarios}`);

    const registeredSpecs = new Set([
      ...Object.values(PLUGIN_SPECS).flat(),
      ...Object.values(CORE_CRATE_SPECS).flat(),
      ...Object.values(TS_PACKAGE_SPECS).flat(),
    ]);
    for (const rel of headlessFeatures) {
      assert.ok(
        registeredSpecs.has(rel),
        `Orphaned headless Gherkin spec "${rel}" is not registered in PLUGIN_SPECS / CORE_CRATE_SPECS / TS_PACKAGE_SPECS`,
      );
    }
  });

  test("all 19 plugins in plugins/ load every registered Gherkin spec via executable Rust BDD runners", () => {
    const actualPlugins = listSubdirs("plugins");
    assert.deepEqual(actualPlugins, Object.keys(PLUGIN_SPECS).sort());

    for (const plugin of actualPlugins) {
      const specs = PLUGIN_SPECS[plugin]!;
      assert.ok(specs.length > 0, `Plugin ${plugin} has no Gherkin specs registered`);
      const runners = listRustBddFiles(`plugins/${plugin}`);
      assert.ok(
        runners.length > 0,
        `Plugin ${plugin} has no executable Rust BDD test file (tests/bdd*.rs)`,
      );
      assertEverySpecLoadedByRunners(`plugin ${plugin}`, specs, runners, RUST_LOADER_RE);
    }
  });

  test("all 12 core crates in crates/ load every registered Gherkin spec via executable Rust BDD runners", () => {
    const actualCrates = listSubdirs("crates");
    assert.deepEqual(actualCrates, Object.keys(CORE_CRATE_SPECS).sort());

    for (const crate of actualCrates) {
      const specs = CORE_CRATE_SPECS[crate]!;
      assert.ok(specs.length > 0, `Core crate ${crate} has no Gherkin specs registered`);
      const runners = listRustBddFiles(`crates/${crate}`);
      assert.ok(
        runners.length > 0,
        `Core crate ${crate} has no executable Rust BDD test file (tests/bdd*.rs)`,
      );
      assertEverySpecLoadedByRunners(`crate ${crate}`, specs, runners, RUST_LOADER_RE);
    }
  });

  test("all 16 TS packages in packages/ load every registered Gherkin spec and are wired into package.json", () => {
    const actualPackages = listSubdirs("packages");
    assert.deepEqual(actualPackages, Object.keys(TS_PACKAGE_SPECS).sort());

    const rootPkg = JSON.parse(readFileSync(join(REPO_ROOT, "package.json"), "utf8")) as {
      scripts: Record<string, string>;
    };
    const testTsCmd = rootPkg.scripts["test:ts"] ?? "";
    assert.match(
      testTsCmd,
      /scripts\/run-ts-tests\.mjs/,
      "Root package.json scripts['test:ts'] must run scripts/run-ts-tests.mjs",
    );
    const listed = spawnSync(process.execPath, ["scripts/run-ts-tests.mjs", "--list"], {
      cwd: REPO_ROOT,
      encoding: "utf8",
    });
    assert.equal(listed.status, 0, listed.stderr || listed.stdout);
    const discovered = new Set(
      (listed.stdout ?? "")
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter((line) => line.length > 0),
    );
    assert.ok(
      discovered.size >= 44,
      `scripts/run-ts-tests.mjs must discover at least 44 test files, found ${discovered.size}`,
    );
    assert.ok(
      discovered.has("tests/bdd/bdd_coverage_audit.test.ts"),
      "scripts/run-ts-tests.mjs must discover tests/bdd/bdd_coverage_audit.test.ts",
    );

    for (const pkg of actualPackages) {
      const specs = TS_PACKAGE_SPECS[pkg]!;
      const runners = listTsBddFiles(`packages/${pkg}`);
      assert.ok(
        runners.length > 0,
        `Package @draki/${pkg} has no executable TS BDD test file (test/*.bdd.test.tsx)`,
      );
      for (const runner of runners) {
        assert.ok(
          discovered.has(runner),
          `TS BDD runner ${runner} is NOT discovered by scripts/run-ts-tests.mjs`,
        );
      }
      assertEverySpecLoadedByRunners(`package @draki/${pkg}`, specs, runners, TS_LOADER_RE);
    }
  });

  test("headless specs in tests/bdd/features/ carry @headless and CI runs feature-gated Rust BDD suites", () => {
    const headlessFeatureFiles = collectFeatureFiles("tests/bdd/features").filter(
      (rel) => !isLiveE2eFeature(rel),
    );
    assert.ok(
      headlessFeatureFiles.length >= 6,
      `Expected >= 6 headless feature files in tests/bdd/features/, found ${headlessFeatureFiles.length}`,
    );
    for (const rel of headlessFeatureFiles) {
      const parsed = parseGherkinFeature(readFileSync(join(REPO_ROOT, rel), "utf8"));
      assert.ok(
        parsed.tags.includes("@headless"),
        `${rel} must include @headless at Feature level so GUI showcase behave skips it`,
      );
    }

    const ciYml = readFileSync(join(REPO_ROOT, ".github/workflows/ci.yml"), "utf8");
    assert.ok(ciYml.includes("pnpm typecheck"), "ci.yml must run pnpm typecheck");
    assert.ok(ciYml.includes("pnpm test:ts"), "ci.yml must run pnpm test:ts");
    assert.ok(
      ciYml.includes("cargo test --workspace"),
      "ci.yml must run cargo test --workspace",
    );
    assert.ok(
      ciYml.includes("cargo clippy --workspace --all-targets -- -D warnings"),
      "ci.yml must run workspace clippy across all targets",
    );
    assert.ok(
      ciYml.includes("cargo clippy --target wasm32-unknown-unknown -p draki-web-core"),
      "ci.yml must lint draki-web-core on wasm32-unknown-unknown",
    );

    const bddYml = readFileSync(join(REPO_ROOT, ".github/workflows/bdd.yml"), "utf8");
    assert.ok(bddYml.includes("--engine web"), "bdd.yml must run --engine web");
    assert.ok(bddYml.includes("PYTHONUTF8"), "bdd.yml must set PYTHONUTF8 for Windows UTF-8 safety");

    const dndCargoToml = readFileSync(
      join(REPO_ROOT, "plugins/draki-plugin-dnd/Cargo.toml"),
      "utf8",
    );
    assert.ok(
      dndCargoToml.includes('draki-plugin-dnd = { path = ".", features = ["web"] }'),
      "draki-plugin-dnd dev-dependencies must enable feature `web` so `cargo test --workspace` executes bdd_dnd_web_all_rust_scenarios",
    );
  });

  test("ts-harness rejects misspelled Scenario Outline placeholders and supports multiple Examples blocks", () => {
    const multiExamples = parseGherkinFeature(`
Feature: Multi Examples
  Scenario Outline: Double <val>
    When value is "<val>"
    Then doubled is "<out>"

    Examples: First
      | val | out |
      | 2   | 4   |

    Examples: Second
      | val | out |
      | 3   | 6   |
`);
    assert.equal(multiExamples.scenarios.length, 2);
    assert.equal(multiExamples.scenarios[0]!.steps[0]!.text, 'value is "2"');
    assert.equal(multiExamples.scenarios[1]!.steps[1]!.text, 'doubled is "6"');

    assert.throws(
      () =>
        parseGherkinFeature(`
Feature: Typo Outline
  Scenario Outline: Broken
    When input is "<inpt>"

    Examples:
      | input |
      | 1     |
`),
      /Unknown or unexpanded placeholder <inpt>/,
    );
  });
});
