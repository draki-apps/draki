import {
  emitContractRustModule as emitSharedContractRustModule,
  ICED_CONTRACT_EMIT,
  type EmittedContractRustModule,
  type RustContractSpec,
} from "@draki/core";

export type { EmittedContractRustModule };

export function emitContractRustModule(
  moduleName: string,
  contract: RustContractSpec,
): EmittedContractRustModule {
  return emitSharedContractRustModule(moduleName, contract, ICED_CONTRACT_EMIT);
}
