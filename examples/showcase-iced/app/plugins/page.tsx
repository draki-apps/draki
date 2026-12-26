import {
  Column,
  Row,
  ScrollArea,
  Text,
  batch,
  clipboard,
  notify,
  useUiState,
} from "@draki/core";
import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle } from "@draki/ui";
import { FiBell, FiClipboard, FiCopy } from "react-icons/fi";
import { mono, sans } from "../fonts";

export default function PluginsPage() {
  const [pasted, setPasted] = useUiState("(empty)", "pasted");
  const [notifCount, setNotifCount] = useUiState(0, "notifCount");

  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-6 gap-5">
        <Text
          data-testid="plugins-heading"
          style={{ fontFamily: sans }}
          class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
        >
          Native OS Plugins &amp; Declarative Effects
        </Text>

        <Card className="w-full">
          <CardHeader>
            <CardTitle>System Clipboard</CardTitle>
            <CardDescription>Declarative clipboard.write() and clipboard.read()</CardDescription>
          </CardHeader>
          <CardContent>
            <Row class="w-full gap-3 items-center">
              <Button
                data-testid="plugin-copy-btn"
                onClick={clipboard.write("draki-clipboard-ok")}
              >
                <Row class="gap-1.5 items-center">
                  <FiCopy className="size-3.5" />
                  <Text class="text-xs font-medium">Copy Token</Text>
                </Row>
              </Button>
              <Button
                variant="outline"
                data-testid="plugin-paste-btn"
                onClick={clipboard.read(setPasted)}
              >
                <Row class="gap-1.5 items-center">
                  <FiClipboard className="size-3.5" />
                  <Text class="text-xs font-medium">Read Clipboard</Text>
                </Row>
              </Button>
              <Text
                data-testid="plugin-pasted-text"
                style={{ fontFamily: mono }}
                class="text-sm font-semibold text-blue-700 dark:text-blue-400"
              >
                {pasted}
              </Text>
            </Row>
          </CardContent>
        </Card>

        <Card className="w-full">
          <CardHeader>
            <CardTitle>Desktop Notifications</CardTitle>
            <CardDescription>Dispatches draki-plugin-notification via HostCommand</CardDescription>
          </CardHeader>
          <CardContent>
            <Row class="w-full gap-3 items-center">
              <Button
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
              </Button>
              <Text
                data-testid="plugin-notify-count"
                style={{ fontFamily: mono }}
                class="text-sm font-semibold text-emerald-700 dark:text-emerald-400"
              >
                Sent: {notifCount}
              </Text>
            </Row>
          </CardContent>
        </Card>
      </Column>
    </ScrollArea>
  );
}
