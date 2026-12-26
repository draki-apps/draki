import {
  twMerge } from "tailwind-merge";
import {
  batch,
  clipboard,
  focus,
  localImage,
  useTheme,
  useUiState,
  useWindowTitle,
} from "@draki/core";
import { Motion } from "@draki/motion";
import {
  Button,
  Checkbox,
  Column,
  ComboBox,
  Container,
  Divider,
  Grid,
  Image,
  Input,
  Markdown,
  Modal,
  MouseArea,
  PaneGrid,
  Progress,
  QrCode,
  Radio,
  Row,
  Select,
  Slider,
  Spacer,
  Stack,
  Switch,
  Table,
  Text,
  TextEditor,
  Tooltip,
} from "@draki/core";
import { Pin, VerticalSlider } from "@draki/iced-core";
import {
  FiCheckCircle,
  FiCode,
  FiImage,
  FiLayers,
  FiMousePointer,
  FiPlus,
  FiSliders,
  FiTrash2,
} from "react-icons/fi";
import { mono } from "@/app/fonts";
import { Panel } from "@/components/ui/panel";
import { actions, model } from "./.draki/page.gen";

const bannerImg = localImage("../../assets/draki-banner.png");

const MARKDOWN_DEMO = `### Native Iced Markdown

Draki compiles **TSX** directly to pure Rust with *zero JS runtime* and **zero page.rs**.

- Supports headings, lists, \`inline code\`, and [clickable links](https://github.com/draki-apps/draki)
- Compiler automatically manages internal widget state (zero Iced type leakage!)`;

const INITIAL_NOTES = `// Native Iced TextEditor (auto-managed — zero page.rs!)
fn hello() {
    println!("Zero JS runtime, zero boilerplate!");
}`;

const FRAMEWORKS = [
  "Iced 0.14 (Rust)",
  "GPUI (Rust)",
  "Slint (Rust)",
  "SwiftUI (Apple)",
  "Jetpack Compose (Android)",
] as const;

const CAPABILITY_ROWS = [
  { widget: "Table", backend: "iced::widget::table", zeroRs: "Yes" },
  { widget: "PaneGrid", backend: "iced::widget::pane_grid", zeroRs: "Yes (auto resize/drag)" },
  { widget: "Modal / Opaque", backend: "iced::widget::opaque", zeroRs: "Yes (blocks click-through)" },
  { widget: "Focus Ops", backend: "iced::widget::operation::focus", zeroRs: "Yes (Task<Message>)" },
] as const;

