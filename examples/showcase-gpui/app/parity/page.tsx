import { LineChart } from "@draki/chart";
import {
  Column,
  Container,
  MouseArea,
  Row,
  ScrollArea,
  Show,
  Spacer,
  Stack,
  Text,
  useUiState,
} from "@draki/core";
import { KitButton, KitCard, KitCardContent, KitCardHeader, KitCardTitle } from "@draki/gpui-kit";
import { VirtualList, useVirtualizer } from "@draki/virtual";
import { mono, sans } from "../fonts";
import { actions, model } from "./.draki/page.gen";

export default function ParityPage() {
  const virt = useVirtualizer({
    id: "parity-vlist",
    count: model.rows.len(),
    estimateSize: 36,
    overscan: 0,
    initialOffset: 360,
    viewportSize: 144,
  });
  const [chartParentClicks, setChartParentClicks] = useUiState(0, "chartParentClicks");
  const [chartPointClicks] = useUiState(0, "chartPointClicks");
  const [overlayPrimary, setOverlayPrimary] = useUiState(false, "overlayPrimary");

  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-4 gap-3">
        <Text
          data-testid="parity-heading"
          style={{ fontFamily: sans }}
          class="text-xl font-bold text-zinc-950 dark:text-zinc-50"
        >
          Cross-Engine Widget &amp; Layout Parity
        </Text>

        {/* 1. Virtualizer initialOffset > 0 survives Frame 1 -> Frame 2+ */}
        <KitCard className="w-full">
          <KitCardHeader className="p-3.5 pb-2">
            <Row class="w-full items-center gap-3 flex-wrap">
              <KitCardTitle className="text-sm">VirtualList Initial Scroll Offset</KitCardTitle>
              <KitButton
                variant="glass"
                size="sm"
                data-testid="parity-frame-advance-btn"
                onClick={actions.advanceFrame}
              >
                Advance Frame
              </KitButton>
              <Text
                data-testid="parity-frame-tick"
                style={{ fontFamily: mono }}
                class="text-xs font-semibold text-blue-700 dark:text-blue-400"
              >
                Frame tick: {model.frame_tick}
              </Text>
              <Text
                data-testid="parity-vlist-offset"
                style={{ fontFamily: mono }}
                class="text-xs font-semibold text-emerald-700 dark:text-emerald-400"
              >
                Offset: {virt.scrollOffset}
              </Text>
            </Row>
          </KitCardHeader>
          <KitCardContent className="px-3.5 pb-3.5">
            <Container class="w-full rounded-lg border border-zinc-200 dark:border-zinc-800">
              <VirtualList
                id="parity-vlist"
                virtualizer={virt}
                items={model.rows}
                height={144}
              >
                {(row) => (
                  <Container
                    style={{ height: 36 }}
                    class="w-full px-3 py-2 border-b border-zinc-200 dark:border-zinc-800"
                  >
                    <Text
                      data-testid="parity-vlist-row"
                      style={{ fontFamily: mono }}
                      class="text-xs text-zinc-800 dark:text-zinc-100"
                    >
                      {row}
                    </Text>
                  </Container>
                )}
              </VirtualList>
            </Container>
          </KitCardContent>
        </KitCard>

        {/* 2. Chart empty-space click propagates to parent + 3. Stack Show fallback */}
        <Row class="w-full gap-3">
          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <Row class="w-full items-center gap-3 flex-wrap">
                <KitCardTitle className="text-sm">Chart Empty-Space Click Bubble</KitCardTitle>
                <Text
                  data-testid="parity-chart-parent-clicks"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-indigo-700 dark:text-indigo-400"
                >
                  Parent clicks: {chartParentClicks}
                </Text>
                <Text
                  data-testid="parity-chart-point-clicks"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-zinc-600 dark:text-zinc-300"
                >
                  Point clicks: {chartPointClicks}
                </Text>
              </Row>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5">
              <MouseArea onClick={setChartParentClicks.inc()}>
                <Container class="w-full p-2 rounded-lg border border-zinc-200 dark:border-zinc-800">
                  <LineChart
                    data-testid="parity-chart"
                    height={120}
                    labels={["Start", "End"]}
                    series={[{ label: "Ops", values: [20, 20], color: "#3b82f6" }]}
                    tooltip={false}
                    legend={false}
                  />
                </Container>
              </MouseArea>
            </KitCardContent>
          </KitCard>

          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <Row class="w-full items-center gap-3 flex-wrap">
                <KitCardTitle className="text-sm">Stack Overlay Show Fallback</KitCardTitle>
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="parity-stack-toggle-btn"
                  onClick={setOverlayPrimary.toggle}
                >
                  Toggle Arm
                </KitButton>
              </Row>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5">
              <Container class="w-full h-24 rounded-lg border border-zinc-200 dark:border-zinc-800">
                <Stack data-testid="parity-stack" class="w-full h-full">
                <Container
                  data-testid="parity-stack-base"
                  class="w-full h-full p-3 bg-zinc-100 dark:bg-zinc-900"
                >
                  <Text class="text-xs text-zinc-500 dark:text-zinc-400">
                    Base stack canvas
                  </Text>
                </Container>
                <Show
                  when={overlayPrimary}
                  fallback={
                    <Container
                      data-testid="parity-stack-fallback"
                      class="w-full h-full p-3"
                    >
                      <Row class="w-full h-full items-center">
                        <Spacer />
                        <Text
                          data-testid="parity-stack-arm"
                          style={{ fontFamily: mono }}
                          class="text-xs font-semibold text-amber-700 dark:text-amber-400"
                        >
                          Overlay: fallback
                        </Text>
                      </Row>
                    </Container>
                  }
                >
                  <Container
                    data-testid="parity-stack-primary"
                    class="w-full h-full p-3"
                  >
                    <Row class="w-full h-full items-center">
                      <Spacer />
                      <Text
                        data-testid="parity-stack-arm"
                        style={{ fontFamily: mono }}
                        class="text-xs font-semibold text-emerald-700 dark:text-emerald-400"
                      >
                        Overlay: primary
                      </Text>
                    </Row>
                  </Container>
                </Show>
                </Stack>
              </Container>
            </KitCardContent>
          </KitCard>
        </Row>
      </Column>
    </ScrollArea>
  );
}
