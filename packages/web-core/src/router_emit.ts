import { relative } from "node:path";
import {
  StaticEvalError,
  comparePrefixSpecificity,
  compareRouteSpecificity,
  isCatchAllSegment,
  isFsSegmentPrefix,
  isParamSegment,
  isSegmentPrefix,
  type AppIrTree,
  type DrakiWindowConfig,
  type IrDocument,
  type IrNode,
  type IrValue,
  type PageIrEntry,
  type ParallelSlotEntry,
  type RouteBoundaryEntry,
  type RouteSegment,
  type RustContractSpec,
} from "@draki/core";
import { buildCombinedViewFields, emitCombinedStateModule } from "./combined_emit.ts";
import { emitContractRustModule } from "./contract_emit.ts";
import {
  ViewIdCounter,
  createViewHoistPool,
  emitMotionCurveConstants,
  emitMotionTrackConstants,
  emitOwnedTextChildren,
  emitSvgPoolConstants,
  emitWebNode,
} from "./emit.ts";
import type { ViewHoistPool } from "./emit/hoist.ts";
import {
  AutoMessageCollector,
  emitAutoStateModule,
  emitWebEffectRuntime,
} from "./state_emit.ts";

function toPosixPath(p: string): string {
  return p.replace(/\\/g, "/");
}

function irValueHasLocalAction(val: IrValue): boolean {
  if (val.kind === "local_action" || val.kind === "combined_action") return true;
  if (val.kind === "node") return irHasLocalActions(val.node);
  if (val.kind === "table_spec") {
    return val.columns.some(
      (col) =>
        (col.header_node ? irHasLocalActions(col.header_node) : false) ||
        (col.cell ? irHasLocalActions(col.cell) : false) ||
        (col.static_cells ? col.static_cells.some(irHasLocalActions) : false),
    );
  }
  if (val.kind === "pane_grid_spec") {
    return val.panes.some((pane) => irHasLocalActions(pane.body));
  }
  return false;
}

function irHasLocalActions(node: IrNode): boolean {
  for (const val of Object.values(node.props)) {
    if (irValueHasLocalAction(val)) return true;
  }
  for (const child of node.children) {
    if (child.kind === "node" && irHasLocalActions(child.node)) return true;
  }
  return false;
}

function emitSegmentMatchCondition(segments: RouteSegment[]): {
  cond: string;
  extracts: string[];
} {
  if (segments.length === 0) return { cond: "segments.is_empty()", extracts: [] };

  const last = segments[segments.length - 1]!;
  if (isCatchAllSegment(last)) {
    const prefixLen = segments.length - 1;
    const checks: string[] = [];
    const extracts: string[] = [];
    if (last.kind === "catch_all") {
      checks.push(prefixLen === 0 ? "!segments.is_empty()" : `segments.len() > ${prefixLen}`);
    } else if (prefixLen === 1) {
      checks.push("!segments.is_empty()");
    } else if (prefixLen > 1) {
      checks.push(`segments.len() >= ${prefixLen}`);
    }
    for (let i = 0; i < prefixLen; i++) {
      const seg = segments[i]!;
      if (seg.kind === "static") {
        checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
      } else {
        checks.push(`!segments[${i}].is_empty()`);
        extracts.push(`${seg.name}: segments[${i}].to_string()`);
      }
    }
    const tailSlice = prefixLen === 0 ? "segments" : `segments[${prefixLen}..]`;
    checks.push(`${tailSlice}.iter().all(|s| !s.is_empty())`);
    extracts.push(`${last.name}: ${tailSlice}.join("/")`);
    return { cond: checks.join(" && "), extracts };
  }

  const checks = [`segments.len() == ${segments.length}`];
  const extracts: string[] = [];
  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (seg.kind === "static") {
      checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
    } else {
      checks.push(`!segments[${i}].is_empty()`);
      extracts.push(`${seg.name}: segments[${i}].to_string()`);
    }
  }
  return { cond: checks.join(" && "), extracts };
}

function emitPrefixMatchCondition(segments: RouteSegment[]): {
  cond: string | null;
  paramBindings: string[];
} {
  if (segments.length === 0) return { cond: null, paramBindings: [] };
  const last = segments[segments.length - 1]!;
  const checks: string[] = [];
  const paramBindings: string[] = [];

  if (isCatchAllSegment(last)) {
    const prefixLen = segments.length - 1;
    if (last.kind === "catch_all") {
      checks.push(prefixLen === 0 ? "!segments.is_empty()" : `segments.len() > ${prefixLen}`);
    } else if (prefixLen === 1) {
      checks.push("!segments.is_empty()");
    } else if (prefixLen > 1) {
      checks.push(`segments.len() >= ${prefixLen}`);
    }
    for (let i = 0; i < prefixLen; i++) {
      const seg = segments[i]!;
      if (seg.kind === "static") {
        checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
      } else {
        checks.push(`!segments[${i}].is_empty()`);
        paramBindings.push(`let ${seg.name} = segments[${i}];`);
      }
    }
    const tailSlice = prefixLen === 0 ? "segments" : `segments[${prefixLen}..]`;
    checks.push(`${tailSlice}.iter().all(|s| !s.is_empty())`);
    paramBindings.push(
      `let __draki_${last.name}_owned = ${tailSlice}.join("/");`,
      `let ${last.name} = __draki_${last.name}_owned.as_str();`,
    );
    return { cond: checks.join(" && "), paramBindings };
  }

  checks.push(segments.length === 1 ? "!segments.is_empty()" : `segments.len() >= ${segments.length}`);
  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (seg.kind === "static") {
      checks.push(`segments[${i}] == ${JSON.stringify(seg.name)}`);
    } else {
      checks.push(`!segments[${i}].is_empty()`);
      paramBindings.push(`let ${seg.name} = segments[${i}];`);
    }
  }
  return { cond: checks.join(" && "), paramBindings };
}

function emitRouteToPathnameArm(
  page: Pick<PageIrEntry, "segments" | "variantName" | "params">,
): string {
  if (page.segments.length === 0) {
    return `            Route::${page.variantName} => "/".to_string(),`;
  }
  if (page.params.length === 0) {
    const literalPath = "/" + page.segments.map((s) => s.name).join("/");
    return `            Route::${page.variantName} => ${JSON.stringify(literalPath)}.to_string(),`;
  }
  const last = page.segments[page.segments.length - 1]!;
  const bindings = page.params.join(", ");
  if (isCatchAllSegment(last)) {
    const prefix = page.segments.slice(0, -1);
    const prefixParams = prefix.filter(isParamSegment).map((s) => s.name);
    if (prefix.length === 0) {
      return `            Route::${page.variantName} { ${bindings} } => { let __draki_rest = ${last.name}.trim_matches('/'); if __draki_rest.is_empty() { "/".to_string() } else { format!("/{__draki_rest}") } }`;
    }
    if (prefixParams.length === 0) {
      const prefixLiteral = "/" + prefix.map((s) => s.name).join("/");
      return `            Route::${page.variantName} { ${bindings} } => { let __draki_rest = ${last.name}.trim_matches('/'); if __draki_rest.is_empty() { ${JSON.stringify(prefixLiteral)}.to_string() } else { format!(${JSON.stringify(`${prefixLiteral}/{}`)}, __draki_rest) } }`;
    }
    const prefixFmt = "/" + prefix.map((s) => (s.kind === "static" ? s.name : "{}")).join("/");
    const prefixArgs = prefixParams.join(", ");
    return `            Route::${page.variantName} { ${bindings} } => { let __draki_rest = ${last.name}.trim_matches('/'); if __draki_rest.is_empty() { format!(${JSON.stringify(prefixFmt)}, ${prefixArgs}) } else { format!(${JSON.stringify(`${prefixFmt}/{}`)}, ${prefixArgs}, __draki_rest) } }`;
  }
  const fmt = "/" + page.segments.map((s) => (s.kind === "static" ? s.name : "{}")).join("/");
  return `            Route::${page.variantName} { ${bindings} } => format!(${JSON.stringify(fmt)}, ${bindings}),`;
}

function emitInitialUrl(segments: RouteSegment[]): string {
  const parts: string[] = [];
  for (const s of segments) {
    if (s.kind === "static") parts.push(s.name);
    else if (s.kind === "dynamic" || s.kind === "catch_all") parts.push("default");
  }
  return parts.length === 0 ? "/" : "/" + parts.join("/");
}

function findNearestBoundary(
  page: Pick<PageIrEntry, "segments" | "fsSegments">,
  boundaries: readonly RouteBoundaryEntry[],
): RouteBoundaryEntry | undefined {
  let best: RouteBoundaryEntry | undefined;
  let bestDepth = -1;
  for (const b of boundaries) {
    const matches =
      page.fsSegments && b.fsSegments
        ? isFsSegmentPrefix(b.fsSegments, page.fsSegments)
        : isSegmentPrefix(b.segments, page.segments);
    if (!matches) continue;
    const depth = b.fsSegments ? b.fsSegments.length : b.segments.length;
    if (depth >= bestDepth) {
      bestDepth = depth;
      best = b;
    }
  }
  return best;
}