export default function WidgetsShowcasePage() {
  useWindowTitle("Widgets · Native Iced 0.14");
  const theme = useTheme();
  const [modalOpen, setModalOpen] = useUiState(false, "modalOpen");
  const [draftItem, setDraftItem] = useUiState("", "draftItem");
  const [secretMode, setSecretMode] = useUiState(false, "secretMode");
  const [agreeTerms, setAgreeTerms] = useUiState(true, "agreeTerms");
  const [notifications, setNotifications] = useUiState(true, "notifications");
  const [volume, setVolume] = useUiState(65, "volume");
  const [verticalLevel, setVerticalLevel] = useUiState(72, "verticalLevel");
  const [language, setLanguage] = useUiState("Rust", "language");
  const [density, setDensity] = useUiState("comfortable", "density");
  const [items, setItems] = useUiState(
    [
      "Zero page.rs: useUiState + batch compile to native Rust structs",
      "Checkbox, Switch (Toggler) & Radio group",
      "Slider, VerticalSlider & ProgressBar (auto-promoted to f32)",
      "Tooltip, Image, Markdown, Stack, Grid, Pin, MouseArea, QrCode, TextEditor & ComboBox",
    ],
    "items",
  );
  const [lastLink, setLastLink] = useUiState(
    "(click a link in Markdown above)",
    "lastLink",
  );
  const [selectedFramework, setSelectedFramework] = useUiState(
    "Iced 0.14 (Rust)",
    "selectedFramework",
  );
  const [mouseStatus, setMouseStatus] = useUiState(
    "Hover, click, right-click, or double-click",
    "mouseStatus",
  );
  const [mouseClicks, setMouseClicks] = useUiState(0, "mouseClicks");

  // Pure UI drafts paired with Rust contract async actions (`app/widgets/page.rs`).
  const [noteTitle, setNoteTitle] = useUiState("Draki Architecture", "noteTitle");
  const [clipPreview, setClipPreview] = useUiState("(clipboard empty)", "clipPreview");

  const addDraftItem = batch(setItems.push(draftItem), setDraftItem.clear);

  return (
    <Stack class="w-full">
    <Column class="gap-4 w-full">
      {/* Linear Gradient Hero Banner */}
      <Motion
        initial={{ y: 12, scale: 0.98 }}
        animate={{ y: 0, scale: 1 }}
        transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
      >
        <Container class="w-full p-5 rounded-xl bg-gradient-to-r from-blue-600 via-indigo-600 to-purple-600 dark:from-indigo-900 dark:via-blue-900 dark:to-slate-900 shadow-lg transition-colors duration-200">
          <Column class="gap-2 w-full">
            <Row class="gap-2 items-center">
              <FiSliders className="size-5 text-white" />
              <Text class="text-xl font-bold text-white">
                Complete Native Iced Widgets &amp; Gradients (Zero page.rs!)
              </Text>
            </Row>
            <Text class={twMerge(mono.className, "text-xs text-blue-100")}>
              Pure TSX with useUiState(), batch(), and compiler-managed widget state — zero Iced imports in user code
            </Text>
          </Column>
        </Container>
      </Motion>

      {/* 1. Text Input + Dynamic List (standard JSX .map + .length) */}
      <Panel tone="neutral" className="p-4 w-full">
        <Row class="gap-2 items-center w-full">
          <Text class="text-sm font-bold text-neutral-900 dark:text-white">
            1. Input, Tooltip &amp; Dynamic List ({items.len()})
          </Text>
          <Spacer />
          <Checkbox
            label="Password mask"
            checked={secretMode}
            onToggle={setSecretMode}
            size={16}
            spacing={6}
          />
        </Row>

        <Row class="gap-2 items-center w-full">
          <Input
            id="draft-item"
            placeholder="Type an item and press Enter..."
            value={draftItem}
            onChange={setDraftItem}
            onSubmit={addDraftItem}
            secure={secretMode}
            style={{ fontFamily: mono }}
            class="w-full p-2 text-sm rounded-md border border-blue-400/50 dark:border-blue-500/40 bg-white dark:bg-neutral-900"
          />
          <Button
            class="px-3 py-2 rounded-md bg-slate-500/20 hover:bg-slate-500/30 text-neutral-800 dark:text-neutral-200 text-xs"
            onClick={focus("draft-item")}
          >
            Focus
          </Button>
          <Tooltip content="Append draft item to Rust Vec<String>" position="top" gap={6}>
            <Button
              class="px-3 py-2 rounded-md bg-blue-600 hover:bg-blue-500 active:bg-blue-700 text-white text-xs font-semibold"
              onClick={addDraftItem}
            >
              <Row class="gap-1 items-center">
                <FiPlus className="size-4 text-white" />
                <Text class="text-xs font-semibold text-white">Add</Text>
              </Row>
            </Button>
          </Tooltip>
          <Tooltip content="Clear all list items" position="top" gap={6}>
            <Button
              class="px-3 py-2 rounded-md bg-neutral-200 hover:bg-neutral-300 text-neutral-800 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:text-neutral-200 text-xs"
              onClick={setItems.clear}
            >
              <Row class="gap-1 items-center">
                <FiTrash2 className="size-3" />
                <Text class="text-xs">Clear</Text>
              </Row>
            </Button>
          </Tooltip>
        </Row>

        <Divider />

        <Column class="gap-2 w-full">
          {items.isEmpty().branch(
            <Text class="text-xs text-neutral-500 dark:text-neutral-400">
              No items yet — add one above!
            </Text>,
            items.each((item, idx) => (
              <Container class="w-full px-3 py-2 rounded-md bg-neutral-100 border border-neutral-200 dark:bg-neutral-800 dark:border-neutral-700 transition-colors duration-200">
                <Row class="gap-2 items-center w-full">
                  <FiCheckCircle className="size-4 text-emerald-600 dark:text-emerald-400" />
                  <Text style={{ fontFamily: mono }} class="text-xs text-neutral-400 dark:text-neutral-500">
                    #{idx}
                  </Text>
                  <Text class="text-xs text-neutral-800 dark:text-neutral-200">
                    {item}
                  </Text>
                  <Spacer />
                  <Button
                    class="px-2 py-1 rounded bg-rose-500/15 hover:bg-rose-500/25 text-rose-600 dark:text-rose-300 text-xs"
                    onClick={setItems.removeAt(idx)}
                  >
                    ×
                  </Button>
                </Row>
              </Container>
            )),
          )}
        </Column>
      </Panel>

      {/* 2. Checkbox, Switch, Select, ComboBox & Radio */}
      <Row class="gap-4 w-full">
        <Panel tone="elevated" className="p-4 w-full">
          <Text class="text-sm font-bold text-slate-900 dark:text-white">
            2. Checkbox, Switch &amp; ComboBox
          </Text>
          <Checkbox
            label="Enable strict compile-time guards"
            checked={agreeTerms}
            onToggle={setAgreeTerms}
            size={18}
            spacing={8}
          />
          <Switch
            label="Desktop notifications"
            checked={notifications}
            onToggle={setNotifications}
            size={20}
            spacing={8}
          />
          <Switch
            label="Dark mode (bound to useTheme())"
            checked={theme.isDark}
            onToggle={theme.toggle}
            size={20}
            spacing={8}
          />
          <Divider />
          <Text class="text-xs font-semibold text-slate-600 dark:text-slate-300">
            Searchable ComboBox (auto-managed state):
          </Text>
          <ComboBox
            options={FRAMEWORKS}
            value={selectedFramework}
            placeholder="Search native target..."
            onSelect={setSelectedFramework}
            class="w-full p-2"
          />
        </Panel>

        <Panel tone="elevated" className="p-4 w-full">
          <Text class="text-sm font-bold text-slate-900 dark:text-white">
            3. Select (PickList) &amp; Radio Group
          </Text>
          <Row class="gap-3 items-center w-full">
            <Text class="text-xs text-slate-600 dark:text-slate-300">
              Target language:
            </Text>
            <Select
              options={["Rust", "TypeScript", "Go", "Swift", "Zig"]}
              value={language}
              placeholder="Choose language..."
              onChange={setLanguage}
              class="w-40 p-2"
            />
          </Row>
          <Divider />
          <Row class="gap-4 items-center">
            <Radio
              label="Compact"
              value="compact"
              selected={density}
              onSelect={setDensity}
              size={16}
              spacing={6}
            />
            <Radio
              label="Comfortable"
              value="comfortable"
              selected={density}
              onSelect={setDensity}
              size={16}
              spacing={6}
            />
            <Radio
              label="Spacious"
              value="spacious"
              selected={density}
              onSelect={setDensity}
              size={16}
              spacing={6}
            />
          </Row>
          <Text style={{ fontFamily: mono }} class="text-xs text-blue-600 dark:text-blue-300">
            lang={language} · density={density} · target={selectedFramework}
          </Text>
        </Panel>
      </Row>

      {/* 3. Sliders (Horizontal + Vertical) & ProgressBar */}
      <Panel tone="neutral" className="p-4 w-full">
        <Row class="gap-4 items-center w-full">
          <Column class="gap-2 w-full">
            <Row class="gap-2 items-center w-full">
              <Text class="text-sm font-bold text-neutral-900 dark:text-white">
                4. Slider, VerticalSlider &amp; Progress Bar
              </Text>
              <Spacer />
              {volume.gte(80).branch(
                <Container class="px-2 py-0.5 rounded-full bg-amber-500/20">
                  <Text class="text-xs font-semibold text-amber-700 dark:text-amber-300">
                    High
                  </Text>
                </Container>,
              )}
              <Text style={{ fontFamily: mono }} class="text-xs font-bold text-emerald-600 dark:text-emerald-400">
                H:{volume}% · V:{verticalLevel}%
              </Text>
            </Row>
            <Slider
              min={0}
              max={100}
              step={1}
              value={volume}
              onChange={setVolume}
              class="w-full"
            />
            <Progress min={0} max={100} value={volume} class="w-full" girth={10} />
            <Progress min={0} max={100} value={verticalLevel} class="w-full" girth={6} />
          </Column>
          <Tooltip content="VerticalSlider" position="left" gap={8}>
            <VerticalSlider
              min={0}
              max={100}
              step={1}
              value={verticalLevel}
              onChange={setVerticalLevel}
              style={{ height: 96 }}
            />
          </Tooltip>
        </Row>
      </Panel>

      {/* 4. Image + Stack/Pin + MouseArea + QrCode */}
      <Row class="gap-4 w-full">
        <Panel tone="neutral" className="p-4 w-full">
          <Row class="gap-2 items-center">
            <FiImage className="size-4 text-blue-600 dark:text-blue-400" />
            <Text class="text-sm font-bold text-neutral-900 dark:text-white">
              5. Embedded &lt;Image&gt;, &lt;Stack&gt; &amp; &lt;Pin&gt;
            </Text>
          </Row>
          <Stack style={{ width: 240, height: 96, overflow: "hidden" }}>
            <Image src={bannerImg} style={{ width: 240, height: 96 }} contentFit="cover" />
            <Pin x={10} y={10}>
              <Container class="px-2 py-1 rounded-full bg-neutral-950 shadow-md">
                <Text style={{ fontFamily: mono }} class="text-xs font-semibold text-emerald-400">
                  include_bytes! PNG
                </Text>
              </Container>
            </Pin>
          </Stack>
          <MouseArea
            onClick={batch(setMouseClicks.inc(), setMouseStatus("Left click"))}
            onRightClick={batch(setMouseClicks.inc(), setMouseStatus("Right click"))}
            onDoubleClick={batch(setMouseClicks.inc(), setMouseStatus("Double click"))}
            onEnter={setMouseStatus("Pointer entered MouseArea")}
            onExit={setMouseStatus("Pointer left MouseArea")}
            class="cursor-pointer"
          >
            <Container class="w-full p-3 rounded-lg bg-gradient-to-r from-emerald-500 to-cyan-600 dark:from-emerald-900 dark:to-cyan-900 shadow-sm">
              <Row class="gap-2 items-center">
                <FiMousePointer className="size-4 text-white" />
                <Text class="text-xs font-semibold text-white">
                  MouseArea: {mouseStatus} (#{mouseClicks})
                </Text>
              </Row>
            </Container>
          </MouseArea>
        </Panel>

        <Panel tone="elevated" className="p-4 w-full">
          <Row class="gap-2 items-center">
            <FiLayers className="size-4 text-purple-600 dark:text-purple-400" />
            <Text class="text-sm font-bold text-slate-900 dark:text-white">
              6. Native &lt;QrCode&gt; &amp; &lt;Grid&gt;
            </Text>
          </Row>
          <Row class="gap-4 items-center w-full">
            <Container class="p-2 rounded-lg bg-white shadow-sm">
              <QrCode value="https://github.com/draki-apps/draki" cellSize={3} />
            </Container>
            <Grid columns={2} style={{ gap: 8, height: 96 }}>
              <Container class="p-2 rounded-md bg-blue-100 dark:bg-blue-950">
                <Text class="text-xs font-semibold text-blue-800 dark:text-blue-200">
                  Grid 1
                </Text>
              </Container>
              <Container class="p-2 rounded-md bg-indigo-100 dark:bg-indigo-950">
                <Text class="text-xs font-semibold text-indigo-800 dark:text-indigo-200">
                  Grid 2
                </Text>
              </Container>
              <Container class="p-2 rounded-md bg-emerald-100 dark:bg-emerald-950">
                <Text class="text-xs font-semibold text-emerald-800 dark:text-emerald-200">
                  Grid 3
                </Text>
              </Container>
              <Container class="p-2 rounded-md bg-amber-100 dark:bg-amber-950">
                <Text class="text-xs font-semibold text-amber-800 dark:text-amber-200">
                  Grid 4
                </Text>
              </Container>
            </Grid>
          </Row>
        </Panel>
      </Row>

      {/* 5. Native Markdown + Multi-line TextEditor (both auto-managed!) */}
      <Row class="gap-4 w-full">
        <Panel tone="neutral" className="p-4 w-full">
          <Text class="text-sm font-bold text-neutral-900 dark:text-white">
            7. Native &lt;Markdown&gt; Renderer
          </Text>
          <Markdown
            content={MARKDOWN_DEMO}
            onLinkClick={setLastLink.format("Clicked: {}")}
            style={{ fontSize: 13 }}
          />
          <Text style={{ fontFamily: mono }} class="text-xs text-blue-600 dark:text-blue-300">
            {lastLink}
          </Text>
        </Panel>

        <Panel tone="neutral" className="p-4 w-full">
          <Row class="gap-2 items-center">
            <FiCode className="size-4 text-emerald-600 dark:text-emerald-400" />
            <Text class="text-sm font-bold text-neutral-900 dark:text-white">
              8. Multi-line &lt;TextEditor&gt;
            </Text>
          </Row>
          <TextEditor
            initialValue={INITIAL_NOTES}
            placeholder="Write Rust notes..."
            style={{ fontFamily: mono, fontSize: 13, height: 140, padding: 10 }}
          />
        </Panel>
      </Row>

      {/* 6. Async Rust Contract Actions (#[draki(on_mount, then = ...)]) & Native Clipboard */}
      <Panel tone="elevated" className="p-4 w-full">
        <Row class="gap-2 items-center w-full">
          <Text class="text-sm font-bold text-slate-900 dark:text-white">
            9. Contract Async Actions (#[draki_actions] -&gt; iced::Task) &amp; Native Clipboard
          </Text>
          <Spacer />
          <Button
            class="px-3 py-1 rounded-md bg-neutral-200 hover:bg-neutral-300 text-neutral-800 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:text-neutral-200 text-xs"
            onClick={actions.reloadRuntime}
          >
            Reload Runtime
          </Button>
        </Row>

        {model.runtime_loading.branch(
          <Text style={{ fontFamily: mono }} class="text-xs text-amber-600 dark:text-amber-400">
            Loading native runtime info...
          </Text>,
          <Text style={{ fontFamily: mono }} class="text-xs text-emerald-600 dark:text-emerald-400">
            on_mount(load_runtime_info): {model.runtime_data}
          </Text>,
        )}

        <Row class="gap-2 items-center w-full">
          <Input
            placeholder="Enter note title to submit via pure Rust async fn..."
            value={noteTitle}
            onChange={setNoteTitle}
            onSubmit={actions.saveNote(noteTitle, language)}
            style={{ fontFamily: mono }}
            class="w-full p-2 text-sm"
          />
          <Button
            class="px-3 py-2 rounded-md bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-semibold"
            disabled={noteTitle.isEmpty().or(model.save_pending)}
            onClick={actions.saveNote(noteTitle, language)}
          >
            Submit Async
          </Button>
          <Button
            class="px-3 py-2 rounded-md bg-neutral-200 hover:bg-neutral-300 text-neutral-800 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:text-neutral-200 text-xs"
            onClick={clipboard.write(noteTitle)}
          >
            Copy Title
          </Button>
          <Button
            class="px-3 py-2 rounded-md bg-neutral-200 hover:bg-neutral-300 text-neutral-800 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:text-neutral-200 text-xs"
            onClick={clipboard.read(setClipPreview)}
          >
            Paste
          </Button>
        </Row>

        {model.save_has_error.branch(
          <Text style={{ fontFamily: mono }} class="text-xs text-red-600 dark:text-red-400">
            Action error: {model.save_error}
          </Text>,
          <Text style={{ fontFamily: mono }} class="text-xs text-blue-600 dark:text-blue-300">
            Action result: {model.save_data} · Clipboard: {clipPreview}
          </Text>,
        )}
      </Panel>

      {/* 9. Native Iced 0.14 Table, Draggable PaneGrid & Opaque Modal */}
      <Panel tone="elevated" className="p-4 w-full">
        <Row class="gap-2 items-center w-full">
          <Text class="text-sm font-bold text-slate-900 dark:text-white">
            9. Native Table, Draggable PaneGrid &amp; Opaque Modal
          </Text>
          <Spacer />
          <Button
            class="px-3 py-1 rounded-md bg-blue-600 hover:bg-blue-500 text-white text-xs font-semibold"
            onClick={setModalOpen.toggle}
          >
            Open Opaque Modal
          </Button>
        </Row>

        <Table
          class="w-full"
          paddingX={10}
          paddingY={6}
          separator={1}
          rows={CAPABILITY_ROWS}
          columns={[
            {
              header: <Text class="text-xs font-bold text-slate-700 dark:text-slate-200">Widget</Text>,
              render: (row) => <Text class="text-xs font-semibold text-blue-600 dark:text-blue-300">{row.widget}</Text>,
              width: "fill",
            },
            {
              header: <Text class="text-xs font-bold text-slate-700 dark:text-slate-200">Iced 0.14 Native API</Text>,
              render: (row) => <Text style={{ fontFamily: mono }} class="text-xs text-slate-700 dark:text-slate-300">{row.backend}</Text>,
              width: "fill",
            },
            {
              header: <Text class="text-xs font-bold text-slate-700 dark:text-slate-200">Zero page.rs</Text>,
              render: (row) => <Text class="text-xs text-emerald-600 dark:text-emerald-400">{row.zeroRs}</Text>,
              width: "fill",
            },
          ]}
        />

        <Divider />

        <Text class="text-xs text-slate-600 dark:text-slate-400">
          Drag the split divider or pane title bars below (compiler-managed PaneGrid state):
        </Text>
        <PaneGrid
          axis="vertical"
          ratio={0.48}
          spacing={8}
          class="w-full h-[150px]"
          panes={[
            {
              title: "Left Pane — Inspector",
              content: (
                <Container class="w-full h-full p-3 rounded-b-lg bg-blue-500/10 border border-blue-500/20">
                  <Text class="text-xs leading-relaxed text-slate-700 dark:text-slate-300">
                    Draggable &amp; resizable native iced::widget::pane_grid pane.
                  </Text>
                </Container>
              ),
            },
            {
              title: "Right Pane — Styled Progress",
              content: (
                <Container class="w-full h-full p-3 rounded-b-lg bg-emerald-500/10 border border-emerald-500/20">
                  <Column class="gap-2 w-full">
                    <Text style={{ fontFamily: mono }} class="text-xs text-emerald-700 dark:text-emerald-300">
                      Volume: {volume}%
                    </Text>
                    <Progress
                      min={0}
                      max={100}
                      value={volume}
                      girth={10}
                      class="w-full rounded-full bg-slate-300 dark:bg-slate-700 text-emerald-500"
                    />
                  </Column>
                </Container>
              ),
            },
          ]}
        />
      </Panel>
    </Column>

    <Modal open={modalOpen} onClose={setModalOpen(false)}>
      <Column class="gap-3 w-full">
        <Text class="text-lg font-bold text-neutral-900 dark:text-white">
          Native Opaque Modal
        </Text>
        <Text class="text-sm leading-relaxed text-neutral-600 dark:text-neutral-300">
          Powered by iced::widget::opaque inside Stack — clicks on the backdrop close the modal without passing through to controls underneath.
        </Text>
        <Row class="gap-2 items-center">
          <Button
            class="px-4 py-2 rounded-md bg-blue-600 hover:bg-blue-500 text-white text-xs font-semibold"
            onClick={setModalOpen(false)}
          >
            Close Modal
          </Button>
        </Row>
      </Column>
    </Modal>
    </Stack>
  );
}
