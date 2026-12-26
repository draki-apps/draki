import { join, resolve } from "node:path";
import type {
  AppIrTree,
  DrakiTarget,
  DrakiWindowConfig,
  EmitContext,
  GeneratedFile,
} from "@draki/core";
import {
  collectReferencedFontAssets,
  collectReferencedImageAssets,
} from "./emit.ts";
import { formatRustCode } from "./format.ts";
import { generateAppRouterRs } from "./router_emit.ts";

export { emitNode } from "./emit.ts";
export {
  generateAppRouterRs,
  type GenerateAppRouterOptions,
} from "./router_emit.ts";
export { formatRustCode } from "./format.ts";
export {
  Float,
  Pin,
  VerticalSlider,
  type FloatProps,
  type PinProps,
  type VerticalSliderProps,
} from "./primitives.ts";

export interface IcedTargetOptions {
  /** Output directory for generated Rust files (e.g. "./src/generated"). */
  outDir: string;
  /** Output file name (defaults to "mod.rs"). */
  fileName?: string;
  /** Default initial theme mode (default: "dark"). */
  defaultTheme?: "light" | "dark" | "system";
  /** Run `rustfmt --edition 2024` on generated output when available (default: true). */
  format?: boolean;
  /** Enable embedded DevTools instrumentation in generated Rust code (default: false). */
  devtools?: boolean;
  /** Declarative initial window settings from `draki.json`. */
  window?: DrakiWindowConfig;
}

export function iced(options: IcedTargetOptions): DrakiTarget {
  const shouldFormat = options.format ?? true;

  return {
    name: "iced",

    emitAppRouter(tree: AppIrTree, ctx: EmitContext): GeneratedFile[] {
      const absOutDir = resolve(ctx.projectDir, options.outDir);
      const fileName = options.fileName ?? "mod.rs";
      const devtools = options.devtools ?? ctx.devtools ?? false;
      const raw = generateAppRouterRs(tree, absOutDir, options.defaultTheme ?? "dark", {
        devtools,
        projectDir: ctx.projectDir,
        ...(options.window ? { window: options.window } : {}),
      });
      const content = shouldFormat ? formatRustCode(raw) : raw;

      const allRoots = [
        ...tree.layouts.map((l) => l.ir.root),
        ...tree.pages.map((p) => p.ir.root),
        ...tree.parallelSlots.flatMap((s) => [
          ...s.pages.map((p) => p.ir.root),
          ...(s.fallback ? [s.fallback.ir.root] : []),
        ]),
      ];
      const fontFiles: GeneratedFile[] = collectReferencedFontAssets(allRoots).map(
        (asset) => ({
          path: join(absOutDir, "fonts", asset.fileName),
          content: asset.bytes,
        }),
      );
      const imageFiles: GeneratedFile[] = collectReferencedImageAssets(allRoots).map(
        (asset) => ({
          path: join(absOutDir, "images", asset.fileName),
          content: asset.bytes,
        }),
      );

      return [{ path: join(absOutDir, fileName), content }, ...fontFiles, ...imageFiles];
    },
  };
}

/** Alias for {@link iced}. */
export const icedTarget = iced;
