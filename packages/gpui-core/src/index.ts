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
  type EmitContext,
  type GeneratedFile,
} from "@draki/core";
import {
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  emitGpuiNode,
} from "./emit.ts";
import { formatRustCode } from "./format.ts";
import { generateGpuiAppRs, type GpuiEmitConfig } from "./router_emit.ts";

export { emitGpuiNode, minifySvgXml } from "./emit.ts";
export { generateGpuiAppRs, type GpuiEmitConfig } from "./router_emit.ts";
export { formatRustCode } from "./format.ts";
export {
  GpuiBadge,
  GpuiButton,
  GpuiGlass,
  GpuiInput,
  GpuiMarkdown,
  GpuiResizable,
  GpuiSidebar,
  GpuiSurface,
  GpuiSwitch,
  GpuiTab,
  GpuiTabBar,
  type GpuiBadgeProps,
  type GpuiButtonProps,
  type GpuiGlassProps,
  type GpuiInputProps,
  type GpuiMarkdownProps,
  type GpuiResizableProps,
  type GpuiSidebarProps,
  type GpuiSurfaceProps,
  type GpuiSwitchProps,
  type GpuiTabBarProps,
  type GpuiTabProps,
} from "./primitives.ts";

export interface GpuiTargetOptions extends GpuiEmitConfig {
  /** Output directory for generated Rust files (e.g. "./src/generated"). */
  outDir: string;
  /** Output file name (defaults to "mod.rs"). */
  fileName?: string;
  /** Run `rustfmt --edition 2024` on generated output when available (default: true). */
  format?: boolean;
}

export function gpui(options: GpuiTargetOptions): DrakiTarget {
  const shouldFormat = options.format ?? true;

  return {
    name: "gpui",
    capabilities: DEFAULT_ENGINE_CAPABILITIES.gpui,

    emitAppRouter(tree: AppIrTree, ctx: EmitContext): GeneratedFile[] {
      const absOutDir = resolve(ctx.projectDir, options.outDir);
      const fileName = options.fileName ?? "mod.rs";
      const devtools = options.devtools ?? Boolean(ctx.devtools);
      const effectiveProjectDir = options.projectDir ?? ctx.projectDir;
      const inlineAssetMaxBytes = resolveInlineAssetMaxBytes({
        explicit: options.inlineAssetMaxBytes,
        contextValue: ctx.inlineAssetMaxBytes,
        projectDir: effectiveProjectDir,
        engine: "gpui",
      });
      const raw = generateGpuiAppRs(tree, absOutDir, {
        defaultTheme: options.defaultTheme ?? "dark",
        window: options.window,
        windowWidth: options.windowWidth,
        windowHeight: options.windowHeight,
        transparentTitlebar: options.transparentTitlebar,
        blurredBackground: options.blurredBackground,
        devtools,
        projectDir: effectiveProjectDir,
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
              path: resolveCodeMapOutputPath(options.projectDir ?? ctx.projectDir, "gpui"),
              content: stringifyDevToolsCodeMap(
                collectDevToolsCodeMap(tree, {
                  engine: "gpui",
                  projectDir: options.projectDir ?? ctx.projectDir,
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

/** Alias for {@link gpui}. */
export const gpuiTarget = gpui;
