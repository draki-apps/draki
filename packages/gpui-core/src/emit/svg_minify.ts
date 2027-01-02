/**
 * Compile-time static SVG XML minifier for `SVG_ICON_*` byte literals.
 *
 * Strips UTF-8 BOM, XML declarations (`<?xml ...?>`), simple `<!DOCTYPE ...>` declarations,
 * XML comments (`<!-- ... -->`), inter-tag whitespace outside text-bearing elements
 * (`<text>`, `<tspan>`, `<textPath>`, `<style>`, `<script>`, `xml:space="preserve"`),
 * redundant tag attribute spacing, and multi-line whitespace inside geometry/presentation
 * attributes (`d`, `points`, `viewBox`, `transform`, `class`, `style`, etc.).
 *
 * Already-minimal SVGs (e.g. `<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>`)
 * remain byte-for-byte identical so existing SHA-256 `SVG_ICON_<H8>` symbols stay stable.
 */

const PRESERVE_TEXT_TAGS: ReadonlySet<string> = new Set([
  "text",
  "tspan",
  "textpath",
  "style",
  "script",
  "pre",
  "title",
  "desc",
  "foreignobject",
]);

const COLLAPSE_WS_ATTRS: ReadonlySet<string> = new Set([
  "d",
  "points",
  "viewbox",
  "transform",
  "gradienttransform",
  "patterntransform",
  "class",
  "style",
  "stroke-dasharray",
  "values",
  "keytimes",
  "keysplines",
  "enable-background",
  "preserveaspectratio",
]);

function isAsciiWs(ch: string): boolean {
  return ch === " " || ch === "\n" || ch === "\r" || ch === "\t";
}

function minifyTag(rawTag: string): {
  minified: string;
  tagName: string;
  isClosing: boolean;
  isSelfClosing: boolean;
  xmlSpacePreserve: boolean;
  xmlSpaceDefault: boolean;
} {
  // Fast path for closing tags: `</foo   >` -> `</foo>`
  if (rawTag.startsWith("</")) {
    const inner = rawTag.slice(2, -1).trim();
    return {
      minified: `</${inner}>`,
      tagName: inner.toLowerCase(),
      isClosing: true,
      isSelfClosing: false,
      xmlSpacePreserve: false,
      xmlSpaceDefault: false,
    };
  }

  const len = rawTag.length;
  let i = 1; // skip '<'
  while (i < len - 1 && isAsciiWs(rawTag[i]!)) i++;

  const nameStart = i;
  while (
    i < len - 1 &&
    !isAsciiWs(rawTag[i]!) &&
    rawTag[i] !== "/" &&
    rawTag[i] !== ">"
  ) {
    i++;
  }
  const rawName = rawTag.slice(nameStart, i);
  const tagName = rawName.toLowerCase();

  let out = `<${rawName}`;
  let pendingSpace = false;
  let currentAttr = "";
  let xmlSpacePreserve = false;
  let xmlSpaceDefault = false;
  let isSelfClosing = false;

  while (i < len - 1) {
    const ch = rawTag[i]!;
    if (isAsciiWs(ch)) {
      pendingSpace = true;
      i++;
      continue;
    }
    if (ch === "/" && i + 1 === len - 1) {
      isSelfClosing = true;
      i++;
      break;
    }
    if (ch === "=") {
      pendingSpace = false;
      out += "=";
      i++;
      while (i < len - 1 && isAsciiWs(rawTag[i]!)) i++;
      if (i < len - 1 && (rawTag[i] === '"' || rawTag[i] === "'")) {
        const quote = rawTag[i]!;
        i++;
        const valStart = i;
        while (i < len - 1 && rawTag[i] !== quote) i++;
        const rawVal = rawTag.slice(valStart, i);
        if (i < len - 1 && rawTag[i] === quote) i++;

        const attrLower = currentAttr.toLowerCase();
        let cleanVal: string;
        if (COLLAPSE_WS_ATTRS.has(attrLower)) {
          cleanVal = rawVal.replace(/[\t\r\n ]+/g, " ").trim();
        } else {
          cleanVal = rawVal.replace(/[\t\r\n]+/g, " ");
        }
        if (attrLower === "xml:space") {
          const trimmed = cleanVal.trim();
          if (trimmed === "preserve") xmlSpacePreserve = true;
          else if (trimmed === "default") xmlSpaceDefault = true;
        }
        out += `${quote}${cleanVal}${quote}`;
        currentAttr = "";
        pendingSpace = false;
        continue;
      }
      continue;
    }

    // Attribute name or bare token inside tag
    if (pendingSpace) {
      out += " ";
      pendingSpace = false;
    }
    const tokStart = i;
    while (
      i < len - 1 &&
      !isAsciiWs(rawTag[i]!) &&
      rawTag[i] !== "=" &&
      !(rawTag[i] === "/" && i + 1 === len - 1)
    ) {
      i++;
    }
    currentAttr = rawTag.slice(tokStart, i);
    out += currentAttr;
  }

  out += isSelfClosing ? "/>" : ">";
  return {
    minified: out,
    tagName,
    isClosing: false,
    isSelfClosing,
    xmlSpacePreserve,
    xmlSpaceDefault,
  };
}

