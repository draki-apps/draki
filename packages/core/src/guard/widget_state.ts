import { getActiveLocalStateCollector, getActiveLoopIndexVar } from "../context.ts";
import { StaticEvalError, type IrValue } from "../types.ts";

function assertNotAutoWidgetInLoop(tag: string): void {
  const loopIdx = getActiveLoopIndexVar();
  if (loopIdx !== undefined) {
    throw new StaticEvalError(
      `Auto-managed <${tag}> cannot allocate internal widget state inside a <For> loop (loop index "${loopIdx}"). Hoist widget state outside <For> or bind explicit per-item model state.`,
      { tag },
    );
  }
}

/**
 * Allocate compiler-managed internal widget state (Markdown, QrCode, ComboBox,
 * TextEditor), promote integer fields bound to float widgets, and enforce
 * primitive-specific invariants.
 */
export function applyAutoWidgetStateAndInvariants(
  tag: string,
  props: Record<string, IrValue>,
): void {
  const localStates = getActiveLocalStateCollector();
  if (localStates) {
    // Auto-promote integer useUiState fields (top-level or nested struct fields) to f32 when bound to float-native widgets.
    if (tag === "Slider" || tag === "VerticalSlider" || tag === "Progress") {
      if (
        props.value?.kind === "state" &&
        props.value.source !== "data" &&
        props.value.path.length >= 1
      ) {
        localStates.promoteNumberToFloat(props.value.path);
      }
      if (props.on_change?.kind === "local_setter") {
        localStates.promoteNumberToFloat(props.on_change.field);
      }
    }

    // Auto-managed Markdown internal `Vec<markdown::Item>` when static `content` is given.
    if (tag === "Markdown" && !("items" in props) && props.content?.kind === "string") {
      assertNotAutoWidgetInLoop("Markdown");
      const id = localStates.allocateWidgetField({
        kind: "markdown_items",
        source: props.content.value,
      });
      props.items = { kind: "state", path: [id], source: "ui" };
      delete props.content;
    }

    // Auto-managed QrCode internal `qr_code::Data` when static `value` is given.
    if (tag === "QrCode" && !("data" in props) && props.value?.kind === "string") {
      assertNotAutoWidgetInLoop("QrCode");
      const id = localStates.allocateWidgetField({
        kind: "qr_data",
        payload: props.value.value,
      });
      props.data = { kind: "state", path: [id], source: "ui" };
      delete props.value;
    }

    // Auto-managed ComboBox internal `combo_box::State<String>` when `options` string[] is given.
    if (tag === "ComboBox" && !("state" in props) && props.options?.kind === "string_list") {
      assertNotAutoWidgetInLoop("ComboBox");
      const id = localStates.allocateWidgetField({
        kind: "combo_box",
        options: props.options.values,
      });
      props.state = { kind: "state", path: [id], source: "ui" };
      delete props.options;
    }

    // Auto-managed TextEditor internal `text_editor::Content` + `perform(action)` when `initialValue` is given,
    // or auto-wired `perform(action)` + optional live Markdown preview sync when controlled via `useTextEditor()`.
    if (tag === "TextEditor") {
      let editorField: string | undefined;
      if (!("content" in props) && props.initial_value?.kind === "string") {
        assertNotAutoWidgetInLoop("TextEditor");
        editorField = localStates.allocateWidgetField({
          kind: "text_editor",
          initial: props.initial_value.value,
        });
        props.content = { kind: "state", path: [editorField], source: "ui" };
        delete props.initial_value;
      } else if (
        props.content?.kind === "state" &&
        props.content.source !== "data" &&
        props.content.path.length === 1
      ) {
        editorField = props.content.path[0];
      }
      if (editorField && !("on_action" in props)) {
        const syncMarkdownField =
          props.sync_preview?.kind === "state" && props.sync_preview.path.length === 1
            ? props.sync_preview.path[0]
            : undefined;
        const dirtyField =
          props.dirty_flag?.kind === "state" && props.dirty_flag.path.length === 1
            ? props.dirty_flag.path[0]
            : undefined;
        props.on_action = {
          kind: "local_widget_action",
          field: editorField,
          widgetKind: "text_editor",
          ...(syncMarkdownField ? { syncMarkdownField } : {}),
          ...(dirtyField ? { dirtyField } : {}),
        };
      }
      delete props.sync_preview;
      delete props.dirty_flag;
    }
  }

  if (tag === "Show" && !("when" in props)) {
    throw new StaticEvalError(`<Show> requires a "when" prop.`, {
      tag: "Show",
      prop: "when",
    });
  }

  if (tag === "Link") {
    const hasHref = "href" in props;
    const isBack = props.back?.kind === "boolean" && props.back.value === true;
    const isForward = props.forward?.kind === "boolean" && props.forward.value === true;
    const modeCount = Number(hasHref) + Number(isBack) + Number(isForward);
    if (modeCount > 1) {
      throw new StaticEvalError(
        `<Link> can only specify one of "href", "back={true}", or "forward={true}".`,
        { tag: "Link", prop: "href" },
      );
    }
    if (modeCount === 0) {
      throw new StaticEvalError(
        `<Link> requires href="/...", back={true}, or forward={true}.`,
        { tag: "Link", prop: "href" },
      );
    }
  }

  if (props.animate?.kind === "string" && props.animate.value === "spin" && tag !== "Svg") {
    throw new StaticEvalError(
      `"animate-spin" is only supported on <Svg> / icon components (such as react-icons or lucide-react), not <${tag}>.`,
      { tag, prop: "animate" },
    );
  }

  if (tag === "Svg" && !("content" in props)) {
    throw new StaticEvalError(`<Svg> requires a static "content" SVG XML string.`, {
      tag: "Svg",
      prop: "content",
    });
  }
}
