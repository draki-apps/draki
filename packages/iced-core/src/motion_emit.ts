/**
 * Deduplicated 65-sample curve and keyframe track LUT constants for `<Motion>`.
 *
 * The widget implementation lives in `draki_iced_core::motion` (feature `"motion"`).
 */
export function emitMotionCurveConstants(curvePool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [key, constName] of curvePool.entries()) {
    lines.push("#[allow(clippy::approx_constant)]");
    lines.push(`const ${constName}: [f32; 65] = [${key}];`);
  }
  return lines;
}

export function emitMotionTrackConstants(trackPool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [key, constName] of trackPool.entries()) {
    lines.push("#[allow(clippy::approx_constant)]");
    lines.push(`const ${constName}: [draki_iced_core::motion::DrakiMotionPose; 65] = [${key}];`);
  }
  return lines;
}
