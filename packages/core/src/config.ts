import { lstat, mkdir, readdir, readFile, rmdir, unlink, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import {
  evaluateModuleWithEsbuild,
  notifyAssetRegistriesCleared,
  withBarrelImportWarningScope,
} from "./esbuild_eval.ts";
import { clearRegisteredFonts } from "./fonts.ts";
import { clearRegisteredImages } from "./images.ts";
import { clearRegisteredLotties } from "./lottie/bake.ts";
import { tryPrepareMdxProject } from "./mdx_hook.ts";
import { getCompilerPlugins, withCompilerPluginsAsync } from "./plugin.ts";
import { prepareCompilerPluginsForProject } from "./plugin_loader.ts";
import { discoverAndEvaluateAppTree } from "./router.ts";
import { prepareStylePluginForProject } from "./style/loader.ts";
import { resolveEngineCapabilities } from "./target.ts";
import {
  StaticEvalError,
  type BuildResult,
  type GeneratedFile,
  type DrakiConfig,
  type DrakiMdxConfig,
  type DrakiTarget,
} from "./types.ts";

export function defineConfig(config: DrakiConfig): DrakiConfig {
  return config;
}

/** Drops font, image, and lottie registries so a new build cannot see the previous session. */
export function clearRegisteredAssets(): void {
  clearRegisteredFonts();
  clearRegisteredImages();
  clearRegisteredLotties();
  notifyAssetRegistriesCleared();
}

function normalizeTargets(target: DrakiTarget | DrakiTarget[]): DrakiTarget[] {
  return Array.isArray(target) ? target : [target];
}

export async function loadDrakiConfig(configPath: string): Promise<DrakiConfig> {
  const absPath = resolve(configPath);
  const { module: mod } = await evaluateModuleWithEsbuild<{ default?: unknown }>({
    entry: absPath,
    guardBranching: false,
  });

  if (!mod.default || typeof mod.default !== "object") {
    throw new StaticEvalError(
      `Config file "${absPath}" must default-export defineConfig({ ... }).`,
    );
  }
  return mod.default as DrakiConfig;
}

export interface BuildProjectOptions {
  /** Optional override path for the emitted sidecar `.draki-codemap.json` file. */
  codemapOut?: string;
}

export async function buildProject(
  config: DrakiConfig,
  projectDir: string,
  options: BuildProjectOptions = {},
): Promise<BuildResult> {
  return withBarrelImportWarningScope(async () => {
    clearRegisteredAssets();
    const absProjectDir = resolve(projectDir);
    const targets = normalizeTargets(config.target);

    if (targets.length === 0) {
      throw new StaticEvalError(`draki.config.ts must specify at least one target.`);
    }
    if (!config.appDir) {
      throw new StaticEvalError(`draki.config.ts must specify "appDir".`);
    }

    const absCodemapOut = options.codemapOut
      ? resolve(absProjectDir, options.codemapOut)
      : undefined;
    const absAppDir = resolve(absProjectDir, config.appDir);
    const explicitMdx =
      Boolean(config.mdx) ||
      Boolean(
        config.plugins?.some((p) => {
          const norm = p.trim().toLowerCase();
          return norm === "mdx" || norm === "@draki/mdx" || norm === "draki-plugin-mdx";
        }),
      );
    const isReleaseBuild =
      process.env.NODE_ENV === "production" || process.env.DRAKI_RELEASE === "1";
    const effectiveMdxConfig: DrakiMdxConfig | undefined =
      config.devtools && !isReleaseBuild
        ? {
            ...config.mdx,
            compile: {
              development: true,
              ...config.mdx?.compile,
            },
          }
        : config.mdx;
    await tryPrepareMdxProject(absProjectDir, effectiveMdxConfig, explicitMdx);
    await prepareStylePluginForProject(absProjectDir, {
      ...(config.css ? { cssPath: config.css } : {}),
      ...(config.stylePlugin ? { stylePlugin: config.stylePlugin } : {}),
    });
    const writtenFiles: GeneratedFile[] = [];
    const candidateDrakiAssetsDirs = new Set<string>();
    const preRegisteredPlugins = getCompilerPlugins();

    for (const target of targets) {
      const targetCapabilities = resolveEngineCapabilities(target.name, target.capabilities);
      const files = await withCompilerPluginsAsync(preRegisteredPlugins, async () => {
        await prepareCompilerPluginsForProject(absProjectDir, {
          ...(config.plugins ? { plugins: config.plugins } : {}),
          engine: target.name,
          engines: [target.name],
          capabilities: targetCapabilities,
        });

        const tree = await discoverAndEvaluateAppTree(absAppDir, {
          engine: target.name,
          capabilities: targetCapabilities,
        });

        return target.emitAppRouter(tree, {
          projectDir: absProjectDir,
          ...(config.devtools ? { devtools: true } : {}),
          ...(config.bundle?.inlineAssetMaxBytes !== undefined
            ? { inlineAssetMaxBytes: config.bundle.inlineAssetMaxBytes }
            : {}),
        });
      });
      if (files[0] && !files[0].path.toLowerCase().endsWith(".draki-codemap.json")) {
        candidateDrakiAssetsDirs.add(join(dirname(resolve(files[0].path)), "draki-assets"));
      }
      for (const rawFile of files) {
        const file =
          absCodemapOut && rawFile.path.toLowerCase().endsWith(".draki-codemap.json")
            ? { ...rawFile, path: absCodemapOut }
            : rawFile;
        const absFilePath = resolve(file.path);
        const normalized = absFilePath.replace(/\\/g, "/");
        const markerIdx = normalized.indexOf("/draki-assets/");
        if (markerIdx !== -1) {
          candidateDrakiAssetsDirs.add(
            resolve(absFilePath.slice(0, markerIdx + "/draki-assets".length)),
          );
        }
        await writeGeneratedFile(file);
        writtenFiles.push(file);
      }
    }

    const activePaths = new Set(writtenFiles.map((f) => resolve(f.path)));
    for (const assetsDir of candidateDrakiAssetsDirs) {
      await pruneStaleExternalizedAssets(assetsDir, activePaths);
    }

    return {
      projectDir: absProjectDir,
      targets: targets.map((t) => t.name),
      files: writtenFiles,
    };
  });
}

async function pruneStaleExternalizedAssets(
  dir: string,
  activePaths: ReadonlySet<string>,
): Promise<boolean> {
  let st;
  try {
    st = await lstat(dir);
  } catch {
    return true;
  }
  if (st.isSymbolicLink() || !st.isDirectory()) {
    return false;
  }

  let entries;
  try {
    entries = await readdir(dir, { withFileTypes: true });
  } catch {
    return false;
  }

  let remaining = 0;
  for (const entry of entries) {
    const fullPath = resolve(dir, entry.name);
    if (entry.isSymbolicLink()) {
      remaining += 1;
      continue;
    }
    if (entry.isDirectory()) {
      const removedDir = await pruneStaleExternalizedAssets(fullPath, activePaths);
      if (!removedDir) {
        remaining += 1;
      }
    } else if (!activePaths.has(fullPath)) {
      await unlink(fullPath).catch(() => {
        remaining += 1;
      });
    } else {
      remaining += 1;
    }
  }

  if (remaining === 0) {
    try {
      await rmdir(dir);
      return true;
    } catch {
      return false;
    }
  }
  return false;
}

async function writeGeneratedFile(file: GeneratedFile): Promise<void> {
  if (typeof file.content === "string") {
    try {
      const existing = await readFile(file.path, "utf8");
      if (existing === file.content) {
        return;
      }
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== "ENOENT") {
        // Proceed to mkdir/writeFile so any permission/path error surfaces consistently.
      }
    }
    await mkdir(dirname(file.path), { recursive: true });
    await writeFile(file.path, file.content, "utf8");
  } else {
    try {
      const existing = await readFile(file.path);
      if (
        existing.byteLength === file.content.byteLength &&
        Buffer.compare(existing, file.content) === 0
      ) {
        return;
      }
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== "ENOENT") {
        // Proceed to mkdir/writeFile so any permission/path error surfaces consistently.
      }
    }
    await mkdir(dirname(file.path), { recursive: true });
    await writeFile(file.path, file.content);
  }
}
