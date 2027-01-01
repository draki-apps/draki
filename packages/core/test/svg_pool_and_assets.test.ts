import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import {
  StaticEvalError,
  internSvgPoolIcon,
  parseInlineAssetMaxBytes,
  resolveInlineAssetMaxBytes,
  shouldExternalizeAsset,
  sortSvgPoolEntries,
} from "../src/index.ts";

describe("content-hashed sorted SVG pool & inlineAssetMaxBytes resolution", () => {
  test("internSvgPoolIcon assigns SVG_ICON_<SHA256_8> and deduplicates identical XML", () => {
    const pool = new Map<string, string>();
    const xmlA = '<svg viewBox="0 0 16 16"><path d="M1 1L15 15"/></svg>';
    const xmlB = '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5"/></svg>';

    const expectedA = `SVG_ICON_${createHash("sha256").update(xmlA, "utf8").digest("hex").slice(0, 8).toUpperCase()}`;
    const expectedB = `SVG_ICON_${createHash("sha256").update(xmlB, "utf8").digest("hex").slice(0, 8).toUpperCase()}`;

    assert.equal(internSvgPoolIcon(xmlA, pool), expectedA);
    assert.equal(internSvgPoolIcon(xmlA, pool), expectedA);
    assert.equal(internSvgPoolIcon(xmlB, pool), expectedB);
    assert.equal(pool.size, 2);
  });

  test("internSvgPoolIcon resolves 8-hex collisions deterministically by widening prefix and suffixing", () => {
    const pool = new Map<string, string>();
    const fakeDigest = (xml: string): string => {
      if (xml === "<svg id='a'/>") return "DEADBEEF11112222" + "0".repeat(48);
      if (xml === "<svg id='b'/>") return "DEADBEEF33334444" + "0".repeat(48);
      return "CAFEBABE00000000" + "F".repeat(48);
    };

    assert.equal(internSvgPoolIcon("<svg id='a'/>", pool, fakeDigest), "SVG_ICON_DEADBEEF");
    assert.equal(internSvgPoolIcon("<svg id='b'/>", pool, fakeDigest), "SVG_ICON_DEADBEEF3333");

    // Full 64-hex collision falls back to deterministic _2, _3 suffixes.
    const fullCollide = () => "A".repeat(64);
    assert.equal(internSvgPoolIcon("<svg id='c1'/>", pool, fullCollide), "SVG_ICON_AAAAAAAA");
    assert.equal(
      internSvgPoolIcon("<svg id='c2'/>", pool, fullCollide),
      `SVG_ICON_${"A".repeat(12)}`,
    );

    const smallPool = new Map<string, string>();
    const eightCharCollide = () => "12345678";
    assert.equal(
      internSvgPoolIcon("<svg id='x1'/>", smallPool, eightCharCollide),
      "SVG_ICON_12345678",
    );
    assert.equal(
      internSvgPoolIcon("<svg id='x2'/>", smallPool, eightCharCollide),
      "SVG_ICON_12345678_2",
    );
    assert.equal(
      internSvgPoolIcon("<svg id='x3'/>", smallPool, eightCharCollide),
      "SVG_ICON_12345678_3",
    );
  });

  test("sortSvgPoolEntries produces identical lexicographical order regardless of insertion order", () => {
    const icons = [
      '<svg viewBox="0 0 24 24"><path d="M3 12h18"/></svg>',
      '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/></svg>',
      '<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16"/></svg>',
    ];

    const forward = new Map<string, string>();
    for (const xml of icons) internSvgPoolIcon(xml, forward);

    const reverse = new Map<string, string>();
    for (const xml of [...icons].reverse()) internSvgPoolIcon(xml, reverse);

    assert.deepEqual(sortSvgPoolEntries(forward), sortSvgPoolEntries(reverse));
  });

  test("resolveInlineAssetMaxBytes honors draki.json, engine overrides, WASM exemption, and validation", () => {
    const tmp = mkdtempSync(join(tmpdir(), "draki-inline-max-"));
    try {
      // Unconfigured project defaults to undefined (100% inline backward compatibility).
      assert.equal(resolveInlineAssetMaxBytes({ projectDir: tmp, engine: "gpui" }), undefined);
      assert.equal(shouldExternalizeAsset(65536, undefined), false);

      // Root bundle.inlineAssetMaxBytes applies to desktop engines.
      writeFileSync(
        join(tmp, "draki.json"),
        JSON.stringify({
          engine: "gpui",
          bundle: { inlineAssetMaxBytes: 16384 },
        }),
      );
      assert.equal(resolveInlineAssetMaxBytes({ projectDir: tmp, engine: "gpui" }), 16384);
      assert.equal(shouldExternalizeAsset(16384, 16384), false);
      assert.equal(shouldExternalizeAsset(16385, 16384), true);

      // Per-engine override takes precedence over root bundle.inlineAssetMaxBytes.
      writeFileSync(
        join(tmp, "draki.json"),
        JSON.stringify({
          bundle: { inlineAssetMaxBytes: 16384 },
          targets: {
            gpui: { bundle: { inlineAssetMaxBytes: 8192 } },
            iced: { bundle: { targets: ["wasm"], inlineAssetMaxBytes: 4096 } },
          },
        }),
      );
      assert.equal(resolveInlineAssetMaxBytes({ projectDir: tmp, engine: "gpui" }), 8192);
      // WASM-only target configuration stays 100% inlined.
      assert.equal(resolveInlineAssetMaxBytes({ projectDir: tmp, engine: "iced" }), undefined);

      // Invalid negative or fractional values fail closed with StaticEvalError.
      assert.throws(() => parseInlineAssetMaxBytes(-1), StaticEvalError);
      assert.throws(() => parseInlineAssetMaxBytes(12.5), StaticEvalError);
    } finally {
      rmSync(tmp, { recursive: true, force: true });
    }
  });
});
