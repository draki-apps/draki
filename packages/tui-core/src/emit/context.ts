import type { IrNode, PageIrEntry } from "@draki/core";
import type { AutoMessageCollector } from "../state_emit.ts";
import type { ViewHoistPool } from "./hoist.ts";
import { assertIdent, escapeRustString } from "./primitives.ts";

export type ViewMode =
  | {
      kind: "routed_page";
      pages: Pick<PageIrEntry, "segments" | "variantName">[];
      msgPath?: string;
      appMsgVariant?: string;
      stateModPath?: string;
    }
  | {
      kind: "routed_layout";
      pages: Pick<PageIrEntry, "segments" | "variantName">[];
      msgPath?: string;
      appMsgVariant?: string;
      stateModPath?: string;
    };

export class ViewIdCounter {
  private count = 0;

  public next(prefix: string): string {
    const id = `draki_${prefix}_${this.count}`;
    this.count += 1;
    return id;
  }
}

export interface EmitViewContext {
  dataReceiver?: string;
  uiReceiver?: string;
  dataMsgWrap?: (inner: string) => string;
  uiMsgWrap?: (inner: string) => string;
  dataMsgPath?: string;
  uiMsgPath?: string;
  batchMsgCtor?: string;
  mode: ViewMode;
  hoistPool?: ViewHoistPool;
  autoMessages?: AutoMessageCollector;
  idCounter?: ViewIdCounter;
  loopIndexVars?: string[];
  loopItemOwned?: boolean;
  loopItemLocalBorrow?: boolean;
}

export type NodeEmitter = (node: IrNode, ctx: EmitViewContext) => string;

/** Allocates a loop-safe Rust `String` expression for keying inputs, editors, and scroll areas. */
export function allocWidgetIdExpr(
  prefix: string,
  explicitId: string | undefined,
  ctx: EmitViewContext,
): string {
  const base = explicitId ?? (ctx.idCounter ? ctx.idCounter.next(prefix) : `draki_${prefix}`);
  const indices = ctx.loopIndexVars ?? [];
  if (indices.length === 0) {
    return escapeRustString(base);
  }
  const safeBase = base.replace(/\{/g, "{{").replace(/\}/g, "}}");
  const fmt = `${safeBase}_${indices.map(() => "{}").join("_")}`;
  const safeIndices = indices.map((v) => assertIdent(v, "loop index"));
  return `format!(${escapeRustString(fmt)}, ${safeIndices.join(", ")})`;
}
