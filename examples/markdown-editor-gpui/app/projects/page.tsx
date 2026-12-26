import {
  PiArrowRight,
  PiBookmarkSimple,
  PiChartBar,
  PiCheck,
  PiFileText,
  PiFolder,
  PiFolderFill,
  PiMagnifyingGlass,
  PiPlus,
} from "react-icons/pi";
import {
  Column,
  Container,
  Link,
  Row,
  ScrollArea,
  Spacer,
  Stack,
  Text,
  batch,
  useUiState,
  useWindowTitle,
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
  KitBadge,
  KitBreadcrumb,
  KitBreadcrumbItem,
  KitBreadcrumbSeparator,
  KitButton,
  KitCard,
  KitCardContent,
  KitCardDescription,
  KitCardFooter,
  KitCardHeader,
  KitCardTitle,
  KitChartCard,
  KitDialog,
  KitDivider,
  KitInput,
  KitTabTrigger,
  KitTabs,
} from "@draki/gpui-kit";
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

export default function ProjectsPage() {
  useWindowTitle("DrakiMark GPUI · Projects");

  const [query, setQuery] = useUiState("", "query");
  const [filterTab, setFilterTab] = useUiState<"all" | "pinned">(
    "all",
    "filterTab",
  );
  const [createOpen, setCreateOpen] = useUiState(false, "createOpen");
  const [draftName, setDraftName] = useUiState("", "draftName");
  const [draftDesc, setDraftDesc] = useUiState("", "draftDesc");

  const trimmedQuery = query.trim();
  const visibleProjects = model.projects.filter((p) =>
    trimmedQuery
      .isEmpty()
      .or(p.containsCi(trimmedQuery))
      .and(filterTab.eq("all").or(model.is_pinned(p))),
  );

  return (
    <Stack class="w-full h-full">
      <ScrollArea class="w-full h-full bg-white dark:bg-[#121315]">
        <Column class="w-full px-6 pt-9 pb-6 gap-5">
          {/* Top Breadcrumb & Action Bar */}
          <Row class="w-full gap-4 items-center flex-wrap">
            <Column class="gap-1">
              <KitBreadcrumb>
                <KitBreadcrumbItem href="/">DrakiMark</KitBreadcrumbItem>
                <KitBreadcrumbSeparator />
                <KitBreadcrumbItem current>Projects</KitBreadcrumbItem>
              </KitBreadcrumb>
              <Row class="gap-2 items-center">
                <Text
                  style={{ fontFamily: geist }}
                  class="text-2xl font-bold text-[#0d0e10] dark:text-[#f2f3f5]"
                >
                  Project Workspaces
                </Text>
                <KitBadge variant="glass">
                  {model.projects.len()} vaults
                </KitBadge>
              </Row>
            </Column>

            <Spacer />

            <Row class="gap-2 items-center flex-wrap">
              <Container class="px-3 py-1 rounded-full bg-[#f0f1f2]/75 border border-[#151618]/8 dark:bg-[#18191b]/80 dark:border-white/10">
                <Row class="gap-2 items-center">
                  <PiMagnifyingGlass className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                  <KitInput
                    id="projects-search"
                    placeholder="Search workspaces..."
                    value={query}
                    onChange={setQuery}
                    className="w-48 px-1 py-0.5 text-[13px] bg-transparent border-0 dark:bg-transparent"
                  />
                </Row>
              </Container>

              <KitTabs>
                <KitTabTrigger
                  active={filterTab.eq("all")}
                  onClick={setFilterTab("all")}
                >
                  All
                </KitTabTrigger>
                <KitTabTrigger
                  active={filterTab.eq("pinned")}
                  onClick={setFilterTab("pinned")}
                >
                  Pinned
                </KitTabTrigger>
              </KitTabs>

              <KitButton
                variant="primary"
                size="sm"
                onClick={setCreateOpen(true)}
              >
                <Row class="gap-1.5 items-center">
                  <PiPlus className="size-3.5 text-[#fbfcfd]" />
                  <Text
                    style={{ fontFamily: geist }}
                    class="text-xs font-semibold text-[#fbfcfd]"
                  >
                    New Project
                  </Text>
                </Row>
              </KitButton>
            </Row>
          </Row>

          {/* KPI Summary Cards */}
          <Row class="w-full gap-4">
            <KitCard className="w-full">
              <KitCardHeader className="pb-2">
                <Row class="w-full items-center">
                  <KitCardDescription>Active Projects</KitCardDescription>
                  <Spacer />
                  <Container class="p-2 rounded-xl bg-[#006cec]/12 dark:bg-[#1e89fd]/20">
                    <PiFolderFill className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />
                  </Container>
                </Row>
              </KitCardHeader>
              <KitCardContent className="gap-1">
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
              </KitCardContent>
            </KitCard>

            <KitCard className="w-full">
              <KitCardHeader className="pb-2">
                <Row class="w-full items-center">
                  <KitCardDescription>Markdown Notes</KitCardDescription>
                  <Spacer />
                  <Container class="p-2 rounded-xl bg-[#27a453]/12 dark:bg-[#45b164]/18">
                    <PiFileText className="size-4 text-[#27a453] dark:text-[#45b164]" />
                  </Container>
                </Row>
              </KitCardHeader>
              <KitCardContent className="gap-1">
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
                  variant="bar"
                  color="#10b981"
                  darkColor="#34d399"
                  height={34}
                />
              </KitCardContent>
            </KitCard>

            <KitCard className="w-full">
              <KitCardHeader className="pb-2">
                <Row class="w-full items-center">
                  <KitCardDescription>Total Words</KitCardDescription>
                  <Spacer />
                  <Container class="p-2 rounded-xl bg-[#ed8100]/12 dark:bg-[#f08a2a]/18">
                    <PiChartBar className="size-4 text-[#ed8100] dark:text-[#f08a2a]" />
                  </Container>
                </Row>
              </KitCardHeader>
              <KitCardContent className="gap-1">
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
                  showMinMax
                  color="#f59e0b"
                  darkColor="#fbbf24"
                  height={34}
                />
              </KitCardContent>
            </KitCard>
          </Row>

          {/* Engine-agnostic GPU Analytics Charts (@draki/chart on GPUI 0.3) */}
          <Row class="w-full gap-4">
            <KitChartCard
              title="Writing Velocity (7d)"
              description="Zoomable AreaChart powered by engine-agnostic draki-chart on GPUI"
              badge={<KitBadge variant="success">Interactive</KitBadge>}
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
            </KitChartCard>

            <KitChartCard
              title="Words & Notes per Workspace"
              description="Dual-axis ComboChart bound to Rust getters — click a bar to activate workspace"
              badge={
                <KitBadge variant="glass">
                  {model.projects.len()} vaults
                </KitBadge>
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
            </KitChartCard>
          </Row>

          <Row class="w-full gap-4">
            <KitChartCard
              title="Workspace Content Share"
              description="Click any slice to switch the active Markdown vault"
              badge={<KitBadge variant="glass">DonutChart</KitBadge>}
            >
              <DonutChart
                labels={model.projects}
                height={190}
                showValues
                onSliceClick={actions.activateProject}
                series={[{ label: "Words", values: model.word_counts() }]}
              />
            </KitChartCard>

            <KitChartCard
              title="Studio Quality Profile"
              description="Multi-series RadarChart rendered with identical draki-chart geometry"
              badge={<KitBadge variant="glass">RadarChart</KitBadge>}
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
            </KitChartCard>
          </Row>

          {/* Filtered Project Cards List */}
          <Column class="w-full gap-4">
            {visibleProjects.isEmpty().branch(
              <KitCard className="w-full p-6">
                <Column class="w-full gap-2 items-center">
                  <PiFolder className="size-6 text-[#5a5c60] dark:text-[#97989b]" />
                  <Text
                    style={{ fontFamily: geist }}
                    class="text-sm font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
                  >
                    No projects match your filter
                  </Text>
                  <KitButton
                    variant="subtle"
                    size="sm"
                    onClick={batch(setQuery.clear, setFilterTab("all"))}
                  >
                    Reset Filters
                  </KitButton>
                </Column>
              </KitCard>,
              visibleProjects.each((proj) => (
                <KitCard className="w-full">
                  <KitCardHeader>
                    <Row class="w-full gap-3 items-center flex-wrap">
                      <Container class="p-2.5 rounded-xl bg-[#006cec]/12 dark:bg-[#1e89fd]/20">
                        <PiFolderFill className="size-5 text-[#005cd4] dark:text-[#66b1ff]" />
                      </Container>
                      <Column class="gap-1">
                        <Row class="gap-2 items-center">
                          <KitCardTitle>{proj}</KitCardTitle>
                          {proj
                            .eq(model.active_project)
                            .branch(
                              <KitBadge variant="success">Active</KitBadge>,
                            )}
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
                      <KitBadge variant="glass">
                        {model.project_meta(proj)}
                      </KitBadge>
                    </Row>
                  </KitCardHeader>

                  <KitCardContent>
                    <Text
                      style={{ fontFamily: geist }}
                      class="text-[13px] text-[#5a5c60] dark:text-[#97989b]"
                    >
                      {model.project_description(proj)}
                    </Text>
                  </KitCardContent>

                  <KitDivider />

                  <KitCardFooter className="pt-3">
                    <KitButton
                      variant="primary"
                      size="sm"
                      onClick={actions.activateProject(proj)}
                    >
                      <Row class="gap-1.5 items-center">
                        <PiCheck className="size-3.5 text-[#fbfcfd]" />
                        <Text
                          style={{ fontFamily: geist }}
                          class="text-xs font-semibold text-[#fbfcfd]"
                        >
                          Set Active
                        </Text>
                      </Row>
                    </KitButton>

                    <KitButton
                      variant="subtle"
                      size="sm"
                      onClick={actions.togglePinProject(proj)}
                    >
                      <Row class="gap-1.5 items-center">
                        <PiBookmarkSimple className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                        <Text
                          style={{ fontFamily: geist }}
                          class="text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5]"
                        >
                          Pin / Unpin
                        </Text>
                      </Row>
                    </KitButton>

                    <Spacer />

                    <Link
                      href="/"
                      class="px-3 py-1 rounded-full bg-white/80 hover:bg-white border border-[#151618]/8 dark:bg-[#1e1f21]/76 dark:border-white/10"
                    >
                      <Row class="gap-1.5 items-center">
                        <Text
                          style={{ fontFamily: geist }}
                          class="text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5]"
                        >
                          Open in Editor
                        </Text>
                        <PiArrowRight className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                      </Row>
                    </Link>
                  </KitCardFooter>
                </KitCard>
              )),
            )}
          </Column>
        </Column>
      </ScrollArea>

      {/* Create Project Dialog */}
      <KitDialog
        open={createOpen}
        onClose={setCreateOpen(false)}
        title="Create Project"
        description="Configure a new local Markdown workspace."
        footer={
          <Row class="w-full gap-2 items-center">
            <Spacer />
            <KitButton
              variant="subtle"
              size="sm"
              onClick={setCreateOpen(false)}
            >
              Cancel
            </KitButton>
            <KitButton
              variant="primary"
              size="sm"
              onClick={batch(
                actions.createProject(
                  draftName,
                  draftDesc,
                  "Documentation Kit",
                ),
                setDraftName.clear,
                setDraftDesc.clear,
                setCreateOpen(false),
              )}
            >
              Create Project
            </KitButton>
          </Row>
        }
      >
        <Column class="w-full gap-1.5">
          <Text
            style={{ fontFamily: geist }}
            class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b]"
          >
            Workspace Name
          </Text>
          <KitInput
            id="new-proj-name"
            placeholder="e.g. engineering-handbook"
            value={draftName}
            onChange={setDraftName}
          />
        </Column>

        <Column class="w-full gap-1.5">
          <Text
            style={{ fontFamily: geist }}
            class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b]"
          >
            Description
          </Text>
          <KitInput
            id="new-proj-desc"
            placeholder="Short summary of this Markdown workspace..."
            value={draftDesc}
            onChange={setDraftDesc}
          />
        </Column>
      </KitDialog>
    </Stack>
  );
}