function formatDynamicStatePattern(
  allParams: readonly string[],
  neededParams: readonly string[],
): string {
  if (neededParams.length === 0) return "{ state, .. }";
  return neededParams.length >= allParams.length
    ? `{ state, ${neededParams.join(", ")} }`
    : `{ state, ${neededParams.join(", ")}, .. }`;
}

function formatUpdateCallArgs(
  updateParams: readonly string[],
  updateNeedsPathname: boolean,
): string {
  const args = ["msg", ...updateParams.map((p) => `${p}.as_str()`)];
  if (updateNeedsPathname) args.push("self.router.pathname()");
  return args.join(", ");
}

interface EmittedUnit {
  body: string;
  hoistPool: ViewHoistPool;
  autoMessages?: AutoMessageCollector;
  isCombined: boolean;
  stateModName: string;
  stateType?: string;
  msgModName: string;
  messageType?: string;
  hasState: boolean;
  hasMsg: boolean;
  hasOnMount: boolean;
  hasNewConstructor: boolean;
  updateParams: string[];
  updateNeedsPathname: boolean;
}

interface Collector {
  outDir: string;
  devtools: boolean;
  svgPool: Map<string, string>;
  motionCurves: Map<string, string>;
  motionTracks: Map<string, string>;
  modDecls: string[];
  paramsStructs: string[];
  routeVariants: string[];
  routeMatchBlocks: string[];
  routeToPathArms: string[];
  appMsgVariants: string[];
  layoutStateFields: string[];
  layoutMountExprs: string[];
  layoutHasState: boolean[];
  boundaryStateFields: string[];
  boundaryMountExprs: string[];
  pageStateVariants: string[];
  fromRouteArms: string[];
  pageMountArms: string[];
  updateArms: string[];
  viewArms: string[];
  titleArms: string[];
  defaultTitleExpr?: string;
  viewFns: string[];
}

function emitUnit(
  opts: {
    moduleName: string;
    rsPath?: string;
    contract?: RustContractSpec;
    ir: IrDocument;
    modeKind: "routed_page" | "routed_layout";
    appMsgVariant: string;
    routeParams?: readonly string[];
    pages: AppIrTree["pages"];
  },
  col: Collector,
): EmittedUnit {
  const { moduleName, rsPath, contract, ir, modeKind, appMsgVariant, routeParams, pages } = opts;
  const localStates = ir.local_states ?? [];

  if (rsPath && !contract) {
    throw new StaticEvalError(
      `Rust module "${rsPath}" must annotate its state struct with #[draki_model].`,
    );
  }

  const needsUiAutoModule = localStates.length > 0 || irHasLocalActions(ir.root);
  const isCombined = Boolean(contract) && needsUiAutoModule;
  const isAutoState = !contract && needsUiAutoModule;
  const autoMessages = isCombined
    ? new AutoMessageCollector(localStates, "UiMessage")
    : isAutoState
      ? new AutoMessageCollector(localStates)
      : undefined;
  const contractMod = contract ? emitContractRustModule(moduleName, contract) : undefined;
  const combinedFields =
    isCombined && contractMod ? buildCombinedViewFields(moduleName, contractMod) : undefined;
  const tentativeMsgPath = combinedFields
    ? `${combinedFields.combinedModName}::Message`
    : isAutoState
      ? `${moduleName}::Message`
      : contractMod?.hasMsg
        ? `${contractMod.msgModName}::${contractMod.messageType}`
        : undefined;

  const hoistPool = createViewHoistPool(ir.root);
  const body = emitWebNode(ir.root, {
    ...(combinedFields ? combinedFields.ctxFields : {}),
    mode: {
      kind: modeKind,
      pages,
      msgPath: tentativeMsgPath,
      appMsgVariant: tentativeMsgPath ? appMsgVariant : undefined,
      ...(contract ? { stateModPath: moduleName } : {}),
    },
    svgPool: col.svgPool,
    motionCurves: col.motionCurves,
    motionTracks: col.motionTracks,
    hoistPool,
    autoMessages,
    idCounter: new ViewIdCounter(),
    devtools: col.devtools,
  });

  let stateModName = moduleName;
  let stateType = contract?.structName;
  let msgModName = contractMod ? contractMod.msgModName : moduleName;
  let messageType = contractMod?.hasMsg ? contractMod.messageType : undefined;
  const dataHasOnMount = Boolean(contractMod?.hasOnMount);
  const dataHasNewConstructor = Boolean(contract?.hasNewConstructor);
  let hasOnMount = dataHasOnMount;
  let updateParams: string[] = [];
  let updateNeedsPathname = false;

  if (isCombined && contract && contractMod && autoMessages && combinedFields) {
    if (rsPath) {
      col.modDecls.push(
        `#[path = ${JSON.stringify(toPosixPath(relative(col.outDir, rsPath)))}]\npub mod ${moduleName};`,
      );
    }
    if (contractMod.code.length > 0) col.modDecls.push(contractMod.code);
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
    stateType = "State";
    messageType = combinedMod.hasMsg ? "Message" : undefined;
    hasOnMount = combinedMod.hasOnMount;
    updateParams = autoMod.updateParams;
    updateNeedsPathname = autoMod.updateNeedsPathname;
  } else if (contract) {
    if (rsPath) {
      col.modDecls.push(
        `#[path = ${JSON.stringify(toPosixPath(relative(col.outDir, rsPath)))}]\npub mod ${moduleName};`,
      );
    }
    if (contractMod && contractMod.code.length > 0) col.modDecls.push(contractMod.code);
  } else if (autoMessages) {
    const autoMod = emitAutoStateModule(moduleName, "State", "Message", autoMessages);
    col.modDecls.push(autoMod.code);
    stateType = "State";
    messageType = autoMod.hasMsg ? "Message" : undefined;
    hasOnMount = false;
    updateParams = autoMod.updateParams;
    updateNeedsPathname = autoMod.updateNeedsPathname;
  }

  return {
    body,
    hoistPool,
    autoMessages,
    isCombined,
    stateModName,
    stateType,
    msgModName,
    messageType,
    hasState: Boolean(stateType),
    hasMsg: Boolean(messageType),
    hasOnMount,
    hasNewConstructor: dataHasNewConstructor,
    updateParams,
    updateNeedsPathname,
  };
}

interface EmittedSlot {
  fieldName: string;
  enumName: string;
  enumDef: string;
  renderFnName: string;
  renderFnDef: string;
}

