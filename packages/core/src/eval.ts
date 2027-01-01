import { dirname, resolve } from "node:path";
import { withEvalEntryDir } from "./caller_dir.ts";
import { runWithEvalContext } from "./context.ts";
import { runInEvalSession, withEvalSourceBaseDir } from "./session.ts";
import {
  BARREL_IMPORT_MODULE_THRESHOLD,
  KNOWN_ICON_BARREL_HINTS,
  analyzeBarrelImports,
  bundleWithEsbuild,
  evaluateModuleWithEsbuild,
  extractNodeModulesPackageName,
  formatBarrelImportWarning,
  resetBarrelImportWarnings,
  withBarrelImportWarningScope,
  type BarrelImportDiagnostic,
  type BundledPageArtifact,
  type EsbuildBundleOptions,
} from "./esbuild_eval.ts";
import { validateAndLowerNode } from "./guard.ts";
import { withComponentFrame } from "./jsx-runtime.ts";
import { resetLambdaVarCounter } from "./ops.ts";
import { createTargetInfo, type EngineCapabilities } from "./target.ts";
import {
  StaticEvalError,
  DRAKI_HNODE_SYMBOL,
  type IrDocument,
  type PrimitiveSpec,
  type RawHNode,
} from "./types.ts";

export {
  BARREL_IMPORT_MODULE_THRESHOLD,
  KNOWN_ICON_BARREL_HINTS,
  analyzeBarrelImports,
  bundleWithEsbuild,
  evaluateModuleWithEsbuild,
  extractNodeModulesPackageName,
  formatBarrelImportWarning,
  resetBarrelImportWarnings,
  withBarrelImportWarningScope,
  type BarrelImportDiagnostic,
  type BundledPageArtifact,
  type EsbuildBundleOptions,
};

export interface EvaluatePageOptions {
  entry: string;
  kind?: "page" | "layout";
  /** Allowed dynamic route parameter names (e.g. ["session"]). */
  params?: string[];
  /** Named parallel slots owned by this layout (in addition to "children"). */
  slotNames?: string[];
  /** Active target engine name injected into `useEngine()` / `lowerProps` / `__DRAKI_ENGINE__`. */
  engine?: string;
  /** Optional target capability overrides merged over built-in defaults for `engine`. */
  capabilities?: Readonly<Partial<EngineCapabilities>>;
  /** Optional compile-time `define` constants forwarded to esbuild for dead-branch pruning. */
  define?: Readonly<Record<string, string>>;
}

const SLOT_SPEC: PrimitiveSpec = {
  tag: "Slot",
  allowedProps: new Set(["name"]),
};

export function createSlotNode(name = "children"): RawHNode {
  return {
    [DRAKI_HNODE_SYMBOL]: true,
    tag: "Slot",
    spec: SLOT_SPEC,
    rawProps: { name },
    rawChildren: [],
  };
}

export function createChildrenSlotNode(): RawHNode {
  return createSlotNode("children");
}

export async function evaluatePageFile(
  options: EvaluatePageOptions,
): Promise<IrDocument> {
  return runInEvalSession(async () => {
    const kind = options.kind ?? "page";
    const absEntry = resolve(options.entry);

    // Reset symbolic lambda variable counter before each evaluation so repeated
    // builds/evals produce deterministic `__u0`, `__u1`, ... identifiers.
    resetLambdaVarCounter();

    const resolvedTarget = createTargetInfo(options.engine, options.capabilities);
    const mergedDefine: Record<string, string> = {
      __DRAKI_ENGINE__: JSON.stringify(resolvedTarget.engine),
      ...(options.define ?? {}),
    };

    const { module: mod, artifact } = await evaluateModuleWithEsbuild<{ default?: unknown }>({
      entry: absEntry,
      guardBranching: true,
      define: mergedDefine,
    });

    if (typeof mod.default !== "function") {
      throw new StaticEvalError(
        `Entry module "${absEntry}" must export a default ${kind} component function.`,
      );
    }

    const slotNames = kind === "layout" ? ["children", ...(options.slotNames ?? [])] : [];
    const entryDir = dirname(absEntry);

    const { root, localStates, windowTitle, shortcuts } = runWithEvalContext(
      {
        allowedParams: options.params,
        engine: resolvedTarget.engine,
        capabilities: resolvedTarget.capabilities,
      },
      ({ params, localStates: collector }) =>
        withEvalSourceBaseDir(artifact.baseDir, () =>
          withEvalEntryDir(entryDir, () => {
            const props: Record<string, unknown> = { params };
            if (kind === "layout") {
              for (const slotName of slotNames) {
                props[slotName] = createSlotNode(slotName);
              }
            }
            const componentFn = mod.default as ((p: Record<string, unknown>) => unknown) & {
              displayName?: string;
            };
            const componentName =
              componentFn.displayName || componentFn.name || (kind === "layout" ? "Layout" : "Page");
            const rawTree = withComponentFrame(componentName, () => componentFn(props));
            const lowered = validateAndLowerNode(rawTree, {
              allowSlot: kind === "layout",
              expectedSlots: slotNames,
            });
            return {
              root: lowered,
              localStates: collector.decls,
              windowTitle: collector.windowTitle,
              shortcuts: collector.shortcuts,
            };
          }),
        ),
    );

    return {
      version: 1,
      kind,
      source: options.entry,
      ...(localStates.length > 0 ? { local_states: localStates } : {}),
      ...(windowTitle && windowTitle.length > 0 ? { window_title: windowTitle } : {}),
      ...(shortcuts.length > 0 ? { shortcuts } : {}),
      root,
    };
  });
}
