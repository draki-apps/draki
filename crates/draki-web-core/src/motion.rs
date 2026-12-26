//! `draki-motion` physics & animation integration for `draki-web-core`.

use std::collections::BTreeMap;

use draki_motion::{MotionConfig, MotionController, MotionPose};

use crate::style::{WebLength, WebOverflow, WebStyle};

/// Declarative motion specification attached to a [`crate::WebNode`].
#[derive(Debug, Clone)]
pub struct WebMotionSpec {
    pub key: String,
    pub config: MotionConfig,
    pub when: bool,
}

impl WebMotionSpec {
    pub fn new(key: impl Into<String>, config: MotionConfig, when: bool) -> Self {
        Self {
            key: key.into(),
            config,
            when,
        }
    }
}

#[derive(Debug, Clone)]
struct ManagedMotion {
    config: MotionConfig,
    controller: MotionController,
}

/// Manages active [`MotionController`] instances keyed by node ID and produces CSS styles.
#[derive(Debug, Default)]
pub struct WebMotionManager {
    entries: BTreeMap<String, ManagedMotion>,
}

impl WebMotionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Synchronizes a declarative [`WebMotionSpec`] with its persistent controller and returns
    /// whether the node should remain mounted plus the computed CSS style overlay.
    pub fn evaluate(&mut self, spec: &WebMotionSpec) -> (bool, WebStyle) {
        let entry = self
            .entries
            .entry(spec.key.clone())
            .or_insert_with(|| ManagedMotion {
                config: spec.config,
                controller: MotionController::new(spec.config, spec.when),
            });
        entry.config = spec.config;
        entry.controller.set_active_when(spec.config, spec.when);

        let mounted = entry.controller.is_mounted(spec.config);
        let mut style = pose_to_web_style(entry.controller.current_pose());
        if spec.config.should_clip() {
            style = style.overflow(WebOverflow::Hidden);
        }
        (mounted, style)
    }

    /// Advances every registered motion controller by `dt_secs` and returns `true` while any
    /// animation remains active.
    pub fn tick(&mut self, dt_secs: f32) -> bool {
        let mut any_active = false;
        for entry in self.entries.values_mut() {
            if entry.controller.tick(entry.config, dt_secs) {
                any_active = true;
            }
        }
        any_active
    }

    /// Returns `true` if any motion controller is currently mid-animation.
    pub fn has_active_animations(&self) -> bool {
        self.entries
            .values()
            .any(|entry| entry.controller.is_animating())
    }
}

/// Converts a [`MotionPose`] into CSS `transform`, `opacity`, and animated dimension declarations.
pub fn pose_to_web_style(pose: MotionPose) -> WebStyle {
    let mut style = WebStyle::new();
    let mut transforms = Vec::new();
    if pose.x.abs() > 0.001 || pose.y.abs() > 0.001 {
        transforms.push(format!("translate3d({:.2}px, {:.2}px, 0)", pose.x, pose.y));
    }
    if (pose.scale_x - 1.0).abs() > 0.001 || (pose.scale_y - 1.0).abs() > 0.001 {
        transforms.push(format!("scale({:.4}, {:.4})", pose.scale_x, pose.scale_y));
    }
    if pose.rotate.abs() > 0.001 {
        transforms.push(format!("rotate({:.2}deg)", pose.rotate));
    }
    if !transforms.is_empty() {
        style = style.transform(transforms.join(" "));
    }
    if (pose.opacity - 1.0).abs() > 0.001 {
        style = style.opacity(pose.opacity);
    }
    if let Some(w) = pose.width {
        style = style.width(WebLength::Px(w.max(0.0)));
    }
    if let Some(h) = pose.height {
        style = style.height(WebLength::Px(h.max(0.0)));
    }
    style
}
