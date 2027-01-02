import assert from "node:assert/strict";
import test from "node:test";
import {
  Column,
  StaticEvalError,
  runWithEvalContext,
  useUiState,
  validateAndLowerNode,
} from "@draki/core";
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
} from "@draki/chart";

test("lowers all engine-agnostic chart components with axes, stacking, annotations, and click handlers", () => {
  const { node } = runWithEvalContext({}, () => {
    const [, setSelected] = useUiState("", "selected");
    const raw = (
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
      </Column>
    );
    return { node: validateAndLowerNode(raw) };
  });

  assert.equal(node.children.length, 11);

  function getChart(index: number) {
    const child = node.children[index];
    if (!child || child.kind !== "node") {
      throw new Error(`Expected chart node at index ${index}`);
    }
    assert.equal(child.node.tag, "Chart");
    const spec = child.node.props.chart_spec;
    if (spec?.kind !== "chart_spec") {
      throw new Error(`Expected chart_spec prop on chart node at index ${index}`);
    }
    return { node: child.node, spec };
  }

  // 0: LineChart
  const line = getChart(0);
  assert.equal(line.spec.chart_type, "line");
  assert.deepEqual(line.spec.labels, ["Jan", "Feb", "Mar", "Apr"]);
  assert.equal(line.spec.curve, "stepAfter");
  assert.equal(line.spec.connect_nulls, true);
  assert.equal(line.spec.zoomable, true);
  assert.equal(line.spec.legend_position, "bottom");
  assert.deepEqual(line.spec.series[0]?.values, [-20, null, 60, 110]);
  assert.deepEqual(line.spec.series[0]?.color, { r: 0x00, g: 0x6c, b: 0xec });
  assert.deepEqual(line.spec.series[0]?.dark_color, { r: 0x41, g: 0x9c, b: 0xff });
  assert.equal(line.spec.series[0]?.dashed, true);
  assert.equal(line.spec.series[0]?.show_points, true);
  assert.equal(line.spec.series[0]?.point_radius, 4);
  assert.equal(line.spec.y_axis?.title, "Profit");
  assert.equal(line.spec.y_axis?.min, -50);
  assert.equal(line.spec.y_axis?.max, 150);
  assert.equal(line.spec.y_axis?.format?.prefix, "$");
  assert.equal(line.spec.reference_lines?.[0]?.value, 0);
  assert.equal(line.spec.reference_lines?.[0]?.label, "Breakeven");
  assert.equal(line.spec.reference_bands?.[0]?.from, 50);
  assert.equal(line.spec.reference_bands?.[0]?.to, 100);
  assert.deepEqual(line.node.props.on_point_click, {
    kind: "local_setter",
    field: "selected",
    valueKind: "string",
  });

  // 1: AreaChart
  const area = getChart(1);
  assert.equal(area.spec.chart_type, "area");
  assert.equal(area.spec.stacking, "percent");
  assert.equal(area.spec.series[0]?.fill_area, true);
  assert.equal(area.spec.series.length, 2);

  // 2: StackedBarChart
  const stacked = getChart(2);
  assert.equal(stacked.spec.chart_type, "bar");
  assert.equal(stacked.spec.stacking, "stacked");
  assert.equal(stacked.spec.show_values, true);
  assert.equal(stacked.spec.bar_radius, 5);

  // 3: HorizontalBarChart
  const horiz = getChart(3);
  assert.equal(horiz.spec.chart_type, "bar");
  assert.equal(horiz.spec.horizontal, true);
  assert.deepEqual(horiz.spec.labels, ["Rust", "TS"]);

  // 4: ComboChart
  const combo = getChart(4);
  assert.equal(combo.spec.chart_type, "combo");
  assert.equal(combo.spec.y_axis_right?.title, "Margin");
  assert.equal(combo.spec.y_axis_right?.format?.notation, "percent");
  assert.equal(combo.spec.series[0]?.series_type, "bar");
  assert.equal(combo.spec.series[0]?.y_axis, "left");
  assert.equal(combo.spec.series[1]?.series_type, "line");
  assert.equal(combo.spec.series[1]?.y_axis, "right");

  // 5: ScatterChart
  const scatter = getChart(5);
  assert.equal(scatter.spec.chart_type, "scatter");
  assert.deepEqual(scatter.spec.labels, ["P1", "P2"]);
  assert.deepEqual(scatter.spec.series[0]?.values, [20, -10]);
  assert.deepEqual(scatter.spec.series[0]?.x_values, [10, 30]);
  assert.deepEqual(scatter.spec.series[0]?.size_values, [5, 25]);

  // 6: RadarChart
  const radar = getChart(6);
  assert.equal(radar.spec.chart_type, "radar");
  assert.deepEqual(radar.spec.labels, ["Speed", "Memory", "Safety", "DX"]);
  assert.equal(radar.spec.show_legend, true);

  // 7: RadialChart
  const radial = getChart(7);
  assert.equal(radial.spec.chart_type, "radial");
  assert.equal(radial.spec.start_angle_deg, -180);
  assert.equal(radial.spec.end_angle_deg, 0);
  assert.equal(radial.spec.y_axis?.max, 100);

  // 8: PieChart
  const pie = getChart(8);
  assert.equal(pie.spec.chart_type, "donut");
  assert.equal(pie.spec.donut_ratio, 0);
  assert.deepEqual(pie.node.props.on_point_click, {
    kind: "local_setter",
    field: "selected",
    valueKind: "string",
  });

  // 9: DonutChart
  const donut = getChart(9);
  assert.equal(donut.spec.chart_type, "donut");
  assert.equal(donut.spec.donut_ratio, 0.62);

  // 10: Sparkline
  const spark = getChart(10);
  assert.equal(spark.spec.chart_type, "sparkline");
  assert.equal(spark.spec.show_grid, false);
  assert.equal(spark.spec.show_axes, false);
  assert.equal(spark.spec.show_tooltip, false);
  assert.equal(spark.spec.series[0]?.series_type, "bar");
  assert.equal(spark.spec.series[0]?.fill_area, undefined);
  assert.equal(spark.spec.series[0]?.show_points, true);
  assert.equal(spark.spec.reference_lines?.[0]?.value, 4);
});

