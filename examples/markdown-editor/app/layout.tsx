import {
  Link,
  Motion,
  Show,
  useRoute,
  useTheme,
  useUiState,
  type LayoutProps,
  } from "@draki/core";
import { Column,
  Container,
  Divider,
  Row,
  Spacer,
  Text,
} from "@draki/core";
import {
  Button,
  Kbd,
  NavButton,
  Separator,
  Sidebar,
  SidebarFooter,
  SidebarHeader,
  SidebarItem,
  SidebarSection,
  UiTooltip,
} from "@draki/ui";
import type { IconType } from "react-icons";
import {
  FiChevronRight,
  FiEdit3,
  FiFeather,
  FiFolder,
  FiMonitor,
  FiMoon,
  FiSettings,
  FiSidebar,
  FiSun,
} from "react-icons/fi";
import { serif } from "@/app/fonts";
import { model } from "./.draki/layout.gen";

const ACTIVE_NAV_CLS =
  "data-[active]:bg-indigo-600 data-[active]:hover:bg-indigo-600 data-[active]:text-white dark:data-[active]:bg-indigo-500 dark:data-[active]:hover:bg-indigo-500 dark:data-[active]:text-white";
const NAV_ICON_CLS =
  "size-4 text-zinc-500 dark:text-zinc-400 data-[active]:text-white";
const THEME_BTN_CLS =
  "p-1.5 border border-transparent data-[active]:bg-white data-[active]:hover:bg-zinc-100 data-[active]:border-zinc-200 data-[active]:shadow-sm dark:data-[active]:bg-zinc-950 dark:data-[active]:hover:bg-zinc-900 dark:data-[active]:border-zinc-800";

function RailLink({
  active,
  href,
  label,
  icon: Icon,
}: {
  active: ReturnType<ReturnType<typeof useRoute>["is"]>;
  href: string;
  label: string;
  icon: IconType;
}) {
  return (
    <UiTooltip content={label} position="right">
      <NavButton
        href={href}
        variant="ghost"
        size="icon"
        data-active={active}
        className="data-[active]:bg-indigo-600 data-[active]:hover:bg-indigo-600 dark:data-[active]:bg-indigo-500 dark:data-[active]:hover:bg-indigo-500"
      >
        <Icon
          data-active={active}
          className="size-4 text-zinc-600 dark:text-zinc-400 data-[active]:text-white"
        />
      </NavButton>
    </UiTooltip>
  );
}

