import { BarChart, DonutChart, LineChart } from "@draki/chart";
import { Column, Row, ScrollArea, Show, Text, useUiState } from "@draki/core";
import { KitButton, KitChartCard } from "@draki/gpui-kit";
import { mono, sans } from "../fonts";

export default function ChartsPage() {
  const [altDataset, setAltDataset] = useUiState(false, "altDataset");

  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-6 gap-5">
        <Row class="w-full items-center gap-3 flex-wrap">
          <Text
            data-testid="charts-heading"
            style={{ fontFamily: sans }}
            class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
          >
            Native GPU Charts
          </Text>
          <KitButton
            variant="glass"
            size="sm"
            data-testid="chart-toggle-btn"
            onClick={setAltDataset.toggle}
          >
            Toggle Dataset
          </KitButton>
          <Text
            data-testid="chart-dataset-label"
            style={{ fontFamily: mono }}
            class="text-xs text-zinc-600 dark:text-zinc-300"
          >
            {altDataset.select("Dataset B", "Dataset A")}
          </Text>
        </Row>

        <Row class="w-full gap-4">
          <KitChartCard
            title="Frame Throughput (FPS)"
            description="Smooth multi-series canvas LineChart"
            className="flex-1 min-w-0"
          >
            <Show
              when={altDataset}
              fallback={
                <LineChart
                  data-testid="chart-line"
                  height={220}
                  labels={["Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]}
                  series={[
                    { label: "Iced", values: [58, 60, 59, 60, 60, 60], color: "#3b82f6" },
                    { label: "GPUI", values: [55, 58, 60, 59, 60, 60], color: "#10b981" },
                  ]}
                  smooth
                  grid
                  legend
                />
              }
            >
              <LineChart
                data-testid="chart-line"
                height={220}
                labels={["Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]}
                series={[
                  { label: "Iced", values: [42, 48, 52, 56, 59, 60], color: "#8b5cf6" },
                  { label: "GPUI", values: [45, 50, 54, 58, 60, 60], color: "#f59e0b" },
                ]}
                smooth
                grid
                legend
              />
            </Show>
          </KitChartCard>

          <KitChartCard
            title="Build Latency (ms)"
            description="Grouped BarChart with rounded bars"
            className="flex-1 min-w-0"
          >
            <BarChart
              data-testid="chart-bar"
              height={220}
              labels={["Core", "Iced", "GPUI", "MDX"]}
              series={[
                { label: "Codegen", values: [18, 34, 41, 29], color: "#0ea5e9" },
              ]}
              grid
              legend
            />
          </KitChartCard>
        </Row>

        <KitChartCard
          title="Subsystem Share"
          description="DonutChart distribution"
          className="w-full"
        >
          <DonutChart
            data-testid="chart-donut"
            height={220}
            labels={["Layout", "Style", "Motion", "MDX"]}
            series={[
              { label: "Share", values: [35, 30, 20, 15], color: "#3b82f6" },
            ]}
            legend
          />
        </KitChartCard>
      </Column>
    </ScrollArea>
  );
}
