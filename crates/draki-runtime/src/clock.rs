/// Continuous animation clock and normalized theme transition progress (`dark_t` in `0.0..=1.0`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AnimClock {
    pub elapsed: f32,
    pub dark_t: f32,
}

impl AnimClock {
    /// Builds an [`AnimClock`] applying any active global DevTools scrub override or time scale.
    pub fn effective(raw_elapsed: f32, dark_t: f32) -> Self {
        let elapsed = match crate::anim_debug::anim_scrub_secs() {
            Some(scrub) => scrub,
            None => raw_elapsed * crate::anim_debug::anim_time_scale(),
        };
        Self { elapsed, dark_t }
    }

    pub fn pulse(self) -> f32 {
        0.5 + 0.5 * ((self.elapsed * std::f32::consts::PI).cos() * 0.5 + 0.5)
    }

    pub fn bounce_offset(self) -> f32 {
        let phase = self.elapsed.rem_euclid(1.0);
        6.0 * (1.0 - (2.0 * phase - 1.0).powi(2))
    }

    pub fn spin_radians(self) -> f32 {
        (self.elapsed * std::f32::consts::TAU).rem_euclid(std::f32::consts::TAU)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anim_clock_periodic_and_boundary_ranges() {
        let c0 = AnimClock {
            elapsed: 0.0,
            dark_t: 0.0,
        };
        assert!((c0.pulse() - 1.0).abs() < 1e-5);
        assert!((c0.bounce_offset() - 0.0).abs() < 1e-5);
        assert!((c0.spin_radians() - 0.0).abs() < 1e-5);

        let c_mid = AnimClock {
            elapsed: 0.5,
            dark_t: 0.5,
        };
        assert!((c_mid.pulse() - 0.75).abs() < 1e-5);
        assert!((c_mid.bounce_offset() - 6.0).abs() < 1e-5);
        assert!((c_mid.spin_radians() - std::f32::consts::PI).abs() < 1e-4);

        let c_wrapped = AnimClock {
            elapsed: 2.5,
            dark_t: 1.0,
        };
        assert!((c_wrapped.bounce_offset() - 6.0).abs() < 1e-5);
        assert!((c_wrapped.spin_radians() - std::f32::consts::PI).abs() < 1e-4);

        let c_neg = AnimClock {
            elapsed: -0.25,
            dark_t: 0.0,
        };
        assert!((0.0..=6.0).contains(&c_neg.bounce_offset()));
        assert!((0.0..std::f32::consts::TAU).contains(&c_neg.spin_radians()));
    }

    #[test]
    fn anim_clock_effective_applies_time_scale_and_scrub() {
        let _guard = crate::anim_debug::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::anim_debug::reset_anim_debug();

        let normal = AnimClock::effective(2.0, 0.25);
        assert!((normal.elapsed - 2.0).abs() < 1e-6);
        assert!((normal.dark_t - 0.25).abs() < 1e-6);

        crate::anim_debug::set_anim_time_scale(0.5);
        let scaled = AnimClock::effective(2.0, 0.5);
        assert!((scaled.elapsed - 1.0).abs() < 1e-6);
        assert!((scaled.dark_t - 0.5).abs() < 1e-6);

        // Scrub overrides scaled elapsed time.
        crate::anim_debug::set_anim_scrub_secs(Some(3.75));
        let scrubbed = AnimClock::effective(10.0, 1.0);
        assert!((scrubbed.elapsed - 3.75).abs() < 1e-6);
        assert!((scrubbed.dark_t - 1.0).abs() < 1e-6);

        crate::anim_debug::reset_anim_debug();
    }
}
