import {
  MOTION_CURVE_SAMPLES,
  NAMED_BEZIER_CURVES,
  bakeEaseFn,
  bakeSpringCurve,
  evalChannelAt,
  evaluateAnticipate,
  evaluateCubicBezier,
  resolveKeyframeTimes,
  springParamsFromBounce,
} from "./motion/curves.ts";
import { buildResolvedPose, normalizePose, parseAnimateChannels } from "./motion/pose.ts";
import {
  StaticEvalError,
  type IrMotionSpec,
  type IrNode,
  type MotionSpringSpec,
  type MotionTransition,
  type MotionVariants,
  type PrimitiveSpec,
  type ResolvedMotionPose,
} from "./types.ts";

export {
  MOTION_CURVE_SAMPLES,
  bakeSpringCurve,
  evaluateCubicBezier,
  springParamsFromBounce,
};

export const MOTION_PRIMITIVE_SPEC: PrimitiveSpec = {
  tag: "Motion",
  allowedProps: new Set([
    "initial",
    "animate",
    "exit",
    "while_hover",
    "while_tap",
    "variants",
    "transition",
    "when",
    "clip",
    "unmount_on_exit",
    "skip_initial_enter",
    "layout",
    "layout_id",
  ]),
  allowStateChild: false,
  allowWidgetChild: true,
};

export interface StaggerConfig {
  staggerChildren: number;
  delayChildren: number;
  staggerDirection: 1 | -1;
}

export interface LoweredMotionResult {
  spec: IrMotionSpec;
  stagger?: StaggerConfig;
}

/**
 * Apply compile-time `staggerChildren` / `delayChildren` choreography to the immediate
 * descendant `<Motion>` nodes inside a container's lowered IR children.
 */
export function applyStaggerToMotionChildren(
  children: IrNode["children"],
  stagger: StaggerConfig,
): void {
  const targets: IrMotionSpec[] = [];

  function collect(list: IrNode["children"]): void {
    for (const child of list) {
      if (child.kind !== "node") continue;
      const n = child.node;
      if (n.tag === "Motion" && n.props.motion?.kind === "motion") {
        targets.push(n.props.motion);
        continue;
      }
      collect(n.children);
      if (n.props.fallback?.kind === "node") {
        collect([{ kind: "node", node: n.props.fallback.node }]);
      }
    }
  }

  collect(children);
  const count = targets.length;
  for (let i = 0; i < count; i++) {
    const order = stagger.staggerDirection === -1 ? count - 1 - i : i;
    const addedDelay = stagger.delayChildren + order * stagger.staggerChildren;
    targets[i]!.delay = Number((targets[i]!.delay + addedDelay).toFixed(5));
  }
}

function resolveVariantProp(
  raw: unknown,
  variants: MotionVariants | undefined,
  propName: string,
): unknown {
  if (typeof raw !== "string") return raw;
  if (!variants) {
    throw new StaticEvalError(
      `<Motion ${propName}="${raw}"> requires a matching "variants" object prop.`,
      { tag: "Motion", prop: propName },
    );
  }
  if (!(raw in variants)) {
    throw new StaticEvalError(
      `Unknown variant "${raw}" in <Motion ${propName}="${raw}">. Available variants: ${Object.keys(variants).join(", ")}.`,
      { tag: "Motion", prop: propName },
    );
  }
  return variants[raw];
}

