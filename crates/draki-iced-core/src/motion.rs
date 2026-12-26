//! Thin Iced 0.14 `advanced::Widget` adapter powered by the engine-agnostic
//! [`draki_motion`] physics & animation kernel.

pub use draki_motion::{
    DecayParams, LINEAR_CURVE, LayoutDelta, LayoutRect, LayoutTracker, MotionConfig,
    MotionController, MotionPhase, MotionPose, MotionVelocity, SharedLayoutRegistry, SpringParams,
    TransitionDriver, evaluate_cubic_bezier, sample_curve, sample_track, spring_from_bounce,
};

/// Backwards-compatible alias for [`MotionPose`].
pub type DrakiMotionPose = MotionPose;
/// Backwards-compatible alias for [`MotionConfig`].
pub type DrakiMotionConfig = MotionConfig;

/// Converts a [`MotionPose`] + optional FLIP [`LayoutDelta`] into an Iced 2D affine transformation
/// centered on `bounds`.
pub fn pose_to_transform(
    pose: MotionPose,
    flip: LayoutDelta,
    bounds: iced::Rectangle,
) -> iced::Transformation {
    let cx = bounds.x + bounds.width * 0.5;
    let cy = bounds.y + bounds.height * 0.5;
    let tx = pose.x + flip.dx;
    let ty = pose.y + flip.dy;
    // Iced 0.14 `Transformation` exposes translate + uniform scale; use geometric mean when x/y differ.
    let raw_scale = ((pose.scale_x * flip.scale_x).max(0.001)
        * (pose.scale_y * flip.scale_y).max(0.001))
    .sqrt();

    let mut t = iced::Transformation::translate(cx + tx, cy + ty);
    if (raw_scale - 1.0).abs() > 1e-4 {
        t = t * iced::Transformation::scale(raw_scale);
    }
    t * iced::Transformation::translate(-cx, -cy)
}

#[derive(Debug, Clone)]
pub struct DrakiMotionState {
    controller: MotionController,
    last_tick: Option<iced::time::Instant>,
}

impl DrakiMotionState {
    fn new(config: MotionConfig, active_when: bool) -> Self {
        Self {
            controller: MotionController::new(config, active_when),
            last_tick: None,
        }
    }

    fn tick(&mut self, config: MotionConfig, now: iced::time::Instant) -> (bool, bool) {
        let prev_pose = self.controller.current_pose();
        let prev_mounted = self.controller.is_mounted(config);

        let dt = self
            .last_tick
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
            .unwrap_or(0.0);
        let still_running = self.controller.tick(config, dt);
        self.last_tick = if still_running { Some(now) } else { None };

        let next_pose = self.controller.current_pose();
        let next_mounted = self.controller.is_mounted(config);
        let layout_changed =
            prev_pose.layout_size_changed(next_pose) || prev_mounted != next_mounted;
        (still_running, layout_changed)
    }

    fn sync_retarget(
        &mut self,
        changed: bool,
        config: MotionConfig,
        now: iced::time::Instant,
    ) -> (bool, bool) {
        if !changed {
            return (false, false);
        }
        if self.controller.is_animating() && self.last_tick.is_none() {
            self.last_tick = Some(now);
        }
        let needs_layout = config.initial.has_layout_size()
            || config.animate.has_layout_size()
            || config.exit.is_some_and(MotionPose::has_layout_size)
            || config.unmount_on_exit;
        (true, needs_layout)
    }
}

/// Self-driven Iced 0.14 motion wrapper supporting real-time velocity-preserving springs,
/// animated layout width/height with clipping, rotation, opacity fade, FLIP layout tracking,
/// hover/tap gestures, and exit unmounting.
pub struct DrakiMotion<'a, Message> {
    child: iced::Element<'a, Message>,
    config: MotionConfig,
    active_when: bool,
}

impl<'a, Message> DrakiMotion<'a, Message> {
    pub fn new(
        child: impl Into<iced::Element<'a, Message>>,
        config: MotionConfig,
        active_when: bool,
    ) -> Self {
        Self {
            child: child.into(),
            config,
            active_when,
        }
    }

