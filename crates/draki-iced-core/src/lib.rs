//! Iced 0.14 companion host lifecycle and feature-gated widgets (`motion`, `chart`, `lottie`)
//! for Draki.
//!
//! Widget modules (`motion`, `chart`, `lottie`) remain opt-in so apps that only use native
//! Iced widgets do not compile custom `advanced::Widget` or GPU `canvas::Program` code.

pub mod lifecycle;

#[cfg(feature = "motion")]
pub mod motion;

#[cfg(feature = "chart")]
pub mod chart;

#[cfg(feature = "lottie")]
pub mod lottie;
