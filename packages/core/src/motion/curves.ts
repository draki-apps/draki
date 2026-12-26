import { StaticEvalError } from "../types.ts";

export const MOTION_CURVE_SAMPLES = 65; // indices 0..=64

export const NAMED_BEZIER_CURVES: Record<string, readonly [number, number, number, number]> = {
  linear: [0, 0, 1, 1],
  easeIn: [0.42, 0, 1, 1],
  easeOut: [0, 0, 0.58, 1],
  easeInOut: [0.42, 0, 0.58, 1],
  circIn: [0.55, 0, 1, 0.45],
  circOut: [0, 0.55, 0.45, 1],
  circInOut: [0.85, 0, 0.15, 1],
  backIn: [0.36, 0, 0.66, -0.56],
  backOut: [0.34, 1.56, 0.64, 1],
  backInOut: [0.68, -0.6, 0.32, 1.6],
  apple: [0.22, 1, 0.36, 1],
};

/**
 * Converts perceptual Apple/SwiftUI spring parameters (`bounce` in `[-0.95, 0.95]`,
 * `visualDuration` in seconds) into exact physical `{ stiffness, damping, mass }`.
 */
export function springParamsFromBounce(
  bounce: number,
  visualDuration: number,
): { stiffness: number; damping: number; mass: number } {
  const duration = Math.min(Math.max(visualDuration, 0.05), 5.0);
  const clampedBounce = Math.min(Math.max(bounce, -0.95), 0.95);
  const mass = 1;
  const omega = (2 * Math.PI) / duration;
  const stiffness = Number((omega * omega * mass).toFixed(3));
  const dampingRatio = clampedBounce >= 0 ? 1 - clampedBounce : 1 / (1 + clampedBounce);
  const damping = Number((2 * dampingRatio * Math.sqrt(stiffness * mass)).toFixed(3));
  return { stiffness, damping, mass };
}

function cubicAt(p1: number, p2: number, u: number): number {
  const inv = 1 - u;
  return 3 * inv * inv * u * p1 + 3 * inv * u * u * p2 + u * u * u;
}

function cubicDerivAt(p1: number, p2: number, u: number): number {
  const inv = 1 - u;
  return 3 * inv * inv * p1 + 6 * inv * u * (p2 - p1) + 3 * u * u * (1 - p2);
}

/**
 * Evaluate standard CSS/Motion `cubic-bezier(x1, y1, x2, y2)` at progress `x` in [0, 1].
 */
export function evaluateCubicBezier(
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  x: number,
): number {
  if (x <= 0) return 0;
  if (x >= 1) return 1;
  if (x1 === y1 && x2 === y2) return x;

  let lo = 0;
  let hi = 1;
  let u = x;
  for (let i = 0; i < 8; i++) {
    const err = cubicAt(x1, x2, u) - x;
    if (Math.abs(err) < 1e-6) break;
    if (err < 0) lo = u;
    else hi = u;
    const d = cubicDerivAt(x1, x2, u);
    if (Math.abs(d) > 1e-6) {
      const next = u - err / d;
      u = next > lo && next < hi ? next : (lo + hi) * 0.5;
    } else {
      u = (lo + hi) * 0.5;
    }
  }
  return cubicAt(y1, y2, u);
}

export function evaluateAnticipate(t: number): number {
  if (t <= 0) return 0;
  if (t >= 1) return 1;
  const s = 1.70158 * 1.525;
  if (t < 0.5) {
    const u = t * 2;
    return 0.5 * (u * u * ((s + 1) * u - s));
  }
  const u = t * 2 - 2;
  return 0.5 * (u * u * ((s + 1) * u + s) + 2);
}

/**
 * Bake a damped harmonic spring (`m*x'' + c*x' + k*(x - 1) = 0`) at compile time
 * into a 65-sample LUT + exact settling duration in seconds.
 */
