import {
  emitContractRustModule as emitSharedContractRustModule,
  GPUI_CONTRACT_EMIT,
  type EmittedContractRustModule,
  type RustContractSpec,
} from "@draki/core";

export type { EmittedContractRustModule };

export function emitContractRustModule(
  moduleName: string,
  contract: RustContractSpec,
): EmittedContractRustModule {
  const mod = emitSharedContractRustModule(moduleName, contract, GPUI_CONTRACT_EMIT);
  if (!mod.hasMsg) return mod;
  const patched = mod.code.replace(
    /(\bpub fn update\(&mut self, msg: [^\n]+\{\n)(\s*match msg \{)/,
    "$1        __draki_mark_dirty();\n$2",
  );
  if (patched === mod.code) {
    throw new Error(`Failed to instrument contract update() in module "${moduleName}".`);
  }
  return { ...mod, code: patched };
}
