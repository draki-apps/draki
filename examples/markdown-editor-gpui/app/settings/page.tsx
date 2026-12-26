import {
  PiArrowCounterClockwise,
  PiMonitor,
  PiMoon,
  PiSlidersHorizontal,
  PiSun,
  PiTextAa,
} from "react-icons/pi";
import {
  Column,
  Container,
  Row,
  ScrollArea,
  Spacer,
  Text,
  useTheme,
  useWindowTitle,
} from "@draki/core";
import {
  KitBadge,
  KitBreadcrumb,
  KitBreadcrumbItem,
  KitBreadcrumbSeparator,
  KitButton,
  KitCard,
  KitCardContent,
  KitCardDescription,
  KitCardHeader,
  KitCardTitle,
  KitDivider,
  KitSwitch,
} from "@draki/gpui-kit";
import { geist, geistMono } from "@/app/fonts";
import { actions, model } from "./.draki/page.gen";

const THEME_OPTION_BTN_CLS =
  "rounded-full data-[active]:bg-[#006cec] data-[active]:hover:bg-[#005cd4] data-[active]:border-[#006cec] dark:data-[active]:bg-[#1e89fd] dark:data-[active]:hover:bg-[#419cff] dark:data-[active]:border-[#1e89fd]";
const THEME_OPTION_ICON_CLS =
  "size-3.5 text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#fbfcfd]";
const THEME_OPTION_TEXT_CLS =
  "text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5] data-[active]:text-[#fbfcfd]";

