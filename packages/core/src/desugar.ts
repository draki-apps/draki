import {
  StaticEvalError,
  type GradientInput,
  type InteractionState,
  type IrValue,
  type LengthInput,
  type PaddingInput,
  type PrimitiveTag,
} from "./types.ts";
import {
  applyUtilityToken,
  createBucketAcc,
  finalizeGradient,
  type BucketAccumulators,
} from "./tailwind/utilities.ts";

export { parseColorSpec, parseHexColor, type RgbaColor as RgbColor } from "./tailwind/palette.ts";
export {
  normalizeExplicitAlignment,
  normalizeExplicitColor,
  normalizeExplicitGradient,
  normalizeExplicitLength,
  normalizeExplicitPadding,
  normalizeExplicitRadius,
  normalizeExplicitShadow,
  normalizeExplicitWeight,
} from "./tailwind/normalize.ts";

const INTERACTION_PREFIXES: Record<string, InteractionState> = {
  hover: "hovered",
  active: "pressed",
  disabled: "disabled",
};

const DATA_VARIANT_RE = /^data-\[([a-zA-Z0-9_-]+)(?:=([^\]]+))?\]$/;

export interface DesugaredDataRule {
  attr: string;
  value?: string;
  props: Record<string, IrValue>;
  states: Partial<Record<InteractionState, Record<string, IrValue>>>;
  darkProps: Record<string, IrValue>;
  darkStates: Partial<Record<InteractionState, Record<string, IrValue>>>;
}

export interface DesugaredTailwind {
  props: Record<string, IrValue>;
  states: Partial<Record<InteractionState, Record<string, IrValue>>>;
  darkProps: Record<string, IrValue>;
  darkStates: Partial<Record<InteractionState, Record<string, IrValue>>>;
  dataRules: DesugaredDataRule[];
}

interface RuleBuckets {
  props: Record<string, IrValue>;
  states: Partial<Record<InteractionState, Record<string, IrValue>>>;
  darkProps: Record<string, IrValue>;
  darkStates: Partial<Record<InteractionState, Record<string, IrValue>>>;
  baseAcc: BucketAccumulators;
  darkAcc: BucketAccumulators;
  stateAccs: Partial<Record<InteractionState, BucketAccumulators>>;
  darkStateAccs: Partial<Record<InteractionState, BucketAccumulators>>;
}

function createRuleBuckets(): RuleBuckets {
  return {
    props: {},
    states: {},
    darkProps: {},
    darkStates: {},
    baseAcc: createBucketAcc(),
    darkAcc: createBucketAcc(),
    stateAccs: {},
    darkStateAccs: {},
  };
}

function applyVariantToBuckets(
  buckets: RuleBuckets,
  isDark: boolean,
  interactionState: InteractionState | undefined,
  utility: string,
  tag: PrimitiveTag,
  crossAxisProp: "align_x" | "align_y",
  fullToken: string,
): void {
  if (isDark && interactionState) {
    const bucket = (buckets.darkStates[interactionState] ??= {});
    const acc = (buckets.darkStateAccs[interactionState] ??= createBucketAcc());
    applyUtilityToken(utility, tag, crossAxisProp, bucket, acc, fullToken);
    if (acc.pad) bucket.padding = { kind: "padding", ...acc.pad };
  } else if (isDark) {
    applyUtilityToken(utility, tag, crossAxisProp, buckets.darkProps, buckets.darkAcc, fullToken);
    if (buckets.darkAcc.pad) buckets.darkProps.padding = { kind: "padding", ...buckets.darkAcc.pad };
  } else if (interactionState) {
    const bucket = (buckets.states[interactionState] ??= {});
    const acc = (buckets.stateAccs[interactionState] ??= createBucketAcc());
    applyUtilityToken(utility, tag, crossAxisProp, bucket, acc, fullToken);
    if (acc.pad) bucket.padding = { kind: "padding", ...acc.pad };
  } else {
    applyUtilityToken(utility, tag, crossAxisProp, buckets.props, buckets.baseAcc, fullToken);
    if (buckets.baseAcc.pad) buckets.props.padding = { kind: "padding", ...buckets.baseAcc.pad };
  }
}

