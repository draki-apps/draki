import { LineChart } from "@draki/chart";
import {
  Button as CoreButton,
  Column,
  Container,
  Input,
  Motion,
  MouseArea,
  Row,
  ScrollArea,
  Show,
  Slider,
  Spacer,
  Stack,
  Text,
  focusNext,
  useShortcut,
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

  // Wave 2 parity fixtures: P0-02 fractions/flex, P0-05 disabled focus skip, P0-07 multi-child Button, P0-08 unmountOnExit Motion
  const [formLocked, setFormLocked] = useUiState(true, "formLocked");
  const [firstInput, setFirstInput] = useUiState("A", "firstInput");
  const [lockedInput, setLockedInput] = useUiState("LOCKED", "lockedInput");
  const [thirdInput, setThirdInput] = useUiState("", "thirdInput");
  const [lockedSlider, setLockedSlider] = useUiState(40, "lockedSlider");
  const [multiBtnClicks, setMultiBtnClicks] = useUiState(0, "multiBtnClicks");
  const [bannerOpen, setBannerOpen] = useUiState(false, "bannerOpen");
  const [hiddenMotionInput, setHiddenMotionInput] = useUiState("HIDDEN", "hiddenMotionInput");

  useShortcut("tab", focusNext(), { allowInInput: true });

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

        {/* 4. Wave 2: Disabled Form Controls & Tab Focus Skip (P0-05) + Multi-Child Button Alignment (P0-07) */}
        <Row class="w-full gap-3">
          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <Row class="w-full items-center gap-3 flex-wrap">
                <KitCardTitle className="text-sm">Disabled Form Controls &amp; Tab Focus</KitCardTitle>
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="parity-lock-toggle-btn"
                  onClick={setFormLocked.toggle}
                >
                  Toggle Lock
                </KitButton>
                <Text
                  data-testid="parity-lock-status"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-amber-700 dark:text-amber-400"
                >
                  {formLocked.select("Locked", "Unlocked")}
                </Text>
                <Text
                  data-testid="parity-inputs-summary"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-blue-700 dark:text-blue-400"
                >
                  {firstInput} / {lockedInput} / {thirdInput}
                </Text>
              </Row>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5">
              <Column class="w-full gap-2">
                <Input
                  id="parity-input-first"
                  data-testid="parity-input-first"
                  placeholder="First enabled"
                  value={firstInput}
                  onChange={setFirstInput}
                  class="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs text-zinc-900 dark:text-zinc-100"
                />
                <Input
                  id="parity-input-locked"
                  data-testid="parity-input-locked"
                  placeholder="Middle locked"
                  value={lockedInput}
                  disabled={formLocked}
                  onChange={setLockedInput}
                  class="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs text-zinc-900 dark:text-zinc-100"
                />
                <Input
                  id="parity-input-third"
                  data-testid="parity-input-third"
                  placeholder="Third enabled"
                  value={thirdInput}
                  onChange={setThirdInput}
                  class="w-full px-2.5 py-1.5 rounded-md border border-zinc-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-xs text-zinc-900 dark:text-zinc-100"
                />
                <Row class="w-full items-center gap-3 pt-1">
                  <Slider
                    data-testid="parity-locked-slider"
                    min={0}
                    max={100}
                    value={lockedSlider}
                    disabled={formLocked}
                    onChange={setLockedSlider}
                    class="flex-1"
                  />
                  <Text
                    data-testid="parity-locked-slider-val"
                    style={{ fontFamily: mono }}
                    class="text-xs font-semibold text-zinc-700 dark:text-zinc-300"
                  >
                    Slider: {lockedSlider}
                  </Text>
                </Row>
              </Column>
            </KitCardContent>
          </KitCard>

          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <Row class="w-full items-center gap-3 flex-wrap">
                <KitCardTitle className="text-sm">Button Multi-Child &amp; Motion Unmount</KitCardTitle>
                <Text
                  data-testid="parity-btn-clicks"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-emerald-700 dark:text-emerald-400"
                >
                  Clicks: {multiBtnClicks}
                </Text>
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="parity-banner-toggle-btn"
                  onClick={setBannerOpen.toggle}
                >
                  Toggle Banner
                </KitButton>
              </Row>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5">
              <Column class="w-full gap-4">
                <CoreButton
                  data-testid="parity-multichild-btn"
                  onClick={setMultiBtnClicks.inc()}
                  class="w-full px-3 py-2 rounded-md bg-blue-600 text-white"
                >
                  <Text
                    data-testid="parity-btn-icon"
                    style={{ fontFamily: mono }}
                    class="text-xs font-bold text-white"
                  >
                    [+]
                  </Text>
                  <Text
                    data-testid="parity-btn-label"
                    style={{ fontFamily: sans }}
                    class="text-xs font-semibold text-white"
                  >
                    Deploy Wave 2
                  </Text>
                </CoreButton>

                <Container
                  data-testid="parity-motion-anchor-top"
                  style={{ height: 24 }}
                  class="w-full px-2.5 py-1 rounded bg-zinc-100 dark:bg-zinc-900 border border-zinc-200 dark:border-zinc-800"
                >
                  <Text style={{ fontFamily: mono }} class="text-[11px] text-zinc-600 dark:text-zinc-300">
                    Anchor Top
                  </Text>
                </Container>

                <Motion
                  when={bannerOpen}
                  unmountOnExit
                  initial={{ opacity: 0, height: 0 }}
                  animate={{ opacity: 1, height: 44 }}
                  exit={{ opacity: 0, height: 0 }}
                  transition={{ duration: 0.08 }}
                >
                  <Container
                    data-testid="parity-unmount-banner"
                    style={{ height: 44 }}
                    class="w-full px-2.5 py-1.5 rounded bg-emerald-50 dark:bg-emerald-950 border border-emerald-300 dark:border-emerald-800"
                  >
                    <Input
                      id="parity-motion-input"
                      data-testid="parity-motion-input"
                      value={hiddenMotionInput}
                      onChange={setHiddenMotionInput}
                      class="w-full px-2 py-1 rounded border border-emerald-400 dark:border-emerald-700 bg-white dark:bg-zinc-900 text-xs text-zinc-900 dark:text-zinc-100"
                    />
                  </Container>
                </Motion>

                <Container
                  data-testid="parity-motion-anchor-bottom"
                  style={{ height: 24 }}
                  class="w-full px-2.5 py-1 rounded bg-zinc-100 dark:bg-zinc-900 border border-zinc-200 dark:border-zinc-800"
                >
                  <Text style={{ fontFamily: mono }} class="text-[11px] text-zinc-600 dark:text-zinc-300">
                    Anchor Bottom · {hiddenMotionInput}
                  </Text>
                </Container>
              </Column>
            </KitCardContent>
          </KitCard>
        </Row>

        {/* 5. Wave 2: Fractional & Main-Axis Flex Sizing Parity (P0-02) */}
        <KitCard className="w-full">
          <KitCardHeader className="p-3.5 pb-2">
            <KitCardTitle className="text-sm">Axis Flex &amp; Fractional Sizing Parity</KitCardTitle>
          </KitCardHeader>
          <KitCardContent className="px-3.5 pb-3.5">
            <Row class="w-full gap-3">
              <Column class="flex-1 min-w-0 gap-2">
                <Container
                  data-testid="parity-cross-full"
                  style={{ height: 24 }}
                  class="w-full px-2 py-1 rounded bg-zinc-200 dark:bg-zinc-800"
                >
                  <Text style={{ fontFamily: mono }} class="text-[11px] text-zinc-700 dark:text-zinc-200">
                    Column w-full (100%)
                  </Text>
                </Container>
                <Container
                  data-testid="parity-cross-half"
                  style={{ height: 24 }}
                  class="w-1/2 px-2 py-1 rounded bg-blue-600"
                >
                  <Text style={{ fontFamily: mono }} class="text-[11px] text-white">
                    Column w-1/2 (50%)
                  </Text>
                </Container>
                <Row data-testid="parity-main-half-row" class="w-full">
                  <Container
                    data-testid="parity-main-half"
                    style={{ height: 24 }}
                    class="w-1/2 px-2 py-1 rounded bg-indigo-600"
                  >
                    <Text style={{ fontFamily: mono }} class="text-[11px] text-white">
                      Row solitary w-1/2 (50%)
                    </Text>
                  </Container>
                </Row>
              </Column>

              <Container
                style={{ width: 200, height: 112 }}
                class="p-2 rounded border border-zinc-200 dark:border-zinc-800 bg-zinc-50 dark:bg-zinc-900"
              >
                <Column class="w-full h-full gap-2">
                  <Text style={{ fontFamily: mono }} class="text-[11px] text-zinc-600 dark:text-zinc-300">
                    Column h=112
                  </Text>
                  <Container
                    data-testid="parity-col-flex1"
                    class="w-full flex-1 px-2 py-1 rounded bg-emerald-600"
                  >
                    <Text style={{ fontFamily: mono }} class="text-[11px] text-white">
                      Column flex-1 fill
                    </Text>
                  </Container>
                </Column>
              </Container>
            </Row>
          </KitCardContent>
        </KitCard>
      </Column>
    </ScrollArea>
  );
}
