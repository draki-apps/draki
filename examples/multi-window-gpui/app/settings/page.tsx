import { Button, Column, Container, Link, Text, useWindowTitle, windows } from "@draki/core";

export default function SettingsWindowPage() {
  useWindowTitle("Draki MultiWindow · Settings");

  return (
    <Container
      style={{ width: "100%", height: "100%", padding: 20 }}
      class="bg-[#faf5ff] dark:bg-[#0f172a]"
    >
      <Column style={{ width: "100%", gap: 14 }}>
        <Text
          style={{ fontSize: 20, fontWeight: "bold" }}
          class="text-[#581c87] dark:text-[#d8b4fe]"
        >
          Settings Secondary Route
        </Text>
        <Link href="/inspector">
          <Container style={{ width: 220, height: 42, padding: 10, backgroundColor: "#2563eb", borderRadius: 8 }}>
            <Text style={{ fontSize: 14, color: "#ffffff" }}>Back to Inspector</Text>
          </Container>
        </Link>
        <Button
          data-testid="settings-close-inspector-btn"
          style={{ width: 220, height: 46, padding: 10, backgroundColor: "#dc2626", borderRadius: 8 }}
          onClick={windows.close("inspector")}
        >
          <Text style={{ fontSize: 14, color: "#ffffff" }}>Close Inspector</Text>
        </Button>
      </Column>
    </Container>
  );
}
