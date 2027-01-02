import assert from "node:assert/strict";
import test from "node:test";
import {
  Column,
  Container,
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
  resolveChartPalette,
  resolvePaletteColor,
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

test("cycles multi-series palettes deterministically and preserves per-series dark-mode overrides", () => {
  // 1. Named palette ("monochrome", 4 swatches) cycled across 8 series with wrap-around + per-series overrides.
  const mono = chartPalettes.monochrome;
  assert.equal(resolveChartPalette("monochrome"), mono);
  assert.deepEqual(resolvePaletteColor("monochrome", 0), mono[0]);
  assert.deepEqual(resolvePaletteColor("monochrome", 4), mono[0]);
  assert.deepEqual(resolvePaletteColor("monochrome", 5), mono[1]);

  const multiNode = validateAndLowerNode(
    <LineChart
      palette="monochrome"
      labels={["T1", "T2"]}
      referenceLines={[
        { value: 10, label: "DefaultThemeRef" },
        { value: 20, label: "LightOnlyCustomRef", color: "#ef4444" },
        { value: 30, label: "DualThemeRef", color: "#0ea5e9", darkColor: "#38bdf8" },
      ]}
      referenceBands={[
        { from: 0, to: 5, label: "DefaultBand" },
        { from: 5, to: 15, label: "DualBand", color: "#8b5cf6", darkColor: "#a78bfa" },
      ]}
      series={[
        { label: "S0", values: [1, 2] },
        { label: "S1", values: [2, 3] },
        { label: "S2", values: [3, 4] },
        { label: "S3", values: [4, 5] },
        { label: "S4-Wrap", values: [5, 6] },
        { label: "S5-CustomBoth", values: [6, 7], color: "#ef4444", darkColor: "#f87171" },
        { label: "S6-CustomLightOnly", values: [7, 8], color: "#22c55e" },
        { label: "S7-CustomDarkOnly", values: [8, 9], darkColor: "#fde047" },
      ]}
    />,
  );

  assert.equal(multiNode.props.chart_spec?.kind, "chart_spec");
  if (multiNode.props.chart_spec?.kind === "chart_spec") {
    const spec = multiNode.props.chart_spec;
    assert.equal(spec.series.length, 8);
    // S0 and S4 wrap identically to monochrome[0] (#18181b / #f4f4f5)
    assert.deepEqual(spec.series[0]?.color, { r: 0x18, g: 0x18, b: 0x1b });
    assert.deepEqual(spec.series[0]?.dark_color, { r: 0xf4, g: 0xf4, b: 0xf5 });
    assert.deepEqual(spec.series[4]?.color, spec.series[0]?.color);
    assert.deepEqual(spec.series[4]?.dark_color, spec.series[0]?.dark_color);

    // S5 explicit color + darkColor overrides palette
    assert.deepEqual(spec.series[5]?.color, { r: 0xef, g: 0x44, b: 0x44 });
    assert.deepEqual(spec.series[5]?.dark_color, { r: 0xf8, g: 0x71, b: 0x71 });

    // S6 explicit color without darkColor leaves dark_color unset so custom color applies in dark mode too
    assert.deepEqual(spec.series[6]?.color, { r: 0x22, g: 0xc5, b: 0x5e });
    assert.equal(spec.series[6]?.dark_color, undefined);

    // S7 omitted color inherits palette[7 % 4 = 3].color while preserving explicit darkColor
    assert.deepEqual(spec.series[7]?.color, { r: 0xa1, g: 0xa1, b: 0xaa });
    assert.deepEqual(spec.series[7]?.dark_color, { r: 0xfd, g: 0xe0, b: 0x47 });

    // Reference line & band dark-mode override inheritance
    assert.ok(spec.reference_lines?.[0]?.dark_color !== undefined);
    assert.equal(spec.reference_lines?.[1]?.dark_color, undefined);
    assert.deepEqual(spec.reference_lines?.[2]?.dark_color, { r: 0x38, g: 0xbd, b: 0xf8 });
    assert.ok(spec.reference_bands?.[0]?.dark_color !== undefined);
    assert.deepEqual(spec.reference_bands?.[1]?.dark_color, { r: 0xa7, g: 0x8b, b: 0xfa });
  }

  // 2. Custom ChartPaletteEntry[] array & Sparkline explicit darkColor override
  const customPalette = [
    { color: "rgb(16, 185, 129)", darkColor: "#34d399" },
    { color: "#0284c7", darkColor: "rgb(125, 211, 252)" },
  ] as const;
  const wrappedCustomPalette = validateAndLowerNode(
    <Container style={{ backgroundColor: "#ffffff" }} darkStyle={{ backgroundColor: "#09090b" }}>
      <BarChart
        palette={customPalette}
        series={[
          { label: "A", values: [10] },
          { label: "B", values: [20] },
          { label: "C", values: [30] },
        ]}
      />
    </Container>,
  );
  const barChild = wrappedCustomPalette.children[0];
  assert.ok(barChild?.kind === "node");
  if (barChild.node.props.chart_spec?.kind === "chart_spec") {
    const s = barChild.node.props.chart_spec.series;
    assert.deepEqual(s[0]?.color, { r: 16, g: 185, b: 129 });
    assert.deepEqual(s[2]?.color, { r: 16, g: 185, b: 129 });
    assert.deepEqual(s[1]?.dark_color, { r: 125, g: 211, b: 252 });
  }
  assert.throws(
    () => validateAndLowerNode(<BarChart darkStyle={{ minHeight: 240 }} series={[{ values: [1] }]} />),
    (err: unknown) => err instanceof StaticEvalError && /dark:.*min_height/i.test(err.message),
  );

  const dualSpark = validateAndLowerNode(
    <Sparkline values={[3, 6, 9]} color="#0ea5e9" darkColor="#7dd3fc" referenceValue={5} />,
  );
  if (dualSpark.props.chart_spec?.kind === "chart_spec") {
    assert.deepEqual(dualSpark.props.chart_spec.series[0]?.color, { r: 0x0e, g: 0xa5, b: 0xe9 });
    assert.deepEqual(dualSpark.props.chart_spec.series[0]?.dark_color, { r: 0x7d, g: 0xd3, b: 0xfc });
    assert.deepEqual(dualSpark.props.chart_spec.reference_lines?.[0]?.dark_color, {
      r: 0x7d,
      g: 0xd3,
      b: 0xfc,
    });
  }
});

test("validates custom formatters, 0..6 decimal bounds, and lowers empty & single-point datasets deterministically", () => {
  // 1. Custom formatters across axes
  const fmtAuto = chartFormats.custom({ notation: "auto", prefix: "~", suffix: " req/s" });
  const fmtFixed = chartFormats.custom({ notation: "fixed", decimals: 6, prefix: "$", suffix: " USD" });
  assert.deepEqual(fmtAuto, { notation: "auto", prefix: "~", suffix: " req/s" });
  assert.deepEqual(fmtFixed, { notation: "fixed", decimals: 6, prefix: "$", suffix: " USD" });

  // 2. Empty datasets (`values: []`, `values: [null, Number.NaN]`, `data: []`, `emptyText`)
  const emptyTree = validateAndLowerNode(
    <Column>
      <LineChart
        emptyText="No latency samples"
        xAxis={{ format: fmtAuto }}
        yAxis={{ format: fmtFixed }}
        series={[{ label: "Latency", values: [] }]}
      />
      <AreaChart
        emptyText="All null gaps"
        series={[{ label: "Nulls", values: [null, Number.NaN, null] }]}
      />
      <ScatterChart
        emptyText="Empty records"
        data={[]}
        labelKey="id"
        series={[{ label: "Pts", xKey: "x", dataKey: "y", sizeKey: "r" }]}
      />
      <DonutChart emptyText="Zero slices" labels={[]} series={[{ label: "S", values: [] }]} />
      <Sparkline values={[]} emptyText="—" variant="line" />
    </Column>,
  );

  assert.equal(emptyTree.children.length, 5);
  const lineEmpty =
    emptyTree.children[0]?.kind === "node" &&
    emptyTree.children[0].node.props.chart_spec?.kind === "chart_spec"
      ? emptyTree.children[0].node.props.chart_spec
      : undefined;
  assert.equal(lineEmpty?.empty_text, "No latency samples");
  assert.deepEqual(lineEmpty?.series[0]?.values, []);
  assert.deepEqual(lineEmpty?.x_axis?.format, { notation: "auto", prefix: "~", suffix: " req/s" });
  assert.deepEqual(lineEmpty?.y_axis?.format, {
    notation: "fixed",
    decimals: 6,
    prefix: "$",
    suffix: " USD",
  });

  const areaNulls =
    emptyTree.children[1]?.kind === "node" &&
    emptyTree.children[1].node.props.chart_spec?.kind === "chart_spec"
      ? emptyTree.children[1].node.props.chart_spec
      : undefined;
  assert.deepEqual(areaNulls?.series[0]?.values, [null, null, null]);

  const scatterEmpty =
    emptyTree.children[2]?.kind === "node" &&
    emptyTree.children[2].node.props.chart_spec?.kind === "chart_spec"
      ? emptyTree.children[2].node.props.chart_spec
      : undefined;
  assert.deepEqual(scatterEmpty?.labels, []);
  assert.deepEqual(scatterEmpty?.series[0]?.values, []);
  assert.deepEqual(scatterEmpty?.series[0]?.x_values, []);
  assert.deepEqual(scatterEmpty?.series[0]?.size_values, []);

  const sparkEmpty =
    emptyTree.children[4]?.kind === "node" &&
    emptyTree.children[4].node.props.chart_spec?.kind === "chart_spec"
      ? emptyTree.children[4].node.props.chart_spec
      : undefined;
  assert.equal(sparkEmpty?.empty_text, "—");
  assert.deepEqual(sparkEmpty?.series[0]?.values, []);

  // 3. Single-point datasets across Cartesian, Polar, Scatter, and Sparkline charts
  const singlePointTree = validateAndLowerNode(
    <Column>
      <LineChart labels={["Only"]} series={[{ label: "L", values: [42], strokeWidth: 3, pointRadius: 5 }]} />
      <BarChart labels={["Only"]} barRadius={0} series={[{ label: "B", values: [-12.5] }]} />
      <ScatterChart
        data={[{ name: "Solo", x: 7, y: 14, size: 10 }]}
        labelKey="name"
        series={[{ label: "Cluster", xKey: "x", dataKey: "y", sizeKey: "size" }]}
      />
      <PieChart labels={["100%"]} series={[{ label: "Full", values: [100] }]} />
      <RadialChart labels={["Gauge"]} series={[{ label: "Load", values: [88] }]} />
      <RadarChart labels={["SoloAxis"]} series={[{ label: "R", values: [75] }]} />
      <Sparkline values={[99]} variant="area" showMinMax referenceValue={99} />
    </Column>,
  );

  assert.equal(singlePointTree.children.length, 7);
  for (let idx = 0; idx < 7; idx++) {
    const child = singlePointTree.children[idx];
    assert.ok(child?.kind === "node" && child.node.props.chart_spec?.kind === "chart_spec");
    assert.equal(child.node.props.chart_spec.series[0]?.values?.length, 1);
  }
});

test("rejects invalid palettes, geometry ratios, log/inverted axis bounds, series stroke/point radii, and malformed formatters", () => {
  // Palette validation
  assert.throws(
    () => validateAndLowerNode(<LineChart palette={"neon" as never} series={[{ values: [1] }]} />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "palette",
  );
  assert.throws(
    () => validateAndLowerNode(<LineChart palette={[]} series={[{ values: [1] }]} />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "palette",
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <LineChart
          palette={[{ color: "not-a-color", darkColor: "#ffffff" }]}
          series={[{ values: [1] }]}
        />,
      ),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "palette",
  );
  assert.throws(
    () => resolvePaletteColor("ocean", -1),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "seriesIndex",
  );

  // Formatter validation (0..6 decimals, affixes, custom notation)
  assert.throws(
    () => chartFormats.decimal(7),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "decimals",
  );
  assert.throws(
    () => chartFormats.currency(""),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "symbol",
  );
  assert.throws(
    () => chartFormats.unit(""),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "suffix",
  );
  assert.throws(
    () => chartFormats.custom({ notation: "scientific" as never }),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "notation",
  );
  assert.throws(
    () => chartFormats.custom({ prefix: 42 as never }),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "prefix",
  );

  // Geometry, axis domain, and Sparkline color validation
  assert.throws(
    () => validateAndLowerNode(<DonutChart donutRatio={0.95} series={[{ values: [1] }]} />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "donutRatio",
  );
  assert.throws(
    () => validateAndLowerNode(<DonutChart donutRatio={-0.1} series={[{ values: [1] }]} />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "donutRatio",
  );
  assert.throws(
    () => validateAndLowerNode(<BarChart barRadius={-2} series={[{ values: [1] }]} />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "barRadius",
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <RadialChart startAngle={45} endAngle={45} series={[{ values: [50] }]} />,
      ),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "endAngle",
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <LineChart yAxis={{ min: 100, max: 50 }} series={[{ values: [60] }]} />,
      ),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "yAxis",
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <LineChart yAxis={{ scale: "log", min: 0, max: 100 }} series={[{ values: [10] }]} />,
      ),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "yAxis",
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <LineChart
          yAxis={{ format: { prefix: 99 as never } }}
          series={[{ values: [10] }]}
        />,
      ),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "yAxis.format",
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <LineChart series={[{ values: [1, 2], strokeWidth: 0 }]} />,
      ),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "series[0].strokeWidth",
  );
  assert.throws(
    () =>
      validateAndLowerNode(
        <LineChart series={[{ values: [1, 2], pointRadius: -3 }]} />,
      ),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "series[0].pointRadius",
  );
  assert.throws(
    () => validateAndLowerNode(<Sparkline values={[1, 2]} color="not-a-css-color" />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "color",
  );
  assert.throws(
    () => validateAndLowerNode(<Sparkline values={[1, 2]} darkColor="   " />),
    (err: unknown) => err instanceof StaticEvalError && err.prop === "darkColor",
  );
});
