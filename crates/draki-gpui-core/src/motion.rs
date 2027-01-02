//! Thin GPUI 0.3 [`gpui::Element`] adapter powered by the engine-agnostic
//! [`draki_motion`] physics & animation kernel.
//!
//! Persists per-element [`MotionController`] state inside GPUI's native element state tree
//! (`window.with_element_state`) and drives smooth VSync animations via
//! `window.request_animation_frame()` with zero boilerplate on the root `App` view.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use web_time::Instant;

pub use draki_motion::{
    DecayParams, LINEAR_CURVE, LayoutDelta, LayoutRect, LayoutTracker, MotionConfig,
    MotionController, MotionPhase, MotionPose, MotionVelocity, SharedLayoutRegistry, SpringParams,
    TransitionDriver, evaluate_cubic_bezier, sample_curve, sample_track, spring_from_bounce,
};
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, FocusHandle, GlobalElementId, HitboxBehavior,
    InspectorElementId, InteractiveElement as _, IntoElement, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Styled as _, Window,
    WindowId, div, point, px,
};

type UnmountMotionKey = (WindowId, ElementId);

const MAX_ACTIVE_UNMOUNT_MOTIONS: usize = 1024;

#[derive(Default)]
struct ActiveUnmountMotionStore {
    set: HashSet<UnmountMotionKey>,
    order: VecDeque<UnmountMotionKey>,
}

impl ActiveUnmountMotionStore {
    fn contains(&self, key: &UnmountMotionKey) -> bool {
        self.set.contains(key)
    }

    fn insert(&mut self, key: UnmountMotionKey) {
        if self.set.insert(key.clone()) {
            self.order.push_back(key);
            while self.order.len() > MAX_ACTIVE_UNMOUNT_MOTIONS {
                if let Some(evicted) = self.order.pop_front() {
                    self.set.remove(&evicted);
                }
            }
        } else if self.order.back() != Some(&key)
            && let Some(pos) = self.order.iter().position(|existing| existing == &key)
        {
            let existing = self.order.remove(pos).expect("indexed gpui unmount key");
            self.order.push_back(existing);
        }
    }

    fn remove(&mut self, key: &UnmountMotionKey) -> bool {
        if self.set.remove(key) {
            self.order.retain(|existing| existing != key);
            true
        } else {
            false
        }
    }

    fn prune_window(&mut self, window_id: WindowId) -> usize {
        let before = self.set.len();
        self.set.retain(|(wid, _)| *wid != window_id);
        let removed = before.saturating_sub(self.set.len());
        if removed > 0 {
            self.order.retain(|(wid, _)| *wid != window_id);
        }
        removed
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.set.clear();
        self.order.clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.set.len()
    }
}

thread_local! {
    static ACTIVE_UNMOUNT_MOTIONS: RefCell<ActiveUnmountMotionStore> =
        RefCell::new(ActiveUnmountMotionStore::default());
}

/// Returns `true` when an `unmount_on_exit` [`DrakiMotion`] identified by `id` should be included
/// in its parent's layout tree for the current frame — either because `active_when` is `true`, or
/// because a previously mounted instance is still playing its exit animation.
///
/// When this returns `false`, callers should omit the element from parent flex `.children(...)`
/// (`None`) so a fully unmounted `<Motion unmountOnExit>` never claims parent flex `gap`.
pub fn should_mount_unmount_on_exit(id: &ElementId, active_when: bool, window: &Window) -> bool {
    if active_when {
        return true;
    }
    if is_reduced_motion_enabled()
        && !draki_runtime::anim_debug::is_anim_paused()
        && draki_runtime::anim_debug::anim_scrub_secs().is_none()
    {
        return false;
    }
    let key = (window.window_handle().window_id(), id.clone());
    ACTIVE_UNMOUNT_MOTIONS.with(|store| store.borrow().contains(&key))
}

/// Prunes all tracked `unmount_on_exit` motion entries belonging to `window_id`.
pub fn prune_unmount_motions_for_window(window_id: WindowId) -> usize {
    ACTIVE_UNMOUNT_MOTIONS.with(|store| store.borrow_mut().prune_window(window_id))
}

