import type { EngineEmitHelpers, IrNode } from "@draki/core";
import { wrapDndStyle } from "./emit_style.ts";

import type { DndSortingStrategyName, DragDataInput } from "./config.ts";
import {
  dndEventRustType,
  emitAutoScrollRust,
  emitCollisionRust,
  emitModifiersRust,
  emitNodeDragDataRust,
  emitSensorsRust,
  emitSortingStrategyRust,
  formatRustFloat,
  readPluginData,
  resolveDndEventPayloadExpr,
  type CompiledContextConfig,
  type DndEventKind,
} from "./emit_shared.ts";

const NS = "draki_plugin_dnd::gpui";

function emitGpuiCallback(
  node: IrNode,
  propKey: string,
  propName: string,
  kind: DndEventKind,
  helpers: EngineEmitHelpers,
): string | undefined {
  const val = node.props[propKey];
  if (!val) return undefined;
  const payloadExpr = resolveDndEventPayloadExpr(val, kind, helpers);
  return helpers.emitEventCallback({
    val,
    tag: node.tag,
    propName,
    eventParam: "__dnd_ev",
    eventType: dndEventRustType(kind),
    payloadExpr,
  });
}

function finishGpuiDnd(expr: string, node: IrNode, helpers: EngineEmitHelpers): string {
  return wrapDndStyle(expr, node, "gpui", helpers);
}

