import { registerDndPlugin } from "./plugin.ts";

// Auto-register compiler emitters when `@draki/dnd` is imported by TSX modules.
registerDndPlugin();

export {
  arrayMove,
  closestCenter,
  closestCorners,
  createSnapModifier,
  gridSortingStrategy,
  horizontalListSortingStrategy,
  keyboardSensor,
  pointerSensor,
  pointerThenClosestCorners,
  pointerWithin,
  rectIntersection,
  rectSortingStrategy,
  restrictToHorizontalAxis,
  restrictToParentElement,
  restrictToVerticalAxis,
  restrictToWindowEdges,
  snapCenterToCursor,
  verticalListSortingStrategy,
  type AutoScrollOptions,
  type DndActivationConstraint,
  type DndCollisionName,
  type DndCollisionSpec,
  type DndModifierSpec,
  type DndSensorSpec,
  type DndSortingStrategy,
  type DndSortingStrategyName,
  type DragDataInput,
  type KeyboardSensorOptions,
  type PointerSensorOptions,
  type ResolvedAutoScrollSpec,
} from "./config.ts";
export {
  DND_PLUGIN_NAME,
  DndContext,
  DragHandle,
  DragOverlay,
  Draggable,
  Droppable,
  SortableContext,
  SortableItem,
  type DndContextProps,
  type DragHandleProps,
  type DragOverlayProps,
  type DraggableProps,
  type DroppableProps,
  type SortableContextProps,
  type SortableItemProps,
} from "./primitives.ts";
export {
  createCompilerPlugin,
  dndCompilerPlugin,
  registerDndPlugin,
} from "./plugin.ts";
export { emitGpuiDndNode } from "./emit_gpui.ts";
export { emitIcedDndNode } from "./emit_iced.ts";
export { emitWebDndNode } from "./emit_web.ts";
