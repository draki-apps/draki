/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  type ListInput,
  type StrInput,
  type DrakiChild } from "@draki/core";
import {
  Chart,
  Row,
  Spacer,
  type ChartProps,
  type ChartSeriesDef,
} from "@draki/core";
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "./card.tsx";
import { cn } from "./utils.ts";

export type { ChartSeriesDef };

export interface ChartCardProps {
  title: StrInput;
  description?: StrInput;
  badge?: DrakiChild;
  footer?: DrakiChild;
  className?: string;
  children?: DrakiChild;
}

/** Shadcn-style Card wrapper specifically structured for native data visualizations. */
export function ChartCard({
  title,
  description,
  badge,
  footer,
  className,
  children,
}: ChartCardProps) {
  return (
    <Card className={cn("w-full", className)}>
      <CardHeader>
        <Row class="w-full items-center gap-2">
          <CardTitle>{title}</CardTitle>
          <Spacer />
          {badge ? badge : null}
        </Row>
        {description ? <CardDescription>{description}</CardDescription> : null}
      </CardHeader>
      <CardContent>{children}</CardContent>
      {footer ? <CardFooter>{footer}</CardFooter> : null}
    </Card>
  );
}

export type ShadcnChartProps = Omit<ChartProps, "chartType"> & {
  height?: number;
};

/** Native GPU Canvas smooth Line Chart with dark/light theme & interactive hover crosshair. */
export function LineChart({
  height = 220,
  style,
  smooth = true,
  grid = true,
  axes = true,
  tooltip = true,
  animate = true,
  ...rest
}: ShadcnChartProps) {
  return (
    <Chart
      chartType="line"
      style={{ height, ...style }}
      smooth={smooth}
      grid={grid}
      axes={axes}
      tooltip={tooltip}
      animate={animate}
      {...rest}
    />
  );
}

/** Native GPU Canvas Area Chart with translucent fill beneath smooth curves. */
export function AreaChart({
  height = 220,
  style,
  smooth = true,
  grid = true,
  axes = true,
  tooltip = true,
  animate = true,
  ...rest
}: ShadcnChartProps) {
  return (
    <Chart
      chartType="area"
      style={{ height, ...style }}
      smooth={smooth}
      grid={grid}
      axes={axes}
      tooltip={tooltip}
      animate={animate}
      {...rest}
    />
  );
}

/** Native GPU Canvas grouped Bar Chart with rounded shadcn bars & hover tooltip. */
export function BarChart({
  height = 220,
  style,
  grid = true,
  axes = true,
  tooltip = true,
  animate = true,
  barRadius = 5,
  ...rest
}: ShadcnChartProps) {
  return (
    <Chart
      chartType="bar"
      style={{ height, ...style }}
      grid={grid}
      axes={axes}
      tooltip={tooltip}
      animate={animate}
      barRadius={barRadius}
      {...rest}
    />
  );
}

/** Native GPU Canvas Donut / Pie Chart with center total, legend, and slice hover highlight. */
export function DonutChart({
  height = 220,
  style,
  legend = true,
  tooltip = true,
  animate = true,
  donutRatio = 0.62,
  ...rest
}: ShadcnChartProps) {
  return (
    <Chart
      chartType="donut"
      style={{ height, ...style }}
      legend={legend}
      tooltip={tooltip}
      animate={animate}
      donutRatio={donutRatio}
      {...rest}
    />
  );
}

export interface SparklineProps {
  values: ListInput<number>;
  color?: string;
  darkColor?: string;
  height?: number;
  area?: boolean;
  smooth?: boolean;
  animate?: boolean;
}

/** Compact edge-to-edge inline Sparkline for KPI cards (zero axes or chrome). */
export function Sparkline({
  values,
  color = "#6366f1",
  darkColor = "#818cf8",
  height = 38,
  area = true,
  smooth = true,
  animate = true,
}: SparklineProps) {
  return (
    <Chart
      chartType="sparkline"
      style={{ height }}
      smooth={smooth}
      grid={false}
      axes={false}
      legend={false}
      tooltip={false}
      animate={animate}
      series={[{ label: "Trend", values, color, darkColor, area, strokeWidth: 2 }]}
    />
  );
}
