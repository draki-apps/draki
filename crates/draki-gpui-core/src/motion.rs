//! Thin GPUI 0.3 [`gpui::Element`] adapter powered by the engine-agnostic
//! [`draki_motion`] physics & animation kernel.
//!
//! Persists per-element [`MotionController`] state inside GPUI's native element state tree
//! (`window.with_element_state`) and drives smooth VSync animations via
//! `window.request_animation_frame()` with zero boilerplate on the root `App` view.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

pub use draki_motion::{
    DecayParams, LINEAR_CURVE, LayoutDelta, LayoutRect, LayoutTracker, MotionConfig,
    MotionController, MotionPhase, MotionPose, MotionVelocity, SharedLayoutRegistry, SpringParams,
    TransitionDriver, evaluate_cubic_bezier, sample_curve, sample_track, spring_from_bounce,
};
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Styled as _, Window, div, point, px,
};

/// Backwards-compatible alias for [`MotionPose`].
pub type DrakiMotionPose = MotionPose;
/// Backwards-compatible alias for [`MotionConfig`].
pub type DrakiMotionConfig = MotionConfig;

struct GpuiMotionState {
    controller: MotionController,
    last_tick: Option<Instant>,
}

impl GpuiMotionState {
    fn new(config: MotionConfig, active_when: bool) -> Self {
        Self {
            controller: MotionController::new(config, active_when),
            last_tick: None,
        }
    }

    fn tick(&mut self, config: MotionConfig, now: Instant) -> bool {
        let dt = self
            .last_tick
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
            .unwrap_or(0.0);
        let running = self.controller.tick(config, dt);
        self.last_tick = if running { Some(now) } else { None };
        running
    }

    fn prepare_retarget(&mut self, changed: bool, now: Instant) -> bool {
        if changed && self.controller.is_animating() && self.last_tick.is_none() {
            self.last_tick = Some(now);
        }
        changed
    }
}

/// Self-driven GPUI 0.3 motion element supporting real-time velocity-preserving springs,
/// animated layout width/height with overflow clipping, native opacity fade, translation
/// offsets, FLIP layout tracking, hover/tap gestures, and exit unmounting.
pub struct DrakiMotion {
    id: ElementId,
    child: Option<AnyElement>,
    config: MotionConfig,
    active_when: bool,
    fill_width: bool,
    fill_height: bool,
}

impl DrakiMotion {
    pub fn new(
        id: impl Into<ElementId>,
        child: impl IntoElement,
        config: MotionConfig,
        active_when: bool,
    ) -> Self {
        Self {
            id: id.into(),
            child: Some(child.into_any_element()),
            config,
            active_when,
            fill_width: false,
            fill_height: false,
        }
    }

    /// Preserves horizontal `w_full()` fill sizing when the wrapped child stretches horizontally
    /// and width is not directly driven by [`MotionPose::width`].
    pub fn fill_width(mut self, fill: bool) -> Self {
        self.fill_width = fill;
        self
    }

    /// Preserves vertical `h_full()` fill sizing when the wrapped child stretches vertically
    /// and height is not directly driven by [`MotionPose::height`].
    pub fn fill_height(mut self, fill: bool) -> Self {
        self.fill_height = fill;
        self
    }
}

pub struct DrakiMotionLayoutState {
    wrapper: AnyElement,
    state_rc: Rc<RefCell<GpuiMotionState>>,
    pose: MotionPose,
    flip: LayoutDelta,
    mounted: bool,
    interactive: bool,
}

impl Element for DrakiMotion {
    type RequestLayoutState = DrakiMotionLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let config = self.config;
        let active_when = self.active_when;
        let now = Instant::now();

        let state_rc = if let Some(gid) = global_id {
            window.with_element_state(gid, |prev: Option<Rc<RefCell<GpuiMotionState>>>, _win| {
                let rc = prev.unwrap_or_else(|| {
                    Rc::new(RefCell::new(GpuiMotionState::new(config, active_when)))
                });
                (Rc::clone(&rc), rc)
            })
        } else {
            Rc::new(RefCell::new(GpuiMotionState::new(config, active_when)))
        };

        let (pose, flip, mounted, interactive, still_running) = {
            let mut st = state_rc.borrow_mut();
            let when_changed = st.controller.set_active_when(config, active_when);
            st.prepare_retarget(when_changed, now);
            let running = st.tick(config, now);
            (
                st.controller.current_pose(),
                st.controller.layout_delta(),
                st.controller.is_mounted(config),
                st.controller.is_interactive(config),
                running || st.controller.is_animating(),
            )
        };

        if still_running {
            window.request_animation_frame();
        }

        let mut wrapper = if !mounted {
            div().w(px(0.0)).h(px(0.0)).flex_shrink_0().into_any_element()
        } else {
            let mut box_el = div().flex().flex_col();
            if config.should_clip() {
                box_el = box_el.overflow_hidden();
            }
            if let Some(w) = pose.width {
                let clamped = px(w.max(0.0));
                box_el = box_el.w(clamped).min_w(clamped).flex_shrink_0();
            } else if self.fill_width {
                box_el = box_el.w_full();
            }
            if let Some(h) = pose.height {
                let clamped = px(h.max(0.0));
                box_el = box_el.h(clamped).min_h(clamped).flex_shrink_0();
            } else if self.fill_height {
                box_el = box_el.h_full();
            }
            if pose.opacity < 0.999 {
                box_el = box_el.opacity(pose.opacity.clamp(0.0, 1.0));
            }
            if let Some(child) = self.child.take() {
                box_el = box_el.child(child);
            }
            box_el.into_any_element()
        };

