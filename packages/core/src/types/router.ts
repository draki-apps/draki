import type { RustContractSpec } from "./contract.ts";
import type { IrDocument } from "./ir.ts";

export interface RouteSegment {
  kind: "static" | "dynamic";
  name: string;
}

export interface MatchedRoute {
  variantName: string;
  params: Array<[string, string]>;
}

export interface ParsedUrl {
  pathname: string;
  query: Array<[string, string]>;
  hash?: string;
}

export interface SlotRoutePageEntry {
  segments: RouteSegment[];
  tsxPath: string;
  rsPath?: string;
  variantName: string;
  moduleName: string;
  appMsgVariant: string;
  viewFnName: string;
  params: string[];
  contract?: RustContractSpec;
  ir: IrDocument;
}

export interface SlotFallbackEntry {
  tsxPath: string;
  rsPath?: string;
  moduleName: string;
  appMsgVariant: string;
  viewFnName: string;
  contract?: RustContractSpec;
  ir: IrDocument;
}

export interface ParallelSlotEntry {
  name: string;
  layoutIndex: number;
  baseSegments: RouteSegment[];
  pascalId: string;
  fieldName: string;
  pages: SlotRoutePageEntry[];
  fallback?: SlotFallbackEntry;
}

export interface LayoutIrEntry {
  segments: RouteSegment[];
  tsxPath: string;
  rsPath?: string;
  moduleName: string;
  fieldName: string;
  appMsgVariant: string;
  viewFnName: string;
  params: string[];
  slotNames: string[];
  parallelSlotIndices: number[];
  contract?: RustContractSpec;
  ir: IrDocument;
}

export interface PageIrEntry {
  segments: RouteSegment[];
  tsxPath: string;
  rsPath?: string;
  variantName: string;
  moduleName: string;
  appMsgVariant: string;
  viewFnName: string;
  params: string[];
  layoutIndices: number[];
  contract?: RustContractSpec;
  ir: IrDocument;
}

export interface AppIrTree {
  appDir: string;
  layouts: LayoutIrEntry[];
  pages: PageIrEntry[];
  parallelSlots: ParallelSlotEntry[];
}

export interface GeneratedFile {
  path: string;
  content: string | Uint8Array;
}

export interface EmitContext {
  projectDir: string;
  devtools?: boolean;
}

export interface DrakiTarget {
  name: string;
  emitAppRouter(
    tree: AppIrTree,
    ctx: EmitContext,
  ): Promise<GeneratedFile[]> | GeneratedFile[];
}

export interface DrakiMdxConfig {
  prose?: {
    size?: "sm" | "base" | "lg";
    color?: "neutral" | "slate" | "zinc" | "gray" | "stone";
    maxWidth?: string;
    copyableCode?: boolean;
    showLineNumbers?: boolean;
  };
  shiki?: {
    light?: string;
    dark?: string;
  };
}

export interface DrakiConfig {
  appDir: string;
  target: DrakiTarget | DrakiTarget[];
  devtools?: boolean;
  plugins?: string[];
  mdx?: DrakiMdxConfig;
}

export interface BuildResult {
  projectDir: string;
  targets: string[];
  files: GeneratedFile[];
}
