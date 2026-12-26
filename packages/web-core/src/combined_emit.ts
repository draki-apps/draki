import type { RustContractSpec } from "@draki/core";
import type { EmittedContractRustModule } from "./contract_emit.ts";
import type { EmitViewContext } from "./emit/context.ts";
import { assertIdent } from "./emit/primitives.ts";
import type { EmittedAutoStateModule } from "./state_emit.ts";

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
  const hasAnyEffect = opts.contractMod.hasAsync || opts.uiHasAsyncOps;
  const routeParams = (opts.routeParams ?? []).map((p) => assertIdent(p, "route param"));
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
      if (opts.contractMod.hasAsync) {
        arms.push("                Message::Data(m) => self.data.update(m).map(Message::Data),");
      } else if (hasAnyEffect) {
        arms.push(
          "                Message::Data(m) => {",
          "                    self.data.update(m);",
          "                    draki_web_core::WebEffect::None",
          "                }",
        );
      } else {
        arms.push("                Message::Data(m) => self.data.update(m),");
      }
    }
    if (uiHasMsg) {
      if (opts.uiHasAsyncOps) {
        arms.push(
          `                Message::Ui(m) => self.ui.update(m${argSuffix}).map(Message::Ui),`,
        );
      } else if (hasAnyEffect) {
        arms.push(
          "                Message::Ui(m) => {",
          `                    self.ui.update(m${argSuffix});`,
          "                    draki_web_core::WebEffect::None",
          "                }",
        );
      } else {
        arms.push(`                Message::Ui(m) => self.ui.update(m${argSuffix}),`);
      }
    }
    if (hasAnyEffect) {
      arms.push(
        "                Message::Batch(msgs) => {",
        "                    let effects: Vec<draki_web_core::WebEffect<Message>> = msgs",
        "                        .into_iter()",
        `                        .map(|m| self.update(m${argSuffix}))`,
        "                        .collect();",
        "                    draki_web_core::WebEffect::Batch(effects)",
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
    const retSig = hasAnyEffect ? " -> draki_web_core::WebEffect<Message>" : "";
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
    if (opts.contractMod.hasAsync) {
      implLines.push(
        "        pub fn on_mount(&mut self) -> draki_web_core::WebEffect<Message> {",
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
