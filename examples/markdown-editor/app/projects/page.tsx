import {
  Motion,
  batch,
  useUiState,
  useWindowTitle } from "@draki/core";
import {
  Column,
  Container,
  Row,
  ScrollArea,
  Spacer,
  Stack,
  Text,
} from "@draki/core";
import {
  Alert,
  AreaChart,
  Badge,
  BarChart,
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbSeparator,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
  ChartCard,
  Dialog,
  DonutChart,
  EmptyState,
  Label,
  NavButton,
  Separator,
  Sparkline,
  TabTrigger,
  Tabs,
  UiInput,
  UiSelect,
} from "@draki/ui";
import {
  FiArrowRight,
  FiBarChart2,
  FiBookmark,
  FiCheck,
  FiFileText,
  FiFolder,
  FiInfo,
  FiPlus,
  FiSearch,
} from "react-icons/fi";
import { inter, mono } from "@/app/fonts";
import { actions, model } from "./.draki/page.gen";

const WEEKLY_ACTIVITY = [
  { day: "Mon", words: 420, edits: 110 },
  { day: "Tue", words: 680, edits: 190 },
  { day: "Wed", words: 540, edits: 150 },
  { day: "Thu", words: 890, edits: 240 },
  { day: "Fri", words: 1120, edits: 320 },
  { day: "Sat", words: 760, edits: 210 },
  { day: "Sun", words: 1340, edits: 380 },
] as const;

const PROJECT_TEMPLATES = [
  "Empty Workspace",
  "Documentation Kit",
  "Technical RFC",
] as const;

