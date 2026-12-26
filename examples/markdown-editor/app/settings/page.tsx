import {
  localLottie,
  useTheme,
  useUiState,
  useWindowTitle,
} from "@draki/core";
import { Motion, springs } from "@draki/motion";
import {
  Column,
  Container,
  Lottie,
  Row,
  ScrollArea,
  Spacer,
  Text,
  TextEditor,
} from "@draki/core";
import {
  Badge,
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbSeparator,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Label,
  Separator,
  UiCheckbox,
  UiSelect,
  UiSlider,
  UiSwitch,
} from "@draki/ui";
import {
  PiArrowCounterClockwise,
  PiCode,
  PiMonitor,
  PiMoon,
  PiSlidersHorizontal,
  PiSun,
  PiTextAa,
} from "react-icons/pi";
import { geist, geistMono, serif } from "@/app/fonts";
import { actions, model } from "./.draki/page.gen";

const checkSuccessLottie = localLottie("../../assets/check-success.json");
const pulseLoaderLottie = localLottie("../../assets/pulse-loader.json");

const FONT_FAMILIES = [
  "Geist",
  "Playfair Display",
  "Geist Mono",
] as const;

const HIGHLIGHT_THEMES = [
  "base16-ocean",
  "solarized-dark",
  "base16-eighties",
  "base16-mocha",
  "inspired-github",
] as const;

const SAMPLE_CODE = `/// Live native syntect TextMate highlighting preview
pub struct DocumentBuffer {
    pub path: String,
    pub is_dirty: bool,
    pub word_count: usize,
}

impl DocumentBuffer {
    pub fn summary(&self) -> String {
        format!("{} ({} words)", self.path, self.word_count)
    }
}`;

const THEME_OPTION_BTN_CLS =
  "rounded-full data-[active]:bg-[#006cec] data-[active]:hover:bg-[#005cd4] data-[active]:border-[#006cec] dark:data-[active]:bg-[#1e89fd] dark:data-[active]:hover:bg-[#419cff] dark:data-[active]:border-[#1e89fd]";
const THEME_OPTION_ICON_CLS =
  "size-3.5 text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#fbfcfd]";
const THEME_OPTION_TEXT_CLS =
  "text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5] data-[active]:text-[#fbfcfd]";

