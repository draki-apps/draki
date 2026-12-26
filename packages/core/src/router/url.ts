import {
  StaticEvalError,
  type FsRouteSegment,
  type MatchedRoute,
  type PageIrEntry,
  type ParsedUrl,
  type RouteSegment,
} from "../types.ts";

const PARAM_IDENT_RE = /^[a-z_][a-z0-9_]*$/;
const ROUTE_GROUP_RE = /^\([a-zA-Z0-9_-]+\)$/;

export function toSnakeCase(input: string): string {
  return input
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/-/g, "_")
    .toLowerCase();
}

export function toPascalCase(input: string): string {
  return input
    .split(/[-_]/)
    .filter((part) => part.length > 0)
    .map((part) => part[0]!.toUpperCase() + part.slice(1))
    .join("");
}

export function isParamSegment(seg: RouteSegment | FsRouteSegment): boolean {
  return (
    seg.kind === "dynamic" ||
    seg.kind === "catch_all" ||
    seg.kind === "optional_catch_all"
  );
}

export function isCatchAllSegment(seg: RouteSegment | FsRouteSegment): boolean {
  return seg.kind === "catch_all" || seg.kind === "optional_catch_all";
}

function segmentToSnakePart(seg: FsRouteSegment): string {
  switch (seg.kind) {
    case "group":
      return `group_${toSnakeCase(seg.name)}`;
    case "catch_all":
      return `catch_all_${toSnakeCase(seg.name)}`;
    case "optional_catch_all":
      return `optional_catch_all_${toSnakeCase(seg.name)}`;
    case "static":
    case "dynamic":
      return toSnakeCase(seg.name);
  }
}

function segmentToPascalPart(seg: FsRouteSegment): string {
  switch (seg.kind) {
    case "group":
      return `Group${toPascalCase(seg.name)}`;
    case "catch_all":
      return `CatchAll${toPascalCase(seg.name)}`;
    case "optional_catch_all":
      return `OptionalCatchAll${toPascalCase(seg.name)}`;
    case "static":
    case "dynamic":
      return toPascalCase(seg.name);
  }
}

export function fsSegmentsToSnake(segments: readonly FsRouteSegment[], rootDefault: string): string {
  if (segments.length === 0) return rootDefault;
  return segments.map(segmentToSnakePart).join("_");
}

export function fsSegmentsToPascal(segments: readonly FsRouteSegment[], rootDefault: string): string {
  if (segments.length === 0) return rootDefault;
  return segments.map(segmentToPascalPart).join("");
}

export function segmentsToSnake(segments: readonly RouteSegment[], rootDefault: string): string {
  return fsSegmentsToSnake(segments, rootDefault);
}

export function segmentsToPascal(segments: readonly RouteSegment[], rootDefault: string): string {
  return fsSegmentsToPascal(segments, rootDefault);
}

export function isFsSegmentPrefix(
  prefix: readonly FsRouteSegment[],
  full: readonly FsRouteSegment[],
): boolean {
  if (prefix.length > full.length) return false;
  return prefix.every(
    (seg, idx) => seg.kind === full[idx]!.kind && seg.name === full[idx]!.name,
  );
}

export function isSegmentPrefix(
  prefix: readonly RouteSegment[],
  full: readonly RouteSegment[],
): boolean {
  return isFsSegmentPrefix(prefix, full);
}

export function validateRouteSegments(
  segments: readonly RouteSegment[],
  context?: string,
): void {
  const seenParams = new Set<string>();
  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i]!;
    if (isCatchAllSegment(seg) && i !== segments.length - 1) {
      const label = seg.kind === "optional_catch_all" ? `[[...${seg.name}]]` : `[...${seg.name}]`;
      const where = context ? ` in ${context}` : "";
      throw new StaticEvalError(
        `Catch-all route segment "${label}" must be the terminal segment of a route${where}.`,
      );
    }
    if (isParamSegment(seg)) {
      if (!PARAM_IDENT_RE.test(seg.name)) {
        throw new StaticEvalError(`Invalid route parameter identifier "${seg.name}".`);
      }
      if (seenParams.has(seg.name)) {
        const where = context ? ` in ${context}` : "";
        throw new StaticEvalError(
          `Duplicate route parameter "${seg.name}"${where}. Route parameter names must be unique within a route.`,
        );
      }
      seenParams.add(seg.name);
    }
  }
}

