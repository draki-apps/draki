import {
  Link,
  Motion,
  Show,
  useRoute,
  useTheme,
  useUiState,
  type LayoutProps,
} from "@draki/core";
import { Column, Container, Row, Spacer, Text } from "@draki/core";
import { Button, Kbd, NavButton, Separator, UiTooltip } from "@draki/ui";
import type { IconType } from "react-icons";
import {
  PiCaretRight,
  PiFeather,
  PiFolder,
  PiFolderFill,
  PiGear,
  PiGearFill,
  PiMonitor,
  PiMoon,
  PiMoonFill,
  PiNotePencil,
  PiNotePencilFill,
  PiSidebarSimple,
  PiSun,
  PiSunFill,
} from "react-icons/pi";
import { geist } from "@/app/fonts";
import { model } from "./.draki/layout.gen";

const GLASS_SIDEBAR_CLS =
  "rounded-2xl bg-[#f6f7f8]/84 dark:bg-[#090a0b]/86 border border-[#151618]/8 dark:border-white/7 shadow-lg dark:shadow-none transition-colors duration-200";

const NAV_ITEM_CLS =
  "w-full px-3 py-2 rounded-full text-[13px] font-medium bg-transparent hover:bg-[#101213]/5 text-[#101213] dark:hover:bg-white/8 dark:text-[#f2f3f5] data-[active]:bg-[#006cec]/12 data-[active]:hover:bg-[#006cec]/16 data-[active]:text-[#005cd4] dark:data-[active]:bg-[#1e89fd]/20 dark:data-[active]:hover:bg-[#1e89fd]/25 dark:data-[active]:text-[#66b1ff] transition-colors duration-200";

const NAV_ICON_CLS =
  "size-4 text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#005cd4] dark:data-[active]:text-[#66b1ff]";

const NAV_LABEL_CLS =
  "text-[13px] font-medium text-[#101213] dark:text-[#f2f3f5] data-[active]:text-[#005cd4] dark:data-[active]:text-[#66b1ff]";

const RAIL_BTN_CLS =
  "rounded-full bg-transparent hover:bg-[#101213]/6 dark:hover:bg-white/10 data-[active]:bg-[#006cec]/12 dark:data-[active]:bg-[#1e89fd]/20";

const THEME_BTN_CLS =
  "p-1.5 rounded-full border border-transparent bg-transparent hover:bg-white/60 dark:hover:bg-white/10 data-[active]:bg-white data-[active]:shadow-sm dark:data-[active]:bg-white/16";

function DockLink({
  active,
  href,
  label,
  icon: Icon,
  activeIcon: ActiveIcon,
}: {
  active: ReturnType<ReturnType<typeof useRoute>["is"]>;
  href: string;
  label: string;
  icon: IconType;
  activeIcon: IconType;
}) {
  return (
    <Link href={href} data-active={active} class={NAV_ITEM_CLS}>
      <Row class="w-full gap-2.5 items-center">
        <Show
          when={active}
          fallback={<Icon className="size-4 text-[#5a5c60] dark:text-[#97989b]" />}
        >
          <ActiveIcon className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
        </Show>
        <Text font={geist} data-active={active} class={NAV_LABEL_CLS}>
          {label}
        </Text>
        <Spacer />
      </Row>
    </Link>
  );
}

function RailLink({
  active,
  href,
  label,
  icon: Icon,
  activeIcon: ActiveIcon,
}: {
  active: ReturnType<ReturnType<typeof useRoute>["is"]>;
  href: string;
  label: string;
  icon: IconType;
  activeIcon: IconType;
}) {
  return (
    <UiTooltip content={label} position="right">
      <NavButton
        href={href}
        variant="ghost"
        size="icon"
        data-active={active}
        className={RAIL_BTN_CLS}
      >
        <Show when={active} fallback={<Icon className={NAV_ICON_CLS} />}>
          <ActiveIcon className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
        </Show>
      </NavButton>
    </UiTooltip>
  );
}

