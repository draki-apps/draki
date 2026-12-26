import { Column, Container, Text, usePathname } from "@draki/core";
import { mono } from "../fonts";

export default function DefaultInspectorSlot() {
  const pathname = usePathname();
  return (
    <Column class="w-full gap-3">
      <Text class="text-xs font-bold text-zinc-500 dark:text-zinc-400">
        PARALLEL SLOT (@inspector)
      </Text>
      <Container class="w-full p-3 rounded-lg bg-zinc-100 dark:bg-zinc-800 border border-zinc-200 dark:border-zinc-700">
        <Text
          data-testid="inspector-slot-label"
          style={{ fontFamily: mono }}
          class="text-xs font-semibold text-zinc-700 dark:text-zinc-200"
        >
          Default Inspector Slot
        </Text>
      </Container>
      <Text style={{ fontFamily: mono }} class="text-xs text-zinc-500 dark:text-zinc-400">
        Active: {pathname}
      </Text>
    </Column>
  );
}