export function minifySvgXml(rawXml: string): string {
  const src = rawXml.replace(/^\uFEFF/, "").trim();
  if (src.length === 0) return src;

  let out = "";
  const preserveStack: boolean[] = [];
  let i = 0;
  const n = src.length;

  while (i < n) {
    if (src[i] === "<") {
      // 1. XML comment `<!-- ... -->`
      if (src.startsWith("<!--", i)) {
        const end = src.indexOf("-->", i + 4);
        if (end === -1) break;
        i = end + 3;
        continue;
      }

      // 2. CDATA `<![CDATA[ ... ]]>` (preserve verbatim)
      if (src.startsWith("<![CDATA[", i)) {
        const end = src.indexOf("]]>", i + 9);
        if (end === -1) {
          out += src.slice(i);
          break;
        }
        out += src.slice(i, end + 3);
        i = end + 3;
        continue;
      }

      // 3. XML declaration / processing instruction `<?xml ...?>`
      if (src.startsWith("<?", i)) {
        const end = src.indexOf("?>", i + 2);
        if (end === -1) break;
        const header = src.slice(i + 2, i + 6).toLowerCase();
        if (header.startsWith("xml") && (header.length === 3 || isAsciiWs(header[3]!) || header[3] === "?")) {
          i = end + 2;
          continue;
        }
        out += src.slice(i, end + 2);
        i = end + 2;
        continue;
      }

      // 4. Simple `<!DOCTYPE ...>` without internal entity `[...]` subset
      if (src.slice(i, i + 9).toUpperCase() === "<!DOCTYPE") {
        let j = i + 9;
        let hasInternalSubset = false;
        let quote: string | null = null;
        while (j < n) {
          const c = src[j]!;
          if (quote) {
            if (c === quote) quote = null;
          } else if (c === '"' || c === "'") {
            quote = c;
          } else if (c === "[") {
            hasInternalSubset = true;
            break;
          } else if (c === ">") {
            break;
          }
          j++;
        }
        if (!hasInternalSubset && j < n && src[j] === ">") {
          i = j + 1;
          continue;
        }
        // Preserve doctype with internal entity subset up to closing `]>`.
        const subsetClose = src.indexOf("]>", j);
        if (subsetClose !== -1) {
          out += src.slice(i, subsetClose + 2);
          i = subsetClose + 2;
          continue;
        }
      }

      // 5. Regular element tag `<...>` (scan respecting quoted attributes)
      let j = i + 1;
      let quote: string | null = null;
      while (j < n) {
        const c = src[j]!;
        if (quote) {
          if (c === quote) quote = null;
        } else if (c === '"' || c === "'") {
          quote = c;
        } else if (c === ">") {
          break;
        }
        j++;
      }
      if (j >= n) {
        out += src.slice(i);
        break;
      }

      const rawTag = src.slice(i, j + 1);
      i = j + 1;
      const parsed = minifyTag(rawTag);
      out += parsed.minified;

      if (parsed.isClosing) {
        preserveStack.pop();
      } else if (!parsed.isSelfClosing) {
        const parentPreserves = preserveStack[preserveStack.length - 1] === true;
        const thisPreserves =
          !parsed.xmlSpaceDefault &&
          (PRESERVE_TEXT_TAGS.has(parsed.tagName) || parsed.xmlSpacePreserve || parentPreserves);
        preserveStack.push(thisPreserves);
      }
      continue;
    }

    // Text run up to next '<'
    const nextLt = src.indexOf("<", i);
    const textChunk = nextLt === -1 ? src.slice(i) : src.slice(i, nextLt);
    i = nextLt === -1 ? n : nextLt;

    if (preserveStack[preserveStack.length - 1] === true) {
      out += textChunk;
    } else if (!/^[ \t\r\n]+$/.test(textChunk)) {
      out += textChunk.replace(/^[ \t\r\n]+|[ \t\r\n]+$/g, " ");
    }
  }

  return out.trim();
}
