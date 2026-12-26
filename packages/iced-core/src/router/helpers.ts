import type { RouteSegment } from "@draki/core";
import type { TreeAnimAnalysis } from "../emit.ts";

export function toPosixPath(p: string): string {
  return p.replace(/\\/g, "/");
}

export function emitSegmentMatchCondition(segments: RouteSegment[]): {
  cond: string;
  extracts: string[];
} {
  if (segments.length === 0) {
    return { cond: "segments.is_empty()", extracts: [] };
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

export function emitInitialUrl(segments: RouteSegment[]): string {
  if (segments.length === 0) return "/";
  return (
    "/" +
    segments
      .map((s) => (s.kind === "static" ? s.name : "default"))
      .join("/")
  );
}

export function formatDynamicStatePattern(
  allParams: readonly string[],
  neededParams: readonly string[],
): string {
  if (neededParams.length === 0) return "{ state, .. }";
  const allBound = neededParams.length >= allParams.length;
  return allBound
    ? `{ state, ${neededParams.join(", ")} }`
    : `{ state, ${neededParams.join(", ")}, .. }`;
}

export function formatUpdateCallArgs(
  updateParams: readonly string[],
  updateNeedsPathname: boolean,
): string {
  const args = ["msg", ...updateParams.map((p) => `${p}.as_str()`)];
  if (updateNeedsPathname) args.push("self.router.pathname()");
  return args.join(", ");
}

export interface EmittedSlotMeta {
  fieldName: string;
  enumName: string;
  enumDef: string;
  renderFnName: string;
  renderFnDef: string;
  animatedVariantPatterns: string[];
}

export interface RouterEmitCollector {
  outDir: string;
  modDecls: string[];
  paramsStructs: string[];
  routeVariants: string[];
  routeMatchBlocks: string[];
  routeToPathArms: string[];
  appMsgVariants: string[];
  layoutStateFields: string[];
  layoutMountExprs: string[];
  layoutHasState: boolean[];
  layoutHasContinuousAnim: boolean[];
  pageStateVariants: string[];
  fromRouteArms: string[];
  pageMountArms: string[];
  animatedPagePatterns: string[];
  updateArms: string[];
  viewArms: string[];
  titleArms: string[];
  defaultTitleExpr?: string;
  viewFns: string[];
  svgPool: Map<string, string>;
  imagePool: Map<string, string>;
  motionCurves: Map<string, string>;
  motionTracks: Map<string, string>;
  lottiePool: Map<string, string>;
  recordTransitionConfig: (info: TreeAnimAnalysis) => void;
}
