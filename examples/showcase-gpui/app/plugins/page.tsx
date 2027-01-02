import {
  Column,
  Row,
  ScrollArea,
  Text,
  batch,
  clipboard,
  dialog,
  notify,
  opener,
  pluginEffect,
  screenshot,
  useUiState,
  type StrInput,
  type StringSetter,
} from "@draki/core";
import {
  KitButton,
  KitCard,
  KitCardContent,
  KitCardDescription,
  KitCardHeader,
  KitCardTitle,
} from "@draki/gpui-kit";
import {
  FiBell,
  FiCamera,
  FiClipboard,
  FiCommand,
  FiCopy,
  FiExternalLink,
  FiFile,
  FiKey,
  FiLink,
  FiPower,
  FiSave,
  FiVolume2,
} from "react-icons/fi";
import { mono, sans } from "../fonts";
import { model } from "./.draki/page.gen";

const secretStore = {
  set: (key: StrInput, value: StrInput) => pluginEffect("secret-store", "set", [key, value]),
  get: (key: StrInput, targetSetter: StringSetter) =>
    pluginEffect("secret-store", "get", [key], targetSetter),
  delete: (key: StrInput, targetSetter: StringSetter) =>
    pluginEffect("secret-store", "delete", [key], targetSetter),
};

const autostart = {
  enable: (targetSetter: StringSetter) =>
    pluginEffect("autostart", "enable", [], targetSetter),
  disable: (targetSetter: StringSetter) =>
    pluginEffect("autostart", "disable", [], targetSetter),
};

const TRAY_READY_TOOLTIP_JSON = JSON.stringify({ tooltip: "Draki Ready" });

