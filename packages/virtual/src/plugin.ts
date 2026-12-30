import {
  registerCompilerPlugin,
  type CompilerPlugin,
  type CompilerPluginInitOptions,
} from "@draki/core";
import { emitGpuiVirtualNode } from "./emit_gpui.ts";
import { emitIcedVirtualNode } from "./emit_iced.ts";
import { emitWebVirtualNode } from "./emit_web.ts";
import { VIRTUAL_PLUGIN_NAME } from "./primitives.ts";

/** Creates the `@draki/virtual` compiler plugin extending Iced, GPUI, and Web without modifying core. */
export function createCompilerPlugin(_options?: CompilerPluginInitOptions): CompilerPlugin {
  return {
    name: VIRTUAL_PLUGIN_NAME,
    supportedEngines: ["iced", "gpui", "web"],
    emitters: {
      iced: emitIcedVirtualNode,
      gpui: emitGpuiVirtualNode,
      web: emitWebVirtualNode,
    },
  };
}

export const virtualCompilerPlugin: CompilerPlugin = createCompilerPlugin();

/** Registers `@draki/virtual` into `@draki/core`'s active compiler plugin registry. */
export function registerVirtualPlugin(): () => void {
  return registerCompilerPlugin(virtualCompilerPlugin);
}
