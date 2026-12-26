/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  Container,
  Text,
  clearStylePluginCache,
  getActiveStylePlugin,
  setActiveStylePlugin,
  validateAndLowerNode,
  type DrakiChild,
  type IrNode,
  type StylePlugin,
} from "@draki/core";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { defineFeatureSuite, type BddStep } from "../../../tests/bdd/ts-harness.ts";
import {
  CodeBlock,
  Prose,
  clearCompiledMdxSources,
  compileMdxSource,
  disposeShiki,
  getCompiledMdxSource,
  highlightCodeSync,
  normalizeShikiLang,
  parseCodeMeta,
  prepareMdxProject,
  prepareShiki,
  prose,
  registerCompiledMdxSource,
  resetMdxConfig,
  useMDXComponents,
  withMDXComponents,
  type CompiledMdx,
  type MdxComponents,
  type ParsedCodeMeta,
  type PreparedMdxProject,
} from "../src/index.ts";

function collectNodes(node: IrNode, tag: string, out: IrNode[] = []): IrNode[] {
  if (node.tag === tag) out.push(node);
  for (const child of node.children) {
    if (child.kind === "node") collectNodes(child.node, tag, out);
  }
  return out;
}

interface MdxWorld {
  savedStylePlugin: StylePlugin | null;
  parsedMeta?: ParsedCodeMeta[];
  yamlCompiled?: CompiledMdx;
  tomlCompiled?: CompiledMdx;
  codeBlockIr?: IrNode;
  proseIr?: IrNode;
  resolvedComponentsInside?: MdxComponents;
  tempDir?: string;
  mdxFilePath?: string;
  preparedProject?: PreparedMdxProject;
  syntheticPath?: string;
  beforeClear?: string;
  afterClear?: string;
}

const featurePath = resolve(
  import.meta.dirname,
  "../../../tests/bdd/specs/core_tailwind_mdx_and_kits.feature",
);

