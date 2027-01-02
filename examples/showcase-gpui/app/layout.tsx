import {
  Column,
  Container,
  Divider,
  Row,
  Show,
  Spacer,
  Text,
  useRoute,
  useTheme,
  useUiState,
  useWindowTitle,
  type DrakiChild,
} from "@draki/core";
import { Collapsible } from "@draki/motion";
import { KitBadge, KitButton, KitSidebarItem } from "@draki/gpui-kit";
import {
  FiBarChart2,
  FiBookOpen,
  FiCheckSquare,
  FiColumns,
  FiCompass,
  FiHome,
  FiLayers,
  FiLayout,
  FiMoon,
  FiSidebar,
  FiSliders,
  FiSun,
  FiZap,
} from "react-icons/fi";
import { mono, sans } from "./fonts";

export default function RootLayout({
  children,
  inspector,
}: {
  children: DrakiChild;
  inspector: DrakiChild;
}) {
  const [sidebarOpen, setSidebarOpen] = useUiState(true, "sidebarOpen");
  const [inspectorOpen, setInspectorOpen] = useUiState(true, "inspectorOpen");
  const route = useRoute();
  const theme = useTheme();

  useWindowTitle("Draki Showcase (GPUI) · ", route.pathname);

  return (
    <Container class="w-full h-full bg-zinc-50 dark:bg-zinc-950">
      <Row class="w-full h-full">
      <Collapsible
        axis="x"
        open={sidebarOpen}
        closedSize={64}
        openSize={236}
      >
        <Container
          data-testid="sidebar-panel"
          class="w-full h-full bg-white dark:bg-zinc-900 border-r border-zinc-200 dark:border-zinc-800 p-3"
        >
          <Column class="w-full h-full gap-2">
            <Row class="w-full items-center gap-2 pb-2">
              <KitButton
                variant="glass"
                size="icon"
                data-testid="toggle-sidebar-btn"
                onClick={setSidebarOpen.toggle}
              >
                <FiSidebar className="size-4 text-zinc-700 dark:text-zinc-200" />
              </KitButton>
              <Show when={sidebarOpen}>
                <Text style={{ fontFamily: sans }} class="text-sm font-bold text-zinc-900 dark:text-zinc-50 whitespace-nowrap">
                  Draki GPUI
                </Text>
              </Show>
            </Row>

            <Divider />

            <Show
              when={sidebarOpen}
              fallback={
                <Column class="w-full gap-1.5 items-center pt-1">
                  <KitBadge variant="glass" data-testid="sidebar-collapsed-badge">
                    Rail
                  </KitBadge>
                </Column>
              }
            >
              <Column class="w-full gap-1 pt-1">
                <KitSidebarItem
                  href="/"
                  data-testid="nav-overview"
                  active={route.is("/")}
                  icon={<FiHome className="size-3.5 text-blue-600 dark:text-blue-400" />}
                >
                  Overview &amp; Contracts
                </KitSidebarItem>
                <KitSidebarItem
                  href="/forms"
                  data-testid="nav-forms"
                  active={route.is("/forms")}
                  icon={<FiCheckSquare className="size-3.5 text-emerald-600 dark:text-emerald-400" />}
                >
                  Forms &amp; Batch
                </KitSidebarItem>
                <KitSidebarItem
                  href="/overlays"
                  data-testid="nav-overlays"
                  active={route.is("/overlays")}
                  icon={<FiLayers className="size-3.5 text-indigo-600 dark:text-indigo-400" />}
                >
                  Overlays &amp; Tabs
                </KitSidebarItem>
                <KitSidebarItem
                  href="/motion"
                  data-testid="nav-motion"
                  active={route.is("/motion")}
                  icon={<FiZap className="size-3.5 text-amber-600 dark:text-amber-400" />}
                >
                  Motion &amp; Media
                </KitSidebarItem>
                <KitSidebarItem
                  href="/mdx"
                  data-testid="nav-mdx"
                  active={route.is("/mdx")}
                  icon={<FiBookOpen className="size-3.5 text-violet-600 dark:text-violet-400" />}
                >
                  MDX &amp; Shiki
                </KitSidebarItem>
                <KitSidebarItem
                  href="/items/alpha?tab=details"
                  data-testid="nav-items"
                  active={route.startsWith("/items")}
                  icon={<FiCompass className="size-3.5 text-cyan-600 dark:text-cyan-400" />}
                >
                  Dynamic Route
                </KitSidebarItem>
                <KitSidebarItem
                  href="/plugins"
                  data-testid="nav-plugins"
                  active={route.is("/plugins")}
                  icon={<FiSliders className="size-3.5 text-rose-600 dark:text-rose-400" />}
                >
                  OS Plugins
                </KitSidebarItem>
                <KitSidebarItem
                  href="/charts"
                  data-testid="nav-charts"
                  active={route.is("/charts")}
                  icon={<FiBarChart2 className="size-3.5 text-sky-600 dark:text-sky-400" />}
                >
                  Charts &amp; Data
                </KitSidebarItem>
                <KitSidebarItem
                  href="/parity"
                  data-testid="nav-parity"
                  active={route.is("/parity")}
                  icon={<FiColumns className="size-3.5 text-fuchsia-600 dark:text-fuchsia-400" />}
                >
                  Engine Parity
                </KitSidebarItem>
                <KitSidebarItem
                  href="/studio"
                  data-testid="nav-studio"
                  active={route.is("/studio")}
                  icon={<FiLayout className="size-3.5 text-teal-600 dark:text-teal-400" />}
                >
                  GPUI Glass Studio
                </KitSidebarItem>
              </Column>
            </Show>

            <Spacer />
            <Divider />

            <Show when={sidebarOpen}>
              <Text style={{ fontFamily: mono }} class="text-[11px] text-zinc-500 dark:text-zinc-400 whitespace-nowrap">
                Zero-JS · GPUI 0.3
              </Text>
            </Show>
          </Column>
        </Container>
      </Collapsible>

      <Column class="flex-1 min-w-0 h-full">
        <Container class="w-full pl-5 pr-24 py-3 bg-white dark:bg-zinc-900 border-b border-zinc-200 dark:border-zinc-800">
          <Row class="w-full items-center gap-3">
            <Text style={{ fontFamily: sans }} class="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
              Showcase
            </Text>
            <Container class="px-2.5 py-0.5 rounded-full bg-zinc-100 dark:bg-zinc-800 border border-zinc-200 dark:border-zinc-700">
              <Text
                data-testid="current-route-badge"
                style={{ fontFamily: mono }}
                class="text-xs font-medium text-zinc-700 dark:text-zinc-200"
              >
                {route.pathname}
              </Text>
            </Container>

            <Spacer />

            <Container class="px-2.5 py-0.5 rounded-full bg-blue-50 dark:bg-blue-950 border border-blue-200 dark:border-blue-800">
              <Text
                data-testid="theme-badge"
                style={{ fontFamily: mono }}
                class="text-xs font-semibold text-blue-700 dark:text-blue-300"
              >
                {theme.current}
              </Text>
            </Container>

            <KitButton
              variant="glass"
              size="sm"
              data-testid="theme-toggle-btn"
              onClick={theme.toggle}
            >
              <Row class="gap-1.5 items-center">
                <Show when={theme.isDark} fallback={<FiMoon className="size-3.5" />}>
                  <FiSun className="size-3.5" />
                </Show>
                <Text class="text-xs">Theme</Text>
              </Row>
            </KitButton>

            <KitButton
              variant="glass"
              size="sm"
              data-testid="toggle-inspector-btn"
              onClick={setInspectorOpen.toggle}
            >
              <Row class="gap-1.5 items-center">
                <FiColumns className="size-3.5" />
                <Text class="text-xs">Slot</Text>
              </Row>
            </KitButton>
          </Row>
        </Container>

        <Row class="w-full flex-1 min-h-0">
          <Container class="flex-1 min-w-0 h-full">{children}</Container>
          <Show when={inspectorOpen}>
            <Container
              data-testid="parallel-inspector"
              class="w-60 shrink-0 h-full bg-white dark:bg-zinc-900 border-l border-zinc-200 dark:border-zinc-800 p-4"
            >
              {inspector}
            </Container>
          </Show>
        </Row>
      </Column>
      </Row>
    </Container>
  );
}
