import {
  twMerge } from "tailwind-merge";
import {
  Show,
  useUiState,
} from "@draki/core";
import { Motion } from "@draki/motion";
import { Button,
  Column,
  Row,
  Text,
} from "@draki/core";
import { FiRefreshCw, FiType } from "react-icons/fi";
import { inter, mono, serif } from "@/app/fonts";
import { Panel } from "@/components/ui/panel";

const SAMPLES = [
  "The quick brown fox jumps over the lazy dog 0123456789",
  "Compile-time TSX -> Native Rust UI with zero JS runtime.",
  "fn render(t: f32) -> Color { Color::from_rgb8(37, 99, 235) }",
] as const;

export default function FontsShowcasePage() {
  const [sampleText, setSampleText] = useUiState<string>(SAMPLES[0], "sampleText");
  const [italicPreview, setItalicPreview] = useUiState(false, "italicPreview");

  return (
    <Column class="gap-4 w-full">
      <Motion
        initial={{ y: 12, scale: 0.98 }}
        animate={{ y: 0, scale: 1 }}
        transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
      >
        <Panel tone="neutral" className="p-5 w-full">
          <Row class="gap-2 items-center">
            <FiType className="size-5 text-blue-600 dark:text-blue-400" />
            <Text
              style={{ fontFamily: serif }}
              class="text-2xl font-bold text-neutral-900 dark:text-white transition-colors duration-200"
            >
              Fontsource Typography Showcase
            </Text>
          </Row>
          <Text
            class={twMerge(
              mono.className,
              "text-xs text-neutral-600 dark:text-neutral-400",
            )}
          >
            Route: /fonts — @fontsource/* .woff decoded losslessly to SFNT .ttf at compile time
          </Text>

          <Row class="gap-3 items-center">
            <Button
              class="px-3 py-2 rounded-md bg-blue-600 hover:bg-blue-500 active:bg-blue-700 text-white text-xs font-semibold"
              onClick={setSampleText.cycle(SAMPLES)}
            >
              <Row class="gap-2 items-center">
                <FiRefreshCw className="size-3 text-white" />
                <Text class="text-xs font-semibold text-white">
                  Cycle Sample Text
                </Text>
              </Row>
            </Button>
            <Button
              class="px-3 py-2 rounded-md bg-neutral-200 hover:bg-neutral-300 text-neutral-800 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:text-neutral-200 text-xs font-medium transition-colors duration-200"
              onClick={setItalicPreview.toggle}
            >
              <Show
                when={italicPreview}
                fallback={<Text class="text-xs">Italic Preview: Off</Text>}
              >
                <Text class="text-xs">Italic Preview: On</Text>
              </Show>
            </Button>
          </Row>
        </Panel>
      </Motion>

      <Motion transition={{ staggerChildren: 0.07, delayChildren: 0.04 }}>
        <Column class="gap-3 w-full">
          {/* 1. Inter (Sans-serif) */}
          <Motion
            initial={{ y: 12 }}
            animate={{ y: 0 }}
            transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
          >
            <Panel tone="elevated" className="p-4 w-full">
              <Row class="gap-2 items-center">
                <Text
                  style={{ fontFamily: inter }}
                  class="text-sm font-bold text-slate-900 dark:text-white"
                >
                  Inter
                </Text>
                <Text
                  style={{ fontFamily: mono }}
                  class="text-xs text-blue-600 dark:text-blue-300"
                >
                  @fontsource/inter · weights: [400, 600, 700]
                </Text>
              </Row>
              <Text
                style={{ fontFamily: inter }}
                class="text-base font-normal text-slate-800 dark:text-slate-200"
              >
                Regular (400): {sampleText}
              </Text>
              <Text
                style={{ fontFamily: inter }}
                class="text-base font-semibold text-slate-800 dark:text-slate-200"
              >
                Semibold (600): {sampleText}
              </Text>
              <Text
                style={{ fontFamily: inter }}
                class="text-base font-bold text-slate-900 dark:text-white"
              >
                Bold (700): {sampleText}
              </Text>
            </Panel>
          </Motion>

          {/* 2. Playfair Display (Editorial Serif) */}
          <Motion
            initial={{ y: 12 }}
            animate={{ y: 0 }}
            transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
          >
            <Panel tone="elevated" className="p-4 w-full">
              <Row class="gap-2 items-center">
                <Text
                  style={{ fontFamily: serif }}
                  class="text-base font-bold text-slate-900 dark:text-white"
                >
                  Playfair Display
                </Text>
                <Text
                  style={{ fontFamily: mono }}
                  class="text-xs text-amber-600 dark:text-amber-300"
                >
                  @fontsource/playfair-display · normal + italic
                </Text>
              </Row>
              <Show
                when={italicPreview}
                fallback={
                  <Column class="gap-1">
                    <Text
                      style={{ fontFamily: serif }}
                      class="text-xl font-normal text-slate-800 dark:text-slate-200"
                    >
                      {sampleText}
                    </Text>
                    <Text
                      class={twMerge(
                        serif.className,
                        "text-xl font-bold italic text-amber-700 dark:text-amber-300",
                      )}
                    >
                      Italic Editorial — {sampleText}
                    </Text>
                  </Column>
                }
              >
                <Text
                  style={{ fontFamily: serif }}
                  class="text-2xl font-bold italic text-amber-700 dark:text-amber-300"
                >
                  {sampleText}
                </Text>
              </Show>
            </Panel>
          </Motion>

          {/* 3. JetBrains Mono (Code Monospace) */}
          <Motion
            initial={{ y: 12 }}
            animate={{ y: 0 }}
            transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
          >
            <Panel tone="neutral" className="p-4 w-full">
              <Row class="gap-2 items-center">
                <Text
                  style={{ fontFamily: mono }}
                  class="text-sm font-bold text-emerald-600 dark:text-emerald-400"
                >
                  JetBrains Mono
                </Text>
                <Text
                  style={{ fontFamily: mono }}
                  class="text-xs text-neutral-500 dark:text-neutral-400"
                >
                  @fontsource/jetbrains-mono · font=&#123;mono&#125; &amp; mono.className
                </Text>
              </Row>
              <Show
                when={italicPreview}
                fallback={
                  <Text
                    style={{ fontFamily: mono }}
                    class="text-sm font-normal text-neutral-800 dark:text-neutral-200"
                  >
                    {sampleText}
                  </Text>
                }
              >
                <Text
                  style={{ fontFamily: mono }}
                  class="text-sm font-normal italic text-neutral-800 dark:text-neutral-200"
                >
                  {sampleText}
                </Text>
              </Show>
              <Text
                class={twMerge(
                  mono.className,
                  "text-xs font-bold text-emerald-700 dark:text-emerald-300",
                )}
              >
                export const mono = fontsource("@fontsource/jetbrains-mono", &#123; weights: [400, 700] &#125;);
              </Text>
            </Panel>
          </Motion>
        </Column>
      </Motion>
    </Column>
  );
}
