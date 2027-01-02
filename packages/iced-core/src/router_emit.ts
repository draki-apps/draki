import {
  assignDebugNodeIds,
  collectDevToolsCodeMap,
  formatRustBuildIdLiteral,
  resolveInlineAssetMaxBytes,
  shouldExternalizeAsset,
  type AppIrTree,
  type DevToolsRouteEntry,
  type DrakiWindowConfig,
} from "@draki/core";
import { emitLottiePoolConstants } from "./lottie_emit.ts";
import {
  IcedStylePool,
  collectReferencedFontAssets,
  emitColorLerpHelper,
  emitCssTransformParserHelper,
  emitHexColorParserHelper,
  emitIcedCompactDevToolsHelpers,
  emitIcedOutlineClosureHelper,
  emitImagePoolConstants,
  emitSvgPoolConstants,
  irNodeHasDynamicColor,
  irNodeHasDynamicTransformString,
  type TreeAnimAnalysis,
} from "./emit.ts";
import { irNodeHasMarkdownSource, irNodeHasTag } from "./emit/context.ts";
import {
  assertIdent,
  emitIcedCrossAxisFracHelper,
  emitIcedDisabledGuardHelper,
} from "./emit/primitives.ts";
import {
  emitMotionCurveConstants,
  emitMotionTrackConstants,
} from "./motion_emit.ts";
import { emitAppStructAndImpl } from "./router/app_emit.ts";
import { emitBoundariesCode } from "./router/boundaries_emit.ts";
import { emitInitialUrl, type RouterEmitCollector } from "./router/helpers.ts";
import { emitLayoutsCode } from "./router/layouts_emit.ts";
import { emitPagesCode } from "./router/pages_emit.ts";
import { emitRouterAndThemeRuntime } from "./router/runtime_emit.ts";
import {
  emitIcedComboBoxFocusHelpers,
  emitIcedShortcutHelpers,
} from "./router/shortcuts_emit.ts";
import { emitParallelSlotCode } from "./router/slots_emit.ts";
import { emitAppTaskTrait } from "./state_emit.ts";

export interface GenerateAppRouterOptions {
  defaultTheme?: "light" | "dark" | "system";
  devtools?: boolean;
  projectDir?: string;
  window?: DrakiWindowConfig;
  inlineAssetMaxBytes?: number;
}

