import {
  Column,
  Container,
  Radio,
  Row,
  ScrollArea,
  Spacer,
  Text,
  batch,
  useUiState,
} from "@draki/core";
import {
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Label,
  UiCheckbox,
  UiInput,
  UiProgress,
  UiSelect,
  UiSlider,
  UiSwitch,
} from "@draki/ui";
import { mono, sans } from "../fonts";

export default function FormsPage() {
  const [name, setName] = useUiState("", "name");
  const [notifications, setNotifications] = useUiState(false, "notifications");
  const [terms, setTerms] = useUiState(false, "terms");
  const [plan, setPlan] = useUiState("Standard", "plan");
  const [volume, setVolume] = useUiState(40, "volume");
  const [language, setLanguage] = useUiState("Rust", "language");
  const [submitted, setSubmitted] = useUiState(0, "submitted");

  const isReady = notifications.and(terms);

  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-6 gap-5">
        <Row class="w-full items-center gap-3">
          <Column class="w-full flex-1 gap-1">
            <Text
              data-testid="forms-heading"
              style={{ fontFamily: sans }}
              class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
            >
              Forms, useUiState &amp; batch()
            </Text>
            <Text class="text-sm text-zinc-500 dark:text-zinc-400">
              Pure TSX reactive controls compiled without page.rs, using data-[active]: Tailwind variants.
            </Text>
          </Column>
          <Container
            data-active={isReady}
            class="px-3 py-1 shrink-0 rounded-full bg-zinc-200 dark:bg-zinc-800 data-[active]:bg-emerald-600"
          >
            <Text
              data-testid="form-ready-pill"
              data-active={isReady}
              style={{ fontFamily: mono }}
              class="text-xs font-semibold text-zinc-700 dark:text-zinc-200 data-[active]:text-white"
            >
              {isReady.select("Ready", "Incomplete")}
            </Text>
          </Container>
        </Row>

        <Card className="w-full">
          <CardHeader>
            <CardTitle>Profile &amp; Toggles</CardTitle>
            <CardDescription>Input, Switch, Checkbox, Radio, Slider, Progress, Select</CardDescription>
          </CardHeader>
          <CardContent>
            <Column class="w-full gap-1.5">
              <Label>Display Name</Label>
              <UiInput
                data-testid="form-name-input"
                value={name}
                placeholder="Enter your name..."
                onChange={setName}
              />
              <Text
                data-testid="form-greeting"
                style={{ fontFamily: mono }}
                class="text-xs text-blue-700 dark:text-blue-400"
              >
                Hello, {name}
              </Text>
            </Column>

            <Row class="w-full gap-6 items-center pt-2">
              <Row class="gap-2 items-center">
                <UiSwitch
                  data-testid="form-notifications-switch"
                  checked={notifications}
                  onToggle={setNotifications}
                  label="Enable Alerts"
                />
                <Text
                  data-testid="form-notifications-status"
                  style={{ fontFamily: mono }}
                  class="text-xs text-zinc-600 dark:text-zinc-300"
                >
                  {notifications.select("alerts:on", "alerts:off")}
                </Text>
              </Row>

              <Row class="gap-2 items-center">
                <UiCheckbox
                  data-testid="form-terms-checkbox"
                  checked={terms}
                  onToggle={setTerms}
                  label="Accept Terms"
                />
                <Text
                  data-testid="form-terms-status"
                  style={{ fontFamily: mono }}
                  class="text-xs text-zinc-600 dark:text-zinc-300"
                >
                  {terms.select("terms:accepted", "terms:pending")}
                </Text>
              </Row>
            </Row>

            <Column class="w-full gap-2 pt-2">
              <Row class="w-full items-center gap-2">
                <Label>Plan Tier</Label>
                <Spacer />
                <Text
                  data-testid="form-plan-status"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-indigo-600 dark:text-indigo-400"
                >
                  Plan: {plan}
                </Text>
              </Row>
              <Row class="w-full gap-4 items-center">
                <Radio
                  data-testid="form-plan-standard"
                  label="Standard"
                  value="Standard"
                  selected={plan}
                  onSelect={setPlan}
                />
                <Radio
                  data-testid="form-plan-pro"
                  label="Pro"
                  value="Pro"
                  selected={plan}
                  onSelect={setPlan}
                />
                <Radio
                  data-testid="form-plan-enterprise"
                  label="Enterprise"
                  value="Enterprise"
                  selected={plan}
                  onSelect={setPlan}
                />
              </Row>
            </Column>

            <Column class="w-full gap-2 pt-2">
              <Row class="w-full items-center">
                <Label>Volume Level</Label>
                <Spacer />
                <Text
                  data-testid="form-volume-value"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-zinc-700 dark:text-zinc-200"
                >
                  {volume}%
                </Text>
              </Row>
              <UiSlider
                data-testid="form-volume-slider"
                min={0}
                max={100}
                value={volume}
                onChange={setVolume}
              />
              <UiProgress
                data-testid="form-progress"
                min={0}
                max={100}
                value={volume}
              />
            </Column>

            <Row class="w-full gap-4 items-center pt-2">
              <Column class="gap-1">
                <Label>Preferred Language</Label>
                <UiSelect
                  data-testid="form-lang-select"
                  options={["Rust", "TypeScript", "Zig"]}
                  value={language}
                  onSelect={setLanguage}
                />
              </Column>
              <Text
                data-testid="form-lang-status"
                style={{ fontFamily: mono }}
                class="text-xs text-zinc-600 dark:text-zinc-300"
              >
                Lang: {language}
              </Text>
            </Row>

            <Row class="w-full gap-3 items-center pt-3">
              <Button
                data-testid="form-preset-btn"
                onClick={batch(
                  setName("Draki User"),
                  setNotifications(true),
                  setTerms(true),
                  setPlan("Pro"),
                  setVolume(85),
                  setSubmitted.inc(),
                )}
              >
                Apply Preset Batch
              </Button>
              <Button
                variant="outline"
                data-testid="form-reset-btn"
                onClick={batch(
                  setName.clear,
                  setNotifications(false),
                  setTerms(false),
                  setPlan("Standard"),
                  setVolume(40),
                )}
              >
                Reset Form
              </Button>
              <Spacer />
              <Text
                data-testid="form-submit-count"
                style={{ fontFamily: mono }}
                class="text-xs font-semibold text-zinc-700 dark:text-zinc-300"
              >
                Batches: {submitted}
              </Text>
            </Row>
          </CardContent>
        </Card>
      </Column>
    </ScrollArea>
  );
}
