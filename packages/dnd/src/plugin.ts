import {
  registerCompilerPlugin,
  type CompilerPlugin,
  type CompilerPluginInitOptions,
} from "@draki/core";
import { emitGpuiDndNode } from "./emit_gpui.ts";
import { emitIcedDndNode } from "./emit_iced.ts";
import { DND_PLUGIN_NAME } from "./primitives.ts";

/** Creates the `@draki/dnd` compiler plugin extending Iced and GPUI without modifying core. */
export function createCompilerPlugin(_options?: CompilerPluginInitOptions): CompilerPlugin {
  return {
    name: DND_PLUGIN_NAME,
    supportedEngines: ["iced", "gpui"],
    emitters: {
      iced: emitIcedDndNode,
      gpui: emitGpuiDndNode,
    },
  };
}

export const dndCompilerPlugin: CompilerPlugin = createCompilerPlugin();

/** Registers `@draki/dnd` into `@draki/core`'s active compiler plugin registry. */
export function registerDndPlugin(): () => void {
  return registerCompilerPlugin(dndCompilerPlugin);
}
