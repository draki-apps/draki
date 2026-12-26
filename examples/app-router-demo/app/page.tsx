import {
  twMerge } from "tailwind-merge";
import { useUiState } from "@draki/core";
import { Motion } from "@draki/motion";
import { Button,
  Column,
  Container,
  Row,
  Text,
} from "@draki/core";
import { FiArrowDown, FiLoader } from "react-icons/fi";
import { mono } from "@/app/fonts";
import { NavLink } from "@/components/ui/nav_link";
import { Panel } from "@/components/ui/panel";

export default function HomePage() {
  const [visitsClicked, setVisitsClicked] = useUiState(0, "visitsClicked");

  return (
    <Column class="gap-4 w-full">
      <Motion
        initial={{ y: 16, scale: 0.98 }}
        animate={{ y: 0, scale: 1 }}
        transition={{ duration: 0.45, ease: [0.22, 1, 0.36, 1] }}
      >
        <Panel tone="neutral" className="p-6 w-full">
          <Text class="text-2xl font-bold text-neutral-900 dark:text-white transition-colors duration-200">
            Home Dashboard
          </Text>
          <Text
            class={twMerge(
              mono.className,
              "text-sm text-neutral-600 dark:text-neutral-400",
            )}
          >
            File-system route: app/page.tsx -&gt; Route::Home (zero page.rs!)
          </Text>
          <Text class="text-sm text-emerald-600 dark:text-emerald-400">
            Page-local counter: {visitsClicked} (resets when leaving page; root layout pins persist!)
          </Text>

          <Row class="gap-4 items-center">
            <Row class="gap-2 items-center">
              <FiLoader className="size-4 text-blue-600 dark:text-blue-400 animate-spin" />
              <Text class="text-xs text-neutral-600 dark:text-neutral-400">
                animate-spin (react-icons)
              </Text>
            </Row>
            <Row class="gap-2 items-center">
              <Container class="size-3 rounded-full bg-emerald-500 animate-pulse" />
              <Text class="text-xs text-emerald-600 dark:text-emerald-400 animate-pulse">
                animate-pulse
              </Text>
            </Row>
            <Row class="gap-2 items-center">
              <Motion
                animate={{ y: [0, -6, 0, -3, 0], scale: [1, 1.12, 1, 1.05, 1] }}
                transition={{
                  duration: 1.4,
                  times: [0, 0.25, 0.5, 0.75, 1],
                  repeat: Infinity,
                  ease: "easeInOut",
                }}
              >
                <FiArrowDown className="size-4 text-amber-600 dark:text-amber-400" />
              </Motion>
              <Text class="text-xs text-neutral-600 dark:text-neutral-400">
                Motion keyframes
              </Text>
            </Row>
          </Row>

          <Row class="gap-3 items-center">
            <Motion
              whileHover={{ scale: 1.04, y: -1 }}
              whileTap={{ scale: 0.96 }}
              transition={{ type: "spring", stiffness: 360, damping: 22 }}
            >
              <Button
                class="px-4 py-2 rounded-md bg-blue-600 text-white text-sm font-medium"
                onClick={setVisitsClicked.inc()}
              >
                Increment Local Counter
              </Button>
            </Motion>
            <NavLink variant="primary" href="/settings/general">
              Open General Settings
            </NavLink>
            <NavLink variant="tab" href="/settings/appearance">
              Jump to Appearance
            </NavLink>
          </Row>
        </Panel>
      </Motion>
    </Column>
  );
}
