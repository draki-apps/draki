/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  Column,
  StaticEvalError,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
  type IrNode,
} from "@draki/core";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import {
  AreaChart,
  BarChart,
  ComboChart,
  DonutChart,
  HorizontalBarChart,
  LineChart,
  PieChart,
  RadarChart,
  RadialChart,
  ScatterChart,
  Sparkline,
  StackedBarChart,
  chartFormats,
  chartPalettes,
} from "../src/index.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const featurePath = resolve(__dirname, "../../../tests/bdd/specs/core_motion_and_chart.feature");

interface ChartTsWorld {
  ir?: IrNode;
  inspectedFormats?: {
    compact: ReturnType<typeof chartFormats.compact>;
    integer: ReturnType<typeof chartFormats.integer>;
    decimal: ReturnType<typeof chartFormats.decimal>;
    percent: ReturnType<typeof chartFormats.percent>;
    currency: ReturnType<typeof chartFormats.currency>;
    unit: ReturnType<typeof chartFormats.unit>;
  };
  inspectedPalettes?: Array<readonly { color: string; darkColor: string }[]>;
  validationErrors: Array<{
    label: string;
    expectedTag: string;
    expectedProp: string;
    expectedMessage: RegExp;
    err: unknown;
  }>;
}

defineFeatureSuite<ChartTsWorld>(
  featurePath,
  () => ({ validationErrors: [] }),
  (world: ChartTsWorld, step: BddStep) => {
    const text = step.text;

    switch (text) {
      case "a TSX tree containing LineChart, AreaChart, StackedBarChart, HorizontalBarChart, ComboChart, ScatterChart, RadarChart, RadialChart, PieChart, DonutChart, and Sparkline": {
        return;
      }
      case "the chart tree is lowered via validateAndLowerNode": {
        world.ir = runWithEvalContext({}, () => {
          const [, setSelected] = useUiState("", "selected");
          return validateAndLowerNode(
            <Column>
              <LineChart
                labels={["Jan", "Feb", "Mar", "Apr"]}
                curve="stepAfter"
                connectNulls
                zoomable
                legendPosition="bottom"
                yAxis={{
                  title: "Profit",
                  min: -50,
                  max: 150,
                  format: chartFormats.currency("$"),
                }}
                referenceLines={[{ value: 0, label: "Breakeven", dashed: true }]}
                referenceBands={[{ from: 50, to: 100, label: "Target Zone" }]}
                onPointClick={setSelected}
                series={[
                  {
                    label: "Net",
                    values: [-20, null, 60, 110],
                    color: chartPalettes.ocean[0].color,
                    darkColor: chartPalettes.ocean[0].darkColor,
                    dashed: true,
                    showPoints: true,
                    pointRadius: 4,
                  },
                ]}
              />
              <AreaChart
                labels={["Q1", "Q2"]}
                stacking="percent"
                series={[
                  { label: "A", values: [30, 60] },
                  { label: "B", values: [70, 40] },
                ]}
              />
              <StackedBarChart
                labels={["Mon", "Tue"]}
                showValues
                series={[
                  { label: "X", values: [10, 20] },
                  { label: "Y", values: [5, 15] },
                ]}
              />
              <HorizontalBarChart
                labels={["Rust", "TS"]}
                series={[{ label: "Score", values: [95, 88] }]}
              />
              <ComboChart
                labels={["Q1", "Q2"]}
                yAxisRight={{ title: "Margin", format: chartFormats.percent(0) }}
                series={[
                  { label: "Revenue", values: [120, 180], seriesType: "bar", yAxis: "left" },
                  { label: "Margin", values: [22, 28], seriesType: "line", yAxis: "right" },
                ]}
              />
              <ScatterChart
                data={[
                  { name: "P1", x: 10, y: 20, size: 5 },
                  { name: "P2", x: 30, y: -10, size: 25 },
                ]}
                labelKey="name"
                series={[{ label: "Cluster", xKey: "x", dataKey: "y", sizeKey: "size" }]}
              />
              <RadarChart
                labels={["Speed", "Memory", "Safety", "DX"]}
                series={[{ label: "Draki", values: [95, 92, 98, 90] }]}
              />
              <RadialChart
                semiCircle
                labels={["CPU"]}
                yAxis={{ max: 100, format: chartFormats.percent() }}
                series={[{ label: "CPU", values: [72] }]}
              />
              <PieChart
                labels={["A", "B"]}
                onSliceClick={setSelected}
                series={[{ label: "Share", values: [60, 40] }]}
              />
              <DonutChart
                labels={["A", "B"]}
                series={[{ label: "Share", values: [60, 40] }]}
              />
              <Sparkline values={[1, 4, 2, 8]} variant="bar" showMinMax referenceValue={4} />
            </Column>,
          );
        });
        return;
      }
      case "all 11 lowered chart_spec IR nodes preserve chart_type, axes, stacking, annotations, series arrays, and click setters": {
        const ir = world.ir;
        assert.ok(ir);
        assert.equal(ir.children.length, 11);

        const getSpec = (idx: number) => {
          const c = ir.children[idx];
          assert.ok(c?.kind === "node" && c.node.props.chart_spec?.kind === "chart_spec");
          return { node: c.node, spec: c.node.props.chart_spec };
        };

        const line = getSpec(0);
        assert.equal(line.spec.chart_type, "line");
        assert.equal(line.spec.curve, "stepAfter");
        assert.equal(line.spec.connect_nulls, true);
        assert.equal(line.spec.zoomable, true);
        assert.deepEqual(line.spec.series[0]?.values, [-20, null, 60, 110]);
        assert.equal(line.spec.reference_lines?.[0]?.label, "Breakeven");
        assert.equal(line.spec.reference_bands?.[0]?.label, "Target Zone");
        assert.deepEqual(line.node.props.on_point_click, {
          kind: "local_setter",
          field: "selected",
          valueKind: "string",
        });

        assert.equal(getSpec(1).spec.stacking, "percent");
        assert.equal(getSpec(2).spec.stacking, "stacked");
        assert.equal(getSpec(3).spec.horizontal, true);
        assert.equal(getSpec(4).spec.y_axis_right?.title, "Margin");
        assert.deepEqual(getSpec(5).spec.series[0]?.x_values, [10, 30]);
        assert.equal(getSpec(6).spec.chart_type, "radar");
        assert.equal(getSpec(7).spec.start_angle_deg, -180);
        assert.equal(getSpec(8).spec.donut_ratio, 0);
        assert.equal(getSpec(9).spec.donut_ratio, 0.62);
        assert.equal(getSpec(10).spec.chart_type, "sparkline");
        return;
      }

      case "the @draki/chart chartPalettes and chartFormats helpers": {
        return;
      }
      case "format helpers and light/dark palette tokens are inspected": {
        world.inspectedFormats = {
          compact: chartFormats.compact(2),
          integer: chartFormats.integer(),
          decimal: chartFormats.decimal(3),
          percent: chartFormats.percent(1),
          currency: chartFormats.currency("€", 2),
          unit: chartFormats.unit(" ms", 1),
        };
        world.inspectedPalettes = Object.values(chartPalettes);
        return;
      }
      case "all formatter presets produce exact ChartValueFormat objects and palettes expose valid hex light/dark color pairs": {
        assert.ok(world.inspectedFormats, "expected chartFormats presets to be evaluated in When step");
        assert.ok(world.inspectedPalettes, "expected chartPalettes tokens to be inspected in When step");
        assert.deepEqual(world.inspectedFormats.compact, { notation: "compact", decimals: 2 });
        assert.deepEqual(world.inspectedFormats.integer, { notation: "fixed", decimals: 0 });
        assert.deepEqual(world.inspectedFormats.decimal, { notation: "fixed", decimals: 3 });
        assert.deepEqual(world.inspectedFormats.percent, { notation: "percent", decimals: 1 });
        assert.deepEqual(world.inspectedFormats.currency, {
          notation: "compact",
          decimals: 2,
          prefix: "€",
        });
        assert.deepEqual(world.inspectedFormats.unit, {
          notation: "compact",
          decimals: 1,
          suffix: " ms",
        });
        assert.ok(world.inspectedPalettes.length > 0);
        for (const palette of world.inspectedPalettes) {
          assert.ok(palette.length >= 4);
          for (const entry of palette) {
            assert.match(entry.color, /^#[0-9a-f]{6}$/i);
            assert.match(entry.darkColor, /^#[0-9a-f]{6}$/i);
          }
        }
        return;
      }

      case "invalid BarChart and LineChart prop configurations": {
        world.validationErrors = [];
        return;
      }
      case "each invalid chart is lowered": {
        const cases: Array<{
          label: string;
          expectedTag: string;
          expectedProp: string;
          expectedMessage: RegExp;
          run: () => unknown;
        }> = [
          {
            label: "invalid stacking",
            expectedTag: "Chart",
            expectedProp: "stacking",
            expectedMessage: /<Chart stacking=\{\.\.\.\}> must be "none", "stacked", or "percent"/,
            run: () =>
              validateAndLowerNode(
                <BarChart stacking={"invalid" as never} series={[{ label: "S", values: [1, 2] }]} />,
              ),
          },
          {
            label: "invalid axis scale",
            expectedTag: "Chart",
            expectedProp: "yAxis",
            expectedMessage: /<Chart yAxis\.scale> must be "linear" or "log"/,
            run: () =>
              validateAndLowerNode(
                <LineChart
                  yAxis={{ scale: "sqrt" as never }}
                  series={[{ label: "S", values: [1, 2] }]}
                />,
              ),
          },
          {
            label: "empty series",
            expectedTag: "Chart",
            expectedProp: "series",
            expectedMessage: /<Chart> requires a non-empty "series" array/,
            run: () => validateAndLowerNode(<LineChart series={[]} />),
          },
          {
            label: "non-finite value",
            expectedTag: "Chart",
            expectedProp: "series[0].values",
            expectedMessage: /<Chart> series\[0\]\.values must contain only finite numbers or null/,
            run: () =>
              validateAndLowerNode(
                <LineChart series={[{ label: "Bad", values: [1, Number.POSITIVE_INFINITY] }]} />,
              ),
          },
        ];
        for (const c of cases) {
          try {
            c.run();
            world.validationErrors.push({
              label: c.label,
              expectedTag: c.expectedTag,
              expectedProp: c.expectedProp,
              expectedMessage: c.expectedMessage,
              err: undefined,
            });
          } catch (err) {
            world.validationErrors.push({
              label: c.label,
              expectedTag: c.expectedTag,
              expectedProp: c.expectedProp,
              expectedMessage: c.expectedMessage,
              err,
            });
          }
        }
        return;
      }
      case "invalid stacking, invalid axis scale, empty series, and non-finite data values each throw StaticEvalError": {
        assert.equal(world.validationErrors.length, 4);
        for (const { label, expectedTag, expectedProp, expectedMessage, err } of world.validationErrors) {
          assert.ok(
            err instanceof StaticEvalError,
            `expected StaticEvalError for "${label}", got ${String(err)}`,
          );
          assert.equal(err.tag, expectedTag, `unexpected error tag for "${label}"`);
          assert.equal(err.prop, expectedProp, `unexpected error prop for "${label}"`);
          assert.match(err.message, expectedMessage, `unexpected error message for "${label}"`);
        }
        return;
      }

      default:
        throw new Error(`Unhandled BDD step on line ${step.line}: ${text}`);
    }
  },
  undefined,
  { tag: "@chart-ts" },
);
