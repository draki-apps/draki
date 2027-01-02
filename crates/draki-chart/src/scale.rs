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
            AxisScale::Linear => Self::build_linear(
                raw_min,
                raw_max,
                count,
                include_zero,
                forced_min,
                forced_max,
            ),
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
        let valid_forced_min = forced_min.filter(|v| v.is_finite());
        let valid_forced_max = forced_max.filter(|v| v.is_finite());

        let mut lo = if raw_min.is_finite() {
            f64::from(raw_min)
        } else {
            0.0
        };
        let mut hi = if raw_max.is_finite() {
            f64::from(raw_max)
        } else {
            10.0
        };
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
        // Forced bounds are applied before the ordering check so an inverted
        // `forced_min > forced_max` cannot produce a negative span.
        if let Some(fmin) = valid_forced_min {
            lo = f64::from(fmin);
        }
        if let Some(fmax) = valid_forced_max {
            hi = f64::from(fmax);
        }
        if lo > hi {
            std::mem::swap(&mut lo, &mut hi);
        }
        let mut span = hi - lo;
        if !span.is_finite() || span.abs() < 1e-6 {
            if !lo.is_finite() || !hi.is_finite() || hi.abs() < 1e-6 {
                lo = 0.0;
                hi = 10.0;
            } else {
                let pad = (hi.abs() * 0.2).max(1.0);
                let base_lo = lo;
                let base_hi = hi;
                lo = if include_zero && base_lo >= 0.0 && valid_forced_min.is_none() {
                    0.0
                } else {
                    base_lo - pad
                };
                hi = if include_zero && base_hi <= 0.0 && valid_forced_max.is_none() {
                    0.0
                } else {
                    base_hi + pad
                };
                if lo > hi {
                    std::mem::swap(&mut lo, &mut hi);
                }
            }
            span = hi - lo;
        }

        let intervals = (tick_count - 1).max(1) as f64;
        let raw_step = if span.is_finite() {
            (span / intervals).abs()
        } else {
            1.0
        };
        let step = nice_step_f64(raw_step).max(1e-6);

        let nice_min = if valid_forced_min.is_some() {
            lo
        } else {
            (lo / step).floor() * step
        };
        let mut nice_max = if valid_forced_max.is_some() {
            hi
        } else {
            (hi / step).ceil() * step
        };
        if !nice_min.is_finite() || !nice_max.is_finite() || (nice_max - nice_min).abs() < 1e-6 {
            nice_max = nice_min + step;
        }
        if nice_min > nice_max {
            nice_max = nice_min + step;
        }

        let mut min = finite_domain(nice_min, 0.0);
        let mut max = finite_domain(nice_max, min);
        // Guarantee strictly ordered finite `min < max` even at high magnitudes (`> 2^24`)
        // where `min + 1.0 == min` in `f32` ULP precision, or when `min == f32::MAX`.
        if !min.is_finite() {
            min = 0.0;
        }
        if !max.is_finite() || max <= min {
            if min < f32::MAX {
                let delta = (min.abs() * 1e-4).max(1.0);
                let candidate = min + delta;
                max = if candidate.is_finite() && candidate > min {
                    candidate
                } else {
                    min.next_up()
                };
                if !max.is_finite() || max <= min {
                    max = f32::MAX;
                    if min >= max {
                        min = max.next_down();
                    }
                }
            } else {
                max = f32::MAX;
                min = max.next_down();
            }
        }
        let step_f = finite_domain(step.abs().max(1e-6), 1.0);

        let mut ticks = Vec::with_capacity(tick_count.max(2));
        if valid_forced_min.is_some() || valid_forced_max.is_some() {
            for i in 0..tick_count {
                let frac = i as f64 / (tick_count - 1).max(1) as f64;
                let v = f64::from(min) + (f64::from(max) - f64::from(min)) * frac;
                ticks.push(snap_zero(finite_domain(v, min), step_f));
            }
        } else {
            let mut cur = f64::from(min);
            let limit = f64::from(max) + f64::from(step_f) * 0.001;
            let mut guard = 0usize;
            while cur <= limit && guard < 24 {
                ticks.push(snap_zero(finite_domain(cur, min), step_f));
                let next = cur + f64::from(step_f);
                if !next.is_finite() || next <= cur {
                    break;
                }
                cur = next;
                guard += 1;
            }
            if ticks.len() < 2 {
                ticks = vec![min, max];
            }
        }

        Self {
            min,
            max,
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
        // f32 overflows `10^n` outside roughly `-38..=38` (`10^39 == inf`).
        const EXP_MIN: i32 = -38;
        const EXP_MAX: i32 = 38;
        let mut lo = clamp_log_domain(
            forced_min.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(
                if raw_min.is_finite() && raw_min > 0.0 {
                    raw_min
                } else {
                    1.0
                },
            ),
            1.0,
        );
        let mut hi = clamp_log_domain(
            forced_max.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(
                if raw_max.is_finite() && raw_max > 0.0 {
                    raw_max
                } else {
                    100.0
                },
            ),
            100.0,
        );
        if hi <= lo {
            let bumped = f64::from(lo) * 10.0;
            hi = if bumped.is_finite() {
                clamp_log_domain(bumped as f32, lo)
            } else {
                lo
            };
            if hi <= lo {
                lo = clamp_log_domain((f64::from(hi) / 10.0) as f32, 1.0);
                if hi <= lo {
                    hi = clamp_log_domain((f64::from(lo) * 10.0) as f32, 10.0);
                }
            }
        }
        let mut min_exp = bounded_log10_floor(lo, EXP_MIN, EXP_MAX);
        let mut max_exp = bounded_log10_ceil(hi, EXP_MIN, EXP_MAX).max(min_exp);
        if max_exp <= min_exp {
            if min_exp >= EXP_MAX {
                min_exp = EXP_MAX - 1;
                max_exp = EXP_MAX;
            } else {
                max_exp = min_exp + 1;
            }
        }
        let lo = 10.0_f32.powi(min_exp);
        let hi = 10.0_f32.powi(max_exp);

        let span = max_exp.saturating_sub(min_exp).max(1);
        let exp_step = (span / 6).max(1);
        let mut ticks = Vec::with_capacity(8);
        let mut e = min_exp;
        let mut guard = 0usize;
        while e <= max_exp && guard < 64 {
            let tick = 10.0_f32.powi(e);
            if tick.is_finite() && tick > 0.0 {
                ticks.push(tick);
            }
            guard += 1;
            match e.checked_add(exp_step) {
                Some(next) => e = next,
                None => break,
            }
        }
        if ticks.last().copied() != Some(hi) && hi.is_finite() {
            ticks.push(hi);
        }
        if ticks.len() < 2 {
            ticks.clear();
            if lo.is_finite() {
                ticks.push(lo);
            }
            if hi.is_finite() {
                ticks.push(hi);
            }
        }

        Self {
            min: if lo.is_finite() { lo } else { 1.0 },
            max: if hi.is_finite() && hi > lo { hi } else { 10.0 },
            scale: AxisScale::Log,
            ticks,
        }
    }

    /// Maps a domain value into `[0.0, 1.0]` along this scale (unclamped if outside domain).
    #[inline]
    pub fn normalize(&self, v: f32) -> f32 {
        if !v.is_finite() || !self.min.is_finite() || !self.max.is_finite() {
            return 0.0;
        }
        let n = match self.scale {
            AxisScale::Linear => {
                let span = f64::from(self.max) - f64::from(self.min);
                if span.abs() < 1e-9 {
                    0.0
                } else {
                    (f64::from(v) - f64::from(self.min)) / span
                }
            }
            AxisScale::Log => {
                let min = f64::from(self.min).max(1.0e-38);
                let max = f64::from(self.max).max(min * 1.01).max(1.0e-38);
                let safe_v = f64::from(v).max(min).max(1.0e-38);
                let lo = min.log10();
                let hi = max.log10();
                let span = hi - lo;
                if !span.is_finite() || span.abs() < 1e-9 {
                    0.0
                } else {
                    (safe_v.log10() - lo) / span
                }
            }
        };
        if n.is_finite() { n as f32 } else { 0.0 }
    }

    /// Returns the baseline domain value (`0.0` clamped inside `[min, max]` for linear, `min` for log).
    #[inline]
    pub fn baseline(&self) -> f32 {
        match self.scale {
            AxisScale::Linear => safe_clamp_f32(0.0, self.min, self.max),
            AxisScale::Log => {
                if self.min.is_finite() && self.min > 0.0 {
                    self.min
                } else {
                    1.0
                }
            }
        }
    }

    /// Returns `true` if `0.0` lies strictly inside `(min, max)` on a linear scale.
    #[inline]
    pub fn crosses_zero(&self) -> bool {
        self.scale == AxisScale::Linear
            && self.min.is_finite()
            && self.max.is_finite()
            && self.min < 0.0
            && self.max > 0.0
    }
}

