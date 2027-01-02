import {
  Button,
  Column,
  Container,
  Row,
  ScrollArea,
  Spacer,
  Text,
  useUiState,
} from "@draki/core";
import { KitMarkdownEditor, KitMarkdownView, KitResizableSplit } from "@draki/gpui-kit";
import { PiCode, PiFileText, PiHash, PiListBullets } from "react-icons/pi";
import { geist, geistMono } from "./fonts";
import { actions, model } from "./.draki/page.gen";

const FILE_PILL_CLS =
  "px-3 py-1 rounded-full text-xs font-medium bg-white dark:bg-[#14161d] text-[#52525b] dark:text-[#a1a1aa] border border-[#e4e2dc] dark:border-white/10 hover:bg-[#efeee8] dark:hover:bg-white/10 data-[active]:bg-[#e85d3f] data-[active]:text-white data-[active]:border-[#e85d3f]";

const MODE_CLS =
  "px-2.5 py-1 rounded-lg text-xs font-medium bg-transparent text-[#52525b] dark:text-[#a1a1aa] data-[active]:bg-[#18181b] data-[active]:text-white dark:data-[active]:bg-white/16 dark:data-[active]:text-white";

export default function StudioEditorPage() {
  const [mode, setMode] = useUiState("split", "mode");

  return (
    <Container class="w-full h-full p-4">
      <Column class="w-full h-full gap-3">
        {/* Document Tabs + View Controls */}
        {model.compact_toolbar().branch(
          <Container class="w-full px-3 py-1 rounded-xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Row class="w-full items-center gap-1.5">
              {model.files.each((file) => (
                <Button
                  data-active={model.active_file.eq(file)}
                  onClick={actions.openFile(file)}
                  class={FILE_PILL_CLS}
                >
                  <Row class="items-center gap-1">
                    <PiFileText className="size-3" />
                    <Text style={{ fontFamily: geistMono }} class="text-[10px] font-semibold">
                      {file}
                    </Text>
                  </Row>
                </Button>
              ))}

              <Spacer />

              <Container class="p-0.5 rounded-lg bg-[#f4f3ef] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/8">
                <Row class="items-center gap-0.5">
                  <Button data-active={mode.eq("write")} onClick={setMode("write")} class={MODE_CLS}>
                    <Text style={{ fontFamily: geist }} class="text-[11px] font-medium">Write</Text>
                  </Button>
                  <Button data-active={mode.eq("split")} onClick={setMode("split")} class={MODE_CLS}>
                    <Text style={{ fontFamily: geist }} class="text-[11px] font-medium">Split</Text>
                  </Button>
                  <Button data-active={mode.eq("preview")} onClick={setMode("preview")} class={MODE_CLS}>
                    <Text style={{ fontFamily: geist }} class="text-[11px] font-medium">Preview</Text>
                  </Button>
                </Row>
              </Container>
            </Row>
          </Container>,
          <Container class="w-full px-3.5 py-2 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Row class="w-full items-center gap-2">
              {model.files.each((file) => (
                <Button
                  data-active={model.active_file.eq(file)}
                  onClick={actions.openFile(file)}
                  class={FILE_PILL_CLS}
                >
                  <Row class="items-center gap-1.5">
                    <PiFileText className="size-3.5" />
                    <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold">
                      {file}
                    </Text>
                  </Row>
                </Button>
              ))}

              <Spacer />

              <Container class="p-0.5 rounded-lg bg-[#f4f3ef] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/8">
                <Row class="items-center gap-0.5">
                  <Button data-active={mode.eq("write")} onClick={setMode("write")} class={MODE_CLS}>
                    <Text style={{ fontFamily: geist }} class="text-[11px] font-medium">Write</Text>
                  </Button>
                  <Button data-active={mode.eq("split")} onClick={setMode("split")} class={MODE_CLS}>
                    <Text style={{ fontFamily: geist }} class="text-[11px] font-medium">Split</Text>
                  </Button>
                  <Button data-active={mode.eq("preview")} onClick={setMode("preview")} class={MODE_CLS}>
                    <Text style={{ fontFamily: geist }} class="text-[11px] font-medium">Preview</Text>
                  </Button>
                </Row>
              </Container>
            </Row>
          </Container>,
        )}

        {/* Live Heading Outline Strip */}
        <Container class="w-full px-3.5 py-1.5 rounded-xl bg-white/80 dark:bg-[#14161d]/80 border border-[#e4e2dc] dark:border-white/8">
          <Row class="w-full items-center gap-2 flex-wrap">
            <Row class="items-center gap-1.5">
              <PiListBullets className="size-3.5 text-[#e85d3f]" />
              <Text style={{ fontFamily: geistMono }} class="text-[10px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                OUTLINE
              </Text>
            </Row>
            {model.outline().each((heading) => (
              <Container class="px-2 py-0.5 rounded-md bg-[#f4f3ef] dark:bg-white/6 border border-[#e4e2dc] dark:border-white/8">
                <Text style={{ fontFamily: geistMono }} class="text-[10px] text-[#52525b] dark:text-[#d4d4d8]">
                  {heading}
                </Text>
              </Container>
            ))}
          </Row>
        </Container>

        {/* Main Editor / Preview Panes */}
        {mode.eq("write").branch(
          <Container class="w-full h-full p-4 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8 overflow-hidden">
            <Column class="w-full h-full gap-2.5">
              <Row class="w-full items-center gap-2">
                <Text style={{ fontFamily: geistMono }} class="text-[10px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                  SOURCE
                </Text>
                <Text style={{ fontFamily: geistMono }} class="text-[10px] text-[#71717a] dark:text-[#8e92a2]">
                  · {model.stats()}
                </Text>
                <Spacer />
                <Button
                  onClick={actions.insertSection}
                  class="px-2 py-0.5 rounded-md bg-[#f4f3ef] hover:bg-[#eae8e1] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
                >
                  <Row class="items-center gap-1">
                    <PiHash className="size-3 text-[#e85d3f]" />
                    <Text style={{ fontFamily: geist }} class="text-[10px] font-medium">H2</Text>
                  </Row>
                </Button>
                <Button
                  onClick={actions.insertCode}
                  class="px-2 py-0.5 rounded-md bg-[#f4f3ef] hover:bg-[#eae8e1] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
                >
                  <Row class="items-center gap-1">
                    <PiCode className="size-3 text-[#0ea5e9]" />
                    <Text style={{ fontFamily: geist }} class="text-[10px] font-medium">Code</Text>
                  </Row>
                </Button>
              </Row>
              <KitMarkdownEditor
                content={model.content}
                onAction={actions.setContent}
                style={{ fontFamily: geistMono, fontSize: 13 }}
                placeholder="Write Markdown..."
                className="w-full h-full bg-transparent border-0"
              />
            </Column>
          </Container>,
          mode.eq("preview").branch(
            <Container class="w-full h-full p-4 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8 overflow-hidden">
              <Column class="w-full h-full gap-2">
                <Row class="w-full items-center">
                  <Text style={{ fontFamily: geistMono }} class="text-[10px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                    NATIVE GPUI PREVIEW
                  </Text>
                  <Spacer />
                  <Text style={{ fontFamily: geistMono }} class="text-[10px] text-[#059669] dark:text-[#34d399]">
                    {model.live_preview().select("Live", "Paused")}
                  </Text>
                </Row>
                {model.live_preview().branch(
                  <ScrollArea class="w-full h-full">
                    <KitMarkdownView source={model.content} className="w-full" />
                  </ScrollArea>,
                  <Container class="w-full h-full p-6 rounded-xl bg-[#f7f6f2] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/6">
                    <Text style={{ fontFamily: geist }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
                      Real-time preview is paused in Settings.
                    </Text>
                  </Container>,
                )}
              </Column>
            </Container>,
            <KitResizableSplit id="studio-split" axis="horizontal">
              <Container class="w-full h-full p-4 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8 overflow-hidden">
                <Column class="w-full h-full gap-2.5">
                  <Row class="w-full items-center gap-2">
                    <Text style={{ fontFamily: geistMono }} class="text-[10px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                      SOURCE
                    </Text>
                    <Text style={{ fontFamily: geistMono }} class="text-[10px] text-[#71717a] dark:text-[#8e92a2]">
                      · {model.stats()}
                    </Text>
                    <Spacer />
                    <Button
                      onClick={actions.insertSection}
                      class="px-2 py-0.5 rounded-md bg-[#f4f3ef] hover:bg-[#eae8e1] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
                    >
                      <Row class="items-center gap-1">
                        <PiHash className="size-3 text-[#e85d3f]" />
                        <Text style={{ fontFamily: geist }} class="text-[10px] font-medium">H2</Text>
                      </Row>
                    </Button>
                    <Button
                      onClick={actions.insertCode}
                      class="px-2 py-0.5 rounded-md bg-[#f4f3ef] hover:bg-[#eae8e1] dark:bg-white/8 dark:hover:bg-white/14 border border-[#e4e2dc] dark:border-white/10"
                    >
                      <Row class="items-center gap-1">
                        <PiCode className="size-3 text-[#0ea5e9]" />
                        <Text style={{ fontFamily: geist }} class="text-[10px] font-medium">Code</Text>
                      </Row>
                    </Button>
                  </Row>
                  <KitMarkdownEditor
                    content={model.content}
                    onAction={actions.setContent}
                    style={{ fontFamily: geistMono, fontSize: 13 }}
                    placeholder="Write Markdown..."
                    className="w-full h-full bg-transparent border-0"
                  />
                </Column>
              </Container>
              <Container class="w-full h-full p-4 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8 overflow-hidden">
                <Column class="w-full h-full gap-2">
                  <Row class="w-full items-center">
                    <Text style={{ fontFamily: geistMono }} class="text-[10px] font-semibold text-[#71717a] dark:text-[#8e92a2]">
                      NATIVE GPUI PREVIEW
                    </Text>
                    <Spacer />
                    <Text style={{ fontFamily: geistMono }} class="text-[10px] text-[#059669] dark:text-[#34d399]">
                      {model.live_preview().select("Live", "Paused")}
                    </Text>
                  </Row>
                  {model.live_preview().branch(
                    <ScrollArea class="w-full h-full">
                      <KitMarkdownView source={model.content} className="w-full" />
                    </ScrollArea>,
                    <Container class="w-full h-full p-6 rounded-xl bg-[#f7f6f2] dark:bg-[#0d0e12] border border-[#e4e2dc] dark:border-white/6">
                      <Text style={{ fontFamily: geist }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
                        Real-time preview is paused in Settings.
                      </Text>
                    </Container>,
                  )}
                </Column>
              </Container>
            </KitResizableSplit>,
          ),
        )}
      </Column>
    </Container>
  );
}
