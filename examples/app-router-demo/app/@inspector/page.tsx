import {
  usePathname,
  useUiState } from "@draki/core";
import { Button,
  Column,
  Container,
  Text,
} from "@draki/core";

export default function InspectorHomePage() {
  const [pingCount, setPingCount] = useUiState(0, "pingCount");
  const pathname = usePathname();

  return (
    <Container class="w-64 h-full p-4 bg-white border border-neutral-200 dark:bg-neutral-900 dark:border-neutral-800">
      <Column class="gap-3 w-full">
        <Text class="text-sm font-bold text-neutral-900 dark:text-white">
          @inspector (Home Slot)
        </Text>
        <Text class="text-xs text-neutral-600 dark:text-neutral-400">
          Active path: {pathname}
        </Text>
        <Text class="text-xs text-emerald-600 dark:text-emerald-400">
          Parallel slot pings: {pingCount}
        </Text>
        <Button
          class="w-full px-3 py-2 rounded-md bg-blue-600 hover:bg-blue-500 active:bg-blue-700 text-white text-xs font-medium"
          onClick={setPingCount.inc()}
        >
          Ping @inspector
        </Button>
      </Column>
    </Container>
  );
}
