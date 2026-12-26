export { CodeBlock, type CodeBlockProps } from "./code_block.tsx";
export {
  compileMdxFile,
  compileMdxSource,
  discoverMdxFiles,
  type CompileMdxOptions,
  type CompiledMdx,
} from "./compiler.ts";
export {
  clearCompiledMdxSources,
  getCompiledMdxSource,
  prepareMdxFile,
  prepareMdxProject,
  registerCompiledMdxSource,
  registerMdxLoader,
  type MdxBuildConfig,
  type PreparedMdxProject,
} from "./loader.ts";
export {
  extractLanguageFromClassName,
  extractPlainText,
  parseCodeMeta,
  type ParsedCodeMeta,
} from "./meta.ts";
export {
  Prose,
  configureMdx,
  createProseComponents,
  prose,
  resetMdxConfig,
  useMDXComponents,
  withMDXComponents,
  type MdxComponentFn,
  type MdxComponents,
  type ProseProps,
} from "./prose.tsx";
export {
  resolveProseTokens,
  type ProseColor,
  type ProseOptions,
  type ProseSize,
  type ResolvedProseTokens,
} from "./prose_theme.ts";
export {
  DEFAULT_SHIKI_THEMES,
  disposeShiki,
  getActiveShikiThemes,
  highlightCodeSync,
  normalizeShikiLang,
  prepareShiki,
  type HighlightedCode,
  type HighlightedToken,
  type ShikiThemeConfig,
} from "./shiki.ts";
export type { MdxComponentProps, MdxFrontmatter } from "./mdx.d.ts";
