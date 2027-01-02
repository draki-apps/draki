import { relative } from "node:path";
import {
  StaticEvalError,
  type AppIrTree,
  type IrDocument,
  type RustContractSpec,
} from "@draki/core";
import { emitContractRustModule } from "../contract_emit.ts";
import {
  IcedViewOutliner,
  OUTLINE_ROOT_THRESHOLD,
  analyzeNodeAnimations,
  createViewHoistPool,
  emitNode,
  estimateIrNodeWeight,
  type OutlinerParamSpec,
  type TreeAnimAnalysis,
} from "../emit.ts";
import { irNodeHasTag } from "../emit/context.ts";
import type { ViewHoistPool } from "../emit/hoist.ts";
import { AutoMessageCollector, emitAutoStateModule } from "../state_emit.ts";
import { buildCombinedViewFields, emitCombinedStateModule } from "./combined_emit.ts";
import { irHasLocalActions, toPosixPath, type RouterEmitCollector } from "./helpers.ts";
import { emitUnitShortcutCheckBlocks } from "./shortcuts_emit.ts";

export interface EmitRoutedUnitOptions {
  moduleName: string;
  rsPath?: string;
  contract?: RustContractSpec;
  ir: IrDocument;
  modeKind: "routed_page" | "routed_layout";
  appMsgVariant?: string;
  routeParams?: readonly string[];
  hasParams?: boolean;
  pages: AppIrTree["pages"];
  col: RouterEmitCollector;
}

export interface EmittedRoutedUnit {
  body: string;
  hoistPool: ViewHoistPool;
  outliner?: IcedViewOutliner;
  autoMessages?: AutoMessageCollector;
  anim: TreeAnimAnalysis;
  isCombined: boolean;
  stateModName: string;
  stateType?: string;
  msgModName: string;
  messageType?: string;
  uiModName?: string;
  pluginDispatchVariant?: string;
  pluginDispatchIdxVariant?: string;
  pluginDispatchKeyVariant?: string;
  hasState: boolean;
  hasMsg: boolean;
  hasOnMount: boolean;
  hasNewConstructor: boolean;
  updateParams: string[];
  updateNeedsPathname: boolean;
  shortcutCheckLines: string[];
  shortcutCheckBlocks: string[][];
}

/**
 * Unified state + view emission for routed pages, layouts, parallel slot pages,
 * and parallel slot fallbacks. Supports pure `#[draki_model]` contracts, pure-TSX
 * `useUiState()` auto-state, combined `State { data, ui }`, and stateless views.
 */
