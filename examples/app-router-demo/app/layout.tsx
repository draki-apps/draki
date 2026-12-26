import {
  Show,
  usePathname,
  useRoute,
  useTheme,
  useUiState,
  useWindowTitle,
  type LayoutProps,
  type RawHNode,
} from "@draki/core";
import { Motion } from "@draki/motion";
import {
  Button,
  Column,
  Container,
  Row,
  ScrollArea,
  Text,
  Tooltip,
} from "@draki/core";
import {
  FiArrowLeft,
  FiArrowRight,
  FiBookmark,
  FiGrid,
  FiHome,
  FiMonitor,
  FiMoon,
  FiSettings,
  FiSidebar,
  FiSliders,
  FiSun,
  FiType,
  FiZap,
} from "react-icons/fi";
import { mono } from "@/app/fonts";
import { Breadcrumb } from "@/components/ui/breadcrumb";
import { NavLink } from "@/components/ui/nav_link";

export default function RootLayout({
  children,
  inspector,
}: LayoutProps<{ inspector: RawHNode }>) {
  const [sidebarOpen, setSidebarOpen] = useUiState(true, "sidebarOpen");
  const [pinCount, setPinCount] = useUiState(0, "pinCount");
  const pathname = usePathname();
  useWindowTitle("Draki — ", pathname);
  const route = useRoute();
  const theme = useTheme();

  return (
    <Container class="w-full h-full bg-neutral-50 dark:bg-neutral-950 transition-colors duration-200 ease-in-out">
      <Row class="w-full h-full">
        <Show
          when={sidebarOpen}
          fallback={
            <Container class="w-16 h-full p-3 bg-white border-neutral-200 dark:bg-neutral-900 dark:border-neutral-800 border transition-colors duration-200">
              <Tooltip content="Expand Sidebar" position="right" gap={8}>
                <Button
                  class="px-2 py-2 rounded-md bg-neutral-200 text-neutral-800 dark:bg-neutral-800 dark:text-neutral-100 text-xs transition-colors duration-200"
                  onClick={setSidebarOpen.toggle}
                >
                  <FiSidebar className="size-4 text-neutral-800 dark:text-neutral-100" />
                </Button>
              </Tooltip>
            </Container>
          }
        >
          <Container class="w-60 h-full p-4 bg-white border-neutral-200 dark:bg-neutral-900 dark:border-neutral-800 border transition-colors duration-200">
            <Column class="gap-3 w-full">
              <Text class="text-lg font-bold text-neutral-900 dark:text-white transition-colors duration-200">
                Draki
              </Text>
              <Text
                style={{ fontFamily: mono }}
                class="text-xs text-blue-600 dark:text-blue-300 transition-colors duration-200"
              >
                URL: {pathname}
              </Text>
              <Text class="text-xs text-neutral-600 dark:text-neutral-400">
                Theme: {theme.current} | pins: {pinCount}
              </Text>

              <Motion transition={{ staggerChildren: 0.06, delayChildren: 0.04 }}>
                <Column class="gap-2 w-full">
                  <Motion
                    initial={{ x: -14 }}
                    animate={{ x: 0 }}
                    transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
                  >
                    <NavLink href="/">
                      <Row class="gap-2 items-center">
                        <FiHome className="size-4" />
                        <Text class="text-sm font-medium">Home</Text>
                      </Row>
                    </NavLink>
                  </Motion>
                  <Motion
                    initial={{ x: -14 }}
                    animate={{ x: 0 }}
                    transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
                  >
                    <NavLink href="/motion">
                      <Row class="gap-2 items-center">
                        <FiZap className="size-4" />
                        <Text class="text-sm font-medium">Animations</Text>
                      </Row>
                    </NavLink>
                  </Motion>
                  <Motion
                    initial={{ x: -14 }}
                    animate={{ x: 0 }}
                    transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
                  >
                    <NavLink href="/fonts">
                      <Row class="gap-2 items-center">
                        <FiType className="size-4" />
                        <Text class="text-sm font-medium">Fontsource</Text>
                      </Row>
                    </NavLink>
                  </Motion>
                  <Motion
                    initial={{ x: -14 }}
                    animate={{ x: 0 }}
                    transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
                  >
                    <NavLink href="/icons">
                      <Row class="gap-2 items-center">
                        <FiGrid className="size-4" />
                        <Text class="text-sm font-medium">React Icons</Text>
                      </Row>
                    </NavLink>
                  </Motion>
                  <Motion
                    initial={{ x: -14 }}
                    animate={{ x: 0 }}
                    transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
                  >
                    <NavLink href="/widgets">
                      <Row class="gap-2 items-center">
                        <FiSliders className="size-4" />
                        <Text class="text-sm font-medium">Native Widgets</Text>
                      </Row>
                    </NavLink>
                  </Motion>
                  <Motion
                    initial={{ x: -14 }}
                    animate={{ x: 0 }}
                    transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
                  >
                    <NavLink href="/settings/general?tab=workspace">
                      <Row class="gap-2 items-center">
                        <FiSettings className="size-4" />
                        <Text class="text-sm font-medium">Settings: General</Text>
                      </Row>
                    </NavLink>
                  </Motion>
                  <Motion
                    initial={{ x: -14 }}
                    animate={{ x: 0 }}
                    transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
                  >
                    <NavLink href="/settings/appearance?tab=theme">
                      <Row class="gap-2 items-center">
                        <FiSettings className="size-4" />
                        <Text class="text-sm font-medium">Settings: Appearance</Text>
                      </Row>
                    </NavLink>
                  </Motion>
                  <Motion
                    initial={{ x: -14 }}
                    animate={{ x: 0 }}
                    transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
                  >
                    <NavLink href="/settings/security?tab=keys">
                      <Row class="gap-2 items-center">
                        <FiSettings className="size-4" />
                        <Text class="text-sm font-medium">Settings: Security</Text>
                      </Row>
                    </NavLink>
                  </Motion>
                  <Row class="gap-2">
                    <Show when={route.canGoBack}>
                      <Tooltip content="Back (Alt + Left)" position="top" gap={6}>
                        <NavLink variant="ghost" back>
                          <Row class="gap-1 items-center">
                            <FiArrowLeft className="size-3" />
                            <Text class="text-xs">Back</Text>
                          </Row>
                        </NavLink>
                      </Tooltip>
                    </Show>
                    <Show when={route.canGoForward}>
                      <Tooltip content="Forward (Alt + Right)" position="top" gap={6}>
                        <NavLink variant="ghost" forward>
                          <Row class="gap-1 items-center">
                            <Text class="text-xs">Forward</Text>
                            <FiArrowRight className="size-3" />
                          </Row>
                        </NavLink>
                      </Tooltip>
                    </Show>
                  </Row>
                </Column>
              </Motion>

              <Column class="gap-2 w-full">
                <Button
                  class="w-full px-3 py-2 rounded-md bg-amber-100 hover:bg-amber-200 border border-amber-300 text-amber-900 dark:bg-slate-800 dark:hover:bg-slate-700 dark:border-slate-600 dark:text-amber-300 text-xs font-semibold transition-colors duration-200"
                  onClick={theme.toggle}
                >
                  <Show
                    when={theme.isDark}
                    fallback={
                      <Row class="gap-2 items-center">
                        <FiMoon className="size-4 text-amber-900" />
                        <Text class="text-xs font-semibold text-amber-900">
                          Switch to Dark
                        </Text>
                      </Row>
                    }
                  >
                    <Row class="gap-2 items-center">
                      <FiSun className="size-4 text-amber-300" />
                      <Text class="text-xs font-semibold text-amber-300">
                        Switch to Light
                      </Text>
                    </Row>
                  </Show>
                </Button>
                <Tooltip
                  content="Follow OS light/dark theme via iced::system::theme_changes()"
                  position="right"
                  gap={8}
                >
                  <Button
                    class="w-full px-3 py-2 rounded-md bg-indigo-50 hover:bg-indigo-100 border border-indigo-200 text-indigo-800 dark:bg-indigo-950 dark:hover:bg-indigo-900 dark:border-indigo-800 dark:text-indigo-200 text-xs font-semibold transition-colors duration-200"
                    onClick={theme.setSystem}
                  >
                    <Row class="gap-2 items-center">
                      <FiMonitor className="size-4" />
                      <Show
                        when={theme.isSystem}
                        fallback={<Text class="text-xs font-semibold">Follow System</Text>}
                      >
                        <Text class="text-xs font-semibold">System (Active)</Text>
                      </Show>
                    </Row>
                  </Button>
                </Tooltip>
                <Button
                  class="w-full px-3 py-2 rounded-md bg-emerald-600 hover:bg-emerald-500 text-white text-xs font-semibold"
                  onClick={setPinCount.inc()}
                >
                  <Row class="gap-2 items-center">
                    <FiBookmark className="size-4 text-white" />
                    <Text class="text-xs font-semibold text-white">
                      Pin Counter (+1)
                    </Text>
                  </Row>
                </Button>
                <Button
                  class="w-full px-3 py-2 rounded-md bg-neutral-100 hover:bg-neutral-200 border border-neutral-300 text-neutral-700 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:border-neutral-700 dark:text-neutral-300 text-xs transition-colors duration-200"
                  onClick={setSidebarOpen.toggle}
                >
                  <Row class="gap-2 items-center">
                    <FiSidebar className="size-4 text-neutral-700 dark:text-neutral-300" />
                    <Text class="text-xs text-neutral-700 dark:text-neutral-300">
                      Collapse Sidebar
                    </Text>
                  </Row>
                </Button>
              </Column>
            </Column>
          </Container>
        </Show>

        <Container class="w-full h-full p-6">
          <ScrollArea class="w-full h-full">
            <Column class="gap-4 w-full">
              <Breadcrumb />
              {children}
            </Column>
          </ScrollArea>
        </Container>

        {inspector}
      </Row>
    </Container>
  );
}
