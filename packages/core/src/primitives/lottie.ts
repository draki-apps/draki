import type { LottieRef } from "../lottie/bake.ts";
import type { BoolInput } from "../ops.ts";
import { definePrimitive, type BaseStyleSugarProps } from "../primitives.ts";
import type { LengthInput } from "../types.ts";

export interface LottieProps extends BaseStyleSugarProps {
  /** Compile-time `localLottie(...)` reference, `.json` path, or inline Bodymovin JSON object. */
  src: string | LottieRef | Record<string, unknown>;
  width?: LengthInput;
  height?: LengthInput;
  /** Loop animation continuously (default: `true`). */
  loop?: boolean;
  /** Playback speed multiplier (default: `1.0`). */
  speed?: number;
  /** Play/pause toggle — accepts static boolean or dynamic `useUiState(true)` / expression. */
  playing?: BoolInput;
}

/**
 * Compile-time baked Lottie vector animation primitive.
 * All Bodymovin keyframes, cubic-bezier easing, parent transforms, and Trim Paths
 * are baked at build time into static target arrays with zero runtime JSON parsing.
 */
export const Lottie = definePrimitive<LottieProps>({
  tag: "Lottie",
  allowedProps: new Set(["src", "width", "height", "loop", "speed", "playing"]),
  allowWidgetChild: false,
});