export function emitRoutedUnitViewAndState(
  opts: EmitRoutedUnitOptions,
): EmittedRoutedUnit {
  const {
    moduleName,
    rsPath,
    contract,
    ir,
    modeKind,
    appMsgVariant,
    routeParams,
    hasParams,
    pages,
    col,
  } = opts;
  const localStates = ir.local_states ?? [];

  if (rsPath && !contract) {
    throw new StaticEvalError(
      `Rust module "${rsPath}" must annotate its state struct with #[draki_model] (or remove the .rs file to use pure-TSX useUiState()).`,
    );
  }

  const needsUiAutoModule =
    localStates.length > 0 || irHasLocalActions(ir.root, ir.shortcuts);
  const isCombined = Boolean(contract) && needsUiAutoModule;
  const isAutoState = !contract && needsUiAutoModule;
  const autoMessages = isCombined
    ? new AutoMessageCollector(localStates, "UiMessage")
    : isAutoState
      ? new AutoMessageCollector(localStates)
      : undefined;
  const contractMod = contract
    ? emitContractRustModule(moduleName, contract)
    : undefined;
  const combinedFields =
    isCombined && contractMod
      ? buildCombinedViewFields(moduleName, contractMod)
      : undefined;
  const tentativeMsgPath = combinedFields
    ? `${combinedFields.combinedModName}::Message`
    : isAutoState
      ? `${moduleName}::Message`
      : contractMod?.hasMsg
        ? `${contractMod.msgModName}::${contractMod.messageType}`
        : undefined;

  const anim = analyzeNodeAnimations(ir.root);
  col.recordTransitionConfig(anim);

  if (col.hasAnyShortcuts && !col.hasAnyComboBox && irNodeHasTag(ir.root, "ComboBox")) {
    col.hasAnyComboBox = true;
  }

  const hoistPool = createViewHoistPool(ir.root);
  const unitHasState = Boolean(contract || needsUiAutoModule);
  const unitHasParams = Boolean(hasParams ?? (routeParams && routeParams.length > 0));
  const outlinerSpecs: OutlinerParamSpec[] = [
    ...(unitHasState ? [{ ident: "state", callArg: "state" }] : []),
    ...(unitHasParams ? [{ ident: "params", callArg: "params" }] : []),
    { ident: "router", callArg: "router" },
    { ident: "theme_mode", callArg: "theme_mode" },
    { ident: "anim", callArg: "anim" },
    ...(col.devtools
      ? [
          { ident: "devtools_hub", callArg: "devtools_hub" },
          { ident: "devtools_active", callArg: "devtools_active" },
        ]
      : []),
    ...(col.hasAnyMarkdownSource ? [{ ident: "markdown_cache", callArg: "markdown_cache" }] : []),
  ];
  const outliner =
    estimateIrNodeWeight(ir.root) > OUTLINE_ROOT_THRESHOLD
      ? new IcedViewOutliner(moduleName, outlinerSpecs)
      : undefined;
  const viewCtx = {
    ...(combinedFields ? combinedFields.ctxFields : {}),
    ...(combinedFields
      ? { uiModPath: combinedFields.uiModName }
      : isAutoState
        ? { uiModPath: moduleName }
        : {}),
    ...(contract ? { contract } : {}),
    mode:
      modeKind === "routed_layout"
        ? {
            kind: "routed_layout" as const,
            pages,
            msgPath: tentativeMsgPath,
            appMsgVariant: tentativeMsgPath ? appMsgVariant : undefined,
            ...(contract ? { stateModPath: moduleName } : {}),
          }
        : {
            kind: "routed_page" as const,
            pages,
            msgPath: tentativeMsgPath,
            ...(contract ? { stateModPath: moduleName } : {}),
          },
    svgPool: col.svgPool,
    imagePool: col.imagePool,
    motionCurves: col.motionCurves,
    motionTracks: col.motionTracks,
    lottiePool: col.lottiePool,
    hoistPool,
    outliner,
    autoMessages,
    devtools: col.devtools,
    compactDevtools: col.devtools,
    stylePool: col.stylePool,
    hasAnyShortcuts: col.hasAnyShortcuts,
    trackComboBoxFocus: col.hasAnyShortcuts && col.hasAnyComboBox,
  };
  const body = emitNode(ir.root, viewCtx);
  if (outliner?.needsClosureHelper) {
    col.needsOutlineClosureHelper = true;
  }
  const shortcutCheckBlocks = emitUnitShortcutCheckBlocks(
    ir.shortcuts,
    {
      ...viewCtx,
      hoistPool: undefined,
      outliner: undefined,
      compactDevtools: false,
      stylePool: undefined,
    },
    appMsgVariant,
    "                ",
  );
  const shortcutCheckLines = shortcutCheckBlocks.flat();

  let stateModName = moduleName;
  let stateType = contract?.structName;
  let msgModName = contractMod ? contractMod.msgModName : moduleName;
  let messageType = contractMod?.hasMsg ? contractMod.messageType : undefined;
  const dataHasOnMount = Boolean(contractMod?.hasOnMount);
  const dataHasNewConstructor = Boolean(contract?.hasNewConstructor);
  let hasOnMount = dataHasOnMount;
  let updateParams: string[] = [];
  let updateNeedsPathname = false;
  let uiModName: string | undefined;
  let pluginDispatchVariant: string | undefined;
  let pluginDispatchIdxVariant: string | undefined;
  let pluginDispatchKeyVariant: string | undefined;

  if (isCombined && contract && contractMod && autoMessages && combinedFields) {
    if (rsPath) {
      const rel = toPosixPath(relative(col.outDir, rsPath));
      col.modDecls.push(`#[path = ${JSON.stringify(rel)}]\npub mod ${moduleName};`);
    }
    if (contractMod.code.length > 0) {
      col.modDecls.push(contractMod.code);
    }
    const autoMod = emitAutoStateModule(
      combinedFields.uiModName,
      "UiState",
      "UiMessage",
      autoMessages,
    );
    col.modDecls.push(autoMod.code);
    const combinedMod = emitCombinedStateModule({
      moduleName,
      contract,
      contractMod,
      autoMod,
      uiHasAsyncOps: autoMessages.hasAsyncOps,
      dataHasOnMount,
      dataHasNewConstructor,
      routeParams,
    });
    col.modDecls.push(combinedMod.code);
    stateModName = combinedMod.combinedModName;
    msgModName = combinedMod.combinedModName;
    uiModName = combinedFields.uiModName;
    pluginDispatchVariant = autoMod.pluginDispatchVariant;
    pluginDispatchIdxVariant = autoMod.pluginDispatchIdxVariant;
    pluginDispatchKeyVariant = autoMod.pluginDispatchKeyVariant;
    stateType = "State";
    messageType = combinedMod.hasMsg ? "Message" : undefined;
    hasOnMount = combinedMod.hasOnMount;
    updateParams = autoMod.updateParams;
    updateNeedsPathname = autoMod.updateNeedsPathname;
  } else if (contract) {
    if (rsPath) {
      const rel = toPosixPath(relative(col.outDir, rsPath));
      col.modDecls.push(`#[path = ${JSON.stringify(rel)}]\npub mod ${moduleName};`);
    }
    if (contractMod && contractMod.code.length > 0) {
      col.modDecls.push(contractMod.code);
    }
  } else if (autoMessages) {
    const autoMod = emitAutoStateModule(moduleName, "State", "Message", autoMessages);
    col.modDecls.push(autoMod.code);
    stateType = "State";
    messageType = autoMod.hasMsg ? "Message" : undefined;
    pluginDispatchVariant = autoMod.pluginDispatchVariant;
    pluginDispatchIdxVariant = autoMod.pluginDispatchIdxVariant;
    pluginDispatchKeyVariant = autoMod.pluginDispatchKeyVariant;
    hasOnMount = false;
    updateParams = autoMod.updateParams;
    updateNeedsPathname = autoMod.updateNeedsPathname;
  }

  return {
    body,
    hoistPool,
    outliner,
    autoMessages,
    anim,
    isCombined,
    stateModName,
    stateType,
    msgModName,
    messageType,
    uiModName,
    pluginDispatchVariant,
    pluginDispatchIdxVariant,
    pluginDispatchKeyVariant,
    hasState: Boolean(stateType),
    hasMsg: Boolean(messageType),
    hasOnMount,
    hasNewConstructor: dataHasNewConstructor,
    updateParams,
    updateNeedsPathname,
    shortcutCheckLines,
    shortcutCheckBlocks,
  };
}