export default function SettingsPage() {
  useWindowTitle("DrakiMark GPUI · Settings");

  const theme = useTheme();

  return (
    <ScrollArea class="w-full h-full bg-white dark:bg-[#121315]">
      <Column class="w-full max-w-4xl px-6 pt-9 pb-6 gap-5">
        {/* Top Breadcrumb & Reset Header */}
        <Row class="w-full gap-4 items-center flex-wrap">
          <Column class="gap-1">
            <KitBreadcrumb>
              <KitBreadcrumbItem href="/">DrakiMark</KitBreadcrumbItem>
              <KitBreadcrumbSeparator />
              <KitBreadcrumbItem current>Settings</KitBreadcrumbItem>
            </KitBreadcrumb>
            <Text
              style={{ fontFamily: geist }}
              class="text-2xl font-bold text-[#0d0e10] dark:text-[#f2f3f5]"
            >
              Studio Configuration
            </Text>
          </Column>

          <Spacer />

          <Row class="gap-2 items-center flex-wrap">
            <KitBadge variant="success">{model.status}</KitBadge>
            <KitButton
              variant="glass"
              size="sm"
              onClick={actions.resetDefaults()}
            >
              <Row class="gap-1.5 items-center">
                <PiArrowCounterClockwise className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                <Text
                  style={{ fontFamily: geist }}
                  class="text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5]"
                >
                  Reset Defaults
                </Text>
              </Row>
            </KitButton>
          </Row>
        </Row>

        {/* Card 1: Appearance & Theme */}
        <KitCard className="w-full">
          <KitCardHeader>
            <Row class="w-full items-center">
              <Column class="gap-1">
                <KitCardTitle>Appearance &amp; Theme</KitCardTitle>
                <KitCardDescription>
                  Switch native window appearance across light, dark, and OS
                  system palettes.
                </KitCardDescription>
              </Column>
              <Spacer />
              <KitBadge variant="glass">Active: {theme.current}</KitBadge>
            </Row>
          </KitCardHeader>

          <KitCardContent>
            <Row class="w-full gap-3 items-center flex-wrap">
              <KitButton
                variant="glass"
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
              </KitButton>

              <KitButton
                variant="glass"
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
              </KitButton>

              <KitButton
                variant="glass"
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
              </KitButton>

              <Spacer />

              <Text
                style={{ fontFamily: geistMono }}
                class="text-xs text-[#5a5c60] dark:text-[#97989b]"
              >
                theme.current = {theme.current}
              </Text>
            </Row>
          </KitCardContent>
        </KitCard>

        {/* Card 2: Typography (Geist & Geist Mono) */}
        <KitCard className="w-full">
          <KitCardHeader>
            <Row class="w-full items-center">
              <Column class="gap-1">
                <Row class="gap-2 items-center">
                  <PiTextAa className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
                  <KitCardTitle>Typography (Fontsource Geist)</KitCardTitle>
                </Row>
                <KitCardDescription>
                  Compile-time embedded Geist &amp; Geist Mono typefaces rendered
                  natively via GPUI CoreText.
                </KitCardDescription>
              </Column>
            </Row>
          </KitCardHeader>

          <KitCardContent>
            <Row class="w-full gap-3">
              <Container class="w-full p-3.5 rounded-xl bg-[#f5f6f8] border border-[#151618]/7 dark:bg-[#191a1d] dark:border-white/8">
                <Column class="w-full gap-1">
                  <Text
                    style={{ fontFamily: geist }}
                    class="text-xs font-semibold text-[#005cd4] dark:text-[#66b1ff]"
                  >
                    Geist · UI Sans
                  </Text>
                  <Text
                    style={{ fontFamily: geist }}
                    class="text-[13px] text-[#0d0e10] dark:text-[#f2f3f5]"
                  >
                    Zero-copy Markdown editing with crisp native iOS 26 legibility.
                  </Text>
                </Column>
              </Container>

              <Container class="w-full p-3.5 rounded-xl bg-[#f5f6f8] border border-[#151618]/7 dark:bg-[#191a1d] dark:border-white/8">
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
                    fn parse(md: &amp;str) -&gt; Vec&lt;MarkdownBlock&gt;
                  </Text>
                </Column>
              </Container>
            </Row>
          </KitCardContent>
        </KitCard>

        {/* Card 3: Editor Behavior */}
        <KitCard className="w-full">
          <KitCardHeader>
            <Row class="w-full gap-2 items-center">
              <PiSlidersHorizontal className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
              <KitCardTitle>Editor Behavior</KitCardTitle>
            </Row>
            <KitCardDescription>
              Configure persistence, live split Markdown preview, and status telemetry.
            </KitCardDescription>
          </KitCardHeader>

          <KitCardContent className="gap-3">
            <Row class="w-full items-center py-1">
              <Column class="gap-0.5">
                <Text
                  style={{ fontFamily: geist }}
                  class="text-[13px] font-medium text-[#0d0e10] dark:text-[#f2f3f5]"
                >
                  Auto-save on edit
                </Text>
                <Text
                  style={{ fontFamily: geist }}
                  class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                >
                  Commit buffer changes to the workspace store automatically.
                </Text>
              </Column>
              <Spacer />
              <KitSwitch
                id="auto-save-switch"
                checked={model.auto_save}
                onToggle={actions.setAutoSave}
              />
            </Row>

            <KitDivider />

            <Row class="w-full items-center py-1">
              <Column class="gap-0.5">
                <Text
                  style={{ fontFamily: geist }}
                  class="text-[13px] font-medium text-[#0d0e10] dark:text-[#f2f3f5]"
                >
                  Live split Markdown preview
                </Text>
                <Text
                  style={{ fontFamily: geist }}
                  class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                >
                  Keep rendered CommonMark preview synchronized on every keystroke.
                </Text>
              </Column>
              <Spacer />
              <KitSwitch
                id="live-preview-switch"
                checked={model.live_preview}
                onToggle={actions.setLivePreview}
              />
            </Row>

            <KitDivider />

            <Row class="w-full items-center py-1">
              <Column class="gap-0.5">
                <Text
                  style={{ fontFamily: geist }}
                  class="text-[13px] font-medium text-[#0d0e10] dark:text-[#f2f3f5]"
                >
                  Show live document statistics
                </Text>
                <Text
                  style={{ fontFamily: geist }}
                  class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                >
                  Display word count and reading time in the floating status pill.
                </Text>
              </Column>
              <Spacer />
              <KitSwitch
                id="show-stats-switch"
                checked={model.show_stats}
                onToggle={actions.setShowStats}
              />
            </Row>
          </KitCardContent>
        </KitCard>
      </Column>
    </ScrollArea>
  );
}
