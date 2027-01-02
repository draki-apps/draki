import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, before, beforeEach, describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  Container,
  RichText,
  Span,
  StaticEvalError,
  Text,
  buildProject,
  setActiveStylePlugin,
  validateAndLowerNode,
  type IrNode,
  type StylePlugin,
} from "@draki/core";
import { createStylePlugin } from "../../tailwind/src/index.ts";
import { gpui } from "../../gpui-core/src/index.ts";
import { iced } from "../../iced-core/src/index.ts";
import {
  CodeBlock,
  Prose,
  clearCompiledMdxSources,
  compileMdxSource,
  disposeShiki,
  extractPlainText,
  getCompiledMdxSource,
  highlightCodeSync,
  normalizeShikiLang,
  parseCodeMeta,
  prepareMdxFile,
  prepareMdxProject,
  prepareShiki,
  prose,
  resetMdxConfig,
  useMDXComponents,
  withMDXComponents,
} from "../src/index.ts";

function collectNodes(node: IrNode, tag: string, out: IrNode[] = []): IrNode[] {
  if (node.tag === tag) out.push(node);
  for (const child of node.children) {
    if (child.kind === "node") collectNodes(child.node, tag, out);
  }
  return out;
}

function assertValidRustSyntax(rustCode: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024", "--emit", "stdout"], {
    input: rustCode,
    encoding: "utf8",
  });
  assert.equal(
    res.status,
    0,
    `Generated Rust failed rustfmt syntax check:\n${res.stderr ?? ""}`,
  );
}

