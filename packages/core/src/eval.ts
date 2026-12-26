import { existsSync, statSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { withEvalEntryDir } from "./caller_dir.ts";
import { runWithEvalContext } from "./context.ts";
import { assertNoDynamicStateBranching, validateAndLowerNode } from "./guard.ts";
import { extractRelativeImportSpecifiers } from "./guard/source_guard.ts";
import { withComponentFrame } from "./jsx-runtime.ts";
import { readCompiledMdxSourceIfLoaded } from "./mdx_hook.ts";
import { resetLambdaVarCounter } from "./ops.ts";
import {
  StaticEvalError,
  DRAKI_HNODE_SYMBOL,
  type IrDocument,
  type PrimitiveSpec,
  type RawHNode,
} from "./types.ts";

let evalImportNonce = 0;

function findEnclosingPackageRoot(entryPath: string): string | null {
  let current = dirname(resolve(entryPath));
  while (true) {
    if (existsSync(join(current, "package.json"))) return current;
    const parent = dirname(current);
    if (parent === current) return null;
    current = parent;
  }
}

function isWithinDirectory(candidatePath: string, rootDir: string): boolean {
  const rel = relative(rootDir, candidatePath);
  return (
    rel === "" ||
    (rel !== ".." &&
      !rel.startsWith("../") &&
      !rel.startsWith("..\\") &&
      !isAbsolute(rel))
  );
}

function isFilePath(p: string): boolean {
  try {
    return statSync(p).isFile();
  } catch {
    return false;
  }
}

function shouldSkipLocalScanPath(filePath: string): boolean {
  const normalized = filePath.replace(/\\/g, "/");
  if (normalized.includes("/node_modules/")) return true;
  if (/\/\.draki\/[^/]*\.gen(?:\.[cm]?[jt]s)?$/i.test(normalized)) return true;
  return false;
}

const LOCAL_TS_EXTS = [".tsx", ".ts", ".mts", ".cts", ".jsx", ".js", ".mjs", ".cjs"] as const;

function resolveRelativeTsModule(fromFile: string, specifier: string): string | null {
  const cleanSpec = specifier.split(/[?#]/)[0]!;
  const base = resolve(dirname(fromFile), cleanSpec);
  const candidates: string[] = [];

  const isDirOnly =
    cleanSpec === "." ||
    cleanSpec === ".." ||
    cleanSpec.endsWith("/") ||
    cleanSpec.endsWith("\\");

  if (isDirOnly) {
    for (const ext of LOCAL_TS_EXTS) candidates.push(join(base, `index${ext}`));
  } else if (/\.[cm]?jsx?$/i.test(base)) {
    // Map TS ESM `.js`/`.jsx`/`.mjs`/`.cjs` import specifiers back to local `.ts`/`.tsx` sources.
    const stem = base.replace(/\.[cm]?jsx?$/i, "");
    candidates.push(`${stem}.tsx`, `${stem}.ts`, `${stem}.mts`, `${stem}.cts`, base);
  } else if (/\.[cm]?tsx?$/i.test(base)) {
    candidates.push(base);
  } else {
    for (const ext of LOCAL_TS_EXTS) candidates.push(`${base}${ext}`);
    for (const ext of LOCAL_TS_EXTS) candidates.push(join(base, `index${ext}`));
  }

  for (const candidate of candidates) {
    if (isFilePath(candidate)) return candidate;
  }
  return null;
}

async function scanLocalSourceTreeForBranching(
  entrySource: string,
  entryFilePath: string,
): Promise<void> {
  const projectRoot = findEnclosingPackageRoot(entryFilePath);
  const visited = new Set<string>([resolve(entryFilePath)]);

  const scanFile = async (sourceCode: string, filePath: string): Promise<void> => {
    assertNoDynamicStateBranching(sourceCode, filePath);

    const specifiers = extractRelativeImportSpecifiers(sourceCode);
    for (const spec of specifiers) {
      const target = resolveRelativeTsModule(filePath, spec);
      if (!target) continue;
      const absTarget = resolve(target);
      if (visited.has(absTarget)) continue;
      if (shouldSkipLocalScanPath(absTarget)) continue;
      if (projectRoot !== null && !isWithinDirectory(absTarget, projectRoot)) continue;

      visited.add(absTarget);
      const childSource = await readFile(absTarget, "utf8");
      await scanFile(childSource, absTarget);
    }
  };

  await scanFile(entrySource, entryFilePath);
}

export interface EvaluatePageOptions {
  entry: string;
  kind?: "page" | "layout";
  /** Allowed dynamic route parameter names (e.g. ["session"]). */
  params?: string[];
  /** Named parallel slots owned by this layout (in addition to "children"). */
  slotNames?: string[];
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
  const kind = options.kind ?? "page";
  const absEntry = resolve(options.entry);
  if (absEntry.toLowerCase().endsWith(".mdx")) {
    const compiledMdx = readCompiledMdxSourceIfLoaded(absEntry);
    if (compiledMdx !== undefined) {
      await scanLocalSourceTreeForBranching(compiledMdx, absEntry);
    }
  } else {
    const sourceCode = await readFile(absEntry, "utf8");
    await scanLocalSourceTreeForBranching(sourceCode, absEntry);
  }

  // Reset symbolic lambda variable counter before each evaluation so repeated
  // builds/evals produce deterministic `__u0`, `__u1`, ... identifiers.
  resetLambdaVarCounter();

  // Append a unique cache-busting query parameter when re-evaluated in the same process.
  const moduleUrl = `${pathToFileURL(absEntry).href}?t=${Date.now()}-${++evalImportNonce}`;
  const mod = (await import(moduleUrl)) as { default?: unknown };

  if (typeof mod.default !== "function") {
    throw new StaticEvalError(
      `Entry module "${absEntry}" must export a default ${kind} component function.`,
    );
  }

  const slotNames = kind === "layout" ? ["children", ...(options.slotNames ?? [])] : [];
  const entryDir = dirname(absEntry);

  const { root, localStates, windowTitle, shortcuts } = runWithEvalContext(
    { allowedParams: options.params },
    ({ params, localStates: collector }) =>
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
        resetLambdaVarCounter();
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
}
