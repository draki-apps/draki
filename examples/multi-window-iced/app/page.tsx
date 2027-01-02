import {
  Button,
  Column,
  Container,
  Row,
  Text,
  batch,
  useTheme,
  useUiState,
  useWindowTitle,
  windows,
} from "@draki/core";

export default function MultiWindowHomePage() {
  useWindowTitle("Draki MultiWindow · Main");
  const theme = useTheme();
  const [lastResult, setLastResult] = useUiState("ready", "lastResult");
  const [windowCount, setWindowCount] = useUiState("1", "windowCount");
  const [windowList, setWindowList] = useUiState("main", "windowList");

  return (
    <Container
      style={{
        width: "100%",
        height: "100%",
        padding: 16,
      }}
      class="bg-[#f8fafc] dark:bg-[#0f172a]"
    >
      <Column style={{ width: "100%", gap: 10 }}>
        <Text
          style={{ fontSize: 20, fontWeight: "bold" }}
          class="text-[#0f172a] dark:text-[#f8fafc]"
        >
          Draki Multi-Window Studio (Iced)
        </Text>

        <Row style={{ width: "100%", gap: 10 }}>
          <Button
            data-testid="open-inspector-btn"
            style={{ width: 220, height: 42, padding: 8, backgroundColor: "#2563eb", borderRadius: 8 }}
            onClick={windows.open(
              {
                label: "inspector",
                route: "/inspector",
                title: "Draki MultiWindow · Inspector",
                width: 520,
                height: 420,
                focusIfExists: true,
              },
              setLastResult,
            )}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Open Inspector</Text>
          </Button>

          <Button
            data-testid="open-notes-btn"
            style={{ width: 220, height: 42, padding: 8, backgroundColor: "#059669", borderRadius: 8 }}
            onClick={windows.open(
              {
                label: "notes",
                route: "/notes",
                title: "Draki MultiWindow · Notes",
                width: 480,
                height: 360,
                focusIfExists: true,
              },
              setLastResult,
            )}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Open Notes</Text>
          </Button>

          <Button
            data-testid="close-all-btn"
            style={{ width: 220, height: 42, padding: 8, backgroundColor: "#dc2626", borderRadius: 8 }}
            onClick={windows.closeAll(setLastResult)}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Close All Secondary</Text>
          </Button>
        </Row>

        <Row style={{ width: "100%", gap: 10 }}>
          <Button
            data-testid="nav-inspector-settings-btn"
            style={{ width: 220, height: 42, padding: 8, backgroundColor: "#7c3aed", borderRadius: 8 }}
            onClick={windows.navigate("inspector", "/settings", setLastResult)}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Inspector -&gt; Settings</Text>
          </Button>

          <Button
            data-testid="rename-inspector-btn"
            style={{ width: 220, height: 42, padding: 8, backgroundColor: "#d97706", borderRadius: 8 }}
            onClick={windows.setTitle("inspector", "Draki MultiWindow · Renamed", setLastResult)}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Rename Inspector</Text>
          </Button>

          <Button
            data-testid="close-notes-btn"
            style={{ width: 220, height: 42, padding: 8, backgroundColor: "#475569", borderRadius: 8 }}
            onClick={windows.close("notes", setLastResult)}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Close Notes</Text>
          </Button>
        </Row>

        <Row style={{ width: "100%", gap: 10 }}>
          <Button
            data-testid="query-windows-btn"
            style={{ width: 220, height: 42, padding: 8, backgroundColor: "#0f766e", borderRadius: 8 }}
            onClick={batch(windows.count(setWindowCount), windows.list(setWindowList))}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Refresh Window State</Text>
          </Button>

          <Button
            data-testid="broadcast-btn"
            style={{ width: 220, height: 42, padding: 8, backgroundColor: "#4f46e5", borderRadius: 8 }}
            onClick={windows.broadcast("sync", "hello-from-main")}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Broadcast Sync</Text>
          </Button>

          <Button
            data-testid="toggle-theme-btn"
            style={{ width: 220, height: 42, padding: 8, backgroundColor: "#1e293b", borderRadius: 8 }}
            onClick={theme.toggle}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Toggle Theme</Text>
          </Button>
        </Row>

        <Container
          style={{ width: "100%", padding: 12, borderRadius: 8 }}
          class="bg-[#e2e8f0] dark:bg-[#1e293b]"
        >
          <Column style={{ width: "100%", gap: 6 }}>
            <Text
              data-testid="mw-last-result"
              style={{ fontSize: 14 }}
              class="text-[#0f172a] dark:text-[#f1f5f9]"
            >
              Last Result: {lastResult}
            </Text>
            <Text
              data-testid="mw-count"
              style={{ fontSize: 14 }}
              class="text-[#0f172a] dark:text-[#f1f5f9]"
            >
              Open Count: {windowCount}
            </Text>
            <Text
              data-testid="mw-list"
              style={{ fontSize: 14 }}
              class="text-[#0f172a] dark:text-[#f1f5f9]"
            >
              Open Labels: {windowList}
            </Text>
          </Column>
        </Container>
      </Column>
    </Container>
  );
}
