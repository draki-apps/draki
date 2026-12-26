import {
  AreaChart,
  BarChart,
  DonutChart,
  Sparkline,
  chartFormats,
} from "@draki/chart";
import {
  Button,
  Column,
  Container,
  Row,
  Show,
  Spacer,
  Text,
  useTheme,
  useUiState,
} from "@draki/core";
import { Collapsible, springs } from "@draki/motion";
import {
  PiChartLineUp,
  PiMoon,
  PiPulse,
  PiSidebarSimple,
  PiSun,
} from "react-icons/pi";
import { geist, geistMono } from "./fonts";
import { actions, model } from "./.draki/page.gen";

const PILL_CLS =
  "px-2.5 py-1 rounded-lg text-xs font-semibold bg-transparent text-[#52525b] hover:bg-black/5 dark:text-[#a1a1aa] dark:hover:bg-white/8 data-[active]:bg-[#e85d3f] data-[active]:text-white dark:data-[active]:bg-[#e85d3f] dark:data-[active]:text-white";

export default function GpuiWasmChartsPage() {
  const theme = useTheme();
  const [chartMode, setChartMode] = useUiState<"area" | "bar">("area", "chartMode");
  const [inspectorOpen, setInspectorOpen] = useUiState(true, "inspectorOpen");

  return (
    <Container
      class="w-full h-full bg-[#f7f6f2] dark:bg-[#0d0e12] text-[#141418] dark:text-[#f4f4f6] p-5"
    >
      <Column class="w-full h-full gap-4">
        {/* Header Bar */}
        <Container class="w-full px-4 py-3 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
          <Row class="w-full items-center gap-3">
            <Container class="px-2.5 py-1 rounded-lg bg-[#0ea5e9]/12 border border-[#0ea5e9]/30">
              <Row class="items-center gap-1.5">
                <PiChartLineUp className="size-3.5 text-[#0ea5e9]" />
                <Text
                  style={{ fontFamily: geistMono }}
                  class="text-[11px] font-semibold text-[#0284c7] dark:text-[#38bdf8]"
                >
                  DRAKI-CHART + MOTION
                </Text>
              </Row>
            </Container>
            <Column class="gap-0">
              <Text style={{ fontFamily: geist }} class="text-sm font-bold text-[#141418] dark:text-white">
                GPU Telemetry & Spring Inspector
              </Text>
              <Text style={{ fontFamily: geistMono }} class="text-[11px] text-[#71717a] dark:text-[#8e92a2]">
                {model.selected_point}
              </Text>
            </Column>
            <Spacer />

            {/* Timeframe Switcher */}
            <Container class="p-1 rounded-xl bg-[#f4f3ef] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/8">
              <Row class="items-center gap-1">
                <Button data-active={model.range.eq("7d")} onClick={actions.setRange("7d")} class={PILL_CLS}>
                  <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold">7D</Text>
                </Button>
                <Button data-active={model.range.eq("30d")} onClick={actions.setRange("30d")} class={PILL_CLS}>
                  <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold">30D</Text>
                </Button>
                <Button data-active={model.range.eq("90d")} onClick={actions.setRange("90d")} class={PILL_CLS}>
                  <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold">90D</Text>
                </Button>
              </Row>
            </Container>

            <Button
              onClick={setInspectorOpen.toggle}
              class="px-3 py-1.5 rounded-full bg-[#f4f3ef] hover:bg-[#eae8e1] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
            >
              <Row class="items-center gap-1.5">
                <PiSidebarSimple className="size-3.5 text-[#e85d3f]" />
                <Text style={{ fontFamily: geist }} class="text-xs font-medium text-[#141418] dark:text-[#f4f4f6]">
                  {inspectorOpen.select("Hide Drawer", "Spring Drawer")}
                </Text>
              </Row>
            </Button>

            <Button
              onClick={theme.toggle}
              class="p-2 rounded-full bg-[#f4f3ef] hover:bg-[#eae8e1] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
            >
              <Show
                when={theme.isDark}
                fallback={<PiMoon className="size-3.5 text-[#52525b]" />}
              >
                <PiSun className="size-3.5 text-[#fbbf24]" />
              </Show>
            </Button>
          </Row>
        </Container>

        {/* KPI Metric Strip */}
        <Row class="w-full gap-3">
          <Container class="w-full px-4 py-3 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Row class="w-full items-center">
              <Column class="gap-0.5">
                <Text style={{ fontFamily: geistMono }} class="text-[10px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                  FRAME TIME P95
                </Text>
                <Text style={{ fontFamily: geistMono }} class="text-xl font-bold text-[#141418] dark:text-white">
                  {model.frame_p95}
                </Text>
              </Column>
              <Spacer />
              <Container style={{ width: 96, height: 32 }} class="overflow-hidden">
                <Sparkline
                  values={model.gpui_fps}
                  width={92}
                  height={30}
                  color="#e85d3f"
                  darkColor="#ff785a"
                />
              </Container>
            </Row>
          </Container>

          <Container class="w-full px-4 py-3 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Column class="gap-0.5">
              <Text style={{ fontFamily: geistMono }} class="text-[10px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                GPUI WEBGPU RATE
              </Text>
              <Text style={{ fontFamily: geistMono }} class="text-xl font-bold text-[#059669] dark:text-[#34d399]">
                {model.throughput}
              </Text>
            </Column>
          </Container>

          <Container class="w-full px-4 py-3 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Column class="gap-0.5">
              <Text style={{ fontFamily: geistMono }} class="text-[10px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                HEAP FOOTPRINT
              </Text>
              <Text style={{ fontFamily: geistMono }} class="text-xl font-bold text-[#141418] dark:text-white">
                {model.memory_mb}
              </Text>
            </Column>
          </Container>
        </Row>

        {/* Main Chart Stage + Spring Collapsible Drawer */}
        <Row class="w-full h-full gap-4">
          <Container class="w-full h-full p-5 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Column class="w-full h-full gap-3">
              <Row class="w-full items-center gap-2">
                <Column class="gap-0">
                  <Text style={{ fontFamily: geist }} class="text-sm font-semibold text-[#141418] dark:text-white">
                    Native Frame Throughput (FPS)
                  </Text>
                  <Text style={{ fontFamily: geist }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
                    Hover points for tooltips or click legend badges to isolate series.
                  </Text>
                </Column>
                <Spacer />
                <Button
                  onClick={actions.simulateSpike}
                  class="px-3 py-1 rounded-lg bg-[#e85d3f]/12 hover:bg-[#e85d3f]/20 border border-[#e85d3f]/30"
                >
                  <Row class="items-center gap-1.5">
                    <PiPulse className="size-3.5 text-[#e85d3f]" />
                    <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#c84326] dark:text-[#ff8367]">
                      Pulse Data
                    </Text>
                  </Row>
                </Button>
                <Container class="p-0.5 rounded-lg bg-[#f4f3ef] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/8">
                  <Row class="items-center gap-1">
                    <Button data-active={chartMode.eq("area")} onClick={setChartMode("area")} class={PILL_CLS}>
                      <Text style={{ fontFamily: geist }} class="text-xs font-medium">Area</Text>
                    </Button>
                    <Button data-active={chartMode.eq("bar")} onClick={setChartMode("bar")} class={PILL_CLS}>
                      <Text style={{ fontFamily: geist }} class="text-xs font-medium">Bar</Text>
                    </Button>
                  </Row>
                </Container>
              </Row>

              {chartMode.eq("area").branch(
                <AreaChart
                  height={300}
                  labels={model.labels}
                  legend
                  legendPosition="top"
                  yAxis={{ min: 80, max: 125, format: chartFormats.integer() }}
                  referenceLines={[
                    { value: 120, label: "120 FPS Target", color: "#10b981", dashed: true },
                  ]}
                  onPointClick={actions.selectPoint}
                  series={[
                    {
                      label: "GPUI 0.3",
                      values: model.gpui_fps,
                      color: "#e85d3f",
                      darkColor: "#ff785a",
                      showPoints: true,
                    },
                    {
                      label: "Iced 0.14",
                      values: model.iced_fps,
                      color: "#0ea5e9",
                      darkColor: "#38bdf8",
                      showPoints: true,
                    },
                  ]}
                />,
                <BarChart
                  height={300}
                  labels={model.labels}
                  legend
                  legendPosition="top"
                  yAxis={{ min: 80, max: 125, format: chartFormats.integer() }}
                  onPointClick={actions.selectPoint}
                  series={[
                    {
                      label: "GPUI 0.3",
                      values: model.gpui_fps,
                      color: "#e85d3f",
                      darkColor: "#ff785a",
                    },
                    {
                      label: "Iced 0.14",
                      values: model.iced_fps,
                      color: "#0ea5e9",
                      darkColor: "#38bdf8",
                    },
                  ]}
                />,
              )}
            </Column>
          </Container>

          {/* Analytical Spring Collapsible Side Drawer */}
          <Collapsible
            open={inspectorOpen}
            axis="x"
            openSize={285}
            closedSize={0}
            slideOffset={16}
            transition={springs.drawer}
          >
            <Container
              style={{ width: 285 }}
              class="h-full p-5 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8"
            >
              <Column class="w-full h-full gap-3">
                <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                  ENGINE DISTRIBUTION
                </Text>
                <Text style={{ fontFamily: geist }} class="text-xs text-[#52525b] dark:text-[#a1a1aa]">
                  Rendered with draki-chart DonutChart inside a spring-physics Collapsible panel.
                </Text>
                <DonutChart
                  height={230}
                  labels={model.engine_labels}
                  legend
                  legendPosition="bottom"
                  series={[
                    {
                      label: "Targets",
                      values: model.engine_shares,
                      color: "#e85d3f",
                      darkColor: "#ff785a",
                    },
                  ]}
                />
                <Spacer />
                <Container class="w-full p-3 rounded-xl bg-[#f7f6f2] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/6">
                  <Text style={{ fontFamily: geistMono }} class="text-[11px] text-[#52525b] dark:text-[#a1a1aa]">
                    Zero JS runtime · Pure Rust GPU paths
                  </Text>
                </Container>
              </Column>
            </Container>
          </Collapsible>
        </Row>
      </Column>
    </Container>
  );
}
