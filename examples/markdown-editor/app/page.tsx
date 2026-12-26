import {
  FiCopy,
  FiFileText,
  FiHash,
  FiPlus,
  FiSave,
  FiTrash2,
  } from "react-icons/fi";
import { Motion,
  batch,
  useUiState,
  useWindowTitle } from "@draki/core";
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
  Badge,
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbSeparator,
  Button,
  Dialog,
  EmptyState,
  Label,
  Separator,
  TabTrigger,
  Tabs,
  UiInput,
  UiSelect,
} from "@draki/ui";
import { mono } from "./fonts.ts";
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

const PROJECT_PILL_CLS =
  "px-2 py-0.5 rounded-full text-xs data-[active]:bg-zinc-900 data-[active]:hover:bg-zinc-800 data-[active]:text-zinc-50 data-[active]:border-zinc-900 dark:data-[active]:bg-zinc-100 dark:data-[active]:hover:bg-zinc-200 dark:data-[active]:text-zinc-900 dark:data-[active]:border-zinc-100";

const FILE_ROW_BTN_CLS =
  "w-full px-2 py-1.5 rounded-md data-[active]:bg-zinc-100 data-[active]:hover:bg-zinc-200 dark:data-[active]:bg-zinc-800 dark:data-[active]:hover:bg-zinc-700";

