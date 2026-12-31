import {
  buildCombinedViewFields as buildSharedCombinedViewFields,
  emitCombinedStateModule as emitSharedCombinedStateModule,
  GPUI_COMBINED_EMIT,
  type CombinedViewFields,
  type EmitCombinedModuleOptions,
  type EmittedCombinedStateModule,
  type EmittedContractRustModule,
} from "@draki/core";

export type { CombinedViewFields, EmitCombinedModuleOptions, EmittedCombinedStateModule };

export function buildCombinedViewFields(
  moduleName: string,
  contractMod: EmittedContractRustModule,
): CombinedViewFields {
  return buildSharedCombinedViewFields(moduleName, contractMod);
}

export function emitCombinedStateModule(
  opts: EmitCombinedModuleOptions,
): EmittedCombinedStateModule {
  return emitSharedCombinedStateModule(opts, GPUI_COMBINED_EMIT);
}
