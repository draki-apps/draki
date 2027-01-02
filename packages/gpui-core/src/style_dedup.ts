/**
 * Global frequency-based GPUI style-chain deduplicator.
 *
 * Repeated static Tailwind/widget builder chains (such as MDX prose paragraphs,
 * headings, list rows, table cells, badges, and cards) are wrapped with self-delimited
 * sentinels during single-pass view emission. Once the entire `AppIrTree` has been
 * emitted, chains that occur `>= MIN_HOIST_COUNT` times and yield positive net byte
 * savings are hoisted into `#[inline] fn __draki_st_<K><E: gpui::Styled>(...) -> E`
 * helpers, while infrequent chains expand back to their exact inline method chain
 * with zero overhead.
 *
 * Hoisted style helpers wrap only the element constructor head *before* any
 * `.child(...)` / `.children(...)` calls so child subtrees stay in a flat method
 * chain (avoiding extra indentation and exponential `rustfmt` call-argument wrapping).
 */

const MIN_CHAIN_LENGTH = 44;
const MIN_HOIST_COUNT = 3;
const MIN_NET_BYTE_SAVINGS = 64;

interface GpuiStyleSite {
  chain: string;
  usesDark: boolean;
}

interface GpuiStyleBucket {
  chain: string;
  usesDark: boolean;
  count: number;
  helperName?: string;
}

const SENTINEL_RE = /\x00G(S|M|E)_(\d+)(?::__draki_dark)?\x00/g;

function findFirstTopLevelChildCall(expr: string): number {
  let depth = 0;
  let inStr = false;
  let escaped = false;
  for (let i = 0; i < expr.length; i++) {
    const ch = expr[i]!;
    if (inStr) {
      if (escaped) {
        escaped = false;
      } else if (ch === "\\") {
        escaped = true;
      } else if (ch === '"') {
        inStr = false;
      }
      continue;
    }
    if (ch === '"') {
      inStr = true;
      continue;
    }
    if (depth === 0 && ch === ".") {
      if (expr.startsWith(".child(", i) || expr.startsWith(".children(", i)) {
        return i;
      }
    }
    if (ch === "(" || ch === "[" || ch === "{") {
      depth++;
    } else if (ch === ")" || ch === "]" || ch === "}") {
      depth = Math.max(0, depth - 1);
    }
  }
  return -1;
}

export class GpuiStylePool {
  private readonly sites: GpuiStyleSite[] = [];
  private readonly buckets = new Map<string, GpuiStyleBucket>();
  private finalized = false;
  private readonly emittedDefs: string[] = [];

  /**
   * Wraps `baseExpr` + `styleChain` in deferred sentinels when `baseExpr` is a
   * `gpui::div()` builder and `styleChain` is pure static `gpui::Styled` methods.
   */
  public wrapCandidate(baseExpr: string, styleChain: string): string {
    if (
      styleChain.length < MIN_CHAIN_LENGTH ||
      !baseExpr.startsWith("gpui::div()") ||
      /\bcx\b/.test(styleChain)
    ) {
      return `${baseExpr}${styleChain}`;
    }

    const usesDark = /\b__draki_dark\b/.test(styleChain);
    const siteId = this.sites.length;
    this.sites.push({ chain: styleChain, usesDark });

    let bucket = this.buckets.get(styleChain);
    if (!bucket) {
      bucket = { chain: styleChain, usesDark, count: 0 };
      this.buckets.set(styleChain, bucket);
    }
    bucket.count += 1;

    const childIdx = findFirstTopLevelChildCall(baseExpr);
    const head = childIdx >= 0 ? baseExpr.slice(0, childIdx) : baseExpr;
    const tail = childIdx >= 0 ? baseExpr.slice(childIdx) : "";
    const midTag = usesDark
      ? `\x00GM_${siteId}:__draki_dark\x00`
      : `\x00GM_${siteId}\x00`;
    return `\x00GS_${siteId}\x00${head}${midTag}${tail}\x00GE_${siteId}\x00`;
  }

  private ensureFinalized(): void {
    if (this.finalized) return;
    this.finalized = true;

    // Sort deterministically by descending byte savings, breaking ties lexicographically.
    const candidates: Array<{ bucket: GpuiStyleBucket; savings: number }> = [];
    for (const bucket of this.buckets.values()) {
      if (bucket.count < MIN_HOIST_COUNT) continue;
      const callOverhead = bucket.usesDark ? 29 : 14;
      const defOverhead = (bucket.usesDark ? 92 : 72) + bucket.chain.length;
      const inlineBytes = bucket.count * bucket.chain.length;
      const hoistedBytes = defOverhead + bucket.count * callOverhead;
      const savings = inlineBytes - hoistedBytes;
      if (savings >= MIN_NET_BYTE_SAVINGS) {
        candidates.push({ bucket, savings });
      }
    }

    candidates.sort((a, b) =>
      b.savings !== a.savings
        ? b.savings - a.savings
        : a.bucket.chain < b.bucket.chain
          ? -1
          : a.bucket.chain > b.bucket.chain
            ? 1
            : 0,
    );

    for (let idx = 0; idx < candidates.length; idx++) {
      const { bucket } = candidates[idx]!;
      const fnName = `__draki_st_${idx}`;
      bucket.helperName = fnName;
      const params = bucket.usesDark ? "el: E, __draki_dark: bool" : "el: E";
      this.emittedDefs.push(
        [
          "#[inline]",
          `fn ${fnName}<E: gpui::Styled>(${params}) -> E {`,
          `    el${bucket.chain}`,
          "}",
        ].join("\n"),
      );
    }
  }

  /** Resolves all deferred style sentinels in `code` into helper calls or inline chains. */
  public resolveCode(code: string): string {
    if (!code.includes("\x00G")) return code;
    this.ensureFinalized();
    return code.replace(SENTINEL_RE, (_full, kind: string, rawId: string) => {
      const site = this.sites[Number(rawId)];
      if (!site) return "";
      const bucket = this.buckets.get(site.chain);
      const helperName = bucket?.helperName;
      if (helperName) {
        if (kind === "S") return `${helperName}(`;
        if (kind === "M") return site.usesDark ? ", __draki_dark)" : ")";
        return "";
      }
      if (kind === "E") return site.chain;
      return "";
    });
  }

  /** Returns hoisted `#[inline] fn __draki_st_<K>` definitions (empty when none qualified). */
  public emitHelperDefinitions(): string[] {
    this.ensureFinalized();
    return this.emittedDefs;
  }
}