export default function RootLayout({ children }: LayoutProps) {
  const route = useRoute();
  const theme = useTheme();
  const [sidebarOpen, setSidebarOpen] = useUiState(false, "sidebarOpen");

  return (
    <Container class="w-full h-full bg-white dark:bg-[#121315] transition-colors duration-200">
      <Row class="w-full h-full">
        {sidebarOpen.branch(
          <Container class="h-full py-3 pl-3 pr-0 bg-white dark:bg-[#121315]">
            <Container class={`w-56 h-full p-3 ${GLASS_SIDEBAR_CLS}`}>
              <Column class="w-full h-full gap-3">
                {/* Brand Header & Collapse Toggle */}
                <Row class="w-full items-center px-1 pt-0.5">
                  <Motion
                    initial={{ x: -6, scale: 0.98 }}
                    animate={{ x: 0, scale: 1 }}
                    transition={{ duration: 0.2, ease: "easeOut" }}
                  >
                    <Row class="items-center gap-2.5">
                      <Container class="size-7 rounded-xl bg-[#006cec] dark:bg-[#1e89fd] justify-center content-center shadow-sm">
                        <PiFeather className="size-4 text-[#fbfcfd]" />
                      </Container>
                      <Column class="gap-0">
                        <Text
                          font={geist}
                          class="text-sm font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
                        >
                          DrakiMark
                        </Text>
                        <Text
                          font={geist}
                          class="text-[11px] text-[#5a5c60] dark:text-[#97989b]"
                        >
                          Markdown Studio
                        </Text>
                      </Column>
                    </Row>
                  </Motion>
                  <Spacer />
                  <UiTooltip content="Compact dock" position="right">
                    <Button
                      variant="ghost"
                      size="icon"
                      className="rounded-full hover:bg-[#101213]/6 dark:hover:bg-white/10"
                      onClick={setSidebarOpen.toggle}
                    >
                      <PiSidebarSimple className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                    </Button>
                  </UiTooltip>
                </Row>

                {/* Active Workspace Glass Pill */}
                <Link
                  href="/projects"
                  class="w-full px-3 py-2 rounded-2xl bg-white/80 hover:bg-white border border-[#151618]/7 dark:bg-[#1e1f21]/76 dark:hover:bg-[#2a2b2d]/86 dark:border-white/9 shadow-sm dark:shadow-none transition-colors duration-200"
                >
                  <Row class="w-full items-center gap-2.5">
                    <Container class="size-6 rounded-lg bg-[#006cec]/12 dark:bg-[#1e89fd]/20 justify-center content-center">
                      <PiFolderFill className="size-3.5 text-[#005cd4] dark:text-[#66b1ff]" />
                    </Container>
                    <Column class="gap-0">
                      <Text
                        font={geist}
                        class="text-[10px] font-medium text-[#5a5c60] dark:text-[#97989b]"
                      >
                        Workspace
                      </Text>
                      <Text
                        font={geist}
                        class="text-[13px] font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
                      >
                        {model.active_project()}
                      </Text>
                    </Column>
                    <Spacer />
                    <PiCaretRight className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                  </Row>
                </Link>

                <Separator className="bg-[#151618]/7 dark:bg-white/8" />

                {/* Studio Navigation */}
                <Column class="w-full gap-1">
                  <Container class="px-3 py-0.5">
                    <Text
                      font={geist}
                      class="text-[11px] font-semibold text-[#5a5c60] dark:text-[#97989b]"
                    >
                      Studio
                    </Text>
                  </Container>
                  <DockLink
                    active={route.is("/")}
                    href="/"
                    label="Editor"
                    icon={PiNotePencil}
                    activeIcon={PiNotePencilFill}
                  />
                  <DockLink
                    active={route.is("/projects")}
                    href="/projects"
                    label="Projects"
                    icon={PiFolder}
                    activeIcon={PiFolderFill}
                  />
                  <DockLink
                    active={route.is("/settings")}
                    href="/settings"
                    label="Settings"
                    icon={PiGear}
                    activeIcon={PiGearFill}
                  />
                </Column>

                <Spacer />

                <Separator className="bg-[#151618]/7 dark:bg-white/8" />

                {/* Appearance Segmented Capsule */}
                <Row class="w-full items-center gap-2">
                  <Container class="p-0.5 rounded-full bg-[#101213]/7 dark:bg-white/11 border border-[#151618]/6 dark:border-white/10">
                    <Row class="items-center gap-0.5">
                      <UiTooltip content="Light mode" position="top">
                        <Button
                          variant="ghost"
                          size="icon"
                          data-active={theme.isLight}
                          className={THEME_BTN_CLS}
                          onClick={theme.set("light")}
                        >
                          <Show
                            when={theme.isLight}
                            fallback={
                              <PiSun className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                            }
                          >
                            <PiSunFill className="size-3.5 text-[#ed8100]" />
                          </Show>
                        </Button>
                      </UiTooltip>
                      <UiTooltip content="Dark mode" position="top">
                        <Button
                          variant="ghost"
                          size="icon"
                          data-active={theme.isDark}
                          className={THEME_BTN_CLS}
                          onClick={theme.set("dark")}
                        >
                          <Show
                            when={theme.isDark}
                            fallback={
                              <PiMoon className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                            }
                          >
                            <PiMoonFill className="size-3.5 text-[#66b1ff]" />
                          </Show>
                        </Button>
                      </UiTooltip>
                      <UiTooltip content="System appearance" position="top">
                        <Button
                          variant="ghost"
                          size="icon"
                          data-active={theme.isSystem}
                          className={THEME_BTN_CLS}
                          onClick={theme.set("system")}
                        >
                          <PiMonitor
                            data-active={theme.isSystem}
                            className="size-3.5 text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                          />
                        </Button>
                      </UiTooltip>
                    </Row>
                  </Container>
                  <Spacer />
                  <Kbd>Alt+←/→</Kbd>
                </Row>
              </Column>
            </Container>
          </Container>,
          <Container class="h-full py-3 pl-3 pr-0 bg-white dark:bg-[#121315]">
            <Container class={`w-12 h-full py-2.5 ${GLASS_SIDEBAR_CLS}`}>
              <Column class="w-full h-full items-center gap-2">
                <UiTooltip content="Expand studio dock" position="right">
                  <Button
                    variant="ghost"
                    size="icon"
                    className="rounded-full hover:bg-[#101213]/6 dark:hover:bg-white/10"
                    onClick={setSidebarOpen.toggle}
                  >
                    <PiSidebarSimple className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                  </Button>
                </UiTooltip>
                <Separator className="bg-[#151618]/7 dark:bg-white/8" />
                <RailLink
                  active={route.is("/")}
                  href="/"
                  label="Editor"
                  icon={PiNotePencil}
                  activeIcon={PiNotePencilFill}
                />
                <RailLink
                  active={route.is("/projects")}
                  href="/projects"
                  label="Projects"
                  icon={PiFolder}
                  activeIcon={PiFolderFill}
                />
                <RailLink
                  active={route.is("/settings")}
                  href="/settings"
                  label="Settings"
                  icon={PiGear}
                  activeIcon={PiGearFill}
                />
                <Spacer />
                <Separator className="bg-[#151618]/7 dark:bg-white/8" />
                <UiTooltip content="Toggle Light / Dark" position="right">
                  <Button
                    variant="ghost"
                    size="icon"
                    className="rounded-full hover:bg-[#101213]/6 dark:hover:bg-white/10"
                    onClick={theme.toggle}
                  >
                    <Show
                      when={theme.isDark}
                      fallback={
                        <PiMoon className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                      }
                    >
                      <PiSunFill className="size-4 text-[#f08a2a]" />
                    </Show>
                  </Button>
                </UiTooltip>
              </Column>
            </Container>
          </Container>,
        )}

        <Container class="w-full h-full bg-white dark:bg-[#121315] transition-colors duration-200">
          {children}
        </Container>
      </Row>
    </Container>
  );
}
