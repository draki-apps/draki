import {
  useParams,
  useUiState,
  useWindowTitle } from "@draki/core";
import { Button,
  Column,
  Container,
  Row,
  Text,
} from "@draki/core";
import { NavLink } from "@/components/ui/nav_link";
import { Panel } from "@/components/ui/panel";
import { actions, model } from "./.draki/page.gen";

export default function SettingsSectionPage() {
  const params = useParams<{ section: string }>();
  useWindowTitle("Settings · ", params.section);
  const [enabled, setEnabled] = useUiState(true, "enabled");

  return (
    <Panel tone="neutral" className="p-0 w-full max-w-2xl overflow-hidden">
      <Container class="w-full px-6 py-4 rounded-t-xl bg-blue-500/15 border border-blue-500/20">
        <Row class="gap-3 items-center flex-wrap">
          <Text class="text-xl font-bold text-neutral-900 dark:text-white">
            Section: {params.section}
          </Text>
          {model.loading.branch(
            <Container class="px-2 py-1 rounded-full bg-sky-500/20">
              <Text class="text-xs font-medium text-sky-700 dark:text-sky-300">
                Loading...
              </Text>
            </Container>,
            <Container class="px-2 py-1 rounded-full bg-indigo-500/20 border border-indigo-400/30">
              <Text class="text-xs font-medium text-indigo-700 dark:text-indigo-300">
                {model.badge}
              </Text>
            </Container>,
          )}
        </Row>
      </Container>

      <Column class="p-6 gap-4 w-full">
        {model.has_error.branch(
          <Text class="text-sm text-rose-600 dark:text-rose-400">
            Error: {model.error}
          </Text>,
          <Text class="text-sm leading-relaxed text-neutral-600 dark:text-neutral-300">
            {model.description}
          </Text>,
        )}

        {enabled.branch(
          <Container class="px-3 py-2 rounded-lg bg-emerald-500/15 border border-emerald-500/30">
            <Text class="text-sm text-emerald-700 dark:text-emerald-300">
              Status: Active for {params.section}
            </Text>
          </Container>,
          <Container class="px-3 py-2 rounded-lg bg-amber-500/15 border border-amber-500/30">
            <Text class="text-sm text-amber-700 dark:text-amber-300">
              Status: Disabled for {params.section}
            </Text>
          </Container>,
        )}

        <Row class="gap-3 items-center flex-wrap">
          <Button
            class="px-4 py-2 rounded-md bg-blue-600 hover:bg-blue-500 text-white text-sm font-medium"
            onClick={setEnabled.toggle}
          >
            Toggle Section Flag
          </Button>
          <Button
            class="px-3 py-2 rounded-md bg-slate-500/20 hover:bg-slate-500/30 text-neutral-800 dark:text-neutral-200 text-sm"
            disabled={model.loading}
            onClick={actions.reload}
          >
            Reload Section
          </Button>
          <NavLink variant="ghost" back>
            Back
          </NavLink>
          <NavLink variant="ghost" href="/">
            Return Home
          </NavLink>
        </Row>
      </Column>
    </Panel>
  );
}
