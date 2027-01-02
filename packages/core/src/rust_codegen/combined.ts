import type { RustContractSpec } from "../types.ts";
import type { EmittedContractRustModule } from "./contract.ts";
import { assertIdent, escapeRustIdent, stripRawIdent } from "./primitives.ts";

export interface CombinedViewFields {
  combinedModName: string;
  uiModName: string;
  ctxFields: {
    dataReceiver: string;
    uiReceiver: string;
    dataMsgPath?: string;
    uiMsgPath: string;
    dataMsgWrap: (inner: string) => string;
    uiMsgWrap: (inner: string) => string;
    batchMsgCtor: string;
  };
}

export function buildCombinedViewFields(
  moduleName: string,
  contractMod: Pick<EmittedContractRustModule, "hasMsg" | "msgModName" | "messageType">,
): CombinedViewFields {
  const modIdent = escapeRustIdent(moduleName, "combined module");
  const modBase = stripRawIdent(modIdent);
  const combinedModName = escapeRustIdent(`${modBase}_combined`, "combined module");
  const uiModName = escapeRustIdent(`${modBase}_ui`, "combined ui module");
  return {
    combinedModName,
    uiModName,
    ctxFields: {
      dataReceiver: "state.data",
      uiReceiver: "state.ui",
      ...(contractMod.hasMsg
        ? { dataMsgPath: `${contractMod.msgModName}::${contractMod.messageType}` }
        : {}),
      uiMsgPath: `${uiModName}::UiMessage`,
      dataMsgWrap: (inner: string) => `${combinedModName}::Message::Data(${inner})`,
      uiMsgWrap: (inner: string) => `${combinedModName}::Message::Ui(${inner})`,
      batchMsgCtor: `${combinedModName}::Message::Batch`,
    },
  };
}

export interface CombinedAutoModuleView {
  hasMsg: boolean;
  updateParams: readonly string[];
  updateNeedsPathname: boolean;
}

export interface EmitCombinedModuleOptions {
  moduleName: string;
  contract: RustContractSpec;
  contractMod: EmittedContractRustModule;
  autoMod: CombinedAutoModuleView;
  uiHasAsyncOps: boolean;
  dataHasOnMount?: boolean;
  dataHasNewConstructor?: boolean;
  routeParams?: readonly string[];
}

export interface EmittedCombinedStateModule {
  code: string;
  combinedModName: string;
  hasMsg: boolean;
  hasOnMount: boolean;
}

export interface CombinedEmitConfig {
  effectType: string;
  noneExpr: string;
  /** Iced combined `update` always returns an effect. GPUI/Web only when any half is async. */
  alwaysReturnEffect: boolean;
  /** Iced contract `update` returns `Task` even without `async_action`. */
  syncContractReturnsEffect: boolean;
  batchBinding: string;
  batchExpr(binding: string): string;
}

export const ICED_COMBINED_EMIT: CombinedEmitConfig = {
  effectType: "iced::Task",
  noneExpr: "iced::Task::none()",
  alwaysReturnEffect: true,
  syncContractReturnsEffect: true,
  batchBinding: "tasks",
  batchExpr: (binding) => `iced::Task::batch(${binding})`,
};

export const GPUI_COMBINED_EMIT: CombinedEmitConfig = {
  effectType: "super::GpuiEffect",
  noneExpr: "super::GpuiEffect::None",
  alwaysReturnEffect: false,
  syncContractReturnsEffect: false,
  batchBinding: "effects",
  batchExpr: (binding) => `super::GpuiEffect::Batch(${binding})`,
};

