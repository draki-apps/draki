import { StaticEvalError } from "@draki/core";

export type DndActivationConstraint =
  | { kind: "distance"; distance: number }
  | { kind: "delay"; delayMs: number; tolerance: number };

export type DndSensorSpec =
  | { type: "pointer"; constraint: DndActivationConstraint }
  | { type: "keyboard"; stepPx: number };

export interface PointerSensorOptions {
  /** Minimum Euclidean movement in px before drag activates (default: `0`). */
  distance?: number;
  /** Press-and-hold duration in ms before drag activates (mutually exclusive with `distance`). */
  delay?: number;
  /** Maximum movement tolerance in px while waiting for `delay` (default: `5`). */
  tolerance?: number;
}

export interface KeyboardSensorOptions {
  /** Free-move step in px when moving without a target droppable in that direction (default: `24`). */
  stepPx?: number;
}

const POINTER_SENSOR_KEYS = new Set(["distance", "delay", "tolerance"]);
const KEYBOARD_SENSOR_KEYS = new Set(["stepPx"]);
const FILE_DROP_FILTER_KEYS = new Set(["extensions", "mimeTypes", "maxFiles", "maxSizeBytes"]);
const MAX_WASM32_COUNT = 0xffff_ffff;
const MIME_PATTERN =
  /^(?:\*\/\*|[a-z0-9!#$&^_.+-]+\/(?:\*|[a-z0-9!#$&^_.+-]+))$/;

function assertPlainObject(
  raw: unknown,
  label: string,
  tag: string,
  prop: string,
): Record<string, unknown> {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    throw new StaticEvalError(`${label} expects a plain options object.`, { tag, prop });
  }
  return raw as Record<string, unknown>;
}

/** Creates a declarative pointer (mouse/touch) sensor specification. */
export function pointerSensor(options: PointerSensorOptions = {}): DndSensorSpec {
  const obj = assertPlainObject(options, "pointerSensor(options)", "DndContext", "sensors");
  for (const key of Object.keys(obj)) {
    if (!POINTER_SENSOR_KEYS.has(key)) {
      throw new StaticEvalError(
        `pointerSensor() received unsupported option "${key}".`,
        { tag: "DndContext", prop: "sensors" },
      );
    }
  }

  const hasDistance = options.distance !== undefined;
  const hasDelay = options.delay !== undefined;
  if (hasDistance && hasDelay) {
    throw new StaticEvalError(
      `pointerSensor() cannot specify both "distance" and "delay" simultaneously.`,
      { tag: "DndContext", prop: "sensors" },
    );
  }
  if (options.tolerance !== undefined && !hasDelay) {
    throw new StaticEvalError(
      `pointerSensor({ tolerance }) requires "delay" to be specified.`,
      { tag: "DndContext", prop: "sensors" },
    );
  }
  if (hasDelay) {
    const delayMs = options.delay!;
    if (typeof delayMs !== "number" || !Number.isFinite(delayMs) || delayMs < 0) {
      throw new StaticEvalError(
        `pointerSensor({ delay }) expects a non-negative finite number of milliseconds.`,
        { tag: "DndContext", prop: "sensors" },
      );
    }
    const tolerance = options.tolerance ?? 5;
    if (typeof tolerance !== "number" || !Number.isFinite(tolerance) || tolerance < 0) {
      throw new StaticEvalError(
        `pointerSensor({ tolerance }) expects a non-negative finite number of pixels.`,
        { tag: "DndContext", prop: "sensors" },
      );
    }
    return Object.freeze({
      type: "pointer" as const,
      constraint: Object.freeze({ kind: "delay" as const, delayMs: Math.round(delayMs), tolerance }),
    });
  }
  const distance = options.distance ?? 0;
  if (typeof distance !== "number" || !Number.isFinite(distance) || distance < 0) {
    throw new StaticEvalError(
      `pointerSensor({ distance }) expects a non-negative finite number of pixels.`,
      { tag: "DndContext", prop: "sensors" },
    );
  }
  return Object.freeze({
    type: "pointer" as const,
    constraint: Object.freeze({ kind: "distance" as const, distance }),
  });
}

/** Creates a declarative keyboard drag-and-drop sensor specification (Space/Enter/Arrows/Esc). */
export function keyboardSensor(options: KeyboardSensorOptions = {}): DndSensorSpec {
  const obj = assertPlainObject(options, "keyboardSensor(options)", "DndContext", "sensors");
  for (const key of Object.keys(obj)) {
    if (!KEYBOARD_SENSOR_KEYS.has(key)) {
      throw new StaticEvalError(
        `keyboardSensor() received unsupported option "${key}".`,
        { tag: "DndContext", prop: "sensors" },
      );
    }
  }
  const stepPx = options.stepPx ?? 24;
  if (typeof stepPx !== "number" || !Number.isFinite(stepPx) || stepPx <= 0) {
    throw new StaticEvalError(
      `keyboardSensor({ stepPx }) expects a positive finite number of pixels.`,
      { tag: "DndContext", prop: "sensors" },
    );
  }
  return Object.freeze({ type: "keyboard" as const, stepPx });
}

export interface DefaultSensorsOptions {
  pointer?: PointerSensorOptions | false;
  keyboard?: KeyboardSensorOptions | false;
}

/**
 * Builds the default pointer + keyboard-fallback sensor list for `<DndContext sensors={...}>`,
 * ensuring keyboard drag accessibility remains enabled unless explicitly disabled.
 */
export function defaultSensors(options: DefaultSensorsOptions = {}): DndSensorSpec[] {
  const obj = assertPlainObject(options, "defaultSensors(options)", "DndContext", "sensors");
  for (const key of Object.keys(obj)) {
    if (key !== "pointer" && key !== "keyboard") {
      throw new StaticEvalError(
        `defaultSensors() received unsupported option "${key}".`,
        { tag: "DndContext", prop: "sensors" },
      );
    }
  }
  const out: DndSensorSpec[] = [];
  if (options.pointer !== false) {
    out.push(pointerSensor(options.pointer));
  }
  if (options.keyboard !== false) {
    out.push(keyboardSensor(options.keyboard));
  }
  if (out.length === 0) {
    throw new StaticEvalError(
      `defaultSensors() requires at least one enabled sensor (pointer or keyboard).`,
      { tag: "DndContext", prop: "sensors" },
    );
  }
  return out;
}

export type DndCollisionName =
  | "rect_intersection"
  | "closest_center"
  | "closest_corners"
  | "pointer_within"
  | "pointer_then_closest_corners";

export interface DndCollisionSpec {
  readonly kind: DndCollisionName;
}

/** Selects the droppable with the highest intersection ratio against the dragged rect. */
export const rectIntersection: DndCollisionSpec = Object.freeze({
  kind: "rect_intersection",
});

/** Selects the droppable whose center is closest to the dragged rect center. */
export const closestCenter: DndCollisionSpec = Object.freeze({
  kind: "closest_center",
});

/** Selects the droppable with the smallest average 4-corner distance (ideal for Kanban). */
export const closestCorners: DndCollisionSpec = Object.freeze({
  kind: "closest_corners",
});

/** Selects the innermost droppable containing the current pointer coordinates. */
export const pointerWithin: DndCollisionSpec = Object.freeze({
  kind: "pointer_within",
});

/** Prefers `pointerWithin`, falling back to `closestCorners` when outside all targets. */
export const pointerThenClosestCorners: DndCollisionSpec = Object.freeze({
  kind: "pointer_then_closest_corners",
});

export type DndModifierSpec =
  | { readonly kind: "restrict_to_vertical_axis" }
  | { readonly kind: "restrict_to_horizontal_axis" }
  | { readonly kind: "restrict_to_parent_element" }
  | { readonly kind: "restrict_to_window_edges" }
  | { readonly kind: "snap_center_to_cursor" }
  | { readonly kind: "snap_to_grid"; readonly gridSize: number };

export const restrictToVerticalAxis: DndModifierSpec = Object.freeze({
  kind: "restrict_to_vertical_axis",
});

export const restrictToHorizontalAxis: DndModifierSpec = Object.freeze({
  kind: "restrict_to_horizontal_axis",
});

export const restrictToParentElement: DndModifierSpec = Object.freeze({
  kind: "restrict_to_parent_element",
});

export const restrictToWindowEdges: DndModifierSpec = Object.freeze({
  kind: "restrict_to_window_edges",
});

export const snapCenterToCursor: DndModifierSpec = Object.freeze({
  kind: "snap_center_to_cursor",
});

/** Snaps drag translation deltas to multiples of `gridSize` pixels. */
export function createSnapModifier(gridSize: number): DndModifierSpec {
  if (typeof gridSize !== "number" || !Number.isFinite(gridSize) || gridSize <= 0) {
    throw new StaticEvalError(
      `createSnapModifier(gridSize) expects a positive finite grid size in pixels.`,
      { tag: "DndContext", prop: "modifiers" },
    );
  }
  return Object.freeze({ kind: "snap_to_grid", gridSize });
}

export type DndSortingStrategyName =
  | "vertical_list"
  | "horizontal_list"
  | "rect_sorting"
  | "grid_sorting";

export interface DndSortingStrategy {
  readonly kind: DndSortingStrategyName;
}

export const verticalListSortingStrategy: DndSortingStrategy = Object.freeze({
  kind: "vertical_list",
});

export const horizontalListSortingStrategy: DndSortingStrategy = Object.freeze({
  kind: "horizontal_list",
});

export const rectSortingStrategy: DndSortingStrategy = Object.freeze({
  kind: "rect_sorting",
});

export const gridSortingStrategy: DndSortingStrategy = Object.freeze({
  kind: "grid_sorting",
});

export interface AutoScrollOptions {
  enabled?: boolean;
  thresholdPx?: number;
  maxSpeedPxPerSec?: number;
}

export interface ResolvedAutoScrollSpec {
  enabled: boolean;
  thresholdPx: number;
  maxSpeedPxPerSec: number;
}

export interface DragDataInput {
  group?: string;
  container?: string;
  index?: number;
  attrs?: Record<string, string>;
}

export interface FileDropFilterInput {
  /** Allowed file extensions (e.g. `[".png", "jpg", ".tar.gz"]`). */
  extensions?: readonly string[];
  /** Allowed MIME patterns (e.g. `["image/*", "application/pdf"]`). */
  mimeTypes?: readonly string[];
  /** Maximum number of files accepted in a single drop gesture. */
  maxFiles?: number;
  /** Maximum size in bytes permitted for each dropped file. */
  maxSizeBytes?: number;
}

export interface ResolvedFileDropFilter {
  readonly extensions: readonly string[];
  readonly mimeTypes: readonly string[];
  readonly maxFiles?: number;
  readonly maxSizeBytes?: number;
}

export interface FileDropCandidate {
  readonly name?: string;
  readonly mimeType?: string;
  readonly sizeBytes?: number;
}

function normalizeFileExtension(raw: unknown): string {
  if (typeof raw !== "string") {
    throw new StaticEvalError(
      `File-drop extension entries must be non-empty strings.`,
      { tag: "Droppable", prop: "fileDrop" },
    );
  }
  const trimmed = raw.trim().toLowerCase();
  const normalized = trimmed.startsWith(".") ? trimmed : `.${trimmed}`;
  if (
    normalized.length < 2 ||
    normalized === ".." ||
    normalized.endsWith(".") ||
    normalized.includes("..") ||
    /[\s/*?\\[\]\u0000-\u001f\u007f]/.test(normalized)
  ) {
    throw new StaticEvalError(
      `Invalid file-drop extension "${raw}". Expected extensions like ".png" or ".tar.gz".`,
      { tag: "Droppable", prop: "fileDrop" },
    );
  }
  return normalized;
}

function normalizeMimePattern(raw: unknown): string {
  if (typeof raw !== "string") {
    throw new StaticEvalError(
      `File-drop mimeTypes entries must be non-empty strings.`,
      { tag: "Droppable", prop: "fileDrop" },
    );
  }
  const essence = raw.split(";")[0]!.trim().toLowerCase();
  if (!MIME_PATTERN.test(essence)) {
    throw new StaticEvalError(
      `Invalid file-drop MIME pattern "${raw}". Expected "type/subtype", "type/*", or "*/*".`,
      { tag: "Droppable", prop: "fileDrop" },
    );
  }
  return essence;
}

/** Validates and canonicalizes a declarative file-drop filter specification. */
export function createFileDropFilter(
  options: FileDropFilterInput = {},
): ResolvedFileDropFilter {
  const obj = assertPlainObject(options, "createFileDropFilter(options)", "Droppable", "fileDrop");
  for (const key of Object.keys(obj)) {
    if (!FILE_DROP_FILTER_KEYS.has(key)) {
      throw new StaticEvalError(
        `Unsupported file-drop filter key "${key}". Allowed keys: extensions, mimeTypes, maxFiles, maxSizeBytes.`,
        { tag: "Droppable", prop: "fileDrop" },
      );
    }
  }

  const extSet = new Set<string>();
  if (options.extensions !== undefined) {
    if (!Array.isArray(options.extensions)) {
      throw new StaticEvalError(
        `fileDrop.extensions must be an array of file extension strings.`,
        { tag: "Droppable", prop: "fileDrop" },
      );
    }
    for (const ext of options.extensions) {
      extSet.add(normalizeFileExtension(ext));
    }
  }

  const mimeSet = new Set<string>();
  if (options.mimeTypes !== undefined) {
    if (!Array.isArray(options.mimeTypes)) {
      throw new StaticEvalError(
        `fileDrop.mimeTypes must be an array of MIME strings.`,
        { tag: "Droppable", prop: "fileDrop" },
      );
    }
    for (const mime of options.mimeTypes) {
      mimeSet.add(normalizeMimePattern(mime));
    }
  }

  let maxFiles: number | undefined;
  if (options.maxFiles !== undefined) {
    if (
      typeof options.maxFiles !== "number" ||
      !Number.isSafeInteger(options.maxFiles) ||
      options.maxFiles <= 0 ||
      options.maxFiles > MAX_WASM32_COUNT
    ) {
      throw new StaticEvalError(
        `fileDrop.maxFiles must be a positive 32-bit safe integer.`,
        { tag: "Droppable", prop: "fileDrop" },
      );
    }
    maxFiles = options.maxFiles;
  }

  let maxSizeBytes: number | undefined;
  if (options.maxSizeBytes !== undefined) {
    if (
      typeof options.maxSizeBytes !== "number" ||
      !Number.isSafeInteger(options.maxSizeBytes) ||
      options.maxSizeBytes <= 0
    ) {
      throw new StaticEvalError(
        `fileDrop.maxSizeBytes must be a positive safe integer number of bytes.`,
        { tag: "Droppable", prop: "fileDrop" },
      );
    }
    maxSizeBytes = options.maxSizeBytes;
  }

  return Object.freeze({
    extensions: Object.freeze([...extSet].sort()),
    mimeTypes: Object.freeze([...mimeSet].sort()),
    ...(maxFiles !== undefined ? { maxFiles } : {}),
    ...(maxSizeBytes !== undefined ? { maxSizeBytes } : {}),
  });
}

function extractFileBasename(rawName: string): string {
  const trimmed = rawName.trim();
  const slashIdx = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  return (slashIdx >= 0 ? trimmed.slice(slashIdx + 1) : trimmed).toLowerCase();
}

function basenameMatchesExtension(base: string, ext: string): boolean {
  if (!base.endsWith(ext)) return false;
  const stemLen = base.length - ext.length;
  // Require a non-empty stem so Unix dotfiles like `.png` without a filename stem do not match `.png`.
  return stemLen > 0;
}

function mimeMatchesPattern(essence: string, pattern: string): boolean {
  if (pattern === "*/*") return true;
  if (pattern.endsWith("/*")) {
    const prefix = pattern.slice(0, -1);
    return essence.startsWith(prefix) && essence.length > prefix.length;
  }
  return essence === pattern;
}

/** Deterministically evaluates whether a dropped file candidate satisfies `filter`. */
export function matchesFileDropFilter(
  candidate: FileDropCandidate,
  filter: FileDropFilterInput | ResolvedFileDropFilter,
): boolean {
  if (!candidate || typeof candidate !== "object") return false;
  const resolved = createFileDropFilter(filter);

  if (candidate.sizeBytes !== undefined) {
    if (
      typeof candidate.sizeBytes !== "number" ||
      !Number.isFinite(candidate.sizeBytes) ||
      candidate.sizeBytes < 0
    ) {
      return false;
    }
    if (resolved.maxSizeBytes !== undefined && candidate.sizeBytes > resolved.maxSizeBytes) {
      return false;
    }
  }

  const hasExtRule = resolved.extensions.length > 0;
  const hasMimeRule = resolved.mimeTypes.length > 0;
  if (!hasExtRule && !hasMimeRule) {
    return true;
  }

  const baseName =
    typeof candidate.name === "string" && candidate.name.trim().length > 0
      ? extractFileBasename(candidate.name)
      : "";
  const rawEssence =
    typeof candidate.mimeType === "string" ? candidate.mimeType.split(";")[0]!.trim().toLowerCase() : "";
  const mimeEssence = MIME_PATTERN.test(rawEssence) && rawEssence !== "*/*" && !rawEssence.endsWith("/*")
    ? rawEssence
    : "";

  if (hasExtRule && hasMimeRule) {
    if (baseName.length === 0 && mimeEssence.length === 0) return false;
    if (
      baseName.length > 0 &&
      !resolved.extensions.some((ext) => basenameMatchesExtension(baseName, ext))
    ) {
      return false;
    }
    if (
      mimeEssence.length > 0 &&
      !resolved.mimeTypes.some((pat) => mimeMatchesPattern(mimeEssence, pat))
    ) {
      return false;
    }
    return true;
  }

  if (hasExtRule) {
    return (
      baseName.length > 0 &&
      resolved.extensions.some((ext) => basenameMatchesExtension(baseName, ext))
    );
  }

  return (
    mimeEssence.length > 0 &&
    resolved.mimeTypes.some((pat) => mimeMatchesPattern(mimeEssence, pat))
  );
}

/** Filters a list of dropped file candidates against `filter`, enforcing `maxFiles` truncation. */
export function filterDroppedFiles<T extends FileDropCandidate>(
  candidates: readonly T[],
  filter: FileDropFilterInput | ResolvedFileDropFilter,
): T[] {
  const resolved = createFileDropFilter(filter);
  const matched: T[] = [];
  for (const item of candidates) {
    if (matchesFileDropFilter(item, resolved)) {
      matched.push(item);
      if (resolved.maxFiles !== undefined && matched.length >= resolved.maxFiles) {
        break;
      }
    }
  }
  return matched;
}

/** Pure compile-time / utility helper mirroring `@dnd-kit/sortable`'s `arrayMove`. */
export function arrayMove<T>(items: readonly T[], from: number, to: number): T[] {
  const out = [...items];
  if (
    !Number.isInteger(from) ||
    !Number.isInteger(to) ||
    from < 0 ||
    from >= out.length ||
    to < 0 ||
    to >= out.length ||
    from === to
  ) {
    return out;
  }
  const [moved] = out.splice(from, 1);
  out.splice(to, 0, moved!);
  return out;
}
