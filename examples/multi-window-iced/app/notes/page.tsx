import {
  Button,
  Column,
  Container,
  Text,
  useUiState,
  useWindowTitle,
  windows,
} from "@draki/core";

export default function NotesWindowPage() {
  useWindowTitle("Draki MultiWindow · Notes");
  const [edits, setEdits] = useUiState(0, "edits");

  return (
    <Container
      style={{ width: "100%", height: "100%", padding: 20 }}
      class="bg-[#ecfdf5] dark:bg-[#0f172a]"
    >
      <Column style={{ width: "100%", gap: 14 }}>
        <Text
          style={{ fontSize: 20, fontWeight: "bold" }}
          class="text-[#065f46] dark:text-[#6ee7b7]"
        >
          Notes Secondary Window
        </Text>
        <Text style={{ fontSize: 15 }} class="text-[#047857] dark:text-[#a7f3d0]">
          Notes Count: {edits}
        </Text>
        <Button
          data-testid="notes-inc-btn"
          style={{ width: 240, height: 42, padding: 8, backgroundColor: "#059669", borderRadius: 8 }}
          onClick={setEdits.inc()}
        >
          <Text style={{ fontSize: 14, color: "#ffffff" }}>Add Note</Text>
        </Button>
        <Button
          data-testid="notes-close-self-btn"
          style={{ width: 240, height: 46, padding: 10, backgroundColor: "#dc2626", borderRadius: 8 }}
          onClick={windows.close("notes")}
        >
          <Text style={{ fontSize: 14, color: "#ffffff" }}>Close Notes Window</Text>
        </Button>
      </Column>
    </Container>
  );
}
