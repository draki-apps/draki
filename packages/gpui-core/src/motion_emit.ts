/**
 * Deduplicated 65-sample curve and keyframe track LUT constants for GPUI `<Motion>`.
 *
 * The element implementation lives in `draki_gpui_core::motion` (feature `"motion"`).
 */
export function emitGpuiMotionCurveConstants(curvePool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [key, constName] of curvePool.entries()) {
    lines.push("#[allow(clippy::approx_constant)]");
    lines.push(`const ${constName}: [f32; 65] = [${key}];`);
  }
  return lines;
}

export function emitGpuiMotionTrackConstants(trackPool: Map<string, string>): string[] {
  const lines: string[] = [];
  for (const [key, constName] of trackPool.entries()) {
    lines.push("#[allow(clippy::approx_constant)]");
    lines.push(`const ${constName}: [draki_gpui_core::motion::DrakiMotionPose; 65] = [${key}];`);
  }
  return lines;
}
