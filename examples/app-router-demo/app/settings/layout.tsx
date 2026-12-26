import {
  Show,
  useSearchParams,
  useUiState,
  type LayoutProps } from "@draki/core";
import { Button,
  Column,
  Row,
  Text,
} from "@draki/core";
import { NavLink } from "@/components/ui/nav_link";
import { Panel } from "@/components/ui/panel";

export default function SettingsLayout({ children }: LayoutProps) {
  const [dirtyChanges, setDirtyChanges] = useUiState(0, "dirtyChanges");
  const searchParams = useSearchParams();

  return (
    <Column class="gap-4 w-full">
      <Panel tone="elevated" className="p-4 w-full">
        <Text class="text-lg font-bold text-slate-900 dark:text-white">
          Settings Workspace
        </Text>
        <Text class="text-xs text-slate-600 dark:text-slate-400">
          Nested layout (app/settings/layout.tsx) — dirty drafts persisted across tabs: {dirtyChanges}
        </Text>
        <Show when={searchParams.has("tab")}>
          <Text class="text-xs text-blue-600 dark:text-blue-300">
            Active query tab: {searchParams.get("tab")}
          </Text>
        </Show>

        <Row class="gap-2 items-center">
          <NavLink variant="tab" href="/settings/general?tab=workspace" replace>
            General
          </NavLink>
          <NavLink variant="tab" href="/settings/appearance?tab=theme" replace>
            Appearance
          </NavLink>
          <NavLink variant="tab" href="/settings/security?tab=keys" replace>
            Security
          </NavLink>
          <Button
            class="px-3 py-2 rounded-md bg-amber-100 hover:bg-amber-200 text-amber-900 dark:bg-amber-800 dark:hover:bg-amber-500 dark:text-amber-300 text-xs font-medium"
            onClick={setDirtyChanges.inc()}
          >
            +1 Draft
          </Button>
          <Button
            class="px-3 py-2 rounded-md bg-neutral-200 hover:bg-neutral-300 text-neutral-700 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:text-neutral-300 text-xs"
            onClick={setDirtyChanges.reset}
          >
            Reset Drafts
          </Button>
        </Row>
      </Panel>

      {children}
    </Column>
  );
}