function resolveTransitionCurve(tr: MotionTransition): {
  duration: number;
  curve: number[];
  spring?: MotionSpringSpec;
} {
  const inferredSpring =
    tr.type === "spring" ||
    (tr.type === undefined &&
      (tr.stiffness !== undefined ||
        tr.damping !== undefined ||
        tr.bounce !== undefined ||
        tr.visualDuration !== undefined));
  const type = inferredSpring ? "spring" : (tr.type ?? "tween");

  if (type === "spring") {
    let stiffness: number;
    let damping: number;
    let mass: number;

    if (tr.bounce !== undefined || tr.visualDuration !== undefined) {
      const bounce = tr.bounce ?? 0;
      const visualDuration = tr.visualDuration ?? tr.duration ?? 0.35;
      if (typeof bounce !== "number" || !Number.isFinite(bounce) || bounce < -0.95 || bounce > 0.95) {
        throw new StaticEvalError(
          `<Motion transition.bounce> must be a finite number in [-0.95, 0.95].`,
          { tag: "Motion", prop: "transition" },
        );
      }
      if (
        typeof visualDuration !== "number" ||
        !Number.isFinite(visualDuration) ||
        visualDuration <= 0
      ) {
        throw new StaticEvalError(
          `<Motion transition.visualDuration> must be a positive number (seconds).`,
          { tag: "Motion", prop: "transition" },
        );
      }
      const derived = springParamsFromBounce(bounce, visualDuration);
      stiffness = tr.stiffness ?? derived.stiffness;
      damping = tr.damping ?? derived.damping;
      mass = tr.mass ?? derived.mass;
    } else {
      stiffness = tr.stiffness ?? 260;
      damping = tr.damping ?? 22;
      mass = tr.mass ?? 1;
    }

    if (
      typeof stiffness !== "number" ||
      !Number.isFinite(stiffness) ||
      stiffness <= 0 ||
      typeof damping !== "number" ||
      !Number.isFinite(damping) ||
      damping <= 0 ||
      typeof mass !== "number" ||
      !Number.isFinite(mass) ||
      mass <= 0
    ) {
      throw new StaticEvalError(
        `<Motion transition> spring parameters (stiffness, damping, mass) must be positive numbers.`,
        { tag: "Motion", prop: "transition" },
      );
    }
    if (
      tr.duration !== undefined &&
      (typeof tr.duration !== "number" || !Number.isFinite(tr.duration) || tr.duration <= 0)
    ) {
      throw new StaticEvalError(`<Motion transition.duration> must be a positive number (seconds).`, {
        tag: "Motion",
        prop: "transition",
      });
    }
    const baked = bakeSpringCurve(stiffness, damping, mass, tr.duration);
    return {
      ...baked,
      spring: { stiffness, damping, mass },
    };
  }
  if (type !== "tween") {
    throw new StaticEvalError(`<Motion transition.type> must be "tween" or "spring".`, {
      tag: "Motion",
      prop: "transition",
    });
  }

  const duration = tr.duration ?? 0.35;
  if (typeof duration !== "number" || !Number.isFinite(duration) || duration <= 0) {
    throw new StaticEvalError(`<Motion transition.duration> must be a positive number (seconds).`, {
      tag: "Motion",
      prop: "transition",
    });
  }
  const ease = tr.ease ?? "easeOut";
  if (typeof ease === "function") return { duration, curve: bakeEaseFn(ease) };
  if (typeof ease === "string") {
    if (ease === "anticipate") return { duration, curve: bakeEaseFn(evaluateAnticipate) };
    const bez = NAMED_BEZIER_CURVES[ease];
    if (!bez) {
      throw new StaticEvalError(
        `Unknown <Motion transition.ease> "${ease}". Supported: ${[
          ...Object.keys(NAMED_BEZIER_CURVES),
          "anticipate",
        ].join(", ")}, [x1, y1, x2, y2], or (t) => y.`,
        { tag: "Motion", prop: "transition" },
      );
    }
    return {
      duration,
      curve: bakeEaseFn((t) => evaluateCubicBezier(bez[0], bez[1], bez[2], bez[3], t)),
    };
  }
  if (
    Array.isArray(ease) &&
    ease.length === 4 &&
    ease.every((n) => typeof n === "number" && Number.isFinite(n))
  ) {
    const [x1, y1, x2, y2] = ease as [number, number, number, number];
    if (x1 < 0 || x1 > 1 || x2 < 0 || x2 > 1) {
      throw new StaticEvalError(
        `Cubic-bezier control points x1 and x2 must be within [0, 1], got [${ease.join(", ")}].`,
        { tag: "Motion", prop: "transition" },
      );
    }
    return {
      duration,
      curve: bakeEaseFn((t) => evaluateCubicBezier(x1, y1, x2, y2, t)),
    };
  }
  throw new StaticEvalError(
    `<Motion transition.ease> must be an easing name, [x1, y1, x2, y2] cubic-bezier tuple, or pure JS function (t) => y.`,
    { tag: "Motion", prop: "transition" },
  );
}

