export interface GpuiWasmExample {
  slug: 'counter' | 'charts' | 'studio';
  crateName: string;
  title: string;
  shortTitle: string;
  eyebrow: string;
  summary: string;
  docPath: string;
  highlights: string[];
  tsxSnippet: string;
  rustSnippet: string;
  configSnippet: string;
}

export const GPUI_WASM_EXAMPLES: GpuiWasmExample[] = [
  {
    slug: 'counter',
    crateName: 'gpui-wasm-counter',
    title: 'Reactive State & draki_ops Workbench',
    shortTitle: 'Reactive Counter',
    eyebrow: 'STATE · BATCH · DRAKI_OPS',
    summary:
      'Orthogonal Rust business state and TSX useUiState compiled into pure GPUI 0.3. Filter activity streams via zero-copy CSE-hoisted draki_ops::filter_ref, dispatch atomic batch() updates, and toggle themes live on WebGPU/WebGL2.',
    docPath: '/docs/learn/counter-workbench/',
    highlights: [
      '#[draki_model] + #[draki_actions] pure Rust contract',
      'Atomic batch(actions.recordNote(draft), setDraft.clear)',
      'Zero-copy draki_ops::filter_ref + zero-alloc str_contains_ci CSE hoisting',
      'Tailwind data-[active]: variants compiled to linear Rust style rules',
    ],
    tsxSnippet: `const [draftNote, setDraftNote] = useUiState("", "draftNote");
const [searchQuery, setSearchQuery] = useUiState("", "searchQuery");

const trimmed = searchQuery.trim();
const visibleEntries = model.entries.filter((entry) =>
  trimmed.isEmpty().or(entry.containsCi(trimmed))
);

return (
  <Button onClick={batch(actions.recordNote(draftNote), setDraftNote.clear)}>
    Save Snapshot & Clear Draft
  </Button>
);`,
    rustSnippet: `#[draki_model]
#[derive(Debug, Clone)]
pub struct State {
    pub count: i64,
    pub step: i64,
    pub entries: Vec<String>,
}

#[draki_actions]
impl State {
    pub fn increment(&mut self) {
        self.count += self.step;
        self.entries.insert(0, format!("[step] +{} -> {}", self.step, self.count));
    }
}`,
    configSnippet: `{
  "engine": "gpui",
  "appDir": "./app",
  "outDir": "./src/generated",
  "defaultTheme": "dark"
}`,
  },
  {
    slug: 'charts',
    crateName: 'gpui-wasm-charts',
    title: 'GPU Telemetry, Charts & Spring Motion',
    shortTitle: 'Charts & Motion',
    eyebrow: 'DRAKI-CHART · DRAKI-MOTION',
    summary:
      'Engine-agnostic @draki/chart display lists painted straight onto GPUI GPU paths alongside @draki/motion analytical springs. Switch timeframes, toggle Area/Bar charts, pulse live telemetry, and slide the spring drawer.',
    docPath: '/docs/learn/gpu-charts-dashboard/',
    highlights: [
      'AreaChart, BarChart, DonutChart & Sparkline rendered on GPU paths',
      'Interactive legend filtering, tooltips & onPointClick Rust callbacks',
      'Collapsible drawer driven by analytical spring physics (draki-motion)',
      'Smooth data interpolation across 7D / 30D / 90D windows',
    ],
    tsxSnippet: `<AreaChart
  height={300}
  labels={model.labels}
  legend
  referenceLines={[{ value: 120, label: "120 FPS Target", dashed: true }]}
  onPointClick={actions.selectPoint}
  series={[
    { label: "GPUI 0.3", values: model.gpui_fps, color: "#e85d3f" },
    { label: "Iced 0.14", values: model.iced_fps, color: "#0ea5e9" },
  ]}
/>

<Collapsible open={inspectorOpen} axis="x" openSize={285} transition={springs.drawer}>
  <DonutChart labels={model.engine_labels} series={[{ label: "Targets", values: model.engine_shares }]} />
</Collapsible>`,
    rustSnippet: `#[draki_actions]
impl State {
    pub fn set_range(&mut self, range: String) {
        self.apply_range(&range);
        self.selected_point = format!("Loaded {} window", self.range);
    }

    pub fn select_point(&mut self, label: String) {
        self.selected_point = format!("Focused bucket: {label}");
    }
}`,
    configSnippet: `{
  "engine": "gpui",
  "appDir": "./app",
  "outDir": "./src/generated",
  "defaultTheme": "dark"
}`,
  },
  {
    slug: 'studio',
    crateName: 'gpui-wasm-studio',
    title: 'Multi-Route Markdown & App Router Studio',
    shortTitle: 'App Router Studio',
    eyebrow: 'APP ROUTER · MARKDOWN · GPUI-KIT',
    summary:
      'File-based App Router (/, /templates, /settings) with a persistent RootLayout sidebar, split Markdown editing, live GPU-rendered rich Markdown preview, starter template injection, and persistent switch preferences.',
    docPath: '/docs/learn/multi-route-studio/',
    highlights: [
      'File-based App Router: app/layout.tsx + / + /templates + /settings',
      'KitMarkdownEditor + KitMarkdownView live synchronized rendering',
      'Zero-boilerplate Link active states via route.is("/templates")',
      'Shared Rust workspace store & KitSwitch preferences',
    ],
    tsxSnippet: `<Link href="/templates" data-active={route.is("/templates")} class={NAV_CLS}>
  <Row class="w-full items-center gap-2">
    <PiSquaresFour className="size-4" />
    <Text>Templates</Text>
  </Row>
</Link>

<KitMarkdownEditor content={model.content} onAction={actions.setContent} />
<KitMarkdownView source={model.content} />`,
    rustSnippet: `#[draki_actions]
impl State {
    pub fn set_content(&mut self, next: String) {
        self.content = next;
        crate::store::save_doc(&self.active_file, &self.content);
    }

    pub fn stats(&self) -> String {
        crate::store::word_stats(&self.content)
    }
}`,
    configSnippet: `{
  "engine": "gpui",
  "appDir": "./app",
  "outDir": "./src/generated",
  "defaultTheme": "dark"
}`,
  },
];
