import {
  Button,
  Column,
  ComboBox,
  Container,
  For,
  Markdown,
  PaneGrid,
  QrCode,
  Radio,
  Row,
  Select,
  Slider,
  Text,
  TextEditor,
  Tooltip,
  batch,
  structSchema,
  useEngine,
  useTheme,
  useUiState,
  type InferStructFromSchema,
  type NumInput,
  type StructListSetter,
  type StructStateProxy,
} from "@draki/core";
import { VirtualListPrimitive } from "@draki/virtual";

const taskSchema = structSchema({
  id: "string",
  title: "string",
  meta: {
    done: "bool",
    priority: "int",
  },
});

type TaskItem = InferStructFromSchema<typeof taskSchema>;

const boxTransformSchema = structSchema({
  width: "int",
  scale: "float",
  rotate: "float",
  shift: "float",
});

const VIRTUAL_ROW_SEED = Array.from({ length: 200 }, (_, i) => ({
  id: `row-${i}`,
  label: `Row #${i}`,
  tall: i % 2 === 1,
  rowHeight: i % 2 === 1 ? 84 : 44,
}));

const SHOWCASE_MARKDOWN =
  "# Draki Web\n\nRead the [Draki Guide](https://draki.dev/guide) and [API Ref](https://draki.dev/api).";

const INITIAL_RUST_SNIPPET = "fn main() {\n    let count = 42;\n}";

interface TaskRowProps {
  item: StructStateProxy<TaskItem>;
  idx: NumInput;
  setTasks: StructListSetter<TaskItem>;
}

function TaskRow({ item, idx, setTasks }: TaskRowProps) {
  const [clicks, setClicks] = useUiState(0, "clicks");

  return (
    <Container
      data-testid="task-row"
      style={{
        padding: 10,
        borderRadius: 8,
        border: "1px solid rgba(148, 163, 184, 0.3)",
      }}
    >
      <Row style={{ gap: 12, alignItems: "center" }}>
        <Text data-testid="task-title" style={{ fontWeight: 600 }}>
          {item.title}
        </Text>
        <Text data-testid="row-done">Done: {item.meta.done}</Text>
        <Text data-testid="row-clicks">Clicks: {clicks}</Text>
        <Button
          data-testid="row-bump"
          onClick={setClicks.inc()}
          style={{ padding: "4px 10px", borderRadius: 6 }}
        >
          Bump
        </Button>
        <Button
          data-testid="row-toggle-done"
          onClick={setTasks.toggleAt(idx, "meta.done")}
          style={{ padding: "4px 10px", borderRadius: 6 }}
        >
          Toggle Done
        </Button>
      </Row>
    </Container>
  );
}