export function emitCombinedStateModule(
  opts: EmitCombinedModuleOptions,
  config: CombinedEmitConfig,
): EmittedCombinedStateModule {
  const modIdent = escapeRustIdent(opts.moduleName, "combined module");
  const modBase = stripRawIdent(modIdent);
  const structIdent = escapeRustIdent(opts.contract.structName, "contract struct");
  const combinedModName = escapeRustIdent(`${modBase}_combined`, "combined module");
  const uiModName = escapeRustIdent(`${modBase}_ui`, "combined ui module");
  const contractHasMsg = opts.contractMod.hasMsg;
  const uiHasMsg = opts.autoMod.hasMsg;
  const hasMsg = contractHasMsg || uiHasMsg;
  const hasAnyEffect =
    config.alwaysReturnEffect || opts.contractMod.hasAsync || opts.uiHasAsyncOps;
  const routeParams = (opts.routeParams ?? []).map((param) =>
    stripRawIdent(assertIdent(param, "route param")),
  );
  const hasNewCtor = Boolean(opts.dataHasNewConstructor && routeParams.length > 0);
  const canDeriveDefault = !hasNewCtor;
  const hasOnMount = Boolean(opts.dataHasOnMount && contractHasMsg);
  const contractReturnsEffect = config.syncContractReturnsEffect || opts.contractMod.hasAsync;

  const lines: string[] = [
    "#[allow(dead_code)]",
    `pub mod ${combinedModName} {`,
    `    #[derive(Debug${canDeriveDefault ? ", Default" : ""})]`,
    "    pub struct State {",
    `        pub data: super::${modIdent}::${structIdent},`,
    `        pub ui: super::${uiModName}::UiState,`,
    "    }",
  ];

  if (hasMsg) {
    lines.push(
      "",
      "    #[derive(Debug, Clone)]",
      "    #[allow(dead_code, clippy::enum_variant_names, clippy::large_enum_variant)]",
      "    pub enum Message {",
      ...(contractHasMsg
        ? [`        Data(super::${opts.contractMod.msgModName}::${opts.contractMod.messageType}),`]
        : []),
      ...(uiHasMsg ? [`        Ui(super::${uiModName}::UiMessage),`] : []),
      "        Batch(Vec<Message>),",
      "    }",
    );
  }

  const implLines: string[] = [];
  if (hasNewCtor) {
    const paramDecls = routeParams.map((p) => `__draki_param_${p}: String`).join(", ");
    const paramNames = routeParams.map((p) => `__draki_param_${p}`).join(", ");
    implLines.push(
      `        pub fn new(${paramDecls}) -> Self {`,
      "            Self {",
      `                data: super::${modIdent}::${structIdent}::new(${paramNames}),`,
      `                ui: super::${uiModName}::UiState::default(),`,
      "            }",
      "        }",
    );
  }

  if (hasMsg) {
    const cleanedUpdateParams = opts.autoMod.updateParams.map((p) =>
      stripRawIdent(escapeRustIdent(p, "update param")),
    );
    const extraUpdateParams = cleanedUpdateParams.map((p) => `param_${p}: &str`);
    if (opts.autoMod.updateNeedsPathname) extraUpdateParams.push("route_pathname: &str");
    const extraUpdateArgs = cleanedUpdateParams.map((p) => `param_${p}`);
    if (opts.autoMod.updateNeedsPathname) extraUpdateArgs.push("route_pathname");
    const paramSuffix = extraUpdateParams.length > 0 ? `, ${extraUpdateParams.join(", ")}` : "";
    const argSuffix = extraUpdateArgs.length > 0 ? `, ${extraUpdateArgs.join(", ")}` : "";

    const arms: string[] = [];
    if (contractHasMsg) {
      if (contractReturnsEffect) {
        arms.push("                Message::Data(m) => self.data.update(m).map(Message::Data),");
      } else if (hasAnyEffect) {
        arms.push(
          "                Message::Data(m) => {",
          "                    self.data.update(m);",
          `                    ${config.noneExpr}`,
          "                }",
        );
      } else {
        arms.push("                Message::Data(m) => self.data.update(m),");
      }
    }
    if (uiHasMsg) {
      if (opts.uiHasAsyncOps) {
        arms.push(`                Message::Ui(m) => self.ui.update(m${argSuffix}).map(Message::Ui),`);
      } else if (hasAnyEffect) {
        arms.push(
          "                Message::Ui(m) => {",
          `                    self.ui.update(m${argSuffix});`,
          `                    ${config.noneExpr}`,
          "                }",
        );
      } else {
        arms.push(`                Message::Ui(m) => self.ui.update(m${argSuffix}),`);
      }
    }
    if (hasAnyEffect) {
      arms.push(
        "                Message::Batch(msgs) => {",
        `                    let ${config.batchBinding}: Vec<${config.effectType}<Message>> = msgs`,
        "                        .into_iter()",
        `                        .map(|m| self.update(m${argSuffix}))`,
        "                        .collect();",
        `                    ${config.batchExpr(config.batchBinding)}`,
        "                }",
      );
    } else {
      arms.push(
        "                Message::Batch(msgs) => {",
        "                    for m in msgs {",
        `                        self.update(m${argSuffix});`,
        "                    }",
        "                }",
      );
    }

    if (implLines.length > 0) implLines.push("");
    const retSig = hasAnyEffect ? ` -> ${config.effectType}<Message>` : "";
    implLines.push(
      `        pub fn update(&mut self, msg: Message${paramSuffix})${retSig} {`,
      "            match msg {",
      ...arms,
      "            }",
      "        }",
    );
  }

  if (hasOnMount) {
    if (implLines.length > 0) implLines.push("");
    if (contractReturnsEffect) {
      implLines.push(
        `        pub fn on_mount(&mut self) -> ${config.effectType}<Message> {`,
        "            self.data.on_mount().map(Message::Data)",
        "        }",
      );
    } else {
      implLines.push(
        "        pub fn on_mount(&mut self) {",
        "            self.data.on_mount();",
        "        }",
      );
    }
  }

  if (implLines.length > 0) {
    lines.push("", "    impl State {", ...implLines, "    }");
  }

  lines.push("}");

  return {
    code: lines.join("\n"),
    combinedModName,
    hasMsg,
    hasOnMount,
  };
}
