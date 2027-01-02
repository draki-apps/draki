import { registerDndPlugin } from "./plugin.ts";

// Auto-register compiler emitters when `@draki/dnd` is imported by TSX modules.
registerDndPlugin();

export {
  arrayMove,
  closestCenter,
  closestCorners,
  createFileDropFilter,
  createSnapModifier,
  defaultSensors,
  filterDroppedFiles,
  gridSortingStrategy,
  horizontalListSortingStrategy,
  keyboardSensor,
  matchesFileDropFilter,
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
  type DefaultSensorsOptions,
  type DndActivationConstraint,
  type DndCollisionName,
  type DndCollisionSpec,
  type DndModifierSpec,
  type DndSensorSpec,
  type DndSortingStrategy,
  type DndSortingStrategyName,
  type DragDataInput,
  type FileDropCandidate,
  type FileDropFilterInput,
  type KeyboardSensorOptions,
  type PointerSensorOptions,
  type ResolvedAutoScrollSpec,
  type ResolvedFileDropFilter,
} from "./config.ts";
export { dnd } from "./effects.ts";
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
