import {
  Button,
  Column,
  Container,
  Row,
  ScrollArea,
  Show,
  Spacer,
  Text,
  batch,
  useTheme,
  useUiState,
} from "@draki/core";
import { KitInput } from "@draki/gpui-kit";
import {
  PiArrowCounterClockwise,
  PiBookmarkSimple,
  PiLightning,
  PiMagnifyingGlass,
  PiMinus,
  PiMoon,
  PiPlus,
  PiSun,
} from "react-icons/pi";
import { geist, geistMono } from "./fonts";
import { actions, model } from "./.draki/page.gen";

const STEP_PILL_CLS =
  "px-3 py-1 rounded-full text-xs font-semibold bg-[#f4f3ef] text-[#52525b] border border-[#e4e2dc] hover:bg-[#e9e7e0] dark:bg-[#1a1c24] dark:text-[#a1a1aa] dark:border-white/10 dark:hover:bg-[#232632] data-[active]:bg-[#e85d3f] data-[active]:text-white data-[active]:border-[#e85d3f] dark:data-[active]:bg-[#e85d3f] dark:data-[active]:text-white dark:data-[active]:border-[#e85d3f]";

const FILTER_TAB_CLS =
  "px-3 py-1 rounded-lg text-xs font-medium bg-transparent text-[#52525b] hover:bg-black/5 dark:text-[#a1a1aa] dark:hover:bg-white/6 data-[active]:bg-[#18181b] data-[active]:text-white dark:data-[active]:bg-white/14 dark:data-[active]:text-white";

