import {
  batch,
  useUiState,
  useWindowTitle,
} from "@draki/core";
import { Motion } from "@draki/motion";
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
  AreaChart,
  ComboChart,
  DonutChart,
  RadarChart,
  Sparkline,
  chartFormats,
} from "@draki/chart";
import {
  Alert,
  Badge,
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
  EmptyState,
  Label,
  NavButton,
  Separator,
  TabTrigger,
  Tabs,
  UiInput,
  UiSelect,
} from "@draki/ui";
import {
  PiArrowRight,
  PiBookmarkSimple,
  PiChartBar,
  PiCheck,
  PiFileText,
  PiFolder,
  PiFolderFill,
  PiInfo,
  PiMagnifyingGlass,
  PiPlus,
} from "react-icons/pi";
import { geist, geistMono } from "@/app/fonts";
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
        <Column class="w-full px-6 pt-9 pb-6 gap-5">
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
                  style={{ fontFamily: geist }}
                  class="text-2xl font-bold text-[#0d0e10] dark:text-[#f2f3f5]"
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
              <Container class="px-3 py-1 rounded-full bg-[#f0f1f2]/75 border border-[#151618]/8 dark:bg-[#18191b]/80 dark:border-white/10">
                <Row class="gap-2 items-center">
                  <PiMagnifyingGlass className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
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
                className="rounded-full bg-[#006cec] hover:bg-[#005cd4] dark:bg-[#1e89fd] dark:hover:bg-[#419cff] text-[#fbfcfd] shadow-sm"
                onClick={setCreateOpen(true)}
              >
                <Row class="gap-1.5 items-center">
                  <PiPlus className="size-3.5 text-[#fbfcfd]" />
                  <Text style={{ fontFamily: geist }} class="text-xs font-semibold text-[#fbfcfd]">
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
                    <Container class="p-2 rounded-xl bg-[#006cec]/12 dark:bg-[#1e89fd]/20">
                      <PiFolderFill className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
                    </Container>
                  </Row>
                </CardHeader>
                <CardContent className="gap-1">
                  <Text
                    style={{ fontFamily: geist }}
                    class="text-2xl font-bold text-[#0d0e10] dark:text-[#f2f3f5]"
                  >
                    {model.projects.len()}
                  </Text>
                  <Text
                    style={{ fontFamily: geistMono }}
                    class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                  >
                    Synced local vaults
                  </Text>
                  <Sparkline
                    values={[2, 2, 3, 3, 4, 4]}
                    color="#3b82f6"
                    darkColor="#60a5fa"
                    height={34}
                  />
                </CardContent>
              </Card>

              <Card className="w-full">
                <CardHeader className="pb-2">
                  <Row class="w-full items-center">
                    <CardDescription>Markdown Notes</CardDescription>
                    <Spacer />
                    <Container class="p-2 rounded-xl bg-[#27a453]/12 dark:bg-[#45b164]/18">
                      <PiFileText className="size-4 text-[#27a453] dark:text-[#45b164]" />
                    </Container>
                  </Row>
                </CardHeader>
                <CardContent className="gap-1">
                  <Text
                    style={{ fontFamily: geist }}
                    class="text-2xl font-bold text-[#0d0e10] dark:text-[#f2f3f5]"
                  >
                    {model.total_notes()}
                  </Text>
                  <Text
                    style={{ fontFamily: geistMono }}
                    class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                  >
                    CommonMark documents
                  </Text>
                  <Sparkline
                    values={[3, 4, 5, 6, 7, 8]}
                    color="#10b981"
                    darkColor="#34d399"
                    height={34}
                  />
                </CardContent>
              </Card>

              <Card className="w-full">
                <CardHeader className="pb-2">
                  <Row class="w-full items-center">
                    <CardDescription>Total Words</CardDescription>
                    <Spacer />
                    <Container class="p-2 rounded-xl bg-[#ed8100]/12 dark:bg-[#f08a2a]/18">
                      <PiChartBar className="size-4 text-[#ed8100] dark:text-[#f08a2a]" />
                    </Container>
                  </Row>
                </CardHeader>
                <CardContent className="gap-1">
                  <Text
                    style={{ fontFamily: geist }}
                    class="text-2xl font-bold text-[#0d0e10] dark:text-[#f2f3f5]"
                  >
                    {model.total_words()}
                  </Text>
                  <Text
                    style={{ fontFamily: geistMono }}
                    class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                  >
                    Indexed by native Rust
                  </Text>
                  <Sparkline
                    values={[420, 680, 540, 890, 1120, 1340]}
                    color="#f59e0b"
                    darkColor="#fbbf24"
                    height={34}
                  />
                </CardContent>
              </Card>
            </Row>
          </Motion>

          {/* Engine-agnostic GPU Analytics Charts (@draki/chart) */}
          <Row class="w-full gap-4">
            <ChartCard
              title="Writing Velocity (7d)"
              description="Zoomable AreaChart with target reference line & clickable legend"
              badge={<Badge variant="success">Interactive</Badge>}
            >
              <AreaChart
                data={WEEKLY_ACTIVITY}
                labelKey="day"
                height={200}
                zoomable
                yAxis={{ format: chartFormats.compact(0) }}
                referenceLines={[
                  {
                    value: 800,
                    label: "Daily Goal",
                    color: "#f59e0b",
                    darkColor: "#fbbf24",
                    dashed: true,
                  },
                ]}
                series={[
                  {
                    dataKey: "words",
                    label: "Words",
                    color: "#3b82f6",
                    darkColor: "#60a5fa",
                    showPoints: true,
                  },
                  {
                    dataKey: "edits",
                    label: "Edits",
                    color: "#10b981",
                    darkColor: "#34d399",
                  },
                ]}
              />
            </ChartCard>

            <ChartCard
              title="Words & Notes per Workspace"
              description="Dual-axis ComboChart bound to Rust getters — click a bar to activate workspace"
              badge={
                <Badge variant="secondary">
                  {model.projects.len()} vaults
                </Badge>
              }
            >
              <ComboChart
                labels={model.projects}
                height={200}
                yAxis={{ title: "Words", format: chartFormats.compact(0) }}
                yAxisRight={{ title: "Notes", format: chartFormats.integer() }}
                onPointClick={actions.activateProject}
                series={[
                  {
                    label: "Words",
                    values: model.word_counts(),
                    seriesType: "bar",
                    yAxis: "left",
                    color: "#3b82f6",
                    darkColor: "#60a5fa",
                  },
                  {
                    label: "Notes",
                    values: model.note_counts(),
                    seriesType: "line",
                    yAxis: "right",
                    showPoints: true,
                    color: "#f59e0b",
                    darkColor: "#fbbf24",
                  },
                ]}
              />
            </ChartCard>
          </Row>

          <Row class="w-full gap-4">
            <ChartCard
              title="Workspace Content Share"
              description="Click any slice to switch the active Markdown vault"
              badge={<Badge variant="outline">DonutChart</Badge>}
            >
              <DonutChart
                labels={model.projects}
                height={190}
                showValues
                onSliceClick={actions.activateProject}
                series={[{ label: "Words", values: model.word_counts() }]}
              />
            </ChartCard>

            <ChartCard
              title="Studio Quality Profile"
              description="Multi-series RadarChart comparing native Draki rendering across dimensions"
              badge={<Badge variant="outline">RadarChart</Badge>}
            >
              <RadarChart
                labels={["Speed", "Memory", "Clarity", "Offline", "Safety"]}
                height={190}
                series={[
                  {
                    label: "Draki Native",
                    values: [96, 94, 92, 100, 98],
                    color: "#6366f1",
                    darkColor: "#818cf8",
                  },
                  {
                    label: "WebView",
                    values: [64, 38, 82, 70, 72],
                    color: "#f43f5e",
                    darkColor: "#fb7185",
                  },
                ]}
              />
            </ChartCard>
          </Row>

          {/* Active Workspace Status Alert */}
          <Alert
            variant="info"
            icon={
              <PiInfo className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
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
                  <PiArrowRight className="size-3.5 text-zinc-50 dark:text-zinc-900" />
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
            <Text style={{ fontFamily: geistMono }} class="text-xs text-[#5a5c60] dark:text-[#97989b]">
              Filter: {filterTab}
            </Text>
          </Row>

          {/* Filtered Project Cards List */}
          <Column class="w-full gap-4">
            {visibleProjects.isEmpty().branch(
              <EmptyState
                icon={
                  <PiFolder className="size-6 text-[#5a5c60] dark:text-[#97989b]" />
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
                      <Container class="p-2.5 rounded-xl bg-[#006cec]/12 dark:bg-[#1e89fd]/20">
                        <PiFolderFill className="size-5 text-[#005cd4] dark:text-[#66b1ff]" />
                      </Container>
                      <Column class="gap-1">
                        <Row class="gap-2 items-center">
                          <CardTitle>{proj}</CardTitle>
                          {proj
                            .eq(model.active_project)
                            .branch(<Badge variant="success">Active</Badge>)}
                        </Row>
                        <Container class="px-2 py-0.5 rounded-md bg-[#f0f1f2] border border-[#151618]/7 dark:bg-[#18191b] dark:border-white/9">
                          <Text
                            style={{ fontFamily: geistMono }}
                            class="text-xs text-[#5a5c60] dark:text-[#97989b]"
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
                      className="rounded-full bg-[#006cec] hover:bg-[#005cd4] dark:bg-[#1e89fd] text-[#fbfcfd]"
                      onClick={actions.activateProject(proj)}
                    >
                      <Row class="gap-1.5 items-center">
                        <PiCheck className="size-3.5 text-[#fbfcfd]" />
                        <Text style={{ fontFamily: geist }} class="text-xs font-semibold text-[#fbfcfd]">
                          Set Active
                        </Text>
                      </Row>
                    </Button>

                    <Button
                      variant="secondary"
                      size="sm"
                      className="rounded-full"
                      onClick={actions.togglePinProject(proj)}
                    >
                      <Row class="gap-1.5 items-center">
                        <PiBookmarkSimple className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                        <Text style={{ fontFamily: geist }} class="text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5]">
                          Pin / Unpin
                        </Text>
                      </Row>
                    </Button>

                    <Spacer />

                    <NavButton href="/" variant="outline" size="sm" className="rounded-full">
                      <Row class="gap-1.5 items-center">
                        <Text style={{ fontFamily: geist }} class="text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5]">
                          Open in Editor
                        </Text>
                        <PiArrowRight className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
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
