import { getActiveLocalStateCollector, getActiveLoopIndexVar, withLoopIndexVar } from "../context.ts";
import { createLoopItemProxy, extractBinding } from "../proxy.ts";
import {
  StaticEvalError,
  type Alignment,
  type IrPaneGridSpec,
  type IrTableColumn,
  type IrTableSpec,
  type IrValue,
} from "../types.ts";
import type { ChildNodeValidator, ValidationContext } from "./prop_helpers.ts";
import {
  describeInvalidValue,
  isRawComponentNode,
  isRawFragment,
  isRawHNode,
} from "./source_guard.ts";

function normalizeTableLength(
  value: unknown,
  prop: string,
): Extract<IrValue, { kind: "length" }> {
  if (value === "fill") return { kind: "length", mode: "fill" };
  if (value === "shrink" || value === "auto") return { kind: "length", mode: "shrink" };
  if (typeof value === "number" && Number.isFinite(value) && value >= 0) {
    return { kind: "length", mode: "fixed", value };
  }
  if (
    typeof value === "object" &&
    value !== null &&
    "portion" in value &&
    typeof (value as { portion: unknown }).portion === "number"
  ) {
    const p = (value as { portion: number }).portion;
    if (Number.isInteger(p) && p >= 1 && p <= 65535) {
      return { kind: "length", mode: "portion", value: p };
    }
  }
  throw new StaticEvalError(
    `Invalid length value for <Table ${prop}={...}>; expected "fill" | "shrink" | non-negative finite number | { portion }, got ${describeInvalidValue(value)}.`,
    { tag: "Table", prop },
  );
}

function normalizeTableAlignment(value: unknown, prop: string): Alignment {
  if (value === "start" || value === "left" || value === "top") return "start";
  if (value === "center") return "center";
  if (value === "end" || value === "right" || value === "bottom") return "end";
  throw new StaticEvalError(
    `Invalid alignment value for <Table ${prop}={...}>; expected "start" | "center" | "end".`,
    { tag: "Table", prop },
  );
}

/**
 * Compile `<Table rows={...} columns={[...]} />` into a pure-data `IrTableSpec`.
 * Supports both reactive Rust state rows (`rows={items}`) and static compile-time row arrays.
 */
export function lowerTableSpec(
  rawProps: Record<string, unknown>,
  ctx: ValidationContext,
  validateNode: ChildNodeValidator,
): IrTableSpec {
  const rawRows = rawProps.rows;
  const rawCols = rawProps.columns;
  if (!Array.isArray(rawCols) || rawCols.length === 0) {
    throw new StaticEvalError(`<Table> requires a non-empty "columns" array.`, {
      tag: "Table",
      prop: "columns",
    });
  }

  const rowsBinding = extractBinding(rawRows);
  if (rowsBinding?.kind === "state" && rowsBinding.path.length === 0) {
    throw new StaticEvalError(
      `Cannot pass root "state" proxy directly to <Table rows={...}>; access a concrete array field.`,
      { tag: "Table", prop: "rows" },
    );
  }
  const isStateRows = rowsBinding?.kind === "state" && rowsBinding.path.length > 0;
  const isStaticRows = !isStateRows && Array.isArray(rawRows);
  if (!isStateRows && !isStaticRows) {
    throw new StaticEvalError(
      `<Table rows={...}> must be a static array or symbolic state array binding (got ${describeInvalidValue(rawRows)}).`,
      { tag: "Table", prop: "rows" },
    );
  }

  const columns: IrTableColumn[] = rawCols.map((col, idx) => {
    if (typeof col !== "object" || col === null || Array.isArray(col)) {
      throw new StaticEvalError(`<Table columns[${idx}]> must be a column definition object.`, {
        tag: "Table",
        prop: "columns",
      });
    }
    const c = col as Record<string, unknown>;
    const irCol: IrTableColumn = {};

    if (typeof c.header === "string") {
      irCol.header_text = c.header;
    } else if (isRawHNode(c.header) || isRawComponentNode(c.header) || isRawFragment(c.header)) {
      irCol.header_node = validateNode(c.header, ctx);
    } else {
      throw new StaticEvalError(
        `<Table columns[${idx}].header> must be a string or primitive widget node.`,
        { tag: "Table", prop: "columns" },
      );
    }

    if (typeof c.render !== "function") {
      throw new StaticEvalError(
        `<Table columns[${idx}].render> must be a render function (row) => <Widget />.`,
        { tag: "Table", prop: "columns" },
      );
    }
    const renderFn = c.render as (row: unknown) => unknown;

    if (isStateRows) {
      const depth = ctx.loopDepth ?? 0;
      const indexVar = depth === 0 ? "index" : `index_${depth}`;
      const rowProxy = createLoopItemProxy("row");
      irCol.cell = withLoopIndexVar(indexVar, () => validateNode(renderFn(rowProxy), ctx));
    } else {
      irCol.static_cells = (rawRows as unknown[]).map((row) =>
        validateNode(renderFn(row), ctx),
      );
    }

    if (c.width !== undefined) {
      irCol.width = normalizeTableLength(c.width, `columns[${idx}].width`);
    }
    if (c.alignX !== undefined) {
      irCol.align_x = normalizeTableAlignment(c.alignX, `columns[${idx}].alignX`);
    }
    if (c.alignY !== undefined) {
      irCol.align_y = normalizeTableAlignment(c.alignY, `columns[${idx}].alignY`);
    }
    return irCol;
  });

  return isStateRows
    ? {
        kind: "table_spec",
        rows_state: rowsBinding.path,
        ...(rowsBinding.source ? { rows_state_source: rowsBinding.source } : {}),
        columns,
      }
    : { kind: "table_spec", static_row_count: (rawRows as unknown[]).length, columns };
}