/// Panic-free `f32` clamp that handles inverted `min > max` or non-finite bounds safely.
#[inline]
pub(crate) fn safe_clamp_f32(v: f32, min: f32, max: f32) -> f32 {
    if !v.is_finite() {
        return if min.is_finite() { min } else { 0.0 };
    }
    if !min.is_finite() || !max.is_finite() {
        return v;
    }
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Rounds a positive step size up to a clean `{1, 2, 2.5, 5, 10} × 10^n` multiple without `f32` overflow.
pub fn nice_step(raw: f32) -> f32 {
    if raw <= 0.0 || !raw.is_finite() {
        return 1.0;
    }
    finite_domain(nice_step_f64(f64::from(raw)), 1.0)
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
    if !v.is_finite() {
        return 0.0;
    }
    let tol = f64::from(step).abs() * 1e-4;
    if tol.is_finite() && f64::from(v).abs() < tol {
        0.0
    } else {
        v
    }
}

fn nice_step_f64(raw: f64) -> f64 {
    if raw <= 0.0 || !raw.is_finite() {
        return 1.0;
    }
    let exp = raw.log10().floor();
    let mag = 10.0_f64.powf(exp);
    if !mag.is_finite() || mag == 0.0 {
        return 1.0;
    }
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
    let step = nice * mag;
    if step.is_finite() { step } else { 1.0 }
}

fn finite_domain(v: f64, fallback: f32) -> f32 {
    if !v.is_finite() {
        return fallback;
    }
    if v >= f64::from(f32::MAX) {
        f32::MAX
    } else if v <= f64::from(f32::MIN) {
        f32::MIN
    } else {
        v as f32
    }
}

fn clamp_log_domain(v: f32, fallback: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        return fallback;
    }
    v.clamp(1.0e-38, 1.0e38)
}

fn bounded_log10_floor(v: f32, exp_min: i32, exp_max: i32) -> i32 {
    let exp = f64::from(v.max(1.0e-38)).log10().floor();
    if exp.is_finite() {
        (exp as i32).clamp(exp_min, exp_max)
    } else {
        exp_min
    }
}

fn bounded_log10_ceil(v: f32, exp_min: i32, exp_max: i32) -> i32 {
    let exp = f64::from(v.max(1.0e-38)).log10().ceil();
    if exp.is_finite() {
        (exp as i32).clamp(exp_min, exp_max)
    } else {
        exp_max
    }
}
