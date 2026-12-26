import {
  Link,
  Show,
  Tooltip,
  useRoute,
  useTheme,
  useUiState,
  type LayoutProps,
} from "@draki/core";
import { Column, Container, Row, Spacer, Stack, Text } from "@draki/core";
import { KitButton, KitDivider } from "@draki/gpui-kit";
import { Collapsible, Motion, springs } from "@draki/motion";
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
import { geist, geistMono } from "@/app/fonts";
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
  "p-2 rounded-full bg-transparent hover:bg-[#101213]/6 dark:hover:bg-white/10 data-[active]:bg-[#006cec]/12 dark:data-[active]:bg-[#1e89fd]/20";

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
        <Text style={{ fontFamily: geist }} data-active={active} class={NAV_LABEL_CLS}>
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
    <Tooltip content={label}>
      <Link href={href} data-active={active} class={RAIL_BTN_CLS}>
        <Show when={active} fallback={<Icon className={NAV_ICON_CLS} />}>
          <ActiveIcon className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
        </Show>
      </Link>
    </Tooltip>
  );
}

export default function RootLayout({ children }: LayoutProps) {
  const route = useRoute();
  const theme = useTheme();
  const [sidebarOpen, setSidebarOpen] = useUiState(false, "sidebarOpen");

  return (
    <Container class="w-full h-full bg-white dark:bg-[#121315] transition-colors duration-200">
      <Row class="w-full h-full">
        <Container class="h-full pt-9 pb-3 pl-3 pr-0 bg-white dark:bg-[#121315]">
          <Collapsible
            open={sidebarOpen}
            axis="x"
            openSize={224}
            closedSize={48}
            fade={false}
            unmountOnExit={false}
            transition={springs.sidebar}
          >
            <Container class={`w-full h-full ${GLASS_SIDEBAR_CLS}`}>
              <Stack class="w-full h-full overflow-hidden">
                {/* Compact Icon Rail — glides cleanly out left edge while crossfading */}
                <Motion
                  when={sidebarOpen.not()}
                  initial={{ opacity: 0, x: -48 }}
                  animate={{ opacity: 1, x: 0 }}
                  exit={{ opacity: 0, x: -48 }}
                  unmountOnExit
                  transition={springs.snappy}
                >
                  <Container class="w-12 h-full py-2.5">
                    <Column class="w-full h-full items-center gap-2">
                      <Tooltip content="Expand studio dock">
                        <KitButton
                          variant="ghost"
                          size="icon"
                          className="p-2 rounded-full hover:bg-[#101213]/6 dark:hover:bg-white/10"
                          onClick={setSidebarOpen.toggle}
                        >
                          <PiSidebarSimple className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                        </KitButton>
                      </Tooltip>
                      <KitDivider />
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
                      <KitDivider />
                      <Tooltip content="Toggle Light / Dark">
                        <KitButton
                          variant="ghost"
                          size="icon"
                          className="p-2 rounded-full hover:bg-[#101213]/6 dark:hover:bg-white/10"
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
                        </KitButton>
                      </Tooltip>
                    </Column>
                  </Container>
                </Motion>

                {/* Full Studio Dock — fixed w-56 inside clipped spring container for zero text squish */}
                <Motion
                  when={sidebarOpen}
                  initial={{ opacity: 0, x: -12 }}
                  animate={{ opacity: 1, x: 0 }}
                  exit={{ opacity: 0, x: -12 }}
                  unmountOnExit
                  transition={springs.sidebar}
                >
                  <Container class="w-56 h-full p-3">
                    <Column class="w-full h-full gap-3">
                      {/* Brand Header & Collapse Toggle */}
                      <Row class="w-full items-center px-1 pt-0.5">
                        <Row class="items-center gap-2.5">
                          <Container class="size-7 rounded-xl bg-[#006cec] dark:bg-[#1e89fd] justify-center content-center shadow-sm">
                            <PiFeather className="size-4 text-[#fbfcfd]" />
                          </Container>
                          <Column class="gap-0">
                            <Text
                              style={{ fontFamily: geist }}
                              class="text-sm font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
                            >
                              DrakiMark
                            </Text>
                            <Text
                              style={{ fontFamily: geist }}
                              class="text-[11px] text-[#5a5c60] dark:text-[#97989b]"
                            >
                              Markdown Studio
                            </Text>
                          </Column>
                        </Row>
                        <Spacer />
                        <Tooltip content="Compact dock">
                          <KitButton
                            variant="ghost"
                            size="icon"
                            className="rounded-full hover:bg-[#101213]/6 dark:hover:bg-white/10"
                            onClick={setSidebarOpen.toggle}
                          >
                            <PiSidebarSimple className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                          </KitButton>
                        </Tooltip>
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
                              style={{ fontFamily: geist }}
                              class="text-[10px] font-medium text-[#5a5c60] dark:text-[#97989b]"
                            >
                              Workspace
                            </Text>
                            <Text
                              style={{ fontFamily: geist }}
                              class="text-[13px] font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
                            >
                              {model.active_project()}
                            </Text>
                          </Column>
                          <Spacer />
                          <PiCaretRight className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                        </Row>
                      </Link>

                      <KitDivider />

                      {/* Studio Navigation */}
                      <Column class="w-full gap-1">
                        <Container class="px-3 py-0.5">
                          <Text
                            style={{ fontFamily: geist }}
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

                      <KitDivider />

                      {/* Appearance Segmented Capsule */}
                      <Row class="w-full items-center gap-2">
                        <Container class="p-0.5 rounded-full bg-[#101213]/7 dark:bg-white/11 border border-[#151618]/6 dark:border-white/10">
                          <Row class="items-center gap-0.5">
                            <Tooltip content="Light mode">
                              <KitButton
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
                              </KitButton>
                            </Tooltip>
                            <Tooltip content="Dark mode">
                              <KitButton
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
                              </KitButton>
                            </Tooltip>
                            <Tooltip content="System appearance">
                              <KitButton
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
                              </KitButton>
                            </Tooltip>
                          </Row>
                        </Container>
                        <Spacer />
                        <Container class="px-1.5 py-0.5 rounded-md bg-white/80 dark:bg-white/8 border border-[#151618]/8 dark:border-white/10">
                          <Text
                            style={{ fontFamily: geistMono }}
                            class="text-[10px] text-[#5a5c60] dark:text-[#97989b]"
                          >
                            GPUI
                          </Text>
                        </Container>
                      </Row>
                    </Column>
                  </Container>
                </Motion>
              </Stack>
            </Container>
          </Collapsible>
        </Container>

        <Container class="w-full h-full bg-white dark:bg-[#121315] transition-colors duration-200">
          {children}
        </Container>
      </Row>
    </Container>
  );
}
