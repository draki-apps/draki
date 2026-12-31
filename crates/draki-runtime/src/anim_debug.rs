//! Lock-free global animation debug controls shared between runtime clocks and DevTools.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

const MIN_TIME_SCALE: f32 = 0.05;
const MAX_TIME_SCALE: f32 = 8.0;
/// Upper bound for a debug scrub position (24 hours). Non-finite values are ignored.
const MAX_SCRUB_SECS: f32 = 86_400.0;
const DEFAULT_TIME_SCALE_BITS: u32 = 1.0_f32.to_bits();
const NO_SCRUB_BITS: u32 = f32::NAN.to_bits();

static ANIM_PAUSED: AtomicBool = AtomicBool::new(false);
static ANIM_TIME_SCALE: AtomicU32 = AtomicU32::new(DEFAULT_TIME_SCALE_BITS);
static ANIM_SCRUB_SECS: AtomicU32 = AtomicU32::new(NO_SCRUB_BITS);
static ANIM_REPLAY_EPOCH: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Serializable snapshot of the global animation debug controller state.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnimDebugSnapshot {
    pub paused: bool,
    pub time_scale: f32,
    pub scrub_secs: Option<f32>,
    pub replay_epoch: u64,
}

pub fn anim_debug_snapshot() -> AnimDebugSnapshot {
    AnimDebugSnapshot {
        paused: is_anim_paused(),
        time_scale: anim_time_scale(),
        scrub_secs: anim_scrub_secs(),
        replay_epoch: anim_replay_epoch(),
    }
}

pub fn is_anim_paused() -> bool {
    ANIM_PAUSED.load(Ordering::Acquire)
}

pub fn set_anim_paused(paused: bool) {
    ANIM_PAUSED.store(paused, Ordering::Release);
}

pub fn anim_time_scale() -> f32 {
    let val = f32::from_bits(ANIM_TIME_SCALE.load(Ordering::Acquire));
    if val.is_finite() {
        val.clamp(MIN_TIME_SCALE, MAX_TIME_SCALE)
    } else {
        1.0
    }
}

pub fn set_anim_time_scale(scale: f32) {
    if !scale.is_finite() {
        return;
    }
    let clamped = scale.clamp(MIN_TIME_SCALE, MAX_TIME_SCALE);
    ANIM_TIME_SCALE.store(clamped.to_bits(), Ordering::Release);
}

pub fn anim_scrub_secs() -> Option<f32> {
    let val = f32::from_bits(ANIM_SCRUB_SECS.load(Ordering::Acquire));
    if val.is_finite() && val >= 0.0 {
        Some(val.min(MAX_SCRUB_SECS))
    } else {
        None
    }
}

pub fn set_anim_scrub_secs(secs: Option<f32>) {
    let bits = match secs {
        Some(s) if s.is_finite() => s.clamp(0.0, MAX_SCRUB_SECS).to_bits(),
        _ => NO_SCRUB_BITS,
    };
    ANIM_SCRUB_SECS.store(bits, Ordering::Release);
}

pub fn anim_replay_epoch() -> u64 {
    ANIM_REPLAY_EPOCH.load(Ordering::Acquire)
}

pub fn trigger_anim_replay() -> u64 {
    ANIM_REPLAY_EPOCH.fetch_add(1, Ordering::AcqRel) + 1
}

pub fn reset_anim_debug() {
    ANIM_PAUSED.store(false, Ordering::Release);
    ANIM_TIME_SCALE.store(DEFAULT_TIME_SCALE_BITS, Ordering::Release);
    ANIM_SCRUB_SECS.store(NO_SCRUB_BITS, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anim_debug_controls_clamp_scrub_replay_and_reset() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_anim_debug();

        assert!(!is_anim_paused());
        assert!((anim_time_scale() - 1.0).abs() < 1e-6);
        assert_eq!(anim_scrub_secs(), None);

        set_anim_paused(true);
        assert!(is_anim_paused());

        // Time scale clamping and non-finite rejection.
        set_anim_time_scale(0.001);
        assert!((anim_time_scale() - MIN_TIME_SCALE).abs() < 1e-6);
        set_anim_time_scale(99.0);
        assert!((anim_time_scale() - MAX_TIME_SCALE).abs() < 1e-6);
        set_anim_time_scale(0.5);
        assert!((anim_time_scale() - 0.5).abs() < 1e-6);
        set_anim_time_scale(f32::NAN);
        set_anim_time_scale(f32::INFINITY);
        set_anim_time_scale(f32::NEG_INFINITY);
        assert!((anim_time_scale() - 0.5).abs() < 1e-6);

        // Scrub clamping and clearing.
        set_anim_scrub_secs(Some(-2.5));
        assert_eq!(anim_scrub_secs(), Some(0.0));
        set_anim_scrub_secs(Some(1.75));
        assert_eq!(anim_scrub_secs(), Some(1.75));
        set_anim_scrub_secs(Some(f32::NAN));
        assert_eq!(anim_scrub_secs(), None);
        set_anim_scrub_secs(Some(2.25));
        assert_eq!(anim_scrub_secs(), Some(2.25));
        set_anim_scrub_secs(Some(f32::INFINITY));
        assert_eq!(anim_scrub_secs(), None);
        set_anim_scrub_secs(Some(f32::NEG_INFINITY));
        assert_eq!(anim_scrub_secs(), None);
        set_anim_scrub_secs(Some(MAX_SCRUB_SECS + 10_000.0));
        assert_eq!(anim_scrub_secs(), Some(MAX_SCRUB_SECS));
        // Corrupted non-finite bits must not surface as a scrub position.
        ANIM_SCRUB_SECS.store(f32::INFINITY.to_bits(), Ordering::Release);
        assert_eq!(anim_scrub_secs(), None);
        ANIM_TIME_SCALE.store(f32::NAN.to_bits(), Ordering::Release);
        assert!((anim_time_scale() - 1.0).abs() < 1e-6);
        set_anim_time_scale(0.5);
        set_anim_scrub_secs(Some(2.25));

        // Replay epoch increments monotonically.
        let before = anim_replay_epoch();
        let next = trigger_anim_replay();
        assert_eq!(next, before + 1);
        assert_eq!(anim_replay_epoch(), next);

        let snap = anim_debug_snapshot();
        assert!(snap.paused);
        assert!((snap.time_scale - 0.5).abs() < 1e-6);
        assert_eq!(snap.scrub_secs, Some(2.25));
        assert_eq!(snap.replay_epoch, next);

        // Reset restores defaults without rewinding replay epoch.
        reset_anim_debug();
        assert!(!is_anim_paused());
        assert!((anim_time_scale() - 1.0).abs() < 1e-6);
        assert_eq!(anim_scrub_secs(), None);
        assert_eq!(anim_replay_epoch(), next);
    }
}
