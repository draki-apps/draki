//! Numeric scale and nice-tick generation supporting negative ranges, custom domains, and log scales.

use crate::spec::AxisScale;

/// Computed numeric scale with clean human-readable tick marks.
#[derive(Debug, Clone, PartialEq)]
pub struct NumericScale {
    pub min: f32,
    pub max: f32,
    pub scale: AxisScale,
    pub ticks: Vec<f32>,
}

impl NumericScale {
    /// Computes a clean numeric scale from observed `[raw_min, raw_max]` values.
    ///
    /// Handles negative numbers, all-negative ranges, mixed ranges crossing zero,
    /// constant values, forced bounds (`forced_min`/`forced_max`), and logarithmic scales.
    pub fn from_range(
        raw_min: f32,
        raw_max: f32,
        tick_count: u8,
        include_zero: bool,
        scale: AxisScale,
        forced_min: Option<f32>,
        forced_max: Option<f32>,
    ) -> Self {
        let count = usize::from(tick_count.clamp(2, 12));
        match scale {
            AxisScale::Log => Self::build_log(raw_min, raw_max, forced_min, forced_max),
            AxisScale::Linear => {
                Self::build_linear(raw_min, raw_max, count, include_zero, forced_min, forced_max)
            }
        }
    }

    fn build_linear(
        raw_min: f32,
        raw_max: f32,
        tick_count: usize,
        include_zero: bool,
        forced_min: Option<f32>,
        forced_max: Option<f32>,
    ) -> Self {
        let mut lo = if raw_min.is_finite() { raw_min } else { 0.0 };
        let mut hi = if raw_max.is_finite() { raw_max } else { 10.0 };
        if lo > hi {
            std::mem::swap(&mut lo, &mut hi);
        }
        if include_zero {
            if lo > 0.0 {
                lo = 0.0;
            }
            if hi < 0.0 {
                hi = 0.0;
            }
        }
        if let Some(fmin) = forced_min.filter(|v| v.is_finite()) {
            lo = fmin;
        }
        if let Some(fmax) = forced_max.filter(|v| v.is_finite()) {
            hi = fmax;
        }
        if (hi - lo).abs() < 1e-6 {
            if hi.abs() < 1e-6 {
                lo = 0.0;
                hi = 10.0;
            } else {
                let pad = (hi.abs() * 0.2).max(1.0);
                lo = if include_zero && lo >= 0.0 { 0.0 } else { lo - pad };
                hi = if include_zero && hi <= 0.0 { 0.0 } else { hi + pad };
            }
        }

        let intervals = (tick_count - 1).max(1) as f32;
        let raw_step = (hi - lo) / intervals;
        let step = nice_step(raw_step);

        let nice_min = if forced_min.is_some() {
            lo
        } else {
            (lo / step).floor() * step
        };
        let nice_max = if forced_max.is_some() {
            hi
        } else {
            (hi / step).ceil() * step
        };
        let nice_max = if (nice_max - nice_min).abs() < 1e-6 {
            nice_min + step
        } else {
            nice_max
        };

        let mut ticks = Vec::new();
        if forced_min.is_some() || forced_max.is_some() {
            for i in 0..tick_count {
                let frac = i as f32 / (tick_count - 1).max(1) as f32;
                let v = nice_min + (nice_max - nice_min) * frac;
                ticks.push(snap_zero(v, step));
            }
        } else {
            let mut cur = nice_min;
            let limit = nice_max + step * 0.001;
            let mut guard = 0usize;
            while cur <= limit && guard < 24 {
                ticks.push(snap_zero(cur, step));
                cur += step;
                guard += 1;
            }
            if ticks.len() < 2 {
                ticks = vec![nice_min, nice_max];
            }
        }

        Self {
            min: nice_min,
            max: nice_max,
            scale: AxisScale::Linear,
            ticks,
        }
    }

    fn build_log(
        raw_min: f32,
        raw_max: f32,
        forced_min: Option<f32>,
        forced_max: Option<f32>,
    ) -> Self {
        let mut lo = forced_min
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| if raw_min.is_finite() && raw_min > 0.0 { raw_min } else { 1.0 });
        let mut hi = forced_max
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| if raw_max.is_finite() && raw_max > 0.0 { raw_max } else { 100.0 });
        if hi <= lo {
            hi = lo * 10.0;
        }
        let min_exp = lo.log10().floor() as i32;
        let max_exp = hi.log10().ceil().max((min_exp + 1) as f32) as i32;
        lo = 10.0_f32.powi(min_exp);
        hi = 10.0_f32.powi(max_exp);

        let span = (max_exp - min_exp).max(1);
        let exp_step = (span / 6).max(1);
        let mut ticks = Vec::new();
        let mut e = min_exp;
        while e <= max_exp {
            ticks.push(10.0_f32.powi(e));
            e += exp_step;
        }
        if ticks.last().copied() != Some(hi) {
            ticks.push(hi);
        }

        Self {
            min: lo,
            max: hi,
            scale: AxisScale::Log,
            ticks,
        }
    }

    /// Maps a domain value into `[0.0, 1.0]` along this scale (unclamped if outside domain).
    #[inline]
    pub fn normalize(&self, v: f32) -> f32 {
        match self.scale {
            AxisScale::Linear => {
                let span = self.max - self.min;
                if span.abs() < 1e-9 {
                    0.0
                } else {
                    (v - self.min) / span
                }
            }
            AxisScale::Log => {
                let safe_v = v.max(self.min).max(1e-6);
                let lo = self.min.max(1e-6).log10();
                let hi = self.max.max(self.min * 1.01).log10();
                let span = hi - lo;
                if span.abs() < 1e-9 {
                    0.0
                } else {
                    (safe_v.log10() - lo) / span
                }
            }
        }
    }

    /// Returns the baseline domain value (`0.0` clamped inside `[min, max]` for linear, `min` for log).
    #[inline]
    pub fn baseline(&self) -> f32 {
        match self.scale {
            AxisScale::Linear => 0.0_f32.clamp(self.min, self.max),
            AxisScale::Log => self.min,
        }
    }

    /// Returns `true` if `0.0` lies strictly inside `(min, max)` on a linear scale.
    #[inline]
    pub fn crosses_zero(&self) -> bool {
        self.scale == AxisScale::Linear && self.min < 0.0 && self.max > 0.0
    }
}

/// Rounds a positive step size up to a clean `{1, 2, 2.5, 5, 10} × 10^n` multiple.
pub fn nice_step(raw: f32) -> f32 {
    if raw <= 0.0 || !raw.is_finite() {
        return 1.0;
    }
    let exp = raw.log10().floor();
    let mag = 10.0_f32.powf(exp);
    let norm = raw / mag;
    let nice = if norm <= 1.0 {
        1.0
    } else if norm <= 2.0 {
        2.0
    } else if norm <= 2.5 {
        2.5
    } else if norm <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * mag
}

/// Computes a clean upper bound for `[0, raw]` (preserved for backwards compatibility).
pub fn nice_max(raw: f32) -> f32 {
    if raw <= 0.0 || !raw.is_finite() {
        return 10.0;
    }
    nice_step(raw)
}

#[inline]
fn snap_zero(v: f32, step: f32) -> f32 {
    if v.abs() < step * 1e-4 { 0.0 } else { v }
}
