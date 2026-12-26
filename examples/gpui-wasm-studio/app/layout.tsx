import {
  Button,
  Column,
  Container,
  Link,
  Row,
  Show,
  Spacer,
  Text,
  useRoute,
  useTheme,
  type LayoutProps,
} from "@draki/core";
import {
  PiFeather,
  PiGear,
  PiMoon,
  PiNotePencil,
  PiSquaresFour,
  PiSun,
} from "react-icons/pi";
import { geist, geistMono } from "./fonts";
import { model } from "./.draki/layout.gen";

const NAV_CLS =
  "w-full px-3 py-2 rounded-xl bg-transparent text-[#52525b] hover:bg-black/5 dark:text-[#a1a1aa] dark:hover:bg-white/6 data-[active]:bg-[#e85d3f]/14 data-[active]:text-[#c84326] dark:data-[active]:bg-[#e85d3f]/22 dark:data-[active]:text-[#ff8367]";

export default function StudioLayout({ children }: LayoutProps) {
  const route = useRoute();
  const theme = useTheme();

  return (
    <Container
      class="w-full h-full bg-[#f7f6f2] dark:bg-[#0d0e12] text-[#141418] dark:text-[#f4f4f6]"
    >
      <Row class="w-full h-full">
        {/* App Router Navigation Rail */}
        <Container
          style={{ width: 196 }}
          class="h-full p-3.5 bg-[#efeee8] dark:bg-[#111319] border-r border-[#e4e2dc] dark:border-white/8"
        >
          <Column class="w-full h-full gap-3">
            <Row class="w-full items-center gap-2 px-1 py-1">
              <Container class="p-1.5 rounded-lg bg-[#e85d3f]">
                <PiFeather className="size-3.5 text-white" />
              </Container>
              <Column class="gap-0">
                <Text style={{ fontFamily: geist }} class="text-xs font-bold text-[#141418] dark:text-white">
                  Draki Studio
                </Text>
                <Text style={{ fontFamily: geistMono }} class="text-[10px] text-[#71717a] dark:text-[#8e92a2]">
                  App Router · GPUI
                </Text>
              </Column>
            </Row>

            <Column class="w-full gap-1">
              <Link href="/" data-active={route.is("/")} class={NAV_CLS}>
                <Row class="w-full items-center gap-2">
                  <PiNotePencil className="size-4" />
                  <Text style={{ fontFamily: geist }} class="text-xs font-semibold">
                    Editor
                  </Text>
                </Row>
              </Link>
              <Link href="/templates" data-active={route.is("/templates")} class={NAV_CLS}>
                <Row class="w-full items-center gap-2">
                  <PiSquaresFour className="size-4" />
                  <Text style={{ fontFamily: geist }} class="text-xs font-semibold">
                    Templates
                  </Text>
                </Row>
              </Link>
              <Link href="/settings" data-active={route.is("/settings")} class={NAV_CLS}>
                <Row class="w-full items-center gap-2">
                  <PiGear className="size-4" />
                  <Text style={{ fontFamily: geist }} class="text-xs font-semibold">
                    Settings
                  </Text>
                </Row>
              </Link>
            </Column>

            <Spacer />

            <Container class="w-full p-2.5 rounded-xl bg-white/70 dark:bg-white/4 border border-[#e4e2dc] dark:border-white/8">
              <Column class="w-full gap-0.5">
                <Text style={{ fontFamily: geistMono }} class="text-[10px] text-[#71717a] dark:text-[#8e92a2]">
                  ACTIVE FILE
                </Text>
                <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#141418] dark:text-white">
                  {model.active_title()}
                </Text>
              </Column>
            </Container>

            <Button
              onClick={theme.toggle}
              class="w-full py-2 px-3 rounded-xl bg-white hover:bg-[#faf9f6] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
            >
              <Row class="w-full items-center gap-1.5">
                <Spacer />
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
                      Dark Theme
                    </Text>
                  }
                >
                  <Text style={{ fontFamily: geist }} class="text-xs font-medium text-[#141418] dark:text-[#f4f4f6]">
                    Light Theme
                  </Text>
                </Show>
                <Spacer />
              </Row>
            </Button>
          </Column>
        </Container>

        {/* Active Route Slot */}
        <Container class="w-full h-full overflow-hidden">{children}</Container>
      </Row>
    </Container>
  );
}
