import { join, resolve } from "node:path";
import {
  DEFAULT_ENGINE_CAPABILITIES,
  collectAllTreeRoots,
  collectDevToolsCodeMap,
  resolveCodeMapOutputPath,
  resolveInlineAssetMaxBytes,
  shouldExternalizeAsset,
  stringifyDevToolsCodeMap,
  type AppIrTree,
  type DrakiTarget,
  type DrakiWindowConfig,
  type EmitContext,
  type GeneratedFile,
} from "@draki/core";
import {
  collectReferencedFontAssets,
  collectReferencedImageAssets,
} from "./emit.ts";
import { formatRustCode } from "./format.ts";
import { generateAppRouterRs } from "./router_emit.ts";

export { emitNode, minifySvgXml } from "./emit.ts";
export {
  generateAppRouterRs,
  type GenerateAppRouterOptions,
} from "./router_emit.ts";
export { formatRustCode, resetRustfmtCache, rustfmtCacheStats } from "./format.ts";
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
  /** Project root directory used to relativize DevTools source paths and CodeMap output. */
  projectDir?: string;
  /** Declarative initial window settings from `draki.json`. */
  window?: DrakiWindowConfig;
  /** Optional byte threshold above which binary assets emit to `draki-assets/` + `draki_runtime::resource_path(...)`. */
  inlineAssetMaxBytes?: number;
}

export function iced(options: IcedTargetOptions): DrakiTarget {
  const shouldFormat = options.format ?? true;

  return {
    name: "iced",
    capabilities: DEFAULT_ENGINE_CAPABILITIES.iced,

    emitAppRouter(tree: AppIrTree, ctx: EmitContext): GeneratedFile[] {
      const absOutDir = resolve(ctx.projectDir, options.outDir);
      const fileName = options.fileName ?? "mod.rs";
      const devtools = options.devtools ?? Boolean(ctx.devtools);
      const effectiveProjectDir = options.projectDir ?? ctx.projectDir;
      const inlineAssetMaxBytes = resolveInlineAssetMaxBytes({
        explicit: options.inlineAssetMaxBytes,
        contextValue: ctx.inlineAssetMaxBytes,
        projectDir: effectiveProjectDir,
        engine: "iced",
      });
      const raw = generateAppRouterRs(tree, absOutDir, options.defaultTheme ?? "dark", {
        devtools,
        projectDir: effectiveProjectDir,
        ...(options.window ? { window: options.window } : {}),
        ...(inlineAssetMaxBytes !== undefined ? { inlineAssetMaxBytes } : {}),
      });
      const content = shouldFormat ? formatRustCode(raw) : raw;

      const allRoots = collectAllTreeRoots(tree);
      const fontFiles: GeneratedFile[] = collectReferencedFontAssets(allRoots).map(
        (asset) => ({
          path: shouldExternalizeAsset(asset.bytes.byteLength, inlineAssetMaxBytes)
            ? join(absOutDir, "draki-assets", "fonts", asset.fileName)
            : join(absOutDir, "fonts", asset.fileName),
          content: asset.bytes,
        }),
      );
      const imageFiles: GeneratedFile[] = collectReferencedImageAssets(allRoots).map(
        (asset) => ({
          path: shouldExternalizeAsset(asset.bytes.byteLength, inlineAssetMaxBytes)
            ? join(absOutDir, "draki-assets", "images", asset.fileName)
            : join(absOutDir, "images", asset.fileName),
          content: asset.bytes,
        }),
      );
      const codeMapFiles: GeneratedFile[] = devtools
        ? [
            {
              path: resolveCodeMapOutputPath(effectiveProjectDir, "iced"),
              content: stringifyDevToolsCodeMap(
                collectDevToolsCodeMap(tree, {
                  engine: "iced",
                  projectDir: effectiveProjectDir,
                }),
              ),
            },
          ]
        : [];

      return [
        { path: join(absOutDir, fileName), content },
        ...codeMapFiles,
        ...fontFiles,
        ...imageFiles,
      ];
    },
  };
}

/** Alias for {@link iced}. */
export const icedTarget = iced;