export default function SettingsPage() {
  useWindowTitle("DrakiMark · Settings");

  const theme = useTheme();
  const [lottiePlaying, setLottiePlaying] = useUiState(true, "lottiePlaying");

  return (
    <ScrollArea class="w-full h-full">
      <Motion
        initial={{ y: 10, scale: 0.99, opacity: 0 }}
        animate={{ y: 0, scale: 1, opacity: 1 }}
        transition={springs.smooth}
      >
        <Column class="w-full max-w-4xl px-6 pt-9 pb-6 gap-5">
          {/* Top Breadcrumb & Reset Header */}
          <Row class="w-full gap-4 items-center flex-wrap">
            <Column class="gap-1">
              <Breadcrumb>
                <BreadcrumbItem href="/">DrakiMark</BreadcrumbItem>
                <BreadcrumbSeparator />
                <BreadcrumbItem current>Settings</BreadcrumbItem>
              </Breadcrumb>
              <Text
                style={{ fontFamily: geist }}
                class="text-2xl font-bold text-[#0d0e10] dark:text-[#f2f3f5]"
              >
                Studio Configuration
              </Text>
            </Column>

            <Spacer />

            <Row class="gap-2 items-center flex-wrap">
              <Badge variant="success">{model.status}</Badge>
              <Button
                variant="outline"
                size="sm"
                className="rounded-full"
                onClick={actions.resetDefaults()}
              >
                <Row class="gap-1.5 items-center">
                  <PiArrowCounterClockwise className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                  <Text style={{ fontFamily: geist }} class="text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5]">
                    Reset Defaults
                  </Text>
                </Row>
              </Button>
            </Row>
          </Row>

          {/* Card 1: Appearance & Theme */}
          <Card className="w-full">
            <CardHeader>
              <Row class="w-full items-center">
                <Column class="gap-1">
                  <CardTitle>Appearance &amp; Theme</CardTitle>
                  <CardDescription>
                    Switch native window appearance across light, dark, and OS
                    system palettes.
                  </CardDescription>
                </Column>
                <Spacer />
                <Badge variant="secondary">Active: {theme.current}</Badge>
              </Row>
            </CardHeader>

            <CardContent>
              <Row class="w-full gap-3 items-center flex-wrap">
                <Button
                  variant="outline"
                  size="sm"
                  data-active={theme.isLight}
                  className={THEME_OPTION_BTN_CLS}
                  onClick={theme.set("light")}
                >
                  <Row class="gap-1.5 items-center">
                    <PiSun
                      data-active={theme.isLight}
                      className={THEME_OPTION_ICON_CLS}
                    />
                    <Text
                      style={{ fontFamily: geist }}
                      data-active={theme.isLight}
                      class={THEME_OPTION_TEXT_CLS}
                    >
                      Light
                    </Text>
                  </Row>
                </Button>

                <Button
                  variant="outline"
                  size="sm"
                  data-active={theme.isDark}
                  className={THEME_OPTION_BTN_CLS}
                  onClick={theme.set("dark")}
                >
                  <Row class="gap-1.5 items-center">
                    <PiMoon
                      data-active={theme.isDark}
                      className={THEME_OPTION_ICON_CLS}
                    />
                    <Text
                      style={{ fontFamily: geist }}
                      data-active={theme.isDark}
                      class={THEME_OPTION_TEXT_CLS}
                    >
                      Dark
                    </Text>
                  </Row>
                </Button>

                <Button
                  variant="outline"
                  size="sm"
                  data-active={theme.isSystem}
                  className={THEME_OPTION_BTN_CLS}
                  onClick={theme.set("system")}
                >
                  <Row class="gap-1.5 items-center">
                    <PiMonitor
                      data-active={theme.isSystem}
                      className={THEME_OPTION_ICON_CLS}
                    />
                    <Text
                      style={{ fontFamily: geist }}
                      data-active={theme.isSystem}
                      class={THEME_OPTION_TEXT_CLS}
                    >
                      System
                    </Text>
                  </Row>
                </Button>

                <Spacer />

                <Text
                  style={{ fontFamily: geistMono }}
                  class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                >
                  theme.current = {theme.current}
                </Text>
              </Row>
            </CardContent>
          </Card>

          {/* Card 2: Typography & Fonts (Fontsource) */}
          <Card className="w-full">
            <CardHeader>
              <Row class="w-full items-center">
                <Column class="gap-1">
                  <Row class="gap-2 items-center">
                    <PiTextAa className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
                    <CardTitle>Typography &amp; Fonts (Fontsource)</CardTitle>
                  </Row>
                  <CardDescription>
                    Compile-time embedded @fontsource typefaces and base editor
                    scale.
                  </CardDescription>
                </Column>
                <Spacer />
                <Badge variant="outline">{model.font_family}</Badge>
              </Row>
            </CardHeader>

            <CardContent className="gap-4">
              <Row class="w-full gap-4 items-center flex-wrap">
                <Column class="gap-1.5 w-64">
                  <Label>Primary Typeface</Label>
                  <UiSelect
                    options={FONT_FAMILIES}
                    value={model.font_family}
                    onChange={actions.setFontFamily}
                    className="w-full"
                  />
                </Column>

                <Column class="gap-1.5 w-full">
                  <Row class="w-full items-center">
                    <Label>Base Editor Font Size</Label>
                    <Spacer />
                    <Badge variant="secondary">
                      {model.font_size.format("px")}
                    </Badge>
                  </Row>
                  <UiSlider
                    min={12}
                    max={22}
                    step={1}
                    value={model.font_size}
                    onChange={actions.setFontSize}
                  />
                  <Row class="w-full items-center">
                    <Text class="text-xs text-zinc-500 dark:text-zinc-400">
                      12px Compact
                    </Text>
                    <Spacer />
                    <Text class="text-xs text-zinc-500 dark:text-zinc-400">
                      22px Expanded
                    </Text>
                  </Row>
                </Column>
              </Row>

              <Separator />

              {/* Live Fontsource Sample Cards */}
              <Column class="w-full gap-2">
                <Label>Embedded Fontsource Specimens</Label>
                <Row class="w-full gap-3">
                  <Container class="w-full p-3 rounded-lg bg-zinc-50 border border-zinc-200 dark:bg-zinc-950 dark:border-zinc-800">
                    <Column class="w-full gap-1">
                      <Text
                        style={{ fontFamily: geist }}
                        class="text-xs font-semibold text-[#005cd4] dark:text-[#66b1ff]"
                      >
                        Geist · UI Sans
                      </Text>
                      <Text
                        style={{ fontFamily: geist }}
                        class="text-sm text-[#0d0e10] dark:text-[#f2f3f5]"
                      >
                        Zero-copy Markdown editing with crisp native UI
                        legibility.
                      </Text>
                    </Column>
                  </Container>

                  <Container class="w-full p-3 rounded-lg bg-zinc-50 border border-zinc-200 dark:bg-zinc-950 dark:border-zinc-800">
                    <Column class="w-full gap-1">
                      <Text
                        style={{ fontFamily: serif }}
                        class="text-xs font-bold text-amber-700 dark:text-amber-300"
                      >
                        Playfair Display · Editorial Serif
                      </Text>
                      <Text
                        style={{ fontFamily: serif }}
                        class="text-sm italic text-zinc-800 dark:text-zinc-200"
                      >
                        Long-form literary cadence for distraction-free reading.
                      </Text>
                    </Column>
                  </Container>

                  <Container class="w-full p-3 rounded-lg bg-zinc-50 border border-zinc-200 dark:bg-zinc-950 dark:border-zinc-800">
                    <Column class="w-full gap-1">
                      <Text
                        style={{ fontFamily: geistMono }}
                        class="text-xs font-bold text-[#27a453] dark:text-[#45b164]"
                      >
                        Geist Mono · Code Buffer
                      </Text>
                      <Text
                        style={{ fontFamily: geistMono }}
                        class="text-xs text-[#0d0e10] dark:text-[#f2f3f5]"
                      >
                        fn parse(md: &amp;str) -&gt; Vec&lt;Item&gt;
                      </Text>
                    </Column>
                  </Container>
                </Row>
              </Column>
            </CardContent>
          </Card>

          {/* Card 3: Native Syntax Highlighting (Syntect TextMate) */}
          <Card className="w-full">
            <CardHeader>
              <Row class="w-full items-center">
                <Column class="gap-1">
                  <Row class="gap-2 items-center">
                    <PiCode className="size-4 text-[#27a453] dark:text-[#45b164]" />
                    <CardTitle>
                      Native Syntax Highlighting (Syntect TextMate)
                    </CardTitle>
                  </Row>
                  <CardDescription>
                    Choose an iced::highlighter TextMate scheme and test live
                    Rust highlighting below.
                  </CardDescription>
                </Column>
                <Spacer />
                <Badge variant="secondary">{model.hl_theme}</Badge>
              </Row>
            </CardHeader>

            <CardContent className="gap-4">
              <Row class="w-full gap-3 items-center flex-wrap">
                <Column class="gap-1 w-64">
                  <Label>Active TextMate Theme</Label>
                  <UiSelect
                    options={HIGHLIGHT_THEMES}
                    value={model.hl_theme}
                    onChange={actions.setHlTheme}
                    className="w-full"
                  />
                </Column>

                <Spacer />

                <Button
                  variant="default"
                  size="sm"
                  className="rounded-full bg-[#006cec] hover:bg-[#005cd4] dark:bg-[#1e89fd] text-[#fbfcfd]"
                  onClick={actions.syncHighlightTheme()}
                >
                  Sync to Editor
                </Button>
              </Row>

              <Column class="w-full gap-1.5">
                <Row class="w-full items-center">
                  <Label>Live Interactive Rust Preview (document_buffer.rs)</Label>
                  <Spacer />
                  <Text
                    style={{ fontFamily: geistMono }}
                    class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                  >
                    syntect · {model.hl_theme}
                  </Text>
                </Row>
                <Container class="w-full rounded-xl border border-[#151618]/8 dark:border-white/9 overflow-hidden">
                  <TextEditor
                    initialValue={SAMPLE_CODE}
                    highlight="rs"
                    highlightTheme={model.hl_theme}
                    style={{ fontFamily: geistMono, fontSize: 13, height: 150, padding: 12 }}
                  />
                </Container>
              </Column>
            </CardContent>
          </Card>

          {/* Card 4: Editor Behavior */}
          <Card className="w-full">
            <CardHeader>
              <Row class="w-full items-center">
                <Column class="gap-1">
                  <Row class="gap-2 items-center">
                    <PiSlidersHorizontal className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
                    <CardTitle>Editor Behavior</CardTitle>
                  </Row>
                  <CardDescription>
                    Configure persistence, live split preview sync, line
                    wrapping, and document telemetry.
                  </CardDescription>
                </Column>
              </Row>
            </CardHeader>

            <CardContent className="gap-3">
              <Row class="w-full items-center py-1">
                <Column class="gap-0.5">
                  <Text class="text-sm font-medium text-zinc-900 dark:text-zinc-100">
                    Auto-save on edit
                  </Text>
                  <Text class="text-xs text-zinc-500 dark:text-zinc-400">
                    Commit buffer changes to the workspace store automatically.
                  </Text>
                </Column>
                <Spacer />
                <UiSwitch
                  checked={model.auto_save}
                  onToggle={actions.setAutoSave}
                />
              </Row>

              <Separator />

              <Row class="w-full items-center py-1">
                <Column class="gap-0.5">
                  <Text class="text-sm font-medium text-zinc-900 dark:text-zinc-100">
                    Live split Markdown preview
                  </Text>
                  <Text class="text-xs text-zinc-500 dark:text-zinc-400">
                    Keep rendered CommonMark preview synchronized on every
                    keystroke.
                  </Text>
                </Column>
                <Spacer />
                <UiSwitch
                  checked={model.live_preview}
                  onToggle={actions.setLivePreview}
                />
              </Row>

              <Separator />

              <Row class="w-full items-center py-1">
                <Column class="gap-0.5">
                  <Text class="text-sm font-medium text-zinc-900 dark:text-zinc-100">
                    Soft word wrap
                  </Text>
                  <Text class="text-xs text-zinc-500 dark:text-zinc-400">
                    Wrap long paragraphs to viewport bounds without hard line
                    breaks.
                  </Text>
                </Column>
                <Spacer />
                <UiCheckbox
                  label="Enabled"
                  checked={model.word_wrap}
                  onToggle={actions.setWordWrap}
                />
              </Row>

              <Separator />

              <Row class="w-full items-center py-1">
                <Column class="gap-0.5">
                  <Text class="text-sm font-medium text-zinc-900 dark:text-zinc-100">
                    Show live document statistics
                  </Text>
                  <Text class="text-xs text-zinc-500 dark:text-zinc-400">
                    Display real-time word, line, and character metrics in the
                    editor status bar.
                  </Text>
                </Column>
                <Spacer />
                <UiCheckbox
                  label="Visible"
                  checked={model.show_stats}
                  onToggle={actions.setShowStats}
                />
              </Row>
            </CardContent>
          </Card>

          {/* Card 5: Compile-Time Baked Lottie Vector Animations */}
          <Card className="w-full">
            <CardHeader>
              <Row class="w-full items-center gap-2">
                <CardTitle>
                  Compile-Time Baked Lottie (Zero JSON Runtime)
                </CardTitle>
                <Spacer />
                <UiSwitch
                  label="Playing"
                  checked={lottiePlaying}
                  onToggle={setLottiePlaying}
                />
              </Row>
              <CardDescription>
                Bodymovin .json keyframes, cubic-bezier easing, and Trim Paths
                baked at build time into static Rust arrays rendered on Iced GPU
                Canvas.
              </CardDescription>
            </CardHeader>
            <CardContent>
              <Row class="w-full gap-4">
                <Container class="w-full p-4 rounded-lg bg-zinc-50 border border-zinc-200 dark:bg-zinc-950 dark:border-zinc-800">
                  <Row class="gap-4 items-center">
                    <Lottie
                      src={checkSuccessLottie}
                      style={{ width: 72, height: 72 }}
                      loop
                      speed={1}
                      playing={lottiePlaying}
                    />
                    <Column class="gap-1">
                      <Text class="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
                        check-success.json
                      </Text>
                      <Text
                        style={{ fontFamily: geistMono }}
                        class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                      >
                        Scale easing + Trim Paths stroke draw + halo pulse
                      </Text>
                    </Column>
                  </Row>
                </Container>

                <Container class="w-full p-4 rounded-xl bg-[#f5f6f8] border border-[#151618]/7 dark:bg-[#191a1d] dark:border-white/8">
                  <Row class="gap-4 items-center">
                    <Lottie
                      src={pulseLoaderLottie}
                      style={{ width: 72, height: 72 }}
                      loop
                      speed={1}
                      playing={lottiePlaying}
                    />
                    <Column class="gap-1">
                      <Text class="text-sm font-semibold text-[#0d0e10] dark:text-[#f2f3f5]">
                        pulse-loader.json
                      </Text>
                      <Text
                        style={{ fontFamily: geistMono }}
                        class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                      >
                        Rotating orbit arc + animated Trim Paths + pulse dot
                      </Text>
                    </Column>
                  </Row>
                </Container>
              </Row>
            </CardContent>
          </Card>
        </Column>
      </Motion>
    </ScrollArea>
  );
}
