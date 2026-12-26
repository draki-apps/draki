import { join, resolve } from "node:path";
import type {
  AppIrTree,
  DrakiTarget,
  EmitContext,
  GeneratedFile,
} from "@draki/core";
import { emitTuiNode } from "./emit.ts";
import { formatRustCode } from "./format.ts";
import { generateTuiAppRs, type TuiEmitConfig } from "./router_emit.ts";

export { emitTuiNode, ViewIdCounter } from "./emit.ts";
export { generateTuiAppRs, type TuiEmitConfig } from "./router_emit.ts";
export { formatRustCode } from "./format.ts";
export {
  TuiBox,
  TuiGauge,
  TuiList,
  TuiSparkline,
  TuiStatusBar,
  type TuiBorderKind,
  type TuiBoxProps,
  type TuiGaugeProps,
  type TuiListProps,
  type TuiSparklineProps,
  type TuiStatusBarProps,
} from "./primitives.ts";

export interface TuiTargetOptions extends TuiEmitConfig {
  /** Output directory for generated Rust files (e.g. "./src/generated"). */
  outDir?: string;
  /** Output file name (defaults to "mod.rs"). */
  fileName?: string;
  /** Run `rustfmt --edition 2024` on generated output when available (default: true). */
  format?: boolean;
}

export function tui(options: TuiTargetOptions = {}): DrakiTarget {
  const shouldFormat = options.format ?? true;

  return {
    name: "tui",

    emitAppRouter(tree: AppIrTree, ctx: EmitContext): GeneratedFile[] {
      const absOutDir = resolve(ctx.projectDir, options.outDir ?? "./src/generated");
      const fileName = options.fileName ?? "mod.rs";
      const raw = generateTuiAppRs(tree, absOutDir, {
        defaultTheme: options.defaultTheme ?? "dark",
        window: options.window,
        mouseCapture: options.mouseCapture,
        quitOnQ: options.quitOnQ,
        tickRateMs: options.tickRateMs,
      });
      const content = shouldFormat ? formatRustCode(raw) : raw;
      return [{ path: join(absOutDir, fileName), content }];
    },
  };
}

/** Alias for {@link tui}. */
export const tuiTarget = tui;