export default function EditorWorkspacePage() {
  useWindowTitle("DrakiMark · ", model.active_file);

  const [searchQuery, setSearchQuery] = useUiState("", "searchQuery");
  const [viewMode, setViewMode] = useUiState<"editor" | "split" | "preview">(
    "split",
    "viewMode",
  );
  const [hlTheme, setHlTheme] = useUiState("base16-ocean", "hlTheme");
  const [newFileOpen, setNewFileOpen] = useUiState(false, "newFileOpen");
  const [draftFileName, setDraftFileName] = useUiState("", "draftFileName");

  const trimmedQuery = searchQuery.trim();
  const visibleFiles = model.files.filter((f) =>
    trimmedQuery.isEmpty().or(f.containsCi(trimmedQuery)),
  );
  const dirtyLabel = model.dirty.select("Unsaved", "Saved");
  const filesHeader = model.files.len().wrapText("FILES (", ")");
  const hasSaveMsg = model.save_has_error
    .not()
    .and(model.save_data.isEmpty().not());

  return (
    <Stack class="w-full h-full">
      <Container class="w-full h-full bg-white dark:bg-zinc-950">
        <Column class="w-full h-full">
          {/* Top Toolbar & Breadcrumb Bar */}
          <Container class="w-full px-4 py-2 bg-zinc-50 dark:bg-zinc-950">
            <Row class="w-full gap-3 items-center">
              <Row class="gap-2 items-center">
                <Breadcrumb>
                  <BreadcrumbItem href="/projects">
                    {model.project}
                  </BreadcrumbItem>
                  <BreadcrumbSeparator />
                  <BreadcrumbItem>docs</BreadcrumbItem>
                  <BreadcrumbSeparator />
                  <BreadcrumbItem current>{model.active_file}</BreadcrumbItem>
                </Breadcrumb>
                <Badge
                  variant="success"
                  data-dirty={model.dirty}
                  className="data-[dirty]:bg-red-500/15 data-[dirty]:border-red-500/30 data-[dirty]:text-red-700 dark:data-[dirty]:bg-red-500/20 dark:data-[dirty]:border-red-500/40 dark:data-[dirty]:text-red-300"
                >
                  {dirtyLabel}
                </Badge>
              </Row>

              <Spacer />

              <Tabs>
                <TabTrigger
                  active={viewMode.eq("editor")}
                  onClick={setViewMode("editor")}
                >
                  Editor
                </TabTrigger>
                <TabTrigger
                  active={viewMode.eq("split")}
                  onClick={setViewMode("split")}
                >
                  Split
                </TabTrigger>
                <TabTrigger
                  active={viewMode.eq("preview")}
                  onClick={setViewMode("preview")}
                >
                  Preview
                </TabTrigger>
              </Tabs>

              <Spacer />

              <Row class="gap-2 items-center">
                <UiSelect
                  options={HIGHLIGHT_THEMES}
                  value={hlTheme}
                  onChange={setHlTheme}
                  className="w-40"
                />
                <Button
                  variant="outline"
                  size="sm"
                  onClick={actions.copyEditor()}
                >
                  <Row class="gap-1.5 items-center">
                    <FiCopy className="size-3.5" />
                    <Text class="text-xs font-medium">Copy</Text>
                  </Row>
                </Button>
                <Button
                  variant="default"
                  size="sm"
                  disabled={model.save_pending}
                  onClick={actions.save()}
                >
                  <Row class="gap-1.5 items-center">
                    <FiSave className="size-3.5" />
                    <Text class="text-xs font-medium">Save</Text>
                  </Row>
                </Button>
              </Row>
            </Row>
          </Container>

          <Separator />

          {/* Main Body Row */}
          <Row class="w-full h-full">
            {/* Left File Explorer & Outline Panel */}
            <Container class="w-60 h-full bg-zinc-50/70 dark:bg-zinc-900/40">
              <Column class="w-full h-full">
                <Column class="w-full px-3 py-3 gap-2">
                  <Row class="w-full items-center">
                    <Text class="text-xs font-semibold text-zinc-500 dark:text-zinc-400">
                      {filesHeader}
                    </Text>
                    <Spacer />
                    <Button
                      variant="ghost"
                      size="icon"
                      className="p-1"
                      onClick={setNewFileOpen(true)}
                    >
                      <FiPlus className="size-3.5 text-zinc-600 dark:text-zinc-300" />
                    </Button>
                  </Row>

                  {/* Project Quick-Switcher */}
                  <Row class="w-full gap-1 flex-wrap items-center">
                    {WORKSPACE_PROJECTS.map((proj) => (
                      <Button
                        variant="outline"
                        size="sm"
                        data-active={model.project.eq(proj)}
                        className={PROJECT_PILL_CLS}
                        onClick={actions.switchProject(proj)}
                      >
                        {proj}
                      </Button>
                    ))}
                  </Row>

                  <UiInput
                    placeholder="Filter files..."
                    value={searchQuery}
                    onChange={setSearchQuery}
                    className="px-2.5 py-1.5 text-xs"
                  />
                </Column>

                {/* Filtered File List */}
                <ScrollArea class="w-full h-full">
                  <Column class="w-full px-2 pb-3 gap-1">
                    {visibleFiles.isEmpty().branch(
                      <EmptyState title="No matching files" className="p-4" />,
                      visibleFiles.each((file) => (
                        <Row class="w-full gap-1 items-center">
                          <Button
                            variant="ghost"
                            size="sm"
                            data-active={file.eq(model.active_file)}
                            className={FILE_ROW_BTN_CLS}
                            onClick={actions.openFile(file)}
                          >
                            <Row class="w-full gap-2 items-center">
                              <FiFileText
                                data-active={file.eq(model.active_file)}
                                className="size-3.5 text-zinc-500 dark:text-zinc-400 data-[active]:text-zinc-900 dark:data-[active]:text-zinc-100"
                              />
                              <Text
                                data-active={file.eq(model.active_file)}
                                class="text-xs font-medium text-zinc-700 dark:text-zinc-300 data-[active]:text-zinc-900 dark:data-[active]:text-zinc-100"
                              >
                                {file}
                              </Text>
                              <Spacer />
                            </Row>
                          </Button>
                          <Button
                            variant="ghost"
                            size="icon"
                            className="p-1.5 hover:text-red-600 dark:hover:text-red-400"
                            onClick={actions.deleteFile(file)}
                          >
                            <FiTrash2 className="size-3.5 text-zinc-400 dark:text-zinc-500" />
                          </Button>
                        </Row>
                      )),
                    )}
                  </Column>
                </ScrollArea>

                <Separator />

                {/* Live Document Outline */}
                <Column class="w-full px-3 py-3 gap-2">
                  <Row class="w-full gap-1.5 items-center">
                    <FiHash className="size-3 text-zinc-500 dark:text-zinc-400" />
                    <Text class="text-xs font-semibold text-zinc-500 dark:text-zinc-400">
                      OUTLINE
                    </Text>
                  </Row>
                  <Column class="w-full gap-1">
                    {model.outline().each((heading) => (
                      <Text class="text-xs text-zinc-600 dark:text-zinc-400">
                        {heading}
                      </Text>
                    ))}
                  </Column>
                </Column>
              </Column>
            </Container>

            <Separator orientation="vertical" />

            {/* Editor / Split / Preview Workspace */}
            <Container
              data-mode={viewMode}
              class="w-full h-full p-3 bg-zinc-50/40 dark:bg-zinc-950 data-[mode=preview]:bg-white dark:data-[mode=preview]:bg-zinc-950"
            >
              <Motion
                initial={{ y: 6, scale: 0.99 }}
                animate={{ y: 0, scale: 1 }}
                transition={{ duration: 0.25, ease: "easeOut" }}
              >
                <Container class="w-full h-full">
                  {viewMode.eq("editor").branch(
                    <Container class="w-full h-full rounded-lg border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-950">
                      <TextEditor
                        content={model.editor}
                        onAction={actions.onEditorAction}
                        highlight="md"
                        highlightTheme={hlTheme}
                        font={mono}
                        size={14}
                        padding={16}
                        height="fill"
                        placeholder="Start writing Markdown..."
                      />
                    </Container>,
                    viewMode.eq("preview").branch(
                      <Container class="w-full h-full rounded-lg border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-950">
                        <ScrollArea class="w-full h-full">
                          <Container class="w-full p-6">
                            <Markdown items={model.preview} size={15} />
                          </Container>
                        </ScrollArea>
                      </Container>,
                      <PaneGrid
                        axis="vertical"
                        ratio={0.5}
                        spacing={8}
                        width="fill"
                        height="fill"
                        panes={[
                          {
                            title: "Markdown Source (Syntect)",
                            content: (
                              <Container class="w-full h-full p-2 bg-white dark:bg-zinc-950">
                                <TextEditor
                                  content={model.editor}
                                  onAction={actions.onEditorAction}
                                  highlight="md"
                                  highlightTheme={hlTheme}
                                  font={mono}
                                  size={14}
                                  padding={12}
                                  height="fill"
                                  placeholder="Write Markdown..."
                                />
                              </Container>
                            ),
                          },
                          {
                            title: "Live Rendered Preview",
                            content: (
                              <Container class="w-full h-full p-4 bg-white dark:bg-zinc-950">
                                <ScrollArea class="w-full h-full">
                                  <Markdown items={model.preview} size={15} />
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
          </Row>

          <Separator />

          {/* Bottom Status Bar */}
          <Container class="w-full px-4 py-1.5 bg-zinc-50 dark:bg-zinc-950">
            <Row class="w-full gap-3 items-center">
              <Text
                font={mono}
                class="text-xs text-zinc-500 dark:text-zinc-400"
              >
                {model.project}/{model.active_file} · Markdown (Syntect) ·{" "}
                {model.status_msg}
              </Text>
              {model.save_has_error.branch(
                <Text class="text-xs text-red-500">{model.save_error}</Text>,
              )}
              {hasSaveMsg.branch(
                <Text class="text-xs text-emerald-600 dark:text-emerald-400">
                  {model.save_data}
                </Text>,
              )}
              <Spacer />
              <Text
                font={mono}
                class="text-xs text-zinc-500 dark:text-zinc-400"
              >
                {model.stats_text()} · {hlTheme}
              </Text>
            </Row>
          </Container>
        </Column>
      </Container>

      {/* New File Dialog */}
      <Dialog
        open={newFileOpen}
        onClose={setNewFileOpen(false)}
        title="Create Markdown File"
        description="Add a new .md document to the active workspace."
        footer={
          <>
            <Spacer />
            <Button
              variant="outline"
              size="sm"
              onClick={setNewFileOpen(false)}
            >
              Cancel
            </Button>
            <Button
              variant="default"
              size="sm"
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
            font={mono}
          />
        </Column>
      </Dialog>
    </Stack>
  );
}