describe("@draki/mdx compile-time MDX plugin (remark + Prose + Shiki)", () => {
  let tailwindPlugin: StylePlugin;

  before(async () => {
    tailwindPlugin = await createStylePlugin();
  });

  beforeEach(() => {
    setActiveStylePlugin(tailwindPlugin);
    clearCompiledMdxSources();
    resetMdxConfig();
    disposeShiki();
  });

  afterEach(() => {
    setActiveStylePlugin(tailwindPlugin);
    clearCompiledMdxSources();
    resetMdxConfig();
    disposeShiki();
  });

  test("normalizes languages, highlights dual-theme Shiki tokens losslessly, and lowers <CodeBlock>", async () => {
    assert.equal(normalizeShikiLang("rs"), "rust");
    assert.equal(normalizeShikiLang("ts"), "typescript");
    assert.equal(normalizeShikiLang("plaintext"), undefined);
    assert.equal(normalizeShikiLang("not-a-real-lang"), undefined);
    assert.equal(highlightCodeSync("fn main() {}", "rust"), null, "uninitialized Shiki returns null");

    await prepareShiki(["rs", "not-a-real-lang"], {
      light: "vitesse-light",
      dark: "vitesse-dark",
    });
    // Incremental prepareShiki adds a new language onto the existing highlighter
    await prepareShiki(["tsx"]);

    const sample = 'fn main() {\n    println!("hello");\n}';
    const rustResult = highlightCodeSync(sample, "rust");
    assert.ok(rustResult, "rust highlighting should succeed");
    assert.equal(rustResult.lang, "rust");
    assert.equal(rustResult.lines.length, 3);
    assert.equal(
      rustResult.lines.map((line) => line.map((t) => t.text).join("")).join("\n"),
      sample,
      "Shiki tokens must reconstruct the original code losslessly",
    );
    assert.ok(rustResult.lightBg && rustResult.darkBg);
    assert.notEqual(rustResult.lightBg.toLowerCase(), rustResult.darkBg.toLowerCase());

    const fnToken = rustResult.lines[0]?.find((t) => t.text.includes("fn"));
    assert.ok(fnToken?.lightColor && fnToken?.darkColor);
    assert.notEqual(fnToken.lightColor.toLowerCase(), fnToken.darkColor.toLowerCase());

    assert.equal(highlightCodeSync("plain text", "plaintext"), null);
    assert.equal(highlightCodeSync("x = 1", "python"), null, "unloaded language returns null");

    const ir = validateAndLowerNode(
      <CodeBlock
        code={'fn main() { println!("hi"); }'}
        lang="rust"
        title="src/main.rs"
        showLineNumbers
      />,
    );
    const richNodes = collectNodes(ir, "RichText");
    assert.equal(richNodes.length, 1);
    assert.deepEqual(richNodes[0]?.props.font_family, { kind: "string", value: "__monospace__" });

    const spans = collectNodes(ir, "Span");
    assert.ok(spans.length > 0, "CodeBlock should emit Shiki token <Span> nodes");
    const fnSpan = spans.find((s) =>
      s.children.some((c) => c.kind === "text" && c.value.includes("fn")),
    );
    assert.equal(fnSpan?.props.color?.kind, "color");
    assert.equal(fnSpan?.dark?.props?.color?.kind, "color");
    assert.notDeepEqual(fnSpan?.props.color, fnSpan?.dark?.props?.color);

    const texts = collectNodes(ir, "Text");
    assert.ok(texts.some((t) => t.children.some((c) => c.kind === "text" && c.value === "src/main.rs")));
    assert.ok(texts.some((t) => t.children.some((c) => c.kind === "text" && c.value === "1")));

    const copyBtn = collectNodes(ir, "Button")[0];
    assert.deepEqual(copyBtn?.props.on_press, {
      kind: "local_action",
      ops: [
        {
          op: "clipboard_write",
          value: { kind: "string", value: 'fn main() { println!("hi"); }' },
        },
      ],
    });

    // Non-copyable plain fallback
    const plainIr = validateAndLowerNode(
      <CodeBlock code="raw text" lang="plaintext" copyable={false} />,
    );
    assert.equal(collectNodes(plainIr, "Button").length, 0);
    assert.equal(collectNodes(plainIr, "Span").length, 0);
    assert.equal(collectNodes(plainIr, "RichText").length, 1);
  });

  test("compiles GFM MDX with YAML/TOML frontmatter, code meta parsing, and JSX into ESM", async () => {
    assert.deepEqual(parseCodeMeta('title="src/main.rs" showLineNumbers'), {
      title: "src/main.rs",
      showLineNumbers: true,
    });
    assert.deepEqual(parseCodeMeta("filename='app.tsx'"), { title: "app.tsx" });
    assert.deepEqual(parseCodeMeta("title=bare.ts"), { title: "bare.ts" });

    const yamlMdx = `---
title: Draki MDX Guide
order: 1
tags:
  - rust
  - shiki
---

import { Button } from "@draki/core";

# {frontmatter.title}

Hello **bold _italic_** with \`inline_code\`, ~~strike~~, and [Docs](/docs).

- [x] Compile-time MDX
- [ ] Zero runtime JS

| Engine | Renderer |
| :--- | ---: |
| Iced | WGPU |
| GPUI | Metal |

\`\`\`rust title="src/main.rs" showLineNumbers
fn main() {
    println!("Hello MDX!");
}
\`\`\`

<Button>Interactive</Button>
`;

    const compiled = await compileMdxSource(yamlMdx, { filepath: "guide.mdx" });
    assert.ok(compiled.code.includes("@draki/core/jsx-runtime"));
    assert.ok(compiled.code.includes("useMDXComponents"));
    assert.ok(compiled.code.includes("@draki/mdx"));
    assert.ok(compiled.code.includes("export const frontmatter ="));
    assert.ok(compiled.code.includes('"data-code-meta": "title=\\"src/main.rs\\" showLineNumbers"'));
    assert.ok(compiled.code.includes('"data-code-lang": "rust"'));
    assert.ok(compiled.code.includes("_components.table"));
    assert.ok(compiled.code.includes("_components.del"));
    assert.ok(compiled.code.includes('type: "checkbox"'));
    assert.deepEqual(compiled.languages, ["rust"]);
    assert.deepEqual(compiled.frontmatter, {
      title: "Draki MDX Guide",
      order: 1,
      tags: ["rust", "shiki"],
    });

    const tomlMdx = `+++
# comment line
title = "TOML Frontmatter"
draft = false
count = -42
ratio = 1.5
tags = ["a", "b"]
empty = []
+++

# Heading
`;
    const tomlCompiled = await compileMdxSource(tomlMdx);
    assert.deepEqual(tomlCompiled.frontmatter, {
      title: "TOML Frontmatter",
      draft: false,
      count: -42,
      ratio: 1.5,
      tags: ["a", "b"],
      empty: [],
    });
  });

  test("handles UTF-8 BOM, missing/explicit frontmatter exports, multi-line & literal TOML, hard breaks, tables, and CodeBlock blank lines", async () => {
    // 1. UTF-8 BOM before YAML frontmatter parses frontmatter cleanly.
    const bomCompiled = await compileMdxSource(
      `\uFEFF---\ntitle: BOM Guide\n---\n\n# {frontmatter.title}\n`,
    );
    assert.deepEqual(bomCompiled.frontmatter, { title: "BOM Guide" });
    assert.ok(bomCompiled.code.includes('export const frontmatter = {"title":"BOM Guide"};'));

    // 2. MDX without frontmatter still emits `export const frontmatter = undefined;` per mdx.d.ts,
    //    unless the MDX document explicitly exports `frontmatter`.
    const noFm = await compileMdxSource("# Plain Heading\n\nEscaped \\*asterisks\\* and \\`ticks\\`.\n");
    assert.equal(noFm.frontmatter, undefined);
    assert.ok(
      noFm.code.includes("export const frontmatter = undefined;"),
      "MDX without frontmatter must export frontmatter = undefined to match mdx.d.ts",
    );

    const explicitFm = await compileMdxSource(
      'export const frontmatter = { custom: true };\n\n# Custom\n',
    );
    const fmExportMatches = explicitFm.code.match(/export\s+const\s+frontmatter\b/g) ?? [];
    assert.equal(fmExportMatches.length, 1, "must not emit duplicate frontmatter export");

    // 3. Multi-line TOML arrays, nested tables, inline tables, underscore numbers, and raw literal strings.
    const richToml = await compileMdxSource(`+++
title = "Rich TOML"
win_path = 'C:\\raw\\config\\app.toml'
escaped = "line1\\nline2\\u0021"
budget = 1_000_000
gain = +3.5e-2
tags = [
  "alpha",
  # comment inside multi-line array
  "beta",
]
inline = { retries = 3, enabled = true }

[author]
handle = "draki"
+++

# Content
`);
    assert.deepEqual(richToml.frontmatter, {
      title: "Rich TOML",
      win_path: "C:\\raw\\config\\app.toml",
      escaped: "line1\nline2!",
      budget: 1000000,
      gain: 0.035,
      tags: ["alpha", "beta"],
      inline: { retries: 3, enabled: true },
      author: { handle: "draki" },
    });

    // 4. Hard line breaks (`br`) must not double into `\n\n`.
    const pMap = prose({ color: "slate", size: "base" });
    const P = pMap.p!;
    const Br = pMap.br!;
    const pIr = validateAndLowerNode(
      <P>
        {"First line"}
        <Br />
        {"\nSecond line"}
      </P>,
    );
    const pText = pIr.children
      .map((c) =>
        c.kind === "text"
          ? c.value
          : c.kind === "node"
            ? c.node.children.map((sc) => (sc.kind === "text" ? sc.value : "")).join("")
            : "",
      )
      .join("");
    assert.equal(pText, "First line\nSecond line");

    // 5. extractPlainText traverses nested <Span> / Fragment nodes and CodeBlock preserves blank line height + CRLF cleanup.
    assert.equal(
      extractPlainText(
        <>
          {"let a = "}
          <Span>{"42;"}</Span>
        </>,
      ),
      "let a = 42;",
    );

    await prepareShiki(["rust"]);
    const blankLineCodeIr = validateAndLowerNode(
      <CodeBlock
        code={"fn a() {}\r\n\r\nfn b() {}\r\n"}
        lang="rust"
        showLineNumbers
        palette="slate"
      />,
    );
    const lineRichNodes = collectNodes(blankLineCodeIr, "RichText");
    assert.equal(lineRichNodes.length, 3, "numbered 3-line block with blank middle line renders 3 rows");
    // Blank line #2 must preserve vertical line height via non-empty `" "` fallback.
    assert.deepEqual(lineRichNodes[1]?.children, [{ kind: "text", value: " " }]);
    const copyAction = collectNodes(blankLineCodeIr, "Button")[0]?.props.on_press;
    assert.deepEqual(copyAction, {
      kind: "local_action",
      ops: [
        {
          op: "clipboard_write",
          value: { kind: "string", value: "fn a() {}\n\nfn b() {}" },
        },
      ],
    });

    // 6. Tables handle empty cells with alignment, CSS string style alignment, header-only tables, and direct <tr> rows.
    const Table = pMap.table!;
    const Thead = pMap.thead!;
    const Tbody = pMap.tbody!;
    const Tr = pMap.tr!;
    const Th = pMap.th!;
    const Td = pMap.td!;

    const headerOnlyTableIr = validateAndLowerNode(
      <Table>
        <Thead>
          <Tr>
            <Th style="text-align: center;">Centered Header</Th>
            <Th align="right" />
          </Tr>
        </Thead>
        <Tbody />
      </Table>,
    );
    const headerCells = collectNodes(headerOnlyTableIr, "RichText");
    assert.equal(headerCells.length, 2);
    assert.deepEqual(headerCells[0]?.props.align_x, { kind: "string", value: "center" });
    assert.deepEqual(headerCells[1]?.props.align_x, { kind: "string", value: "end" });
    assert.deepEqual(headerCells[1]?.props.width, { kind: "length", mode: "fill" });
    // Header-only table suppresses redundant bottom border on thead.
    const theadContainer =
      headerOnlyTableIr.children[0]?.kind === "node" &&
      headerOnlyTableIr.children[0].node.children[0]?.kind === "node"
        ? headerOnlyTableIr.children[0].node.children[0].node
        : undefined;
    assert.equal(theadContainer?.props.border_bottom, undefined);

    // 7. Blockquote with direct inline text lowers cleanly without Container/Column child errors.
    const Blockquote = pMap.blockquote!;
    const bqIr = validateAndLowerNode(<Blockquote>Direct inline quote</Blockquote>);
    assert.equal(collectNodes(bqIr, "RichText").length, 1);
  });

  test("flattens nested <Span> styles inside <RichText>, validates decorated <Text>, and rejects invalid children", () => {
    const ir = validateAndLowerNode(
      <Container class="w-full border-l-4 border-b border-neutral-300 dark:border-neutral-700 pl-4">
        <RichText class="text-base font-mono">
          {"Prefix "}
          <Span class="font-bold text-neutral-900 dark:text-neutral-100">
            {"bold "}
            <Span class="italic underline" href="/docs">
              {"italic link"}
            </Span>
            {" tail"}
          </Span>
        </RichText>
        <Text class="underline line-through">decorated</Text>
      </Container>,
    );

    assert.equal(ir.props.border_width, undefined);
    assert.deepEqual(ir.props.border_left, { kind: "number", value: 4 });
    assert.deepEqual(ir.props.border_bottom, { kind: "number", value: 1 });

    const richNode = ir.children[0]?.kind === "node" ? ir.children[0].node : undefined;
    assert.equal(richNode?.tag, "RichText");
    assert.deepEqual(richNode?.props.font_family, { kind: "string", value: "__monospace__" });
    assert.equal(richNode?.children.length, 4);
    assert.deepEqual(richNode?.children[0], { kind: "text", value: "Prefix " });

    const boldSpan = richNode?.children[1]?.kind === "node" ? richNode.children[1].node : undefined;
    assert.deepEqual(boldSpan?.children, [{ kind: "text", value: "bold " }]);
    assert.deepEqual(boldSpan?.props.weight, { kind: "string", value: "bold" });
    assert.equal(boldSpan?.props.color?.kind, "color");

    const nestedSpan = richNode?.children[2]?.kind === "node" ? richNode.children[2].node : undefined;
    assert.equal(nestedSpan?.tag, "Span");
    assert.deepEqual(nestedSpan?.props.weight, { kind: "string", value: "bold" });
    assert.deepEqual(nestedSpan?.props.font_style, { kind: "string", value: "italic" });
    assert.deepEqual(nestedSpan?.props.underline, { kind: "boolean", value: true });
    assert.deepEqual(nestedSpan?.props.href, { kind: "string", value: "/docs" });
    assert.deepEqual(nestedSpan?.props.color, boldSpan?.props.color);
    assert.deepEqual(nestedSpan?.dark?.props?.color, boldSpan?.dark?.props?.color);

    const tailSpan = richNode?.children[3]?.kind === "node" ? richNode.children[3].node : undefined;
    assert.deepEqual(tailSpan?.children, [{ kind: "text", value: " tail" }]);
    assert.equal(tailSpan?.props.font_style, undefined, "inner italic must not leak to trailing sibling");

    const textNode = ir.children[1]?.kind === "node" ? ir.children[1].node : undefined;
    assert.equal(textNode?.tag, "Text");
    assert.deepEqual(textNode?.props.underline, { kind: "boolean", value: true });
    assert.deepEqual(textNode?.props.strikethrough, { kind: "boolean", value: true });
    assert.deepEqual(textNode?.children, [{ kind: "text", value: "decorated" }]);

    assert.throws(
      () =>
        validateAndLowerNode(
          <RichText>
            <Container />
          </RichText>,
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "RichText" &&
        /can only contain text, state bindings, or <Span> children/.test(err.message),
    );

    assert.throws(
      () =>
        validateAndLowerNode(
          <RichText>
            <Span>
              <Container />
            </Span>
          </RichText>,
        ),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "Span" &&
        /nested <Span>/.test(err.message),
    );

    // Ensure withMDXComponents unwinds stack on exception
    assert.throws(() => {
      withMDXComponents(prose("sm"), () => {
        throw new Error("boom");
      });
    }, /boom/);
  });

  test("compiles full MDX App Router project (non-default Shiki/Prose config + page.mdx + relative .tsx) into valid Iced & GPUI Rust", async () => {
    const testRoot = dirname(fileURLToPath(import.meta.url));
    const dir = await mkdtemp(join(testRoot, "tmp-mdx-e2e-"));
    try {
      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({
          name: "mdx-e2e",
          private: true,
          type: "module",
          dependencies: { "@draki/tailwind": "workspace:*" },
        }),
        "utf8",
      );
      await mkdir(join(dir, "app", "docs"), { recursive: true });
      await mkdir(join(dir, "components"), { recursive: true });
      await mkdir(join(dir, "content"), { recursive: true });

      await writeFile(
        join(dir, "components", "Callout.tsx"),
        `import { Container, Column, Text, type DrakiChild } from "@draki/core";

export function Callout({ title, children }: { title: string; children?: DrakiChild }) {
  return (
    <Container class="w-full p-4 rounded-xl border border-blue-200 dark:border-blue-800 bg-blue-50 dark:bg-blue-950">
      <Column class="w-full gap-1">
        <Text class="text-sm font-semibold text-blue-900 dark:text-blue-100">{title}</Text>
        {children}
      </Column>
    </Container>
  );
}
`,
        "utf8",
      );

      await writeFile(
        join(dir, "content", "intro.mdx"),
        `---
title: Welcome to Draki MDX
subtitle: Compile-time Prose + Shiki
---

import { Callout } from "../components/Callout.tsx";

# {frontmatter.title}

Read **[full docs](/docs)** or visit [Rust Lang](https://www.rust-lang.org).

> Blockquotes render with native left accent bars in both **Iced** and **GPUI**.

<Callout title="Zero Runtime JS">
  Every heading, span, table, and Shiki token compiles straight to pure Rust!
</Callout>

\`\`\`rust title="src/main.rs"
fn greet(name: &str) -> String {
    format!("Hello, {name}!")
}
\`\`\`
`,
        "utf8",
      );

      await writeFile(
        join(dir, "app", "page.tsx"),
        `import { Column, ScrollArea, Text } from "@draki/core";
import { Prose } from "@draki/mdx";
import Intro, { frontmatter } from "../content/intro.mdx";

export default function HomePage() {
  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-8 gap-4">
        <Text class="text-xs font-medium text-neutral-500">{String(frontmatter?.subtitle ?? "")}</Text>
        <Prose size="lg" color="slate" content={Intro} />
      </Column>
    </ScrollArea>
  );
}
`,
        "utf8",
      );

      await writeFile(
        join(dir, "app", "docs", "page.mdx"),
        `---
title: Interactive Docs
---

import { Button, Row, Text, useUiState } from "@draki/core";

export function LiveCounter() {
  const [count, setCount] = useUiState(0, "count");
  return (
    <Row class="gap-3 items-center">
      <Button onClick={setCount.inc()} class="px-3 py-1.5 rounded-lg bg-blue-600 text-white">
        Increment
      </Button>
      <Text class="text-sm font-medium">Count: {count}</Text>
    </Row>
  );
}

# {frontmatter.title}

Return [Home](/).

## Checklist & Table

- [x] **Shiki** dual-theme syntax highlighting
- [ ] ~~Legacy runtime parser~~

1. First ordered step
2. Second ordered step with \`inline_code\`

| Target | Inline Rich Text |
| :--- | :---: |
| Iced 0.14 | \`rich_text\` |
| GPUI 0.3 | \`StyledText\` |

<LiveCounter />

\`\`\`tsx title="Demo.tsx" showLineNumbers
export const Hello = () => <Text>Hi</Text>;
\`\`\`
`,
        "utf8",
      );

      const icedOut = join(dir, "out-iced");
      const gpuiOut = join(dir, "out-gpui");

      const result = await buildProject(
        {
          appDir: "./app",
          plugins: ["mdx"],
          mdx: {
            prose: { size: "sm", color: "zinc", copyableCode: false },
            shiki: { light: "vitesse-light", dark: "vitesse-dark" },
          },
          target: [
            iced({ outDir: icedOut, format: false }),
            gpui({ outDir: gpuiOut, format: false }),
          ],
        },
        dir,
      );

      assert.equal(result.targets.length, 2);

      const icedRs = await readFile(join(icedOut, "mod.rs"), "utf8");
      const gpuiRs = await readFile(join(gpuiOut, "mod.rs"), "utf8");
      assertValidRustSyntax(icedRs);
      assertValidRustSyntax(gpuiRs);

      assert.ok(
        icedRs.includes("from_rgb8(18, 18, 18)"),
        "Iced output should carry vitesse-dark background color",
      );
      assert.ok(
        gpuiRs.includes("rgb_u8(18, 18, 18)"),
        "GPUI output should carry vitesse-dark background color",
      );
      assert.ok(!icedRs.includes('"Copy"'), "copyableCode: false should suppress Iced Copy button");
      assert.ok(!icedRs.includes("iced::clipboard::write"), "copyableCode: false should omit Iced clipboard writes");
      assert.ok(!gpuiRs.includes('"Copy"'), "copyableCode: false should suppress GPUI Copy button");
      assert.ok(!gpuiRs.includes("GpuiEffect::WriteClipboard("), "copyableCode: false should omit GPUI clipboard writes");

      for (const [label, rs] of [
        ["Iced", icedRs],
        ["GPUI", gpuiRs],
      ] as const) {
        assert.ok(rs.includes("Welcome to Draki MDX"), `${label} emits frontmatter.title`);
        assert.ok(rs.includes("Compile-time Prose + Shiki"), `${label} emits imported frontmatter.subtitle`);
        assert.ok(rs.includes("Zero Runtime JS"), `${label} renders relative .tsx <Callout> imported inside .mdx`);
        assert.ok(rs.includes("https://www.rust-lang.org"), `${label} wires external URL to opener plugin`);
        assert.ok(rs.includes('"opener"'), `${label} emits opener plugin_effect`);
        assert.ok(rs.includes('Location::parse("/docs")'), `${label} routes internal /docs link`);
        assert.ok(rs.includes('Location::parse("/")'), `${label} routes internal / link`);
        assert.ok(rs.includes("src/main.rs"), `${label} emits Rust code block title`);
        assert.ok(rs.includes("Demo.tsx"), `${label} emits TSX code block title`);
        assert.ok(rs.includes("Iced 0.14") && rs.includes("GPUI 0.3"), `${label} emits GFM table cells`);
        assert.ok(rs.includes("pub count:"), `${label} compiles useUiState from page.mdx`);
      }

      assert.ok(icedRs.includes("iced::widget::rich_text"));
      assert.ok(icedRs.includes("iced::font::Family::Monospace"));
      assert.ok(icedRs.includes("iced::widget::Stack::new()"));
      assert.ok(gpuiRs.includes("gpui::StyledText::new"));
      assert.ok(gpuiRs.includes("gpui::InteractiveText::new"));
      assert.ok(gpuiRs.includes(".border_l(gpui::px(4.0_f32))"));
      assert.ok(gpuiRs.includes("mono_font_family"));
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("rejects broken internal MDX route links at compile time on both Iced and GPUI", async () => {
    const testRoot = dirname(fileURLToPath(import.meta.url));
    const dir = await mkdtemp(join(testRoot, "tmp-mdx-badlink-"));
    try {
      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({
          name: "mdx-badlink",
          private: true,
          type: "module",
          dependencies: { "@draki/tailwind": "workspace:*" },
        }),
        "utf8",
      );
      await mkdir(join(dir, "app"), { recursive: true });
      await writeFile(
        join(dir, "app", "page.mdx"),
        `# Broken\n\nGo to [Missing](/does-not-exist).\n`,
        "utf8",
      );

      for (const target of [
        iced({ outDir: join(dir, "out-iced"), format: false }),
        gpui({ outDir: join(dir, "out-gpui"), format: false }),
      ]) {
        await assert.rejects(
          () => buildProject({ appDir: "./app", target }, dir),
          (err) =>
            err instanceof StaticEvalError &&
            err.tag === "Span" &&
            err.prop === "href" &&
            /does not match any route in app/.test(err.message),
        );
      }
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("rejects route directory containing both page.tsx and page.mdx via buildProject auto-detection", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-mdx-conflict-"));
    try {
      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({ name: "mdx-conflict", private: true, type: "module" }),
        "utf8",
      );
      await mkdir(join(dir, "app"), { recursive: true });
      await writeFile(join(dir, "app", "page.tsx"), "export default () => null;", "utf8");
      await writeFile(join(dir, "app", "page.mdx"), "# Duplicate", "utf8");

      await assert.rejects(
        () =>
          buildProject(
            {
              appDir: "./app",
              target: iced({ outDir: join(dir, "out"), format: false }),
            },
            dir,
          ),
        (err) =>
          err instanceof StaticEvalError && /both page\.tsx and page\.mdx/.test(err.message),
      );
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("prepareMdxFile compiles single out-of-tree .mdx entry cleanly", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-mdx-single-"));
    try {
      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({ name: "mdx-single", private: true, type: "module" }),
        "utf8",
      );
      const mdxPath = join(dir, "note.mdx");
      await writeFile(
        mdxPath,
        `---\ntitle: Single File\n---\n\n# {frontmatter.title}\n\n\`\`\`rust\nlet x = 1;\n\`\`\`\n`,
        "utf8",
      );
      const prepared = await prepareMdxFile(mdxPath);
      assert.deepEqual(prepared.languages, ["rust"]);
      assert.equal(prepared.files.length, 1);
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("keeps MDX component children, scopes <Prose> overrides, and parses quoted TOML", async () => {
    let calls = 0;
    function table() {
      calls += 1;
      return <Text>user-table</Text>;
    }
    const UserTable = table;
    const lazy = <Container><UserTable /></Container>;
    assert.equal(calls, 0);
    const userTable = validateAndLowerNode(lazy);
    assert.equal(calls, 1);
    assert.deepEqual(collectNodes(userTable, "Text")[0]?.children[0], { kind: "text", value: "user-table" });

    function Callout({ children }: { children?: unknown }) {
      return <Container class="p-2">{children as never}</Container>;
    }
    const components = prose("sm");
    const Paragraph = components.p!;
    const mixed = validateAndLowerNode(
      <Paragraph>
        Hello <Callout>Hi</Callout> there
      </Paragraph>,
    );
    const mixedText = JSON.stringify(mixed);
    assert.equal(mixed.tag, "Column");
    assert.match(mixedText, /Hello/);
    assert.match(mixedText, /Hi/);
    assert.match(mixedText, /there/);

    function Guide() {
      const active = useMDXComponents();
      const H1 = active.h1!;
      return <H1>Scoped Title</H1>;
    }
    const proseIr = validateAndLowerNode(
      <Prose size="lg">
        <Guide />
      </Prose>,
    );
    assert.match(JSON.stringify(proseIr), /text-4xl/);
    assert.match(JSON.stringify(proseIr), /Scoped Title/);

    const compiled = await compileMdxSource(
      `+++\ntitle = "Guide" # inline\ntags = ["a,b", "c\\"d"]\n+++\n\n# Hello\n`,
    );
    assert.deepEqual(compiled.frontmatter, { title: "Guide", tags: ["a,b", 'c"d'] });
  });

  test("prepareMdxProject reuses incremental warm cache, invalidates modified files, evicts deleted files, and bounds concurrency", async () => {
    const dir = await mkdtemp(join(tmpdir(), "draki-mdx-inc-cache-"));
    try {
      for (let i = 0; i < 12; i++) {
        const lang = i % 2 === 0 ? "rust" : "typescript";
        await writeFile(
          join(dir, `doc-${String(i).padStart(2, "0")}.mdx`),
          `---\ntitle: "Doc ${i}"\n---\n\n# Doc ${i}\n\n\`\`\`${lang}\nconst v${i} = ${i};\n\`\`\`\n`,
          "utf8",
        );
      }

      const stateSym = Symbol.for("draki.mdx.loaderState");
      const getStats = () =>
        (
          globalThis as Record<
            symbol,
            { stats?: { lastCacheHits: number; lastCompiledCount: number; lastMaxConcurrency: number } }
          >
        )[stateSym]?.stats;

      const cold = await prepareMdxProject(dir);
      assert.equal(cold.files.length, 12);
      assert.deepEqual(cold.languages, ["rust", "typescript"]);
      const coldStats = getStats();
      assert.equal(coldStats?.lastCompiledCount, 12);
      assert.equal(coldStats?.lastCacheHits, 0);
      assert.ok(
        (coldStats?.lastMaxConcurrency ?? 0) >= 2 && (coldStats?.lastMaxConcurrency ?? 0) <= 8,
        `expected bounded concurrency in [2, 8], got ${coldStats?.lastMaxConcurrency}`,
      );

      const warm = await prepareMdxProject(dir);
      assert.equal(warm.files.length, 12);
      assert.deepEqual(warm.languages, ["rust", "typescript"]);
      const warmStats = getStats();
      assert.equal(warmStats?.lastCompiledCount, 0);
      assert.equal(warmStats?.lastCacheHits, 12);

      const editedPath = join(dir, "doc-00.mdx");
      await writeFile(
        editedPath,
        `---\ntitle: "Updated Doc 0"\n---\n\n# Updated Doc 0\n\n\`\`\`bash\necho "updated"\n\`\`\`\n`,
        "utf8",
      );
      const afterEdit = await prepareMdxProject(dir);
      assert.deepEqual(afterEdit.languages, ["bash", "rust", "typescript"]);
      const editStats = getStats();
      assert.equal(editStats?.lastCompiledCount, 1);
      assert.equal(editStats?.lastCacheHits, 11);
      assert.ok(getCompiledMdxSource(editedPath)?.includes("Updated Doc 0"));

      await rm(editedPath);
      const afterDelete = await prepareMdxProject(dir);
      assert.equal(afterDelete.files.length, 11);
      assert.deepEqual(afterDelete.languages, ["rust", "typescript"]);
      assert.equal(getCompiledMdxSource(editedPath), undefined);
      const deleteStats = getStats();
      assert.equal(deleteStats?.lastCompiledCount, 0);
      assert.equal(deleteStats?.lastCacheHits, 11);

      const firstHit = highlightCodeSync("const x = 1;", "typescript");
      const secondHit = highlightCodeSync("const x = 1;", "typescript");
      assert.ok(firstHit && secondHit);
      assert.equal(firstHit, secondHit, "identical code+lang+themes should hit Shiki LRU cache");
      assert.ok(Object.isFrozen(firstHit));
      assert.ok(Object.isFrozen(firstHit.lines));
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("buildProject skips MDX development runtime in DRAKI_RELEASE / production builds even with devtools: true", async () => {
    const testRoot = dirname(fileURLToPath(import.meta.url));
    const dir = await mkdtemp(join(testRoot, "tmp-mdx-release-gate-"));
    const prevRelease = process.env.DRAKI_RELEASE;
    const prevNodeEnv = process.env.NODE_ENV;
    try {
      await mkdir(join(dir, "app"), { recursive: true });
      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({
          name: "mdx-release-gate",
          private: true,
          type: "module",
          dependencies: { "@draki/tailwind": "workspace:*" },
        }),
        "utf8",
      );
      const mdxPage = join(dir, "app", "page.mdx");
      await writeFile(mdxPage, "# Release Safe MDX\n\nClean output.\n", "utf8");

      process.env.DRAKI_RELEASE = "1";
      process.env.NODE_ENV = "development";
      await buildProject(
        {
          appDir: "./app",
          devtools: true,
          target: iced({ outDir: join(dir, "out-release"), format: false }),
        },
        dir,
      );
      const releaseMdxJs = getCompiledMdxSource(mdxPage);
      assert.ok(releaseMdxJs, "expected compiled MDX source in loader cache");
      assert.ok(
        !releaseMdxJs.includes("jsxDEV"),
        "DRAKI_RELEASE=1 with devtools: true must not emit MDX jsxDEV runtime",
      );

      delete process.env.DRAKI_RELEASE;
      process.env.NODE_ENV = "production";
      await buildProject(
        {
          appDir: "./app",
          devtools: true,
          target: iced({ outDir: join(dir, "out-prod"), format: false }),
        },
        dir,
      );
      const prodMdxJs = getCompiledMdxSource(mdxPage);
      assert.ok(prodMdxJs && !prodMdxJs.includes("jsxDEV"));

      delete process.env.DRAKI_RELEASE;
      process.env.NODE_ENV = "development";
      await buildProject(
        {
          appDir: "./app",
          devtools: true,
          target: iced({ outDir: join(dir, "out-dev"), format: false }),
        },
        dir,
      );
      const devMdxJs = getCompiledMdxSource(mdxPage);
      assert.ok(devMdxJs && devMdxJs.includes("jsxDEV"));
    } finally {
      if (prevRelease !== undefined) {
        process.env.DRAKI_RELEASE = prevRelease;
      } else {
        delete process.env.DRAKI_RELEASE;
      }
      if (prevNodeEnv !== undefined) {
        process.env.NODE_ENV = prevNodeEnv;
      } else {
        delete process.env.NODE_ENV;
      }
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("hardens nested code fences (~~~~ / 4-backticks), deeply nested blockquotes/lists, Unicode frontmatter keys, and malformed table fallback across Iced & GPUI", async () => {
    // 1. Language modifier normalization & backtick-quoted parseCodeMeta
    assert.equal(normalizeShikiLang("rust,no_run"), "rust");
    assert.equal(normalizeShikiLang("ts{1,3-5}"), "typescript");
    assert.equal(normalizeShikiLang("c++"), "cpp");
    assert.equal(normalizeShikiLang("c#"), "csharp");
    assert.deepEqual(parseCodeMeta("title=`nested guide.mdx` showLineNumbers"), {
      title: "nested guide.mdx",
      showLineNumbers: true,
    });

    // 2. Unicode YAML & TOML frontmatter keys (CJK, Kana/Kanji, Hangul, Emoji, accented Latin,
    //    escaped Unicode TOML keys/tables, trailing fence spaces, CRLF, and recursive __proto__ stripping).
    const unicodeYaml = await compileMdxSource(
      `---   \r\n标题: 欢迎使用 Draki\r\n日本語キー: 高速コンパイラ\r\n한국어_키: 성공\r\ncafé: true\r\n🚀_launch: 42\r\n__proto__:\r\n  polluted: true\r\nnested:\r\n  子键: "值"\r\n  constructor: "ignored"\r\n---   \r\n\r\n# {frontmatter.标题}\r\n`,
    );
    assert.deepEqual(unicodeYaml.frontmatter, {
      标题: "欢迎使用 Draki",
      日本語キー: "高速コンパイラ",
      한국어_키: "성공",
      café: true,
      "🚀_launch": 42,
      nested: { 子键: "值" },
    });
    assert.equal(({} as Record<string, unknown>).polluted, undefined);

    const unicodeToml = await compileMdxSource(
      `+++   \r\n标题 = "TOML 指南"\r\n"日本語.キー" = 99\r\n"\\u6807\\u7b7e" = ["一", "二"]\r\ncafé = { 子键 = "ok", __proto__ = "bad" }\r\n\r\n["\\u4f5c\\u8005".信息]\r\n名字 = "Draki Team"\r\n+++   \r\n\r\n# {frontmatter.标题}\r\n`,
    );
    assert.deepEqual(unicodeToml.frontmatter, {
      标题: "TOML 指南",
      "日本語.キー": 99,
      标签: ["一", "二"],
      café: { 子键: "ok" },
      作者: { 信息: { 名字: "Draki Team" } },
    });

    // Malformed YAML colon fallback never crashes frontmatter parsing.
    const fallbackYaml = await compileMdxSource(
      `---\n标题: Welcome: Getting Started: Now\n\tbad_indent: [unclosed\n---\n\n# Safe\n`,
    );
    assert.equal(fallbackYaml.frontmatter?.["标题"], "Welcome: Getting Started: Now");

    // 3. Full end-to-end App Router build with nested 4-backtick & ~~~~ fences, 7-level nested
    //    blockquotes/lists (tight inline spacing + ordered task checkboxes + empty quote),
    //    Unicode frontmatter, and malformed pipe + HTML tables into rustfmt-verified Iced & GPUI Rust.
    const testRoot = dirname(fileURLToPath(import.meta.url));
    const dir = await mkdtemp(join(testRoot, "tmp-mdx-hardening-"));
    try {
      await mkdir(join(dir, "app"), { recursive: true });
      await writeFile(
        join(dir, "package.json"),
        JSON.stringify({
          name: "mdx-hardening",
          private: true,
          type: "module",
          dependencies: { "@draki/tailwind": "workspace:*" },
        }),
        "utf8",
      );

      const stressMdx = [
        "---",
        "标题: 编译器边界测试",
        "副标题: Nested Fences & Malformed Tables",
        "---",
        "",
        "# {frontmatter.标题}",
        "",
        "````mdx title=`docs/example.mdx` showLineNumbers",
        "---",
        "inner_frontmatter: preserved_verbatim",
        "---",
        "| Inner | <10ms | {unclosed_inner",
        "```rust,no_run",
        "fn nested_backticks() { let m = { a: 1 }; }",
        "```",
        "<UnclosedInnerTag",
        "````",
        "",
        "~~~~markdown title=\"tilde-guide.md\"",
        "~~~ts{1,2}",
        "export const tildeNested = true;",
        "~~~",
        "~~~~",
        "",
        "```tsx:src/Widget.tsx",
        "export const ShorthandTitle = () => null;",
        "```",
        "",
        "> Level 1 quote",
        "> > Level 2 quote",
        "> > > - **BoldLead** *ItalicTail* with preserved space",
        "> > >   - Nested unordered level 2",
        "> > >     1. [x] Ordered completed task",
        "> > >     2. [ ] Ordered pending task",
        "> > >        > > Deep level 6 quote inside list",
        "> > >        > > ````ts",
        "> > >        > > ```",
        "> > >        > > const deepFence = 1;",
        "> > >        > > ```",
        "> > >        > > ````",
        "",
        ">",
        "",
        "## Malformed Pipe & HTML Tables",
        "",
        "| Metric | Budget | Notes |",
        "| :--- |",
        "| Frame time | <8ms | {unbalanced_cell | extra_ragged_col |",
        "| Short row |",
        "",
        "| Delimiterless broken pipe | <= 2ms | {still_safe",
        "",
        "<table>",
        "  <thead><tr><th>Header 1</th><th>Header 2</th></tr></thead>",
        "  <tbody><tr><td>Only 1 cell</td></tr><tr>stray row text<td>Cell B</td></tr></tbody>",
        "  <tfoot><tr><td>Footer 1</td><td>Footer 2</td></tr></tfoot>",
        "</table>",
        "",
        "<table>orphan table text<td>orphan cell</td></table>",
        "",
        "<table></table>",
        "",
      ].join("\n");

      await writeFile(join(dir, "app", "page.mdx"), stressMdx, "utf8");

      // Also verify an unclosed raw `<table><tr><td>...` HTML fallback document compiles cleanly.
      await mkdir(join(dir, "app", "fallback"), { recursive: true });
      await writeFile(
        join(dir, "app", "fallback", "page.mdx"),
        "# Fallback Route\n\n<table><tr><td>Unclosed HTML table {broken\n\nSafe trailing paragraph.\n",
        "utf8",
      );

      const icedOut = join(dir, "out-iced");
      const gpuiOut = join(dir, "out-gpui");
      await buildProject(
        {
          appDir: "./app",
          plugins: ["mdx"],
          target: [
            iced({ outDir: icedOut, format: false }),
            gpui({ outDir: gpuiOut, format: false }),
          ],
        },
        dir,
      );

      const icedRs = await readFile(join(icedOut, "mod.rs"), "utf8");
      const gpuiRs = await readFile(join(gpuiOut, "mod.rs"), "utf8");
      assertValidRustSyntax(icedRs);
      assertValidRustSyntax(gpuiRs);

      for (const [engine, rs] of [
        ["Iced", icedRs],
        ["GPUI", gpuiRs],
      ] as const) {
        assert.ok(rs.includes("编译器边界测试"), `${engine} renders Unicode frontmatter heading`);
        assert.ok(rs.includes("docs/example.mdx"), `${engine} renders 4-backtick code block title`);
        assert.ok(rs.includes("nested_backticks"), `${engine} preserves inner 3-backtick code verbatim`);
        assert.ok(rs.includes("tilde-guide.md"), `${engine} renders 4-tilde code block title`);
        assert.ok(rs.includes("src/Widget.tsx"), `${engine} extracts lang:title shorthand`);
        assert.ok(rs.includes("BoldLead") && rs.includes("ItalicTail"), `${engine} renders tight list spans`);
        assert.ok(!rs.includes("BoldLeadItalicTail"), `${engine} preserves space between tight-list spans`);
        assert.ok(rs.includes("Ordered completed task"), `${engine} renders ordered task list item`);
        assert.ok(rs.includes("<8ms"), `${engine} preserves <8ms comparison inside pipe table`);
        assert.ok(rs.includes("Footer 2"), `${engine} renders HTML <tfoot> table cells`);
        assert.ok(rs.includes("Safe trailing paragraph."), `${engine} renders unclosed table fallback route`);
      }
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  });
});