    fn animates_width(&self) -> bool {
        self.config.initial.width.is_some()
            || self.config.animate.width.is_some()
            || self.config.exit.is_some_and(|e| e.width.is_some())
    }

    fn animates_height(&self) -> bool {
        self.config.initial.height.is_some()
            || self.config.animate.height.is_some()
            || self.config.exit.is_some_and(|e| e.height.is_some())
    }
}

fn wrap_child_layout(
    child_node: iced::advanced::layout::Node,
    pose: MotionPose,
    limits: &iced::advanced::layout::Limits,
) -> iced::advanced::layout::Node {
    let max = limits.max();
    let cs = child_node.size();
    let final_w = pose
        .width
        .map(|w| w.max(0.0))
        .unwrap_or_else(|| cs.width.min(max.width));
    let final_h = pose
        .height
        .map(|h| h.max(0.0))
        .unwrap_or_else(|| cs.height.min(max.height));

    // Always wrap `child_node` in a dedicated parent `Node` so `operate`, `update`, `draw`,
    // `mouse_interaction`, and `overlay` consistently receive `self.child`'s layout from
    // `layout.children().next()` instead of accidentally descending into a grandchild.
    iced::advanced::layout::Node::with_children(iced::Size::new(final_w, final_h), vec![child_node])
}