function emitParallelSlot(
  slot: ParallelSlotEntry,
  tree: AppIrTree,
  col: Collector,
): EmittedSlot {
  const enumName = `${slot.pascalId}SlotState`;
  const renderFnName = `render_slot_${slot.fieldName}`;
  const variants: string[] = [];
  const keyArms: string[] = [];
  const matchBlocks: string[] = [];
  const viewArms: string[] = [];
  const mountArms: string[] = [];

  for (const page of slot.pages) {
    const unit = emitUnit(
      {
        moduleName: page.moduleName,
        rsPath: page.rsPath,
        contract: page.contract,
        ir: page.ir,
        modeKind: "routed_page",
        appMsgVariant: page.appMsgVariant,
        routeParams: page.params,
        pages: tree.pages,
      },
      col,
    );

    const paramsType =
      page.params.length > 0 ? `${slot.pascalId}${page.variantName}Params` : undefined;
    if (paramsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${paramsType}<'a> {`,
          ...page.params.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }
    if (unit.hasMsg) {
      col.appMsgVariants.push(`    ${page.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`);
    }

    if (!unit.hasState && page.params.length === 0) {
      variants.push(`    ${page.variantName},`);
      keyArms.push(
        `            Self::${page.variantName} => ${JSON.stringify(page.variantName)}.to_string(),`,
      );
    } else if (!unit.hasState) {
      const fields = page.params.map((p) => `${p}: String`).join(", ");
      const bindings = page.params.join(", ");
      variants.push(`    ${page.variantName} { ${fields} },`);
      keyArms.push(
        `            Self::${page.variantName} { ${bindings} } => format!(${JSON.stringify(`${page.variantName}:${page.params.map(() => "{}").join("/")}`)}, ${bindings}),`,
      );
    } else if (page.params.length === 0) {
      variants.push(`    ${page.variantName}(${unit.stateModName}::${unit.stateType}),`);
      keyArms.push(
        `            Self::${page.variantName}(_) => ${JSON.stringify(page.variantName)}.to_string(),`,
      );
      if (unit.hasMsg) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${page.appMsgVariant}(msg) => {`,
            `                if let ${enumName}::${page.variantName}(state) = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_web_effect(AppMessage::${page.appMsgVariant})`,
            "                } else {",
            "                    draki_web_core::WebEffect::None",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          mountArms.push(
            `            Self::${page.variantName}(state) => state.on_mount().into_web_effect(AppMessage::${page.appMsgVariant}),`,
          );
        }
      }
    } else {
      const fields = page.params.map((p) => `${p}: String`).join(", ");
      const bindings = page.params.join(", ");
      variants.push(
        `    ${page.variantName} { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`,
      );
      keyArms.push(
        `            Self::${page.variantName} { ${bindings}, .. } => format!(${JSON.stringify(`${page.variantName}:${page.params.map(() => "{}").join("/")}`)}, ${bindings}),`,
      );
      if (unit.hasMsg) {
        const uPat = formatDynamicStatePattern(page.params, unit.updateParams);
        const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${page.appMsgVariant}(msg) => {`,
            `                if let ${enumName}::${page.variantName} ${uPat} = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_web_effect(AppMessage::${page.appMsgVariant})`,
            "                } else {",
            "                    draki_web_core::WebEffect::None",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          const mPat = formatDynamicStatePattern(page.params, []);
          mountArms.push(
            `            Self::${page.variantName} ${mPat} => state.on_mount().into_web_effect(AppMessage::${page.appMsgVariant}),`,
          );
        }
      }
    }

    const { cond, extracts } = emitSegmentMatchCondition(page.segments);
    let constructExpr: string;
    if (!unit.hasState && page.params.length === 0) {
      constructExpr = `Self::${page.variantName}`;
    } else if (!unit.hasState) {
      constructExpr = `Self::${page.variantName} { ${extracts.join(", ")} }`;
    } else if (page.params.length === 0) {
      constructExpr = `Self::${page.variantName}(${unit.stateModName}::${unit.stateType}::default())`;
    } else {
      const initArgs = page.params.map((p) => `${p}.clone()`).join(", ");
      const stateInit = unit.hasNewConstructor
        ? `${unit.stateModName}::${unit.stateType}::new(${initArgs})`
        : `${unit.stateModName}::${unit.stateType}::default()`;
      const bindings = extracts
        .map((ext) => {
          const colon = ext.indexOf(":");
          return `let ${ext.slice(0, colon).trim()} = ${ext.slice(colon + 1).trim()};`;
        })
        .join(" ");
      constructExpr = `{ ${bindings} Self::${page.variantName} { state: ${stateInit}, ${page.params.join(", ")} } }`;
    }
    matchBlocks.push(`        if ${cond} {\n            return ${constructExpr};\n        }`);

    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (paramsType) fnParams.push(`    params: ${paramsType}<'_>,`);
    fnParams.push("    router: &Router,", "    theme_mode: ThemeContext,");
    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${page.viewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );

    const callArgs: string[] = [];
    if (unit.hasState) callArgs.push("state");
    if (paramsType) {
      callArgs.push(
        `${paramsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }`,
      );
    }
    callArgs.push("router", "theme_mode");

    const pat =
      !unit.hasState && page.params.length === 0
        ? `${enumName}::${page.variantName}`
        : !unit.hasState
          ? `${enumName}::${page.variantName} { ${page.params.join(", ")} }`
          : page.params.length === 0
            ? `${enumName}::${page.variantName}(state)`
            : `${enumName}::${page.variantName} { state, ${page.params.join(", ")} }`;
    viewArms.push(`        ${pat} => ${page.viewFnName}(${callArgs.join(", ")}),`);
  }

  let fallbackConstruct = "Self::Default";
  if (slot.fallback) {
    const fb = slot.fallback;
    const unit = emitUnit(
      {
        moduleName: fb.moduleName,
        rsPath: fb.rsPath,
        contract: fb.contract,
        ir: fb.ir,
        modeKind: "routed_page",
        appMsgVariant: fb.appMsgVariant,
        pages: tree.pages,
      },
      col,
    );
    if (unit.hasMsg) {
      col.appMsgVariants.push(`    ${fb.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`);
    }
    if (unit.hasState) {
      variants.push(`    Default(${unit.stateModName}::${unit.stateType}),`);
      keyArms.push(`            Self::Default(_) => "Default".to_string(),`);
      fallbackConstruct = `Self::Default(${unit.stateModName}::${unit.stateType}::default())`;
      if (unit.hasMsg) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          [
            `            AppMessage::${fb.appMsgVariant}(msg) => {`,
            `                if let ${enumName}::Default(state) = &mut self.slots.${slot.fieldName} {`,
            `                    state.update(${uArgs}).into_web_effect(AppMessage::${fb.appMsgVariant})`,
            "                } else {",
            "                    draki_web_core::WebEffect::None",
            "                }",
            "            }",
          ].join("\n"),
        );
        if (unit.hasOnMount) {
          mountArms.push(
            `            Self::Default(state) => state.on_mount().into_web_effect(AppMessage::${fb.appMsgVariant}),`,
          );
        }
      }
    } else {
      variants.push("    Default,");
      keyArms.push(`            Self::Default => "Default".to_string(),`);
    }
    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    fnParams.push("    router: &Router,", "    theme_mode: ThemeContext,");
    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${fb.viewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );
    const pat = unit.hasState ? `${enumName}::Default(state)` : `${enumName}::Default`;
    const callArgs = [...(unit.hasState ? ["state"] : []), "router", "theme_mode"].join(", ");
    viewArms.push(`        ${pat} => ${fb.viewFnName}(${callArgs}),`);
  } else {
    variants.push("    Default,");
    keyArms.push(`            Self::Default => "Default".to_string(),`);
    viewArms.push(`        ${enumName}::Default => draki_web_core::empty(),`);
  }

  const enumDef = [
    "#[derive(Debug)]",
    "#[allow(clippy::large_enum_variant)]",
    `pub enum ${enumName} {`,
    ...variants,
    "}",
    "",
    `impl ${enumName} {`,
    "    fn route_key(&self) -> String {",
    "        match self {",
    ...keyArms,
    "        }",
    "    }",
    "",
    "    #[allow(unused_variables)]",
    "    pub fn from_pathname(pathname: &str) -> Self {",
    "        let trimmed = pathname.trim_matches('/');",
    "        let segments: Vec<&str> = if trimmed.is_empty() { Vec::new() } else { trimmed.split('/').collect() };",
    ...matchBlocks,
    `        ${fallbackConstruct}`,
    "    }",
    "",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(mountArms.length > 0
      ? ["        match self {", ...mountArms, "            _ => draki_web_core::WebEffect::None,", "        }"]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "",
    "    pub fn sync_for_pathname(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    "        let next = Self::from_pathname(pathname);",
    "        if self.route_key() != next.route_key() {",
    "            *self = next;",
    "            self.on_mount(pathname)",
    "        } else {",
    "            draki_web_core::WebEffect::None",
    "        }",
    "    }",
    "}",
  ].join("\n");

  const renderFnDef = [
    "#[allow(unused_variables)]",
    `fn ${renderFnName}(slot: &${enumName}, router: &Router, theme_mode: ThemeContext) -> draki_web_core::WebNode<AppMessage> {`,
    "    match slot {",
    ...viewArms,
    "    }",
    "}",
  ].join("\n");

  return { fieldName: slot.fieldName, enumName, enumDef, renderFnName, renderFnDef };
}

export interface WebEmitConfig {
  defaultTheme?: "light" | "dark" | "system";
  window?: DrakiWindowConfig;
  mountSelector?: string;
  useHashRouting?: boolean;
  syncBrowserHistory?: boolean;
  syncSystemTheme?: boolean;
  devtools?: boolean;
}

