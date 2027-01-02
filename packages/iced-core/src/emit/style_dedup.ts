/**
 * Global frequency-based Iced font & non-capturing style closure deduplicator.
 *
 * Hoists repeated `iced::Font { ... }` structs into `const __DRAKI_FONT_<K>: iced::Font`
 * and repeated non-capturing `.style(|...| ...)` closures on `Text`, `RichText`,
 * `Container`, `Button`, `Link`, `Svg`, and `Input` into shared module-level style
 * functions (`__draki_txt_st_<K>`, `__draki_box_st_<K>`, `__draki_btn_st_<K>`,
 * `__draki_svg_st_<K>`, `__draki_inp_st_<K>`) when used `>= MIN_HOIST_COUNT` times
 * with positive net byte savings.
 *
 * Infrequent styles (`< MIN_HOIST_COUNT`) expand back to their exact inline Rust
 * expressions so small views and unit tests remain byte-for-byte unchanged.
 */

const MIN_HOIST_COUNT = 3;
const MIN_NET_BYTE_SAVINGS = 48;

type IcedDedupKind = "FONT" | "TXT" | "BOX" | "BTN" | "SVG" | "INP";

interface IcedDedupSite {
  kind: IcedDedupKind;
  key: string;
  inlineExpr: string;
}

interface IcedDedupBucket {
  kind: IcedDedupKind;
  key: string;
  inlineExpr: string;
  body: string;
  usesTheme: boolean;
  usesStatus: boolean;
  count: number;
  helperIdent?: string;
}

const ICED_SENTINEL_RE = /\x00I(FONT|TXT|BOX|BTN|SVG|INP)_(\d+)\x00/g;

export class IcedStylePool {
  private readonly sites: IcedDedupSite[] = [];
  private readonly buckets = new Map<string, IcedDedupBucket>();
  private finalized = false;
  private readonly emittedDefs: string[] = [];

  private record(
    kind: IcedDedupKind,
    inlineExpr: string,
    body: string,
    usesTheme: boolean,
    usesStatus: boolean,
  ): string {
    const key = `${kind}:${usesTheme ? "1" : "0"}:${usesStatus ? "1" : "0"}:${body}`;
    const siteId = this.sites.length;
    this.sites.push({ kind, key, inlineExpr });

    let bucket = this.buckets.get(key);
    if (!bucket) {
      bucket = {
        kind,
        key,
        inlineExpr,
        body,
        usesTheme,
        usesStatus,
        count: 0,
      };
      this.buckets.set(key, bucket);
    }
    bucket.count += 1;
    return `\x00I${kind}_${siteId}\x00`;
  }

  /** Interns a static `iced::Font { ... }` literal expression. */
  public internFont(fontExpr: string): string {
    if (fontExpr.length < 40) return fontExpr;
    return this.record("FONT", fontExpr, fontExpr, false, false);
  }

  /** Interns a non-capturing `Text` / `RichText` style closure argument inside `.style(...)`. */
  public internTextStyle(inlineClosure: string, body: string, usesTheme: boolean): string {
    if (inlineClosure.length < 48) return inlineClosure;
    return this.record("TXT", inlineClosure, body, usesTheme, false);
  }

  /** Interns a non-capturing `Container` style closure argument inside `.style(...)`. */
  public internContainerStyle(inlineClosure: string, body: string, usesTheme: boolean): string {
    if (inlineClosure.length < 48) return inlineClosure;
    return this.record("BOX", inlineClosure, body, usesTheme, false);
  }

  /** Interns a non-capturing `Button` / `Link` style closure argument inside `.style(...)`. */
  public internButtonStyle(
    inlineClosure: string,
    body: string,
    usesTheme: boolean,
    usesStatus: boolean,
  ): string {
    if (inlineClosure.length < 48) return inlineClosure;
    return this.record("BTN", inlineClosure, body, usesTheme, usesStatus);
  }

  /** Interns a non-capturing `Svg` style closure argument inside `.style(...)`. */
  public internSvgStyle(
    inlineClosure: string,
    body: string,
    usesTheme: boolean,
    usesStatus = false,
  ): string {
    if (inlineClosure.length < 48) return inlineClosure;
    return this.record("SVG", inlineClosure, body, usesTheme, usesStatus);
  }

  /** Interns a non-capturing `Input` (`text_input`) style closure argument inside `.style(...)`. */
  public internInputStyle(
    inlineClosure: string,
    body: string,
    usesTheme: boolean,
    usesStatus: boolean,
  ): string {
    if (inlineClosure.length < 48) return inlineClosure;
    return this.record("INP", inlineClosure, body, usesTheme, usesStatus);
  }

