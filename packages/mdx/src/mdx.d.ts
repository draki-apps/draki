import type { DrakiChild, RawFragment, RawHNode } from "@draki/core";

export type MdxFrontmatter = Record<string, unknown>;

export interface MdxComponentProps {
  components?: Record<string, (props: any) => RawHNode | RawFragment | DrakiChild>;
  [key: string]: unknown;
}

declare module "*.mdx" {
  export const frontmatter: MdxFrontmatter | undefined;
  export default function MDXContent(props?: MdxComponentProps): RawHNode | RawFragment;
}
