import { Column, Container, Text } from "@draki/core";
import { mono } from "../fonts";

export default function HomeInspectorSlot() {
  return (
    <Column class="w-full gap-3">
      <Text class="text-xs font-bold text-zinc-500 dark:text-zinc-400">
        PARALLEL SLOT (@inspector)
      </Text>
      <Container class="w-full p-3 rounded-lg bg-blue-50 dark:bg-blue-950 border border-blue-200 dark:border-blue-800">
        <Text
          data-testid="inspector-slot-label"
          style={{ fontFamily: mono }}
          class="text-xs font-semibold text-blue-700 dark:text-blue-300"
        >
          Home Inspector Slot
        </Text>
      </Container>
      <Text class="text-xs text-zinc-600 dark:text-zinc-400">
        Matched app/@inspector/page.tsx alongside root route /.
      </Text>
    </Column>
  );
}
