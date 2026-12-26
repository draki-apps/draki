import {
  Column,
  Container,
  Link,
  Row,
  ScrollArea,
  Text,
  useParams,
  useSearchParams,
} from "@draki/core";
import { KitCard, KitCardContent, KitCardHeader, KitCardTitle } from "@draki/gpui-kit";
import { mono, sans } from "../../fonts";

export default function DynamicItemPage() {
  const params = useParams<{ id: string }>();
  const search = useSearchParams();
  const activeTab = search.get("tab", "overview");

  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-6 gap-5">
        <Text
          data-testid="dynamic-heading"
          style={{ fontFamily: sans }}
          class="text-2xl font-bold text-zinc-950 dark:text-zinc-50"
        >
          Dynamic Route Segment [id]
        </Text>

        <KitCard className="w-full">
          <KitCardHeader>
            <KitCardTitle>Resolved URL Parameters</KitCardTitle>
          </KitCardHeader>
          <KitCardContent>
            <Row class="w-full gap-4">
              <Container class="px-4 py-3 rounded-lg bg-blue-50 dark:bg-blue-950 border border-blue-200 dark:border-blue-800">
                <Text
                  data-testid="dynamic-item-id"
                  style={{ fontFamily: mono }}
                  class="text-sm font-bold text-blue-700 dark:text-blue-300"
                >
                  ID: {params.id}
                </Text>
              </Container>
              <Container class="px-4 py-3 rounded-lg bg-emerald-50 dark:bg-emerald-950 border border-emerald-200 dark:border-emerald-800">
                <Text
                  data-testid="dynamic-item-query"
                  style={{ fontFamily: mono }}
                  class="text-sm font-bold text-emerald-700 dark:text-emerald-300"
                >
                  Tab: {activeTab}
                </Text>
              </Container>
            </Row>

            <Row class="w-full gap-3 pt-2">
              <Link
                href="/items/beta?tab=metrics"
                data-testid="link-item-beta"
                class="px-3.5 py-2 rounded-lg bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900 text-xs font-semibold"
              >
                Go to Beta (metrics)
              </Link>
              <Link
                href="/items/gamma?tab=logs"
                data-testid="link-item-gamma"
                class="px-3.5 py-2 rounded-lg bg-zinc-200 text-zinc-900 dark:bg-zinc-800 dark:text-zinc-100 text-xs font-semibold"
              >
                Go to Gamma (logs)
              </Link>
            </Row>
          </KitCardContent>
        </KitCard>
      </Column>
    </ScrollArea>
  );
}
