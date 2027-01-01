import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, stat, utimes, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, it } from "node:test";
import { buildProject, type DrakiTarget } from "../src/index.ts";

describe("incremental content-checked generated file writes", () => {
  it("preserves stat.mtimeMs on identical buildProject output and updates when content changes", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-incremental-write-"));
    try {
      await mkdir(join(dir, "app"), { recursive: true });
      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({ name: "inc-write-test", private: true, type: "module" }),
        "utf8",
      );
      await writeFile(
        join(dir, "app", "page.tsx"),
        `import { Container, Text } from "@draki/core";
export default function Page() {
  return <Container><Text>v1</Text></Container>;
}
`,
        "utf8",
      );

      const textOut = join(dir, "out", "mod.rs");
      const binOut = join(dir, "out", "asset.bin");
      let binPayload = Uint8Array.from([1, 2, 3, 4]);

      const target: DrakiTarget = {
        name: "iced",
        emitAppRouter(tree) {
          const textNode = tree.pages[0]!.ir.root.children[0];
          const label =
            textNode?.kind === "node" && textNode.node.children[0]?.kind === "text"
              ? textNode.node.children[0].value
              : "";
          return [
            { path: textOut, content: `// generated: ${label}\n` },
            { path: binOut, content: binPayload },
          ];
        },
      };

      await buildProject({ appDir: "./app", target }, dir);

      // Pin mtimes into the past so any rewrite is immediately distinguishable without sleeping.
      const pinned = new Date("2025-01-01T00:00:00.000Z");
      await utimes(textOut, pinned, pinned);
      await utimes(binOut, pinned, pinned);
      const textMtime1 = (await stat(textOut)).mtimeMs;
      const binMtime1 = (await stat(binOut)).mtimeMs;

      // Second identical build must NOT rewrite either file (preserving Cargo mtimes).
      await buildProject({ appDir: "./app", target }, dir);
      assert.equal((await stat(textOut)).mtimeMs, textMtime1);
      assert.equal((await stat(binOut)).mtimeMs, binMtime1);

      // Mutate source & binary output: both files must be updated and advance mtimeMs.
      await writeFile(
        join(dir, "app", "page.tsx"),
        `import { Container, Text } from "@draki/core";
export default function Page() {
  return <Container><Text>v2</Text></Container>;
}
`,
        "utf8",
      );
      binPayload = Uint8Array.from([1, 2, 3, 5]);

      await buildProject({ appDir: "./app", target }, dir);
      const textMtime2 = (await stat(textOut)).mtimeMs;
      const binMtime2 = (await stat(binOut)).mtimeMs;
      assert.ok(textMtime2 > textMtime1, "changed text output must update file mtime");
      assert.ok(binMtime2 > binMtime1, "changed binary output must update file mtime");
      assert.equal(await readFile(textOut, "utf8"), "// generated: v2\n");
      assert.deepEqual(new Uint8Array(await readFile(binOut)), binPayload);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });
});
