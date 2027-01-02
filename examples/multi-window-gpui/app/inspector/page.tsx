import {
  Button,
  Column,
  Container,
  Link,
  Row,
  Text,
  useUiState,
  useWindowTitle,
  windows,
} from "@draki/core";

export default function InspectorWindowPage() {
  useWindowTitle("Draki MultiWindow · Inspector");
  const [hits, setHits] = useUiState(0, "hits");

  return (
    <Container
      style={{ width: "100%", height: "100%", padding: 20 }}
      class="bg-[#eff6ff] dark:bg-[#0f172a]"
    >
      <Column style={{ width: "100%", gap: 14 }}>
        <Text
          style={{ fontSize: 20, fontWeight: "bold" }}
          class="text-[#1e3a8a] dark:text-[#93c5fd]"
        >
          Inspector Secondary Window
        </Text>
        <Text style={{ fontSize: 15 }} class="text-[#1d4ed8] dark:text-[#bfdbfe]">
          Local Clicks: {hits}
        </Text>
        <Row style={{ width: "100%", gap: 10 }}>
          <Button
            data-testid="inspector-inc-btn"
            style={{ width: 180, height: 42, padding: 8, backgroundColor: "#2563eb", borderRadius: 8 }}
            onClick={setHits.inc()}
          >
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Increment Local</Text>
          </Button>
          <Link href="/settings">
            <Container style={{ width: 160, height: 42, padding: 10, backgroundColor: "#7c3aed", borderRadius: 8 }}>
              <Text style={{ fontSize: 14, color: "#ffffff" }}>Go Settings</Text>
            </Container>
          </Link>
        </Row>
        <Button
          data-testid="inspector-close-self-btn"
          style={{ width: 350, height: 48, padding: 10, backgroundColor: "#dc2626", borderRadius: 8 }}
          onClick={windows.close("inspector")}
        >
          <Text style={{ fontSize: 14, color: "#ffffff" }}>Close Inspector Window</Text>
        </Button>
      </Column>
    </Container>
  );
}
