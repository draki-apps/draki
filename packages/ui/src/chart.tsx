/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Row,
  Spacer,
  type BoolInput,
  type DrakiChild,
  type NumInput,
  type StrInput,
} from "@draki/core";
import {
  AreaChart,
  BarChart,
  Chart,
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
  type BaseChartComponentProps,
  type ChartAxisDef,
  type ChartCurveMode,
  type ChartLegendPosition,
  type ChartProps,
  type ChartReferenceBandDef,
  type ChartReferenceLineDef,
  type ChartSeriesDef,
  type ChartStackingMode,
  type ChartValueFormat,
  type RadialChartProps,
  type SparklineProps,
} from "@draki/chart";
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "./card.tsx";
import { cn } from "./utils.ts";

export {
  AreaChart,
  BarChart,
  Chart,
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
  type BaseChartComponentProps,
  type ChartAxisDef,
  type ChartCurveMode,
  type ChartLegendPosition,
  type ChartProps,
  type ChartReferenceBandDef,
  type ChartReferenceLineDef,
  type ChartSeriesDef,
  type ChartStackingMode,
  type ChartValueFormat,
  type RadialChartProps,
  type SparklineProps,
};

/** Backwards-compatible alias for `@draki/chart`'s `BaseChartComponentProps`. */
export type ShadcnChartProps = BaseChartComponentProps;

export interface ChartCardProps {
  title: StrInput;
  description?: StrInput;
  badge?: DrakiChild;
  footer?: DrakiChild;
  className?: string;
  class?: string;
  children?: DrakiChild;
  [key: `data-${string}`]: BoolInput | StrInput | NumInput | undefined;
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

/** Shadcn-style Card wrapper specifically structured for native data visualizations. */
export function ChartCard({
  title,
  description,
  badge,
  footer,
  className,
  class: klass,
  children,
  ...rest
}: ChartCardProps) {
  return (
    <Card {...rest} className={cn("w-full", className, klass)}>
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
