import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { runWithEvalContext } from "./context.ts";
import { assertNoDynamicStateBranching, validateAndLowerNode } from "./guard.ts";
import { withComponentFrame } from "./jsx-runtime.ts";
import { readCompiledMdxSourceIfLoaded } from "./mdx_hook.ts";
import {
  StaticEvalError,
  DRAKI_HNODE_SYMBOL,
  type IrDocument,
  type PrimitiveSpec,
  type RawHNode,
} from "./types.ts";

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
      assertNoDynamicStateBranching(compiledMdx, absEntry);
    }
  } else {
    const sourceCode = await readFile(absEntry, "utf8");
    assertNoDynamicStateBranching(sourceCode, absEntry);
  }

  // Append a cache-busting query parameter when re-evaluated in the same process.
  const moduleUrl = `${pathToFileURL(absEntry).href}?t=${Date.now()}`;
  const mod = (await import(moduleUrl)) as { default?: unknown };

  if (typeof mod.default !== "function") {
    throw new StaticEvalError(
      `Entry module "${absEntry}" must export a default ${kind} component function.`,
    );
  }

  const slotNames = kind === "layout" ? ["children", ...(options.slotNames ?? [])] : [];

  const { root, localStates, windowTitle, shortcuts } = runWithEvalContext(
    { allowedParams: options.params },
    ({ params, localStates: collector }) => {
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
    },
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
