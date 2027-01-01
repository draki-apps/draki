import { Column, Container, Row, Text, batch, useUiState } from "@draki/core";
import {
  GlassCapsule,
  KitButton,
  KitMarkdownEditor,
  KitMarkdownView,
  KitResizableSplit,
} from "@draki/gpui-kit";
import { mono, sans } from "../fonts";

const INITIAL_MD = `# GPUI Liquid Glass Studio

This split pane exercises **@draki/gpui-kit**:

- \`KitResizableSplit\` (native draggable divider)
- \`KitMarkdownEditor\` (persistent GPUI textarea)
- \`KitMarkdownView\` (native Markdown canvas)
`;

const ALT_MD = `# Updated GPUI Preview

The document content switched live via reactive \`useUiState\`.

> Ready for automated BDD video review.
`;

export default function GpuiStudioPage() {
  const [markdown, setMarkdown] = useUiState(INITIAL_MD, "markdown");
  const [preset, setPreset] = useUiState("initial", "preset");

  return (
    <Column class="w-full h-full p-5 gap-4">
      <Row class="w-full items-center gap-3 flex-wrap">
        <Text
          data-testid="gpui-studio-heading"
          style={{ fontFamily: sans }}
          class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
        >
          GPUI Liquid Glass &amp; Resizable Studio
        </Text>
        <GlassCapsule>
          <KitButton
            variant="primary"
            size="sm"
            data-testid="gpui-studio-preset-btn"
            onClick={batch(setMarkdown(ALT_MD), setPreset("alt"))}
          >
            Load Alt Doc
          </KitButton>
          <KitButton
            variant="ghost"
            size="sm"
            data-testid="gpui-studio-reset-btn"
            onClick={batch(setMarkdown(INITIAL_MD), setPreset("initial"))}
          >
            Reset Doc
          </KitButton>
        </GlassCapsule>
        <Text
          data-testid="gpui-studio-mode"
          style={{ fontFamily: mono }}
          class="text-xs text-zinc-500 dark:text-zinc-400"
        >
          {preset}
        </Text>
      </Row>

      <Container
        data-testid="gpui-studio-split"
        class="w-full flex-1 min-h-0 rounded-2xl border border-zinc-200 dark:border-zinc-800"
      >
        <KitResizableSplit id="showcase-gpui-split" axis="horizontal">
          <KitMarkdownEditor
            data-testid="gpui-md-editor"
            content={markdown}
            onAction={setMarkdown}
          />
          <KitMarkdownView
            id="showcase-md-view"
            data-testid="gpui-md-preview"
            source={markdown}
          />
        </KitResizableSplit>
      </Container>
    </Column>
  );
}
