import { join, resolve } from "node:path";
import {
  collectAllTreeRoots,
  type AppIrTree,
  type DrakiTarget,
  type EmitContext,
  type GeneratedFile,
} from "@draki/core";
import {
  ViewIdCounter,
  collectReferencedFontAssets,
  collectReferencedImageAssets,
  emitWebNode,
} from "./emit.ts";
import { formatRustCode } from "./format.ts";
import { generateWebAppRs, type WebEmitConfig } from "./router_emit.ts";

export { emitWebNode, ViewIdCounter } from "./emit.ts";
export { generateWebAppRs, type WebEmitConfig } from "./router_emit.ts";
export { formatRustCode } from "./format.ts";
export {
  WebAnchor,
  WebCanvas,
  WebHtml,
  WebPortal,
  type WebAnchorProps,
  type WebCanvasProps,
  type WebCommonAttrsProps,
  type WebHtmlProps,
  type WebPortalProps,
} from "./primitives.ts";

export interface WebTargetOptions extends WebEmitConfig {
  /** Output directory for generated Rust files (e.g. "./src/generated"). */
  outDir?: string;
  /** Output file name (defaults to "mod.rs"). */
  fileName?: string;
  /** Run `rustfmt --edition 2024` on generated output when available (default: true). */
  format?: boolean;
}

export function web(options: WebTargetOptions = {}): DrakiTarget {
  const shouldFormat = options.format ?? true;

  return {
    name: "web",

    emitAppRouter(tree: AppIrTree, ctx: EmitContext): GeneratedFile[] {
      const absOutDir = resolve(ctx.projectDir, options.outDir ?? "./src/generated");
      const fileName = options.fileName ?? "mod.rs";
      const devtools = options.devtools ?? ctx.devtools ?? false;
      const raw = generateWebAppRs(tree, absOutDir, {
        defaultTheme: options.defaultTheme ?? "dark",
        window: options.window,
        mountSelector: options.mountSelector,
        useHashRouting: options.useHashRouting,
        syncBrowserHistory: options.syncBrowserHistory,
        syncSystemTheme: options.syncSystemTheme,
        devtools,
      });
      const content = shouldFormat ? formatRustCode(raw) : raw;

      const allRoots = collectAllTreeRoots(tree);
      const fontFiles: GeneratedFile[] = collectReferencedFontAssets(allRoots).map((asset) => ({
        path: join(absOutDir, "fonts", asset.fileName),
        content: asset.bytes,
      }));
      const imageFiles: GeneratedFile[] = collectReferencedImageAssets(allRoots).map((asset) => ({
        path: join(absOutDir, "images", asset.fileName),
        content: asset.bytes,
      }));

      return [{ path: join(absOutDir, fileName), content }, ...fontFiles, ...imageFiles];
    },
  };
}

/** Alias for {@link web}. */
export const webTarget = web;