/**
 * Validate and compile `<Motion>` props into a pure-data `IrMotionSpec`.
 */
export function lowerMotionProps(
  rawProps: Record<string, unknown>,
): LoweredMotionResult {
  const IDENTITY: ResolvedMotionPose = { x: 0, y: 0, scale: 1 };

  let variants: MotionVariants | undefined;
  if (rawProps.variants !== undefined) {
    if (
      typeof rawProps.variants !== "object" ||
      rawProps.variants === null ||
      Array.isArray(rawProps.variants)
    ) {
      throw new StaticEvalError(`<Motion variants={...}> must be a plain record of named poses.`, {
        tag: "Motion",
        prop: "variants",
      });
    }
    variants = rawProps.variants as MotionVariants;
  }

  const resolvedInitialInput = resolveVariantProp(rawProps.initial, variants, "initial");
  const resolvedAnimateInput = resolveVariantProp(rawProps.animate, variants, "animate");
  const resolvedExitInput = resolveVariantProp(rawProps.exit, variants, "exit");
  const resolvedHoverInput = resolveVariantProp(rawProps.whileHover, variants, "whileHover");
  const resolvedTapInput = resolveVariantProp(rawProps.whileTap, variants, "whileTap");

  const rawInitial =
    resolvedInitialInput !== undefined
      ? normalizePose(resolvedInitialInput, "initial", IDENTITY)
      : undefined;

  const animateChannels = parseAnimateChannels(resolvedAnimateInput, rawInitial ?? IDENTITY);
  const animate = animateChannels.endPose;
  const initial = rawInitial ?? animateChannels.startPose;
  const exit =
    resolvedExitInput !== undefined
      ? normalizePose(resolvedExitInput, "exit", initial)
      : undefined;
  const whileHover =
    resolvedHoverInput !== undefined
      ? normalizePose(resolvedHoverInput, "whileHover", animate)
      : undefined;
  const whileTap =
    resolvedTapInput !== undefined
      ? normalizePose(resolvedTapInput, "whileTap", whileHover ?? animate)
      : undefined;

  const rawTransition = rawProps.transition;
  let tr: MotionTransition = {};
  if (rawTransition !== undefined) {
    if (typeof rawTransition !== "object" || rawTransition === null || Array.isArray(rawTransition)) {
      throw new StaticEvalError(`<Motion transition={...}> must be an object.`, {
        tag: "Motion",
        prop: "transition",
      });
    }
    tr = rawTransition as MotionTransition;
  }

  const delay = tr.delay ?? 0;
  if (typeof delay !== "number" || !Number.isFinite(delay) || delay < 0) {
    throw new StaticEvalError(`<Motion transition.delay> must be a non-negative number (seconds).`, {
      tag: "Motion",
      prop: "transition",
    });
  }

  let stagger: StaggerConfig | undefined;
  if (tr.staggerChildren !== undefined || tr.delayChildren !== undefined) {
    const staggerChildren = tr.staggerChildren ?? 0;
    const delayChildren = tr.delayChildren ?? 0;
    const staggerDirection = tr.staggerDirection ?? 1;
    if (typeof staggerChildren !== "number" || !Number.isFinite(staggerChildren) || staggerChildren < 0) {
      throw new StaticEvalError(`<Motion transition.staggerChildren> must be a non-negative number (seconds).`, { tag: "Motion", prop: "transition" });
    }
    if (typeof delayChildren !== "number" || !Number.isFinite(delayChildren) || delayChildren < 0) {
      throw new StaticEvalError(`<Motion transition.delayChildren> must be a non-negative number (seconds).`, { tag: "Motion", prop: "transition" });
    }
    if (staggerDirection !== 1 && staggerDirection !== -1) {
      throw new StaticEvalError(`<Motion transition.staggerDirection> must be 1 or -1.`, { tag: "Motion", prop: "transition" });
    }
    stagger = { staggerChildren, delayChildren, staggerDirection };
  }

  let repeat = 0;
  if (tr.repeat !== undefined) {
    if (tr.repeat === Number.POSITIVE_INFINITY) repeat = -1;
    else if (typeof tr.repeat === "number" && Number.isInteger(tr.repeat) && tr.repeat >= 0) {
      repeat = tr.repeat;
    } else {
      throw new StaticEvalError(`<Motion transition.repeat> must be a non-negative integer or Infinity.`, { tag: "Motion", prop: "transition" });
    }
  }

  const repeatTypeRaw = tr.repeatType ?? "loop";
  if (repeatTypeRaw !== "loop" && repeatTypeRaw !== "reverse" && repeatTypeRaw !== "mirror") {
    throw new StaticEvalError(`<Motion transition.repeatType> must be "loop", "reverse", or "mirror".`, { tag: "Motion", prop: "transition" });
  }
  const repeatType: "loop" | "reverse" = repeatTypeRaw === "loop" ? "loop" : "reverse";

  if (rawProps.clip !== undefined && typeof rawProps.clip !== "boolean") {
    throw new StaticEvalError(`<Motion clip={...}> must be a boolean.`, {
      tag: "Motion",
      prop: "clip",
    });
  }
  if (rawProps.unmountOnExit !== undefined && typeof rawProps.unmountOnExit !== "boolean") {
    throw new StaticEvalError(`<Motion unmountOnExit={...}> must be a boolean.`, {
      tag: "Motion",
      prop: "unmountOnExit",
    });
  }
  if (
    rawProps.skipInitialEnter !== undefined &&
    typeof rawProps.skipInitialEnter !== "boolean"
  ) {
    throw new StaticEvalError(`<Motion skipInitialEnter={...}> must be a boolean.`, {
      tag: "Motion",
      prop: "skipInitialEnter",
    });
  }
  if (rawProps.layout !== undefined && typeof rawProps.layout !== "boolean") {
    throw new StaticEvalError(`<Motion layout={...}> must be a boolean.`, {
      tag: "Motion",
      prop: "layout",
    });
  }
  if (
    rawProps.layoutId !== undefined &&
    (typeof rawProps.layoutId !== "string" || rawProps.layoutId.trim().length === 0)
  ) {
    throw new StaticEvalError(`<Motion layoutId={...}> must be a non-empty string.`, {
      tag: "Motion",
      prop: "layoutId",
    });
  }

  const { duration, curve, spring } = resolveTransitionCurve(tr);

  let keyframes: ResolvedMotionPose[] | undefined;
  if (animateChannels.hasArray) {
    const xFrames = animateChannels.x ?? [initial.x, animate.x];
    const yFrames = animateChannels.y ?? [initial.y, animate.y];
    const sxFrames = animateChannels.scaleX ?? [
      initial.scale_x ?? initial.scale,
      animate.scale_x ?? animate.scale,
    ];
    const syFrames = animateChannels.scaleY ?? [
      initial.scale_y ?? initial.scale,
      animate.scale_y ?? animate.scale,
    ];
    const rFrames = animateChannels.rotate ?? [initial.rotate ?? 0, animate.rotate ?? 0];
    const oFrames = animateChannels.opacity ?? [initial.opacity ?? 1, animate.opacity ?? 1];
    const wFrames =
      animateChannels.width ??
      (initial.width !== undefined || animate.width !== undefined
        ? [initial.width ?? animate.width ?? 0, animate.width ?? initial.width ?? 0]
        : undefined);
    const hFrames =
      animateChannels.height ??
      (initial.height !== undefined || animate.height !== undefined
        ? [initial.height ?? animate.height ?? 0, animate.height ?? initial.height ?? 0]
        : undefined);

    const xTimes = resolveKeyframeTimes(xFrames.length, animateChannels.x ? tr.times : undefined);
    const yTimes = resolveKeyframeTimes(yFrames.length, animateChannels.y ? tr.times : undefined);
    const sxTimes = resolveKeyframeTimes(sxFrames.length, animateChannels.scaleX ? tr.times : undefined);
    const syTimes = resolveKeyframeTimes(syFrames.length, animateChannels.scaleY ? tr.times : undefined);
    const rTimes = resolveKeyframeTimes(rFrames.length, animateChannels.rotate ? tr.times : undefined);
    const oTimes = resolveKeyframeTimes(oFrames.length, animateChannels.opacity ? tr.times : undefined);
    const wTimes = wFrames
      ? resolveKeyframeTimes(wFrames.length, animateChannels.width ? tr.times : undefined)
      : undefined;
    const hTimes = hFrames
      ? resolveKeyframeTimes(hFrames.length, animateChannels.height ? tr.times : undefined)
      : undefined;

    keyframes = [];
    for (let i = 0; i < MOTION_CURVE_SAMPLES; i++) {
      const t = i / (MOTION_CURVE_SAMPLES - 1);
      keyframes.push(
        buildResolvedPose({
          x: Number(evalChannelAt(xFrames, xTimes, curve, t).toFixed(4)),
          y: Number(evalChannelAt(yFrames, yTimes, curve, t).toFixed(4)),
          scaleX: Number(evalChannelAt(sxFrames, sxTimes, curve, t).toFixed(5)),
          scaleY: Number(evalChannelAt(syFrames, syTimes, curve, t).toFixed(5)),
          rotate: Number(evalChannelAt(rFrames, rTimes, curve, t).toFixed(4)),
          opacity: Number(
            Math.min(1, Math.max(0, evalChannelAt(oFrames, oTimes, curve, t))).toFixed(5),
          ),
          ...(wFrames && wTimes
            ? { width: Number(Math.max(0, evalChannelAt(wFrames, wTimes, curve, t)).toFixed(3)) }
            : {}),
          ...(hFrames && hTimes
            ? { height: Number(Math.max(0, evalChannelAt(hFrames, hTimes, curve, t)).toFixed(3)) }
            : {}),
        }),
      );
    }
  }

  const animatesSize =
    initial.width !== undefined ||
    initial.height !== undefined ||
    animate.width !== undefined ||
    animate.height !== undefined ||
    exit?.width !== undefined ||
    exit?.height !== undefined;
  const clip = rawProps.clip !== undefined ? (rawProps.clip as boolean) : animatesSize;
  const unmountOnExit = rawProps.unmountOnExit === true;
  const skipInitialEnter = rawProps.skipInitialEnter === true;
  const layout = rawProps.layout === true;
  const layoutId =
    typeof rawProps.layoutId === "string" ? rawProps.layoutId.trim() : undefined;

  const orchestratorOnly =
    Boolean(stagger) &&
    rawProps.initial === undefined &&
    rawProps.animate === undefined &&
    rawProps.exit === undefined &&
    rawProps.whileHover === undefined &&
    rawProps.whileTap === undefined &&
    rawProps.when === undefined &&
    !layout &&
    !layoutId;

  return {
    spec: {
      kind: "motion",
      initial,
      animate,
      ...(exit ? { exit } : {}),
      ...(whileHover ? { while_hover: whileHover } : {}),
      ...(whileTap ? { while_tap: whileTap } : {}),
      duration,
      delay,
      repeat,
      repeat_type: repeatType,
      curve,
      ...(spring ? { spring } : {}),
      ...(clip ? { clip: true } : {}),
      ...(unmountOnExit ? { unmount_on_exit: true } : {}),
      ...(skipInitialEnter ? { skip_initial_enter: true } : {}),
      ...(layout ? { layout: true } : {}),
      ...(layoutId ? { layout_id: layoutId } : {}),
      ...(keyframes ? { keyframes } : {}),
      ...(orchestratorOnly ? { orchestrator_only: true } : {}),
    },
    ...(stagger ? { stagger } : {}),
  };
}
