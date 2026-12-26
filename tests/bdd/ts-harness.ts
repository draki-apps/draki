import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";

export type StepKeyword = "Given" | "When" | "Then" | "And" | "But";

export interface BddStep {
  keyword: StepKeyword;
  text: string;
  table: string[][];
  docstring?: string;
  line: number;
}

export interface BddScenario {
  name: string;
  tags: string[];
  steps: BddStep[];
  line: number;
}

export interface BddFeature {
  name: string;
  tags: string[];
  background: BddStep[];
  scenarios: BddScenario[];
}

interface ExampleBlock {
  headers: string[];
  rows: string[][];
}

const STEP_PREFIXES: readonly StepKeyword[] = ["Given", "When", "Then", "And", "But"];
const OUTLINE_PLACEHOLDER_RE = /<([a-z_][a-z0-9_]*)>/g;

function parseTags(trimmed: string): string[] {
  return trimmed
    .split(/\s+/)
    .filter((tok) => tok.startsWith("@") && tok.length > 1);
}

function normalizeTag(tag: string): string {
  return tag.startsWith("@") ? tag.slice(1) : tag;
}

export function scenarioHasTag(scenario: BddScenario, tag: string): boolean {
  const target = normalizeTag(tag);
  return scenario.tags.some((t) => normalizeTag(t) === target);
}

export function tableMaps(step: BddStep): Record<string, string>[] {
  assert.ok(
    step.table.length >= 2,
    `Step "${step.text}" (line ${step.line}) expected a data table with header and at least one row`,
  );
  const headers = step.table[0]!;
  return step.table.slice(1).map((row, idx) => {
    assert.equal(
      row.length,
      headers.length,
      `Step "${step.text}" (line ${step.line}) table row ${idx + 1} has ${row.length} columns, expected ${headers.length}`,
    );
    const record: Record<string, string> = {};
    headers.forEach((h, i) => {
      record[h] = row[i]!;
    });
    return record;
  });
}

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

function assertAllPlaceholdersKnown(
  scenarioName: string,
  text: string,
  line: number,
  knownHeaders: ReadonlySet<string>,
): void {
  for (const match of text.matchAll(OUTLINE_PLACEHOLDER_RE)) {
    const key = match[1]!;
    assert.ok(
      knownHeaders.has(key),
      `Unknown or unexpanded placeholder <${key}> in Scenario Outline "${scenarioName}" line ${line}: ${text}`,
    );
  }
}

