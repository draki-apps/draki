import {
  Column,
  Container,
  Lottie,
  Row,
  ScrollArea,
  Show,
  Text,
  localLottie,
  useUiState,
} from "@draki/core";
import { Collapsible, Motion, MotionGroup } from "@draki/motion";
import { KitButton, KitCard, KitCardContent, KitCardHeader, KitCardTitle } from "@draki/gpui-kit";
import { FiLoader, FiPlay, FiZap } from "react-icons/fi";
import { mono, sans } from "../fonts";

const pulseLoader = localLottie("../../../markdown-editor/assets/pulse-loader.json");

export default function MotionPage() {
  const [shifted, setShifted] = useUiState(false, "shifted");
  const [accordionOpen, setAccordionOpen] = useUiState(false, "accordionOpen");
  const [showStagger, setShowStagger] = useUiState(true, "showStagger");
  const [taps, setTaps] = useUiState(0, "taps");

  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-6 gap-5">
        <Row class="gap-2 items-center">
          <FiZap className="size-5 text-amber-500" />
          <Text
            data-testid="motion-heading"
            style={{ fontFamily: sans }}
            class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
          >
            Motion, Spring Physics &amp; Media
          </Text>
        </Row>

        <Row class="w-full gap-4">
          <KitCard className="w-full">
            <KitCardHeader>
              <KitCardTitle>State-Driven Spring Transition</KitCardTitle>
            </KitCardHeader>
            <KitCardContent>
              <Row class="gap-3 items-center">
                <KitButton variant="primary" data-testid="motion-spring-btn" onClick={setShifted.toggle}>
                  Toggle Spring
                </KitButton>
                <Text
                  data-testid="motion-spring-state"
                  style={{ fontFamily: mono }}
                  class="text-xs text-zinc-600 dark:text-zinc-300"
                >
                  {shifted.select("shifted:on", "shifted:off")}
                </Text>
              </Row>
              <Motion
                initial={{ x: 0, scale: 1 }}
                animate={{ x: 140, scale: 1.08 }}
                when={shifted}
                transition={{ type: "spring", stiffness: 280, damping: 18, mass: 1 }}
              >
                <Container
                  data-testid="motion-spring-box"
                  class="px-4 py-2.5 rounded-lg bg-blue-100 dark:bg-blue-950 border border-blue-300 dark:border-blue-700"
                >
                  <Text style={{ fontFamily: mono }} class="text-xs font-semibold text-blue-700 dark:text-blue-300">
                    Spring Target
                  </Text>
                </Container>
              </Motion>
            </KitCardContent>
          </KitCard>

          <KitCard className="w-full">
            <KitCardHeader>
              <KitCardTitle>Gestures, CSS Spin &amp; Lottie</KitCardTitle>
            </KitCardHeader>
            <KitCardContent>
              <Column class="w-full gap-3">
                <Row class="gap-3 items-center">
                  <Motion
                    whileHover={{ scale: 1.06, y: -2 }}
                    whileTap={{ scale: 0.94 }}
                    transition={{ type: "spring", stiffness: 380, damping: 20 }}
                  >
                    <KitButton variant="primary" data-testid="motion-gesture-btn" onClick={setTaps.inc()}>
                      Tap Spring
                    </KitButton>
                  </Motion>
                  <Text
                    data-testid="motion-gesture-count"
                    style={{ fontFamily: mono }}
                    class="text-xs font-semibold text-indigo-700 dark:text-indigo-300"
                  >
                    Taps: {taps}
                  </Text>
                </Row>
                <Row class="gap-3 items-center">
                  <FiLoader className="size-4 text-blue-600 animate-spin" />
                  <Container data-testid="motion-lottie" class="w-9 h-9 shrink-0">
                    <Lottie src={pulseLoader} style={{ width: 36, height: 36 }} loop playing />
                  </Container>
                </Row>
              </Column>
            </KitCardContent>
          </KitCard>
        </Row>

        <KitCard className="w-full">
          <KitCardHeader>
            <KitCardTitle>Collapsible Vertical Accordion</KitCardTitle>
          </KitCardHeader>
          <KitCardContent>
            <KitButton
              variant="glass"
              data-testid="motion-accordion-btn"
              onClick={setAccordionOpen.toggle}
            >
              Toggle Accordion
            </KitButton>
            <Collapsible
              axis="y"
              open={accordionOpen}
              closedSize={0}
              openSize={88}
            >
              <Container
                data-testid="motion-accordion-body"
                class="w-full p-4 rounded-lg bg-emerald-50 dark:bg-emerald-950 border border-emerald-200 dark:border-emerald-800"
              >
                <Text class="text-sm text-emerald-800 dark:text-emerald-200">
                  Smoothly clipped spring height expansion inside Collapsible.
                </Text>
              </Container>
            </Collapsible>
          </KitCardContent>
        </KitCard>

        <KitCard className="w-full">
          <KitCardHeader>
            <Row class="w-full items-center gap-3">
              <KitCardTitle>Stagger Choreography (MotionGroup)</KitCardTitle>
              <KitButton variant="subtle" size="sm" data-testid="motion-stagger-btn" onClick={setShowStagger.toggle}>
                <Row class="gap-1 items-center">
                  <FiPlay className="size-3" />
                  <Text class="text-xs">Toggle Stagger</Text>
                </Row>
              </KitButton>
            </Row>
          </KitCardHeader>
          <KitCardContent>
            <Show when={showStagger}>
              <MotionGroup stagger={0.07} delayChildren={0.03}>
                <Row class="w-full gap-3">
                  <Motion initial={{ y: 12, scale: 0.94 }} animate={{ y: 0, scale: 1 }}>
                    <Container data-testid="motion-stagger-card" class="px-4 py-3 rounded-lg bg-blue-100 dark:bg-blue-950">
                      <Text style={{ fontFamily: mono }} class="text-xs font-bold text-blue-700 dark:text-blue-300">
                        Step #1
                      </Text>
                    </Container>
                  </Motion>
                  <Motion initial={{ y: 12, scale: 0.94 }} animate={{ y: 0, scale: 1 }}>
                    <Container data-testid="motion-stagger-card" class="px-4 py-3 rounded-lg bg-emerald-100 dark:bg-emerald-950">
                      <Text style={{ fontFamily: mono }} class="text-xs font-bold text-emerald-700 dark:text-emerald-300">
                        Step #2
                      </Text>
                    </Container>
                  </Motion>
                  <Motion initial={{ y: 12, scale: 0.94 }} animate={{ y: 0, scale: 1 }}>
                    <Container data-testid="motion-stagger-card" class="px-4 py-3 rounded-lg bg-amber-100 dark:bg-amber-950">
                      <Text style={{ fontFamily: mono }} class="text-xs font-bold text-amber-700 dark:text-amber-300">
                        Step #3
                      </Text>
                    </Container>
                  </Motion>
                </Row>
              </MotionGroup>
            </Show>
          </KitCardContent>
        </KitCard>
      </Column>
    </ScrollArea>
  );
}
