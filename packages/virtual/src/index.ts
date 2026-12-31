import { registerVirtualPlugin } from "./plugin.ts";

// Auto-register compiler emitters when `@draki/virtual` is imported by TSX modules.
registerVirtualPlugin();

export {
  Virtualizer,
  createVirtualizer,
  defaultRangeExtractor,
  stickyRangeExtractor,
  type Range,
  type RangeExtractor,
  type ScrollAdjustment,
  type ScrollAlignment,
  type ScrollBehavior,
  type ScrollDirection,
  type ScrollTarget,
  type ScrollToOptions,
  type ShouldAdjustScrollPositionFn,
  type StickyRangeExtractorOptions,
  type VirtualItem,
  type VirtualizerOptions,
} from "./virtualizer.ts";

export {
  useVirtualizer,
  type UseVirtualizerHandle,
  type UseVirtualizerOptions,
  type VirtualItemMeasurement,
  type VirtualizerConfig,
} from "./hook.ts";

export {
  VirtualGrid,
  VirtualList,
  VirtualTable,
  type VirtualGridProps,
  type VirtualListProps,
  type VirtualTableColumn,
  type VirtualTableProps,
} from "./components.tsx";

export {
  VIRTUAL_PLUGIN_NAME,
  VIRTUAL_SPEC_PLUGIN,
  VirtualGridPrimitive,
  VirtualListPrimitive,
  VirtualTablePrimitive,
  type VirtualHostPrimitiveProps,
  type VirtualSpecData,
  type VirtualSpecType,
  type VirtualTableHostPrimitiveProps,
} from "./primitives.ts";

export {
  createCompilerPlugin,
  registerVirtualPlugin,
  virtualCompilerPlugin,
} from "./plugin.ts";

export { emitGpuiVirtualNode } from "./emit_gpui.ts";
export { emitIcedVirtualNode } from "./emit_iced.ts";
export { emitWebVirtualNode } from "./emit_web.ts";
