//! Engine-agnostic physics & animation kernel for Draki (`@draki/motion`).
//!
//! Provides exact analytical velocity-preserving spring solvers, inertial decay,
//! multi-channel poses (transform, opacity, animated layout width/height),
//! FLIP layout/shared-element tracking, and a unified controller state machine
//! integrated with `draki_runtime::anim_debug`.

pub mod controller;
pub mod curve;
pub mod layout;
pub mod pose;
pub mod spring;

pub use controller::{
    MotionConfig, MotionController, MotionPhase, TransitionDriver, is_reduced_motion,
    set_reduced_motion,
};
pub use curve::{LINEAR_CURVE, evaluate_cubic_bezier, sample_curve, sample_track};
pub use layout::{LayoutDelta, LayoutRect, LayoutTracker, SharedLayoutRegistry};
pub use pose::{MotionPose, MotionVelocity};
pub use spring::{ChannelTolerance, DecayParams, SpringParams, spring_from_bounce};

#[cfg(test)]
pub(crate) static UNIT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