export function parseGherkinFeature(source: string): BddFeature {
  let featureName = "";
  let featureTags: string[] = [];
  let seenFeature = false;
  let pendingTags: string[] = [];
  const background: BddStep[] = [];
  const scenarios: BddScenario[] = [];

  let mode: "none" | "background" | "scenario" | "outline" = "none";
  let currentScenario: BddScenario | null = null;
  let inExamples = false;
  let exampleBlocks: ExampleBlock[] = [];
  let docState: { indent: number; lines: string[] } | null = null;

  const attachDocstring = (doc: string, lineNo: number) => {
    const targetList = mode === "background" ? background : currentScenario?.steps;
    assert.ok(targetList && targetList.length > 0, `DocString without preceding step on line ${lineNo}`);
    const last = targetList[targetList.length - 1]!;
    assert.equal(last.docstring, undefined, `Duplicate DocString on step "${last.text}" line ${lineNo}`);
    last.docstring = doc;
  };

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
      let globalIdx = 0;
      for (const block of exampleBlocks) {
        assert.ok(
          block.headers.length > 0 && block.rows.length > 0,
          `Scenario Outline "${currentScenario.name}" has an Examples block with no rows.`,
        );
        const knownHeaders = new Set(block.headers);
        assertAllPlaceholdersKnown(
          currentScenario.name,
          currentScenario.name,
          currentScenario.line,
          knownHeaders,
        );
        for (const st of currentScenario.steps) {
          assertAllPlaceholdersKnown(currentScenario.name, st.text, st.line, knownHeaders);
          for (const row of st.table) {
            for (const cell of row) {
              assertAllPlaceholdersKnown(currentScenario.name, cell, st.line, knownHeaders);
            }
          }
          if (st.docstring !== undefined) {
            assertAllPlaceholdersKnown(currentScenario.name, st.docstring, st.line, knownHeaders);
          }
        }
        for (const row of block.rows) {
          globalIdx += 1;
          assert.equal(
            row.length,
            block.headers.length,
            `Scenario Outline "${currentScenario.name}" example ${globalIdx} has ${row.length} columns, expected ${block.headers.length}.`,
          );
          let name = `${currentScenario.name} [example ${globalIdx}]`;
          const steps = currentScenario.steps.map((s) => ({
            ...s,
            table: s.table.map((r) => [...r]),
          }));
          block.headers.forEach((header, colIdx) => {
            const val = row[colIdx]!;
            const token = `<${header}>`;
            name = name.replaceAll(token, val);
            for (const st of steps) {
              st.text = st.text.replaceAll(token, val);
              st.table = st.table.map((r) => r.map((cell) => cell.replaceAll(token, val)));
              if (st.docstring !== undefined) {
                st.docstring = st.docstring.replaceAll(token, val);
              }
            }
          });
          scenarios.push({
            name,
            tags: [...currentScenario.tags],
            steps,
            line: currentScenario.line,
          });
        }
      }
      assert.ok(
        globalIdx > 0,
        `Scenario Outline "${currentScenario.name}" has no Examples rows.`,
      );
    }
    mode = "none";
    currentScenario = null;
    inExamples = false;
    exampleBlocks = [];
  };

  const lines = source.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const lineNo = i + 1;
    const raw = lines[i]!;
    const trimmed = raw.trim();

    if (docState !== null) {
      if (trimmed === '"""') {
        attachDocstring(docState.lines.join("\n"), lineNo);
        docState = null;
      } else {
        const prefix = raw.slice(0, docState.indent);
        const stripped = /^\s*$/.test(prefix) ? raw.slice(docState.indent) : raw.trimStart();
        docState.lines.push(stripped);
      }
      continue;
    }

    if (!trimmed || trimmed.startsWith("#")) continue;

    if (trimmed.startsWith('"""')) {
      const indent = raw.length - raw.trimStart().length;
      docState = { indent, lines: [] };
      continue;
    }

    if (trimmed.startsWith("@")) {
      pendingTags.push(...parseTags(trimmed));
      continue;
    }

    if (trimmed.startsWith("Feature:")) {
      assert.ok(!seenFeature, `Duplicate Feature: header on line ${lineNo}`);
      seenFeature = true;
      featureName = trimmed.slice("Feature:".length).trim();
      featureTags = pendingTags;
      pendingTags = [];
      continue;
    }

    if (trimmed.startsWith("Background:")) {
      flush();
      pendingTags = [];
      mode = "background";
      continue;
    }

    if (trimmed.startsWith("Scenario Outline:")) {
      flush();
      mode = "outline";
      currentScenario = {
        name: trimmed.slice("Scenario Outline:".length).trim(),
        tags: [...featureTags, ...pendingTags],
        steps: [],
        line: lineNo,
      };
      pendingTags = [];
      continue;
    }

    if (trimmed.startsWith("Scenario:")) {
      flush();
      mode = "scenario";
      currentScenario = {
        name: trimmed.slice("Scenario:".length).trim(),
        tags: [...featureTags, ...pendingTags],
        steps: [],
        line: lineNo,
      };
      pendingTags = [];
      continue;
    }

    if (trimmed.startsWith("Examples:")) {
      assert.equal(mode, "outline", `Examples: outside Scenario Outline on line ${lineNo}`);
      inExamples = true;
      exampleBlocks.push({ headers: [], rows: [] });
      continue;
    }

    if (trimmed.startsWith("|")) {
      const row = parseTableRow(trimmed, lineNo);
      if (mode === "outline" && inExamples) {
        const block = exampleBlocks[exampleBlocks.length - 1]!;
        if (block.headers.length === 0) block.headers = row;
        else block.rows.push(row);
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
    } else if (mode === "none" && seenFeature && scenarios.length === 0) {
      // Feature narrative lines (As a / I want / So that)
    } else {
      throw new Error(`Unrecognized Gherkin line ${lineNo} inside ${mode}: ${trimmed}`);
    }
  }

  assert.equal(docState, null, "Unterminated DocString in Gherkin feature");
  flush();
  assert.ok(featureName.length > 0, "Gherkin feature file missing Feature: header.");
  assert.ok(scenarios.length > 0, `Feature "${featureName}" has zero scenarios.`);
  return { name: featureName, tags: featureTags, background, scenarios };
}

export interface DefineFeatureOptions {
  tag?: string;
}

export function defineFeatureSuite<TWorld>(
  featureFilePath: string,
  createWorld: () => TWorld,
  executeStep: (world: TWorld, step: BddStep) => Promise<void> | void,
  cleanupWorld?: (world: TWorld) => Promise<void> | void,
  options?: DefineFeatureOptions,
): BddFeature {
  const source = readFileSync(featureFilePath, "utf8");
  const feature = parseGherkinFeature(source);
  const selected = options?.tag
    ? feature.scenarios.filter((sc) => scenarioHasTag(sc, options.tag!))
    : feature.scenarios;

  assert.ok(
    selected.length > 0,
    options?.tag
      ? `Feature "${feature.name}" has zero scenarios matching tag "${options.tag}".`
      : `Feature "${feature.name}" has zero scenarios.`,
  );

  describe(`Feature: ${feature.name}`, () => {
    for (const scenario of selected) {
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

  return feature;
}
