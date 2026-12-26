import {
  Show,
  usePathname,
  useSearchParams } from "@draki/core";
import { Column,
  Container,
  Text,
} from "@draki/core";
import { NavLink } from "@/components/ui/nav_link";

export default function InspectorDefaultFallback() {
  const pathname = usePathname();
  const searchParams = useSearchParams();

  return (
    <Container class="w-64 h-full p-4 bg-white border border-neutral-200 dark:bg-neutral-900 dark:border-neutral-800">
      <Column class="gap-3 w-full">
        <Text class="text-sm font-bold text-slate-700 dark:text-slate-300">
          @inspector (default.tsx)
        </Text>
        <Text class="text-xs text-neutral-600 dark:text-neutral-400">
          Fallback slot active for: {pathname}
        </Text>
        <Show
          when={searchParams.has("tab")}
          fallback={
            <Text class="text-xs text-neutral-500">No ?tab= query param</Text>
          }
        >
          <Text class="text-xs text-amber-600 dark:text-amber-300">
            Query ?tab={searchParams.get("tab")}
          </Text>
        </Show>
        <NavLink variant="ghost" href="/settings/appearance?tab=theme">
          Set ?tab=theme
        </NavLink>
      </Column>
    </Container>
  );
}
