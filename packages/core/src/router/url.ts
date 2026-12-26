import {
  StaticEvalError,
  type MatchedRoute,
  type PageIrEntry,
  type ParsedUrl,
  type RouteSegment,
} from "../types.ts";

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

export function segmentsToSnake(segments: RouteSegment[], rootDefault: string): string {
  if (segments.length === 0) return rootDefault;
  return segments.map((s) => toSnakeCase(s.name)).join("_");
}

export function segmentsToPascal(segments: RouteSegment[], rootDefault: string): string {
  if (segments.length === 0) return rootDefault;
  return segments.map((s) => toPascalCase(s.name)).join("");
}

export function isSegmentPrefix(prefix: RouteSegment[], full: RouteSegment[]): boolean {
  if (prefix.length > full.length) return false;
  return prefix.every(
    (seg, idx) => seg.kind === full[idx]!.kind && seg.name === full[idx]!.name,
  );
}

export function parseDirSegment(name: string): RouteSegment {
  if (name.startsWith("[") && name.endsWith("]")) {
    const inner = name.slice(1, -1);
    const snake = toSnakeCase(inner);
    if (!/^[a-z_][a-z0-9_]*$/.test(snake)) {
      throw new StaticEvalError(`Invalid dynamic route parameter segment "[${inner}]".`);
    }
    return { kind: "dynamic", name: snake };
  }
  return { kind: "static", name };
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

export function matchHrefToRoute(
  href: string,
  pages: Pick<PageIrEntry, "segments" | "variantName">[],
): MatchedRoute | null {
  const { pathname } = parseHrefUrl(href);
  const trimmed = pathname.replace(/^\/+|\/+$/g, "");
  const parts = trimmed.length === 0 ? [] : trimmed.split("/");

  let best: { score: number; matched: MatchedRoute } | null = null;

  for (const page of pages) {
    if (page.segments.length !== parts.length) continue;

    let staticScore = 0;
    const params: Array<[string, string]> = [];
    let ok = true;

    for (let i = 0; i < page.segments.length; i++) {
      const seg = page.segments[i]!;
      const part = parts[i]!;
      if (seg.kind === "static") {
        if (seg.name === part) {
          staticScore += 1;
        } else {
          ok = false;
          break;
        }
      } else {
        if (part.length === 0) {
          ok = false;
          break;
        }
        params.push([seg.name, part]);
      }
    }

    if (ok && (!best || staticScore > best.score)) {
      best = {
        score: staticScore,
        matched: { variantName: page.variantName, params },
      };
    }
  }

  return best?.matched ?? null;
}
