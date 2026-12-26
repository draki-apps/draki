import { getActiveLocalStateCollector } from "../context.ts";
import { normalizeExplicitAlignment, normalizeExplicitLength } from "../desugar.ts";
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
import { describeInvalidValue, isRawHNode } from "./source_guard.ts";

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
    } else if (isRawHNode(c.header)) {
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
      const rowProxy = createLoopItemProxy("row");
      irCol.cell = validateNode(renderFn(rowProxy), ctx);
    } else {
      irCol.static_cells = (rawRows as unknown[]).map((row) =>
        validateNode(renderFn(row), ctx),
      );
    }

    if (c.width !== undefined) {
      irCol.width = normalizeExplicitLength(c.width, "Table", `columns[${idx}].width`);
    }
    if (c.alignX !== undefined) {
      irCol.align_x = normalizeExplicitAlignment(c.alignX, "Table", `columns[${idx}].alignX`)
        .value as Alignment;
    }
    if (c.alignY !== undefined) {
      irCol.align_y = normalizeExplicitAlignment(c.alignY, "Table", `columns[${idx}].alignY`)
        .value as Alignment;
    }
    return irCol;
  });

  return isStateRows
    ? { kind: "table_spec", rows_state: rowsBinding.path, columns }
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
