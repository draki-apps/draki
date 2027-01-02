import {
  PiArrowsInSimple,
  PiArrowsOutSimple,
  PiCode,
  PiFileText,
  PiFileTextFill,
  PiFolder,
  PiFolderFill,
  PiHash,
  PiListBullets,
  PiMagnifyingGlass,
  PiPlus,
  PiSlidersHorizontal,
  PiTrash,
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
  Tooltip,
  batch,
  useUiState,
  useWindowTitle,
} from "@draki/core";
import {
  GlassCapsule,
  GlassSidebar,
  KitButton,
  KitDialog,
  KitDivider,
  KitInput,
  KitMarkdownEditor,
  KitMarkdownView,
  KitResizableSplit,
  KitSidebarItem,
  KitTabTrigger,
  KitTabs,
} from "@draki/gpui-kit";
import { Collapsible, Motion, springs } from "@draki/motion";
import { geist, geistMono } from "@/app/fonts";
import { actions, model } from "./.draki/page.gen";

const SIDEBAR_PANEL_CLS =
  "w-64 h-full p-3 rounded-2xl bg-[#f6f7f8]/84 dark:bg-[#090a0b]/86 border border-[#151618]/8 dark:border-white/7 shadow-lg dark:shadow-none";

const CAPSULE_CLS =
  "rounded-full bg-[#fdfdfe]/78 dark:bg-[#121314]/72 border border-[#151618]/8 dark:border-white/10 shadow-md dark:shadow-none";

const PROJECT_PILL_CLS =
  "px-2.5 py-0.5 rounded-full text-[11px] font-medium bg-white/75 hover:bg-white text-[#5a5c60] border border-[#151618]/7 dark:bg-[#1e1f21]/76 dark:hover:bg-[#2a2b2d]/86 dark:text-[#97989b] dark:border-white/9 data-[active]:bg-[#006cec]/12 data-[active]:text-[#005cd4] data-[active]:border-[#006cec]/20 dark:data-[active]:bg-[#1e89fd]/20 dark:data-[active]:text-[#66b1ff] dark:data-[active]:border-[#1e89fd]/25";

const ICON_BTN_CLS =
  "p-1.5 rounded-full bg-transparent text-[#5a5c60] hover:bg-[#101213]/6 dark:text-[#97989b] dark:hover:bg-white/10 data-[active]:bg-[#006cec]/12 data-[active]:text-[#005cd4] dark:data-[active]:bg-[#1e89fd]/20 dark:data-[active]:text-[#66b1ff]";

const MODE_TAB_CLS =
  "px-3.5 py-1 rounded-full text-xs font-medium bg-transparent text-[#5a5c60] hover:bg-white/50 dark:text-[#97989b] dark:hover:bg-white/8 data-[active]:bg-white data-[active]:text-[#0d0e10] data-[active]:shadow-sm dark:data-[active]:bg-white/16 dark:data-[active]:text-[#f2f3f5]";

const SIDEBAR_TAB_CLS =
  "w-full px-2.5 py-1.5 rounded-full text-xs font-medium bg-transparent text-[#5a5c60] hover:bg-white/50 dark:text-[#97989b] dark:hover:bg-white/8 data-[active]:bg-white data-[active]:text-[#0d0e10] data-[active]:shadow-sm dark:data-[active]:bg-white/16 dark:data-[active]:text-[#f2f3f5]";

