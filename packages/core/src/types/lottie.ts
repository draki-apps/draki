export interface IrLottieShape {
  op_start: number;
  op_len: number;
  pt_start: number;
  fill?: [number, number, number, number];
  stroke?: [number, number, number, number];
  stroke_width?: number;
  /** 0 = Butt, 1 = Round, 2 = Square */
  line_cap?: 0 | 1 | 2;
  /** 0 = Miter, 1 = Round, 2 = Bevel */
  line_join?: 0 | 1 | 2;
}

export interface BakedLottieAsset {
  readonly id: string;
  readonly width: number;
  readonly height: number;
  readonly fps: number;
  /** Flat path opcode buffer: 0 = MoveTo(2), 1 = LineTo(2), 2 = CubicTo(6), 3 = Close(0). */
  readonly ops: readonly number[];
  /** Flat packed f32 x,y coordinates indexed by `ops`. */
  readonly pts: readonly number[];
  /** Deduplicated shape draw commands referenced by `frames`. */
  readonly shapes: readonly IrLottieShape[];
  /** Unique frames as `[shape_start, shape_len]` ranges into `shapes`. */
  readonly frames: readonly (readonly [number, number])[];
  /** Frame index per sampled tick into `frames` (deduplicates identical frames). */
  readonly timeline: readonly number[];
}

export interface IrLottieAssetValue {
  kind: "lottie_asset";
  asset_id: string;
}
