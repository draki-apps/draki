import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";

export type StepKeyword = "Given" | "When" | "Then" | "And" | "But";

export interface BddStep {
  keyword: StepKeyword;
  text: string;
  table: string[][];
  line: number;
}

export interface BddScenario {
  name: string;
  steps: BddStep[];
  line: number;
}

export interface BddFeature {
  name: string;
  background: BddStep[];
  scenarios: BddScenario[];
}

const STEP_PREFIXES: readonly StepKeyword[] = ["Given", "When", "Then", "And", "But"];

function parseStepLine(trimmed: string, line: number): BddStep | undefined {
  for (const kw of STEP_PREFIXES) {
    if (trimmed.startsWith(`${kw} `)) {
      return {
        keyword: kw,
        text: trimmed.slice(kw.length + 1).trim(),
        table: [],
        line,
      };
    }
  }
  return undefined;
}

function parseTableRow(trimmed: string, line: number): string[] {
  assert.ok(
    trimmed.startsWith("|") && trimmed.endsWith("|") && trimmed.length >= 2,
    `Malformed Gherkin table row on line ${line}: ${trimmed}`,
  );
  return trimmed
    .slice(1, -1)
    .split("|")
    .map((c) => c.trim());
}

export function parseGherkinFeature(source: string): BddFeature {
  let featureName = "";
  const background: BddStep[] = [];
  const scenarios: BddScenario[] = [];

  let mode: "none" | "background" | "scenario" | "outline" = "none";
  let currentScenario: BddScenario | null = null;
  let inExamples = false;
  let exampleHeaders: string[] = [];
  let exampleRows: string[][] = [];

  const flush = () => {
    if (mode === "scenario" && currentScenario) {
      assert.ok(
        currentScenario.steps.length > 0,
        `Scenario "${currentScenario.name}" on line ${currentScenario.line} has zero steps.`,
      );
      scenarios.push(currentScenario);
    } else if (mode === "outline" && currentScenario) {
      assert.ok(
        currentScenario.steps.length > 0,
        `Scenario Outline "${currentScenario.name}" on line ${currentScenario.line} has zero steps.`,
      );
      assert.ok(
        exampleRows.length > 0,
        `Scenario Outline "${currentScenario.name}" has no Examples rows.`,
      );
      exampleRows.forEach((row, idx) => {
        assert.equal(
          row.length,
          exampleHeaders.length,
          `Scenario Outline "${currentScenario!.name}" example ${idx + 1} has ${row.length} columns, expected ${exampleHeaders.length}.`,
        );
        let name = `${currentScenario!.name} [example ${idx + 1}]`;
        const steps = currentScenario!.steps.map((s) => ({
          ...s,
          table: s.table.map((r) => [...r]),
        }));
        exampleHeaders.forEach((header, colIdx) => {
          const val = row[colIdx]!;
          const token = `<${header}>`;
          name = name.replaceAll(token, val);
          for (const st of steps) {
            st.text = st.text.replaceAll(token, val);
            st.table = st.table.map((r) => r.map((cell) => cell.replaceAll(token, val)));
          }
        });
        for (const st of steps) {
          assert.doesNotMatch(
            st.text,
            /<[a-z][a-z0-9_]*>/,
            `Unexpanded placeholder in Scenario Outline "${currentScenario!.name}" line ${st.line}: ${st.text}`,
          );
        }
        scenarios.push({ name, steps, line: currentScenario!.line });
      });
    }
    mode = "none";
    currentScenario = null;
    inExamples = false;
    exampleHeaders = [];
    exampleRows = [];
  };

  const lines = source.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const lineNo = i + 1;
    const trimmed = lines[i]!.trim();
    if (!trimmed || trimmed.startsWith("#") || trimmed.startsWith("@")) continue;

    if (trimmed.startsWith("Feature:")) {
      featureName = trimmed.slice("Feature:".length).trim();
      continue;
    }
    if (trimmed.startsWith("Background:")) {
      flush();
      mode = "background";
      continue;
    }
    if (trimmed.startsWith("Scenario Outline:")) {
      flush();
      mode = "outline";
      currentScenario = {
        name: trimmed.slice("Scenario Outline:".length).trim(),
        steps: [],
        line: lineNo,
      };
      continue;
    }
    if (trimmed.startsWith("Scenario:")) {
      flush();
      mode = "scenario";
      currentScenario = {
        name: trimmed.slice("Scenario:".length).trim(),
        steps: [],
        line: lineNo,
      };
      continue;
    }
    if (trimmed.startsWith("Examples:")) {
      assert.equal(mode, "outline", `Examples: outside Scenario Outline on line ${lineNo}`);
      inExamples = true;
      continue;
    }
    if (trimmed.startsWith("|")) {
      const row = parseTableRow(trimmed, lineNo);
      if (mode === "outline" && inExamples) {
        if (exampleHeaders.length === 0) exampleHeaders = row;
        else exampleRows.push(row);
      } else if (mode === "background") {
        assert.ok(background.length > 0, `Table row without preceding Background step on line ${lineNo}`);
        background[background.length - 1]!.table.push(row);
      } else if (currentScenario) {
        assert.ok(currentScenario.steps.length > 0, `Table row without preceding step on line ${lineNo}`);
        currentScenario.steps[currentScenario.steps.length - 1]!.table.push(row);
      } else {
        throw new Error(`Table row outside scenario at line ${lineNo}: ${trimmed}`);
      }
      continue;
    }

    const step = parseStepLine(trimmed, lineNo);
    if (step) {
      if (mode === "background") background.push(step);
      else if (currentScenario) currentScenario.steps.push(step);
      else throw new Error(`Gherkin step outside scenario at line ${lineNo}: ${trimmed}`);
    } else {
      throw new Error(`Unrecognized Gherkin line ${lineNo} inside ${mode}: ${trimmed}`);
    }
  }

  flush();
  assert.ok(featureName.length > 0, "Gherkin feature file missing Feature: header.");
  assert.ok(scenarios.length > 0, `Feature "${featureName}" has zero scenarios.`);
  return { name: featureName, background, scenarios };
}

export function defineFeatureSuite<TWorld>(
  featureFilePath: string,
  createWorld: () => TWorld,
  executeStep: (world: TWorld, step: BddStep) => Promise<void> | void,
  cleanupWorld?: (world: TWorld) => Promise<void> | void,
): void {
  const source = readFileSync(featureFilePath, "utf8");
  const feature = parseGherkinFeature(source);

  describe(`Feature: ${feature.name}`, () => {
    for (const scenario of feature.scenarios) {
      test(`Scenario: ${scenario.name}`, async () => {
        const world = createWorld();
        try {
          for (const step of [...feature.background, ...scenario.steps]) {
            await executeStep(world, step);
          }
        } finally {
          if (cleanupWorld) {
            await cleanupWorld(world);
          }
        }
      });
    }
  });
}
