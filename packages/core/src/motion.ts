import {
  MOTION_CURVE_SAMPLES,
  NAMED_BEZIER_CURVES,
  bakeEaseFn,
  bakeSpringCurve,
  evalChannelAt,
  evaluateAnticipate,
  evaluateCubicBezier,
  resolveKeyframeTimes,
} from "./motion/curves.ts";
import { normalizePose, parseAnimateChannels } from "./motion/pose.ts";
import {
  StaticEvalError,
  type IrMotionSpec,
  type IrNode,
  type MotionTransition,
  type PrimitiveSpec,
  type ResolvedMotionPose,
} from "./types.ts";

export { MOTION_CURVE_SAMPLES, bakeSpringCurve, evaluateCubicBezier };

export const MOTION_PRIMITIVE_SPEC: PrimitiveSpec = {
  tag: "Motion",
  allowedProps: new Set([
    "initial",
    "animate",
    "while_hover",
    "while_tap",
    "transition",
    "when",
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

function resolveTransitionCurve(tr: MotionTransition): {
  duration: number;
  curve: number[];
} {
  const type = tr.type ?? "tween";
  if (type === "spring") {
    const stiffness = tr.stiffness ?? 260;
    const damping = tr.damping ?? 22;
    const mass = tr.mass ?? 1;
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
    return bakeSpringCurve(stiffness, damping, mass, tr.duration);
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

  const rawInitial =
    rawProps.initial !== undefined
      ? normalizePose(rawProps.initial, "initial", IDENTITY)
      : undefined;

  const animateChannels = parseAnimateChannels(rawProps.animate, rawInitial ?? IDENTITY);
  const animate = animateChannels.endPose;
  const initial = rawInitial ?? animateChannels.startPose;
  const whileHover =
    rawProps.whileHover !== undefined
      ? normalizePose(rawProps.whileHover, "whileHover", animate)
      : undefined;
  const whileTap =
    rawProps.whileTap !== undefined
      ? normalizePose(rawProps.whileTap, "whileTap", whileHover ?? animate)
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

  const { duration, curve } = resolveTransitionCurve(tr);

  let keyframes: ResolvedMotionPose[] | undefined;
  if (animateChannels.hasArray) {
    const xFrames = animateChannels.x ?? [initial.x, animate.x];
    const yFrames = animateChannels.y ?? [initial.y, animate.y];
    const sFrames = animateChannels.scale ?? [initial.scale, animate.scale];
    const xTimes = resolveKeyframeTimes(xFrames.length, animateChannels.x ? tr.times : undefined);
    const yTimes = resolveKeyframeTimes(yFrames.length, animateChannels.y ? tr.times : undefined);
    const sTimes = resolveKeyframeTimes(sFrames.length, animateChannels.scale ? tr.times : undefined);
    keyframes = [];
    for (let i = 0; i < MOTION_CURVE_SAMPLES; i++) {
      const t = i / (MOTION_CURVE_SAMPLES - 1);
      keyframes.push({
        x: Number(evalChannelAt(xFrames, xTimes, curve, t).toFixed(4)),
        y: Number(evalChannelAt(yFrames, yTimes, curve, t).toFixed(4)),
        scale: Number(evalChannelAt(sFrames, sTimes, curve, t).toFixed(5)),
      });
    }
  }

  const orchestratorOnly =
    Boolean(stagger) &&
    rawProps.initial === undefined &&
    rawProps.animate === undefined &&
    rawProps.whileHover === undefined &&
    rawProps.whileTap === undefined &&
    rawProps.when === undefined;

  return {
    spec: {
      kind: "motion",
      initial,
      animate,
      ...(whileHover ? { while_hover: whileHover } : {}),
      ...(whileTap ? { while_tap: whileTap } : {}),
      duration,
      delay,
      repeat,
      repeat_type: repeatType,
      curve,
      ...(keyframes ? { keyframes } : {}),
      ...(orchestratorOnly ? { orchestrator_only: true } : {}),
    },
    ...(stagger ? { stagger } : {}),
  };
}