/** Generates a complete, compiling `draki-web-core` Rust application module (`mod.rs`). */
export function generateWebAppRs(
  tree: AppIrTree,
  outDir: string,
  config: WebEmitConfig = {},
): string {
  const defaultTheme = config.defaultTheme ?? "dark";
  const windowTitle = config.window?.title;
  const mountSelector = config.mountSelector ?? "#draki-app";
  const useHashRouting = config.useHashRouting ?? false;
  const syncBrowserHistory = config.syncBrowserHistory ?? true;
  const syncSystemTheme = config.syncSystemTheme ?? true;

  if (tree.pages.length === 0) {
    throw new StaticEvalError(`Cannot generate Web app from an AppIrTree with no pages.`);
  }

  const col: Collector = {
    outDir,
    devtools: Boolean(config.devtools),
    svgPool: new Map(),
    motionCurves: new Map(),
    motionTracks: new Map(),
    modDecls: [],
    paramsStructs: [],
    routeVariants: [],
    routeMatchBlocks: [],
    routeToPathArms: [],
    appMsgVariants: [],
    layoutStateFields: [],
    layoutMountExprs: [],
    layoutHasState: [],
    boundaryStateFields: [],
    boundaryMountExprs: [],
    pageStateVariants: [],
    fromRouteArms: [],
    pageMountArms: [],
    updateArms: [],
    viewArms: [],
    titleArms: [],
    viewFns: [],
  };

  const slotMeta = tree.parallelSlots.map((slot) => emitParallelSlot(slot, tree, col));

  for (const layout of tree.layouts) {
    const unit = emitUnit(
      {
        moduleName: layout.moduleName,
        rsPath: layout.rsPath,
        contract: layout.contract,
        ir: layout.ir,
        modeKind: "routed_layout",
        appMsgVariant: layout.appMsgVariant,
        pages: tree.pages,
      },
      col,
    );
    const layoutParamsType =
      layout.params.length > 0 ? `${layout.appMsgVariant}Params` : undefined;
    if (layoutParamsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${layoutParamsType}<'a> {`,
          ...layout.params.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }
    col.layoutHasState.push(unit.hasState);
    if (unit.hasState) {
      col.layoutStateFields.push(
        `    pub ${layout.fieldName}: ${unit.stateModName}::${unit.stateType},`,
      );
    }

    const isTrueRootLayout = layout.fsSegments
      ? layout.fsSegments.length === 0
      : layout.segments.length === 0;
    if (isTrueRootLayout && layout.ir.window_title && layout.ir.window_title.length > 0) {
      const layoutRecv = `self.layouts.${layout.fieldName}`;
      const titleRaw = emitOwnedTextChildren(layout.ir.window_title, "Text", {
        ...(unit.isCombined
          ? { dataReceiver: `${layoutRecv}.data`, uiReceiver: `${layoutRecv}.ui` }
          : { dataReceiver: layoutRecv, uiReceiver: layoutRecv }),
        mode: { kind: "routed_layout", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      col.defaultTitleExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
    }

    if (unit.updateParams.length > 0) {
      throw new StaticEvalError(
        `Layout "${layout.tsxPath}" cannot bind route params (${unit.updateParams.join(", ")}) inside stateful effects on Web; pass params inside page.tsx or read params directly in JSX.`,
      );
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${layout.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
      if (unit.hasState) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          `            AppMessage::${layout.appMsgVariant}(msg) => self.layouts.${layout.fieldName}.update(${uArgs}).into_web_effect(AppMessage::${layout.appMsgVariant}),`,
        );
        if (unit.hasOnMount) {
          col.layoutMountExprs.push(
            `self.${layout.fieldName}.on_mount().into_web_effect(AppMessage::${layout.appMsgVariant})`,
          );
        }
      } else {
        col.updateArms.push(
          `            AppMessage::${layout.appMsgVariant}(_) => draki_web_core::WebEffect::None,`,
        );
      }
    }

    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (layoutParamsType) fnParams.push(`    params: ${layoutParamsType}<'_>,`);
    fnParams.push(
      "    router: &Router,",
      "    theme_mode: ThemeContext,",
      "    children: draki_web_core::WebNode<AppMessage>,",
      ...layout.slotNames.map(
        (slotName) => `    ${slotName}: draki_web_core::WebNode<AppMessage>,`,
      ),
    );

    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${layout.viewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );
  }

  interface EmittedWebBoundaryMeta {
    entry: RouteBoundaryEntry;
    hasState: boolean;
    paramsType?: string;
  }

  const emitWebBoundaryUnit = (entry: RouteBoundaryEntry): EmittedWebBoundaryMeta => {
    if (entry.contract?.hasNewConstructor) {
      throw new StaticEvalError(
        `Route boundary contract "${entry.rsPath}" cannot define a parameterized constructor new(...); boundary states must implement Default.`,
      );
    }
    const unit = emitUnit(
      {
        moduleName: entry.moduleName,
        rsPath: entry.rsPath,
        contract: entry.contract,
        ir: entry.ir,
        modeKind: "routed_page",
        appMsgVariant: entry.appMsgVariant,
        routeParams: entry.params,
        pages: tree.pages,
      },
      col,
    );
    if (unit.updateParams.length > 0) {
      throw new StaticEvalError(
        `Route boundary "${entry.tsxPath}" cannot bind route params (${unit.updateParams.join(", ")}) inside stateful effects; move parameterized stateful effects into page.tsx or read params directly in JSX.`,
      );
    }
    const paramsType = entry.params.length > 0 ? `${entry.appMsgVariant}Params` : undefined;
    if (paramsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${paramsType}<'a> {`,
          ...entry.params.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }
    if (unit.hasState) {
      col.boundaryStateFields.push(
        `    pub ${entry.fieldName}: ${unit.stateModName}::${unit.stateType},`,
      );
    }
    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${entry.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
      if (unit.hasState) {
        const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
        col.updateArms.push(
          `            AppMessage::${entry.appMsgVariant}(msg) => self.boundaries.${entry.fieldName}.update(${uArgs}).into_web_effect(AppMessage::${entry.appMsgVariant}),`,
        );
        if (unit.hasOnMount) {
          col.boundaryMountExprs.push(
            `self.${entry.fieldName}.on_mount().into_web_effect(AppMessage::${entry.appMsgVariant})`,
          );
        }
      } else {
        col.updateArms.push(
          `            AppMessage::${entry.appMsgVariant}(_) => draki_web_core::WebEffect::None,`,
        );
      }
    }
    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (paramsType) fnParams.push(`    params: ${paramsType}<'_>,`);
    fnParams.push("    router: &Router,", "    theme_mode: ThemeContext,");
    col.viewFns.push(
      [
        "#[allow(dead_code, unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${entry.viewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );
    return { entry, hasState: unit.hasState, paramsType };
  };

  const emitWebBoundaryCall = (
    meta: EmittedWebBoundaryMeta,
    paramRefMode: "owned" | "borrowed",
  ): string => {
    const args: string[] = [];
    if (meta.hasState) args.push(`&boundaries.${meta.entry.fieldName}`);
    if (meta.paramsType) {
      const fields = meta.entry.params
        .map((p) => (paramRefMode === "owned" ? `${p}: ${p}.as_str()` : p))
        .join(", ");
      args.push(`${meta.paramsType} { ${fields} }`);
    }
    args.push("router", "theme_ctx");
    return `${meta.entry.viewFnName}(${args.join(", ")})`;
  };

  const wrapWebInLayouts = (
    innerExpr: string,
    layoutIndices: readonly number[],
    paramRefMode: "owned" | "borrowed",
  ): string => {
    if (layoutIndices.length === 0) return innerExpr;
    const stmts: string[] = [`let __el = ${innerExpr};`];
    for (let i = layoutIndices.length - 1; i >= 0; i--) {
      const layoutIdx = layoutIndices[i]!;
      const layout = tree.layouts[layoutIdx]!;
      const slotVars: string[] = [];
      for (const slotIdx of layout.parallelSlotIndices) {
        const sm = slotMeta[slotIdx]!;
        const sv = `__slot_${slotIdx}`;
        stmts.push(`let ${sv} = ${sm.renderFnName}(&slots.${sm.fieldName}, router, theme_ctx);`);
        slotVars.push(sv);
      }
      const callArgs: string[] = [];
      if (col.layoutHasState[layoutIdx]) callArgs.push(`&layouts.${layout.fieldName}`);
      if (layout.params.length > 0) {
        const fields = layout.params
          .map((p) => (paramRefMode === "owned" ? `${p}: ${p}.as_str()` : p))
          .join(", ");
        callArgs.push(`${layout.appMsgVariant}Params { ${fields} }`);
      }
      callArgs.push("router", "theme_ctx", "__el", ...slotVars);
      const callExpr = `${layout.viewFnName}(${callArgs.join(", ")})`;
      stmts.push(i === 0 ? callExpr : `let __el = ${callExpr};`);
    }
    return `{ ${stmts.join(" ")} }`;
  };

  const notFoundMetas = (tree.notFoundEntries ?? []).map(emitWebBoundaryUnit);
  const loadingByEntry = new Map<RouteBoundaryEntry, EmittedWebBoundaryMeta>();
  for (const entry of tree.loadingEntries ?? []) {
    loadingByEntry.set(entry, emitWebBoundaryUnit(entry));
  }
  const errorByEntry = new Map<RouteBoundaryEntry, EmittedWebBoundaryMeta>();
  for (const entry of tree.errorEntries ?? []) {
    errorByEntry.set(entry, emitWebBoundaryUnit(entry));
  }

  const sortedNotFounds = [...notFoundMetas].sort((a, b) => {
    const specDiff = comparePrefixSpecificity(a.entry.segments, b.entry.segments);
    if (specDiff !== 0) return specDiff;
    const aFsLen = a.entry.fsSegments ? a.entry.fsSegments.length : a.entry.segments.length;
    const bFsLen = b.entry.fsSegments ? b.entry.fsSegments.length : b.entry.segments.length;
    return aFsLen - bFsLen;
  });
  const scopedNotFounds = sortedNotFounds.filter((m) => m.entry.segments.length > 0);
  const rootNotFound = sortedNotFounds.find((m) => m.entry.segments.length === 0);

  const notFoundRenderBody: string[] = [];
  if (scopedNotFounds.length > 0) {
    notFoundRenderBody.push(
      "        let trimmed = router.pathname().trim_matches('/');",
      "        let segments: Vec<&str> = if trimmed.is_empty() { Vec::new() } else { trimmed.split('/').collect() };",
    );
    for (const meta of scopedNotFounds) {
      const { cond, paramBindings } = emitPrefixMatchCondition(meta.entry.segments);
      const wrapped = wrapWebInLayouts(
        emitWebBoundaryCall(meta, "borrowed"),
        meta.entry.layoutIndices,
        "borrowed",
      );
      if (cond) {
        notFoundRenderBody.push(`        if ${cond} {`);
        for (const b of paramBindings) notFoundRenderBody.push(`            ${b}`);
        notFoundRenderBody.push(`            return ${wrapped};`);
        notFoundRenderBody.push("        }");
      } else {
        for (const b of paramBindings) notFoundRenderBody.push(`        ${b}`);
        notFoundRenderBody.push(`        return ${wrapped};`);
      }
    }
  }
  if (rootNotFound) {
    const wrapped = wrapWebInLayouts(
      emitWebBoundaryCall(rootNotFound, "borrowed"),
      rootNotFound.entry.layoutIndices,
      "borrowed",
    );
    notFoundRenderBody.push(`        ${wrapped}`);
  } else {
    const builtIn404 =
      'draki_web_core::container(draki_web_core::column(vec![draki_web_core::text("404 — Page Not Found").style(draki_web_core::WebStyle::new().font_size(24.0_f32).font_weight(700u16)), draki_web_core::text(format!("No route matches \\"{}\\"", router.pathname()))]).style(draki_web_core::WebStyle::new().gap(8.0_f32))).style(draki_web_core::WebStyle::new().padding(draki_web_core::WebSpacing::all(24.0_f32)))';
    const rootLayoutIdx = tree.layouts.findIndex((l) =>
      l.fsSegments ? l.fsSegments.length === 0 : l.segments.length === 0,
    );
    notFoundRenderBody.push(
      `        ${rootLayoutIdx >= 0 ? wrapWebInLayouts(builtIn404, [rootLayoutIdx], "borrowed") : builtIn404}`,
    );
  }

  const pagesForMatching = [...tree.pages].sort((a, b) =>
    compareRouteSpecificity(a.segments, b.segments),
  );
  for (const page of pagesForMatching) {
    const { cond, extracts } = emitSegmentMatchCondition(page.segments);
    const ctor =
      page.params.length === 0
        ? `Route::${page.variantName}`
        : `Route::${page.variantName} { ${extracts.join(", ")} }`;
    col.routeMatchBlocks.push(`        if ${cond} {\n            return Some(${ctor});\n        }`);
  }

  for (const page of tree.pages) {
    const unit = emitUnit(
      {
        moduleName: page.moduleName,
        rsPath: page.rsPath,
        contract: page.contract,
        ir: page.ir,
        modeKind: "routed_page",
        appMsgVariant: page.appMsgVariant,
        routeParams: page.params,
        pages: tree.pages,
      },
      col,
    );

    const pageParamsType = page.params.length > 0 ? `${page.variantName}Params` : undefined;
    if (pageParamsType) {
      col.paramsStructs.push(
        [
          "#[derive(Debug, Clone, Copy)]",
          "#[allow(dead_code)]",
          `pub struct ${pageParamsType}<'a> {`,
          ...page.params.map((p) => `    pub ${p}: &'a str,`),
          "}",
        ].join("\n"),
      );
    }

    col.routeToPathArms.push(emitRouteToPathnameArm(page));

    if (page.params.length === 0) {
      col.routeVariants.push(`    ${page.variantName},`);
      if (unit.hasState) {
        col.pageStateVariants.push(
          `    ${page.variantName}(${unit.stateModName}::${unit.stateType}),`,
        );
        col.fromRouteArms.push(
          `            Route::${page.variantName} => Self::${page.variantName}(${unit.stateModName}::${unit.stateType}::default()),`,
        );
        if (unit.hasMsg) {
          const uArgs = formatUpdateCallArgs([], unit.updateNeedsPathname);
          const bodyLines =
            tree.pages.length === 1
              ? [
                  `                let PageState::${page.variantName}(state) = &mut self.page;`,
                  `                state.update(${uArgs}).into_web_effect(AppMessage::${page.appMsgVariant})`,
                ]
              : [
                  `                if let PageState::${page.variantName}(state) = &mut self.page {`,
                  `                    state.update(${uArgs}).into_web_effect(AppMessage::${page.appMsgVariant})`,
                  "                } else {",
                  "                    draki_web_core::WebEffect::None",
                  "                }",
                ];
          col.updateArms.push(
            [`            AppMessage::${page.appMsgVariant}(msg) => {`, ...bodyLines, "            }"].join(
              "\n",
            ),
          );
          if (unit.hasOnMount) {
            col.pageMountArms.push(
              `            Self::${page.variantName}(state) => state.on_mount().into_web_effect(AppMessage::${page.appMsgVariant}),`,
            );
          }
        }
      } else {
        col.pageStateVariants.push(`    ${page.variantName},`);
        col.fromRouteArms.push(`            Route::${page.variantName} => Self::${page.variantName},`);
      }
    } else {
      const fields = page.params.map((p) => `${p}: String`).join(", ");
      const bindings = page.params.join(", ");
      const clones = page.params.map((p) => `${p}.clone()`).join(", ");
      const paramAssigns = page.params.map((p) => `${p}: ${p}.clone()`).join(", ");

      col.routeVariants.push(`    ${page.variantName} { ${fields} },`);
      if (unit.hasState) {
        const stateInit = unit.hasNewConstructor
          ? `${unit.stateModName}::${unit.stateType}::new(${clones})`
          : `${unit.stateModName}::${unit.stateType}::default()`;
        col.pageStateVariants.push(
          `    ${page.variantName} { state: ${unit.stateModName}::${unit.stateType}, ${fields} },`,
        );
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${bindings} } => Self::${page.variantName} { state: ${stateInit}, ${paramAssigns} },`,
        );
        if (unit.hasMsg) {
          const uPat = formatDynamicStatePattern(page.params, unit.updateParams);
          const uArgs = formatUpdateCallArgs(unit.updateParams, unit.updateNeedsPathname);
          const bodyLines =
            tree.pages.length === 1
              ? [
                  `                let PageState::${page.variantName} ${uPat} = &mut self.page;`,
                  `                state.update(${uArgs}).into_web_effect(AppMessage::${page.appMsgVariant})`,
                ]
              : [
                  `                if let PageState::${page.variantName} ${uPat} = &mut self.page {`,
                  `                    state.update(${uArgs}).into_web_effect(AppMessage::${page.appMsgVariant})`,
                  "                } else {",
                  "                    draki_web_core::WebEffect::None",
                  "                }",
                ];
          col.updateArms.push(
            [`            AppMessage::${page.appMsgVariant}(msg) => {`, ...bodyLines, "            }"].join(
              "\n",
            ),
          );
          if (unit.hasOnMount) {
            const mPat = formatDynamicStatePattern(page.params, []);
            col.pageMountArms.push(
              `            Self::${page.variantName} ${mPat} => state.on_mount().into_web_effect(AppMessage::${page.appMsgVariant}),`,
            );
          }
        }
      } else {
        col.pageStateVariants.push(`    ${page.variantName} { ${fields} },`);
        col.fromRouteArms.push(
          `            Route::${page.variantName} { ${bindings} } => Self::${page.variantName} { ${paramAssigns} },`,
        );
      }
    }

    if (unit.hasMsg) {
      col.appMsgVariants.push(
        `    ${page.appMsgVariant}(${unit.msgModName}::${unit.messageType}),`,
      );
    }

    const fnParams: string[] = [];
    if (unit.hasState) fnParams.push(`    state: &${unit.stateModName}::${unit.stateType},`);
    if (pageParamsType) fnParams.push(`    params: ${pageParamsType}<'_>,`);
    fnParams.push("    router: &Router,", "    theme_mode: ThemeContext,");

    col.viewFns.push(
      [
        "#[allow(unused_variables, clippy::needless_borrows_for_generic_args, clippy::unnecessary_cast)]",
        `fn ${page.viewFnName}(`,
        ...fnParams,
        ") -> draki_web_core::WebNode<AppMessage> {",
        ...unit.hoistPool.emitLetStatements("    "),
        `    ${unit.body}`,
        "}",
      ].join("\n"),
    );

    const pageCallArgs: string[] = [];
    if (unit.hasState) pageCallArgs.push("state");
    if (pageParamsType) {
      pageCallArgs.push(
        `${pageParamsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }`,
      );
    }
    pageCallArgs.push("router", "theme_ctx");
    let innerExpr = `${page.viewFnName}(${pageCallArgs.join(", ")})`;

    const nearestError = findNearestBoundary(page, tree.errorEntries ?? []);
    const nearestLoading = findNearestBoundary(page, tree.loadingEntries ?? []);
    const errMeta = nearestError ? errorByEntry.get(nearestError) : undefined;
    const loadMeta = nearestLoading ? loadingByEntry.get(nearestLoading) : undefined;
    if (errMeta && loadMeta) {
      innerExpr = `if router.error().is_some() { ${emitWebBoundaryCall(errMeta, "owned")} } else if router.is_loading() { ${emitWebBoundaryCall(loadMeta, "owned")} } else { ${innerExpr} }`;
    } else if (errMeta) {
      innerExpr = `if router.error().is_some() { ${emitWebBoundaryCall(errMeta, "owned")} } else { ${innerExpr} }`;
    } else if (loadMeta) {
      innerExpr = `if router.is_loading() { ${emitWebBoundaryCall(loadMeta, "owned")} } else { ${innerExpr} }`;
    }

    const wrapExpr = wrapWebInLayouts(innerExpr, page.layoutIndices, "owned");

    const pat =
      !unit.hasState && page.params.length === 0
        ? `PageState::${page.variantName}`
        : !unit.hasState
          ? `PageState::${page.variantName} { ${page.params.join(", ")} }`
          : page.params.length === 0
            ? `PageState::${page.variantName}(state)`
            : `PageState::${page.variantName} { state, ${page.params.join(", ")} }`;
    col.viewArms.push(`            ${pat} => ${wrapExpr},`);

    if (page.ir.window_title && page.ir.window_title.length > 0) {
      const titleRaw = emitOwnedTextChildren(page.ir.window_title, "Text", {
        ...(unit.isCombined ? { dataReceiver: "state.data", uiReceiver: "state.ui" } : {}),
        mode: { kind: "routed_page", pages: tree.pages },
        autoMessages: unit.autoMessages,
      });
      const titleStrExpr = titleRaw.startsWith("format!(") ? titleRaw : `(${titleRaw}).to_string()`;
      const paramBind = pageParamsType
        ? `let params = ${pageParamsType} { ${page.params.map((p) => `${p}: ${p}.as_str()`).join(", ")} }; `
        : "";
      col.titleArms.push(`            ${pat} => { ${paramBind}${titleStrExpr} }`);
    }
  }

  const initialPage = tree.pages[0]!;
  const initialUrl = emitInitialUrl(initialPage.segments);
  const initialFallbackRoute =
    initialPage.params.length === 0
      ? `Route::${initialPage.variantName}`
      : `Route::${initialPage.variantName} { ${initialPage.params.map((p) => `${p}: String::new()`).join(", ")} }`;

  const initThemePref =
    defaultTheme === "light"
      ? "ThemePreference::Light"
      : defaultTheme === "system"
        ? "ThemePreference::System"
        : "ThemePreference::Dark";
  const initThemeMode = defaultTheme === "light" ? "ThemeMode::Light" : "ThemeMode::Dark";

  const hasExhaustiveTitleArms = col.titleArms.length === tree.pages.length;
  const defaultTitleExpr =
    windowTitle !== undefined
      ? `${JSON.stringify(windowTitle)}.to_string()`
      : (col.defaultTitleExpr ?? '"Draki Web App".to_string()');

  const slotStateFields = slotMeta.map((s) => `    pub ${s.fieldName}: ${s.enumName},`);
  const slotInitFields = slotMeta.map(
    (s) => `            ${s.fieldName}: ${s.enumName}::from_pathname(pathname),`,
  );
  const slotMountExprs = slotMeta.map((s) => `self.${s.fieldName}.on_mount(pathname)`);
  const slotSyncExprs = slotMeta.map((s) => `self.${s.fieldName}.sync_for_pathname(pathname)`);

  const svgConsts = emitSvgPoolConstants(col.svgPool);
  const motionCurveConsts = emitMotionCurveConstants(col.motionCurves);
  const motionTrackConsts = emitMotionTrackConstants(col.motionTracks);
  const assetConsts = [...svgConsts, ...motionCurveConsts, ...motionTrackConsts];

  return [
    "// @generated by @draki/web-core (Web / DOM / WASM) — DO NOT EDIT.",
    "",
    "#[allow(unused_imports)]",
    "pub use draki_web_core::draki_runtime::{",
    "    AppCommand, AppHandle, AppLifecycle, BootContext, DEFAULT_MAX_REDIRECT_HOPS, DrakiPlugin,",
    "    DrakiRoute, DummySystemEventListener, GuardDecision, HostWindowConfig, Location,",
    "    NavigationResult, PluginError, PluginEvent, RouteEvent, RouteGuard, Router, RouterMessage,",
    "    SystemEvent, SystemEventListener, TargetPlatform, ThemeContext, ThemeMessage, ThemeMode,",
    "    ThemePreference, WindowCommand, WindowHandleRef,",
    "};",
    "#[allow(unused_imports)]",
    "pub use draki_web_core::{",
    "    DEFAULT_WEB_EVENT_CAPACITY, DummyWebEventListener, WEB_ENGINE_NAME, WebApp, WebAppBuilder,",
    "    WebAppConfig, WebApplication, WebController, WebEffect, WebError, WebEvent, WebEventListener,",
    "    WebNode, WebTestDriver,",
    "};",
    "",
    ...emitWebEffectRuntime(),
    ...(assetConsts.length > 0 ? ["", ...assetConsts] : []),
    "",
    ...col.modDecls,
    "",
    ...col.paramsStructs,
    "",
    "#[derive(Debug, Clone, PartialEq, Eq)]",
    "pub enum Route {",
    ...col.routeVariants,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl Route {",
    "    pub fn match_pathname(pathname: &str) -> Option<Self> {",
    "        let trimmed = pathname.trim_matches('/');",
    "        let segments: Vec<&str> = if trimmed.is_empty() { Vec::new() } else { trimmed.split('/').collect() };",
    ...col.routeMatchBlocks,
    "        None",
    "    }",
    "",
    "    pub fn to_pathname(&self) -> String {",
    "        match self {",
    ...col.routeToPathArms,
    "        }",
    "    }",
    "}",
    "",
    "impl DrakiRoute for Route {",
    "    fn match_pathname(pathname: &str) -> Option<Self> {",
    "        Self::match_pathname(pathname)",
    "    }",
    "    fn to_pathname(&self) -> String {",
    "        Self::to_pathname(self)",
    "    }",
    "}",
    "",
    "#[derive(Debug, Clone)]",
    "#[allow(dead_code, clippy::large_enum_variant)]",
    "pub enum AppMessage {",
    "    Router(RouterMessage),",
    "    Theme(ThemeMessage),",
    "    HostCommand(AppCommand),",
    "    Noop,",
    ...col.appMsgVariants,
    "}",
    "",
    "#[derive(Debug, Default)]",
    "pub struct LayoutStates {",
    ...col.layoutStateFields,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl LayoutStates {",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(col.layoutMountExprs.length > 0
      ? [`        draki_web_core::WebEffect::Batch(vec![${col.layoutMountExprs.join(", ")}])`]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "}",
    "",
    "#[derive(Debug, Default)]",
    "pub struct BoundaryStates {",
    ...col.boundaryStateFields,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl BoundaryStates {",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(col.boundaryMountExprs.length > 0
      ? [`        draki_web_core::WebEffect::Batch(vec![${col.boundaryMountExprs.join(", ")}])`]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "}",
    "",
    ...slotMeta.map((s) => s.enumDef),
    "",
    "#[derive(Debug)]",
    "pub struct ParallelSlotStates {",
    ...slotStateFields,
    "}",
    "",
    "#[allow(unused_variables, dead_code)]",
    "impl ParallelSlotStates {",
    "    #[allow(unused_variables)]",
    "    pub fn from_pathname(pathname: &str) -> Self {",
    "        Self {",
    ...slotInitFields,
    "        }",
    "    }",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(slotMountExprs.length > 0
      ? [`        draki_web_core::WebEffect::Batch(vec![${slotMountExprs.join(", ")}])`]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "    pub fn sync_for_pathname(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(slotSyncExprs.length > 0
      ? [`        draki_web_core::WebEffect::Batch(vec![${slotSyncExprs.join(", ")}])`]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "}",
    "",
    "#[derive(Debug)]",
    "#[allow(clippy::large_enum_variant)]",
    "pub enum PageState {",
    ...col.pageStateVariants,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl PageState {",
    "    pub fn from_route(route: &Route) -> Self {",
    "        match route {",
    ...col.fromRouteArms,
    "        }",
    "    }",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> draki_web_core::WebEffect<AppMessage> {",
    ...(col.pageMountArms.length > 0
      ? ["        match self {", ...col.pageMountArms, "            _ => draki_web_core::WebEffect::None,", "        }"]
      : ["        draki_web_core::WebEffect::None"]),
    "    }",
    "}",
    "",
    "/// Headless-testable Web application state (router, theme, layouts, boundaries, slots, active page).",
    "#[derive(Debug)]",
    "pub struct AppState {",
    "    pub router: Router,",
    "    pub theme_pref: ThemePreference,",
    "    pub theme_mode: ThemeMode,",
    "    pub layouts: LayoutStates,",
    "    pub boundaries: BoundaryStates,",
    "    pub slots: ParallelSlotStates,",
    "    pub page: PageState,",
    "}",
    "",
    "impl Default for AppState {",
    "    fn default() -> Self {",
    "        Self::new().0",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "impl AppState {",
    "    pub fn new() -> (Self, draki_web_core::WebEffect<AppMessage>) {",
    `        Self::new_with_url(${JSON.stringify(initialUrl)})`,
    "    }",
    "",
    "    pub fn new_with_url(url: &str) -> (Self, draki_web_core::WebEffect<AppMessage>) {",
    "        let router = Router::new(Location::parse(url));",
    `        let initial_route = router.current_route::<Route>().unwrap_or(${initialFallbackRoute});`,
    "        let pathname = router.pathname().to_string();",
    "        let mut layouts = LayoutStates::default();",
    "        let mut boundaries = BoundaryStates::default();",
    "        let mut slots = ParallelSlotStates::from_pathname(&pathname);",
    "        let mut page = PageState::from_route(&initial_route);",
    "        let effect = draki_web_core::WebEffect::Batch(vec![",
    "            layouts.on_mount(&pathname),",
    "            boundaries.on_mount(&pathname),",
    "            slots.on_mount(&pathname),",
    "            page.on_mount(&pathname),",
    "        ]);",
    "        let state = Self {",
    "            router,",
    `            theme_pref: ${initThemePref},`,
    `            theme_mode: ${initThemeMode},`,
    "            layouts,",
    "            boundaries,",
    "            slots,",
    "            page,",
    "        };",
    "        (state, effect)",
    "    }",
    "",
    "    pub fn add_guard(&mut self, guard: std::sync::Arc<dyn RouteGuard>) {",
    "        self.router.add_guard(guard);",
    "    }",
    "",
    "    pub fn theme_context(&self) -> ThemeContext {",
    "        ThemeContext {",
    "            mode: self.theme_mode,",
    "            preference: self.theme_pref,",
    "        }",
    "    }",
    "",
    "    #[allow(unused_variables)]",
    "    pub fn title(&self) -> String {",
    "        let router = &self.router;",
    "        let theme_mode = self.theme_context();",
    ...(col.titleArms.length > 0
      ? [
          "        if router.current_route::<Route>().is_none() {",
          `            return ${defaultTitleExpr};`,
          "        }",
          "        match &self.page {",
          ...col.titleArms,
          ...(hasExhaustiveTitleArms ? [] : [`            _ => ${defaultTitleExpr},`]),
          "        }",
        ]
      : [`        ${defaultTitleExpr}`]),
    "    }",
    "",
    "    fn sync_route(&mut self) -> draki_web_core::WebEffect<AppMessage> {",
    "        let pathname = self.router.pathname().to_string();",
    "        let slot_fx = self.slots.sync_for_pathname(&pathname);",
    "        let page_fx = if let Some(route) = self.router.current_route::<Route>() {",
    "            self.page = PageState::from_route(&route);",
    "            self.page.on_mount(&pathname)",
    "        } else {",
    "            draki_web_core::WebEffect::None",
    "        };",
    "        draki_web_core::WebEffect::Batch(vec![slot_fx, page_fx])",
    "    }",
    "",
    "    /// Applies a message to pure state and returns any deferred Web effect.",
    "    #[allow(clippy::unit_arg)]",
    "    pub fn apply(&mut self, msg: AppMessage) -> draki_web_core::WebEffect<AppMessage> {",
    "        match msg {",
    "            AppMessage::Router(router_msg) => {",
    "                let prev_pathname = self.router.pathname().to_string();",
    "                let changed = match router_msg {",
    "                    RouterMessage::Push(loc) => self.router.navigate_checked(loc).did_navigate(),",
    "                    RouterMessage::Replace(loc) => self.router.replace_checked(loc).did_navigate(),",
    "                    RouterMessage::Back => self.router.back_checked().did_navigate(),",
    "                    RouterMessage::Forward => self.router.forward_checked().did_navigate(),",
    "                    RouterMessage::Jump(index) => self.router.jump_to_checked(index).did_navigate(),",
    "                    RouterMessage::SetLoading(loading) => {",
    "                        self.router.set_loading(loading);",
    "                        false",
    "                    }",
    "                    RouterMessage::SetError(err) => {",
    "                        self.router.set_error(err);",
    "                        false",
    "                    }",
    "                    RouterMessage::ClearError => {",
    "                        self.router.clear_error();",
    "                        false",
    "                    }",
    "                };",
    "                if changed && self.router.pathname() != prev_pathname { self.sync_route() } else { draki_web_core::WebEffect::None }",
    "            }",
    "            AppMessage::Theme(theme_msg) => {",
    "                match theme_msg {",
    "                    ThemeMessage::Toggle => {",
    "                        self.theme_mode.toggle();",
    "                        self.theme_pref = if self.theme_mode.is_dark() { ThemePreference::Dark } else { ThemePreference::Light };",
    "                    }",
    "                    ThemeMessage::SetLight => {",
    "                        self.theme_pref = ThemePreference::Light;",
    "                        self.theme_mode = ThemeMode::Light;",
    "                    }",
    "                    ThemeMessage::SetDark => {",
    "                        self.theme_pref = ThemePreference::Dark;",
    "                        self.theme_mode = ThemeMode::Dark;",
    "                    }",
    "                    ThemeMessage::SetSystem => {",
    "                        self.theme_pref = ThemePreference::System;",
    "                    }",
    "                }",
    "                draki_web_core::WebEffect::None",
    "            }",
    "            AppMessage::HostCommand(cmd) => match cmd {",
    "                AppCommand::Navigate(loc) => self.apply(AppMessage::Router(RouterMessage::Push(loc))),",
    "                AppCommand::Replace(loc) => self.apply(AppMessage::Router(RouterMessage::Replace(loc))),",
    "                AppCommand::Back => self.apply(AppMessage::Router(RouterMessage::Back)),",
    "                AppCommand::Forward => self.apply(AppMessage::Router(RouterMessage::Forward)),",
    "                AppCommand::Theme(theme_msg) => self.apply(AppMessage::Theme(theme_msg)),",
    "                AppCommand::Plugin(_) | AppCommand::Window(_) | AppCommand::Exit => draki_web_core::WebEffect::None,",
    "            },",
    "            AppMessage::Noop => draki_web_core::WebEffect::None,",
    ...col.updateArms,
    "        }",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "fn __draki_json_string(raw: &str) -> String {",
    "    let mut out = String::with_capacity(raw.len() + 2);",
    "    out.push('\"');",
    "    for ch in raw.chars() {",
    "        match ch {",
    '            \'"\' => out.push_str("\\\\\\""),',
    '            \'\\\\\' => out.push_str("\\\\\\\\"),',
    '            \'\\n\' => out.push_str("\\\\n"),',
    '            \'\\r\' => out.push_str("\\\\r"),',
    '            \'\\t\' => out.push_str("\\\\t"),',
    "            c if (c as u32) < 0x20 => {",
    "                use std::fmt::Write as _;",
    '                let _ = write!(&mut out, "\\\\u{:04x}", c as u32);',
    "            }",
    "            c => out.push(c),",
    "        }",
    "    }",
    "    out.push('\"');",
    "    out",
    "}",
    "",
    "type WebBuilderStep = Box<dyn FnOnce(draki_web_core::WebAppBuilder<App>) -> draki_web_core::WebAppBuilder<App>>;",
    "",
    "/// Fluent Web application builder configuring route guards, lifecycle hooks, plugins, and DOM options.",
    "pub struct AppBuilder {",
    "    app_name: Option<String>,",
    "    app_id: Option<String>,",
    "    title_override: Option<String>,",
    "    mount_selector: String,",
    "    use_hash_routing: bool,",
    "    sync_browser_history: bool,",
    "    sync_system_theme: bool,",
    "    target_platform: Option<TargetPlatform>,",
    "    initial_url: Option<String>,",
    "    guards: Vec<std::sync::Arc<dyn RouteGuard>>,",
    "    max_redirect_hops: Option<usize>,",
    "    steps: Vec<WebBuilderStep>,",
    "}",
    "",
    "impl Default for AppBuilder {",
    "    fn default() -> Self {",
    "        Self {",
    "            app_name: None,",
    "            app_id: None,",
    `            title_override: ${windowTitle !== undefined ? `Some(${JSON.stringify(windowTitle)}.to_string())` : "None"},`,
    `            mount_selector: ${JSON.stringify(mountSelector)}.to_string(),`,
    `            use_hash_routing: ${useHashRouting},`,
    `            sync_browser_history: ${syncBrowserHistory},`,
    `            sync_system_theme: ${syncSystemTheme},`,
    "            target_platform: None,",
    "            initial_url: None,",
    "            guards: Vec::new(),",
    "            max_redirect_hops: None,",
    "            steps: Vec::new(),",
    "        }",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "impl AppBuilder {",
    "    pub fn app_identity(mut self, name: impl Into<String>, app_id: impl Into<String>) -> Self {",
    "        self.app_name = Some(name.into());",
    "        self.app_id = Some(app_id.into());",
    "        self",
    "    }",
    "",
    "    pub fn app_name(mut self, name: impl Into<String>) -> Self {",
    "        self.app_name = Some(name.into());",
    "        self",
    "    }",
    "",
    "    pub fn app_id(mut self, id: impl Into<String>) -> Self {",
    "        self.app_id = Some(id.into());",
    "        self",
    "    }",
    "",
    "    pub fn title(mut self, title: impl Into<String>) -> Self {",
    "        self.title_override = Some(title.into());",
    "        self",
    "    }",
    "",
    "    pub fn window(mut self, host: HostWindowConfig) -> Self {",
    "        if let Some(title) = host.title {",
    "            self.title_override = Some(title);",
    "        }",
    "        self",
    "    }",
    "",
    "    pub fn mount_selector(mut self, selector: impl Into<String>) -> Self {",
    "        self.mount_selector = selector.into();",
    "        self",
    "    }",
    "",
    "    pub fn use_hash_routing(mut self, enabled: bool) -> Self {",
    "        self.use_hash_routing = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn sync_browser_history(mut self, enabled: bool) -> Self {",
    "        self.sync_browser_history = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn sync_system_theme(mut self, enabled: bool) -> Self {",
    "        self.sync_system_theme = enabled;",
    "        self",
    "    }",
    "",
    "    pub fn target_platform(mut self, target: TargetPlatform) -> Self {",
    "        self.target_platform = Some(target);",
    "        self",
    "    }",
    "",
    "    pub fn initial_url(mut self, url: impl Into<String>) -> Self {",
    "        self.initial_url = Some(url.into());",
    "        self",
    "    }",
    "",
    "    pub fn guard<G: RouteGuard + 'static>(mut self, guard: G) -> Self {",
    "        self.guards.push(std::sync::Arc::new(guard));",
    "        self",
    "    }",
    "",
    "    pub fn add_guard(mut self, guard: std::sync::Arc<dyn RouteGuard>) -> Self {",
    "        self.guards.push(guard);",
    "        self",
    "    }",
    "",
    "    pub fn max_redirect_hops(mut self, max_hops: usize) -> Self {",
    "        self.max_redirect_hops = Some(max_hops);",
    "        self",
    "    }",
    "",
    "    pub fn plugin<P: DrakiPlugin>(mut self, plugin: P) -> Self {",
    "        self.steps.push(Box::new(move |b| b.plugin(plugin)));",
    "        self",
    "    }",
    "",
    "    pub fn plugin_if_supported<P: DrakiPlugin>(mut self, plugin: P) -> Self {",
    "        self.steps.push(Box::new(move |b| b.plugin_if_supported(plugin)));",
    "        self",
    "    }",
    "",
    "    pub fn on_boot<F>(mut self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext) -> Result<(), PluginError> + Send + 'static,",
    "    {",
    "        self.steps.push(Box::new(move |b| b.on_boot(hook)));",
    "        self",
    "    }",
    "",
    "    pub fn on_window_ready<F>(mut self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext, &WindowHandleRef<'_>) -> Result<(), PluginError> + Send + 'static,",
    "    {",
    "        self.steps.push(Box::new(move |b| b.on_window_ready(hook)));",
    "        self",
    "    }",
    "",
    "    pub fn on_event<F>(mut self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext, &SystemEvent) + Send + 'static,",
    "    {",
    "        self.steps.push(Box::new(move |b| b.on_event(hook)));",
    "        self",
    "    }",
    "",
    "    pub fn on_shutdown<F>(mut self, hook: F) -> Self",
    "    where",
    "        F: FnMut(&BootContext) + Send + 'static,",
    "    {",
    "        self.steps.push(Box::new(move |b| b.on_shutdown(hook)));",
    "        self",
    "    }",
    "",
    "    pub fn add_system_listener(mut self, listener: std::sync::Arc<dyn SystemEventListener>) -> Self {",
    "        self.steps.push(Box::new(move |b| b.add_system_listener(listener)));",
    "        self",
    "    }",
    "",
    "    pub fn add_web_listener(mut self, listener: std::sync::Arc<dyn WebEventListener>) -> Self {",
    "        self.steps.push(Box::new(move |b| b.add_web_listener(listener)));",
    "        self",
    "    }",
    "",
    "    fn into_web_builder(self, default_target: Option<TargetPlatform>) -> draki_web_core::WebAppBuilder<App> {",
    "        let mut app = match self.initial_url {",
    "            Some(ref url) => App::new_with_url(url),",
    "            None => App::new(),",
    "        };",
    "        if let Some(max_hops) = self.max_redirect_hops {",
    "            let prev = std::mem::replace(&mut app.state.router, Router::new(Location::parse(\"/\")));",
    "            app.state.router = prev.with_max_redirect_hops(max_hops);",
    "        }",
    "        for guard in self.guards {",
    "            app.state.router.add_guard(guard);",
    "        }",
    "        app.title_override = self.title_override.clone();",
    "        let mut builder = draki_web_core::WebAppBuilder::new(app);",
    "        if self.app_name.is_some() || self.app_id.is_some() {",
    "            builder = builder.app_identity(",
    '                self.app_name.unwrap_or_else(|| "Draki Web App".to_string()),',
    '                self.app_id.unwrap_or_else(|| "dev.draki.web".to_string()),',
    "            );",
    "        }",
    "        if let Some(target) = self.target_platform.or(default_target) {",
    "            builder = builder.target_platform(target);",
    "        }",
    "        if let Some(title) = self.title_override {",
    "            builder = builder.title(title);",
    "        }",
    "        builder = builder",
    "            .mount_selector(self.mount_selector)",
    "            .use_hash_routing(self.use_hash_routing)",
    "            .sync_browser_history(self.sync_browser_history)",
    "            .sync_system_theme(self.sync_system_theme);",
    "        for step in self.steps {",
    "            builder = step(builder);",
    "        }",
    "        builder",
    "    }",
    "",
    "    pub fn build(self) -> Result<draki_web_core::WebApp<App>, draki_web_core::WebError> {",
    "        self.into_web_builder(None).build()",
    "    }",
    "",
    "    pub fn run(self) -> Result<(), draki_web_core::WebError> {",
    "        self.into_web_builder(None).run()",
    "    }",
    "",
    "    pub fn into_driver(self) -> Result<draki_web_core::WebTestDriver<App>, draki_web_core::WebError> {",
    "        self.into_web_builder(Some(TargetPlatform::Wasm)).into_driver()",
    "    }",
    "}",
    "",
    "/// Web / DOM / WASM root application hosting [`AppState`].",
    "pub struct App {",
    "    pub state: AppState,",
    "    title_override: Option<String>,",
    "    mount_effect: Option<draki_web_core::WebEffect<AppMessage>>,",
    "}",
    "",
    "impl Default for App {",
    "    fn default() -> Self {",
    "        Self::new()",
    "    }",
    "}",
    "",
    "#[allow(dead_code)]",
    "impl App {",
    "    pub fn new() -> Self {",
    "        let (state, effect) = AppState::new();",
    "        Self {",
    "            state,",
    "            title_override: None,",
    "            mount_effect: Some(effect),",
    "        }",
    "    }",
    "",
    "    pub fn new_with_url(url: &str) -> Self {",
    "        let (state, effect) = AppState::new_with_url(url);",
    "        Self {",
    "            state,",
    "            title_override: None,",
    "            mount_effect: Some(effect),",
    "        }",
    "    }",
    "",
    "    pub fn builder() -> AppBuilder {",
    "        AppBuilder::default()",
    "    }",
    "",
    "    pub fn run() -> Result<(), draki_web_core::WebError> {",
    "        Self::builder().run()",
    "    }",
    "",
    "    pub fn into_driver() -> Result<draki_web_core::WebTestDriver<Self>, draki_web_core::WebError> {",
    "        Self::builder().into_driver()",
    "    }",
    "",
    "    pub fn test_driver() -> Result<draki_web_core::WebTestDriver<Self>, draki_web_core::WebError> {",
    "        Self::into_driver()",
    "    }",
    "",
    "    #[allow(unused_variables)]",
    "    fn render_not_found(&self, theme_ctx: ThemeContext) -> draki_web_core::WebNode<AppMessage> {",
    "        let router = &self.state.router;",
    "        let layouts = &self.state.layouts;",
    "        let boundaries = &self.state.boundaries;",
    "        let slots = &self.state.slots;",
    "        let _ = (layouts, boundaries, slots);",
    ...notFoundRenderBody,
    "    }",
    "}",
    "",
    "impl draki_web_core::WebApplication for App {",
    "    type Message = AppMessage;",
    "",
    "    fn title(&self) -> String {",
    "        self.title_override.clone().unwrap_or_else(|| self.state.title())",
    "    }",
    "",
    "    fn on_mount(&mut self) -> draki_web_core::WebEffect<AppMessage> {",
    "        self.mount_effect.take().unwrap_or(draki_web_core::WebEffect::None)",
    "    }",
    "",
    "    fn theme_mode(&self) -> ThemeMode {",
    "        self.state.theme_mode",
    "    }",
    "",
    "    fn pathname(&self) -> Option<&str> {",
    "        Some(self.state.router.pathname())",
    "    }",
    "",
    "    fn update(&mut self, msg: AppMessage) -> draki_web_core::WebEffect<AppMessage> {",
    "        self.state.apply(msg)",
    "    }",
    "",
    "    fn on_host_command(&mut self, cmd: AppCommand) -> draki_web_core::WebEffect<AppMessage> {",
    "        match cmd {",
    "            AppCommand::Window(WindowCommand::SetTitle(title)) => {",
    "                self.title_override = Some(title);",
    "                draki_web_core::WebEffect::None",
    "            }",
    "            other => self.state.apply(AppMessage::HostCommand(other)),",
    "        }",
    "    }",
    "",
    "    fn view(&self) -> draki_web_core::WebNode<AppMessage> {",
    "        let theme_ctx = self.state.theme_context();",
    "        let router = &self.state.router;",
    "        if router.current_route::<Route>().is_none() {",
    "            return self.render_not_found(theme_ctx);",
    "        }",
    "        let layouts = &self.state.layouts;",
    "        let boundaries = &self.state.boundaries;",
    "        let slots = &self.state.slots;",
    "        let _ = (layouts, boundaries, slots);",
    "        match &self.state.page {",
    ...col.viewArms,
    "        }",
    "    }",
    "}",
    "",
    ...slotMeta.map((s) => s.renderFnDef),
    "",
    ...col.viewFns,
    "",
  ].join("\n");
}