        let layout_id = wrapper.request_layout(window, cx);
        (
            layout_id,
            DrakiMotionLayoutState {
                wrapper,
                state_rc,
                pose,
                flip,
                mounted,
                interactive,
            },
        )
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if !layout_state.mounted {
            return;
        }

        if self.config.layout || self.config.layout_id.is_some() {
            let rect = LayoutRect::new(
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            );
            let started = {
                let mut st = layout_state.state_rc.borrow_mut();
                let obs = st.controller.observe_layout(self.config, rect);
                if obs && st.last_tick.is_none() {
                    st.last_tick = Some(Instant::now());
                }
                layout_state.flip = st.controller.layout_delta();
                obs
            };
            if started {
                window.request_animation_frame();
            }
        }

        let tx = layout_state.pose.x + layout_state.flip.dx;
        let ty = layout_state.pose.y + layout_state.flip.dy;
        if tx.abs() > 1e-3 || ty.abs() > 1e-3 {
            window.with_element_offset(point(px(tx), px(ty)), |window| {
                layout_state.wrapper.prepaint(window, cx);
            });
        } else {
            layout_state.wrapper.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !layout_state.mounted || layout_state.pose.is_collapsed_or_hidden() {
            return;
        }

        if layout_state.interactive
            && (self.config.while_hover.is_some() || self.config.while_tap.is_some())
        {
            let config = self.config;
            let state_move = Rc::clone(&layout_state.state_rc);
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _cx| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                let is_over = bounds.contains(&ev.position);
                let changed = {
                    let mut st = state_move.borrow_mut();
                    let c = st.controller.set_hovered(config, is_over);
                    st.prepare_retarget(c, Instant::now())
                };
                if changed {
                    window.refresh();
                }
            });

            if self.config.while_tap.is_some() {
                let state_down = Rc::clone(&layout_state.state_rc);
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, _cx| {
                    if phase != gpui::DispatchPhase::Bubble || ev.button != MouseButton::Left {
                        return;
                    }
                    if bounds.contains(&ev.position) {
                        let changed = {
                            let mut st = state_down.borrow_mut();
                            let c = st.controller.set_pressed(config, true);
                            st.prepare_retarget(c, Instant::now())
                        };
                        if changed {
                            window.refresh();
                        }
                    }
                });

                let state_up = Rc::clone(&layout_state.state_rc);
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, _cx| {
                    if phase != gpui::DispatchPhase::Bubble || ev.button != MouseButton::Left {
                        return;
                    }
                    let changed = {
                        let mut st = state_up.borrow_mut();
                        let c = st.controller.set_pressed(config, false);
                        st.prepare_retarget(c, Instant::now())
                    };
                    if changed {
                        window.refresh();
                    }
                });
            }
        }

        // `prepaint` already applied `window.with_element_offset` and captured the shifted bounds.
        layout_state.wrapper.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};
    use std::time::Duration;

    struct AnimDebugGuard {
        _guard: MutexGuard<'static, ()>,
    }

    impl AnimDebugGuard {
        fn lock() -> Self {
            static LOCK: Mutex<()> = Mutex::new(());
            let guard = LOCK.lock().expect("gpui motion anim debug lock poisoned");
            draki_runtime::anim_debug::reset_anim_debug();
            Self { _guard: guard }
        }
    }

    impl Drop for AnimDebugGuard {
        fn drop(&mut self) {
            draki_runtime::anim_debug::reset_anim_debug();
        }
    }

    #[test]
    fn gpui_motion_state_advances_spring_width_interrupts_settles_and_reopens_cleanly() {
        let _guard = AnimDebugGuard::lock();
        let cfg = MotionConfig {
            initial: MotionPose {
                width: Some(48.0),
                opacity: 0.0,
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                width: Some(224.0),
                opacity: 1.0,
                ..MotionPose::IDENTITY
            },
            driver: TransitionDriver::Spring(SpringParams::SIDEBAR),
            clip: true,
            ..MotionConfig::default()
        };

        let t0 = Instant::now();
        let mut st = GpuiMotionState::new(cfg, false);
        assert_eq!(st.controller.current_pose().width, Some(48.0));
        assert!(!st.prepare_retarget(false, t0));

        let opened = st.controller.set_active_when(cfg, true);
        assert!(st.prepare_retarget(opened, t0));
        assert!(st.tick(cfg, t0 + Duration::from_millis(16)));
        assert!(st.tick(cfg, t0 + Duration::from_millis(32)));
        let mid_w = st.controller.current_pose().width.unwrap();
        let mid_v = st.controller.velocity().width;
        assert!(mid_w > 50.0 && mid_v > 0.0);

        // Retarget back to collapsed mid-flight preserves momentum and settles back to 48.
        let t_rev = t0 + Duration::from_millis(48);
        let closed = st.controller.set_active_when(cfg, false);
        assert!(st.prepare_retarget(closed, t_rev));
        assert!((st.controller.velocity().width - mid_v).abs() < 1e-4);

        let mut t = t_rev;
        let mut settled = false;
        for _ in 0..240 {
            t += Duration::from_millis(16);
            if !st.tick(cfg, t) {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert_eq!(st.controller.current_pose().width, Some(48.0));
        assert!(st.last_tick.is_none());

        // Re-opening after idle period starts cleanly from `reopen_t` without a 5-second jump.
        let reopen_t = t + Duration::from_secs(5);
        let reopened = st.controller.set_active_when(cfg, true);
        assert!(st.prepare_retarget(reopened, reopen_t));
        assert_eq!(st.last_tick, Some(reopen_t));
        assert!(st.tick(cfg, reopen_t + Duration::from_millis(16)));
        let after_one_frame = st.controller.current_pose().width.unwrap();
        assert!(after_one_frame > 48.0 && after_one_frame < 120.0);
    }
}