export default function GpuiMarkdownStudioPage() {
  useWindowTitle("DrakiMark GPUI · ", model.active_file);

  const [searchQuery, setSearchQuery] = useUiState("", "searchQuery");
  const [sidebarTab, setSidebarTab] = useUiState("files", "sidebarTab");
  const [viewMode, setViewMode] = useUiState("split", "viewMode");
  const [focusMode, setFocusMode] = useUiState(false, "focusMode");
  const [toolsOpen, setToolsOpen] = useUiState(false, "toolsOpen");
  const [newFileOpen, setNewFileOpen] = useUiState(false, "newFileOpen");
  const [draftFileName, setDraftFileName] = useUiState("", "draftFileName");

  const trimmedQuery = searchQuery.trim();
  const visibleFiles = model.files.filter((f) =>
    trimmedQuery.isEmpty().or(f.containsCi(trimmedQuery)),
  );
  const dirtyLabel = model.dirty.select("Unsaved", "Saved");
  const hasSaveMsg = model.save_has_error
    .not()
    .and(model.save_data.isEmpty().not());

  return (
    <Stack class="w-full h-full">
      {/* Layer 1: Pure Opaque Typora Editorial Paper Surface */}
      <Container class="w-full h-full bg-white dark:bg-[#121315] transition-colors duration-200">
        <Row class="w-full h-full">
          {/* Layer 2A: Collapsible Floating iOS 26 Liquid Glass Sidebar (Files / Outline) */}
          <Collapsible
            open={focusMode.not()}
            axis="x"
            openSize={280}
            closedSize={0}
            slideOffset={-14}
            transition={springs.drawer}
          >
            <Container style={{ width: 280 }} class="h-full pt-9 pb-3 px-3 bg-white dark:bg-[#121315]">
              <GlassSidebar className={SIDEBAR_PANEL_CLS}>
                <Column class="w-full h-full gap-3">
                  {/* Two-Tab Recessed Glass Switcher: Files | Outline */}
                  <KitTabs className="w-full">
                    <KitTabTrigger
                      active={sidebarTab.eq("files")}
                      className={SIDEBAR_TAB_CLS}
                      onClick={setSidebarTab("files")}
                    >
                      <Row class="w-full gap-1.5 items-center">
                        <Spacer />
                        {sidebarTab.eq("files").branch(
                          <PiFolderFill className="size-3.5 text-[#0d0e10] dark:text-[#f2f3f5]" />,
                          <PiFolder className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />,
                        )}
                        <Text
                          style={{ fontFamily: geist }}
                          data-active={sidebarTab.eq("files")}
                          class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                        >
                          Files
                        </Text>
                        <Spacer />
                      </Row>
                    </KitTabTrigger>
                    <KitTabTrigger
                      active={sidebarTab.eq("outline")}
                      className={SIDEBAR_TAB_CLS}
                      onClick={setSidebarTab("outline")}
                    >
                      <Row class="w-full gap-1.5 items-center">
                        <Spacer />
                        <PiListBullets
                          data-active={sidebarTab.eq("outline")}
                          className="size-3.5 text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                        />
                        <Text
                          style={{ fontFamily: geist }}
                          data-active={sidebarTab.eq("outline")}
                          class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                        >
                          Outline
                        </Text>
                        <Spacer />
                      </Row>
                    </KitTabTrigger>
                  </KitTabs>

                  {/* Rounded-Full iOS 26 Pill Search Field */}
                  <Container class="w-full px-3 py-1 rounded-full bg-[#f0f1f2]/70 dark:bg-[#18191b]/75 border border-[#151618]/7 dark:border-white/9">
                    <Row class="w-full gap-2 items-center">
                      <PiMagnifyingGlass className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                      <KitInput
                        id="sidebar-search"
                        placeholder="Search…"
                        value={searchQuery}
                        onChange={setSearchQuery}
                        className="w-full px-0.5 py-0.5 text-[13px] bg-transparent border-0 dark:bg-transparent"
                      />
                    </Row>
                  </Container>

                  {sidebarTab.eq("files").branch(
                    <Column class="w-full h-full gap-2.5">
                      {/* Workspace Header + Quick Project Pills */}
                      <Column class="w-full gap-2 px-1">
                        <Row class="w-full items-center">
                          <Column class="gap-0">
                            <Text
                              style={{ fontFamily: geist }}
                              class="text-sm font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
                            >
                              {model.project}
                            </Text>
                            <Text
                              style={{ fontFamily: geist }}
                              class="text-[11px] text-[#5a5c60] dark:text-[#97989b]"
                            >
                              Workspace · {model.files.len()} docs
                            </Text>
                          </Column>
                          <Spacer />
                          <Tooltip content="New document">
                            <KitButton
                              variant="ghost"
                              size="icon"
                              className="p-1.5 rounded-full hover:bg-[#101213]/6 dark:hover:bg-white/10"
                              onClick={setNewFileOpen(true)}
                            >
                              <PiPlus className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                            </KitButton>
                          </Tooltip>
                        </Row>

                        <Row class="w-full gap-1 flex-wrap items-center">
                          {model.projects.each((proj) => (
                            <KitButton
                              variant="ghost"
                              size="sm"
                              data-active={model.project.eq(proj)}
                              className={PROJECT_PILL_CLS}
                              onClick={actions.switchProject(proj)}
                            >
                              <Text
                                style={{ fontFamily: geist }}
                                data-active={model.project.eq(proj)}
                                class="text-[11px] font-medium text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#005cd4] dark:data-[active]:text-[#66b1ff]"
                              >
                                {proj}
                              </Text>
                            </KitButton>
                          ))}
                        </Row>
                      </Column>

                      {/* Rounded-Full Document List with Phosphor Fill Active Glyph */}
                      <ScrollArea class="w-full h-full">
                        <Column class="w-full gap-0.5 pb-2">
                          {visibleFiles.isEmpty().branch(
                            <Container class="w-full p-4 rounded-2xl bg-white/60 dark:bg-white/5 border border-[#151618]/7 dark:border-white/8">
                              <Text
                                style={{ fontFamily: geist }}
                                class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                              >
                                No matching files
                              </Text>
                            </Container>,
                            visibleFiles.each((file) => (
                              <Row class="w-full gap-0.5 items-center">
                                <KitSidebarItem
                                  active={file.eq(model.active_file)}
                                  onClick={actions.openFile(file)}
                                  icon={file.eq(model.active_file).branch(
                                    <PiFileTextFill className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />,
                                    <PiFileText className="size-4 text-[#5a5c60] dark:text-[#97989b]" />,
                                  )}
                                >
                                  {file}
                                </KitSidebarItem>
                                <KitButton
                                  variant="ghost"
                                  size="icon"
                                  className="p-1.5 rounded-full hover:bg-[#e12330]/10 dark:hover:bg-[#f14348]/15"
                                  onClick={actions.deleteFile(file)}
                                >
                                  <PiTrash className="size-3.5 text-[#5a5c60]/70 dark:text-[#97989b]/70" />
                                </KitButton>
                              </Row>
                            )),
                          )}
                        </Column>
                      </ScrollArea>

                      <KitDivider />

                      {/* Compact Live Outline Quick-Jump */}
                      <Column class="w-full gap-1.5 px-2 pb-1">
                        <Row class="w-full gap-1.5 items-center">
                          <PiHash className="size-3 text-[#5a5c60] dark:text-[#97989b]" />
                          <Text
                            style={{ fontFamily: geist }}
                            class="text-[11px] font-semibold text-[#5a5c60] dark:text-[#97989b]"
                          >
                            Outline
                          </Text>
                        </Row>
                        <Column class="w-full gap-1">
                          {model.outline().each((heading) => (
                            <Text
                              style={{ fontFamily: geist }}
                              class="text-xs text-[#5a5c60] dark:text-[#97989b]"
                            >
                              {heading}
                            </Text>
                          ))}
                        </Column>
                      </Column>
                    </Column>,
                    <ScrollArea class="w-full h-full">
                      <Column class="w-full gap-2 px-1">
                        <Row class="w-full gap-1.5 items-center px-1">
                          <PiHash className="size-3.5 text-[#005cd4] dark:text-[#66b1ff]" />
                          <Text
                            style={{ fontFamily: geist }}
                            class="text-xs font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
                          >
                            Document Outline
                          </Text>
                        </Row>
                        <Column class="w-full gap-1.5">
                          {model.outline().each((heading) => (
                            <Container class="w-full px-3 py-1.5 rounded-xl bg-white/75 dark:bg-white/6 border border-[#151618]/6 dark:border-white/8">
                              <Text
                                style={{ fontFamily: geist }}
                                class="text-[13px] text-[#101213] dark:text-[#f2f3f5]"
                              >
                                {heading}
                              </Text>
                            </Container>
                          ))}
                        </Column>
                      </Column>
                    </ScrollArea>,
                  )}
                </Column>
              </GlassSidebar>
            </Container>
          </Collapsible>

          {/* Main Editorial Column: Floating Top Capsule + Opaque Typora Canvas + Floating Status Pill */}
          <Column class="w-full h-full">
            {/* Layer 2B: Floating Top iOS 26 Liquid Glass Capsule Toolbar */}
            <Container class="w-full px-6 pt-3 pb-2 justify-center">
              <GlassCapsule className={`w-full max-w-4xl px-4 py-1.5 ${CAPSULE_CLS}`}>
                <Row class="w-full gap-3 items-center">
                  {/* Left: Breadcrumb & Calibrated Save Status Pill */}
                  <Row class="gap-2.5 items-center">
                    <Row class="gap-1.5 items-center">
                      <Link
                        href="/projects"
                        class="text-[13px] font-medium text-[#5a5c60] hover:text-[#0d0e10] dark:text-[#97989b] dark:hover:text-[#f2f3f5]"
                      >
                        <Text
                          style={{ fontFamily: geist }}
                          class="text-[13px] font-medium text-[#5a5c60] dark:text-[#97989b]"
                        >
                          {model.project}
                        </Text>
                      </Link>
                      <Text
                        style={{ fontFamily: geist }}
                        class="text-[13px] text-[#5a5c60]/45 dark:text-[#97989b]/45"
                      >
                        /
                      </Text>
                      <Text
                        style={{ fontFamily: geist }}
                        class="text-[13px] font-semibold text-[#0d0e10] dark:text-[#f2f3f5]"
                      >
                        {model.active_file}
                      </Text>
                    </Row>

                    <Container class="px-2.5 py-0.5 rounded-full bg-[#f0f1f2]/80 dark:bg-white/8 border border-[#151618]/6 dark:border-white/9">
                      <Row class="gap-1.5 items-center">
                        <Container
                          data-dirty={model.dirty}
                          class="size-1.5 rounded-full bg-[#27a453] dark:bg-[#45b164] data-[dirty]:bg-[#ed8100] dark:data-[dirty]:bg-[#f08a2a]"
                        />
                        <Text
                          style={{ fontFamily: geist }}
                          class="text-[11px] font-medium text-[#5a5c60] dark:text-[#97989b]"
                        >
                          {dirtyLabel}
                        </Text>
                      </Row>
                    </Container>
                  </Row>

                  <Spacer />

                  {/* Center: 3-Way Segmented Monochrome Glass Lens (Write | Split | Preview) */}
                  <KitTabs>
                    <KitTabTrigger
                      active={viewMode.eq("write")}
                      className={MODE_TAB_CLS}
                      onClick={setViewMode("write")}
                    >
                      <Text
                        style={{ fontFamily: geist }}
                        data-active={viewMode.eq("write")}
                        class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                      >
                        Write
                      </Text>
                    </KitTabTrigger>
                    <KitTabTrigger
                      active={viewMode.eq("split")}
                      className={MODE_TAB_CLS}
                      onClick={setViewMode("split")}
                    >
                      <Text
                        style={{ fontFamily: geist }}
                        data-active={viewMode.eq("split")}
                        class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                      >
                        Split
                      </Text>
                    </KitTabTrigger>
                    <KitTabTrigger
                      active={viewMode.eq("preview")}
                      className={MODE_TAB_CLS}
                      onClick={setViewMode("preview")}
                    >
                      <Text
                        style={{ fontFamily: geist }}
                        data-active={viewMode.eq("preview")}
                        class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                      >
                        Preview
                      </Text>
                    </KitTabTrigger>
                  </KitTabs>

                  <Spacer />

                  {/* Right: Monochrome Phosphor Controls + Single iOS 26 Blue Save Pill */}
                  <Row class="gap-1.5 items-center">
                    <Tooltip content="Focus Mode">
                      <KitButton
                        variant="ghost"
                        size="icon"
                        data-active={focusMode}
                        className={ICON_BTN_CLS}
                        onClick={setFocusMode.toggle}
                      >
                        {focusMode.branch(
                          <PiArrowsInSimple className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />,
                          <PiArrowsOutSimple className="size-4 text-[#5a5c60] dark:text-[#97989b]" />,
                        )}
                      </KitButton>
                    </Tooltip>

                    <Tooltip content="Insert Section Heading">
                      <KitButton
                        variant="ghost"
                        size="icon"
                        className={ICON_BTN_CLS}
                        onClick={actions.appendHeading()}
                      >
                        <PiHash className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                      </KitButton>
                    </Tooltip>

                    <Tooltip content="Editor Tools">
                      <KitButton
                        variant="ghost"
                        size="icon"
                        data-active={toolsOpen}
                        className={ICON_BTN_CLS}
                        onClick={setToolsOpen.toggle}
                      >
                        <PiSlidersHorizontal
                          data-active={toolsOpen}
                          className="size-4 text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#005cd4] dark:data-[active]:text-[#66b1ff]"
                        />
                      </KitButton>
                    </Tooltip>

                    <KitButton
                      variant="primary"
                      size="sm"
                      className="px-4 py-1.5 rounded-full bg-[#006cec] hover:bg-[#005cd4] active:bg-[#004fb8] dark:bg-[#1e89fd] dark:hover:bg-[#419cff] text-[#fbfcfd] shadow-sm"
                      onClick={actions.save()}
                    >
                      <Text
                        style={{ fontFamily: geist }}
                        class="text-xs font-semibold text-[#fbfcfd]"
                      >
                        Save
                      </Text>
                    </KitButton>
                  </Row>
                </Row>
              </GlassCapsule>
            </Container>

            {/* Optional Compact Floating Quick-Insert Drawer */}
            <Collapsible
              open={toolsOpen}
              axis="y"
              openSize={46}
              closedSize={0}
              slideOffset={-6}
              transition={springs.snappy}
            >
              <Container class="w-full px-6 pb-2 justify-center">
                <Container class="w-full max-w-4xl px-4 py-2 rounded-2xl bg-[#f6f7f8]/84 dark:bg-[#18191b]/86 border border-[#151618]/8 dark:border-white/9 shadow-sm">
                  <Row class="w-full gap-2.5 items-center">
                    <Text
                      style={{ fontFamily: geist }}
                      class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b]"
                    >
                      Quick Insert
                    </Text>
                    <KitButton
                      variant="glass"
                      size="sm"
                      onClick={actions.appendHeading()}
                    >
                      <Row class="gap-1.5 items-center">
                        <PiHash className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                        <Text
                          style={{ fontFamily: geist }}
                          class="text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5]"
                        >
                          Heading
                        </Text>
                      </Row>
                    </KitButton>
                    <KitButton
                      variant="glass"
                      size="sm"
                      onClick={actions.appendCodeBlock()}
                    >
                      <Row class="gap-1.5 items-center">
                        <PiCode className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                        <Text
                          style={{ fontFamily: geist }}
                          class="text-xs font-medium text-[#0d0e10] dark:text-[#f2f3f5]"
                        >
                          Code Block
                        </Text>
                      </Row>
                    </KitButton>
                    <Spacer />
                    <Text
                      style={{ fontFamily: geistMono }}
                      class="text-[11px] text-[#5a5c60] dark:text-[#97989b]"
                    >
                      {model.status_msg}
                    </Text>
                  </Row>
                </Container>
              </Container>
            </Collapsible>

            {/* Layer 1: Expansive Opaque Typora Editorial Canvas */}
            <Container class="w-full h-full px-6 py-2 bg-white dark:bg-[#121315]">
              <Motion
                initial={{ y: 4, opacity: 0 }}
                animate={{ y: 0, opacity: 1 }}
                transition={springs.smooth}
              >
                <Container class="w-full h-full">
              {viewMode.eq("write").branch(
                <Container class="w-full h-full justify-center bg-white dark:bg-[#121315]">
                  <KitMarkdownEditor
                    content={model.content}
                    onAction={actions.setContent}
                    style={{ fontFamily: geistMono, fontSize: 15 }}
                    placeholder="Start writing in distraction-free Markdown..."
                    className="w-full max-w-3xl h-full pt-4 pb-8 px-6 bg-white dark:bg-[#121315]"
                  />
                </Container>,
                viewMode.eq("preview").branch(
                  <Container class="w-full h-full justify-center bg-white dark:bg-[#121315]">
                    <KitMarkdownView
                      id="typora-preview"
                      source={model.content}
                      className="w-full max-w-3xl pt-4 pb-12 px-8 bg-white dark:bg-[#121315]"
                    />
                  </Container>,
                  <KitResizableSplit id="typora-split" axis="horizontal">
                    <KitMarkdownEditor
                      content={model.content}
                      onAction={actions.setContent}
                      style={{ fontFamily: geistMono, fontSize: 14 }}
                      placeholder="Write Markdown..."
                      className="w-full h-full p-6 bg-white dark:bg-[#121315]"
                    />
                    <KitMarkdownView
                      id="typora-split-preview"
                      source={model.content}
                      className="w-full h-full p-6 bg-white dark:bg-[#121315]"
                    />
                  </KitResizableSplit>,
                ),
              )}
                </Container>
              </Motion>
            </Container>

            {/* Layer 2C: Floating Bottom-Right Liquid Glass Status Pill */}
            <Container class="w-full px-6 pb-3 pt-1 bg-white dark:bg-[#121315]">
              <Row class="w-full items-center gap-3">
                {model.save_has_error.branch(
                  <Container class="px-3 py-1 rounded-full bg-[#e12330]/10 border border-[#e12330]/25">
                    <Text
                      style={{ fontFamily: geist }}
                      class="text-[11px] font-medium text-[#e12330] dark:text-[#f14348]"
                    >
                      {model.save_error}
                    </Text>
                  </Container>,
                )}
                {hasSaveMsg.branch(
                  <Container class="px-3 py-1 rounded-full bg-[#27a453]/10 border border-[#27a453]/22">
                    <Text
                      style={{ fontFamily: geist }}
                      class="text-[11px] font-medium text-[#27a453] dark:text-[#45b164]"
                    >
                      {model.save_data}
                    </Text>
                  </Container>,
                )}

                <Spacer />

                <GlassCapsule className={`px-3.5 py-1.5 ${CAPSULE_CLS}`}>
                  <Row class="gap-2.5 items-center">
                    {model.show_stats().branch(
                      <Row class="gap-2.5 items-center">
                        <Text
                          style={{ fontFamily: geistMono }}
                          class="text-[11px] text-[#5a5c60] dark:text-[#97989b]"
                        >
                          {model.stats_text()}
                        </Text>
                        <Text class="text-[11px] text-[#5a5c60]/40 dark:text-[#97989b]/40">
                          |
                        </Text>
                      </Row>,
                    )}
                    <Text
                      style={{ fontFamily: geistMono }}
                      class="text-[11px] text-[#5a5c60] dark:text-[#97989b]"
                    >
                      UTF-8
                    </Text>
                    <Text class="text-[11px] text-[#5a5c60]/40 dark:text-[#97989b]/40">
                      |
                    </Text>
                    <Tooltip content="Toggle Focus Mode">
                      <KitButton
                        variant="ghost"
                        size="icon"
                        data-active={focusMode}
                        className="p-1 rounded-full hover:bg-[#101213]/6 dark:hover:bg-white/10"
                        onClick={setFocusMode.toggle}
                      >
                        {focusMode.branch(
                          <PiArrowsInSimple className="size-3.5 text-[#005cd4] dark:text-[#66b1ff]" />,
                          <PiArrowsOutSimple className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />,
                        )}
                      </KitButton>
                    </Tooltip>
                  </Row>
                </GlassCapsule>
              </Row>
            </Container>
          </Column>
        </Row>
      </Container>

      {/* New Document Liquid Glass Sheet */}
      <KitDialog
        open={newFileOpen}
        onClose={setNewFileOpen(false)}
        title="Create Markdown File"
        description="Add a new .md document to the active workspace."
        className="rounded-2xl bg-white/92 border-[#151618]/8 dark:bg-[#18191b]/92 dark:border-white/10"
        footer={
          <>
            <Spacer />
            <KitButton
              variant="subtle"
              size="sm"
              className="rounded-full"
              onClick={setNewFileOpen(false)}
            >
              Cancel
            </KitButton>
            <KitButton
              variant="primary"
              size="sm"
              className="rounded-full bg-[#006cec] hover:bg-[#005cd4] dark:bg-[#1e89fd] text-[#fbfcfd]"
              onClick={batch(
                actions.createFile(draftFileName),
                setDraftFileName.clear,
                setNewFileOpen(false),
              )}
            >
              Create
            </KitButton>
          </>
        }
      >
        <Column class="w-full gap-1.5">
          <Text
            style={{ fontFamily: geist }}
            class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b]"
          >
            Filename
          </Text>
          <KitInput
            id="new-doc-name"
            value={draftFileName}
            onChange={setDraftFileName}
            placeholder="notes.md"
            style={{ fontFamily: geistMono }}
          />
        </Column>
      </KitDialog>
    </Stack>
  );
}