function parseParamIdent(raw: string, errorMessage: string): string {
  const snake = toSnakeCase(raw);
  if (
    raw.length === 0 ||
    raw.includes(".") ||
    raw.includes("[") ||
    raw.includes("]") ||
    !PARAM_IDENT_RE.test(snake)
  ) {
    throw new StaticEvalError(errorMessage);
  }
  return snake;
}

export function parseDirSegment(name: string): FsRouteSegment {
  if (name.startsWith("[[") && name.endsWith("]]")) {
    if (!name.startsWith("[[...")) {
      throw new StaticEvalError(
        `Invalid optional catch-all route segment "${name}". Expected "[[...param]]".`,
      );
    }
    const snake = parseParamIdent(
      name.slice(5, -2),
      `Invalid optional catch-all route parameter segment "${name}".`,
    );
    return { kind: "optional_catch_all", name: snake };
  }

  if (name.startsWith("[") && name.endsWith("]")) {
    if (name.startsWith("[...")) {
      const snake = parseParamIdent(
        name.slice(4, -1),
        `Invalid catch-all route parameter segment "${name}".`,
      );
      return { kind: "catch_all", name: snake };
    }
    const inner = name.slice(1, -1);
    const snake = parseParamIdent(inner, `Invalid dynamic route parameter segment "[${inner}]".`);
    return { kind: "dynamic", name: snake };
  }

  if (name.includes("[") || name.includes("]")) {
    throw new StaticEvalError(`Invalid route segment "${name}". Unbalanced brackets.`);
  }

  if (name.startsWith("(") && name.endsWith(")")) {
    if (!ROUTE_GROUP_RE.test(name)) {
      throw new StaticEvalError(
        `Invalid route group directory "${name}". Group names must match /^[a-zA-Z0-9_-]+$/.`,
      );
    }
    return { kind: "group", name: name.slice(1, -1) };
  }

  if (name.startsWith("(") || name.endsWith(")")) {
    throw new StaticEvalError(`Invalid route group directory "${name}". Unbalanced parentheses.`);
  }

  return { kind: "static", name };
}

export function routePatternKey(segments: readonly RouteSegment[]): string {
  return segments
    .map((seg) => {
      switch (seg.kind) {
        case "static":
          return `s:${seg.name}`;
        case "dynamic":
          return "d:*";
        case "catch_all":
          return "c:*";
        case "optional_catch_all":
          return "o:*";
      }
    })
    .join("/");
}

export function formatRoutePattern(segments: readonly RouteSegment[]): string {
  if (segments.length === 0) return "/";
  return (
    "/" +
    segments
      .map((seg) => {
        switch (seg.kind) {
          case "static":
            return seg.name;
          case "dynamic":
            return `[${seg.name}]`;
          case "catch_all":
            return `[...${seg.name}]`;
          case "optional_catch_all":
            return `[[...${seg.name}]]`;
        }
      })
      .join("/")
  );
}

