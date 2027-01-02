import { mkdir, readdir, readFile, stat, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { generateContractTs, parseRustContract } from "./contract.ts";
import { withBarrelImportWarningScope } from "./esbuild_eval.ts";
import { evaluatePageFile } from "./eval.ts";
import type { EngineCapabilities } from "./target.ts";
import {
  RUST_ROUTE_KEYWORDS,
  comparePrefixSpecificity,
  compareRouteSpecificity,
  formatRoutePattern,
  fsSegmentsToPascal,
  fsSegmentsToSnake,
  isCatchAllSegment,
  isFsSegmentPrefix,
  isParamSegment,
  isSegmentPrefix,
  isValidRouteParamIdent,
  matchHrefToRoute,
  parseDirSegment,
  parseHrefUrl,
  routePatternKey,
  segmentsToPascal,
  segmentsToSnake,
  toPascalCase,
  toSnakeCase,
  validateRouteSegments,
  validateStaticRouteHref,
} from "./router/url.ts";
import {
  StaticEvalError,
  type AppIrTree,
  type FsRouteSegment,
  type IrNode,
  type LayoutIrEntry,
  type PageIrEntry,
  type ParallelSlotEntry,
  type RouteBoundaryEntry,
  type RouteBoundaryKind,
  type RouteSegment,
  type RustContractSpec,
  type SlotFallbackEntry,
  type SlotRoutePageEntry,
} from "./types.ts";

export {
  RUST_ROUTE_KEYWORDS,
  comparePrefixSpecificity,
  compareRouteSpecificity,
  formatRoutePattern,
  isCatchAllSegment,
  isFsSegmentPrefix,
  isParamSegment,
  isSegmentPrefix,
  isValidRouteParamIdent,
  matchHrefToRoute,
  parseDirSegment,
  parseHrefUrl,
  routePatternKey,
  toPascalCase,
  toSnakeCase,
  validateRouteSegments,
  validateStaticRouteHref,
};

function compareAscii(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

/** Collects every IR root node across layouts, pages, parallel slots, and route boundaries. */
export function collectAllTreeRoots(tree: AppIrTree): IrNode[] {
  return [
    ...tree.layouts.map((l) => l.ir.root),
    ...tree.pages.map((p) => p.ir.root),
    ...tree.parallelSlots.flatMap((s) => [
      ...s.pages.map((p) => p.ir.root),
      ...(s.fallback ? [s.fallback.ir.root] : []),
    ]),
    ...(tree.notFoundEntries ?? []).map((b) => b.ir.root),
    ...(tree.loadingEntries ?? []).map((b) => b.ir.root),
    ...(tree.errorEntries ?? []).map((b) => b.ir.root),
  ];
}

async function isFile(path: string): Promise<boolean> {
  try {
    return (await stat(path)).isFile();
  } catch {
    return false;
  }
}

async function isDir(path: string): Promise<boolean> {
  try {
    return (await stat(path)).isDirectory();
  } catch {
    return false;
  }
}

async function resolveRouteEntryFile(
  dir: string,
  stem: "page" | "default" | "not-found" | "loading" | "error",
): Promise<string | undefined> {
  const tsxPath = join(dir, `${stem}.tsx`);
  const mdxPath = join(dir, `${stem}.mdx`);
  const [hasTsx, hasMdx] = await Promise.all([isFile(tsxPath), isFile(mdxPath)]);
  if (hasTsx && hasMdx) {
    throw new StaticEvalError(
      `Route directory "${dir}" contains both ${stem}.tsx and ${stem}.mdx. Keep only one entry file per route.`,
    );
  }
  if (hasTsx) return tsxPath;
  if (hasMdx) return mdxPath;
  return undefined;
}

async function syncGeneratedContractTs(contract: RustContractSpec): Promise<void> {
  const content = generateContractTs(contract);
  await mkdir(dirname(contract.genTsPath), { recursive: true });
  try {
    const existing = await readFile(contract.genTsPath, "utf8");
    if (existing === content) return;
  } catch {
    // File does not exist yet.
  }
  await writeFile(contract.genTsPath, content, "utf8");
}

async function loadUnitContract(
  rsPath: string,
  genTsPath: string,
): Promise<RustContractSpec | undefined> {
  if (!(await isFile(rsPath))) return undefined;
  const contract = await parseRustContract(rsPath, genTsPath);
  if (!contract) {
    throw new StaticEvalError(
      `Rust module "${rsPath}" must annotate its state struct with #[draki_model] (or remove the .rs file to use pure-TSX useUiState()).`,
    );
  }
  await syncGeneratedContractTs(contract);
  return contract;
}

interface BoundarySpec {
  stem: "not-found" | "loading" | "error";
  kind: RouteBoundaryKind;
  snakePrefix: string;
  pascalPrefix: string;
}

const BOUNDARY_SPECS: readonly BoundarySpec[] = [
  { stem: "not-found", kind: "not_found", snakePrefix: "not_found", pascalPrefix: "NotFound" },
  { stem: "loading", kind: "loading", snakePrefix: "loading", pascalPrefix: "Loading" },
  { stem: "error", kind: "error", snakePrefix: "error", pascalPrefix: "Error" },
];

export interface DiscoverAppTreeOptions {
  /** Active target engine name injected into compile-time page/layout evaluation. */
  engine?: string;
  /** Optional capability overrides for `engine`. */
  capabilities?: Readonly<Partial<EngineCapabilities>>;
  /** Optional compile-time esbuild `define` constants for dead-branch pruning. */
  define?: Readonly<Record<string, string>>;
}

export async function discoverAndEvaluateAppTree(
  appDir: string,
  options: DiscoverAppTreeOptions = {},
): Promise<AppIrTree> {
  return withBarrelImportWarningScope(() => discoverAndEvaluateAppTreeInner(appDir, options));
}

async function discoverAndEvaluateAppTreeInner(
  appDir: string,
  options: DiscoverAppTreeOptions,
): Promise<AppIrTree> {
  const absAppDir = resolve(appDir);
  if (!(await isDir(absAppDir))) {
    throw new StaticEvalError(`App directory does not exist: ${absAppDir}`);
  }
  const targetEvalOpts = {
    ...(options.engine !== undefined ? { engine: options.engine } : {}),
    ...(options.capabilities !== undefined ? { capabilities: options.capabilities } : {}),
    ...(options.define !== undefined ? { define: options.define } : {}),
  };

  const layouts: LayoutIrEntry[] = [];
  const pages: PageIrEntry[] = [];
  const parallelSlots: ParallelSlotEntry[] = [];
  const notFoundEntries: RouteBoundaryEntry[] = [];
  const loadingEntries: RouteBoundaryEntry[] = [];
  const errorEntries: RouteBoundaryEntry[] = [];

  async function walkSlotDir(
    slotDir: string,
    slotBaseSegments: RouteSegment[],
    slotPrefixSnake: string,
    slotPrefixPascal: string,
  ): Promise<{ pages: SlotRoutePageEntry[]; fallback?: SlotFallbackEntry }> {
    const slotPages: SlotRoutePageEntry[] = [];
    let fallback: SlotFallbackEntry | undefined;

    const defaultEntry = await resolveRouteEntryFile(slotDir, "default");
    if (defaultEntry) {
      const defaultRs = join(slotDir, "default.rs");
      const contract = await loadUnitContract(defaultRs, join(slotDir, ".draki", "default.gen.ts"));
      const baseParams = slotBaseSegments
        .filter(isParamSegment)
        .map((s) => s.name);

      const ir = await evaluatePageFile({
        entry: defaultEntry,
        kind: "page",
        params: baseParams,
        ...targetEvalOpts,
      });

      fallback = {
        tsxPath: defaultEntry,
        ...(contract ? { rsPath: defaultRs, contract } : {}),
        moduleName: `slot_${slotPrefixSnake}_default`,
        appMsgVariant: `Slot${slotPrefixPascal}Default`,
        viewFnName: `view_slot_${slotPrefixSnake}_default`,
        ir,
      };
    }

    async function walkSlotPages(
      dir: string,
      segments: RouteSegment[],
    ): Promise<void> {
      const pageEntry = await resolveRouteEntryFile(dir, "page");
      if (pageEntry) {
        validateRouteSegments(segments, dir);
        const pageRs = join(dir, "page.rs");
        const contract = await loadUnitContract(pageRs, join(dir, ".draki", "page.gen.ts"));
        const pageSlug = segmentsToSnake(segments, "home");
        const variantName = segmentsToPascal(segments, "Home");
        const params = segments
          .filter(isParamSegment)
          .map((s) => s.name);

        const ir = await evaluatePageFile({
          entry: pageEntry,
          kind: "page",
          params,
          ...targetEvalOpts,
        });

        slotPages.push({
          segments: [...segments],
          tsxPath: pageEntry,
          ...(contract ? { rsPath: pageRs, contract } : {}),
          variantName,
          moduleName: `slot_${slotPrefixSnake}_${pageSlug}`,
          appMsgVariant: `Slot${slotPrefixPascal}${variantName}`,
          viewFnName: `view_slot_${slotPrefixSnake}_${pageSlug}`,
          params,
          ir,
        });
      }

      const entries = await readdir(dir, { withFileTypes: true });
      const subdirs = entries
        .filter((e) => e.isDirectory() && !e.name.startsWith("."))
        .sort((a, b) => compareAscii(a.name, b.name));

      const hasCatchAll = segments.some(isCatchAllSegment);

      for (const sub of subdirs) {
        if (sub.name.startsWith("@")) {
          throw new StaticEvalError(
            `Nested parallel route slot "${sub.name}" inside ${dir} is not supported yet.`,
          );
        }
        const parsed = parseDirSegment(sub.name);
        if (parsed.kind === "group") {
          await walkSlotPages(join(dir, sub.name), segments);
          continue;
        }
        if (hasCatchAll) {
          throw new StaticEvalError(
            `Catch-all segment must be the terminal segment of a route; nested segment "${sub.name}" is not allowed under ${dir}.`,
          );
        }
        const nextSegments = [...segments, parsed];
        validateRouteSegments(nextSegments, join(dir, sub.name));
        await walkSlotPages(join(dir, sub.name), nextSegments);
      }
    }

    await walkSlotPages(slotDir, slotBaseSegments);

    const seenSlotPatterns = new Map<string, SlotRoutePageEntry>();
    for (const sp of slotPages) {
      const key = routePatternKey(sp.segments);
      const existing = seenSlotPatterns.get(key);
      if (existing) {
        throw new StaticEvalError(
          `Duplicate parallel slot route pattern "${formatRoutePattern(sp.segments)}" in "${slotDir}": "${existing.tsxPath}" and "${sp.tsxPath}" resolve to the same URL.`,
        );
      }
      seenSlotPatterns.set(key, sp);
    }

    slotPages.sort(
      (a, b) =>
        compareRouteSpecificity(a.segments, b.segments) ||
        compareAscii(a.variantName, b.variantName),
    );

    return { pages: slotPages, fallback };
  }

  async function walk(
    dir: string,
    segments: RouteSegment[],
    fsSegments: FsRouteSegment[],
    activeLayoutIndices: readonly number[],
  ): Promise<void> {
    const entries = await readdir(dir, { withFileTypes: true });
    const slotDirs = entries
      .filter((e) => e.isDirectory() && e.name.startsWith("@"))
      .sort((a, b) => compareAscii(a.name, b.name));
    const normalSubdirs = entries
      .filter((e) => e.isDirectory() && !e.name.startsWith(".") && !e.name.startsWith("@"))
      .sort((a, b) => compareAscii(a.name, b.name));

    const layoutTsx = join(dir, "layout.tsx");
    const hasLayout = await isFile(layoutTsx);

    if (slotDirs.length > 0 && !hasLayout) {
      throw new StaticEvalError(
        `Parallel route directories (${slotDirs.map((d) => d.name).join(", ")}) in ${dir} require a sibling layout.tsx.`,
      );
    }

    let nextLayoutIndices = [...activeLayoutIndices];

    if (hasLayout) {
      validateRouteSegments(segments, dir);
      const layoutRs = join(dir, "layout.rs");
      const contract = await loadUnitContract(layoutRs, join(dir, ".draki", "layout.gen.ts"));
      const slug = fsSegmentsToSnake(fsSegments, "root");
      const pascal = fsSegmentsToPascal(fsSegments, "Root");
      const layoutParams = segments
        .filter(isParamSegment)
        .map((s) => s.name);

      const slotNames = slotDirs.map((d) => {
        const snake = toSnakeCase(d.name.slice(1));
        if (!/^[a-z_][a-z0-9_]*$/.test(snake) || snake === "children") {
          throw new StaticEvalError(`Invalid parallel route slot name "${d.name}" in ${dir}.`);
        }
        return snake;
      });

      const ir = await evaluatePageFile({
        entry: layoutTsx,
        kind: "layout",
        params: layoutParams,
        slotNames,
        ...targetEvalOpts,
      });

      const layoutIndex = layouts.length;
      const ownedSlotIndices: number[] = [];

      layouts.push({
        segments: [...segments],
        fsSegments: [...fsSegments],
        tsxPath: layoutTsx,
        ...(contract ? { rsPath: layoutRs, contract } : {}),
        moduleName: `layout_${slug}`,
        fieldName: slug,
        appMsgVariant: `Layout${pascal}`,
        viewFnName: `view_layout_${slug}`,
        params: layoutParams,
        slotNames,
        parallelSlotIndices: ownedSlotIndices,
        ir,
      });

      nextLayoutIndices = [...activeLayoutIndices, layoutIndex];

      for (let i = 0; i < slotDirs.length; i++) {
        const slotDir = slotDirs[i]!;
        const slotName = slotNames[i]!;
        const slotPrefixSnake = `${slug}_${slotName}`;
        const slotPrefixPascal = `${pascal}${toPascalCase(slotName)}`;

        const discovered = await walkSlotDir(
          join(dir, slotDir.name),
          segments,
          slotPrefixSnake,
          slotPrefixPascal,
        );

        const slotIndex = parallelSlots.length;
        parallelSlots.push({
          name: slotName,
          layoutIndex,
          baseSegments: [...segments],
          pascalId: slotPrefixPascal,
          fieldName: slotPrefixSnake,
          pages: discovered.pages,
          fallback: discovered.fallback,
        });
        ownedSlotIndices.push(slotIndex);
      }
    }

    // Discover optional route boundary files (`not-found`, `loading`, `error`).
    for (const spec of BOUNDARY_SPECS) {
      const boundaryEntry = await resolveRouteEntryFile(dir, spec.stem);
      if (!boundaryEntry) continue;
      validateRouteSegments(segments, dir);
      const boundaryRs = join(dir, `${spec.stem}.rs`);
      const contract = await loadUnitContract(
        boundaryRs,
        join(dir, ".draki", `${spec.stem}.gen.ts`),
      );
      const slug = fsSegmentsToSnake(fsSegments, "root");
      const pascal = fsSegmentsToPascal(fsSegments, "Root");
      const params = segments.filter(isParamSegment).map((s) => s.name);

      const ir = await evaluatePageFile({
        entry: boundaryEntry,
        kind: "page",
        params,
        ...targetEvalOpts,
      });

      const entry: RouteBoundaryEntry = {
        kind: spec.kind,
        segments: [...segments],
        fsSegments: [...fsSegments],
        tsxPath: boundaryEntry,
        ...(contract ? { rsPath: boundaryRs, contract } : {}),
        moduleName: `${spec.snakePrefix}_${slug}`,
        fieldName: `${spec.snakePrefix}_${slug}`,
        appMsgVariant: `${spec.pascalPrefix}${pascal}`,
        viewFnName: `view_${spec.snakePrefix}_${slug}`,
        params,
        layoutIndices: [...nextLayoutIndices],
        ir,
      };

      const boundaryBuckets: Record<RouteBoundaryKind, RouteBoundaryEntry[]> = {
        not_found: notFoundEntries,
        loading: loadingEntries,
        error: errorEntries,
      };
      boundaryBuckets[spec.kind].push(entry);
    }

    const pageEntry = await resolveRouteEntryFile(dir, "page");
    if (pageEntry) {
      validateRouteSegments(segments, dir);
      const pageRs = join(dir, "page.rs");
      const contract = await loadUnitContract(pageRs, join(dir, ".draki", "page.gen.ts"));
      const slug = segmentsToSnake(segments, "home");
      const variantName = segmentsToPascal(segments, "Home");
      const params = segments
        .filter(isParamSegment)
        .map((s) => s.name);

      const ir = await evaluatePageFile({
        entry: pageEntry,
        kind: "page",
        params,
        ...targetEvalOpts,
      });

      pages.push({
        segments: [...segments],
        fsSegments: [...fsSegments],
        tsxPath: pageEntry,
        ...(contract ? { rsPath: pageRs, contract } : {}),
        variantName,
        moduleName: `page_${slug}`,
        appMsgVariant: `Page${variantName}`,
        viewFnName: `view_page_${slug}`,
        params,
        layoutIndices: [...nextLayoutIndices],
        ir,
      });
    }

    const hasCatchAll = segments.some(isCatchAllSegment);

    for (const sub of normalSubdirs) {
      const parsed = parseDirSegment(sub.name);
      if (parsed.kind === "group") {
        await walk(
          join(dir, sub.name),
          segments,
          [...fsSegments, parsed],
          nextLayoutIndices,
        );
        continue;
      }
      if (hasCatchAll) {
        throw new StaticEvalError(
          `Catch-all segment must be the terminal segment of a route; nested segment "${sub.name}" is not allowed under ${dir}.`,
        );
      }
      const nextSegments = [...segments, parsed];
      validateRouteSegments(nextSegments, join(dir, sub.name));
      await walk(
        join(dir, sub.name),
        nextSegments,
        [...fsSegments, parsed],
        nextLayoutIndices,
      );
    }
  }

  await walk(absAppDir, [], [], []);

  if (pages.length === 0) {
    throw new StaticEvalError(`No page.tsx or page.mdx files found under ${absAppDir}.`);
  }

  // Detect duplicate effective URL patterns (including collisions across route groups).
  const seenPatterns = new Map<string, PageIrEntry>();
  for (const page of pages) {
    const key = routePatternKey(page.segments);
    const existing = seenPatterns.get(key);
    if (existing) {
      throw new StaticEvalError(
        `Duplicate route URL pattern "${formatRoutePattern(page.segments)}": "${existing.tsxPath}" and "${page.tsxPath}" resolve to the same URL.`,
      );
    }
    seenPatterns.set(key, page);
  }

  const seenLayoutFields = new Map<string, LayoutIrEntry>();
  for (const layout of layouts) {
    const existing = seenLayoutFields.get(layout.fieldName);
    if (existing) {
      throw new StaticEvalError(
        `Duplicate normalized layout identifier "${layout.fieldName}": "${existing.tsxPath}" and "${layout.tsxPath}" collide.`,
      );
    }
    seenLayoutFields.set(layout.fieldName, layout);
  }

  const seenBoundaryFields = new Map<string, RouteBoundaryEntry>();
  for (const boundary of [...notFoundEntries, ...loadingEntries, ...errorEntries]) {
    const existing = seenBoundaryFields.get(boundary.fieldName);
    if (existing) {
      throw new StaticEvalError(
        `Duplicate normalized route boundary identifier "${boundary.fieldName}": "${existing.tsxPath}" and "${boundary.tsxPath}" collide.`,
      );
    }
    seenBoundaryFields.set(boundary.fieldName, boundary);
  }

  const seenNotFoundPatterns = new Map<string, RouteBoundaryEntry>();
  for (const nf of notFoundEntries) {
    const key = routePatternKey(nf.segments);
    const existing = seenNotFoundPatterns.get(key);
    if (existing) {
      throw new StaticEvalError(
        `Duplicate not-found boundary for URL prefix "${formatRoutePattern(nf.segments)}": "${existing.tsxPath}" and "${nf.tsxPath}" resolve to the same prefix.`,
      );
    }
    seenNotFoundPatterns.set(key, nf);
  }

  pages.sort((a, b) => {
    const aRoot = a.segments.length === 0 ? 0 : 1;
    const bRoot = b.segments.length === 0 ? 0 : 1;
    return (
      aRoot - bRoot ||
      compareRouteSpecificity(a.segments, b.segments) ||
      compareAscii(a.variantName, b.variantName)
    );
  });

  const seen = new Set<string>();
  for (const page of pages) {
    if (seen.has(page.variantName)) {
      throw new StaticEvalError(
        `Duplicate generated Route variant "${page.variantName}" (from ${page.tsxPath}).`,
      );
    }
    seen.add(page.variantName);
  }

  return {
    appDir: absAppDir,
    layouts,
    pages,
    parallelSlots,
    notFoundEntries,
    loadingEntries,
    errorEntries,
  };
}
