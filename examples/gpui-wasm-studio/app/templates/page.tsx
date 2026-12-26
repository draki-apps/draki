import {
  Button,
  Column,
  Container,
  Link,
  Row,
  Spacer,
  Text,
  useRoute,
} from "@draki/core";
import { PiArrowRight, PiFileCode, PiListChecks, PiRocketLaunch } from "react-icons/pi";
import { geist, geistMono } from "../fonts";
import { actions, model } from "./.draki/page.gen";

export default function TemplatesPage() {
  const _route = useRoute();
  void _route;

  return (
    <Container class="w-full h-full p-6">
      <Column class="w-full h-full gap-4">
        <Row class="w-full items-center">
          <Column class="gap-1">
            <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#e85d3f]">
              ROUTE · /templates
            </Text>
            <Text style={{ fontFamily: geist }} class="text-xl font-bold text-[#141418] dark:text-white">
              Document Templates
            </Text>
            <Text style={{ fontFamily: geistMono }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
              {model.last_applied}
            </Text>
          </Column>
          <Spacer />
          <Link
            href="/"
            class="px-3.5 py-2 rounded-xl bg-[#18181b] hover:bg-[#27272a] dark:bg-white/12 dark:hover:bg-white/18 text-white"
          >
            <Row class="items-center gap-1.5">
              <Text style={{ fontFamily: geist }} class="text-xs font-semibold text-white">
                Open Editor
              </Text>
              <PiArrowRight className="size-3.5 text-white" />
            </Row>
          </Link>
        </Row>

        <Row class="w-full gap-4">
          <Container class="w-full p-5 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Column class="w-full gap-3">
              <PiFileCode className="size-6 text-[#e85d3f]" />
              <Text style={{ fontFamily: geist }} class="text-sm font-bold text-[#141418] dark:text-white">
                Architecture RFC
              </Text>
              <Text style={{ fontFamily: geist }} class="text-xs text-[#52525b] dark:text-[#a1a1aa]">
                Pre-structured plugin ABI design document with Rust trait blocks.
              </Text>
              <Spacer />
              <Button
                onClick={actions.useTemplate("rfc")}
                class="w-full py-2 px-3 rounded-xl bg-[#e85d3f] hover:bg-[#d64f32] text-white"
              >
                <Row class="w-full items-center gap-1.5">
                  <Spacer />
                  <Text style={{ fontFamily: geist }} class="text-xs font-semibold text-white">Load into Welcome.md</Text>
                  <PiArrowRight className="size-3.5 text-white" />
                  <Spacer />
                </Row>
              </Button>
            </Column>
          </Container>

          <Container class="w-full p-5 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Column class="w-full gap-3">
              <PiListChecks className="size-6 text-[#10b981]" />
              <Text style={{ fontFamily: geist }} class="text-sm font-bold text-[#141418] dark:text-white">
                Release Changelog
              </Text>
              <Text style={{ fontFamily: geist }} class="text-xs text-[#52525b] dark:text-[#a1a1aa]">
                Keep a Changelog template for multi-platform bundle releases.
              </Text>
              <Spacer />
              <Button
                onClick={actions.useTemplate("changelog")}
                class="w-full py-2 px-3 rounded-xl bg-[#18181b] hover:bg-[#27272a] dark:bg-white/12 dark:hover:bg-white/18 text-white"
              >
                <Row class="w-full items-center gap-1.5">
                  <Spacer />
                  <Text style={{ fontFamily: geist }} class="text-xs font-semibold text-white">Load into ReleaseChecklist.md</Text>
                  <PiArrowRight className="size-3.5 text-white" />
                  <Spacer />
                </Row>
              </Button>
            </Column>
          </Container>

          <Container class="w-full p-5 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
            <Column class="w-full gap-3">
              <PiRocketLaunch className="size-6 text-[#0ea5e9]" />
              <Text style={{ fontFamily: geist }} class="text-sm font-bold text-[#141418] dark:text-white">
                Quickstart Guide
              </Text>
              <Text style={{ fontFamily: geist }} class="text-xs text-[#52525b] dark:text-[#a1a1aa]">
                Minimal CLI walkthrough covering draki init, run, and wasm target.
              </Text>
              <Spacer />
              <Button
                onClick={actions.useTemplate("quickstart")}
                class="w-full py-2 px-3 rounded-xl bg-[#18181b] hover:bg-[#27272a] dark:bg-white/12 dark:hover:bg-white/18 text-white"
              >
                <Row class="w-full items-center gap-1.5">
                  <Spacer />
                  <Text style={{ fontFamily: geist }} class="text-xs font-semibold text-white">Load into Architecture.md</Text>
                  <PiArrowRight className="size-3.5 text-white" />
                  <Spacer />
                </Row>
              </Button>
            </Column>
          </Container>
        </Row>
      </Column>
    </Container>
  );
}