export default function RootLayout({ children }: LayoutProps) {
  const route = useRoute();
  const theme = useTheme();
  const [sidebarOpen, setSidebarOpen] = useUiState(true, "sidebarOpen");

  return (
    <Container class="w-full h-full bg-white dark:bg-zinc-950 transition-colors duration-200">
      <Row class="w-full h-full">
        {sidebarOpen.branch(
          <Sidebar>
            <SidebarHeader>
              <Row class="w-full items-center gap-2">
                <Motion
                  initial={{ x: -8, scale: 0.98 }}
                  animate={{ x: 0, scale: 1 }}
                  transition={{ duration: 0.25, ease: "easeOut" }}
                >
                  <Row class="items-center gap-2.5">
                    <Container class="size-7 rounded-lg bg-indigo-600 dark:bg-indigo-500 justify-center content-center">
                      <FiFeather className="size-4 text-white" />
                    </Container>
                    <Text
                      font={serif}
                      class="text-base font-bold text-zinc-950 dark:text-zinc-50"
                    >
                      DrakiMark
                    </Text>
                  </Row>
                </Motion>
                <Spacer />
                <UiTooltip content="Collapse sidebar" position="right">
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={setSidebarOpen.toggle}
                  >
                    <FiSidebar className="size-4 text-zinc-600 dark:text-zinc-400" />
                  </Button>
                </UiTooltip>
              </Row>
            </SidebarHeader>

            <Container class="w-full px-3 py-2.5">
              <Link
                href="/projects"
                class="w-full px-2.5 py-2 rounded-lg bg-white hover:bg-zinc-100 border border-zinc-200 dark:bg-zinc-900 dark:hover:bg-zinc-800 dark:border-zinc-800 transition-colors duration-200"
              >
                <Row class="w-full items-center gap-2">
                  <Container class="size-6 rounded-md bg-indigo-500/15 dark:bg-indigo-500/20 justify-center content-center">
                    <FiFolder className="size-3.5 text-indigo-600 dark:text-indigo-400" />
                  </Container>
                  <Column class="gap-0">
                    <Text class="text-[10px] font-medium text-zinc-500 dark:text-zinc-400">
                      Active Workspace
                    </Text>
                    <Text class="text-xs font-semibold text-zinc-900 dark:text-zinc-100">
                      {model.active_project()}
                    </Text>
                  </Column>
                  <Spacer />
                  <FiChevronRight className="size-3.5 text-zinc-400 dark:text-zinc-500" />
                </Row>
              </Link>
            </Container>

            <Separator />

            <SidebarSection title="WORKSPACE">
              <SidebarItem
                href="/"
                active={route.is("/")}
                className={ACTIVE_NAV_CLS}
                icon={
                  <FiEdit3
                    data-active={route.is("/")}
                    className={NAV_ICON_CLS}
                  />
                }
              >
                Editor
              </SidebarItem>
              <SidebarItem
                href="/projects"
                active={route.is("/projects")}
                className={ACTIVE_NAV_CLS}
                icon={
                  <FiFolder
                    data-active={route.is("/projects")}
                    className={NAV_ICON_CLS}
                  />
                }
              >
                Projects
              </SidebarItem>
              <SidebarItem
                href="/settings"
                active={route.is("/settings")}
                className={ACTIVE_NAV_CLS}
                icon={
                  <FiSettings
                    data-active={route.is("/settings")}
                    className={NAV_ICON_CLS}
                  />
                }
              >
                Settings
              </SidebarItem>
            </SidebarSection>

            <Spacer />

            <SidebarFooter>
              <Row class="w-full items-center gap-2">
                <Container class="p-0.5 rounded-lg bg-zinc-200/70 dark:bg-zinc-900 border border-zinc-200 dark:border-zinc-800">
                  <Row class="items-center gap-0.5">
                    <UiTooltip content="Light theme" position="top">
                      <Button
                        variant="ghost"
                        size="icon"
                        data-active={theme.isLight}
                        className={THEME_BTN_CLS}
                        onClick={theme.set("light")}
                      >
                        <FiSun
                          data-active={theme.isLight}
                          className="size-3.5 text-zinc-500 dark:text-zinc-400 data-[active]:text-amber-500"
                        />
                      </Button>
                    </UiTooltip>
                    <UiTooltip content="Dark theme" position="top">
                      <Button
                        variant="ghost"
                        size="icon"
                        data-active={theme.isDark}
                        className={THEME_BTN_CLS}
                        onClick={theme.set("dark")}
                      >
                        <FiMoon
                          data-active={theme.isDark}
                          className="size-3.5 text-zinc-500 dark:text-zinc-400 data-[active]:text-indigo-400"
                        />
                      </Button>
                    </UiTooltip>
                    <UiTooltip content="System theme" position="top">
                      <Button
                        variant="ghost"
                        size="icon"
                        data-active={theme.isSystem}
                        className={THEME_BTN_CLS}
                        onClick={theme.set("system")}
                      >
                        <FiMonitor
                          data-active={theme.isSystem}
                          className="size-3.5 text-zinc-500 dark:text-zinc-400 data-[active]:text-zinc-900 dark:data-[active]:text-zinc-100"
                        />
                      </Button>
                    </UiTooltip>
                  </Row>
                </Container>
                <Spacer />
                <Kbd>Alt+←/→</Kbd>
              </Row>
            </SidebarFooter>
          </Sidebar>,
          <Row class="h-full">
            <Container class="w-[52px] h-full bg-zinc-50 dark:bg-zinc-950 transition-colors duration-200">
              <Column class="w-full h-full items-center py-3 gap-2">
                <UiTooltip content="Expand sidebar" position="right">
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={setSidebarOpen.toggle}
                  >
                    <FiSidebar className="size-4 text-zinc-600 dark:text-zinc-400" />
                  </Button>
                </UiTooltip>
                <Separator />
                <RailLink
                  active={route.is("/")}
                  href="/"
                  label="Editor"
                  icon={FiEdit3}
                />
                <RailLink
                  active={route.is("/projects")}
                  href="/projects"
                  label="Projects"
                  icon={FiFolder}
                />
                <RailLink
                  active={route.is("/settings")}
                  href="/settings"
                  label="Settings"
                  icon={FiSettings}
                />
                <Spacer />
                <Separator />
                <UiTooltip content="Toggle theme" position="right">
                  <Button variant="ghost" size="icon" onClick={theme.toggle}>
                    <Show
                      when={theme.isDark}
                      fallback={
                        <FiMoon className="size-4 text-zinc-600 dark:text-zinc-400" />
                      }
                    >
                      <FiSun className="size-4 text-amber-400" />
                    </Show>
                  </Button>
                </UiTooltip>
              </Column>
            </Container>
            <Divider orientation="vertical" />
          </Row>,
        )}

        <Container class="w-full h-full bg-white dark:bg-zinc-950 transition-colors duration-200">
          {children}
        </Container>
      </Row>
    </Container>
  );
}