export default function ShowcaseWebPage() {
  const engine = useEngine();
  const theme = useTheme();

  // Section 1: Counter, nested struct state, empty schema-backed struct list + keyed <For>
  const [count, setCount] = useUiState(0, "count");
  const [profile, setProfile] = useUiState(
    {
      displayName: "Ada",
      meta: {
        level: 1,
        verified: false,
      },
    },
    "profile",
  );
  const [tasks, setTasks] = useUiState([], { name: "tasks", schema: taskSchema });

  // Section 2: Dynamic inline transforms, hoverStyle & darkStyle
  const [boxTransform, setBoxTransform] = useUiState(
    {
      width: 160,
      scale: 1.0,
      rotate: 0.0,
      shift: 0.0,
    },
    { name: "boxTransform", schema: boxTransformSchema },
  );
  const [hoverBg] = useUiState("#0ea5e9", "hoverBg");
  const [darkBg] = useUiState("#1e293b", "darkBg");

  // Section 3: Interactive forms & overlays
  const [formsDisabled, setFormsDisabled] = useUiState(false, "formsDisabled");
  const [comboVal, setComboVal] = useUiState("", "comboVal");
  const [selectVal, setSelectVal] = useUiState("Alpha", "selectVal");
  const [sliderVal, setSliderVal] = useUiState(25, "sliderVal");
  const [radioVal, setRadioVal] = useUiState("fast", "radioVal");

  // Section 4: Markdown, PaneGrid, TextEditor
  const [lastLink, setLastLink] = useUiState("none", "lastLink");
  const [codeText, setCodeText] = useUiState(INITIAL_RUST_SNIPPET, "codeText");

  // Section 5: Auto-measured VirtualList (200 variable-height items)
  const [vItems] = useUiState(VIRTUAL_ROW_SEED, "vItems");
  const [vScroll, setVScroll] = useUiState(0.0, "vScroll");
  const [vContainerHeight, setVContainerHeight] = useUiState(240, "vContainerHeight");
  const [vViewport, setVViewport] = useUiState(240.0, "vViewport");

  return (
    <Column style={{ gap: 24, padding: 24, maxWidth: 880 }}>
      {/* Header: Multi-Engine, Theme & QR Code */}
      <Container
        style={{
          padding: 16,
          borderRadius: 12,
          border: "1px solid rgba(148, 163, 184, 0.3)",
        }}
      >
        <Row style={{ gap: 16, alignItems: "center" }}>
          <Column style={{ gap: 8 }}>
            <Text style={{ fontSize: 22, fontWeight: 700 }}>
              Draki Web/WASM Showcase
            </Text>
            <Row style={{ gap: 12, alignItems: "center" }}>
              <Text data-testid="engine-badge">{`Engine: ${engine.engine}`}</Text>
              <Text data-testid="theme-mode">Theme: {theme.current}</Text>
              <Button
                data-testid="toggle-theme"
                onClick={theme.toggle}
                style={{ padding: "6px 12px", borderRadius: 6 }}
              >
                Toggle Theme
              </Button>
            </Row>
          </Column>
          <QrCode
            data-testid="qr-preview"
            value="https://draki.dev/showcase"
            totalSize={96}
          />
        </Row>
      </Container>

      {/* Section 1: Counter, Nested Struct State & Keyed <For> */}
      <Container
        style={{
          padding: 16,
          borderRadius: 12,
          border: "1px solid rgba(148, 163, 184, 0.3)",
        }}
      >
        <Column style={{ gap: 12 }}>
          <Text style={{ fontSize: 18, fontWeight: 600 }}>
            1. Counter, Nested Struct & Keyed List
          </Text>
          <Row style={{ gap: 12, alignItems: "center" }}>
            <Text data-testid="counter-value">Count: {count}</Text>
            <Button
              data-testid="counter-inc"
              onClick={setCount.inc()}
              style={{ padding: "6px 12px", borderRadius: 6 }}
            >
              Increment
            </Button>
          </Row>

          <Row style={{ gap: 12, alignItems: "center" }}>
            <Text data-testid="profile-summary">
              {profile.displayName} · level {profile.meta.level} · verified=
              {profile.meta.verified}
            </Text>
            <Button
              data-testid="profile-promote"
              onClick={batch(
                setProfile.setField("meta.level", profile.meta.level.add(1)),
                setProfile.toggleField("meta.verified"),
              )}
              style={{ padding: "6px 12px", borderRadius: 6 }}
            >
              Promote Profile
            </Button>
          </Row>

          <Row style={{ gap: 10, alignItems: "center" }}>
            <Text data-testid="task-count">Tasks: {tasks.len()}</Text>
            <Button
              data-testid="task-add-first"
              onClick={setTasks.push({
                id: "t-1",
                title: "Ship Web E2E",
                meta: { done: false, priority: 1 },
              })}
              style={{ padding: "6px 12px", borderRadius: 6 }}
            >
              Add First Task
            </Button>
            <Button
              data-testid="task-add-second"
              onClick={setTasks.push({
                id: "t-2",
                title: "Verify Hydration",
                meta: { done: false, priority: 2 },
              })}
              style={{ padding: "6px 12px", borderRadius: 6 }}
            >
              Add Second Task
            </Button>
            <Button
              data-testid="task-remove-first"
              onClick={setTasks.removeAt(0)}
              style={{ padding: "6px 12px", borderRadius: 6 }}
            >
              Remove First Task
            </Button>
          </Row>

          <Column style={{ gap: 8 }}>
            <For each={tasks} key={(item) => item.id}>
              {(item, idx) => (
                <TaskRow item={item} idx={idx} setTasks={setTasks} />
              )}
            </For>
          </Column>
        </Column>
      </Container>

      {/* Section 2: Dynamic Inline Transforms, hoverStyle & darkStyle */}
      <Container
        style={{
          padding: 16,
          borderRadius: 12,
          border: "1px solid rgba(148, 163, 184, 0.3)",
        }}
      >
        <Column style={{ gap: 12 }}>
          <Text style={{ fontSize: 18, fontWeight: 600 }}>
            2. Dynamic Inline Transforms, hoverStyle & darkStyle
          </Text>
          <Container
            data-testid="dynamic-box"
            style={{
              width: boxTransform.width,
              height: 64,
              scale: boxTransform.scale,
              rotate: boxTransform.rotate,
              translateX: boxTransform.shift,
              backgroundColor: "#e2e8f0",
              borderRadius: 8,
              padding: 12,
            }}
            hoverStyle={{ backgroundColor: hoverBg }}
            darkStyle={{ backgroundColor: darkBg }}
          >
            <Text>Dynamic Box</Text>
          </Container>
          <Row style={{ gap: 12 }}>
            <Button
              data-testid="transform-boost"
              onClick={batch(
                setBoxTransform.setField("width", 240),
                setBoxTransform.setField("scale", 1.15),
                setBoxTransform.setField("rotate", 12),
                setBoxTransform.setField("shift", 18),
              )}
              style={{ padding: "6px 12px", borderRadius: 6 }}
            >
              Boost Transform
            </Button>
          </Row>
        </Column>
      </Container>

      {/* Section 3: Interactive Forms & Overlays */}
      <Container
        style={{
          padding: 16,
          borderRadius: 12,
          border: "1px solid rgba(148, 163, 184, 0.3)",
        }}
      >
        <Column style={{ gap: 12 }}>
          <Text style={{ fontSize: 18, fontWeight: 600 }}>
            3. Interactive Forms & Overlays
          </Text>
          <Row style={{ gap: 12, alignItems: "center" }}>
            <Button
              data-testid="forms-disabled-toggle"
              onClick={setFormsDisabled.toggle}
              style={{ padding: "6px 12px", borderRadius: 6 }}
            >
              Toggle Disabled
            </Button>
            <Text data-testid="forms-disabled-status">
              Disabled: {formsDisabled}
            </Text>
          </Row>

          <Row style={{ gap: 12, alignItems: "center" }}>
            <ComboBox
              data-testid="combo-box"
              options={["Iced Native", "GPUI Metal", "Web WASM", "Web SSR"]}
              value={comboVal}
              onSelect={setComboVal}
              placeholder="Search engine..."
              disabled={formsDisabled}
              style={{ width: 260 }}
            />
            <Text data-testid="combo-value">Combo: {comboVal}</Text>
          </Row>

          <Row style={{ gap: 12, alignItems: "center" }}>
            <Select
              data-testid="select-box"
              options={["Alpha", "Beta", "Gamma"]}
              value={selectVal}
              onChange={setSelectVal}
              placeholder="Pick tier"
              disabled={formsDisabled}
              style={{ width: 200 }}
            />
            <Text data-testid="select-value">Select: {selectVal}</Text>
          </Row>

          <Row style={{ gap: 12, alignItems: "center" }}>
            <Slider
              data-testid="slider-control"
              min={0}
              max={100}
              step={5}
              value={sliderVal}
              onChange={setSliderVal}
              disabled={formsDisabled}
              style={{ width: 240 }}
            />
            <Text data-testid="slider-value">Slider: {sliderVal}</Text>
          </Row>

          <Row style={{ gap: 16, alignItems: "center" }}>
            <Radio
              data-testid="radio-fast"
              value="fast"
              selected={radioVal}
              onSelect={setRadioVal}
              label="Fast"
              disabled={formsDisabled}
            />
            <Radio
              data-testid="radio-safe"
              value="safe"
              selected={radioVal}
              onSelect={setRadioVal}
              label="Safe"
              disabled={formsDisabled}
            />
            <Text data-testid="radio-value">Radio: {radioVal}</Text>
          </Row>

          <Row style={{ gap: 12, alignItems: "center" }}>
            <Tooltip
              content={
                <Container
                  data-testid="tooltip-rich-card"
                  style={{
                    padding: "6px 10px",
                    borderRadius: 6,
                    backgroundColor: "#0f172a",
                  }}
                >
                  <Text style={{ color: "#f8fafc" }}>Rich Web Tooltip</Text>
                </Container>
              }
              position="top"
            >
              <Button
                data-testid="tooltip-trigger"
                style={{ padding: "6px 12px", borderRadius: 6 }}
              >
                Hover Tooltip
              </Button>
            </Tooltip>
          </Row>
        </Column>
      </Container>

      {/* Section 4: Markdown, Draggable PaneGrid & Syntax-Highlighted TextEditor */}
      <Container
        style={{
          padding: 16,
          borderRadius: 12,
          border: "1px solid rgba(148, 163, 184, 0.3)",
        }}
      >
        <Column style={{ gap: 12 }}>
          <Text style={{ fontSize: 18, fontWeight: 600 }}>
            4. Markdown, PaneGrid & Rust TextEditor
          </Text>
          <Markdown
            data-testid="markdown-viewer"
            source={SHOWCASE_MARKDOWN}
            style={{ fontSize: 18 }}
            onLinkClick={setLastLink}
          />
          <Text data-testid="markdown-last-link">Link: {lastLink}</Text>

          <PaneGrid
            data-testid="pane-grid"
            axis="vertical"
            panes={[
              {
                title: "Left Pane",
                content: <Text data-testid="pane-left-text">Left Content</Text>,
              },
              {
                title: "Right Pane",
                content: (
                  <Text data-testid="pane-right-text">Right Content</Text>
                ),
              },
            ]}
            style={{ width: 640, height: 120 }}
          />

          <Container style={{ width: 640 }}>
            <TextEditor
              data-testid="code-editor"
              content={codeText}
              onAction={setCodeText}
              highlight="rust"
              placeholder="Write Rust..."
              style={{ height: 120 }}
            />
          </Container>
          <Text data-testid="code-length">Code chars: {codeText.len()}</Text>
        </Column>
      </Container>

      {/* Section 5: Auto-Measured VirtualList */}
      <Container
        style={{
          padding: 16,
          borderRadius: 12,
          border: "1px solid rgba(148, 163, 184, 0.3)",
        }}
      >
        <Column style={{ gap: 12 }}>
          <Row style={{ gap: 12, alignItems: "center" }}>
            <Text style={{ fontSize: 18, fontWeight: 600 }}>
              5. Auto-Measured VirtualList (200 Variable Rows)
            </Text>
            <Button
              data-testid="virtual-resize-btn"
              onClick={setVContainerHeight(360)}
              style={{ padding: "6px 12px", borderRadius: 6 }}
            >
              Expand Virtual Viewport
            </Button>
          </Row>
          <Container
            style={{
              width: 642,
              borderRadius: 8,
              border: "1px solid rgba(148, 163, 184, 0.3)",
            }}
          >
            <Container
              data-testid="virtual-list"
              style={{
                width: 640,
                height: vContainerHeight,
              }}
            >
              <VirtualListPrimitive
                id="showcase-vlist"
                virtualSpec={{
                  id: "showcase-vlist",
                  estimateSize: 48,
                  overscan: 2,
                  horizontal: false,
                  gap: 0,
                  paddingStart: 0,
                  paddingEnd: 0,
                  lanes: 1,
                  viewportSize: 240,
                  stickyIndices: [],
                  measureItems: true,
                }}
                items={vItems}
                scrollOffset={vScroll}
                onScroll={setVScroll}
                viewportSize={vContainerHeight}
                onViewportResize={setVViewport}
                style={{ width: "100%", height: "100%" }}
              >
                <For each={vItems}>
                  {(item) => (
                    <Container
                      style={{
                        width: "100%",
                        height: item.rowHeight,
                        padding: "8px 12px",
                        border: "1px solid rgba(148, 163, 184, 0.16)",
                      }}
                    >
                      <Text data-testid="vlist-row-label">{item.label}</Text>
                    </Container>
                  )}
                </For>
              </VirtualListPrimitive>
            </Container>
          </Container>
          <Text data-testid="virtual-metrics">
            Scroll: {vScroll} · Viewport: {vViewport}
          </Text>
        </Column>
      </Container>
    </Column>
  );
}
