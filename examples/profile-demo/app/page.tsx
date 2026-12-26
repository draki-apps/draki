import {
  batch,
  useUiState,
  useWindowTitle } from "@draki/core";
import { Column,
  Container,
  Row,
  Text,
} from "@draki/core";
import { Alert, Button, Card, CardContent } from "@draki/ui";
import { actions, model } from "./.draki/page.gen";

export default function ProfilePage() {
  useWindowTitle("Draki — Profile Demo (Iced Target)");
  const [editing, setEditing] = useUiState(false, "editing");

  return (
    <Container class="w-full h-full p-6 bg-neutral-950">
      <Column class="gap-4 w-full">
        <Card className="w-full">
          <CardContent className="p-6 gap-3">
            <Text class="text-2xl font-bold text-white">{model.username}</Text>
            <Text class="text-sm text-neutral-400">{model.role}</Text>
            <Text class="text-sm text-emerald-400">
              Saved {model.save_count} times (zero JS runtime, 100% native iced)
            </Text>

            <Row class="gap-3 items-center">
              <Button variant="secondary" onClick={setEditing.toggle}>
                Toggle Edit Mode
              </Button>
              <Button variant="secondary" onClick={actions.cycleUser}>
                Switch User
              </Button>
            </Row>

            {editing.branch(
              <Alert variant="destructive" className="w-full">
                <Column class="gap-3 w-full">
                  <Text class="text-sm font-semibold text-red-300">
                    Unsaved changes pending
                  </Text>
                  <Row class="gap-3 items-center">
                    <Button
                      className="bg-emerald-600 hover:bg-emerald-500 text-white"
                      onClick={batch(actions.save, setEditing(false))}
                    >
                      Save Changes
                    </Button>
                    <Button variant="destructive" onClick={setEditing(false)}>
                      Cancel
                    </Button>
                  </Row>
                </Column>
              </Alert>,
              <Text class="text-xs text-neutral-500">
                Read-only view. Click "Toggle Edit Mode" to reveal save actions.
              </Text>,
            )}
          </CardContent>
        </Card>
      </Column>
    </Container>
  );
}
