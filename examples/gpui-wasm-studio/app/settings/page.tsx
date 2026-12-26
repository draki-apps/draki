import { Button, Column, Container, Row, Spacer, Text } from "@draki/core";
import { KitSwitch } from "@draki/gpui-kit";
import { geist, geistMono } from "../fonts";
import { actions, model } from "./.draki/page.gen";

export default function SettingsPage() {
  return (
    <Container class="w-full h-full p-6">
      <Column class="w-full gap-4">
        <Column class="gap-1">
          <Text style={{ fontFamily: geistMono }} class="text-[11px] font-semibold text-[#e85d3f]">
            ROUTE · /settings
          </Text>
          <Text style={{ fontFamily: geist }} class="text-xl font-bold text-[#141418] dark:text-white">
            Studio Preferences
          </Text>
          <Text style={{ fontFamily: geistMono }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
            {model.status}
          </Text>
        </Column>

        <Container class="w-full p-5 rounded-2xl bg-white dark:bg-[#14161d] border border-[#e4e2dc] dark:border-white/8">
          <Column class="w-full gap-4">
            <Row class="w-full items-center">
              <Column class="gap-0.5">
                <Text style={{ fontFamily: geist }} class="text-sm font-semibold text-[#141418] dark:text-white">
                  Real-time Markdown preview
                </Text>
                <Text style={{ fontFamily: geist }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
                  Re-parse Markdown blocks on every editor input event.
                </Text>
              </Column>
              <Spacer />
              <KitSwitch
                id="pref-live-preview"
                checked={model.live_preview}
                onToggle={actions.setLivePreview}
              />
            </Row>

            <Row class="w-full items-center">
              <Column class="gap-0.5">
                <Text style={{ fontFamily: geist }} class="text-sm font-semibold text-[#141418] dark:text-white">
                  Editorial typography checks
                </Text>
                <Text style={{ fontFamily: geist }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
                  Highlight structure warnings in heading hierarchy.
                </Text>
              </Column>
              <Spacer />
              <KitSwitch
                id="pref-spell-check"
                checked={model.spell_check}
                onToggle={actions.setSpellCheck}
              />
            </Row>

            <Row class="w-full items-center">
              <Column class="gap-0.5">
                <Text style={{ fontFamily: geist }} class="text-sm font-semibold text-[#141418] dark:text-white">
                  Compact document bar
                </Text>
                <Text style={{ fontFamily: geist }} class="text-xs text-[#71717a] dark:text-[#8e92a2]">
                  Reduce top bar padding on narrow viewports.
                </Text>
              </Column>
              <Spacer />
              <KitSwitch
                id="pref-compact"
                checked={model.compact_toolbar}
                onToggle={actions.setCompactToolbar}
              />
            </Row>

            <Row class="w-full pt-2">
              <Button
                onClick={actions.resetWorkspace}
                class="px-4 py-2 rounded-xl bg-[#e85d3f] hover:bg-[#d64f32] text-white"
              >
                <Text style={{ fontFamily: geist }} class="text-xs font-semibold text-white">
                  Reset Documents & Defaults
                </Text>
              </Button>
            </Row>
          </Column>
        </Container>
      </Column>
    </Container>
  );
}