/**
 * Compile `<PaneGrid panes={[...]} axis="vertical" ratio={0.45} />` into `IrPaneGridSpec`
 * and automatically allocate compiler-managed `pane_grid::State<usize>` + resize/drag handlers.
 */
export function lowerPaneGridSpec(
  rawProps: Record<string, unknown>,
  props: Record<string, IrValue>,
  ctx: ValidationContext,
  validateNode: ChildNodeValidator,
): IrPaneGridSpec {
  const rawPanes = rawProps.panes;
  if (!Array.isArray(rawPanes) || rawPanes.length === 0) {
    throw new StaticEvalError(`<PaneGrid> requires a non-empty "panes" array.`, {
      tag: "PaneGrid",
      prop: "panes",
    });
  }

  const panes = rawPanes.map((item, idx) => {
    if (typeof item !== "object" || item === null || Array.isArray(item)) {
      throw new StaticEvalError(`<PaneGrid panes[${idx}]> must be a pane object { title?, content }.`, {
        tag: "PaneGrid",
        prop: "panes",
      });
    }
    const p = item as Record<string, unknown>;
    if (p.title !== undefined && typeof p.title !== "string") {
      throw new StaticEvalError(`<PaneGrid panes[${idx}].title> must be a static string.`, {
        tag: "PaneGrid",
        prop: "panes",
      });
    }
    return {
      ...(typeof p.title === "string" ? { title: p.title } : {}),
      body: validateNode(p.content, ctx),
    };
  });

  const axis =
    props.axis?.kind === "string" && (props.axis.value === "horizontal" || props.axis.value === "vertical")
      ? props.axis.value
      : "vertical";
  const ratio = props.ratio?.kind === "number" ? props.ratio.value : 0.5;

  const localStates = getActiveLocalStateCollector();
  if (localStates && !("state" in props)) {
    const loopIdx = getActiveLoopIndexVar();
    if (loopIdx !== undefined) {
      throw new StaticEvalError(
        `Auto-managed <PaneGrid> cannot allocate internal pane state inside a <For> loop (loop index "${loopIdx}"). Hoist state outside <For> or bind explicit per-item model state.`,
        { tag: "PaneGrid" },
      );
    }
    const id = localStates.allocateWidgetField({
      kind: "pane_grid",
      axis,
      ratio,
      paneCount: panes.length,
    });
    props.state = { kind: "state", path: [id], source: "ui" };
    if (!("on_resize" in props)) {
      props.on_resize = {
        kind: "local_widget_action",
        field: id,
        widgetKind: "pane_grid_resize",
      };
    }
    if (!("on_drag" in props)) {
      props.on_drag = {
        kind: "local_widget_action",
        field: id,
        widgetKind: "pane_grid_drag",
      };
    }
  }

  return { kind: "pane_grid_spec", panes };
}
