import {
  PiArrowsInSimple,
  PiArrowsOutSimple,
  PiCopy,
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
  Link,
  batch,
  useUiState,
  useWindowTitle,
} from "@draki/core";
import { Collapsible, Motion, springs } from "@draki/motion";
import {
  Column,
  Container,
  Markdown,
  PaneGrid,
  Row,
  ScrollArea,
  Spacer,
  Stack,
  Text,
  TextEditor,
} from "@draki/core";
import {
  Button,
  Dialog,
  EmptyState,
  Label,
  Separator,
  UiInput,
  UiSelect,
  UiTooltip,
} from "@draki/ui";
import { geist, geistMono } from "./fonts.ts";
import { actions, model } from "./.draki/page.gen";

const HIGHLIGHT_THEMES = [
  "base16-ocean",
  "solarized-dark",
  "base16-eighties",
  "base16-mocha",
  "inspired-github",
] as const;

const WORKSPACE_PROJECTS = [
  "draki-docs",
  "rust-notes",
  "product-specs",
] as const;

const GLASS_SIDEBAR_CLS =
  "w-64 h-full p-3 rounded-2xl bg-[#f6f7f8]/84 dark:bg-[#090a0b]/86 border border-[#151618]/8 dark:border-white/7 shadow-lg dark:shadow-none transition-colors duration-200";

const GLASS_CAPSULE_CLS =
  "rounded-full bg-[#fdfdfe]/78 dark:bg-[#121314]/72 border border-[#151618]/8 dark:border-white/10 shadow-md dark:shadow-none transition-colors duration-200";

const SEGMENT_TRACK_CLS =
  "p-0.5 rounded-full bg-[#101213]/7 dark:bg-white/11 border border-[#151618]/6 dark:border-white/10";

const SEGMENT_TAB_CLS =
  "px-3.5 py-1 rounded-full text-xs font-medium bg-transparent text-[#5a5c60] hover:bg-white/50 dark:text-[#97989b] dark:hover:bg-white/8 data-[active]:bg-white data-[active]:text-[#0d0e10] data-[active]:shadow-sm dark:data-[active]:bg-white/16 dark:data-[active]:text-[#f2f3f5] transition-colors duration-200";

const SIDEBAR_TAB_TRACK_CLS =
  "w-full p-0.5 rounded-full bg-[#101213]/7 dark:bg-white/11 border border-[#151618]/6 dark:border-white/10";

const SIDEBAR_TAB_BTN_CLS =
  "w-full px-2.5 py-1.5 rounded-full text-xs font-medium bg-transparent text-[#5a5c60] hover:bg-white/50 dark:text-[#97989b] dark:hover:bg-white/8 data-[active]:bg-white data-[active]:text-[#0d0e10] data-[active]:shadow-sm dark:data-[active]:bg-white/16 dark:data-[active]:text-[#f2f3f5] transition-colors duration-200";

const PROJECT_PILL_CLS =
  "px-2.5 py-0.5 rounded-full text-[11px] font-medium bg-white/75 hover:bg-white text-[#5a5c60] border border-[#151618]/7 dark:bg-[#1e1f21]/76 dark:hover:bg-[#2a2b2d]/86 dark:text-[#97989b] dark:border-white/9 data-[active]:bg-[#006cec]/12 data-[active]:text-[#005cd4] data-[active]:border-[#006cec]/20 dark:data-[active]:bg-[#1e89fd]/20 dark:data-[active]:text-[#66b1ff] dark:data-[active]:border-[#1e89fd]/25";

const FILE_ROW_BTN_CLS =
  "w-full px-3 py-1.5 rounded-full bg-transparent hover:bg-[#101213]/5 dark:hover:bg-white/8 data-[active]:bg-[#006cec]/12 data-[active]:hover:bg-[#006cec]/16 dark:data-[active]:bg-[#1e89fd]/20 dark:data-[active]:hover:bg-[#1e89fd]/25 transition-colors duration-200";

const TOOLBAR_ICON_BTN_CLS =
  "p-1.5 rounded-full bg-transparent text-[#5a5c60] hover:bg-[#101213]/6 dark:text-[#97989b] dark:hover:bg-white/10 data-[active]:bg-[#006cec]/12 data-[active]:text-[#005cd4] dark:data-[active]:bg-[#1e89fd]/20 dark:data-[active]:text-[#66b1ff] transition-colors duration-200";

