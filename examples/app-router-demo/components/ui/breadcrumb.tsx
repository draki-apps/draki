import {
  Link,
  Show,
  usePathname,
  useRoute,
  useSearchParams,
  } from "@draki/core";
import { Container,
  Row,
  Spacer,
  Text,
} from "@draki/core";
import { FiChevronRight, FiHome } from "react-icons/fi";
import { mono } from "@/app/fonts";

const crumbLinkClass =
  "px-2 py-1 rounded bg-neutral-100 hover:bg-neutral-200 text-neutral-700 dark:bg-neutral-800 dark:hover:bg-neutral-700 dark:text-neutral-300 text-xs transition-colors duration-200";

export function Breadcrumb() {
  const pathname = usePathname();
  const route = useRoute();
  const searchParams = useSearchParams();

  return (
    <Container class="w-full px-4 py-2 rounded-md bg-white border border-neutral-200 dark:bg-neutral-900 dark:border-neutral-800 transition-colors duration-200">
      <Row class="gap-2 items-center w-full">
        <Link href="/" class={crumbLinkClass}>
          <Row class="gap-1 items-center">
            <FiHome className="size-3 text-neutral-600 dark:text-neutral-300" />
            <Text class="text-xs font-medium text-neutral-700 dark:text-neutral-200">
              Home
            </Text>
          </Row>
        </Link>

        <Show when={route.is("/")}>
          <Row class="gap-2 items-center">
            <FiChevronRight className="size-3 text-neutral-400 dark:text-neutral-500" />
            <Text class="text-xs font-semibold text-neutral-900 dark:text-white">
              Dashboard
            </Text>
          </Row>
        </Show>

        <Show when={route.is("/motion")}>
          <Row class="gap-2 items-center">
            <FiChevronRight className="size-3 text-neutral-400 dark:text-neutral-500" />
            <Text class="text-xs font-semibold text-neutral-900 dark:text-white">
              Animations
            </Text>
          </Row>
        </Show>

        <Show when={route.is("/fonts")}>
          <Row class="gap-2 items-center">
            <FiChevronRight className="size-3 text-neutral-400 dark:text-neutral-500" />
            <Text class="text-xs font-semibold text-neutral-900 dark:text-white">
              Fontsource
            </Text>
          </Row>
        </Show>

        <Show when={route.is("/icons")}>
          <Row class="gap-2 items-center">
            <FiChevronRight className="size-3 text-neutral-400 dark:text-neutral-500" />
            <Text class="text-xs font-semibold text-neutral-900 dark:text-white">
              React Icons
            </Text>
          </Row>
        </Show>

        <Show when={route.is("/widgets")}>
          <Row class="gap-2 items-center">
            <FiChevronRight className="size-3 text-neutral-400 dark:text-neutral-500" />
            <Text class="text-xs font-semibold text-neutral-900 dark:text-white">
              Native Widgets
            </Text>
          </Row>
        </Show>

        <Show when={route.startsWith("/settings")}>
          <Row class="gap-2 items-center">
            <FiChevronRight className="size-3 text-neutral-400 dark:text-neutral-500" />
            <Link href="/settings/general?tab=workspace" class={crumbLinkClass}>
              Settings
            </Link>
            <FiChevronRight className="size-3 text-neutral-400 dark:text-neutral-500" />
            <Show
              when={route.is("/settings/general")}
              fallback={
                <Show
                  when={route.is("/settings/appearance")}
                  fallback={
                    <Show
                      when={route.is("/settings/security")}
                      fallback={
                        <Text class="text-xs font-semibold text-neutral-900 dark:text-white">
                          {pathname}
                        </Text>
                      }
                    >
                      <Text class="text-xs font-semibold text-neutral-900 dark:text-white">
                        Security
                      </Text>
                    </Show>
                  }
                >
                  <Text class="text-xs font-semibold text-neutral-900 dark:text-white">
                    Appearance
                  </Text>
                </Show>
              }
            >
              <Text class="text-xs font-semibold text-neutral-900 dark:text-white">
                General
              </Text>
            </Show>
          </Row>
        </Show>

        <Spacer />

        <Container class="px-2 py-1 rounded bg-blue-50 border border-blue-200 dark:bg-blue-950 dark:border-blue-800 transition-colors duration-200">
          <Text style={{ fontFamily: mono }} class="text-xs text-blue-700 dark:text-blue-300">
            {pathname}
          </Text>
        </Container>

        <Show when={searchParams.has("tab")}>
          <Container class="px-2 py-1 rounded bg-amber-50 border border-amber-200 dark:bg-amber-950 dark:border-amber-800 transition-colors duration-200">
            <Text style={{ fontFamily: mono }} class="text-xs text-amber-700 dark:text-amber-300">
              ?tab={searchParams.get("tab")}
            </Text>
          </Container>
        </Show>
      </Row>
    </Container>
  );
}