  private ensureFinalized(): void {
    if (this.finalized) return;
    this.finalized = true;

    const candidates: Array<{ bucket: IcedDedupBucket; savings: number }> = [];
    for (const bucket of this.buckets.values()) {
      if (bucket.count < MIN_HOIST_COUNT) continue;
      const identLen = 17; // `__draki_btn_st_NN` / `__DRAKI_FONT_NN`
      const defOverhead =
        bucket.kind === "FONT"
          ? 56 + bucket.body.length
          : bucket.kind === "BTN" || bucket.kind === "SVG" || bucket.kind === "INP"
            ? 145 + bucket.body.length
            : 105 + bucket.body.length;
      const inlineBytes = bucket.count * bucket.inlineExpr.length;
      const hoistedBytes = defOverhead + bucket.count * identLen;
      const savings = inlineBytes - hoistedBytes;
      if (savings >= MIN_NET_BYTE_SAVINGS) {
        candidates.push({ bucket, savings });
      }
    }

    candidates.sort((a, b) =>
      b.savings !== a.savings
        ? b.savings - a.savings
        : a.bucket.key < b.bucket.key
          ? -1
          : a.bucket.key > b.bucket.key
            ? 1
            : 0,
    );

    let fontIdx = 0;
    let txtIdx = 0;
    let boxIdx = 0;
    let btnIdx = 0;
    let svgIdx = 0;
    let inpIdx = 0;

    for (const { bucket } of candidates) {
      if (bucket.kind === "FONT") {
        const ident = `__DRAKI_FONT_${fontIdx++}`;
        bucket.helperIdent = ident;
        this.emittedDefs.push(`#[allow(dead_code)]\nconst ${ident}: iced::Font = ${bucket.body};`);
      } else if (bucket.kind === "TXT") {
        const ident = `__draki_txt_st_${txtIdx++}`;
        bucket.helperIdent = ident;
        const tp = bucket.usesTheme ? "theme" : "_theme";
        this.emittedDefs.push(
          `#[allow(dead_code)]\nfn ${ident}(${tp}: &iced::Theme) -> iced::widget::text::Style {\n    ${bucket.body}\n}`,
        );
      } else if (bucket.kind === "BOX") {
        const ident = `__draki_box_st_${boxIdx++}`;
        bucket.helperIdent = ident;
        const tp = bucket.usesTheme ? "theme" : "_theme";
        this.emittedDefs.push(
          `#[allow(dead_code)]\nfn ${ident}(${tp}: &iced::Theme) -> iced::widget::container::Style {\n    ${bucket.body}\n}`,
        );
      } else if (bucket.kind === "SVG") {
        const ident = `__draki_svg_st_${svgIdx++}`;
        bucket.helperIdent = ident;
        const tp = bucket.usesTheme ? "theme" : "_theme";
        const sp = bucket.usesStatus ? "status" : "_status";
        this.emittedDefs.push(
          `#[allow(dead_code)]\nfn ${ident}(${tp}: &iced::Theme, ${sp}: iced::widget::svg::Status) -> iced::widget::svg::Style {\n    ${bucket.body}\n}`,
        );
      } else if (bucket.kind === "INP") {
        const ident = `__draki_inp_st_${inpIdx++}`;
        bucket.helperIdent = ident;
        const tp = bucket.usesTheme ? "theme" : "_theme";
        const sp = bucket.usesStatus ? "status" : "_status";
        this.emittedDefs.push(
          `#[allow(dead_code)]\nfn ${ident}(${tp}: &iced::Theme, ${sp}: iced::widget::text_input::Status) -> iced::widget::text_input::Style {\n    ${bucket.body}\n}`,
        );
      } else {
        const ident = `__draki_btn_st_${btnIdx++}`;
        bucket.helperIdent = ident;
        const tp = bucket.usesTheme ? "theme" : "_theme";
        const sp = bucket.usesStatus ? "status" : "_status";
        this.emittedDefs.push(
          `#[allow(dead_code)]\nfn ${ident}(${tp}: &iced::Theme, ${sp}: iced::widget::button::Status) -> iced::widget::button::Style {\n    ${bucket.body}\n}`,
        );
      }
    }
  }

  public resolveCode(code: string): string {
    if (!code.includes("\x00I")) return code;
    this.ensureFinalized();
    return code.replace(ICED_SENTINEL_RE, (_full, _kind: string, rawId: string) => {
      const site = this.sites[Number(rawId)];
      if (!site) return "";
      const bucket = this.buckets.get(site.key);
      return bucket?.helperIdent ?? site.inlineExpr;
    });
  }

  public emitHelperDefinitions(): string[] {
    this.ensureFinalized();
    return this.emittedDefs;
  }
}
