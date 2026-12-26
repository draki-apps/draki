import {
  Column,
  Container,
  For,
  QrCode,
  RichText,
  Row,
  ScrollArea,
  Show,
  Span,
  Stack,
  Text,
  batch,
  useUiState,
} from "@draki/core";
import {
  Button,
  Card,
  CardContent,
  CardHeader,
  CardTitle,
  Dialog,
  TabTrigger,
  Tabs,
  UiTooltip,
} from "@draki/ui";
import { mono, sans } from "../fonts";

const SCROLL_ROWS = [
  "Row 01 · Zero-JS compilation",
  "Row 02 · Tailwind CSS v4",
  "Row 03 · App Router layouts",
  "Row 04 · Parallel @inspector slot",
  "Row 05 · RK4 spring motion",
  "Row 06 · Compile-time MDX + Shiki",
  "Row 07 · Native Iced 0.14 widgets",
  "Row 08 · Native GPUI 0.3 widgets",
  "Row 09 · DevTools live snapshot",
  "Row 10 · Pointer trail & click ripples",
  "Row 11 · Automated BDD video review",
  "Row 12 · Cross-platform bundling",
];

export default function OverlaysPage() {
  const [activeTab, setActiveTab] = useUiState("general", "activeTab");
  const [modalOpen, setModalOpen] = useUiState(false, "modalOpen");
  const [confirmCount, setConfirmCount] = useUiState(0, "confirmCount");
  const [items] = useUiState(SCROLL_ROWS, "items");

  return (
    <Stack class="w-full h-full">
      <ScrollArea class="w-full h-full">
        <Column class="w-full p-6 gap-5">
          <Text
            data-testid="overlays-heading"
            style={{ fontFamily: sans }}
            class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
          >
            Overlays, Tabs, RichText &amp; ScrollArea
          </Text>

          {/* Tabs */}
          <Card className="w-full">
            <CardHeader>
              <CardTitle>Segmented Tabs (data-[active]:)</CardTitle>
            </CardHeader>
            <CardContent>
              <Row class="w-full items-center gap-4">
                <Tabs>
                  <TabTrigger
                    data-testid="tab-general"
                    active={activeTab.eq("general")}
                    onClick={setActiveTab("general")}
                  >
                    General
                  </TabTrigger>
                  <TabTrigger
                    data-testid="tab-security"
                    active={activeTab.eq("security")}
                    onClick={setActiveTab("security")}
                  >
                    Security
                  </TabTrigger>
                  <TabTrigger
                    data-testid="tab-billing"
                    active={activeTab.eq("billing")}
                    onClick={setActiveTab("billing")}
                  >
                    Billing
                  </TabTrigger>
                </Tabs>
              </Row>

              <Container class="w-full p-4 rounded-lg bg-zinc-50 dark:bg-zinc-950 border border-zinc-200 dark:border-zinc-800">
                <Show when={activeTab.eq("general")}>
                  <Text data-testid="tab-panel-title" class="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
                    General Settings Panel
                  </Text>
                </Show>
                <Show when={activeTab.eq("security")}>
                  <Text data-testid="tab-panel-title" class="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
                    Security &amp; Passkeys Panel
                  </Text>
                </Show>
                <Show when={activeTab.eq("billing")}>
                  <Text data-testid="tab-panel-title" class="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
                    Billing &amp; Usage Panel
                  </Text>
                </Show>
              </Container>
            </CardContent>
          </Card>

          {/* Modal Dialog + Tooltip + RichText + QR */}
          <Row class="w-full gap-4">
            <Card className="w-full">
              <CardHeader>
                <CardTitle>Native Modal Dialog &amp; Tooltip</CardTitle>
              </CardHeader>
              <CardContent>
                <Row class="gap-3 items-center">
                  <Button data-testid="open-modal-btn" onClick={setModalOpen(true)}>
                    Open Confirm Dialog
                  </Button>
                  <UiTooltip content="Native hover tooltip overlay">
                    <Button variant="outline" data-testid="tooltip-trigger">
                      Hover for Tooltip
                    </Button>
                  </UiTooltip>
                </Row>
                <Text
                  data-testid="modal-confirm-count"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-emerald-700 dark:text-emerald-400"
                >
                  Confirmed: {confirmCount}
                </Text>
              </CardContent>
            </Card>

            <Card className="w-full">
              <CardHeader>
                <CardTitle>RichText &amp; QR Code</CardTitle>
              </CardHeader>
              <CardContent>
                <Row class="w-full gap-4 items-center">
                  <Column class="w-full gap-2">
                    <RichText data-testid="showcase-richtext" class="text-sm text-zinc-700 dark:text-zinc-300">
                      {"Native "}
                      <Span class="font-bold text-blue-600 dark:text-blue-400">RichText</Span>
                      {" with "}
                      <Span class="italic underline text-emerald-600 dark:text-emerald-400">nested spans</Span>
                      {"."}
                    </RichText>
                  </Column>
                  <Container data-testid="showcase-qr" class="p-2 rounded-lg bg-white border border-zinc-200">
                    <QrCode value="https://draki.dev/showcase" cellSize={3} />
                  </Container>
                </Row>
              </CardContent>
            </Card>
          </Row>

          {/* ScrollArea */}
          <Card className="w-full">
            <CardHeader>
              <CardTitle>Bounded ScrollArea</CardTitle>
            </CardHeader>
            <CardContent>
              <Container class="w-full h-44 rounded-lg border border-zinc-200 dark:border-zinc-800">
                <ScrollArea data-testid="scroll-list" class="w-full h-full">
                  <Column class="w-full p-2 gap-1.5">
                    <For each={items}>
                      {(row) => (
                        <Container
                          data-testid="scroll-item"
                          class="w-full px-3 py-2 rounded bg-zinc-50 dark:bg-zinc-900 border border-zinc-200 dark:border-zinc-800"
                        >
                          <Text style={{ fontFamily: mono }} class="text-xs text-zinc-700 dark:text-zinc-200">
                            {row}
                          </Text>
                        </Container>
                      )}
                    </For>
                  </Column>
                </ScrollArea>
              </Container>
            </CardContent>
          </Card>
        </Column>
      </ScrollArea>

      <Dialog
        open={modalOpen}
        onClose={setModalOpen(false)}
        title="Confirm Release Action"
        description="This modal renders natively inside a Stack overlay with spring entrance."
        footer={
          <Row class="w-full gap-2 items-center">
            <Button
              data-testid="modal-confirm-btn"
              onClick={batch(setConfirmCount.inc(), setModalOpen(false))}
            >
              Confirm
            </Button>
            <Button
              variant="outline"
              data-testid="modal-cancel-btn"
              onClick={setModalOpen(false)}
            >
              Cancel
            </Button>
          </Row>
        }
      >
        <Text data-testid="modal-body-text" class="text-sm text-zinc-600 dark:text-zinc-300">
          Clicking Confirm increments the counter and dismisses the modal atomically.
        </Text>
      </Dialog>
    </Stack>
  );
}
