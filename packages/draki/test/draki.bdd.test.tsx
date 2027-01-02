import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  Column as CoreColumn,
  StaticEvalError as CoreStaticEvalError,
  Text as CoreText,
  renderIrToXml as coreRenderIrToXml,
  runWithEvalContext as coreRunWithEvalContext,
  validateAndLowerNode as coreValidateAndLowerNode,
} from "@draki/core";
import {
  bundleWithEsbuild as coreBundleWithEsbuild,
  evaluateModuleWithEsbuild as coreEvaluateModuleWithEsbuild,
  evaluatePageFile as coreEvaluatePageFile,
} from "@draki/core/eval";
import { jsxDEV as coreJsxDEV } from "@draki/core/jsx-dev-runtime";
import {
  Fragment as CoreFragment,
  jsx as coreJsx,
  jsxs as coreJsxs,
} from "@draki/core/jsx-runtime";
import {
  parseDrakiJson as coreParseDrakiJson,
  runRunner as coreRunRunner,
} from "@draki/core/runner";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import {
  bundleWithEsbuild,
  evaluateModuleWithEsbuild,
  evaluatePageFile,
} from "../src/eval.ts";
import {
  Column,
  StaticEvalError,
  Text,
  renderIrToXml,
  runWithEvalContext,
  validateAndLowerNode,
} from "../src/index.ts";
import { jsxDEV } from "../src/jsx-dev-runtime.ts";
import { Fragment, jsx, jsxs } from "../src/jsx-runtime.ts";
import { parseDrakiJson, runRunner } from "../src/runner.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const featurePath = resolve(__dirname, "../../../tests/bdd/specs/core_facade.feature");

interface FacadeWorld {
  facadeXml: string;
  coreXml: string;
}

defineFeatureSuite<FacadeWorld>(
  featurePath,
  () => ({ facadeXml: "", coreXml: "" }),
  async (world: FacadeWorld, step: BddStep) => {
    switch (step.text) {
      case "a TSX tree authored using `draki` primitives and JSX runtime exports": {
        assert.equal(Column, CoreColumn);
        assert.equal(Text, CoreText);
        assert.equal(jsx, coreJsx);
        assert.equal(jsxs, coreJsxs);
        assert.equal(Fragment, CoreFragment);
        break;
      }
      case "the tree is lowered and rendered to XML through `draki`": {
        const facadeTree = jsxs(Column, {
          children: [
            jsx(Text, { children: "Hello Draki" }),
            jsx(Fragment, { children: jsx(Text, { children: "Facade" }) }),
          ],
        });
        const coreTree = coreJsxs(CoreColumn, {
          children: [
            coreJsx(CoreText, { children: "Hello Draki" }),
            coreJsx(CoreFragment, { children: coreJsx(CoreText, { children: "Facade" }) }),
          ],
        });
        const facadeNode = runWithEvalContext({}, () => validateAndLowerNode(facadeTree));
        const coreNode = coreRunWithEvalContext({}, () => coreValidateAndLowerNode(coreTree));
        world.facadeXml = renderIrToXml(facadeNode);
        world.coreXml = coreRenderIrToXml(coreNode);
        break;
      }
      case "the rendered IR XML matches `@draki/core` exactly and all `draki` subpath exports (`jsx-runtime`, `jsx-dev-runtime`, `eval`, `runner`) match `@draki/core`": {
        assert.equal(world.facadeXml, world.coreXml);
        assert.equal(
          world.facadeXml,
          '<Column>\n  <Text value="Hello Draki" />\n  <Text value="Facade" />\n</Column>',
        );
        assert.equal(jsxDEV, coreJsxDEV);
        assert.equal(evaluatePageFile, coreEvaluatePageFile);
        assert.equal(bundleWithEsbuild, coreBundleWithEsbuild);
        assert.equal(evaluateModuleWithEsbuild, coreEvaluateModuleWithEsbuild);
        assert.equal(parseDrakiJson, coreParseDrakiJson);
        assert.equal(runRunner, coreRunRunner);
        break;
      }
      case "invalid JSX tags and unknown runner commands invoked via `draki` reject with `StaticEvalError`": {
        assert.throws(
          () => jsx("div", {}),
          (err: unknown) =>
            err instanceof StaticEvalError &&
            err instanceof CoreStaticEvalError &&
            /Intrinsic HTML element <div> is not supported/.test(err.message),
        );
        await assert.rejects(
          () => runRunner(["__unknown_facade_cmd__"]),
          (err: unknown) =>
            err instanceof StaticEvalError &&
            err instanceof CoreStaticEvalError &&
            /Unknown runner command "__unknown_facade_cmd__"/.test(err.message),
        );
        const tsxBin = resolve(__dirname, "../../../node_modules/.bin/tsx");
        if (existsSync(tsxBin)) {
          const runnerPath = resolve(__dirname, "../src/runner.ts");
          let direct = spawnSync(tsxBin, [runnerPath, "__unknown_direct_runner__"], {
            encoding: "utf8",
          });
          if (
            direct.status !== 0 &&
            /listen EPERM[\s\S]*\.pipe/.test(`${direct.stderr}`)
          ) {
            direct = spawnSync(
              process.execPath,
              ["--import", "tsx", runnerPath, "__unknown_direct_runner__"],
              { encoding: "utf8" },
            );
          }
          assert.notEqual(direct.status, 0, `${direct.stdout}\n${direct.stderr}`);
          assert.match(`${direct.stderr}`, /Unknown runner command "__unknown_direct_runner__"/);
        }
        break;
      }
      default:
        throw new Error(`Unhandled BDD step in draki.bdd.test.tsx: ${step.text}`);
    }
  },
  undefined,
  { tag: "@ts" },
);
