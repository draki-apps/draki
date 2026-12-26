import {
  Column,
  Container,
  For,
  Row,
  ScrollArea,
  Spacer,
  Text,
  batch,
  useUiState,
} from "@draki/core";
import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle, UiInput } from "@draki/ui";
import { FiPlus, FiRefreshCw, FiTrash2 } from "react-icons/fi";
import { actions, model } from "./.draki/page.gen";
import { mono, sans } from "./fonts";

export default function OverviewPage() {
  const [draft, setDraft] = useUiState("", "draft");
  const [search, setSearch] = useUiState("", "search");

  const filteredTasks = model.tasks.filter((item) => item.containsCi(search));
  const filteredCount = filteredTasks.len();

  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-6 gap-5">
        <Column class="w-full gap-1">
          <Text
            data-testid="overview-heading"
            style={{ fontFamily: sans }}
            class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
          >
            Draki Full-Feature Showcase
          </Text>
          <Text class="text-sm text-zinc-500 dark:text-zinc-400">
            Pure Rust contracts (#[draki_model] / #[draki_actions]), async tasks, typed enums, and draki_ops view derivations.
          </Text>
        </Column>

        {/* 1. Contract Counter + Async Action + Typed Enum */}
        <Row class="w-full gap-4">
          <Card className="w-full">
            <CardHeader>
              <CardTitle>Contract State &amp; Enum</CardTitle>
              <CardDescription>GUI-free Rust #[draki_model] mutations</CardDescription>
            </CardHeader>
            <CardContent>
              <Row class="w-full items-center gap-3">
                <Text
                  data-testid="contract-count"
                  style={{ fontFamily: mono }}
                  class="text-xl font-bold text-blue-600 dark:text-blue-400"
                >
                  Count: {model.count}
                </Text>
                <Spacer />
                <Text
                  data-testid="contract-priority"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-zinc-700 dark:text-zinc-300"
                >
                  {model.priority_label()}
                </Text>
              </Row>
              <Row class="w-full gap-2">
                <Button data-testid="contract-inc-btn" onClick={actions.increment}>
                  +1
                </Button>
                <Button variant="secondary" data-testid="contract-dec-btn" onClick={actions.decrement}>
                  -1
                </Button>
                <Button variant="outline" data-testid="contract-reset-btn" onClick={actions.reset}>
                  Reset
                </Button>
                <Button variant="outline" data-testid="contract-priority-btn" onClick={actions.cyclePriority}>
                  Cycle Priority
                </Button>
              </Row>
            </CardContent>
          </Card>

          <Card className="w-full">
            <CardHeader>
              <CardTitle>Async Contract Action</CardTitle>
              <CardDescription>#[draki(then = &quot;on_sync_done&quot;)] future dispatch</CardDescription>
            </CardHeader>
            <CardContent>
              <Row class="w-full items-center gap-3">
                <Button data-testid="async-sync-btn" onClick={actions.syncRemote}>
                  <Row class="gap-1.5 items-center">
                    <FiRefreshCw className="size-3.5" />
                    <Text class="text-xs font-medium">Run Async Sync</Text>
                  </Row>
                </Button>
                <Text
                  data-testid="async-status"
                  style={{ fontFamily: mono }}
                  class="text-sm font-semibold text-emerald-700 dark:text-emerald-400"
                >
                  {model.sync_status}
                </Text>
              </Row>
            </CardContent>
          </Card>
        </Row>

        {/* 2. draki_ops filter + mixed contract/useUiState batch() */}
        <Card className="w-full">
          <CardHeader>
            <Row class="w-full items-center gap-2">
              <CardTitle>Task List (draki_ops + batch)</CardTitle>
              <Spacer />
              <Text
                data-testid="task-count-badge"
                style={{ fontFamily: mono }}
                class="text-xs font-semibold text-zinc-600 dark:text-zinc-300"
              >
                Showing {filteredCount} items
              </Text>
            </Row>
            <CardDescription>
              Filter tasks with fluent draki_ops containsCi() and add items via atomic mixed batch().
            </CardDescription>
          </CardHeader>
          <CardContent>
            <Row class="w-full gap-2 items-center">
              <Container class="w-full">
                <UiInput
                  data-testid="task-input"
                  value={draft}
                  placeholder="New task title..."
                  onChange={setDraft}
                  onSubmit={batch(actions.addTask(draft), setDraft.clear)}
                />
              </Container>
              <Button
                data-testid="task-add-btn"
                onClick={batch(actions.addTask(draft), setDraft.clear)}
              >
                <Row class="gap-1.5 items-center">
                  <FiPlus className="size-3.5" />
                  <Text class="text-xs font-medium">Add</Text>
                </Row>
              </Button>
              <Button
                variant="destructive"
                data-testid="task-pop-btn"
                onClick={actions.removeLastTask}
              >
                <Row class="gap-1.5 items-center">
                  <FiTrash2 className="size-3.5" />
                  <Text class="text-xs font-medium">Pop</Text>
                </Row>
              </Button>
            </Row>

            <UiInput
              data-testid="task-search-input"
              value={search}
              placeholder="Filter tasks (case-insensitive)..."
              onChange={setSearch}
            />

            <Column class="w-full gap-2">
              <For each={filteredTasks}>
                {(task) => (
                  <Container
                    data-testid="task-row"
                    class="w-full px-3.5 py-2.5 rounded-lg bg-zinc-50 dark:bg-zinc-950 border border-zinc-200 dark:border-zinc-800"
                  >
                    <Text data-testid="task-row-text" class="text-sm text-zinc-800 dark:text-zinc-100">
                      {task}
                    </Text>
                  </Container>
                )}
              </For>
            </Column>
          </CardContent>
        </Card>
      </Column>
    </ScrollArea>
  );
}