function compareAscii(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

function segmentSpecificityRank(seg: RouteSegment | undefined): number {
  if (!seg) return 3;
  switch (seg.kind) {
    case "static":
      return 5;
    case "dynamic":
      return 4;
    case "catch_all":
      return 2;
    case "optional_catch_all":
      return 1;
  }
}

function prefixSpecificityRank(seg: RouteSegment | undefined): number {
  if (!seg) return 1;
  switch (seg.kind) {
    case "static":
      return 5;
    case "dynamic":
      return 4;
    case "catch_all":
      return 3;
    case "optional_catch_all":
      return 2;
  }
}

/**
 * Total strict weak ordering for route specificity:
 * `static` > `dynamic` > exact end-of-route > `catch_all` > `optional_catch_all`.
 */
export function compareRouteSpecificity(
  a: readonly RouteSegment[],
  b: readonly RouteSegment[],
): number {
  const maxLen = Math.max(a.length, b.length);
  for (let i = 0; i < maxLen; i++) {
    const diff = segmentSpecificityRank(b[i]) - segmentSpecificityRank(a[i]);
    if (diff !== 0) return diff;
  }
  const minLen = Math.min(a.length, b.length);
  for (let i = 0; i < minLen; i++) {
    const nameDiff = compareAscii(a[i]!.name, b[i]!.name);
    if (nameDiff !== 0) return nameDiff;
  }
  return b.length - a.length;
}

/**
 * Strict weak ordering for boundary prefix specificity (`not-found.tsx`):
 * `static` > `dynamic` > `catch_all` > `optional_catch_all` > end-of-prefix,
 * so `docs/not-found.tsx` beats `[org]/[repo]/not-found.tsx` while `docs/guides/not-found.tsx` beats `docs/not-found.tsx`.
 */
export function comparePrefixSpecificity(
  a: readonly RouteSegment[],
  b: readonly RouteSegment[],
): number {
  const maxLen = Math.max(a.length, b.length);
  for (let i = 0; i < maxLen; i++) {
    const diff = prefixSpecificityRank(b[i]) - prefixSpecificityRank(a[i]);
    if (diff !== 0) return diff;
  }
  const minLen = Math.min(a.length, b.length);
  for (let i = 0; i < minLen; i++) {
    const nameDiff = compareAscii(a[i]!.name, b[i]!.name);
    if (nameDiff !== 0) return nameDiff;
  }
  return b.length - a.length;
}

export function parseHrefUrl(href: string): ParsedUrl {
  const trimmed = href.trim();
  const hashIdx = trimmed.indexOf("#");
  const beforeHash = hashIdx === -1 ? trimmed : trimmed.slice(0, hashIdx);
  const hash = hashIdx === -1 ? undefined : trimmed.slice(hashIdx + 1);

  const queryIdx = beforeHash.indexOf("?");
  const rawPath = queryIdx === -1 ? beforeHash : beforeHash.slice(0, queryIdx);
  const rawQuery = queryIdx === -1 ? "" : beforeHash.slice(queryIdx + 1);

  const stripped = rawPath.replace(/\/+$/, "");
  const pathname = stripped.length === 0 ? "/" : stripped;

  const query: Array<[string, string]> = [];
  if (rawQuery.length > 0) {
    for (const pair of rawQuery.split("&")) {
      if (!pair) continue;
      const eqIdx = pair.indexOf("=");
      if (eqIdx === -1) {
        query.push([pair, ""]);
      } else {
        query.push([pair.slice(0, eqIdx), pair.slice(eqIdx + 1)]);
      }
    }
  }

  return { pathname, query, hash };
}

function matchFixedSegments(
  segs: readonly RouteSegment[],
  parts: readonly string[],
  count: number,
  params: Array<[string, string]>,
): boolean {
  for (let i = 0; i < count; i++) {
    const seg = segs[i]!;
    const part = parts[i]!;
    if (seg.kind === "static") {
      if (seg.name !== part) return false;
    } else {
      if (part.length === 0) return false;
      params.push([seg.name, part]);
    }
  }
  return true;
}

export function matchHrefToRoute(
  href: string,
  pages: Pick<PageIrEntry, "segments" | "variantName">[],
): MatchedRoute | null {
  const { pathname } = parseHrefUrl(href);
  const trimmed = pathname.replace(/^\/+|\/+$/g, "");
  const parts = trimmed.length === 0 ? [] : trimmed.split("/");

  const sorted = [...pages].sort((a, b) => compareRouteSpecificity(a.segments, b.segments));

  for (const page of sorted) {
    const segs = page.segments;
    const last = segs[segs.length - 1];
    const params: Array<[string, string]> = [];

    if (last && isCatchAllSegment(last)) {
      const prefixLen = segs.length - 1;
      if (last.kind === "catch_all" && parts.length < prefixLen + 1) continue;
      if (last.kind === "optional_catch_all" && parts.length < prefixLen) continue;
      if (!matchFixedSegments(segs, parts, prefixLen, params)) continue;
      const rest = parts.slice(prefixLen);
      if (rest.some((p) => p.length === 0)) continue;
      params.push([last.name, rest.join("/")]);
      return { variantName: page.variantName, params };
    }

    if (segs.length !== parts.length) continue;
    if (matchFixedSegments(segs, parts, segs.length, params)) {
      return { variantName: page.variantName, params };
    }
  }

  return null;
}