#[cfg(test)]
pub(crate) fn reset_active_unmount_motions_for_test() {
    ACTIVE_UNMOUNT_MOTIONS.with(|store| store.borrow_mut().clear());
}

static REDUCED_MOTION_OVERRIDE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Overrides reduced-motion behavior for `<Motion>` transitions (`None` falls back to `DRAKI_REDUCE_MOTION`).
pub fn set_reduced_motion_override(enabled: Option<bool>) {
    let code = match enabled {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    REDUCED_MOTION_OVERRIDE.store(code, std::sync::atomic::Ordering::Release);
}

/// Returns `true` when reduced-motion is active via [`set_reduced_motion_override`] or `DRAKI_REDUCE_MOTION`.
pub fn is_reduced_motion_enabled() -> bool {
    match REDUCED_MOTION_OVERRIDE.load(std::sync::atomic::Ordering::Acquire) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    static ENV_REDUCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENV_REDUCED.get_or_init(|| {
        std::env::var("DRAKI_REDUCE_MOTION")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
    })
}

#[inline]
fn resolve_effective_config(config: MotionConfig) -> (MotionConfig, bool) {
    if is_reduced_motion_enabled() && config.repeat >= 0 {
        return (
            MotionConfig {
                driver: TransitionDriver::Tween {
                    duration: 0.0,
                    curve: &LINEAR_CURVE,
                },
                delay: 0.0,
                repeat: 0,
                skip_initial_enter: true,
                keyframes: None,
                ..config
            },
            true,
        );
    }
    let instant_zero = config.delay <= 0.0
        && config.repeat == 0
        && matches!(config.driver, TransitionDriver::Tween { duration, .. } if duration <= 0.0);
    (config, instant_zero)
}

#[inline]
fn is_subtree_operable(controller: &MotionController, config: MotionConfig) -> bool {
    if !controller.is_mounted(config) || !controller.is_interactive(config) {
        return false;
    }
    if controller.current_pose().is_collapsed_or_hidden()
        && (!controller.is_animating() || config.animate.is_collapsed_or_hidden())
    {
        return false;
    }
    true
}

/// Backwards-compatible alias for [`MotionPose`].
pub type DrakiMotionPose = MotionPose;
/// Backwards-compatible alias for [`MotionConfig`].
pub type DrakiMotionConfig = MotionConfig;

struct GpuiMotionState {
    controller: MotionController,
    last_tick: Option<Instant>,
    registered_unmount_key: Option<UnmountMotionKey>,
}

impl Drop for GpuiMotionState {
    fn drop(&mut self) {
        if let Some(key) = self.registered_unmount_key.take() {
            let _ = ACTIVE_UNMOUNT_MOTIONS.try_with(|store| {
                if let Ok(mut store) = store.try_borrow_mut() {
                    let _ = store.remove(&key);
                }
            });
        }
    }
}

impl GpuiMotionState {
    fn new(raw_config: MotionConfig, active_when: bool) -> Self {
        let (config, instant) = resolve_effective_config(raw_config);
        let mut controller = MotionController::new(config, active_when);
        if instant
            && !draki_runtime::anim_debug::is_anim_paused()
            && draki_runtime::anim_debug::anim_scrub_secs().is_none()
        {
            let _ = controller.tick(config, f32::INFINITY);
        }
        Self {
            controller,
            last_tick: None,
            registered_unmount_key: None,
        }
    }

    fn tick(&mut self, raw_config: MotionConfig, now: Instant) -> bool {
        let (config, instant) = resolve_effective_config(raw_config);
        let dt = if instant {
            f32::INFINITY
        } else {
            self.last_tick
                .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                .unwrap_or(0.0)
        };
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
    flex_grow: Option<f32>,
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
            flex_grow: None,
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

    /// Propagates main-axis flex grow sizing (`flex_grow(grow).flex_basis(px(0.0))`) when the
    /// wrapped child specifies `flex` and the parent main axis is not animated.
    pub fn flex_grow(mut self, grow: f32) -> Self {
        self.flex_grow = Some(grow);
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
        let raw_config = self.config;
        let (eff_cfg, _) = resolve_effective_config(raw_config);
        let active_when = self.active_when;
        let now = Instant::now();

        let state_rc = if let Some(gid) = global_id {
            window.with_element_state(gid, |prev: Option<Rc<RefCell<GpuiMotionState>>>, _win| {
                let rc = prev.unwrap_or_else(|| {
                    Rc::new(RefCell::new(GpuiMotionState::new(raw_config, active_when)))
                });
                (Rc::clone(&rc), rc)
            })
        } else {
            Rc::new(RefCell::new(GpuiMotionState::new(raw_config, active_when)))
        };

        let (pose, flip, mounted, interactive, still_running, unmount_transition) = {
            let mut st = state_rc.borrow_mut();
            let when_changed = st.controller.set_active_when(eff_cfg, active_when);
            st.prepare_retarget(when_changed, now);
            let running = st.tick(raw_config, now);
            let mounted = st.controller.is_mounted(eff_cfg);
            let window_id = window.window_handle().window_id();
            let unmount_transition = if eff_cfg.unmount_on_exit {
                if mounted {
                    let needs_register = st
                        .registered_unmount_key
                        .as_ref()
                        .is_none_or(|(wid, eid)| *wid != window_id || eid != &self.id);
                    if needs_register {
                        let next_key = (window_id, self.id.clone());
                        let prev_key = st.registered_unmount_key.replace(next_key.clone());
                        Some((prev_key, Some(next_key)))
                    } else {
                        None
                    }
                } else {
                    st.registered_unmount_key
                        .take()
                        .map(|prev_key| (Some(prev_key), None))
                }
            } else {
                st.registered_unmount_key
                    .take()
                    .map(|prev_key| (Some(prev_key), None))
            };
            (
                st.controller.current_pose(),
                st.controller.layout_delta(),
                mounted,
                is_subtree_operable(&st.controller, eff_cfg),
                running || st.controller.is_animating(),
                unmount_transition,
            )
        };

        let mut just_unmounted = false;
        if let Some((prev_key, next_key)) = unmount_transition {
            ACTIVE_UNMOUNT_MOTIONS.with(|store| {
                let mut store = store.borrow_mut();
                if let Some(prev) = prev_key {
                    let removed = store.remove(&prev);
                    if next_key.is_none() {
                        just_unmounted = removed;
                    }
                }
                if let Some(next) = next_key {
                    store.insert(next);
                }
            });
        }

        if still_running || just_unmounted {
            window.request_animation_frame();
        }

        let mut wrapper = if !mounted {
            div()
                .w(px(0.0))
                .h(px(0.0))
                .flex_shrink_0()
                .into_any_element()
        } else {
            let mut box_el = div().flex().flex_col();
            if eff_cfg.should_clip() {
                box_el = box_el.overflow_hidden();
            }
            if let Some(grow) = self.flex_grow {
                box_el = box_el.flex_grow(grow).flex_basis(px(0.0));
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
            if !pose.opacity.is_finite() || pose.opacity < 0.999 {
                let opacity = if pose.opacity.is_finite() {
                    pose.opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                box_el = box_el.opacity(opacity);
            }
            if let Some(child) = self.child.take() {
                box_el = box_el.child(child);
            }
            if !interactive {
                let block_focus: FocusHandle = window
                    .use_keyed_state((self.id.clone(), "motion-exit-focus"), cx, |_, cx| {
                        cx.focus_handle()
                    })
                    .read(cx)
                    .clone();
                if block_focus.within_focused(window, cx) {
                    window.blur(cx);
                }
                box_el = box_el
                    .track_focus(&block_focus.tab_stop(false))
                    .capture_key_down(|_, _, cx| cx.stop_propagation())
                    .capture_key_up(|_, _, cx| cx.stop_propagation());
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

        let (eff_cfg, instant) = resolve_effective_config(self.config);
        if !instant && (eff_cfg.layout || eff_cfg.layout_id.is_some()) {
            let rect = LayoutRect::new(
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            );
            let started = {
                let mut st = layout_state.state_rc.borrow_mut();
                let obs = st.controller.observe_layout(eff_cfg, rect);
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
            let offset = point(px(tx), px(ty));
            window.with_element_offset(offset, |window| {
                layout_state.wrapper.prepaint(window, cx);
                if !layout_state.interactive {
                    let shifted_bounds = Bounds::new(bounds.origin + offset, bounds.size);
                    window.insert_hitbox(shifted_bounds, HitboxBehavior::BlockMouse);
                }
            });
        } else {
            layout_state.wrapper.prepaint(window, cx);
            if !layout_state.interactive {
                window.insert_hitbox(bounds, HitboxBehavior::BlockMouse);
            }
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

        let raw_config = self.config;
        let (eff_cfg, instant) = resolve_effective_config(raw_config);
        if layout_state.interactive
            && (eff_cfg.while_hover.is_some() || eff_cfg.while_tap.is_some())
        {
            let state_move = Rc::clone(&layout_state.state_rc);
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _cx| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                let is_over = bounds.contains(&ev.position);
                let changed = {
                    let mut st = state_move.borrow_mut();
                    let now = Instant::now();
                    let c = st.controller.set_hovered(eff_cfg, is_over);
                    if c && instant {
                        let _ = st.tick(raw_config, now);
                    }
                    st.prepare_retarget(c, now)
                };
                if changed {
                    window.refresh();
                }
            });

            if eff_cfg.while_tap.is_some() {
                let state_down = Rc::clone(&layout_state.state_rc);
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, _cx| {
                    if phase != gpui::DispatchPhase::Bubble || ev.button != MouseButton::Left {
                        return;
                    }
                    if bounds.contains(&ev.position) {
                        let changed = {
                            let mut st = state_down.borrow_mut();
                            let now = Instant::now();
                            let c = st.controller.set_pressed(eff_cfg, true);
                            if c && instant {
                                let _ = st.tick(raw_config, now);
                            }
                            st.prepare_retarget(c, now)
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
                        let now = Instant::now();
                        let c = st.controller.set_pressed(eff_cfg, false);
                        if c && instant {
                            let _ = st.tick(raw_config, now);
                        }
                        st.prepare_retarget(c, now)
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
    use std::time::Duration;

    #[test]
    fn gpui_motion_state_advances_spring_width_interrupts_settles_and_reopens_cleanly() {
        let _guard = crate::test_support::AnimDebugGuard::lock();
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

    #[test]
    fn unmount_on_exit_motion_omits_element_from_parent_flex_gap_when_unmounted() {
        use gpui::{Context, Render, TestAppContext, canvas};

        let _guard = crate::test_support::AnimDebugGuard::lock();
        reset_active_unmount_motions_for_test();

        struct GapProbeApp {
            show: bool,
            second_y: Rc<RefCell<Option<f32>>>,
        }

        impl Render for GapProbeApp {
            fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                let cfg = MotionConfig {
                    initial: MotionPose {
                        opacity: 0.0,
                        height: Some(0.0),
                        ..MotionPose::IDENTITY
                    },
                    animate: MotionPose {
                        opacity: 1.0,
                        height: Some(40.0),
                        ..MotionPose::IDENTITY
                    },
                    exit: Some(MotionPose {
                        opacity: 0.0,
                        height: Some(0.0),
                        ..MotionPose::IDENTITY
                    }),
                    driver: TransitionDriver::Tween {
                        duration: 0.01,
                        curve: &LINEAR_CURVE,
                    },
                    clip: true,
                    unmount_on_exit: true,
                    ..MotionConfig::default()
                };
                let motion_id = ElementId::from("gap-probe-motion");
                let motion_child = if should_mount_unmount_on_exit(&motion_id, self.show, window) {
                    Some(
                        DrakiMotion::new(motion_id, div().w(px(100.0)).h(px(40.0)), cfg, self.show)
                            .into_any_element(),
                    )
                } else {
                    None
                };

                let probe = Rc::clone(&self.second_y);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(div().w(px(100.0)).h(px(20.0)))
                    .children(motion_child)
                    .child(
                        div().w(px(100.0)).h(px(20.0)).child(
                            canvas(
                                move |bounds, _w, _cx| {
                                    *probe.borrow_mut() = Some(f32::from(bounds.origin.y));
                                },
                                |_, _, _, _| {},
                            )
                            .w(px(100.0))
                            .h(px(20.0)),
                        ),
                    )
            }
        }

        let second_y = Rc::new(RefCell::new(None));
        let mut cx = TestAppContext::single();
        let (view, visual_cx) = cx.add_window_view(|_, _| GapProbeApp {
            show: false,
            second_y: Rc::clone(&second_y),
        });
        visual_cx.run_until_parked();

        // Initially unmounted: ONLY one 16px gap between child A (20px) and child B -> y == 36.
        // A phantom 0x0 child would have pushed child B down to 20 + 16 + 0 + 16 = 52!
        let y_initial = second_y.borrow().expect("child B painted");
        assert!(
            (y_initial - 36.0).abs() < 0.5,
            "expected no phantom gap initially (y=36), got {y_initial}"
        );

        // Mount motion: enters to height 40px -> y == 20 + 16 + 40 + 16 = 92.
        visual_cx.update(|_w, app| {
            view.update(app, |this, cx| {
                this.show = true;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(25));
        visual_cx.update(|window, app| {
            window.simulate_next_frame(app);
        });
        visual_cx.run_until_parked();
        let y_mounted = second_y.borrow().expect("child B painted when mounted");
        assert!(
            (y_mounted - 92.0).abs() < 0.5,
            "expected mounted motion height 40 + two 16px gaps (y=92), got {y_mounted}"
        );

        // Trigger exit: plays exit animation, then unmounts cleanly back to y == 36 (no phantom gap).
        visual_cx.update(|_w, app| {
            view.update(app, |this, cx| {
                this.show = false;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(25));
        for _ in 0..3 {
            visual_cx.update(|window, app| {
                window.simulate_next_frame(app);
            });
            visual_cx.run_until_parked();
        }
        let y_after_exit = second_y.borrow().expect("child B painted after exit");
        assert!(
            (y_after_exit - 36.0).abs() < 0.5,
            "expected no phantom gap after exit completes (y=36), got {y_after_exit}"
        );

        reset_active_unmount_motions_for_test();
    }

    #[test]
    fn exiting_motion_blocks_child_pointer_and_keyboard_interaction() {
        use gpui::{
            Context, InputEvent as _, InteractiveElement as _, KeyDownEvent, Modifiers,
            ParentElement as _, Render, StatefulInteractiveElement as _, TestAppContext, div,
            point, px,
        };
        use std::cell::Cell;

        let _guard = crate::test_support::AnimDebugGuard::lock();
        reset_active_unmount_motions_for_test();

        struct ExitInteractionApp {
            show: bool,
            clicks: Rc<Cell<usize>>,
            keys: Rc<Cell<usize>>,
            btn_focus: gpui::FocusHandle,
        }

        impl Render for ExitInteractionApp {
            fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                let clicks = Rc::clone(&self.clicks);
                let keys = Rc::clone(&self.keys);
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
                    unmount_on_exit: true,
                    driver: TransitionDriver::Tween {
                        duration: 0.25,
                        curve: &LINEAR_CURVE,
                    },
                    ..MotionConfig::default()
                };

                let child = div()
                    .id("exit-child-btn")
                    .track_focus(&self.btn_focus)
                    .w(px(120.0))
                    .h(px(40.0))
                    .on_click(move |_, _, _| {
                        clicks.set(clicks.get() + 1);
                    })
                    .on_key_down(move |_, _, _| {
                        keys.set(keys.get() + 1);
                    });

                let motion_id = ElementId::from("exit-block-motion");
                div().w(px(200.0)).h(px(100.0)).children(
                    should_mount_unmount_on_exit(&motion_id, self.show, window).then(|| {
                        DrakiMotion::new(motion_id, child, cfg, self.show).into_any_element()
                    }),
                )
            }
        }

        let clicks = Rc::new(Cell::new(0));
        let keys = Rc::new(Cell::new(0));
        let mut cx = TestAppContext::single();
        let (view, visual_cx) = cx.add_window_view(|_, cx| ExitInteractionApp {
            show: true,
            clicks: Rc::clone(&clicks),
            keys: Rc::clone(&keys),
            btn_focus: cx.focus_handle(),
        });
        visual_cx.run_until_parked();

        // Advance past entrance (`initial` opacity=0 -> `animate` opacity=1) so the child paints its hitbox.
        std::thread::sleep(Duration::from_millis(280));
        visual_cx.update(|window, app| {
            window.simulate_next_frame(app);
        });
        visual_cx.run_until_parked();

        // While entered and interactive, clicking & pressing keys on the child work.
        visual_cx.update(|window, app| {
            window.activate_window();
            let fh = view.read(app).btn_focus.clone();
            window.focus(&fh, app);
        });
        visual_cx.run_until_parked();

        visual_cx.simulate_mouse_move(point(px(60.0), px(20.0)), None, Modifiers::none());
        visual_cx.simulate_mouse_down(
            point(px(60.0), px(20.0)),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.simulate_mouse_up(
            point(px(60.0), px(20.0)),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.update(|window, app| {
            window.dispatch_event(
                KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("a").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                app,
            );
        });
        visual_cx.run_until_parked();
        assert_eq!(clicks.get(), 1);
        assert_eq!(keys.get(), 1);

        // Start exiting: child must still be mounted briefly while animating out,
        // but pointer clicks and keystrokes on the exiting subtree are blocked.
        visual_cx.update(|_, app| {
            view.update(app, |this, cx| {
                this.show = false;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();

        visual_cx.simulate_mouse_move(point(px(60.0), px(20.0)), None, Modifiers::none());
        visual_cx.simulate_mouse_down(
            point(px(60.0), px(20.0)),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.simulate_mouse_up(
            point(px(60.0), px(20.0)),
            gpui::MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.update(|window, app| {
            window.dispatch_event(
                KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("a").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                app,
            );
        });
        visual_cx.run_until_parked();

        assert_eq!(clicks.get(), 1, "exiting motion must block child clicks");
        assert_eq!(keys.get(), 1, "exiting motion must block child key events");

        reset_active_unmount_motions_for_test();
    }

    #[test]
    fn gpui_unmount_motions_are_lru_bounded_and_pruned_on_window_close_and_state_drop() {
        use gpui::{Context, Render, TestAppContext};

        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        reset_active_unmount_motions_for_test();

        struct ClosingMotionView;
        impl Render for ClosingMotionView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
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
                    unmount_on_exit: true,
                    ..MotionConfig::default()
                };
                DrakiMotion::new(
                    "closing-win-motion",
                    div().w(px(20.0)).h(px(20.0)),
                    cfg,
                    true,
                )
            }
        }

        // 1. Opening two windows registers per-window entries; closing one window drops its
        //    GpuiMotionState and automatically prunes ONLY that window's entry!
        let mut cx = TestAppContext::single();
        let win1 = cx.add_window(|_, _| ClosingMotionView);
        let win2 = cx.add_window(|_, _| ClosingMotionView);
        cx.run_until_parked();

        let win1_id = win1.window_id();
        let win2_id = win2.window_id();
        let motion_id = ElementId::Name("closing-win-motion".into());
        ACTIVE_UNMOUNT_MOTIONS.with(|store| {
            assert!(store.borrow().contains(&(win1_id, motion_id.clone())));
            assert!(store.borrow().contains(&(win2_id, motion_id.clone())));
            assert_eq!(store.borrow().len(), 2);
        });

        // Close window 1 -> GpuiMotionState::drop removes win1_id while preserving win2_id!
        win1.update(&mut cx, |_, window, _| window.remove_window())
            .expect("remove win1");
        cx.run_until_parked();
        ACTIVE_UNMOUNT_MOTIONS.with(|store| {
            assert!(!store.borrow().contains(&(win1_id, motion_id.clone())));
            assert!(store.borrow().contains(&(win2_id, motion_id.clone())));
            assert_eq!(store.borrow().len(), 1);
        });

        // Explicit prune_unmount_motions_for_window also removes all entries for a WindowId.
        assert_eq!(prune_unmount_motions_for_window(win2_id), 1);
        ACTIVE_UNMOUNT_MOTIONS.with(|store| assert_eq!(store.borrow().len(), 0));

        // 2. Bounded LRU growth at MAX_ACTIVE_UNMOUNT_MOTIONS (1024).
        ACTIVE_UNMOUNT_MOTIONS.with(|store| {
            let mut store = store.borrow_mut();
            for idx in 0..(MAX_ACTIVE_UNMOUNT_MOTIONS + 16) {
                store.insert((win2_id, ElementId::Integer(idx as u64)));
            }
            assert_eq!(store.len(), MAX_ACTIVE_UNMOUNT_MOTIONS);
            assert!(!store.contains(&(win2_id, ElementId::Integer(0))));
            assert!(store.contains(&(
                win2_id,
                ElementId::Integer(MAX_ACTIVE_UNMOUNT_MOTIONS as u64)
            )));
        });

        reset_active_unmount_motions_for_test();
    }

    struct ReducedMotionResetGuard;

    impl Drop for ReducedMotionResetGuard {
        fn drop(&mut self) {
            set_reduced_motion_override(None);
            reset_active_unmount_motions_for_test();
        }
    }

    #[test]
    fn gpui_reduced_motion_snaps_immediately_and_flex_grow_expands_along_main_axis() {
        use gpui::{Context, Render, TestAppContext, canvas};

        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _rm_guard = ReducedMotionResetGuard;
        reset_active_unmount_motions_for_test();
        set_reduced_motion_override(Some(true));
        assert!(is_reduced_motion_enabled());

        struct FlexAndReducedMotionApp {
            show_toast: bool,
            flex_w: Rc<RefCell<Option<f32>>>,
            second_y: Rc<RefCell<Option<f32>>>,
        }

        impl Render for FlexAndReducedMotionApp {
            fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                let toast_cfg = MotionConfig {
                    initial: MotionPose {
                        opacity: 0.0,
                        height: Some(0.0),
                        ..MotionPose::IDENTITY
                    },
                    animate: MotionPose {
                        opacity: 1.0,
                        height: Some(40.0),
                        ..MotionPose::IDENTITY
                    },
                    exit: Some(MotionPose {
                        opacity: 0.0,
                        height: Some(0.0),
                        ..MotionPose::IDENTITY
                    }),
                    driver: TransitionDriver::Spring(SpringParams::SNAPPY),
                    delay: 0.3,
                    clip: true,
                    unmount_on_exit: true,
                    ..MotionConfig::default()
                };
                let toast_id = ElementId::from("rm-gpui-toast");
                let toast_el = should_mount_unmount_on_exit(&toast_id, self.show_toast, window)
                    .then(|| {
                        DrakiMotion::new(
                            toast_id,
                            div().w(px(100.0)).h(px(40.0)),
                            toast_cfg,
                            self.show_toast,
                        )
                        .into_any_element()
                    });

                let probe_w = Rc::clone(&self.flex_w);
                let flex_motion = DrakiMotion::new(
                    "flex-grow-motion",
                    div().w_full().h(px(20.0)).child(
                        canvas(
                            move |bounds, _w, _cx| {
                                *probe_w.borrow_mut() = Some(f32::from(bounds.size.width));
                            },
                            |_, _, _, _| {},
                        )
                        .w_full()
                        .h(px(20.0)),
                    ),
                    MotionConfig::default(),
                    true,
                )
                .fill_width(true)
                .flex_grow(1.0);

                let probe_y = Rc::clone(&self.second_y);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .w(px(300.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .w(px(300.0))
                            .h(px(20.0))
                            .child(div().w(px(100.0)).h(px(20.0)))
                            .child(flex_motion),
                    )
                    .children(toast_el)
                    .child(
                        div().w(px(100.0)).h(px(20.0)).child(
                            canvas(
                                move |bounds, _w, _cx| {
                                    *probe_y.borrow_mut() = Some(f32::from(bounds.origin.y));
                                },
                                |_, _, _, _| {},
                            )
                            .w(px(100.0))
                            .h(px(20.0)),
                        ),
                    )
            }
        }

        let flex_w = Rc::new(RefCell::new(None));
        let second_y = Rc::new(RefCell::new(None));
        let mut cx = TestAppContext::single();
        let (view, visual_cx) = cx.add_window_view(|_, _| FlexAndReducedMotionApp {
            show_toast: true,
            flex_w: Rc::clone(&flex_w),
            second_y: Rc::clone(&second_y),
        });
        visual_cx.run_until_parked();

        // 1. `.flex_grow(1.0)` inside a 300px row next to a 100px sibling fills the remaining 200px!
        let measured_w = flex_w.borrow().expect("flex motion child painted");
        assert!(
            (measured_w - 200.0).abs() < 0.5,
            "expected flex_grow(1.0) DrakiMotion to occupy 200px, got {measured_w}"
        );

        // 2. Under reduced motion, enter settles on the very first frame (no sleep/extra tick): y == 20 + 16 + 40 + 16 = 92.
        let y_open = second_y.borrow().expect("second row painted while open");
        assert!(
            (y_open - 92.0).abs() < 0.5,
            "expected instant reduced-motion enter height 40 (y=92), got {y_open}"
        );

        // 3. Flipping `show_toast = false` unmounts on the VERY SAME render pass (zero 1-frame phantom gap): y == 36.
        visual_cx.update(|_, app| {
            view.update(app, |this, cx| {
                this.show_toast = false;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();
        let y_closed = second_y
            .borrow()
            .expect("second row painted after instant close");
        assert!(
            (y_closed - 36.0).abs() < 0.5,
            "expected instant reduced-motion unmount with zero phantom gap (y=36), got {y_closed}"
        );

        // 4. Vertical `flex_grow(2.0)` inside a 120px `flex_col` next to a 30px fixed sibling fills 90px:
        let col_flex_h = Rc::new(RefCell::new(None));
        let probe_col_h = Rc::clone(&col_flex_h);
        struct ColFlexProbe(Rc<RefCell<Option<f32>>>);
        impl Render for ColFlexProbe {
            fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                let h_ref = Rc::clone(&self.0);
                div()
                    .flex()
                    .flex_col()
                    .w(px(80.0))
                    .h(px(120.0))
                    .child(div().w_full().h(px(30.0)))
                    .child(
                        DrakiMotion::new(
                            "col-flex-grow-motion",
                            div().w_full().h_full().child(
                                canvas(
                                    move |bounds, _, _| {
                                        *h_ref.borrow_mut() = Some(f32::from(bounds.size.height));
                                    },
                                    |_, _, _, _| {},
                                )
                                .w_full()
                                .h_full(),
                            ),
                            MotionConfig::default(),
                            true,
                        )
                        .fill_width(true)
                        .flex_grow(2.0),
                    )
            }
        }
        let (_col_view, col_cx) = cx.add_window_view(|_, _| ColFlexProbe(probe_col_h));
        col_cx.run_until_parked();
        let measured_h = col_flex_h
            .borrow()
            .expect("column flex_grow motion painted");
        assert!(
            (measured_h - 90.0).abs() < 0.5,
            "expected vertical flex_grow(2.0) DrakiMotion to occupy 90px in 120px column, got {measured_h}"
        );

        // 5. Ambient infinite repeat (`repeat = -1`) is preserved even under reduced motion,
        //    and `anim_debug` pause retains tracked unmount keys when inspecting animations.
        let infinite_cfg = MotionConfig {
            repeat: -1,
            ..MotionConfig::default()
        };
        assert!(!resolve_effective_config(infinite_cfg).1);

        col_cx.update(|window, _| {
            let wid = window.window_handle().window_id();
            let eid = ElementId::from("rm-paused-toast");
            ACTIVE_UNMOUNT_MOTIONS.with(|s| s.borrow_mut().insert((wid, eid.clone())));
            draki_runtime::anim_debug::set_anim_paused(true);
            assert!(
                should_mount_unmount_on_exit(&eid, false, window),
                "paused anim_debug must keep tracked unmount_on_exit element mounted under reduced motion"
            );
            draki_runtime::anim_debug::reset_anim_debug();
            assert!(!should_mount_unmount_on_exit(&eid, false, window));
        });

        reset_active_unmount_motions_for_test();
    }
}