export default function PluginsPage() {
  const [pasted, setPasted] = useUiState("(empty)", "pasted");
  const [notifCount, setNotifCount] = useUiState(0, "notifCount");
  const [pickedFile, setPickedFile] = useUiState("(none)", "pickedFile");
  const [savedFile, setSavedFile] = useUiState("(none)", "savedFile");
  const [openerCount, setOpenerCount] = useUiState(0, "openerCount");
  const [shotPath, setShotPath] = useUiState("(none)", "shotPath");
  const [secretVal, setSecretVal] = useUiState("(none)", "secretVal");
  const [autostartStatus, setAutostartStatus] = useUiState("(unknown)", "autostartStatus");
  const [a11yCount, setA11yCount] = useUiState(0, "a11yCount");

  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-4 gap-3">
        <Text
          data-testid="plugins-heading"
          style={{ fontFamily: sans }}
          class="text-xl font-bold text-zinc-950 dark:text-zinc-50"
        >
          Native OS Plugins &amp; Declarative Effects
        </Text>

        {/* Row 1: Clipboard & Desktop Notifications */}
        <Row class="w-full gap-3">
          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <KitCardTitle className="text-sm">System Clipboard</KitCardTitle>
              <KitCardDescription>Declarative clipboard.write() and clipboard.read()</KitCardDescription>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5 gap-2">
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="primary"
                  size="sm"
                  data-testid="plugin-copy-btn"
                  onClick={clipboard.write("draki-clipboard-ok")}
                >
                  <Row class="gap-1.5 items-center">
                    <FiCopy className="size-3.5" />
                    <Text class="text-xs font-medium">Copy Token</Text>
                  </Row>
                </KitButton>
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="plugin-paste-btn"
                  onClick={clipboard.read(setPasted)}
                >
                  <Row class="gap-1.5 items-center">
                    <FiClipboard className="size-3.5" />
                    <Text class="text-xs font-medium">Read Clipboard</Text>
                  </Row>
                </KitButton>
                <Text
                  data-testid="plugin-pasted-text"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-blue-700 dark:text-blue-400"
                >
                  {pasted}
                </Text>
              </Row>
            </KitCardContent>
          </KitCard>

          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <KitCardTitle className="text-sm">Desktop Notifications</KitCardTitle>
              <KitCardDescription>Dispatches draki-plugin-notification via HostCommand</KitCardDescription>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5 gap-2">
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="primary"
                  size="sm"
                  data-testid="plugin-notify-btn"
                  onClick={batch(
                    notify("Draki Showcase Alert", "Delivered from native notification plugin"),
                    setNotifCount.inc(),
                  )}
                >
                  <Row class="gap-1.5 items-center">
                    <FiBell className="size-3.5" />
                    <Text class="text-xs font-medium">Send Notification</Text>
                  </Row>
                </KitButton>
                <Text
                  data-testid="plugin-notify-count"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-emerald-700 dark:text-emerald-400"
                >
                  Sent: {notifCount}
                </Text>
              </Row>
            </KitCardContent>
          </KitCard>
        </Row>

        {/* Row 2: Dialogs & Opener + Screenshot */}
        <Row class="w-full gap-3">
          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <KitCardTitle className="text-sm">Native File Dialogs</KitCardTitle>
              <KitCardDescription>Deterministic file pick and save dialogs</KitCardDescription>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5 gap-2">
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="primary"
                  size="sm"
                  data-testid="plugin-dialog-pick-btn"
                  onClick={dialog.openFile(setPickedFile)}
                >
                  <Row class="gap-1.5 items-center">
                    <FiFile className="size-3.5" />
                    <Text class="text-xs font-medium">Pick File</Text>
                  </Row>
                </KitButton>
                <Text
                  data-testid="plugin-dialog-result"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-indigo-700 dark:text-indigo-400"
                >
                  {pickedFile}
                </Text>
              </Row>
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="plugin-dialog-save-btn"
                  onClick={dialog.saveFile(setSavedFile)}
                >
                  <Row class="gap-1.5 items-center">
                    <FiSave className="size-3.5" />
                    <Text class="text-xs font-medium">Save File</Text>
                  </Row>
                </KitButton>
                <Text
                  data-testid="plugin-dialog-save-result"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-indigo-700 dark:text-indigo-400"
                >
                  {savedFile}
                </Text>
              </Row>
            </KitCardContent>
          </KitCard>

          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <KitCardTitle className="text-sm">Opener &amp; Screenshot</KitCardTitle>
              <KitCardDescription>URL/path launch policy and primary display capture</KitCardDescription>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5 gap-2">
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="primary"
                  size="sm"
                  data-testid="plugin-open-url-btn"
                  onClick={batch(
                    opener.openUrl("https://draki.dev/docs"),
                    setOpenerCount.inc(),
                  )}
                >
                  <Row class="gap-1 items-center">
                    <FiExternalLink className="size-3.5" />
                    <Text class="text-xs font-medium">Open URL</Text>
                  </Row>
                </KitButton>
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="plugin-open-path-btn"
                  onClick={batch(
                    opener.openPath("/mock/workspace/readme.md"),
                    setOpenerCount.inc(),
                  )}
                >
                  <Text class="text-xs font-medium">Open Path</Text>
                </KitButton>
                <Text
                  data-testid="plugin-opener-count"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-sky-700 dark:text-sky-400"
                >
                  Opened: {openerCount}
                </Text>
              </Row>
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="subtle"
                  size="sm"
                  data-testid="plugin-screenshot-btn"
                  onClick={screenshot.capturePrimary(setShotPath)}
                >
                  <Row class="gap-1.5 items-center">
                    <FiCamera className="size-3.5" />
                    <Text class="text-xs font-medium">Capture Screen</Text>
                  </Row>
                </KitButton>
                <Text
                  data-testid="plugin-screenshot-result"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-sky-700 dark:text-sky-400"
                >
                  {shotPath}
                </Text>
              </Row>
            </KitCardContent>
          </KitCard>
        </Row>

        {/* Row 3: Secret Store + Autostart & A11y / Tray / Hotkey / Deep Link */}
        <Row class="w-full gap-3">
          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <KitCardTitle className="text-sm">Secret Store &amp; Autostart</KitCardTitle>
              <KitCardDescription>Redacted OS credential store and login item toggle</KitCardDescription>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5 gap-2">
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="primary"
                  size="sm"
                  data-testid="plugin-secret-set-btn"
                  onClick={secretStore.set("api_token", "draki-secret-42")}
                >
                  <Row class="gap-1 items-center">
                    <FiKey className="size-3.5" />
                    <Text class="text-xs font-medium">Set</Text>
                  </Row>
                </KitButton>
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="plugin-secret-get-btn"
                  onClick={batch(
                    setSecretVal("(not found)"),
                    secretStore.get("api_token", setSecretVal),
                  )}
                >
                  <Text class="text-xs font-medium">Get</Text>
                </KitButton>
                <KitButton
                  variant="subtle"
                  size="sm"
                  data-testid="plugin-secret-delete-btn"
                  onClick={secretStore.delete("api_token", setSecretVal)}
                >
                  <Text class="text-xs font-medium">Delete</Text>
                </KitButton>
                <Text
                  data-testid="plugin-secret-result"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-amber-700 dark:text-amber-400"
                >
                  {secretVal}
                </Text>
              </Row>
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="plugin-autostart-enable-btn"
                  onClick={autostart.enable(setAutostartStatus)}
                >
                  <Row class="gap-1 items-center">
                    <FiPower className="size-3.5" />
                    <Text class="text-xs font-medium">Enable</Text>
                  </Row>
                </KitButton>
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="plugin-autostart-disable-btn"
                  onClick={autostart.disable(setAutostartStatus)}
                >
                  <Text class="text-xs font-medium">Disable</Text>
                </KitButton>
                <Text
                  data-testid="plugin-autostart-result"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-amber-700 dark:text-amber-400"
                >
                  {autostartStatus}
                </Text>
              </Row>
            </KitCardContent>
          </KitCard>

          <KitCard className="flex-1 min-w-0">
            <KitCardHeader className="p-3.5 pb-2">
              <KitCardTitle className="text-sm">A11y, Tray, Hotkey &amp; Deep Link</KitCardTitle>
              <KitCardDescription>Live announcements, tray tooltip, and simulated triggers</KitCardDescription>
            </KitCardHeader>
            <KitCardContent className="px-3.5 pb-3.5 gap-2">
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="primary"
                  size="sm"
                  data-testid="plugin-a11y-btn"
                  onClick={batch(
                    pluginEffect("a11y", "announce", ["Live update ready", "polite"]),
                    setA11yCount.inc(),
                  )}
                >
                  <Row class="gap-1 items-center">
                    <FiVolume2 className="size-3.5" />
                    <Text class="text-xs font-medium">Announce</Text>
                  </Row>
                </KitButton>
                <Text
                  data-testid="plugin-a11y-count"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-violet-700 dark:text-violet-400"
                >
                  Announced: {a11yCount}
                </Text>
              </Row>
              <Row class="w-full gap-2 items-center flex-wrap">
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="plugin-tray-tooltip-btn"
                  onClick={pluginEffect("tray", "set_tooltip", [TRAY_READY_TOOLTIP_JSON])}
                >
                  <Text class="text-xs font-medium">Tray Tip</Text>
                </KitButton>
                <KitButton
                  variant="glass"
                  size="sm"
                  data-testid="plugin-hotkey-sim-btn"
                  onClick={pluginEffect("global-hotkey", "simulate_trigger", ["quick-open"])}
                >
                  <Row class="gap-1 items-center">
                    <FiCommand className="size-3.5" />
                    <Text class="text-xs font-medium">Sim Hotkey</Text>
                  </Row>
                </KitButton>
                <Text
                  data-testid="plugin-hotkey-status"
                  style={{ fontFamily: mono }}
                  class="text-xs font-semibold text-violet-700 dark:text-violet-400"
                >
                  {model.hotkey_status}
                </Text>
                <KitButton
                  variant="subtle"
                  size="sm"
                  data-testid="plugin-deeplink-sim-btn"
                  onClick={pluginEffect("deep-link", "simulate_open", [
                    "draki://items/beta?tab=metrics",
                  ])}
                >
                  <Row class="gap-1 items-center">
                    <FiLink className="size-3.5" />
                    <Text class="text-xs font-medium">Deep Link</Text>
                  </Row>
                </KitButton>
              </Row>
            </KitCardContent>
          </KitCard>
        </Row>
      </Column>
    </ScrollArea>
  );
}
