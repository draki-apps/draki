//! Iced 0.14 companion host lifecycle and feature-gated widgets (`motion`, `chart`, `lottie`, `devtools`)
//! for Draki.
//!
//! Widget and DevTools modules (`motion`, `chart`, `lottie`, `devtools`) remain opt-in so apps
//! that only use native Iced widgets do not compile custom `advanced::Widget`, GPU `canvas::Program`,
//! or embedded DevTools server code.

pub mod lifecycle;

#[cfg(feature = "motion")]
pub mod motion;

#[cfg(feature = "chart")]
pub mod chart;

#[cfg(feature = "lottie")]
pub mod lottie;

#[cfg(feature = "devtools")]
pub mod devtools;

#[cfg(feature = "devtools")]
pub mod recorder;

#[cfg(feature = "devtools")]
pub use draki_devtools;

#[cfg(test)]
#[allow(dead_code)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard};

    static ANIM_DEBUG_LOCK: Mutex<()> = Mutex::new(());
    static CHART_DEBUG_LOCK: Mutex<()> = Mutex::new(());

    pub(crate) struct AnimDebugGuard {
        _guard: MutexGuard<'static, ()>,
    }

    impl AnimDebugGuard {
        pub(crate) fn lock() -> Self {
            let guard = ANIM_DEBUG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            draki_runtime::anim_debug::reset_anim_debug();
            Self { _guard: guard }
        }
    }

    impl Drop for AnimDebugGuard {
        fn drop(&mut self) {
            draki_runtime::anim_debug::reset_anim_debug();
        }
    }

    pub(crate) struct ChartDebugGuard {
        _guard: MutexGuard<'static, ()>,
    }

    impl ChartDebugGuard {
        pub(crate) fn lock() -> Self {
            let guard = CHART_DEBUG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            draki_runtime::chart_debug::clear_chart_override(None);
            draki_runtime::chart_debug::clear_live_charts();
            Self { _guard: guard }
        }
    }

    impl Drop for ChartDebugGuard {
        fn drop(&mut self) {
            draki_runtime::chart_debug::clear_chart_override(None);
            draki_runtime::chart_debug::clear_live_charts();
        }
    }
}