defineFeatureSuite<MdxWorld>(
  featurePath,
  () => ({ savedStylePlugin: getActiveStylePlugin() }),
  async (world: MdxWorld, step: BddStep) => {
    switch (step.text) {
      case "a clean MDX and Tailwind test environment": {
        await registerTailwindStylePlugin();
        clearCompiledMdxSources();
        resetMdxConfig();
        disposeShiki();
        break;
      }
      case "parseCodeMeta parses title, filename, and showLineNumbers metadata strings": {
        world.parsedMeta = [
          parseCodeMeta('title="src/main.rs" showLineNumbers'),
          parseCodeMeta("filename='app.tsx'"),
          parseCodeMeta("title=bare.ts"),
        ];
        break;
      }
      case "the parsed metadata matches expected title and line-number flags": {
        assert.deepEqual(world.parsedMeta, [
          { title: "src/main.rs", showLineNumbers: true },
          { title: "app.tsx" },
          { title: "bare.ts" },
        ]);
        break;
      }
      case "compileMdxSource compiles a GFM MDX document with YAML frontmatter, tables, task lists, strikethrough, and fenced Rust code": {
        const yamlMdx = `---
title: Draki MDX BDD
order: 2
tags:
  - rust
  - mdx
---

# {frontmatter.title}

Hello **bold** ~~strike~~ and \`inline_code\`.

- [x] Compile-time GFM
- [ ] Runtime JS

| Engine | Renderer |
| :--- | ---: |
| Iced | WGPU |

\`\`\`rust title="src/main.rs" showLineNumbers
fn main() {
    println!("hi");
}
\`\`\`
`;
        world.yamlCompiled = await compileMdxSource(yamlMdx, { filepath: "guide.mdx" });
        break;
      }
      case "the compiled ESM imports @draki/core/jsx-runtime and useMDXComponents, extracts frontmatter and languages, and preserves code fence metadata": {
        const c = world.yamlCompiled!;
        assert.ok(c.code.includes("@draki/core/jsx-runtime"));
        assert.ok(c.code.includes("useMDXComponents"));
        assert.ok(c.code.includes("export const frontmatter ="));
        assert.ok(c.code.includes("_components.table"));
        assert.ok(c.code.includes("_components.del"));
        assert.ok(c.code.includes('type: "checkbox"'));
        assert.ok(c.code.includes('"data-code-lang": "rust"'));
        assert.ok(c.code.includes('"data-code-meta": "title=\\"src/main.rs\\" showLineNumbers"'));
        assert.deepEqual(c.languages, ["rust"]);
        assert.deepEqual(c.frontmatter, {
          title: "Draki MDX BDD",
          order: 2,
          tags: ["rust", "mdx"],
        });
        break;
      }
      case "compileMdxSource compiles an MDX document with TOML frontmatter": {
        const tomlMdx = `+++
title = "TOML Guide"
draft = false
count = 42
tags = ["a", "b"]
+++

# Heading
`;
        world.tomlCompiled = await compileMdxSource(tomlMdx);
        break;
      }
      case "the extracted TOML frontmatter preserves strings, booleans, numbers, and arrays": {
        assert.deepEqual(world.tomlCompiled!.frontmatter, {
          title: "TOML Guide",
          draft: false,
          count: 42,
          tags: ["a", "b"],
        });
        break;
      }
      case 'prepareShiki loads Rust and TSX grammars with dual themes "vitesse-light" and "vitesse-dark"': {
        await prepareShiki(["rs"], {
          light: "vitesse-light",
          dark: "vitesse-dark",
        });
        await prepareShiki(["tsx"]);
        break;
      }
      case "normalizeShikiLang normalizes aliases and highlightCodeSync reconstructs source losslessly with distinct light and dark colors": {
        assert.equal(normalizeShikiLang("rs"), "rust");
        assert.equal(normalizeShikiLang("ts"), "typescript");
        assert.equal(normalizeShikiLang("plaintext"), undefined);

        const sample = 'fn main() {\n    println!("hello");\n}';
        const hl = highlightCodeSync(sample, "rust");
        assert.ok(hl, "rust highlighting must succeed");
        assert.equal(hl.lang, "rust");
        assert.equal(
          hl.lines.map((line) => line.map((tok) => tok.text).join("")).join("\n"),
          sample,
        );
        assert.ok(hl.lightBg && hl.darkBg);
        assert.notEqual(hl.lightBg.toLowerCase(), hl.darkBg.toLowerCase());
        const fnTok = hl.lines[0]?.find((t) => t.text.includes("fn"));
        assert.ok(fnTok?.lightColor && fnTok?.darkColor);
        assert.notEqual(fnTok.lightColor.toLowerCase(), fnTok.darkColor.toLowerCase());
        break;
      }
      case "CodeBlock lowers highlighted Rust code with a title and line numbers": {
        world.codeBlockIr = validateAndLowerNode(
          <CodeBlock
            code={'fn main() { println!("hi"); }'}
            lang="rust"
            title="src/main.rs"
            showLineNumbers
          />,
        );
        break;
      }
      case "the IR contains monospace RichText, dual-theme colored Span tokens, title text, line numbers, and a clipboard_write copy action": {
        const ir = world.codeBlockIr!;
        const richNodes = collectNodes(ir, "RichText");
        assert.equal(richNodes.length, 1);
        assert.deepEqual(richNodes[0]?.props.font_family, {
          kind: "string",
          value: "__monospace__",
        });

        const spans = collectNodes(ir, "Span");
        assert.ok(spans.length > 0);
        const fnSpan = spans.find((s) =>
          s.children.some((c) => c.kind === "text" && c.value.includes("fn")),
        );
        assert.equal(fnSpan?.props.color?.kind, "color");
        assert.equal(fnSpan?.dark?.props?.color?.kind, "color");
        assert.notDeepEqual(fnSpan?.props.color, fnSpan?.dark?.props?.color);

        const texts = collectNodes(ir, "Text");
        assert.ok(
          texts.some((t) =>
            t.children.some((c) => c.kind === "text" && c.value === "src/main.rs"),
          ),
        );
        assert.ok(
          texts.some((t) => t.children.some((c) => c.kind === "text" && c.value === "1")),
        );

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
        break;
      }
      case "a non-copyable plaintext CodeBlock omits the copy Button and Shiki Spans": {
        const plainIr = validateAndLowerNode(
          <CodeBlock code="raw text" lang="plaintext" copyable={false} />,
        );
        assert.equal(collectNodes(plainIr, "Button").length, 0);
        assert.equal(collectNodes(plainIr, "Span").length, 0);
        assert.equal(collectNodes(plainIr, "RichText").length, 1);
        break;
      }
      case "Prose renders an MDX content component inside withMDXComponents using custom heading and paragraph overrides": {
        const customH1 = ({ children }: { children?: DrakiChild }) => (
          <Container class="p-2">
            <Text class="text-2xl font-bold">CUSTOM-H1: {children}</Text>
          </Container>
        );
        const customP = ({ children }: { children?: DrakiChild }) => (
          <Text class="text-sm">CUSTOM-P: {children}</Text>
        );

        const SampleDoc = ({ components }: { components?: MdxComponents }) => {
          const active = useMDXComponents(components);
          world.resolvedComponentsInside = active;
          const H1 = active.h1!;
          const P = active.p!;
          return (
            <Container class="w-full">
              {H1({ children: "Heading" })}
              {P({ children: "Paragraph" })}
            </Container>
          );
        };

        world.proseIr = withMDXComponents({ ...prose("sm"), h1: customH1 }, () => {
          const scoped = useMDXComponents();
          assert.equal(scoped.h1, customH1);
          return validateAndLowerNode(
            <Prose
              size="lg"
              color="slate"
              components={{ h1: customH1, p: customP }}
              content={SampleDoc}
            />,
          );
        });
        break;
      }
      case "useMDXComponents resolves the active Prose and custom override components": {
        assert.ok(world.resolvedComponentsInside?.h1);
        assert.ok(world.resolvedComponentsInside?.p);
        assert.ok(world.resolvedComponentsInside?.code);
        break;
      }
      case "the lowered IR includes the custom override markers and unwinds component context cleanly": {
        const texts = collectNodes(world.proseIr!, "Text");
        const rendered = texts
          .flatMap((t) => t.children)
          .filter((c) => c.kind === "text")
          .map((c) => c.value)
          .join(" ");
        assert.ok(rendered.includes("CUSTOM-H1:"));
        assert.ok(rendered.includes("CUSTOM-P:"));

        assert.throws(() => {
          withMDXComponents(prose("sm"), () => {
            throw new Error("unwind-check");
          });
        }, /unwind-check/);
        break;
      }
      case "a temporary MDX project directory with an app/docs/page.mdx file": {
        const dir = await mkdtemp(join(tmpdir(), "draki-mdx-bdd-"));
        await mkdir(join(dir, "app", "docs"), { recursive: true });
        await writeFile(
          join(dir, "package.json"),
          JSON.stringify({ name: "mdx-bdd", private: true, type: "module" }),
          "utf8",
        );
        const mdxFile = join(dir, "app", "docs", "page.mdx");
        await writeFile(
          mdxFile,
          `---\ntitle: Project Doc\n---\n\n# {frontmatter.title}\n\n\`\`\`rust\nlet x = 1;\n\`\`\`\n`,
          "utf8",
        );
        world.tempDir = dir;
        world.mdxFilePath = mdxFile;
        break;
      }
      case "prepareMdxProject compiles the temporary project": {
        world.preparedProject = await prepareMdxProject(world.tempDir!);
        break;
      }
      case "the prepared result lists the discovered MDX file and referenced Shiki languages": {
        assert.equal(world.preparedProject!.files.length, 1);
        assert.deepEqual(world.preparedProject!.languages, ["rust"]);
        break;
      }
      case "getCompiledMdxSource returns the registered compiled ESM source": {
        const compiled = getCompiledMdxSource(world.mdxFilePath!);
        assert.ok(compiled && compiled.includes("Project Doc"));
        break;
      }
      case "registerCompiledMdxSource registers a synthetic compiled MDX path and clearCompiledMdxSources runs": {
        const synthetic = join(world.tempDir!, "virtual.mdx");
        world.syntheticPath = synthetic;
        registerCompiledMdxSource(synthetic, "export default function Virtual() { return null; }");
        world.beforeClear = getCompiledMdxSource(synthetic);
        clearCompiledMdxSources();
        world.afterClear = getCompiledMdxSource(synthetic);
        break;
      }
      case "the registered source is retrievable before clear and undefined after clear": {
        assert.equal(world.beforeClear, "export default function Virtual() { return null; }");
        assert.equal(world.afterClear, undefined);
        break;
      }
      default:
        throw new Error(`Unrecognized @mdx BDD step (line ${step.line}): ${step.text}`);
    }
  },
  async (world: MdxWorld) => {
    setActiveStylePlugin(world.savedStylePlugin);
    clearStylePluginCache();
    clearCompiledMdxSources();
    resetMdxConfig();
    disposeShiki();
    if (world.tempDir) {
      await rm(world.tempDir, { recursive: true, force: true });
    }
  },
  { tag: "@mdx" },
);
