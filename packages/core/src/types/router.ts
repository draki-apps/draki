import type { RustContractSpec } from "./contract.ts";
import type { IrDocument } from "./ir.ts";

export interface RouteSegment {
  kind: "static" | "dynamic" | "catch_all" | "optional_catch_all";
  name: string;
}

export type FsRouteSegment = RouteSegment | { kind: "group"; name: string };

export type RouteBoundaryKind = "not_found" | "loading" | "error";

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
  fsSegments?: FsRouteSegment[];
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
  fsSegments?: FsRouteSegment[];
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

export interface RouteBoundaryEntry {
  kind: RouteBoundaryKind;
  segments: RouteSegment[];
  fsSegments?: FsRouteSegment[];
  tsxPath: string;
  rsPath?: string;
  moduleName: string;
  fieldName: string;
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
  notFoundEntries?: RouteBoundaryEntry[];
  loadingEntries?: RouteBoundaryEntry[];
  errorEntries?: RouteBoundaryEntry[];
}

export interface GeneratedFile {
  path: string;
  content: string | Uint8Array;
}

export interface EmitContext {
  projectDir: string;
  devtools?: boolean;
  inlineAssetMaxBytes?: number;
}

export interface DrakiTarget {
  name: string;
  /** Optional compile-time capability flags overriding built-in defaults for this engine. */
  capabilities?: Readonly<Partial<import("../target.ts").EngineCapabilities>>;
  emitAppRouter(
    tree: AppIrTree,
    ctx: EmitContext,
  ): Promise<GeneratedFile[]> | GeneratedFile[];
}

export interface DrakiWindowConfig {
  title?: string;
  width?: number;
  height?: number;
  minWidth?: number;
  minHeight?: number;
  decorations?: boolean;
  resizable?: boolean;
  alwaysOnTop?: boolean;
  transparentTitlebar?: boolean;
  blurredBackground?: boolean;
  /** macOS accessory activation (no Dock icon). Ignored by non-GPUI targets. */
  accessory?: boolean;
  /** Exclude window from macOS Cmd+Tab/window switcher and Windows menu. */
  excludeFromSwitcher?: boolean;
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
  compile?: {
    development?: boolean;
  };
}

export interface DrakiBundleConfig {
  /**
   * Optional byte threshold above which binary assets (images, fonts) are emitted under
   * `<outDir>/draki-assets/` and loaded via `draki_runtime::resource_path(...)` on desktop
   * targets instead of being inlined into `.rodata` with `include_bytes!`.
   */
  inlineAssetMaxBytes?: number;
  targets?: string[];
  [key: string]: unknown;
}

export interface DrakiConfig {
  appDir: string;
  target: DrakiTarget | DrakiTarget[];
  devtools?: boolean;
  plugins?: string[];
  mdx?: DrakiMdxConfig;
  /** Optional stylesheet entry passed to the installed style plugin (e.g. `./app/globals.css`). */
  css?: string;
  /** Optional explicit style plugin package name when multiple style plugins are installed. */
  stylePlugin?: string;
  bundle?: DrakiBundleConfig;
}

export interface BuildResult {
  projectDir: string;
  targets: string[];
  files: GeneratedFile[];
}