export function emitGpuiDndNode(
  node: IrNode,
  helpers: EngineEmitHelpers,
): string | undefined {
  switch (node.tag) {
    case "DndContext": {
      const staticId = node.props.id?.kind === "string" ? node.props.id.value : undefined;
      const elId = helpers.allocElementId("dnd_ctx", staticId, node.debug?.id);
      const ctxIdExpr = helpers.emitOwnedStringExpr(node.props.id, `"default"`);
      const child = helpers.emitSingleChild(node.children, "DndContext");
      let expr = `${NS}::DndContext::new(${elId}, ${ctxIdExpr}, ${child})`;

      const cfg = readPluginData<CompiledContextConfig>(
        node,
        "dnd_config",
        "dnd_context_config",
      );
      if (cfg) {
        if (cfg.sensors) expr += `.sensors(${emitSensorsRust(cfg.sensors)})`;
        if (cfg.collision) expr += `.collision(${emitCollisionRust(cfg.collision)})`;
        if (cfg.modifiers.length > 0) expr += `.modifiers(${emitModifiersRust(cfg.modifiers)})`;
        if (cfg.autoScroll) expr += `.auto_scroll(${emitAutoScrollRust(cfg.autoScroll)})`;
      }

      const events: Array<[string, string, string, DndEventKind]> = [
        ["on_drag_start", "onDragStart", "on_drag_start", "start"],
        ["on_drag_move", "onDragMove", "on_drag_move", "move"],
        ["on_drag_over", "onDragOver", "on_drag_over", "over"],
        ["on_drag_end", "onDragEnd", "on_drag_end", "end"],
        ["on_drag_cancel", "onDragCancel", "on_drag_cancel", "cancel"],
      ];
      for (const [propKey, propName, method, kind] of events) {
        const cb = emitGpuiCallback(node, propKey, propName, kind, helpers);
        if (cb) expr += `.${method}(${cb})`;
      }
      return finishGpuiDnd(`${expr}.into_any_element()`, node, helpers);
    }

    case "Draggable": {
      const idExpr = helpers.emitOwnedStringExpr(node.props.id);
      const child = helpers.emitSingleChild(node.children, "Draggable");
      let expr = `${NS}::Draggable::new(${idExpr}, ${child})`;
      if (node.props.disabled) {
        expr += `.disabled(${helpers.emitBoolExpr(node.props.disabled)})`;
      }
      if (node.props.handle_only) {
        expr += `.handle_only(${helpers.emitBoolExpr(node.props.handle_only)})`;
      }
      if (node.props.dragging_opacity?.kind === "number") {
        expr += `.dragging_opacity(${formatRustFloat(node.props.dragging_opacity.value)})`;
      }
      const data = readPluginData<DragDataInput>(node, "dnd_data", "drag_data");
      const dataExpr = emitNodeDragDataRust(node, data, helpers);
      if (dataExpr) expr += `.data(${dataExpr})`;
      return finishGpuiDnd(`${expr}.into_any_element()`, node, helpers);
    }

    case "DragHandle": {
      const child = helpers.emitSingleChild(node.children, "DragHandle");
      let expr = `${NS}::DragHandle::new(${child})`;
      if (node.props.disabled) {
        expr += `.disabled(${helpers.emitBoolExpr(node.props.disabled)})`;
      }
      return finishGpuiDnd(`${expr}.into_any_element()`, node, helpers);
    }

    case "Droppable": {
      const idExpr = helpers.emitOwnedStringExpr(node.props.id);
      const child = helpers.emitSingleChild(node.children, "Droppable");
      let expr = `${NS}::Droppable::new(${idExpr}, ${child})`;
      if (node.props.disabled) {
        expr += `.disabled(${helpers.emitBoolExpr(node.props.disabled)})`;
      }
      if (node.props.accepts) {
        expr += `.accepts(${helpers.emitStringListExpr(node.props.accepts)})`;
      }
      const data = readPluginData<DragDataInput>(node, "dnd_data", "drag_data");
      const dataExpr = emitNodeDragDataRust(node, data, helpers);
      if (dataExpr) expr += `.data(${dataExpr})`;
      const onDrop = emitGpuiCallback(node, "on_drop", "onDrop", "drop", helpers);
      if (onDrop) expr += `.on_drop(${onDrop})`;
      return finishGpuiDnd(`${expr}.into_any_element()`, node, helpers);
    }

    case "SortableContext": {
      const idExpr = helpers.emitOwnedStringExpr(node.props.id, `"sortable"`);
      const itemsExpr = helpers.emitStringListExpr(node.props.items);
      const child = helpers.emitSingleChild(node.children, "SortableContext");
      let expr = `${NS}::SortableContext::new(${idExpr}, ${itemsExpr}, ${child})`;
      const strategy = readPluginData<DndSortingStrategyName>(
        node,
        "dnd_strategy",
        "sorting_strategy",
      );
      if (strategy) expr += `.strategy(${emitSortingStrategyRust(strategy)})`;
      return finishGpuiDnd(`${expr}.into_any_element()`, node, helpers);
    }

    case "SortableItem": {
      const idExpr = helpers.emitOwnedStringExpr(node.props.id);
      const child = helpers.emitSingleChild(node.children, "SortableItem");
      const disabledExpr = node.props.disabled
        ? helpers.emitBoolExpr(node.props.disabled)
        : "false";
      const handleOnlyExpr = node.props.handle_only
        ? helpers.emitBoolExpr(node.props.handle_only)
        : "false";
      const opacity =
        node.props.dragging_opacity?.kind === "number"
          ? formatRustFloat(node.props.dragging_opacity.value)
          : "0.35_f32";
      const data = readPluginData<DragDataInput>(node, "dnd_data", "drag_data");
      const dataExpr =
        emitNodeDragDataRust(node, data, helpers) ?? "draki_plugin_dnd::DragData::default()";
      return finishGpuiDnd(
        `${NS}::SortableItem::with_options(${idExpr}, ${disabledExpr}, ${handleOnlyExpr}, ${opacity}, ${dataExpr}, ${child}).into_any_element()`,
        node,
        helpers,
      );
    }

    case "DragOverlay": {
      const child = helpers.emitSingleChild(node.children, "DragOverlay");
      return finishGpuiDnd(`${NS}::DragOverlay::new(${child}).into_any_element()`, node, helpers);
    }

    default:
      return undefined;
  }
}