test("chartFormats and chartPalettes build expected formatting and color tokens", () => {
  assert.deepEqual(chartFormats.compact(2), { notation: "compact", decimals: 2 });
  assert.deepEqual(chartFormats.integer(), { notation: "fixed", decimals: 0 });
  assert.deepEqual(chartFormats.decimal(3), { notation: "fixed", decimals: 3 });
  assert.deepEqual(chartFormats.percent(1), { notation: "percent", decimals: 1 });
  assert.deepEqual(chartFormats.currency("€", 2), { notation: "compact", decimals: 2, prefix: "€" });
  assert.deepEqual(chartFormats.unit(" ms", 1), { notation: "compact", decimals: 1, suffix: " ms" });
  const paletteNames = Object.keys(chartPalettes) as Array<keyof typeof chartPalettes>;
  assert.deepEqual(paletteNames, ["default", "ocean", "emerald", "warm", "monochrome"]);
  for (const name of paletteNames) {
    const entries = chartPalettes[name];
    assert.ok(entries.length >= 4, `palette "${name}" must contain at least 4 colors`);
    for (const entry of entries) {
      assert.match(entry.color, /^#[0-9a-f]{6}$/i);
      assert.match(entry.darkColor, /^#[0-9a-f]{6}$/i);
    }
  }
});

test("Sparkline inherits custom color for darkColor when darkColor is omitted and validates props", () => {
  const customSpark = validateAndLowerNode(
    <Sparkline values={[2, 5, 3]} color="#10b981" referenceValue={3} />,
  );
  assert.equal(customSpark.props.chart_spec?.kind, "chart_spec");
  if (customSpark.props.chart_spec?.kind === "chart_spec") {
    assert.deepEqual(customSpark.props.chart_spec.series[0]?.color, {
      r: 0x10,
      g: 0xb9,
      b: 0x81,
    });
    assert.deepEqual(customSpark.props.chart_spec.series[0]?.dark_color, {
      r: 0x10,
      g: 0xb9,
      b: 0x81,
    });
    assert.deepEqual(customSpark.props.chart_spec.reference_lines?.[0]?.dark_color, {
      r: 0x10,
      g: 0xb9,
      b: 0x81,
    });
  }

  assert.throws(
    () => validateAndLowerNode(<Sparkline values={[1, 2]} height={0} />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "height",
  );
  assert.throws(
    () => validateAndLowerNode(<Sparkline values={[1, 2]} width={Number.NaN} />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "width",
  );
  assert.throws(
    () => validateAndLowerNode(<Sparkline values={[1, 2]} referenceValue={Number.NaN} />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "referenceValue",
  );
  assert.throws(
    () => validateAndLowerNode(<Sparkline values={[1, 2]} variant={"pie" as never} />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "variant",
  );
  assert.throws(
    () => chartFormats.decimal(-1),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "decimals",
  );
  assert.throws(
    () => chartFormats.compact(15),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "decimals",
  );
});

test("rejects invalid chart axis scale, stacking, empty series, and non-finite values with exact StaticEvalError", () => {
  assert.throws(
    () =>
      validateAndLowerNode(
        <BarChart
          stacking={"invalid" as never}
          series={[{ label: "S", values: [1, 2] }]}
        />,
      ),
    (err: unknown) =>
      err instanceof StaticEvalError &&
      err.prop === "stacking" &&
      /none.*stacked.*percent/i.test(err.message),
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <LineChart
          yAxis={{ scale: "sqrt" as never }}
          series={[{ label: "S", values: [1, 2] }]}
        />,
      ),
    (err: unknown) =>
      err instanceof StaticEvalError &&
      err.prop === "yAxis" &&
      /linear.*log/i.test(err.message),
  );
  assert.throws(
    () => validateAndLowerNode(<LineChart series={[]} />),
    (err: unknown) =>
      err instanceof StaticEvalError &&
      err.prop === "series" &&
      /non-empty "series" array/i.test(err.message),
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <LineChart series={[{ label: "Bad", values: [1, Number.POSITIVE_INFINITY] }]} />,
      ),
    (err: unknown) =>
      err instanceof StaticEvalError && /finite numbers or null/i.test(err.message),
  );
});