function finalizeRuleBuckets(
  buckets: RuleBuckets,
  tag: PrimitiveTag,
  fallbackBaseAcc?: BucketAccumulators,
  fallbackDarkAcc?: BucketAccumulators,
): void {
  if (buckets.baseAcc.pad) buckets.props.padding = { kind: "padding", ...buckets.baseAcc.pad };
  if (buckets.darkAcc.pad) buckets.darkProps.padding = { kind: "padding", ...buckets.darkAcc.pad };

  const baseGrad = finalizeGradient(buckets.baseAcc.grad, fallbackBaseAcc?.grad, tag);
  if (baseGrad) buckets.props.gradient = baseGrad;
  const darkGrad = finalizeGradient(
    buckets.darkAcc.grad,
    buckets.baseAcc.grad ?? fallbackDarkAcc?.grad ?? fallbackBaseAcc?.grad,
    tag,
  );
  if (darkGrad) buckets.darkProps.gradient = darkGrad;

  for (const [k, acc] of Object.entries(buckets.stateAccs)) {
    const g = finalizeGradient(acc?.grad, buckets.baseAcc.grad ?? fallbackBaseAcc?.grad, tag);
    if (g) (buckets.states[k as InteractionState] ??= {}).gradient = g;
  }
  for (const [k, acc] of Object.entries(buckets.darkStateAccs)) {
    const g = finalizeGradient(
      acc?.grad,
      buckets.darkAcc.grad ?? buckets.baseAcc.grad ?? fallbackDarkAcc?.grad ?? fallbackBaseAcc?.grad,
      tag,
    );
    if (g) (buckets.darkStates[k as InteractionState] ??= {}).gradient = g;
  }
}

/**
 * Desugar Tailwind utility classes (including `dark:`, `hover:`, `active:`, `disabled:`,
 * `data-[key]:`, `data-[key=val]:`, color alpha `/20`, per-corner radii, linear gradients,
 * shadows, and animations) into IR.
 */
export function desugarTailwindClasses(
  classStr: string,
  tag: PrimitiveTag,
  crossAxisProp: "align_x" | "align_y" = "align_x",
): DesugaredTailwind {
  const root = createRuleBuckets();
  const dataRuleMap = new Map<string, { attr: string; value?: string; buckets: RuleBuckets }>();

  for (const fullToken of classStr.split(/\s+/).filter(Boolean)) {
    const parts = fullToken.split(":");
    if (parts.length === 1) {
      applyUtilityToken(fullToken, tag, crossAxisProp, root.props, root.baseAcc, fullToken);
      continue;
    }

    const utility = parts.pop()!;
    let isDark = false;
    let interactionState: InteractionState | undefined;
    let dataAttr: string | undefined;
    let dataValue: string | undefined;

    for (const prefix of parts) {
      if (prefix === "dark") {
        if (isDark) {
          throw new StaticEvalError(`Duplicate "dark:" prefix in "${fullToken}" on <${tag}>.`, {
            tag,
            prop: "class",
          });
        }
        isDark = true;
      } else if (prefix in INTERACTION_PREFIXES) {
        if (interactionState) {
          throw new StaticEvalError(
            `Stacked interactive pseudo-classes are not supported in "${fullToken}" on <${tag}>.`,
            { tag, prop: "class" },
          );
        }
        interactionState = INTERACTION_PREFIXES[prefix]!;
      } else {
        const dataMatch = DATA_VARIANT_RE.exec(prefix);
        if (dataMatch) {
          if (dataAttr !== undefined) {
            throw new StaticEvalError(
              `Duplicate "data-[...]" prefix in "${fullToken}" on <${tag}>.`,
              { tag, prop: "class" },
            );
          }
          dataAttr = dataMatch[1]!;
          dataValue = dataMatch[2];
        } else {
          throw new StaticEvalError(
            `Unsupported Tailwind variant prefix "${prefix}:" in "${fullToken}" on <${tag}>. ` +
              `Supported variants: dark:, hover:, active:, disabled:, data-[...]:.`,
            { tag, prop: "class" },
          );
        }
      }
    }

    if (dataAttr !== undefined) {
      const mapKey = dataValue === undefined ? dataAttr : `${dataAttr}=${dataValue}`;
      let entry = dataRuleMap.get(mapKey);
      if (!entry) {
        entry = {
          attr: dataAttr,
          ...(dataValue !== undefined ? { value: dataValue } : {}),
          buckets: createRuleBuckets(),
        };
        dataRuleMap.set(mapKey, entry);
      }
      applyVariantToBuckets(
        entry.buckets,
        isDark,
        interactionState,
        utility,
        tag,
        crossAxisProp,
        fullToken,
      );
    } else {
      applyVariantToBuckets(
        root,
        isDark,
        interactionState,
        utility,
        tag,
        crossAxisProp,
        fullToken,
      );
    }
  }

  finalizeRuleBuckets(root, tag);

  const dataRules: DesugaredDataRule[] = [];
  for (const entry of dataRuleMap.values()) {
    finalizeRuleBuckets(entry.buckets, tag, root.baseAcc, root.darkAcc);
    dataRules.push({
      attr: entry.attr,
      ...(entry.value !== undefined ? { value: entry.value } : {}),
      props: entry.buckets.props,
      states: entry.buckets.states,
      darkProps: entry.buckets.darkProps,
      darkStates: entry.buckets.darkStates,
    });
  }

  return {
    props: root.props,
    states: root.states,
    darkProps: root.darkProps,
    darkStates: root.darkStates,
    dataRules,
  };
}

export type { GradientInput, LengthInput, PaddingInput };
