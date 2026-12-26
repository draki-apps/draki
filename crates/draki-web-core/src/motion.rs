//! `draki-motion` physics & animation integration for `draki-web-core`.

use std::collections::{BTreeMap, HashSet};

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
    seen_keys: HashSet<String>,
    in_render: bool,
}

impl WebMotionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a render pass; keys not visited before [`Self::end_render`] will be pruned.
    pub fn begin_render(&mut self) {
        self.seen_keys.clear();
        self.in_render = true;
    }

    /// Synchronizes a declarative [`WebMotionSpec`] with its persistent controller and returns
    /// whether the node should remain mounted plus the computed CSS style overlay.
    pub fn evaluate(&mut self, spec: &WebMotionSpec) -> (bool, WebStyle) {
        if self.in_render {
            self.seen_keys.insert(spec.key.clone());
        }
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

    /// Completes a render pass and removes unvisited motion controllers from `entries`.
    pub fn end_render(&mut self) {
        if self.in_render {
            self.entries.retain(|key, _| self.seen_keys.contains(key));
            self.seen_keys.clear();
            self.in_render = false;
        }
    }

    /// Returns the number of tracked motion controllers.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no motion controllers are tracked.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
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
    let finite_or = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
    let x = finite_or(pose.x, 0.0);
    let y = finite_or(pose.y, 0.0);
    let scale_x = finite_or(pose.scale_x, 1.0);
    let scale_y = finite_or(pose.scale_y, 1.0);
    let rotate = finite_or(pose.rotate, 0.0);
    let opacity = finite_or(pose.opacity, 1.0);

    let mut style = WebStyle::new();
    let mut transforms = Vec::new();
    if x.abs() > 0.001 || y.abs() > 0.001 {
        transforms.push(format!("translate3d({x:.2}px, {y:.2}px, 0)"));
    }
    if (scale_x - 1.0).abs() > 0.001 || (scale_y - 1.0).abs() > 0.001 {
        transforms.push(format!("scale({scale_x:.4}, {scale_y:.4})"));
    }
    if rotate.abs() > 0.001 {
        transforms.push(format!("rotate({rotate:.2}deg)"));
    }
    if !transforms.is_empty() {
        style = style.transform(transforms.join(" "));
    }
    if (opacity - 1.0).abs() > 0.001 {
        style = style.opacity(opacity);
    }
    if let Some(w) = pose.width.filter(|v| v.is_finite()) {
        style = style.width(WebLength::Px(w.max(0.0)));
    }
    if let Some(h) = pose.height.filter(|v| v.is_finite()) {
        style = style.height(WebLength::Px(h.max(0.0)));
    }
    style
}