impl<Message> iced::advanced::Widget<Message, iced::Theme, iced::Renderer>
    for DrakiMotion<'_, Message>
{
    fn size(&self) -> iced::Size<iced::Length> {
        let mut child_size = self.child.as_widget().size();
        if self.animates_width() {
            child_size.width = iced::Length::Shrink;
        }
        if self.animates_height() {
            child_size.height = iced::Length::Shrink;
        }
        child_size
    }

    fn size_hint(&self) -> iced::Size<iced::Length> {
        let mut hint = self.child.as_widget().size_hint();
        if self.animates_width() {
            hint.width = iced::Length::Shrink;
        }
        if self.animates_height() {
            hint.height = iced::Length::Shrink;
        }
        hint
    }

    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<DrakiMotionState>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(DrakiMotionState::new(
            self.config,
            self.active_when,
        ))
    }

    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        vec![iced::advanced::widget::Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        let state = tree.state.downcast_mut::<DrakiMotionState>();
        state.controller.set_active_when(self.config, self.active_when);
        if !state.controller.is_mounted(self.config) {
            return iced::advanced::layout::Node::new(iced::Size::ZERO);
        }

        let pose = state.controller.current_pose();
        let child_declared = self.child.as_widget().size();

        let mut child_limits = *limits;
        if let Some(w) = pose.width {
            let clamped_w = w.max(0.0);
            if matches!(child_declared.width, iced::Length::Fill | iced::Length::FillPortion(_)) {
                child_limits = child_limits.width(iced::Length::Fixed(clamped_w));
            }
        }
        if let iced::Length::Fixed(fixed_w) = child_declared.width
            && fixed_w > child_limits.max().width
        {
            let max = child_limits.max();
            child_limits = iced::advanced::layout::Limits::new(
                child_limits.min(),
                iced::Size::new(fixed_w, max.height),
            );
        }
        if let Some(h) = pose.height {
            let clamped_h = h.max(0.0);
            if matches!(
                child_declared.height,
                iced::Length::Fill | iced::Length::FillPortion(_)
            ) {
                child_limits = child_limits.height(iced::Length::Fixed(clamped_h));
            }
        }
        if let iced::Length::Fixed(fixed_h) = child_declared.height
            && fixed_h > child_limits.max().height
        {
            let max = child_limits.max();
            child_limits = iced::advanced::layout::Limits::new(
                child_limits.min(),
                iced::Size::new(max.width, fixed_h),
            );
        }

        let child_node =
            self.child
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &child_limits);

        wrap_child_layout(child_node, pose, limits)
    }

    fn operate(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        let state = tree.state.downcast_ref::<DrakiMotionState>();
        if !state.controller.is_mounted(self.config) {
            return;
        }
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child
            .as_widget_mut()
            .operate(&mut tree.children[0], child_layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, Message>,
        viewport: &iced::Rectangle,
    ) {
        let state = tree.state.downcast_mut::<DrakiMotionState>();
        let bounds = layout.bounds();
        let now = match event {
            iced::Event::Window(iced::window::Event::RedrawRequested(t)) => *t,
            _ => iced::time::Instant::now(),
        };

        if self.config.layout || self.config.layout_id.is_some() {
            let rect = LayoutRect::new(bounds.x, bounds.y, bounds.width, bounds.height);
            if state.controller.observe_layout(self.config, rect) {
                if state.last_tick.is_none() {
                    state.last_tick = Some(now);
                }
                shell.request_redraw();
            }
        }

        let when_changed = state.controller.set_active_when(self.config, self.active_when);
        let (redraw_when, relayout_when) = state.sync_retarget(when_changed, self.config, now);
        if redraw_when {
            shell.request_redraw();
        }
        if relayout_when {
            shell.invalidate_layout();
        }

        match event {
            iced::Event::Window(iced::window::Event::RedrawRequested(redraw_now)) => {
                let (still_running, layout_changed) = state.tick(self.config, *redraw_now);
                if layout_changed {
                    shell.invalidate_layout();
                }
                if still_running || layout_changed {
                    shell.request_redraw();
                }
            }
            iced::Event::Mouse(mouse_event) if state.controller.is_interactive() => {
                let mut changed = false;
                match mouse_event {
                    iced::mouse::Event::CursorMoved { .. } => {
                        changed = state
                            .controller
                            .set_hovered(self.config, cursor.is_over(bounds));
                    }
                    iced::mouse::Event::CursorLeft => {
                        changed = state.controller.clear_pointer(self.config);
                    }
                    iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)
                        if cursor.is_over(bounds) =>
                    {
                        changed = state.controller.set_pressed(self.config, true);
                    }
                    iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left) => {
                        changed = state.controller.set_pressed(self.config, false);
                    }
                    _ => {}
                }
                let (redraw, relayout) = state.sync_retarget(changed, self.config, now);
                if redraw {
                    shell.request_redraw();
                }
                if relayout {
                    shell.invalidate_layout();
                }
            }
            _ => {}
        }

        if !state.controller.is_mounted(self.config) || !state.controller.is_interactive() {
            return;
        }

        let pose = state.controller.current_pose();
        let flip = state.controller.layout_delta();
        let child_layout = layout.children().next().unwrap_or(layout);
        let clipped_vp = if self.config.should_clip() {
            viewport.intersection(&bounds).unwrap_or(iced::Rectangle::with_size(iced::Size::ZERO))
        } else {
            *viewport
        };

        if pose.is_transform_identity() && flip.is_identity() {
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                &clipped_vp,
            );
        } else {
            let inv = pose_to_transform(pose, flip, bounds).inverse();
            let child_viewport = clipped_vp * inv;
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor * inv,
                renderer,
                clipboard,
                shell,
                &child_viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        let state = tree.state.downcast_ref::<DrakiMotionState>();
        if !state.controller.is_mounted(self.config) || !state.controller.is_interactive() {
            return iced::mouse::Interaction::None;
        }
        let bounds = layout.bounds();
        if self.config.should_clip() && !cursor.is_over(bounds) {
            return iced::mouse::Interaction::None;
        }
        let pose = state.controller.current_pose();
        let flip = state.controller.layout_delta();
        let child_layout = layout.children().next().unwrap_or(layout);
        if pose.is_transform_identity() && flip.is_identity() {
            self.child.as_widget().mouse_interaction(
                &tree.children[0],
                child_layout,
                cursor,
                viewport,
                renderer,
            )
        } else {
            let inv = pose_to_transform(pose, flip, bounds).inverse();
            let child_viewport = *viewport * inv;
            self.child.as_widget().mouse_interaction(
                &tree.children[0],
                child_layout,
                cursor * inv,
                &child_viewport,
                renderer,
            )
        }
    }

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        let state = tree.state.downcast_ref::<DrakiMotionState>();
        if !state.controller.is_mounted(self.config) {
            return;
        }

        let pose = state.controller.current_pose();
        if pose.is_collapsed_or_hidden() {
            return;
        }

        let bounds = layout.bounds();
        let child_layout = layout.children().next().unwrap_or(layout);
        let flip = state.controller.layout_delta();
        let mut effective_style = *style;
        if pose.opacity < 0.999 {
            effective_style.text_color.a *= pose.opacity;
        }

        let draw_inner = |renderer: &mut iced::Renderer, active_viewport: &iced::Rectangle| {
            if pose.is_transform_identity() && flip.is_identity() {
                self.child.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    &effective_style,
                    child_layout,
                    cursor,
                    active_viewport,
                );
            } else {
                let transform = pose_to_transform(pose, flip, bounds);
                let inv = transform.inverse();
                let child_viewport = *active_viewport * inv;
                iced::advanced::Renderer::with_transformation(renderer, transform, |renderer| {
                    self.child.as_widget().draw(
                        &tree.children[0],
                        renderer,
                        theme,
                        &effective_style,
                        child_layout,
                        cursor * inv,
                        &child_viewport,
                    );
                });
            }
        };

        if self.config.should_clip() {
            if let Some(clipped) = viewport.intersection(&bounds) {
                iced::advanced::Renderer::with_layer(renderer, clipped, |renderer| {
                    draw_inner(renderer, &clipped);
                });
            }
        } else {
            draw_inner(renderer, viewport);
        }
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'a>,
        renderer: &iced::Renderer,
        viewport: &iced::Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'a, Message, iced::Theme, iced::Renderer>> {
        let state = tree.state.downcast_ref::<DrakiMotionState>();
        if !state.controller.is_mounted(self.config) || !state.controller.is_interactive() {
            return None;
        }
        let pose = state.controller.current_pose();
        let flip = state.controller.layout_delta();
        let child_layout = layout.children().next().unwrap_or(layout);
        self.child.as_widget_mut().overlay(
            &mut tree.children[0],
            child_layout,
            renderer,
            viewport,
            translation + iced::Vector::new(pose.x + flip.dx, pose.y + flip.dy),
        )
    }
}

