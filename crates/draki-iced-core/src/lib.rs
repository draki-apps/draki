//! Feature-gated Iced 0.14 companion widgets for Draki (`motion`, `chart`, `lottie`).
//!
//! All modules are opt-in (`default = []`) so apps that only use native Iced widgets
//! do not compile custom `advanced::Widget` or GPU `canvas::Program` code.

#[cfg(feature = "motion")]
pub mod motion;

#[cfg(feature = "chart")]
pub mod chart;

#[cfg(feature = "lottie")]
pub mod lottie;