export default function GpuiWasmCounterPage() {
  const theme = useTheme();
  const [draftNote, setDraftNote] = useUiState("", "draftNote");
  const [searchQuery, setSearchQuery] = useUiState("", "searchQuery");
  const [category, setCategory] = useUiState<"all" | "step" | "snapshot">(
    "all",
    "category",
  );

  const trimmedQuery = searchQuery.trim();
  const visibleEntries = model.entries.filter((entry) => {
    const matchesSearch = trimmedQuery.isEmpty().or(entry.containsCi(trimmedQuery));
    const matchesCategory = category
      .eq("all")
      .or(category.eq("step").and(entry.containsCi("[step]")))
      .or(category.eq("snapshot").and(entry.containsCi("[snapshot]")));
    return matchesSearch.and(matchesCategory);
  });

  const signLabel = model.count
    .gt(0)
    .select("Positive", model.count.lt(0).select("Negative", "Zero"));

  return (
    <Container
      class="w-full h-full bg-[#f7f6f2] dark:bg-[#0d0e12] text-[#141418] dark:text-[#f4f4f6] p-5"
    >
      <Column class="w-full h-full gap-4">
        {/* Top Bar */}
        <Container class="w-full px-4 py-3 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
          <Row class="w-full items-center gap-3">
            <Container class="px-2.5 py-1 rounded-lg bg-[#e85d3f]/12 border border-[#e85d3f]/30">
              <Row class="items-center gap-1.5">
                <PiLightning className="size-3.5 text-[#e85d3f]" />
                <Text
                  style={{ fontFamily: geistMono }}
                  class="text-[11px] font-semibold text-[#c84326] dark:text-[#ff8367]"
                >
                  GPUI 0.3 WASM
                </Text>
              </Row>
            </Container>
            <Column class="gap-0">
              <Text style={{ fontFamily: geist }} class="text-sm font-bold text-[#141418] dark:text-white">
                Reactive State & draki_ops Workbench
              </Text>
              <Text style={{ fontFamily: geistMono }} class="text-[11px] text-[#71717a] dark:text-[#8e92a2]">
                {model.last_event}
              </Text>
            </Column>
            <Spacer />
            <Button
              onClick={theme.toggle}
              class="px-3 py-1.5 rounded-full bg-[#f4f3ef] hover:bg-[#eae8e1] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
            >
              <Row class="items-center gap-1.5">
                <Show
                  when={theme.isDark}
                  fallback={<PiMoon className="size-3.5 text-[#52525b]" />}
                >
                  <PiSun className="size-3.5 text-[#fbbf24]" />
                </Show>
                <Show
                  when={theme.isDark}
                  fallback={
                    <Text style={{ fontFamily: geist }} class="text-xs font-medium text-[#141418] dark:text-[#f4f4f6]">
                      Dark
                    </Text>
                  }
                >
                  <Text style={{ fontFamily: geist }} class="text-xs font-medium text-[#141418] dark:text-[#f4f4f6]">
                    Light
                  </Text>
                </Show>
              </Row>
            </Button>
          </Row>
        </Container>

        {/* Main 2-Column Stage */}
        <Row class="w-full h-full gap-3.5">
          {/* Left: Counter + Step + Snapshot Composer */}
          <Column style={{ width: 380 }} class="h-full gap-3">
            <Container class="w-full p-4 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
              <Column class="w-full gap-3">
                <Row class="w-full items-center">
                  <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                    RUST CONTRACT STATE
                  </Text>
                  <Spacer />
                  <Container class="px-2 py-0.5 rounded-full bg-[#10b981]/12 border border-[#10b981]/30">
                    <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#059669] dark:text-[#34d399]">
                      {signLabel}
                    </Text>
                  </Container>
                </Row>

                {/* Big Counter Display */}
                <Container class="w-full py-3 px-4 rounded-xl bg-[#f7f6f2] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/6">
                  <Column class="w-full items-center gap-0.5">
                    <Text
                      style={{ fontFamily: geistMono }}
                      class="text-[40px] font-bold text-[#141418] dark:text-white"
                    >
                      {model.count}
                    </Text>
                    <Text style={{ fontFamily: geistMono }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
                      Step ±{model.step} · {model.operations} dispatches
                    </Text>
                  </Column>
                </Container>

                {/* Primary Stepper Buttons */}
                <Row class="w-full gap-2.5">
                  <Button
                    onClick={actions.decrement}
                    class="w-full py-2.5 px-3 rounded-xl bg-[#f4f3ef] hover:bg-[#e9e7e0] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
                  >
                    <Row class="w-full items-center gap-1.5">
                      <Spacer />
                      <PiMinus className="size-4 text-[#141418] dark:text-white" />
                      <Text style={{ fontFamily: geistMono }} class="text-xs font-semibold text-[#141418] dark:text-white">
                        -{model.step}
                      </Text>
                      <Spacer />
                    </Row>
                  </Button>
                  <Button
                    onClick={actions.increment}
                    class="w-full py-2.5 px-3 rounded-xl bg-[#e85d3f] hover:bg-[#d64f32] text-white"
                  >
                    <Row class="w-full items-center gap-1.5">
                      <Spacer />
                      <PiPlus className="size-4 text-white" />
                      <Text style={{ fontFamily: geistMono }} class="text-xs font-semibold text-white">
                        +{model.step}
                      </Text>
                      <Spacer />
                    </Row>
                  </Button>
                  <Button
                    onClick={actions.reset}
                    class="py-2.5 px-3 rounded-xl bg-[#f4f3ef] hover:bg-[#e9e7e0] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
                  >
                    <PiArrowCounterClockwise className="size-4 text-[#52525b] dark:text-[#a1a1aa]" />
                  </Button>
                </Row>

                {/* Step Selector with Tailwind data-[active]: */}
                <Row class="w-full items-center gap-2">
                  <Text style={{ fontFamily: geist }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
                    Step size
                  </Text>
                  <Spacer />
                  <Button
                    data-active={model.step.eq(1)}
                    onClick={actions.setStep(1)}
                    class={STEP_PILL_CLS}
                  >
                    <Text style={{ fontFamily: geistMono }} class="text-xs font-semibold">
                      1
                    </Text>
                  </Button>
                  <Button
                    data-active={model.step.eq(5)}
                    onClick={actions.setStep(5)}
                    class={STEP_PILL_CLS}
                  >
                    <Text style={{ fontFamily: geistMono }} class="text-xs font-semibold">
                      5
                    </Text>
                  </Button>
                  <Button
                    data-active={model.step.eq(10)}
                    onClick={actions.setStep(10)}
                    class={STEP_PILL_CLS}
                  >
                    <Text style={{ fontFamily: geistMono }} class="text-xs font-semibold">
                      10
                    </Text>
                  </Button>
                </Row>
              </Column>
            </Container>

            {/* Atomic batch() Snapshot Card */}
            <Container class="w-full p-4 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
              <Column class="w-full gap-2.5">
                <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                  ATOMIC BATCH() DISPATCH
                </Text>
                <Text style={{ fontFamily: geist }} class="text-xs text-[#52525b] dark:text-[#a1a1aa]">
                  Record a checkpoint into Rust state and clear the TSX useUiState draft in one transaction.
                </Text>
                <Container class="w-full px-3 py-1.5 rounded-xl bg-[#f7f6f2] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/10">
                  <KitInput
                    id="snapshot-note"
                    placeholder="Checkpoint label (optional)..."
                    value={draftNote}
                    onChange={setDraftNote}
                    className="w-full text-xs bg-transparent border-0"
                  />
                </Container>
                <Button
                  onClick={batch(actions.recordNote(draftNote), setDraftNote.clear)}
                  class="w-full py-2.5 px-3 rounded-xl bg-[#18181b] hover:bg-[#27272a] dark:bg-white/12 dark:hover:bg-white/18 text-white"
                >
                  <Row class="w-full items-center gap-2">
                    <Spacer />
                    <PiBookmarkSimple className="size-3.5 text-[#ff8367]" />
                    <Text style={{ fontFamily: geist }} class="text-xs font-semibold text-white">
                      Save Snapshot & Clear Draft
                    </Text>
                    <Spacer />
                  </Row>
                </Button>
              </Column>
            </Container>
          </Column>

          {/* Right: Live draki_ops Filtered Activity Log */}
          <Container class="w-full h-full p-5 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Column class="w-full h-full gap-3">
              <Row class="w-full items-center gap-2">
                <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                  DRAKI_OPS LIVE FILTER
                </Text>
                <Spacer />
                <Container class="px-2.5 py-0.5 rounded-full bg-[#f4f3ef] dark:bg-white/8 border border-[#e4e2dc] dark:border-white/10">
                  <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#52525b] dark:text-[#d4d4d8]">
                    {visibleEntries.len()} / {model.entries.len()}
                  </Text>
                </Container>
              </Row>

              {/* Filter Controls */}
              <Row class="w-full items-center gap-2">
                <Container class="w-full px-3 py-1.5 rounded-xl bg-[#f7f6f2] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/10">
                  <Row class="w-full items-center gap-2">
                    <PiMagnifyingGlass className="size-3.5 text-[#71717a] dark:text-[#8e92a2]" />
                    <KitInput
                      id="log-filter"
                      placeholder="Filter activity via containsCi..."
                      value={searchQuery}
                      onChange={setSearchQuery}
                      className="w-full text-xs bg-transparent border-0"
                    />
                  </Row>
                </Container>
              </Row>

              <Row class="w-full items-center gap-1.5">
                <Button
                  data-active={category.eq("all")}
                  onClick={setCategory("all")}
                  class={FILTER_TAB_CLS}
                >
                  <Text style={{ fontFamily: geist }} class="text-xs font-medium">
                    All
                  </Text>
                </Button>
                <Button
                  data-active={category.eq("step")}
                  onClick={setCategory("step")}
                  class={FILTER_TAB_CLS}
                >
                  <Text style={{ fontFamily: geist }} class="text-xs font-medium">
                    Steps
                  </Text>
                </Button>
                <Button
                  data-active={category.eq("snapshot")}
                  onClick={setCategory("snapshot")}
                  class={FILTER_TAB_CLS}
                >
                  <Text style={{ fontFamily: geist }} class="text-xs font-medium">
                    Snapshots
                  </Text>
                </Button>
              </Row>

              {/* Filtered Entry List */}
              <ScrollArea class="w-full h-full">
                <Column class="w-full gap-2">
                  {visibleEntries.isEmpty().branch(
                    <Container class="w-full p-6 rounded-xl bg-[#f7f6f2] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/6">
                      <Column class="w-full items-center gap-1">
                        <Text style={{ fontFamily: geist }} class="text-xs font-semibold text-[#52525b] dark:text-[#a1a1aa]">
                          No matching entries
                        </Text>
                        <Text style={{ fontFamily: geistMono }} class="text-[11px] text-[#71717a] dark:text-[#71717a]">
                          Try clearing the search query or switching filters.
                        </Text>
                      </Column>
                    </Container>,
                    visibleEntries.each((item) => (
                      <Container class="w-full px-3.5 py-2.5 rounded-xl bg-[#f7f6f2] dark:bg-[#11131a] border border-[#e4e2dc] dark:border-white/6">
                        <Text
                          style={{ fontFamily: geistMono }}
                          class="text-xs text-[#27272a] dark:text-[#e4e4e7]"
                        >
                          {item}
                        </Text>
                      </Container>
                    )),
                  )}
                </Column>
              </ScrollArea>
            </Column>
          </Container>
        </Row>
      </Column>
    </Container>
  );
}