export default function ProjectsPage() {
  useWindowTitle("DrakiMark · Projects");

  const [query, setQuery] = useUiState("", "query");
  const [filterTab, setFilterTab] = useUiState<"all" | "pinned">(
    "all",
    "filterTab",
  );
  const [createOpen, setCreateOpen] = useUiState(false, "createOpen");
  const [draftName, setDraftName] = useUiState("", "draftName");
  const [draftDesc, setDraftDesc] = useUiState("", "draftDesc");
  const [draftTemplate, setDraftTemplate] = useUiState(
    "Documentation Kit",
    "draftTemplate",
  );

  const trimmedQuery = query.trim();
  const visibleProjects = model.projects.filter((p) =>
    trimmedQuery
      .isEmpty()
      .or(p.containsCi(trimmedQuery))
      .and(filterTab.eq("all").or(model.is_pinned(p))),
  );

  return (
    <Stack class="w-full h-full">
      <ScrollArea class="w-full h-full">
        <Column class="w-full p-6 gap-5">
          {/* Top Breadcrumb & Action Bar */}
          <Row class="w-full gap-4 items-center flex-wrap">
            <Column class="gap-1">
              <Breadcrumb>
                <BreadcrumbItem href="/">DrakiMark</BreadcrumbItem>
                <BreadcrumbSeparator />
                <BreadcrumbItem current>Projects</BreadcrumbItem>
              </Breadcrumb>
              <Row class="gap-2 items-center">
                <Text
                  font={inter}
                  class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
                >
                  Project Workspaces
                </Text>
                <Badge variant="secondary">
                  {model.projects.len()} vaults
                </Badge>
              </Row>
            </Column>

            <Spacer />

            <Row class="gap-2 items-center flex-wrap">
              <Container class="px-3 py-1 rounded-md bg-white border border-zinc-200 dark:bg-zinc-950 dark:border-zinc-800">
                <Row class="gap-2 items-center">
                  <FiSearch className="size-4 text-zinc-400 dark:text-zinc-500" />
                  <UiInput
                    placeholder="Search workspaces..."
                    value={query}
                    onChange={setQuery}
                    className="w-48 px-1 py-1 bg-transparent border-0 dark:bg-transparent"
                  />
                </Row>
              </Container>

              <Tabs>
                <TabTrigger
                  active={filterTab.eq("all")}
                  onClick={setFilterTab("all")}
                >
                  All
                </TabTrigger>
                <TabTrigger
                  active={filterTab.eq("pinned")}
                  onClick={setFilterTab("pinned")}
                >
                  Pinned
                </TabTrigger>
              </Tabs>

              <Button
                variant="default"
                size="sm"
                onClick={setCreateOpen(true)}
              >
                <Row class="gap-1.5 items-center">
                  <FiPlus className="size-3.5 text-zinc-50 dark:text-zinc-900" />
                  <Text class="text-xs font-medium text-zinc-50 dark:text-zinc-900">
                    New Project
                  </Text>
                </Row>
              </Button>
            </Row>
          </Row>

          {/* Workspace Overview KPI Summary Cards */}
          <Motion
            initial={{ y: 10, scale: 0.99 }}
            animate={{ y: 0, scale: 1 }}
            transition={{ duration: 0.25, ease: "easeOut" }}
          >
            <Row class="w-full gap-4">
              <Card className="w-full">
                <CardHeader className="pb-2">
                  <Row class="w-full items-center">
                    <CardDescription>Active Projects</CardDescription>
                    <Spacer />
                    <Container class="p-2 rounded-lg bg-indigo-500/10 dark:bg-indigo-500/20">
                      <FiFolder className="size-4 text-indigo-600 dark:text-indigo-400" />
                    </Container>
                  </Row>
                </CardHeader>
                <CardContent className="gap-1">
                  <Text
                    font={inter}
                    class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
                  >
                    {model.projects.len()}
                  </Text>
                  <Text
                    font={mono}
                    class="text-xs text-zinc-500 dark:text-zinc-400"
                  >
                    Synced local vaults
                  </Text>
                  <Sparkline
                    values={[2, 2, 3, 3, 4, 4]}
                    color="indigo-500"
                    darkColor="indigo-400"
                    height={34}
                  />
                </CardContent>
              </Card>

              <Card className="w-full">
                <CardHeader className="pb-2">
                  <Row class="w-full items-center">
                    <CardDescription>Markdown Notes</CardDescription>
                    <Spacer />
                    <Container class="p-2 rounded-lg bg-emerald-500/10 dark:bg-emerald-500/20">
                      <FiFileText className="size-4 text-emerald-600 dark:text-emerald-400" />
                    </Container>
                  </Row>
                </CardHeader>
                <CardContent className="gap-1">
                  <Text
                    font={inter}
                    class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
                  >
                    {model.total_notes()}
                  </Text>
                  <Text
                    font={mono}
                    class="text-xs text-zinc-500 dark:text-zinc-400"
                  >
                    CommonMark documents
                  </Text>
                  <Sparkline
                    values={[3, 4, 5, 6, 7, 8]}
                    color="emerald-500"
                    darkColor="emerald-400"
                    height={34}
                  />
                </CardContent>
              </Card>

              <Card className="w-full">
                <CardHeader className="pb-2">
                  <Row class="w-full items-center">
                    <CardDescription>Total Words</CardDescription>
                    <Spacer />
                    <Container class="p-2 rounded-lg bg-amber-500/10 dark:bg-amber-500/20">
                      <FiBarChart2 className="size-4 text-amber-600 dark:text-amber-400" />
                    </Container>
                  </Row>
                </CardHeader>
                <CardContent className="gap-1">
                  <Text
                    font={inter}
                    class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
                  >
                    {model.total_words()}
                  </Text>
                  <Text
                    font={mono}
                    class="text-xs text-zinc-500 dark:text-zinc-400"
                  >
                    Indexed by native Rust
                  </Text>
                  <Sparkline
                    values={[420, 680, 540, 890, 1120, 1340]}
                    color="amber-500"
                    darkColor="amber-400"
                    height={34}
                  />
                </CardContent>
              </Card>
            </Row>
          </Motion>

          {/* Native GPU Canvas Analytics Charts (Shadcn @draki/ui) */}
          <Row class="w-full gap-4">
            <ChartCard
              title="Writing Velocity (7d)"
              description="Smooth AreaChart rendered natively on Iced GPU Canvas with hover crosshair"
              badge={<Badge variant="success">Interactive</Badge>}
            >
              <AreaChart
                data={WEEKLY_ACTIVITY}
                labelKey="day"
                height={200}
                series={[
                  {
                    dataKey: "words",
                    label: "Words",
                    color: "indigo-500",
                    darkColor: "indigo-400",
                  },
                  {
                    dataKey: "edits",
                    label: "Edits",
                    color: "emerald-500",
                    darkColor: "emerald-400",
                  },
                ]}
              />
            </ChartCard>

            <ChartCard
              title="Words per Workspace"
              description="Live Rust model getters — updates automatically when projects change"
              badge={
                <Badge variant="secondary">
                  {model.projects.len()} vaults
                </Badge>
              }
            >
              <BarChart
                labels={model.projects}
                height={200}
                series={[
                  {
                    label: "Words",
                    values: model.word_counts(),
                    color: "indigo-500",
                    darkColor: "indigo-400",
                  },
                  {
                    label: "Notes",
                    values: model.note_counts(),
                    color: "amber-500",
                    darkColor: "amber-400",
                  },
                ]}
              />
            </ChartCard>
          </Row>

          <ChartCard
            title="Workspace Content Share"
            description="Hover slices to inspect word share across your local Markdown vaults"
            badge={<Badge variant="outline">DonutChart</Badge>}
          >
            <DonutChart
              labels={model.projects}
              height={180}
              series={[{ label: "Words", values: model.word_counts() }]}
            />
          </ChartCard>

          {/* Active Workspace Status Alert */}
          <Alert
            variant="info"
            icon={
              <FiInfo className="size-4 text-blue-600 dark:text-blue-400" />
            }
          >
            <Row class="w-full gap-3 items-center flex-wrap">
              <Column class="gap-1">
                <Row class="gap-2 items-center">
                  <Text class="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
                    Active Workspace:
                  </Text>
                  <Badge variant="default">{model.active_project}</Badge>
                </Row>
                <Text class="text-xs text-zinc-600 dark:text-zinc-300">
                  {model.status}
                </Text>
              </Column>
              <Spacer />
              <NavButton href="/" variant="default" size="sm">
                <Row class="gap-1.5 items-center">
                  <Text class="text-xs font-medium text-zinc-50 dark:text-zinc-900">
                    Open Editor
                  </Text>
                  <FiArrowRight className="size-3.5 text-zinc-50 dark:text-zinc-900" />
                </Row>
              </NavButton>
            </Row>
          </Alert>

          {/* Section Heading */}
          <Row class="w-full items-center gap-2">
            <Text class="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
              Local Directories
            </Text>
            <Badge variant="outline">{visibleProjects.len()} shown</Badge>
            <Spacer />
            <Text font={mono} class="text-xs text-zinc-500 dark:text-zinc-400">
              Filter: {filterTab}
            </Text>
          </Row>

          {/* Filtered Project Cards List */}
          <Column class="w-full gap-4">
            {visibleProjects.isEmpty().branch(
              <EmptyState
                icon={
                  <FiFolder className="size-6 text-zinc-400 dark:text-zinc-500" />
                }
                title="No projects match your filter"
                description="Clear the search query or switch back to All workspaces to view every local project."
                action={
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={batch(setQuery.clear, setFilterTab("all"))}
                  >
                    Reset Filters
                  </Button>
                }
              />,
              visibleProjects.each((proj) => (
                <Card className="w-full">
                  <CardHeader>
                    <Row class="w-full gap-3 items-center flex-wrap">
                      <Container class="p-2.5 rounded-lg bg-indigo-500/10 dark:bg-indigo-500/20">
                        <FiFolder className="size-5 text-indigo-600 dark:text-indigo-400" />
                      </Container>
                      <Column class="gap-1">
                        <Row class="gap-2 items-center">
                          <CardTitle>{proj}</CardTitle>
                          {proj
                            .eq(model.active_project)
                            .branch(<Badge variant="success">Active</Badge>)}
                        </Row>
                        <Container class="px-2 py-0.5 rounded bg-zinc-100 border border-zinc-200 dark:bg-zinc-800 dark:border-zinc-700">
                          <Text
                            font={mono}
                            class="text-xs text-zinc-600 dark:text-zinc-300"
                          >
                            {model.project_path(proj)}
                          </Text>
                        </Container>
                      </Column>
                      <Spacer />
                      <Badge variant="secondary">
                        {model.project_meta(proj)}
                      </Badge>
                    </Row>
                  </CardHeader>

                  <CardContent>
                    <Text class="text-sm leading-relaxed text-zinc-600 dark:text-zinc-300">
                      {model.project_description(proj)}
                    </Text>
                  </CardContent>

                  <Separator />

                  <CardFooter className="pt-3">
                    <Button
                      variant="default"
                      size="sm"
                      onClick={actions.activateProject(proj)}
                    >
                      <Row class="gap-1.5 items-center">
                        <FiCheck className="size-3.5 text-zinc-50 dark:text-zinc-900" />
                        <Text class="text-xs font-medium text-zinc-50 dark:text-zinc-900">
                          Set Active
                        </Text>
                      </Row>
                    </Button>

                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={actions.togglePinProject(proj)}
                    >
                      <Row class="gap-1.5 items-center">
                        <FiBookmark className="size-3.5 text-zinc-700 dark:text-zinc-200" />
                        <Text class="text-xs font-medium text-zinc-800 dark:text-zinc-200">
                          Pin / Unpin
                        </Text>
                      </Row>
                    </Button>

                    <Spacer />

                    <NavButton href="/" variant="outline" size="sm">
                      <Row class="gap-1.5 items-center">
                        <Text class="text-xs font-medium text-zinc-800 dark:text-zinc-200">
                          Open in Editor
                        </Text>
                        <FiArrowRight className="size-3.5 text-zinc-700 dark:text-zinc-300" />
                      </Row>
                    </NavButton>
                  </CardFooter>
                </Card>
              )),
            )}
          </Column>
        </Column>
      </ScrollArea>

      {/* Create New Project Dialog */}
      <Dialog
        open={createOpen}
        onClose={setCreateOpen(false)}
        title="Create Project"
        description="Configure a new local Markdown workspace and starter scaffold."
        footer={
          <Row class="w-full gap-2 items-center">
            <Spacer />
            <Button
              variant="outline"
              size="sm"
              onClick={setCreateOpen(false)}
            >
              Cancel
            </Button>
            <Button
              variant="default"
              size="sm"
              onClick={batch(
                actions.createProject(draftName, draftDesc, draftTemplate),
                setDraftName.clear,
                setDraftDesc.clear,
                setCreateOpen(false),
              )}
            >
              Create Project
            </Button>
          </Row>
        }
      >
        <Column class="w-full gap-1.5">
          <Label>Workspace Name</Label>
          <UiInput
            placeholder="e.g. engineering-handbook"
            value={draftName}
            onChange={setDraftName}
          />
        </Column>

        <Column class="w-full gap-1.5">
          <Label>Description</Label>
          <UiInput
            placeholder="Short summary of this Markdown workspace..."
            value={draftDesc}
            onChange={setDraftDesc}
          />
        </Column>

        <Column class="w-full gap-1.5">
          <Label>Starter Template</Label>
          <UiSelect
            options={PROJECT_TEMPLATES}
            value={draftTemplate}
            onChange={setDraftTemplate}
            className="w-full"
          />
        </Column>
      </Dialog>
    </Stack>
  );
}