impl<'a, Message: 'a> From<DrakiMotion<'a, Message>> for iced::Element<'a, Message> {
    fn from(widget: DrakiMotion<'a, Message>) -> Self {
        Self::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn pose_to_transform_scales_around_bounds_center_combines_flip_and_stays_invertible() {
        let bounds =
            iced::Rectangle::new(iced::Point::new(100.0, 50.0), iced::Size::new(200.0, 100.0));
        let center = iced::Point::new(200.0, 100.0);

        let pose = MotionPose {
            x: 10.0,
            y: -5.0,
            scale_x: 1.0,
            scale_y: 4.0, // geometric mean = 2.0
            ..MotionPose::IDENTITY
        };
        let flip = LayoutDelta {
            dx: -4.0,
            dy: 8.0,
            scale_x: 1.0,
            scale_y: 1.0,
        };
        let t = pose_to_transform(pose, flip, bounds);

        let mapped_center = center * t;
        assert!((mapped_center.x - (center.x + 6.0)).abs() < 1e-3);
        assert!((mapped_center.y - (center.y + 3.0)).abs() < 1e-3);

        let corner = iced::Point::new(100.0, 50.0) * t;
        assert!((corner.x - (center.x + 6.0 - 200.0)).abs() < 1e-3);
        assert!((corner.y - (center.y + 3.0 - 100.0)).abs() < 1e-3);

        let degenerate = MotionPose {
            scale_x: 0.0,
            scale_y: 0.0,
            ..MotionPose::IDENTITY
        };
        let t_deg = pose_to_transform(degenerate, LayoutDelta::IDENTITY, bounds);
        let roundtrip = (center * t_deg) * t_deg.inverse();
        assert!(roundtrip.x.is_finite() && roundtrip.y.is_finite());
    }

    #[test]
    fn motion_state_reports_layout_changed_when_unmount_on_exit_finishes() {
        let _guard = crate::test_support::AnimDebugGuard::lock();
        let cfg = MotionConfig {
            initial: MotionPose {
                opacity: 0.0,
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                opacity: 1.0,
                ..MotionPose::IDENTITY
            },
            exit: Some(MotionPose {
                opacity: 0.0,
                ..MotionPose::IDENTITY
            }),
            driver: TransitionDriver::Tween {
                duration: 0.1,
                curve: &LINEAR_CURVE,
            },
            unmount_on_exit: true,
            ..MotionConfig::default()
        };
        let t0 = iced::time::Instant::now();
        let mut state = DrakiMotionState::new(cfg, true);
        assert_eq!(state.sync_retarget(false, cfg, t0), (false, false));

        let _ = state.tick(cfg, t0);
        let (running, _) = state.tick(cfg, t0 + Duration::from_millis(150));
        assert!(!running && state.controller.is_mounted(cfg));

        let changed = state.controller.set_active_when(cfg, false);
        assert_eq!(state.sync_retarget(changed, cfg, t0), (true, true));
        let (running_exit, layout_changed) = state.tick(cfg, t0 + Duration::from_millis(150));
        assert!(!running_exit);
        assert!(layout_changed);
        assert!(!state.controller.is_mounted(cfg));
    }

    #[test]
    fn motion_state_ticks_delay_repeat_reverse_and_retarget() {
        let _guard = crate::test_support::AnimDebugGuard::lock();
        let hover_pose = MotionPose::transform(0.0, -4.0, 1.05);
        let tap_pose = MotionPose::transform(0.0, 2.0, 0.95);
        let cfg = MotionConfig {
            initial: MotionPose::transform(0.0, 0.0, 1.0),
            animate: MotionPose::transform(100.0, 0.0, 1.0),
            while_hover: Some(hover_pose),
            while_tap: Some(tap_pose),
            driver: TransitionDriver::Tween {
                duration: 1.0,
                curve: &LINEAR_CURVE,
            },
            delay: 0.2,
            repeat: 1,
            reverse: true,
            ..MotionConfig::default()
        };
        let t0 = iced::time::Instant::now();
        let mut state = DrakiMotionState::new(cfg, true);

        // During delay window, pose holds at initial.
        assert!(state.tick(cfg, t0).0);
        assert!(state.tick(cfg, t0 + Duration::from_millis(100)).0);
        assert!(state.controller.current_pose().approx_eq(cfg.initial));

        // Halfway through first forward cycle (t = 0.2 + 0.5 = 0.7s).
        assert!(state.tick(cfg, t0 + Duration::from_millis(700)).0);
        assert!(state
            .controller
            .current_pose()
            .approx_eq(MotionPose::transform(50.0, 0.0, 1.0)));

        // After repeat = 1 with reverse = true (total_cycles = 2.0 => t >= 2.2s), finishes at initial.
        assert!(!state.tick(cfg, t0 + Duration::from_millis(2300)).0);
        assert!(state.controller.current_pose().approx_eq(cfg.initial));

        // Hover retargets to while_hover and clears delay; tap takes priority over hover.
        assert!(state.controller.set_hovered(cfg, true));
        state.sync_retarget(true, cfg, t0);
        assert!(!state.tick(cfg, t0 + Duration::from_millis(1100)).0);
        assert!(state.controller.current_pose().approx_eq(hover_pose));

        assert!(state.controller.set_pressed(cfg, true));
        state.sync_retarget(true, cfg, t0);
        assert!(!state.tick(cfg, t0 + Duration::from_millis(1100)).0);
        assert!(state.controller.current_pose().approx_eq(tap_pose));

        // Releasing both returns to base target (`animate` when active_when = true).
        assert!(state.controller.clear_pointer(cfg));
        state.sync_retarget(true, cfg, t0);
        assert!(!state.tick(cfg, t0 + Duration::from_millis(1100)).0);
        assert!(state.controller.current_pose().approx_eq(cfg.animate));
    }

    #[test]
    fn motion_state_infinite_repeat_and_keyframes() {
        let _guard = crate::test_support::AnimDebugGuard::lock();
        const TRACK: [MotionPose; 65] = {
            let mut arr = [MotionPose::IDENTITY; 65];
            let mut i = 0;
            while i < 65 {
                arr[i].y = i as f32;
                i += 1;
            }
            arr
        };
        let cfg = MotionConfig {
            initial: MotionPose::IDENTITY,
            animate: MotionPose::transform(0.0, 64.0, 1.0),
            driver: TransitionDriver::Tween {
                duration: 1.0,
                curve: &LINEAR_CURVE,
            },
            repeat: -1,
            keyframes: Some(&TRACK),
            ..MotionConfig::default()
        };
        let t0 = iced::time::Instant::now();
        let mut state = DrakiMotionState::new(cfg, true);
        assert!(state.tick(cfg, t0).0);
        assert!(state.tick(cfg, t0 + Duration::from_millis(2500)).0);
        assert!(state
            .controller
            .current_pose()
            .approx_eq(MotionPose::transform(0.0, 32.0, 1.0)));
    }

    #[test]
    fn motion_state_layout_width_animation_reports_layout_changed() {
        let _guard = crate::test_support::AnimDebugGuard::lock();
        let cfg = MotionConfig {
            initial: MotionPose {
                width: Some(48.0),
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                width: Some(224.0),
                ..MotionPose::IDENTITY
            },
            driver: TransitionDriver::Spring(SpringParams::SIDEBAR),
            clip: true,
            ..MotionConfig::default()
        };
        let t0 = iced::time::Instant::now();
        let mut state = DrakiMotionState::new(cfg, false);
        assert_eq!(state.controller.current_pose().width, Some(48.0));

        let changed = state.controller.set_active_when(cfg, true);
        let (redraw, relayout) = state.sync_retarget(changed, cfg, t0);
        assert!(redraw && relayout);

        let (running, layout_changed) = state.tick(cfg, t0 + Duration::from_millis(16));
        assert!(running);
        assert!(layout_changed);
        assert!(state.controller.current_pose().width.unwrap() > 48.0);
    }

    #[test]
    fn wrap_child_layout_always_preserves_container_child_depth() {
        let leaf = iced::advanced::layout::Node::new(iced::Size::new(300.0, 200.0));
        let container_node =
            iced::advanced::layout::Node::with_children(iced::Size::new(300.0, 200.0), vec![leaf]);
        let limits = iced::advanced::layout::Limits::new(
            iced::Size::ZERO,
            iced::Size::new(800.0, 600.0),
        );

        // Even with transform-only pose (width/height = None) fitting within limits,
        // the returned Node must wrap `container_node` so `layout.children().next()`
        // yields `container_node` (which still has its own leaf child), not the leaf.
        let wrapped = wrap_child_layout(container_node, MotionPose::IDENTITY, &limits);
        assert_eq!(wrapped.size(), iced::Size::new(300.0, 200.0));
        assert_eq!(wrapped.children().len(), 1);
        assert_eq!(wrapped.children()[0].children().len(), 1);
        assert_eq!(
            wrapped.children()[0].children()[0].size(),
            iced::Size::new(300.0, 200.0)
        );

        // Clamping when child exceeds limits preserves the same 1-level wrapper invariant.
        let oversized = iced::advanced::layout::Node::new(iced::Size::new(1200.0, 900.0));
        let clamped = wrap_child_layout(oversized, MotionPose::IDENTITY, &limits);
        assert_eq!(clamped.size(), iced::Size::new(800.0, 600.0));
        assert_eq!(clamped.children().len(), 1);
        assert_eq!(clamped.children()[0].size(), iced::Size::new(1200.0, 900.0));

        // Animated width/height overrides outer bounds while preserving child node.
        let inner = iced::advanced::layout::Node::new(iced::Size::new(224.0, 400.0));
        let animated = wrap_child_layout(
            inner,
            MotionPose {
                width: Some(48.0),
                height: Some(300.0),
                ..MotionPose::IDENTITY
            },
            &limits,
        );
        assert_eq!(animated.size(), iced::Size::new(48.0, 300.0));
        assert_eq!(animated.children().len(), 1);
        assert_eq!(animated.children()[0].size(), iced::Size::new(224.0, 400.0));
    }
}
