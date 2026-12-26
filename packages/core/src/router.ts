import { mkdir, readdir, readFile, stat, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { generateContractTs, parseRustContract } from "./contract.ts";
import { evaluatePageFile } from "./eval.ts";
import {
  isSegmentPrefix,
  matchHrefToRoute,
  parseDirSegment,
  parseHrefUrl,
  segmentsToPascal,
  segmentsToSnake,
  toPascalCase,
  toSnakeCase,
} from "./router/url.ts";
import {
  StaticEvalError,
  type AppIrTree,
  type LayoutIrEntry,
  type PageIrEntry,
  type ParallelSlotEntry,
  type RouteSegment,
  type RustContractSpec,
  type SlotFallbackEntry,
  type SlotRoutePageEntry,
} from "./types.ts";

export {
  matchHrefToRoute,
  parseHrefUrl,
  toPascalCase,
  toSnakeCase,
};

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
  stem: "page" | "default",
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

export async function discoverAndEvaluateAppTree(
  appDir: string,
): Promise<AppIrTree> {
  const absAppDir = resolve(appDir);
  if (!(await isDir(absAppDir))) {
    throw new StaticEvalError(`App directory does not exist: ${absAppDir}`);
  }

  const layouts: LayoutIrEntry[] = [];
  const pages: PageIrEntry[] = [];
  const parallelSlots: ParallelSlotEntry[] = [];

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
        .filter((s) => s.kind === "dynamic")
        .map((s) => s.name);

      const ir = await evaluatePageFile({
        entry: defaultEntry,
        kind: "page",
        params: baseParams,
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
        const pageRs = join(dir, "page.rs");
        const contract = await loadUnitContract(pageRs, join(dir, ".draki", "page.gen.ts"));
        const pageSlug = segmentsToSnake(segments, "home");
        const variantName = segmentsToPascal(segments, "Home");
        const params = segments
          .filter((s) => s.kind === "dynamic")
          .map((s) => s.name);

        const ir = await evaluatePageFile({
          entry: pageEntry,
          kind: "page",
          params,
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
        .sort((a, b) => a.name.localeCompare(b.name));

      for (const sub of subdirs) {
        if (sub.name.startsWith("@")) {
          throw new StaticEvalError(
            `Nested parallel route slot "${sub.name}" inside ${dir} is not supported yet.`,
          );
        }
        await walkSlotPages(join(dir, sub.name), [...segments, parseDirSegment(sub.name)]);
      }
    }

    await walkSlotPages(slotDir, slotBaseSegments);

    slotPages.sort((a, b) => {
      const aStatic = a.segments.filter((s) => s.kind === "static").length;
      const bStatic = b.segments.filter((s) => s.kind === "static").length;
      return (
        bStatic - aStatic ||
        b.segments.length - a.segments.length ||
        a.variantName.localeCompare(b.variantName)
      );
    });

    return { pages: slotPages, fallback };
  }

  async function walk(dir: string, segments: RouteSegment[]): Promise<void> {
    const entries = await readdir(dir, { withFileTypes: true });
    const slotDirs = entries
      .filter((e) => e.isDirectory() && e.name.startsWith("@"))
      .sort((a, b) => a.name.localeCompare(b.name));
    const normalSubdirs = entries
      .filter((e) => e.isDirectory() && !e.name.startsWith(".") && !e.name.startsWith("@"))
      .sort((a, b) => a.name.localeCompare(b.name));

    const layoutTsx = join(dir, "layout.tsx");
    const hasLayout = await isFile(layoutTsx);

    if (slotDirs.length > 0 && !hasLayout) {
      throw new StaticEvalError(
        `Parallel route directories (${slotDirs.map((d) => d.name).join(", ")}) in ${dir} require a sibling layout.tsx.`,
      );
    }

    if (hasLayout) {
      const layoutRs = join(dir, "layout.rs");
      const contract = await loadUnitContract(layoutRs, join(dir, ".draki", "layout.gen.ts"));
      const slug = segmentsToSnake(segments, "root");
      const pascal = segmentsToPascal(segments, "Root");
      const layoutParams = segments
        .filter((s) => s.kind === "dynamic")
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
      });

      const layoutIndex = layouts.length;
      const ownedSlotIndices: number[] = [];

      layouts.push({
        segments: [...segments],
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

    const pageEntry = await resolveRouteEntryFile(dir, "page");
    if (pageEntry) {
      const pageRs = join(dir, "page.rs");
      const contract = await loadUnitContract(pageRs, join(dir, ".draki", "page.gen.ts"));
      const slug = segmentsToSnake(segments, "home");
      const variantName = segmentsToPascal(segments, "Home");
      const params = segments
        .filter((s) => s.kind === "dynamic")
        .map((s) => s.name);

      const ir = await evaluatePageFile({
        entry: pageEntry,
        kind: "page",
        params,
      });

      pages.push({
        segments: [...segments],
        tsxPath: pageEntry,
        ...(contract ? { rsPath: pageRs, contract } : {}),
        variantName,
        moduleName: `page_${slug}`,
        appMsgVariant: `Page${variantName}`,
        viewFnName: `view_page_${slug}`,
        params,
        layoutIndices: [],
        ir,
      });
    }

    for (const sub of normalSubdirs) {
      await walk(join(dir, sub.name), [...segments, parseDirSegment(sub.name)]);
    }
  }

  await walk(absAppDir, []);

  if (pages.length === 0) {
    throw new StaticEvalError(`No page.tsx or page.mdx files found under ${absAppDir}.`);
  }

  pages.sort((a, b) => {
    const aRoot = a.segments.length === 0 ? 0 : 1;
    const bRoot = b.segments.length === 0 ? 0 : 1;
    return aRoot - bRoot || a.variantName.localeCompare(b.variantName);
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

  for (const page of pages) {
    page.layoutIndices = layouts
      .map((layout, idx) => ({ idx, depth: layout.segments.length, layout }))
      .filter(({ layout }) => isSegmentPrefix(layout.segments, page.segments))
      .sort((a, b) => a.depth - b.depth)
      .map(({ idx }) => idx);
  }

  return { appDir: absAppDir, layouts, pages, parallelSlots };
}