export default function EditorWorkspacePage() {
  useWindowTitle("DrakiMark · ", model.active_file);

  const [searchQuery, setSearchQuery] = useUiState("", "searchQuery");
  const [sidebarTab, setSidebarTab] = useUiState<"files" | "outline">(
    "files",
    "sidebarTab",
  );
  const [viewMode, setViewMode] = useUiState<"editor" | "split" | "preview">(
    "split",
    "viewMode",
  );
  const [focusMode, setFocusMode] = useUiState(false, "focusMode");
  const [tuneOpen, setTuneOpen] = useUiState(false, "tuneOpen");
  const [hlTheme, setHlTheme] = useUiState("base16-ocean", "hlTheme");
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
              <Container class={GLASS_SIDEBAR_CLS}>
                <Column class="w-full h-full gap-3">
                  {/* Two-Tab Recessed Glass Switcher: Files | Outline */}
                  <Container class={SIDEBAR_TAB_TRACK_CLS}>
                    <Row class="w-full gap-0.5 items-center">
                      <Button
                        variant="ghost"
                        size="sm"
                        data-active={sidebarTab.eq("files")}
                        className={SIDEBAR_TAB_BTN_CLS}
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
                      </Button>
                      <Button
                        variant="ghost"
                        size="sm"
                        data-active={sidebarTab.eq("outline")}
                        className={SIDEBAR_TAB_BTN_CLS}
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
                      </Button>
                    </Row>
                  </Container>

                  {/* Rounded-Full iOS 26 Pill Search Field */}
                  <Container class="w-full px-3 py-1 rounded-full bg-[#f0f1f2]/70 dark:bg-[#18191b]/75 border border-[#151618]/7 dark:border-white/9">
                    <Row class="w-full gap-2 items-center">
                      <PiMagnifyingGlass className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />
                      <UiInput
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
                          <UiTooltip content="New document" position="right">
                            <Button
                              variant="ghost"
                              size="icon"
                              className="p-1.5 rounded-full hover:bg-[#101213]/6 dark:hover:bg-white/10"
                              onClick={setNewFileOpen(true)}
                            >
                              <PiPlus className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                            </Button>
                          </UiTooltip>
                        </Row>

                        <Row class="w-full gap-1 flex-wrap items-center">
                          {WORKSPACE_PROJECTS.map((proj) => (
                            <Button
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
                            </Button>
                          ))}
                        </Row>
                      </Column>

                      {/* Rounded-Full Document List with Phosphor Fill Active Glyph */}
                      <ScrollArea class="w-full h-full">
                        <Column class="w-full gap-0.5 pb-2">
                          {visibleFiles.isEmpty().branch(
                            <EmptyState
                              title="No matching files"
                              className="p-4 rounded-2xl bg-white/60 dark:bg-white/5 border-[#151618]/7 dark:border-white/8"
                            />,
                            visibleFiles.each((file) => (
                              <Row class="w-full gap-0.5 items-center">
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  data-active={file.eq(model.active_file)}
                                  className={FILE_ROW_BTN_CLS}
                                  onClick={actions.openFile(file)}
                                >
                                  <Row class="w-full gap-2 items-center">
                                    {file.eq(model.active_file).branch(
                                      <PiFileTextFill className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />,
                                      <PiFileText className="size-4 text-[#5a5c60] dark:text-[#97989b]" />,
                                    )}
                                    <Text
                                      style={{ fontFamily: geist }}
                                      data-active={file.eq(model.active_file)}
                                      class="text-[13px] font-medium text-[#101213] dark:text-[#f2f3f5] data-[active]:text-[#005cd4] dark:data-[active]:text-[#66b1ff]"
                                    >
                                      {file}
                                    </Text>
                                    <Spacer />
                                  </Row>
                                </Button>
                                <Button
                                  variant="ghost"
                                  size="icon"
                                  className="p-1.5 rounded-full hover:bg-[#e12330]/10 dark:hover:bg-[#f14348]/15"
                                  onClick={actions.deleteFile(file)}
                                >
                                  <PiTrash className="size-3.5 text-[#5a5c60]/70 dark:text-[#97989b]/70" />
                                </Button>
                              </Row>
                            )),
                          )}
                        </Column>
                      </ScrollArea>

                      <Separator className="bg-[#151618]/7 dark:bg-white/8" />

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
              </Container>
            </Container>
          </Collapsible>

          {/* Main Editorial Column: Floating Top Capsule + Opaque Typora Canvas + Floating Status Pill */}
          <Column class="w-full h-full">
            {/* Layer 2B: Floating Top iOS 26 Liquid Glass Capsule Toolbar */}
            <Container class="w-full px-6 pt-3 pb-2 justify-center">
              <Container class={`w-full max-w-4xl px-4 py-1.5 ${GLASS_CAPSULE_CLS}`}>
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
                  <Container class={SEGMENT_TRACK_CLS}>
                    <Row class="gap-0.5 items-center">
                      <Button
                        variant="ghost"
                        size="sm"
                        data-active={viewMode.eq("editor")}
                        className={SEGMENT_TAB_CLS}
                        onClick={setViewMode("editor")}
                      >
                        <Text
                          style={{ fontFamily: geist }}
                          data-active={viewMode.eq("editor")}
                          class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                        >
                          Write
                        </Text>
                      </Button>
                      <Button
                        variant="ghost"
                        size="sm"
                        data-active={viewMode.eq("split")}
                        className={SEGMENT_TAB_CLS}
                        onClick={setViewMode("split")}
                      >
                        <Text
                          style={{ fontFamily: geist }}
                          data-active={viewMode.eq("split")}
                          class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                        >
                          Split
                        </Text>
                      </Button>
                      <Button
                        variant="ghost"
                        size="sm"
                        data-active={viewMode.eq("preview")}
                        className={SEGMENT_TAB_CLS}
                        onClick={setViewMode("preview")}
                      >
                        <Text
                          style={{ fontFamily: geist }}
                          data-active={viewMode.eq("preview")}
                          class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#0d0e10] dark:data-[active]:text-[#f2f3f5]"
                        >
                          Preview
                        </Text>
                      </Button>
                    </Row>
                  </Container>

                  <Spacer />

                  {/* Right: Monochrome Phosphor Controls + Single iOS 26 Blue Save Pill */}
                  <Row class="gap-1.5 items-center">
                    <UiTooltip content="Focus Mode" position="bottom">
                      <Button
                        variant="ghost"
                        size="icon"
                        data-active={focusMode}
                        className={TOOLBAR_ICON_BTN_CLS}
                        onClick={setFocusMode.toggle}
                      >
                        {focusMode.branch(
                          <PiArrowsInSimple className="size-4 text-[#005cd4] dark:text-[#66b1ff]" />,
                          <PiArrowsOutSimple className="size-4 text-[#5a5c60] dark:text-[#97989b]" />,
                        )}
                      </Button>
                    </UiTooltip>

                    <UiTooltip content="Copy Markdown" position="bottom">
                      <Button
                        variant="ghost"
                        size="icon"
                        className={TOOLBAR_ICON_BTN_CLS}
                        onClick={actions.copyEditor()}
                      >
                        <PiCopy className="size-4 text-[#5a5c60] dark:text-[#97989b]" />
                      </Button>
                    </UiTooltip>

                    <UiTooltip content="Syntax Theme" position="bottom">
                      <Button
                        variant="ghost"
                        size="icon"
                        data-active={tuneOpen}
                        className={TOOLBAR_ICON_BTN_CLS}
                        onClick={setTuneOpen.toggle}
                      >
                        <PiSlidersHorizontal
                          data-active={tuneOpen}
                          className="size-4 text-[#5a5c60] dark:text-[#97989b] data-[active]:text-[#005cd4] dark:data-[active]:text-[#66b1ff]"
                        />
                      </Button>
                    </UiTooltip>

                    <Button
                      variant="default"
                      size="sm"
                      disabled={model.save_pending}
                      className="px-4 py-1.5 rounded-full bg-[#006cec] hover:bg-[#005cd4] active:bg-[#004fb8] dark:bg-[#1e89fd] dark:hover:bg-[#419cff] text-[#fbfcfd] shadow-sm"
                      onClick={actions.save()}
                    >
                      <Text
                        style={{ fontFamily: geist }}
                        class="text-xs font-semibold text-[#fbfcfd]"
                      >
                        Save
                      </Text>
                    </Button>
                  </Row>
                </Row>
              </Container>
            </Container>

            {/* Optional Compact Floating Syntax Theme Drawer */}
            <Collapsible
              open={tuneOpen}
              axis="y"
              openSize={46}
              closedSize={0}
              slideOffset={-6}
              transition={springs.snappy}
            >
              <Container class="w-full px-6 pb-2 justify-center">
                <Container class="w-full max-w-4xl px-4 py-2 rounded-2xl bg-[#f6f7f8]/84 dark:bg-[#18191b]/86 border border-[#151618]/8 dark:border-white/9 shadow-sm">
                  <Row class="w-full gap-3 items-center">
                    <Text
                      style={{ fontFamily: geist }}
                      class="text-xs font-medium text-[#5a5c60] dark:text-[#97989b]"
                    >
                      Syntect Highlight Theme
                    </Text>
                    <UiSelect
                      options={HIGHLIGHT_THEMES}
                      value={hlTheme}
                      onChange={setHlTheme}
                      className="w-44"
                    />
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

            {/* Layer 1: Expansive Opaque Typora Editorial Writing Canvas */}
            <Container class="w-full h-full px-6 py-2 bg-white dark:bg-[#121315]">
              <Motion
                initial={{ y: 4, scale: 0.995, opacity: 0 }}
                animate={{ y: 0, scale: 1, opacity: 1 }}
                transition={springs.smooth}
              >
                <Container class="w-full h-full">
                  {viewMode.eq("editor").branch(
                    <Container class="w-full h-full justify-center bg-white dark:bg-[#121315]">
                      <Container class="w-full max-w-3xl h-full pt-4 pb-6 px-4 bg-white dark:bg-[#121315]">
                        <TextEditor
                          content={model.editor}
                          onAction={actions.onEditorAction}
                          highlight="md"
                          highlightTheme={hlTheme}
                          style={{ fontFamily: geistMono, fontSize: 15, padding: 20, height: "100%" }}
                          placeholder="Start writing in distraction-free Markdown..."
                        />
                      </Container>
                    </Container>,
                    viewMode.eq("preview").branch(
                      <ScrollArea class="w-full h-full">
                        <Container class="w-full justify-center bg-white dark:bg-[#121315]">
                          <Container class="w-full max-w-3xl px-8 pt-6 pb-14 bg-white dark:bg-[#121315]">
                            <Markdown items={model.preview} style={{ fontSize: 16 }} />
                          </Container>
                        </Container>
                      </ScrollArea>,
                      <PaneGrid
                        axis="vertical"
                        ratio={0.5}
                        spacing={12}
                        class="w-full h-full"
                        panes={[
                          {
                            content: (
                              <Container class="w-full h-full p-3 bg-white dark:bg-[#121315]">
                                <TextEditor
                                  content={model.editor}
                                  onAction={actions.onEditorAction}
                                  highlight="md"
                                  highlightTheme={hlTheme}
                                  style={{ fontFamily: geistMono, fontSize: 14, padding: 14, height: "100%" }}
                                  placeholder="Write Markdown..."
                                />
                              </Container>
                            ),
                          },
                          {
                            content: (
                              <Container class="w-full h-full px-6 py-4 bg-white dark:bg-[#121315]">
                                <ScrollArea class="w-full h-full">
                                  <Markdown items={model.preview} style={{ fontSize: 15 }} />
                                </ScrollArea>
                              </Container>
                            ),
                          },
                        ]}
                      />,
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

                <Container class={`px-3.5 py-1.5 ${GLASS_CAPSULE_CLS}`}>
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
                    <Text
                      style={{ fontFamily: geistMono }}
                      class="text-[11px] text-[#5a5c60] dark:text-[#97989b]"
                    >
                      UTF-8
                    </Text>
                    <Text class="text-[11px] text-[#5a5c60]/40 dark:text-[#97989b]/40">
                      |
                    </Text>
                    <UiTooltip content="Toggle Focus Mode" position="top">
                      <Button
                        variant="ghost"
                        size="icon"
                        data-active={focusMode}
                        className="p-1 rounded-full text-[#5a5c60] hover:bg-[#101213]/6 dark:text-[#97989b] dark:hover:bg-white/10"
                        onClick={setFocusMode.toggle}
                      >
                        {focusMode.branch(
                          <PiArrowsInSimple className="size-3.5 text-[#005cd4] dark:text-[#66b1ff]" />,
                          <PiArrowsOutSimple className="size-3.5 text-[#5a5c60] dark:text-[#97989b]" />,
                        )}
                      </Button>
                    </UiTooltip>
                  </Row>
                </Container>
              </Row>
            </Container>
          </Column>
        </Row>
      </Container>

      {/* New File Liquid Glass Sheet */}
      <Dialog
        open={newFileOpen}
        onClose={setNewFileOpen(false)}
        title="Create Markdown File"
        description="Add a new .md document to the active workspace."
        className="rounded-2xl bg-white/92 border-[#151618]/8 dark:bg-[#18191b]/92 dark:border-white/10"
        footer={
          <>
            <Spacer />
            <Button
              variant="outline"
              size="sm"
              className="rounded-full"
              onClick={setNewFileOpen(false)}
            >
              Cancel
            </Button>
            <Button
              variant="default"
              size="sm"
              className="rounded-full bg-[#006cec] hover:bg-[#005cd4] dark:bg-[#1e89fd] text-[#fbfcfd]"
              onClick={batch(
                actions.createFile(draftFileName),
                setDraftFileName.clear,
                setNewFileOpen(false),
              )}
            >
              Create
            </Button>
          </>
        }
      >
        <Column class="w-full gap-1.5">
          <Label>Filename</Label>
          <UiInput
            value={draftFileName}
            onChange={setDraftFileName}
            placeholder="notes.md"
            style={{ fontFamily: geistMono }}
          />
        </Column>
      </Dialog>
    </Stack>
  );
}
