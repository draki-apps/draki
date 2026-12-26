//! Self-driven Iced 0.14 `advanced::Widget` wrapper for `<Motion>` transforms.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrakiMotionPose {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

impl DrakiMotionPose {
    pub fn approx_eq(self, other: Self) -> bool {
        (self.x - other.x).abs() < 1e-4
            && (self.y - other.y).abs() < 1e-4
            && (self.scale - other.scale).abs() < 1e-4
    }

    pub fn is_identity(self) -> bool {
        self.x.abs() < 1e-4 && self.y.abs() < 1e-4 && (self.scale - 1.0).abs() < 1e-4
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
            scale: self.scale + (other.scale - self.scale) * t,
        }
    }

    pub fn to_transform(self, bounds: iced::Rectangle) -> iced::Transformation {
        let cx = bounds.x + bounds.width * 0.5;
        let cy = bounds.y + bounds.height * 0.5;
        let s = self.scale.max(0.001);
        iced::Transformation::translate(cx + self.x, cy + self.y)
            * iced::Transformation::scale(s)
            * iced::Transformation::translate(-cx, -cy)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DrakiMotionConfig {
    pub initial: DrakiMotionPose,
    pub animate: DrakiMotionPose,
    pub while_hover: Option<DrakiMotionPose>,
    pub while_tap: Option<DrakiMotionPose>,
    pub duration: f32,
    pub delay: f32,
    pub repeat: i32,
    pub reverse: bool,
    pub curve: &'static [f32; 65],
    pub keyframes: Option<&'static [DrakiMotionPose; 65]>,
}

pub fn sample_curve(curve: &[f32; 65], t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    let scaled = clamped * 64.0;
    let idx = (scaled as usize).min(63);
    let frac = scaled - idx as f32;
    curve[idx] + (curve[idx + 1] - curve[idx]) * frac
}

pub fn sample_track(track: &[DrakiMotionPose; 65], t: f32) -> DrakiMotionPose {
    let clamped = t.clamp(0.0, 1.0);
    let scaled = clamped * 64.0;
    let idx = (scaled as usize).min(63);
    let frac = scaled - idx as f32;
    track[idx].lerp(track[idx + 1], frac)
}

#[derive(Debug, Clone)]
pub struct DrakiMotionState {
    from: DrakiMotionPose,
    to: DrakiMotionPose,
    current: DrakiMotionPose,
    started_at: Option<iced::time::Instant>,
    delay: f32,
    hovered: bool,
    pressed: bool,
    active_when: bool,
    animating: bool,
    interactive_override: bool,
    use_keyframes: bool,
}

impl DrakiMotionState {
    fn new(config: DrakiMotionConfig, active_when: bool) -> Self {
        let target = if active_when {
            config.animate
        } else {
            config.initial
        };
        let use_keyframes = config.keyframes.is_some() && active_when;
        let animating = !config.initial.approx_eq(target) || config.repeat != 0 || use_keyframes;
        Self {
            from: config.initial,
            to: target,
            current: config.initial,
            started_at: None,
            delay: config.delay,
            hovered: false,
            pressed: false,
            active_when,
            animating,
            interactive_override: false,
            use_keyframes,
        }
    }

    fn retarget(&mut self, config: DrakiMotionConfig, now: iced::time::Instant) -> bool {
        let base_target = if self.active_when {
            config.animate
        } else {
            config.initial
        };
        let interactive_target = self
            .pressed
            .then_some(config.while_tap)
            .flatten()
            .or_else(|| self.hovered.then_some(config.while_hover).flatten());
        let (next_target, is_interactive) = match interactive_target {
            Some(target) => (target, true),
            None => (base_target, false),
        };

        self.interactive_override = is_interactive;
        if is_interactive {
            self.use_keyframes = false;
        }
        if !self.to.approx_eq(next_target) {
            self.from = self.current;
            self.to = next_target;
            self.started_at = Some(now);
            self.delay = 0.0;
            self.animating = true;
            true
        } else {
            false
        }
    }

    fn sample_pose(&self, config: DrakiMotionConfig, dir_t: f32) -> DrakiMotionPose {
        if self.use_keyframes
            && !self.interactive_override
            && let Some(track) = config.keyframes
        {
            return sample_track(track, dir_t);
        }
        let eased = sample_curve(config.curve, dir_t);
        self.from.lerp(self.to, eased)
    }

    fn tick(&mut self, config: DrakiMotionConfig, now: iced::time::Instant) -> bool {
        if !self.animating {
            return false;
        }
        let started = *self.started_at.get_or_insert(now);
        let elapsed = now.saturating_duration_since(started).as_secs_f32();
        if elapsed < self.delay {
            return true;
        }
        let active_t = (elapsed - self.delay) / config.duration.max(0.001);
        let effective_repeat = if self.interactive_override {
            0
        } else {
            config.repeat
        };

        if effective_repeat < 0 {
            let cycle = active_t.floor() as u64;
            let frac = active_t.fract();
            let dir_t = if config.reverse && cycle % 2 == 1 {
                1.0 - frac
            } else {
                frac
            };
            self.current = self.sample_pose(config, dir_t);
            return true;
        }

        let total_cycles = (effective_repeat as f32) + 1.0;
        if active_t >= total_cycles {
            let final_t = if config.reverse && (effective_repeat % 2 == 1) {
                0.0
            } else {
                1.0
            };
            self.current = self.sample_pose(config, final_t);
            self.animating = false;
            return false;
        }

        let cycle = active_t.floor() as i32;
        let frac = active_t.fract();
        let dir_t = if config.reverse && cycle % 2 == 1 {
            1.0 - frac
        } else {
            frac
        };
        self.current = self.sample_pose(config, dir_t);
        true
    }
}

pub struct DrakiMotion<'a, Message> {
    child: iced::Element<'a, Message>,
    config: DrakiMotionConfig,
    active_when: bool,
}