export function generateAppRouterRs(
  tree: AppIrTree,
  outDir: string,
  defaultThemeOrOptions: "light" | "dark" | "system" | GenerateAppRouterOptions = "dark",
  extraOptions?: Omit<GenerateAppRouterOptions, "defaultTheme">,
): string {
  const defaultTheme: "light" | "dark" | "system" =
    typeof defaultThemeOrOptions === "string"
      ? defaultThemeOrOptions
      : (defaultThemeOrOptions.defaultTheme ?? "dark");
  const devtools =
    typeof defaultThemeOrOptions === "string"
      ? Boolean(extraOptions?.devtools)
      : Boolean(defaultThemeOrOptions.devtools ?? extraOptions?.devtools);
  const projectDir =
    typeof defaultThemeOrOptions === "string"
      ? extraOptions?.projectDir
      : (defaultThemeOrOptions.projectDir ?? extraOptions?.projectDir);
  const windowConfig =
    typeof defaultThemeOrOptions === "string"
      ? extraOptions?.window
      : (defaultThemeOrOptions.window ?? extraOptions?.window);
  const explicitInlineAssetMaxBytes =
    typeof defaultThemeOrOptions === "string"
      ? extraOptions?.inlineAssetMaxBytes
      : (defaultThemeOrOptions.inlineAssetMaxBytes ?? extraOptions?.inlineAssetMaxBytes);
  const inlineAssetMaxBytes = resolveInlineAssetMaxBytes({
    explicit: explicitInlineAssetMaxBytes,
    projectDir,
    engine: "iced",
  });

  let devtoolsBuildIdLiteral: string | undefined;
  let devtoolsRoutes: Map<string, DevToolsRouteEntry> | undefined;
  if (devtools) {
    assignDebugNodeIds(tree);
    const codeMap = collectDevToolsCodeMap(tree, {
      engine: "iced",
      ...(projectDir ? { projectDir } : {}),
    });
    devtoolsBuildIdLiteral = formatRustBuildIdLiteral(codeMap.buildId);
    devtoolsRoutes = new Map(codeMap.routes.map((route) => [route.variant, route]));
  }

  let themeTransitionMs = 200;
  let themeTransitionEase = "in-out";
  let sawTransitionConfig = false;

  const allShortcuts = [
    ...tree.layouts.flatMap((l) => l.ir.shortcuts ?? []),
    ...tree.pages.flatMap((p) => p.ir.shortcuts ?? []),
    ...tree.parallelSlots.flatMap((s) => [
      ...s.pages.flatMap((p) => p.ir.shortcuts ?? []),
      ...(s.fallback?.ir.shortcuts ?? []),
    ]),
    ...(tree.notFoundEntries ?? []).flatMap((b) => b.ir.shortcuts ?? []),
    ...(tree.loadingEntries ?? []).flatMap((b) => b.ir.shortcuts ?? []),
    ...(tree.errorEntries ?? []).flatMap((b) => b.ir.shortcuts ?? []),
  ];
  const hasAnyShortcuts = allShortcuts.length > 0;
  const trackShortcutInputs = allShortcuts.some((s) => !s.allow_in_input);

  const allIrRoots = [
    ...tree.layouts.map((l) => l.ir.root),
    ...tree.pages.map((p) => p.ir.root),
    ...tree.parallelSlots.flatMap((s) => [
      ...s.pages.map((p) => p.ir.root),
      ...(s.fallback ? [s.fallback.ir.root] : []),
    ]),
    ...(tree.notFoundEntries ?? []).map((b) => b.ir.root),
    ...(tree.loadingEntries ?? []).map((b) => b.ir.root),
    ...(tree.errorEntries ?? []).map((b) => b.ir.root),
  ];
  const hasAnyComboBox = trackShortcutInputs && allIrRoots.some((r) => irNodeHasTag(r, "ComboBox"));
  const hasAnyMarkdownSource = allIrRoots.some((r) => irNodeHasMarkdownSource(r));
  const hasAnyDynamicColor = allIrRoots.some((r) => irNodeHasDynamicColor(r));
  const hasAnyDynamicTransformString = allIrRoots.some((r) => irNodeHasDynamicTransformString(r));

  const col: RouterEmitCollector = {
    outDir,
    devtools,
    hasAnyShortcuts,
    trackShortcutInputs,
    hasAnyComboBox,
    hasAnyMarkdownSource,
    hasDynamicStatefulLayout: false,
    allShortcuts,
    devtoolsRoutes,
    devtoolsRouteMetaArms: [],
    modDecls: [],
    paramsStructs: [],
    routeVariants: [],
    routeMatchBlocks: [],
    routeToPathArms: [],
    appMsgVariants: [],
    layoutStateFields: [],
    layoutDynamicKeyFields: [],
    layoutDynamicKeyHelperDefs: [],
    layoutDynamicInitExprs: [],
    layoutDynamicSyncBlocks: [],
    layoutMountExprs: [],
    layoutHasState: [],
    layoutHasContinuousAnim: [],
    boundaryStateFields: [],
    boundaryMountExprs: [],
    layoutShortcutHelpers: [],
    layoutShortcutHelperDefs: [],
    pageShortcutHelperDefs: [],
    pageStateVariants: [],
    fromRouteArms: [],
    pageMountArms: [],
    animatedPagePatterns: [],
    shortcutMatchArms: [],
    updateArms: [],
    viewArms: [],
    titleArms: [],
    viewFns: [],
    svgPool: new Map<string, string>(),
    imagePool: new Map<string, string>(),
    motionCurves: new Map<string, string>(),
    motionTracks: new Map<string, string>(),
    lottiePool: new Map<string, string>(),
    stylePool: new IcedStylePool(),
    needsOutlineClosureHelper: false,
    recordTransitionConfig(info: TreeAnimAnalysis) {
      if (!sawTransitionConfig && info.hasColorTransition) {
        if (info.transitionDurationMs !== undefined) themeTransitionMs = info.transitionDurationMs;
        if (info.transitionEase !== undefined) themeTransitionEase = info.transitionEase;
        sawTransitionConfig = true;
      }
    },
  };

  const slotStateFields: string[] = [];
  const slotInitFields: string[] = [];
  const slotSyncExprs: string[] = [];
  const slotMountExprs: string[] = [];
  const slotEnumDefs: string[] = [];
  const slotRenderFnDefs: string[] = [];

  // 1. Parallel slots
  const slotMeta = tree.parallelSlots.map((slot) => {
    const emitted = emitParallelSlotCode(slot, tree, col);
    slotEnumDefs.push(emitted.enumDef);
    slotRenderFnDefs.push(emitted.renderFnDef);
    slotStateFields.push(`    pub ${slot.fieldName}: ${emitted.enumName},`);
    slotInitFields.push(`            ${slot.fieldName}: ${emitted.enumName}::from_pathname(pathname),`);
    slotSyncExprs.push(`self.${slot.fieldName}.sync_for_pathname(pathname)`);
    slotMountExprs.push(`self.${slot.fieldName}.on_mount(pathname)`);
    return emitted;
  });

  emitLayoutsCode(tree, col);
  const boundaries = emitBoundariesCode(tree, slotMeta, col);
  emitPagesCode(tree, slotMeta, boundaries, col);

  const initialPage = tree.pages[0]!;
  const initialUrl = emitInitialUrl(initialPage.segments);
  const initialFallbackState =
    initialPage.params.length === 0
      ? `Route::${initialPage.variantName}`
      : `Route::${initialPage.variantName} { ${initialPage.params
          .map((p) => `${assertIdent(p, "route param")}: String::new()`)
          .join(", ")} }`;

  const hasAnySlot = slotMeta.length > 0;
  const hasBoundaryState = col.boundaryStateFields.length > 0;
  const svgConsts = emitSvgPoolConstants(col.svgPool);
  const imageConsts = emitImagePoolConstants(col.imagePool, { inlineAssetMaxBytes });
  const motionConsts = emitMotionCurveConstants(col.motionCurves);
  const motionTrackConsts = emitMotionTrackConstants(col.motionTracks);

  const fontIncludeLines = collectReferencedFontAssets(allIrRoots).map((asset) => {
    if (shouldExternalizeAsset(asset.bytes.byteLength, inlineAssetMaxBytes)) {
      const relResPath = JSON.stringify(`draki-assets/fonts/${asset.fileName}`);
      return `            { #[cfg(not(target_arch = "wasm32"))] { let __p = draki_runtime::resource_path(${relResPath}); std::borrow::Cow::Owned(std::fs::read(&__p).unwrap_or_else(|e| panic!("failed to read bundled font {}: {e}", __p.display()))) } #[cfg(target_arch = "wasm32")] { std::borrow::Cow::Borrowed(include_bytes!(${relResPath}).as_slice()) } },`;
    }
    return `            std::borrow::Cow::Borrowed(include_bytes!(${JSON.stringify(`fonts/${asset.fileName}`)}).as_slice()),`;
  });
  const lottieConsts = emitLottiePoolConstants(col.lottiePool);

  const easingVariantMap: Record<string, string> = {
    linear: "Linear",
    in: "EaseIn",
    out: "EaseOut",
    "in-out": "EaseInOut",
  };
  const themeEasingVariant = easingVariantMap[themeTransitionEase] ?? "EaseInOut";

  const animCheckExprs: string[] = ["self.theme_anim.is_animating(self.now)"];
  if (col.animatedPagePatterns.length > 0) {
    animCheckExprs.push(
      `(Route::is_known_pathname(self.router.pathname()) && matches!(&self.page, ${col.animatedPagePatterns.join(" | ")}))`,
    );
  }
  for (const sm of slotMeta) {
    if (sm.animatedVariantPatterns.length > 0) {
      animCheckExprs.push(
        `matches!(&self.slots.${sm.fieldName}, ${sm.animatedVariantPatterns.join(" | ")})`,
      );
    }
  }
  if (boundaries.hasAnimatedNotFound) {
    animCheckExprs.push("!Route::is_known_pathname(self.router.pathname())");
  }
  if (boundaries.hasAnimatedError) {
    animCheckExprs.push("self.router.error().is_some()");
  }
  if (boundaries.hasAnimatedLoading) {
    animCheckExprs.push("self.router.is_loading()");
  }
  const hasActiveAnimExpr = animCheckExprs.join(" || ");
  const resolvedViewFns = col.viewFns.map((fn) => col.stylePool.resolveCode(fn));
  const styleHelperDefs = col.stylePool.emitHelperDefinitions();
  const viewChunks = [...resolvedViewFns, ...slotRenderFnDefs, boundaries.notFoundRenderBody];
  const needsCrossAxisFracHelper = viewChunks.some((s) => s.includes("__draki_cross_frac("));
  const needsDisabledGuardHelper = viewChunks.some((s) => s.includes("__draki_disabled_guard("));

  return [
    "// @generated by @draki/iced-core (URL Router + Parallel Routes) — DO NOT EDIT.",
    "#![allow(clippy::needless_borrows_for_generic_args, clippy::too_many_arguments, clippy::unnecessary_cast, clippy::useless_conversion, clippy::vec_init_then_push)]",
    "",
    ...(devtools
      ? [
          ...(devtoolsBuildIdLiteral !== undefined
            ? [`const DRAKI_DEVTOOLS_BUILD_ID: u64 = ${devtoolsBuildIdLiteral};`, ""]
            : []),
          ...emitIcedCompactDevToolsHelpers(),
          "",
        ]
      : []),
    ...svgConsts,
    ...(svgConsts.length > 0 ? [""] : []),
    ...imageConsts,
    ...(imageConsts.length > 0 ? [""] : []),
    ...motionConsts,
    ...(motionConsts.length > 0 ? [""] : []),
    ...motionTrackConsts,
    ...(motionTrackConsts.length > 0 ? [""] : []),
    ...lottieConsts,
    ...(lottieConsts.length > 0 ? [""] : []),
    ...emitColorLerpHelper(),
    ...(hasAnyDynamicColor ? ["", ...emitHexColorParserHelper()] : []),
    ...(hasAnyDynamicTransformString ? ["", ...emitCssTransformParserHelper()] : []),
    "",
    ...emitAppTaskTrait(),
    "",
    ...col.modDecls,
    "",
    ...col.paramsStructs,
    "",
    ...emitRouterAndThemeRuntime({
      pages: tree.pages,
      routeVariants: col.routeVariants,
      routeMatchBlocks: col.routeMatchBlocks,
      routeToPathArms: col.routeToPathArms,
      appMsgVariants: col.appMsgVariants,
      devtools,
      hasAnyShortcuts,
      trackShortcutInputs,
    }),
    ...(hasAnyShortcuts ? ["", ...emitIcedShortcutHelpers(allShortcuts)] : []),
    ...(trackShortcutInputs && hasAnyComboBox ? ["", ...emitIcedComboBoxFocusHelpers()] : []),
    "",
    "#[derive(Debug, Default)]",
    "pub struct LayoutStates {",
    ...col.layoutStateFields,
    ...col.layoutDynamicKeyFields,
    "}",
    "",
    "#[allow(dead_code)]",
    "impl LayoutStates {",
    ...(col.hasDynamicStatefulLayout
      ? [
          ...col.layoutDynamicKeyHelperDefs,
          "",
          "    pub fn from_pathname(pathname: &str) -> Self {",
          "        Self {",
          ...col.layoutDynamicInitExprs,
          "            ..Self::default()",
          "        }",
          "    }",
          "",
        ]
      : []),
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> iced::Task<AppMessage> {",
    ...(col.layoutMountExprs.length > 0
      ? [`        iced::Task::batch([${col.layoutMountExprs.join(", ")}])`]
      : ["        iced::Task::none()"]),
    "    }",
    ...(col.hasDynamicStatefulLayout
      ? (() => {
          const hasDynamicMount = col.layoutDynamicSyncBlocks.some((b) =>
            b.includes("tasks.push("),
          );
          return [
            "",
            "    #[allow(unused_variables, clippy::unit_arg)]",
            "    pub fn sync_for_pathname(&mut self, pathname: &str) -> iced::Task<AppMessage> {",
            ...(hasDynamicMount ? ["        let mut tasks = Vec::new();"] : []),
            ...col.layoutDynamicSyncBlocks,
            ...(hasDynamicMount
              ? [
                  "        if tasks.is_empty() {",
                  "            iced::Task::none()",
                  "        } else {",
                  "            iced::Task::batch(tasks)",
                  "        }",
                ]
              : ["        iced::Task::none()"]),
            "    }",
          ];
        })()
      : []),
    "}",
    ...(hasBoundaryState
      ? [
          "",
          "#[derive(Debug, Default)]",
          "pub struct BoundaryStates {",
          ...col.boundaryStateFields,
          "}",
          "",
          "#[allow(dead_code)]",
          "impl BoundaryStates {",
          "    #[allow(unused_variables, clippy::unit_arg)]",
          "    pub fn on_mount(&mut self, pathname: &str) -> iced::Task<AppMessage> {",
          ...(col.boundaryMountExprs.length > 0
            ? [`        iced::Task::batch([${col.boundaryMountExprs.join(", ")}])`]
            : ["        iced::Task::none()"]),
          "    }",
          "}",
        ]
      : []),
    "",
    ...slotEnumDefs,
    "",
    "#[derive(Debug)]",
    "pub struct ParallelSlotStates {",
    ...slotStateFields,
    "}",
    "",
    "#[allow(unused_variables, dead_code)]",
    "impl ParallelSlotStates {",
    "    pub fn from_pathname(pathname: &str) -> Self {",
    "        Self {",
    ...slotInitFields,
    "        }",
    "    }",
    "    #[allow(unused_variables, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> iced::Task<AppMessage> {",
    ...(slotMountExprs.length > 0
      ? [`        iced::Task::batch([${slotMountExprs.join(", ")}])`]
      : ["        iced::Task::none()"]),
    "    }",
    "    pub fn sync_for_pathname(&mut self, pathname: &str) -> iced::Task<AppMessage> {",
    ...(slotSyncExprs.length > 0
      ? [`        iced::Task::batch([${slotSyncExprs.join(", ")}])`]
      : ["        iced::Task::none()"]),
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
    "    #[allow(unused_variables, unreachable_patterns, clippy::unit_arg)]",
    "    pub fn on_mount(&mut self, pathname: &str) -> iced::Task<AppMessage> {",
    ...(col.pageMountArms.length > 0
      ? ["        match self {", ...col.pageMountArms, "            _ => iced::Task::none(),", "        }"]
      : ["        iced::Task::none()"]),
    "    }",
    "}",
    "",
    ...emitAppStructAndImpl({
      hasAnySlot,
      hasBoundaryState,
      hasAnyMarkdownSource,
      hasDynamicStatefulLayout: col.hasDynamicStatefulLayout,
      initialUrl,
      initialFallbackState,
      defaultTheme,
      themeTransitionMs,
      themeEasingVariant,
      fontIncludeLines,
      hasActiveAnimExpr,
      updateArms: col.updateArms,
      viewArms: col.viewArms,
      notFoundRenderBody: boundaries.notFoundRenderBody,
      notFoundShortcutBody: boundaries.notFoundShortcutBody,
      titleArms: col.titleArms,
      hasExhaustiveTitleArms: col.titleArms.length === tree.pages.length,
      defaultTitleExpr: col.defaultTitleExpr ?? '"Draki App".to_string()',
      devtools,
      devtoolsRouteMetaArms: col.devtoolsRouteMetaArms,
      windowConfig,
      hasAnyShortcuts,
      trackShortcutInputs,
      shortcutMatchArms: col.shortcutMatchArms,
      layoutShortcutHelperDefs: col.layoutShortcutHelperDefs,
      pageShortcutHelperDefs: col.pageShortcutHelperDefs,
    }),
    "",
    ...slotMeta.flatMap((s) => (s.shortcutMatcherDef ? [s.shortcutMatcherDef, ""] : [])),
    ...slotRenderFnDefs,
    "",
    ...(col.needsOutlineClosureHelper ? [...emitIcedOutlineClosureHelper(), ""] : []),
    ...(needsCrossAxisFracHelper ? [...emitIcedCrossAxisFracHelper(), ""] : []),
    ...(needsDisabledGuardHelper ? [...emitIcedDisabledGuardHelper(), ""] : []),
    ...(styleHelperDefs.length > 0 ? [...styleHelperDefs, ""] : []),
    ...resolvedViewFns,
    "",
  ].join("\n");
}
