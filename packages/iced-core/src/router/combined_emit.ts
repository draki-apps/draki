import type { RustContractSpec } from "@draki/core";
import type { EmittedContractRustModule } from "../contract_emit.ts";
import type { EmitViewContext } from "../emit.ts";
import { assertIdent } from "../emit/primitives.ts";
import type { EmittedAutoStateModule } from "../state_emit.ts";

export interface CombinedViewFields {
  combinedModName: string;
  uiModName: string;
  ctxFields: Pick<
    EmitViewContext,
    | "dataReceiver"
    | "uiReceiver"
    | "dataMsgPath"
    | "uiMsgPath"
    | "dataMsgWrap"
    | "uiMsgWrap"
    | "batchMsgCtor"
  >;
}

export function buildCombinedViewFields(
  moduleName: string,
  contractMod: EmittedContractRustModule,
): CombinedViewFields {
  const modIdent = assertIdent(moduleName, "combined module");
  const combinedModName = `${modIdent}_combined`;
  const uiModName = `${modIdent}_ui`;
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

export interface EmitCombinedModuleOptions {
  moduleName: string;
  contract: RustContractSpec;
  contractMod: EmittedContractRustModule;
  autoMod: EmittedAutoStateModule;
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

export function emitCombinedStateModule(
  opts: EmitCombinedModuleOptions,
): EmittedCombinedStateModule {
  const modIdent = assertIdent(opts.moduleName, "combined module");
  const structIdent = assertIdent(opts.contract.structName, "contract struct");
  const combinedModName = `${modIdent}_combined`;
  const uiModName = `${modIdent}_ui`;
  const contractHasMsg = opts.contractMod.hasMsg;
  const uiHasMsg = opts.autoMod.hasMsg;
  const hasMsg = contractHasMsg || uiHasMsg;
  const routeParams = (opts.routeParams ?? []).map((param) => assertIdent(param, "route param"));
  const hasNewCtor = Boolean(opts.dataHasNewConstructor && routeParams.length > 0);
  const canDeriveDefault = !hasNewCtor;
  const hasOnMount = Boolean(opts.dataHasOnMount && contractHasMsg);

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
    const extraUpdateParams = opts.autoMod.updateParams.map((p) => `param_${p}: &str`);
    if (opts.autoMod.updateNeedsPathname) extraUpdateParams.push("route_pathname: &str");
    const extraUpdateArgs = opts.autoMod.updateParams.map((p) => `param_${p}`);
    if (opts.autoMod.updateNeedsPathname) extraUpdateArgs.push("route_pathname");
    const paramSuffix = extraUpdateParams.length > 0 ? `, ${extraUpdateParams.join(", ")}` : "";
    const argSuffix = extraUpdateArgs.length > 0 ? `, ${extraUpdateArgs.join(", ")}` : "";

    const arms: string[] = [];
    if (contractHasMsg) {
      arms.push("                Message::Data(m) => self.data.update(m).map(Message::Data),");
    }
    if (uiHasMsg) {
      if (opts.uiHasAsyncOps) {
        arms.push(
          `                Message::Ui(m) => self.ui.update(m${argSuffix}).map(Message::Ui),`,
        );
      } else {
        arms.push(
          "                Message::Ui(m) => {",
          `                    self.ui.update(m${argSuffix});`,
          "                    iced::Task::none()",
          "                }",
        );
      }
    }
    arms.push(
      "                Message::Batch(msgs) => {",
      "                    let tasks: Vec<iced::Task<Message>> = msgs",
      "                        .into_iter()",
      `                        .map(|m| self.update(m${argSuffix}))`,
      "                        .collect();",
      "                    iced::Task::batch(tasks)",
      "                }",
    );

    if (implLines.length > 0) implLines.push("");
    implLines.push(
      `        pub fn update(&mut self, msg: Message${paramSuffix}) -> iced::Task<Message> {`,
      "            match msg {",
      ...arms,
      "            }",
      "        }",
    );
  }

  if (hasOnMount) {
    if (implLines.length > 0) implLines.push("");
    implLines.push(
      "        pub fn on_mount(&mut self) -> iced::Task<Message> {",
      "            self.data.on_mount().map(Message::Data)",
      "        }",
    );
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