impl<'a, Message> DrakiMotion<'a, Message> {
    pub fn new(
        child: impl Into<iced::Element<'a, Message>>,
        config: DrakiMotionConfig,
        active_when: bool,
    ) -> Self {
        Self {
            child: child.into(),
            config,
            active_when,
        }
    }
}

impl<Message> iced::advanced::Widget<Message, iced::Theme, iced::Renderer>
    for DrakiMotion<'_, Message>
{
    fn size(&self) -> iced::Size<iced::Length> {
        self.child.as_widget().size()
    }

    fn size_hint(&self) -> iced::Size<iced::Length> {
        self.child.as_widget().size_hint()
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
        self.child
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.child
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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

        if state.active_when != self.active_when {
            state.active_when = self.active_when;
            if state.retarget(self.config, iced::time::Instant::now()) {
                shell.request_redraw();
            }
        }

        match event {
            iced::Event::Window(iced::window::Event::RedrawRequested(now)) => {
                if state.tick(self.config, *now) {
                    shell.request_redraw();
                }
            }
            iced::Event::Mouse(mouse_event) => {
                let mut changed = false;
                match mouse_event {
                    iced::mouse::Event::CursorMoved { .. } => {
                        let is_over = cursor.is_over(bounds);
                        if state.hovered != is_over {
                            state.hovered = is_over;
                            changed = true;
                        }
                    }
                    iced::mouse::Event::CursorLeft if state.hovered || state.pressed => {
                        state.hovered = false;
                        state.pressed = false;
                        changed = true;
                    }
                    iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)
                        if cursor.is_over(bounds) && !state.pressed =>
                    {
                        state.pressed = true;
                        changed = true;
                    }
                    iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)
                        if state.pressed =>
                    {
                        state.pressed = false;
                        changed = true;
                    }
                    _ => {}
                }
                if changed && state.retarget(self.config, iced::time::Instant::now()) {
                    shell.request_redraw();
                }
            }
            _ => {}
        }

        let pose = state.current;
        if pose.is_identity() {
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        } else {
            let inv = pose.to_transform(bounds).inverse();
            let child_viewport = *viewport * inv;
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout,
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
        let pose = state.current;
        if pose.is_identity() {
            self.child.as_widget().mouse_interaction(
                &tree.children[0],
                layout,
                cursor,
                viewport,
                renderer,
            )
        } else {
            let inv = pose.to_transform(layout.bounds()).inverse();
            let child_viewport = *viewport * inv;
            self.child.as_widget().mouse_interaction(
                &tree.children[0],
                layout,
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
        let pose = state.current;
        if pose.is_identity() {
            self.child.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
            return;
        }
        let transform = pose.to_transform(layout.bounds());
        let inv = transform.inverse();
        let child_viewport = *viewport * inv;
        iced::advanced::Renderer::with_transformation(renderer, transform, |renderer| {
            self.child.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor * inv,
                &child_viewport,
            );
        });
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
        self.child.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation + iced::Vector::new(state.current.x, state.current.y),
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

    const LINEAR_CURVE: [f32; 65] = {
        let mut arr = [0.0; 65];
        let mut i = 0;
        while i < 65 {
            arr[i] = i as f32 / 64.0;
            i += 1;
        }
        arr
    };

    #[test]
    fn pose_lerp_and_curve_sampling() {
        let a = DrakiMotionPose {
            x: 0.0,
            y: 10.0,
            scale: 1.0,
        };
        let b = DrakiMotionPose {
            x: 20.0,
            y: 0.0,
            scale: 1.5,
        };
        let mid = a.lerp(b, 0.5);
        assert!(mid.approx_eq(DrakiMotionPose {
            x: 10.0,
            y: 5.0,
            scale: 1.25,
        }));
        assert!(DrakiMotionPose {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
        }
        .is_identity());
        assert!((sample_curve(&LINEAR_CURVE, -0.5) - 0.0).abs() < 1e-4);
        assert!((sample_curve(&LINEAR_CURVE, 0.25) - 0.25).abs() < 1e-4);
        assert!((sample_curve(&LINEAR_CURVE, 1.5) - 1.0).abs() < 1e-4);

        let track = [b; 65];
        assert!(sample_track(&track, 0.5).approx_eq(b));
    }

    #[test]
    fn motion_state_ticks_delay_repeat_reverse_and_retarget() {
        let hover_pose = DrakiMotionPose {
            x: 0.0,
            y: -4.0,
            scale: 1.05,
        };
        let tap_pose = DrakiMotionPose {
            x: 0.0,
            y: 2.0,
            scale: 0.95,
        };
        let cfg = DrakiMotionConfig {
            initial: DrakiMotionPose {
                x: 0.0,
                y: 0.0,
                scale: 1.0,
            },
            animate: DrakiMotionPose {
                x: 100.0,
                y: 0.0,
                scale: 1.0,
            },
            while_hover: Some(hover_pose),
            while_tap: Some(tap_pose),
            duration: 1.0,
            delay: 0.2,
            repeat: 1,
            reverse: true,
            curve: &LINEAR_CURVE,
            keyframes: None,
        };
        let t0 = iced::time::Instant::now();
        let mut state = DrakiMotionState::new(cfg, true);

        // During delay window, pose holds at initial.
        assert!(state.tick(cfg, t0));
        assert!(state.tick(cfg, t0 + Duration::from_millis(100)));
        assert!(state.current.approx_eq(cfg.initial));

        // Halfway through first forward cycle (t = 0.2 + 0.5 = 0.7s).
        assert!(state.tick(cfg, t0 + Duration::from_millis(700)));
        assert!(state.current.approx_eq(DrakiMotionPose {
            x: 50.0,
            y: 0.0,
            scale: 1.0,
        }));

        // After repeat = 1 with reverse = true (total_cycles = 2.0 => t >= 2.2s), finishes at initial.
        assert!(!state.tick(cfg, t0 + Duration::from_millis(2300)));
        assert!(state.current.approx_eq(cfg.initial));

        // Hover retargets to while_hover and clears delay; tap takes priority over hover.
        state.hovered = true;
        assert!(state.retarget(cfg, t0));
        assert_eq!(state.delay, 0.0);
        assert!(!state.tick(cfg, t0 + Duration::from_millis(1100)));
        assert!(state.current.approx_eq(hover_pose));

        state.pressed = true;
        assert!(state.retarget(cfg, t0));
        assert!(!state.tick(cfg, t0 + Duration::from_millis(1100)));
        assert!(state.current.approx_eq(tap_pose));

        // Releasing both returns to base target (`animate` when active_when = true).
        state.pressed = false;
        state.hovered = false;
        assert!(state.retarget(cfg, t0));
        assert!(state.to.approx_eq(cfg.animate));
    }

    #[test]
    fn motion_state_infinite_repeat_and_keyframes() {
        const TRACK: [DrakiMotionPose; 65] = {
            let mut arr = [DrakiMotionPose {
                x: 0.0,
                y: 0.0,
                scale: 1.0,
            }; 65];
            let mut i = 0;
            while i < 65 {
                arr[i].y = i as f32;
                i += 1;
            }
            arr
        };
        let cfg = DrakiMotionConfig {
            initial: DrakiMotionPose {
                x: 0.0,
                y: 0.0,
                scale: 1.0,
            },
            animate: DrakiMotionPose {
                x: 0.0,
                y: 64.0,
                scale: 1.0,
            },
            while_hover: None,
            while_tap: None,
            duration: 1.0,
            delay: 0.0,
            repeat: -1,
            reverse: false,
            curve: &LINEAR_CURVE,
            keyframes: Some(&TRACK),
        };
        let t0 = iced::time::Instant::now();
        let mut state = DrakiMotionState::new(cfg, true);
        assert!(state.tick(cfg, t0));
        assert!(state.tick(cfg, t0 + Duration::from_millis(2500)));
        assert!(state.current.approx_eq(DrakiMotionPose {
            x: 0.0,
            y: 32.0,
            scale: 1.0,
        }));
    }
}
