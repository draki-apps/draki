/// Continuous animation clock and normalized theme transition progress (`dark_t` in `0.0..=1.0`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AnimClock {
    pub elapsed: f32,
    pub dark_t: f32,
}

impl AnimClock {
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
}