export function bakeSpringCurve(
  stiffness: number,
  damping: number,
  mass: number,
  explicitDuration?: number,
): { duration: number; curve: number[] } {
  const dt = 0.002;
  const maxSeconds =
    explicitDuration !== undefined ? Math.min(Math.max(explicitDuration, 0.05), 10) : 4.0;
  const history: number[] = [0];

  let x = 0;
  let v = 0;
  let settledTime = maxSeconds;
  let settleStreak = 0;

  const accel = (pos: number, vel: number) =>
    (-stiffness * (pos - 1) - damping * vel) / mass;

  const maxSteps = Math.ceil(maxSeconds / dt);
  for (let step = 1; step <= maxSteps; step++) {
    const k1x = v;
    const k1v = accel(x, v);

    const k2x = v + 0.5 * dt * k1v;
    const k2v = accel(x + 0.5 * dt * k1x, k2x);

    const k3x = v + 0.5 * dt * k2v;
    const k3v = accel(x + 0.5 * dt * k2x, k3x);

    const k4x = v + dt * k3v;
    const k4v = accel(x + dt * k3x, k4x);

    x += (dt / 6) * (k1x + 2 * k2x + 2 * k3x + k4x);
    v += (dt / 6) * (k1v + 2 * k2v + 2 * k3v + k4v);
    history.push(x);

    if (explicitDuration === undefined) {
      if (Math.abs(1 - x) < 0.0015 && Math.abs(v) < 0.005) {
        settleStreak += 1;
        if (settleStreak >= 10) {
          settledTime = step * dt;
          break;
        }
      } else {
        settleStreak = 0;
      }
    }
  }

  const duration =
    explicitDuration !== undefined
      ? explicitDuration
      : Math.max(0.12, Number(settledTime.toFixed(3)));
  const lastIdx = history.length - 1;
  const curve: number[] = [];

  for (let i = 0; i < MOTION_CURVE_SAMPLES; i++) {
    if (i === 0) {
      curve.push(0);
      continue;
    }
    if (i === MOTION_CURVE_SAMPLES - 1) {
      curve.push(1);
      continue;
    }
    const pos = (i / (MOTION_CURVE_SAMPLES - 1)) * lastIdx;
    const idx = Math.floor(pos);
    const frac = pos - idx;
    const a = history[idx] ?? 1;
    const b = history[Math.min(idx + 1, lastIdx)] ?? 1;
    curve.push(Number((a + (b - a) * frac).toFixed(5)));
  }

  return { duration, curve };
}

export function bakeEaseFn(fn: (t: number) => number): number[] {
  const curve: number[] = [];
  for (let i = 0; i < MOTION_CURVE_SAMPLES; i++) {
    const t = i / (MOTION_CURVE_SAMPLES - 1);
    const y = fn(t);
    if (typeof y !== "number" || !Number.isFinite(y)) {
      throw new StaticEvalError(
        `<Motion transition.ease> returned non-finite value "${String(y)}" at t=${t}.`,
        { tag: "Motion", prop: "transition" },
      );
    }
    curve.push(Number(y.toFixed(5)));
  }
  return curve;
}

export function sampleBakedCurve(curve: number[], t: number): number {
  const clamped = Math.max(0, Math.min(1, t));
  const scaled = clamped * (curve.length - 1);
  const idx = Math.min(Math.floor(scaled), curve.length - 2);
  const frac = scaled - idx;
  return curve[idx]! + (curve[idx + 1]! - curve[idx]!) * frac;
}

export function resolveKeyframeTimes(
  count: number,
  explicitTimes?: readonly number[],
): number[] {
  if (!explicitTimes) {
    return Array.from({ length: count }, (_, i) => i / (count - 1));
  }
  if (explicitTimes.length !== count) {
    throw new StaticEvalError(
      `<Motion transition.times> length (${explicitTimes.length}) must match keyframe array length (${count}).`,
      { tag: "Motion", prop: "transition" },
    );
  }
  const times = [...explicitTimes];
  for (let i = 0; i < times.length; i++) {
    const v = times[i]!;
    if (typeof v !== "number" || !Number.isFinite(v) || v < 0 || v > 1) {
      throw new StaticEvalError(
        `<Motion transition.times> values must be numbers in [0, 1].`,
        { tag: "Motion", prop: "transition" },
      );
    }
    if (i > 0 && v < times[i - 1]!) {
      throw new StaticEvalError(
        `<Motion transition.times> must be monotonically non-decreasing.`,
        { tag: "Motion", prop: "transition" },
      );
    }
  }
  return times;
}

export function evalChannelAt(
  keyframes: number[],
  times: number[],
  segmentCurve: number[],
  t: number,
): number {
  if (t <= times[0]!) return keyframes[0]!;
  const last = keyframes.length - 1;
  if (t >= times[last]!) return keyframes[last]!;

  for (let i = 0; i < last; i++) {
    const t0 = times[i]!;
    const t1 = times[i + 1]!;
    if (t >= t0 && t <= t1) {
      const span = t1 - t0;
      const localT = span > 1e-6 ? (t - t0) / span : 1;
      const eased = sampleBakedCurve(segmentCurve, localT);
      return keyframes[i]! + (keyframes[i + 1]! - keyframes[i]!) * eased;
    }
  }
  return keyframes[last]!;
}
