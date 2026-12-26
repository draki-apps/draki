import {
  twMerge } from "tailwind-merge";
import {
  Show,
  useUiState,
} from "@draki/core";
import { Motion, MotionGroup } from "@draki/motion";
import { Button,
  Column,
  Container,
  Row,
  Text,
} from "@draki/core";
import {
  FiActivity,
  FiArrowDown,
  FiLoader,
  FiPlay,
  FiRepeat,
  FiZap,
} from "react-icons/fi";
import { mono } from "@/app/fonts";
import { Panel } from "@/components/ui/panel";

export default function MotionPlaygroundPage() {
  const [shifted, setShifted] = useUiState(false, "shifted");
  const [popped, setPopped] = useUiState(false, "popped");
  const [showStagger, setShowStagger] = useUiState(true, "showStagger");
  const [taps, setTaps] = useUiState(0, "taps");

  return (
    <Column class="gap-4 w-full">
      <Motion
        initial={{ y: 14, scale: 0.98 }}
        animate={{ y: 0, scale: 1 }}
        transition={{ duration: 0.4, ease: [0.22, 1, 0.36, 1] }}
      >
        <Panel tone="neutral" className="p-5 w-full">
          <Row class="gap-2 items-center">
            <FiZap className="size-5 text-amber-500 dark:text-amber-400" />
            <Text class="text-xl font-bold text-neutral-900 dark:text-white transition-colors duration-200">
              Motion &amp; Animation Playground
            </Text>
          </Row>
          <Text
            class={twMerge(
              mono.className,
              "text-xs text-neutral-600 dark:text-neutral-400",
            )}
          >
            Route: /motion — baked cubic-bezier, RK4 spring physics, multi-keyframes &amp; compile-time stagger
          </Text>
        </Panel>
      </Motion>

      {/* 1. State-driven Bezier vs Spring */}
      <Panel tone="neutral" className="p-4 w-full">
        <Text class="text-sm font-bold text-neutral-900 dark:text-white">
          1. State-Driven Transitions (Cubic-Bezier vs Spring Physics)
        </Text>
        <Row class="gap-3 items-center">
          <Button
            class="px-3 py-2 rounded-md bg-blue-600 hover:bg-blue-500 active:bg-blue-700 text-white text-xs font-semibold"
            onClick={setShifted.toggle}
          >
            Toggle Cubic-Bezier (0.8s)
          </Button>
          <Motion
            initial={{ x: 0, scale: 1 }}
            animate={{ x: 160, scale: 1.06 }}
            when={shifted}
            transition={{ duration: 0.8, ease: [0.22, 1, 0.36, 1] }}
          >
            <Container class="px-3 py-2 rounded-md bg-blue-100 border border-blue-300 dark:bg-blue-950 dark:border-blue-700">
              <Text
                style={{ fontFamily: mono }}
                class="text-xs font-semibold text-blue-700 dark:text-blue-300"
              >
                ease: [0.22, 1, 0.36, 1]
              </Text>
            </Container>
          </Motion>
        </Row>

        <Row class="gap-3 items-center">
          <Button
            class="px-3 py-2 rounded-md bg-emerald-600 hover:bg-emerald-500 active:bg-emerald-700 text-white text-xs font-semibold"
            onClick={setPopped.toggle}
          >
            Toggle Spring (Overshoot)
          </Button>
          <Motion
            initial={{ x: 0, scale: 1 }}
            animate={{ x: 160, scale: 1.12 }}
            when={popped}
            transition={{ type: "spring", stiffness: 260, damping: 14, mass: 1 }}
          >
            <Container class="px-3 py-2 rounded-md bg-emerald-100 border border-emerald-300 dark:bg-emerald-950 dark:border-emerald-700">
              <Text
                style={{ fontFamily: mono }}
                class="text-xs font-semibold text-emerald-700 dark:text-emerald-300"
              >
                spring(k=260, d=14)
              </Text>
            </Container>
          </Motion>
        </Row>
      </Panel>

      {/* 2. Keyframes & Gestures */}
      <Row class="gap-4 w-full">
        <Panel tone="elevated" className="p-4 w-full">
          <Text class="text-sm font-bold text-slate-900 dark:text-white">
            2. Multi-Keyframe Tracks
          </Text>
          <Row class="gap-4 items-center">
            <Motion
              animate={{ y: [0, -8, 0, -4, 0], scale: [1, 1.14, 1, 1.06, 1] }}
              transition={{
                duration: 1.4,
                times: [0, 0.25, 0.5, 0.75, 1],
                repeat: Infinity,
                ease: "easeInOut",
              }}
            >
              <Container class="p-3 rounded-lg bg-amber-100 border border-amber-300 dark:bg-amber-950 dark:border-amber-700">
                <FiArrowDown className="size-4 text-amber-700 dark:text-amber-300" />
              </Container>
            </Motion>

            <Motion
              animate={{ x: [0, 10, -10, 5, -5, 0] }}
              transition={{ duration: 1.8, repeat: Infinity, ease: "easeInOut" }}
            >
              <Container class="p-3 rounded-lg bg-indigo-100 border border-indigo-300 dark:bg-indigo-950 dark:border-indigo-700">
                <FiActivity className="size-4 text-indigo-700 dark:text-indigo-300" />
              </Container>
            </Motion>

            <Motion
              initial={{ y: 0 }}
              animate={{ y: -7 }}
              transition={{
                duration: 0.75,
                repeat: Infinity,
                repeatType: "reverse",
                ease: (t) => Math.sin(t * Math.PI * 0.5),
              }}
            >
              <Container class="p-3 rounded-lg bg-blue-100 border border-blue-300 dark:bg-blue-950 dark:border-blue-700">
                <FiRepeat className="size-4 text-blue-700 dark:text-blue-300" />
              </Container>
            </Motion>
          </Row>
          <Text
            style={{ fontFamily: mono }}
            class="text-xs text-slate-600 dark:text-slate-400"
          >
            y/scale keyframes · x wiggle · custom JS ease(t)
          </Text>
        </Panel>

        <Panel tone="elevated" className="p-4 w-full">
          <Text class="text-sm font-bold text-slate-900 dark:text-white">
            3. Gestures &amp; CSS Animations
          </Text>
          <Row class="gap-3 items-center">
            <Motion
              whileHover={{ scale: 1.07, y: -2 }}
              whileTap={{ scale: 0.93 }}
              transition={{ type: "spring", stiffness: 380, damping: 20 }}
            >
              <Button
                class="px-3 py-2 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-semibold"
                onClick={setTaps.inc()}
              >
                Hover / Tap ({taps})
              </Button>
            </Motion>
            <FiLoader className="size-4 text-blue-600 dark:text-blue-400 animate-spin" />
            <Container class="size-3 rounded-full bg-emerald-500 animate-pulse" />
            <Text class="text-xs text-emerald-600 dark:text-emerald-400 animate-pulse">
              Live
            </Text>
          </Row>
          <Text
            style={{ fontFamily: mono }}
            class="text-xs text-slate-600 dark:text-slate-400"
          >
            whileHover/whileTap spring · animate-spin · animate-pulse
          </Text>
        </Panel>
      </Row>

      {/* 4. Compile-time Stagger Choreography */}
      <Panel tone="neutral" className="p-4 w-full">
        <Row class="gap-3 items-center">
          <Text class="text-sm font-bold text-neutral-900 dark:text-white">
            4. Compile-Time Stagger Choreography (staggerChildren: 0.08s)
          </Text>
          <Button
            class="px-3 py-1 rounded-md bg-neutral-200 hover:bg-neutral-300 text-neutral-800 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:text-neutral-200 text-xs font-medium"
            onClick={setShowStagger.toggle}
          >
            <Row class="gap-1 items-center">
              <FiPlay className="size-3" />
              <Show
                when={showStagger}
                fallback={<Text class="text-xs">Play Stagger</Text>}
              >
                <Text class="text-xs">Hide to Replay</Text>
              </Show>
            </Row>
          </Button>
        </Row>

        <Show
          when={showStagger}
          fallback={
            <Text class="text-xs text-neutral-500">
              Click "Play Stagger" to remount cards and watch staggered entrance!
            </Text>
          }
        >
          <MotionGroup stagger={0.08} delayChildren={0.04}>
            <Row class="gap-3 w-full">
              <Motion
                initial={{ y: 16, scale: 0.92 }}
                animate={{ y: 0, scale: 1 }}
                whileHover={{ y: -3, scale: 1.05 }}
                transition={{ type: "spring", stiffness: 300, damping: 20 }}
              >
                <Container class="px-4 py-3 rounded-md bg-blue-100 border border-blue-300 dark:bg-blue-950 dark:border-blue-700">
                  <Text style={{ fontFamily: mono }} class="text-xs font-bold text-blue-700 dark:text-blue-300">
                    #1 · 0.04s
                  </Text>
                </Container>
              </Motion>
              <Motion
                initial={{ y: 16, scale: 0.92 }}
                animate={{ y: 0, scale: 1 }}
                whileHover={{ y: -3, scale: 1.05 }}
                transition={{ type: "spring", stiffness: 300, damping: 20 }}
              >
                <Container class="px-4 py-3 rounded-md bg-emerald-100 border border-emerald-300 dark:bg-emerald-950 dark:border-emerald-700">
                  <Text style={{ fontFamily: mono }} class="text-xs font-bold text-emerald-700 dark:text-emerald-300">
                    #2 · 0.12s
                  </Text>
                </Container>
              </Motion>
              <Motion
                initial={{ y: 16, scale: 0.92 }}
                animate={{ y: 0, scale: 1 }}
                whileHover={{ y: -3, scale: 1.05 }}
                transition={{ type: "spring", stiffness: 300, damping: 20 }}
              >
                <Container class="px-4 py-3 rounded-md bg-amber-100 border border-amber-300 dark:bg-amber-950 dark:border-amber-700">
                  <Text style={{ fontFamily: mono }} class="text-xs font-bold text-amber-700 dark:text-amber-300">
                    #3 · 0.20s
                  </Text>
                </Container>
              </Motion>
              <Motion
                initial={{ y: 16, scale: 0.92 }}
                animate={{ y: 0, scale: 1 }}
                whileHover={{ y: -3, scale: 1.05 }}
                transition={{ type: "spring", stiffness: 300, damping: 20 }}
              >
                <Container class="px-4 py-3 rounded-md bg-indigo-100 border border-indigo-300 dark:bg-indigo-950 dark:border-indigo-700">
                  <Text style={{ fontFamily: mono }} class="text-xs font-bold text-indigo-700 dark:text-indigo-300">
                    #4 · 0.28s
                  </Text>
                </Container>
              </Motion>
              <Motion
                initial={{ y: 16, scale: 0.92 }}
                animate={{ y: 0, scale: 1 }}
                whileHover={{ y: -3, scale: 1.05 }}
                transition={{ type: "spring", stiffness: 300, damping: 20 }}
              >
                <Container class="px-4 py-3 rounded-md bg-red-100 border border-red-300 dark:bg-red-950 dark:border-red-700">
                  <Text style={{ fontFamily: mono }} class="text-xs font-bold text-red-700 dark:text-red-300">
                    #5 · 0.36s
                  </Text>
                </Container>
              </Motion>
            </Row>
          </MotionGroup>
        </Show>
      </Panel>
    </Column>
  );
}
