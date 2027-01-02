//! Thin Iced 0.14 `advanced::Widget` adapter powered by the engine-agnostic
//! [`draki_motion`] physics & animation kernel.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

pub use draki_motion::{
    DecayParams, LINEAR_CURVE, LayoutDelta, LayoutRect, LayoutTracker, MotionConfig,
    MotionController, MotionPhase, MotionPose, MotionVelocity, SharedLayoutRegistry, SpringParams,
    TransitionDriver, evaluate_cubic_bezier, sample_curve, sample_track, spring_from_bounce,
};

const MAX_ACTIVE_UNMOUNT_MOTIONS: usize = 1024;

#[derive(Default)]
struct ActiveUnmountMotionStore {
    counts: HashMap<Arc<str>, usize>,
    order: VecDeque<Arc<str>>,
}

impl ActiveUnmountMotionStore {
    fn contains(&self, key: &str) -> bool {
        self.counts.get(key).is_some_and(|&count| count > 0)
    }

    fn touch(&mut self, key: &Arc<str>) {
        if self.order.back().is_some_and(|existing| existing == key) {
            return;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == key) {
            let existing = self.order.remove(pos).expect("indexed unmount motion key");
            self.order.push_back(existing);
        } else {
            self.order.push_back(Arc::clone(key));
        }
        while self.order.len() > MAX_ACTIVE_UNMOUNT_MOTIONS {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            if &evicted == key {
                self.order.push_back(evicted);
                break;
            }
            self.counts.remove(&evicted);
        }
    }

    fn retain_key(&mut self, key: &str) -> Arc<str> {
        if let Some((existing_arc, count)) = self.counts.get_key_value(key) {
            let shared = Arc::clone(existing_arc);
            let next = count.saturating_add(1);
            if let Some(slot) = self.counts.get_mut(key) {
                *slot = next;
            }
            self.touch(&shared);
            return shared;
        }
        let shared: Arc<str> = Arc::from(key);
        self.counts.insert(Arc::clone(&shared), 1);
        self.touch(&shared);
        shared
    }

    fn retain_arc(&mut self, key: &Arc<str>) {
        if let Some(count) = self.counts.get_mut(key.as_ref()) {
            *count = count.saturating_add(1);
        } else {
            self.counts.insert(Arc::clone(key), 1);
        }
        self.touch(key);
    }

    fn release(&mut self, key: &str) -> bool {
        let should_remove = match self.counts.get_mut(key) {
            Some(count) if *count > 1 => {
                *count -= 1;
                false
            }
            Some(_) => true,
            None => return false,
        };
        if should_remove {
            self.counts.remove(key);
            self.order.retain(|existing| existing.as_ref() != key);
        }
        true
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.counts.clear();
        self.order.clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.counts.len()
    }
}

thread_local! {
    static ACTIVE_UNMOUNT_MOTIONS: RefCell<ActiveUnmountMotionStore> =
        RefCell::new(ActiveUnmountMotionStore::default());
}

/// RAII per-tree unmount registration stored inside [`DrakiMotionState`].
///
/// Automatically releases its refcount in [`ACTIVE_UNMOUNT_MOTIONS`] when the widget finishes
/// exiting, when a parent route unmounts mid-exit, or when an Iced window closes and drops its
/// `widget::Tree`.
#[derive(Debug, Default)]
struct UnmountRegistration(Option<Arc<str>>);

impl Clone for UnmountRegistration {
    fn clone(&self) -> Self {
        if let Some(ref key) = self.0 {
            ACTIVE_UNMOUNT_MOTIONS.with(|store| {
                if let Ok(mut store) = store.try_borrow_mut() {
                    store.retain_arc(key);
                }
            });
        }
        Self(self.0.clone())
    }
}

impl Drop for UnmountRegistration {
    fn drop(&mut self) {
        if let Some(key) = self.0.take() {
            let _ = ACTIVE_UNMOUNT_MOTIONS.try_with(|store| {
                if let Ok(mut store) = store.try_borrow_mut() {
                    let _ = store.release(&key);
                }
            });
        }
    }
}

impl UnmountRegistration {
    fn sync(&mut self, key: Option<&str>, mounted: bool) -> bool {
        if mounted {
            match (&self.0, key) {
                (Some(existing), Some(k)) if existing.as_ref() == k => false,
                (None, None) => false,
                _ => {
                    if let Some(prev) = self.0.take() {
                        ACTIVE_UNMOUNT_MOTIONS.with(|store| {
                            let _ = store.borrow_mut().release(&prev);
                        });
                    }
                    if let Some(k) = key {
                        let shared =
                            ACTIVE_UNMOUNT_MOTIONS.with(|store| store.borrow_mut().retain_key(k));
                        self.0 = Some(shared);
                    }
                    false
                }
            }
        } else if let Some(prev) = self.0.take() {
            ACTIVE_UNMOUNT_MOTIONS.with(|store| store.borrow_mut().release(&prev))
        } else {
            false
        }
    }
}

/// Returns `true` when an `unmount_on_exit` [`DrakiMotion`] identified by `key` should be
/// mounted in its parent flex container — either because `active_when` is `true`, or because
/// a previously mounted instance is still playing its exit transition.
pub fn should_mount_unmount_on_exit(key: &str, active_when: bool) -> bool {
    if active_when {
        return true;
    }
    if is_reduced_motion_enabled()
        && !draki_runtime::anim_debug::is_anim_paused()
        && draki_runtime::anim_debug::anim_scrub_secs().is_none()
    {
        return false;
    }
    ACTIVE_UNMOUNT_MOTIONS.with(|store| store.borrow().contains(key))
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

#[derive(Default)]
struct UnfocusChildrenOp {
    unfocused_any: bool,
}

impl iced::advanced::widget::Operation for UnfocusChildrenOp {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn focusable(
        &mut self,
        _id: Option<&iced::advanced::widget::Id>,
        _bounds: iced::Rectangle,
        state: &mut dyn iced::advanced::widget::operation::Focusable,
    ) {
        if state.is_focused() {
            state.unfocus();
            self.unfocused_any = true;
        }
    }
}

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
    pending_retarget: bool,
    unmount_reg: UnmountRegistration,
    may_hold_child_focus: bool,
}

impl DrakiMotionState {
    fn new(raw_config: MotionConfig, active_when: bool) -> Self {
        let (config, instant) = resolve_effective_config(raw_config);
        let mut controller = MotionController::new(config, active_when);
        if instant
            && !draki_runtime::anim_debug::is_anim_paused()
            && draki_runtime::anim_debug::anim_scrub_secs().is_none()
        {
            let _ = controller.tick(config, f32::INFINITY);
        }
        let may_hold_child_focus = is_subtree_operable(&controller, config);
        Self {
            controller,
            last_tick: None,
            pending_retarget: false,
            unmount_reg: UnmountRegistration::default(),
            may_hold_child_focus,
        }
    }

    fn tick(&mut self, raw_config: MotionConfig, now: iced::time::Instant) -> (bool, bool) {
        let (config, instant) = resolve_effective_config(raw_config);
        let prev_pose = self.controller.current_pose();
        let prev_mounted = self.controller.is_mounted(config);

        let dt = if instant {
            f32::INFINITY
        } else {
            self.last_tick
                .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                .unwrap_or(0.0)
        };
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
    unmount_key: Option<Cow<'a, str>>,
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
            unmount_key: None,
        }
    }

    /// Associates a stable key for `unmount_on_exit` flex-gap suppression via
    /// [`should_mount_unmount_on_exit`].
    pub fn with_unmount_key(mut self, key: impl Into<Cow<'a, str>>) -> Self {
        self.unmount_key = Some(key.into());
        self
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
        .map(|w| w.max(0.0).min(max.width))
        .unwrap_or_else(|| cs.width.min(max.width));
    let final_h = pose
        .height
        .map(|h| h.max(0.0).min(max.height))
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
        let (eff_cfg, instant) = resolve_effective_config(self.config);
        let state = tree.state.downcast_mut::<DrakiMotionState>();
        if is_subtree_operable(&state.controller, eff_cfg) {
            state.may_hold_child_focus = true;
        }
        if state.controller.set_active_when(eff_cfg, self.active_when) {
            if instant
                && !draki_runtime::anim_debug::is_anim_paused()
                && draki_runtime::anim_debug::anim_scrub_secs().is_none()
            {
                let _ = state.controller.tick(eff_cfg, f32::INFINITY);
            } else {
                state.pending_retarget = true;
            }
        }
        let mounted = state.controller.is_mounted(eff_cfg);
        if eff_cfg.unmount_on_exit {
            let _ = state.unmount_reg.sync(self.unmount_key.as_deref(), mounted);
        } else {
            let _ = state.unmount_reg.sync(None, false);
        }
        if !mounted {
            if state.may_hold_child_focus {
                state.may_hold_child_focus = false;
                let zero_limits =
                    iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::ZERO);
                let child_node = self.child.as_widget_mut().layout(
                    &mut tree.children[0],
                    renderer,
                    &zero_limits,
                );
                let mut unfocus = UnfocusChildrenOp::default();
                self.child.as_widget_mut().operate(
                    &mut tree.children[0],
                    iced::advanced::Layout::new(&child_node),
                    renderer,
                    &mut unfocus,
                );
            }
            return iced::advanced::layout::Node::new(iced::Size::ZERO);
        }
        if is_subtree_operable(&state.controller, eff_cfg) {
            state.may_hold_child_focus = true;
        }

        let pose = state.controller.current_pose();
        let child_declared = self.child.as_widget().size();

        let mut child_limits = *limits;
        if let Some(w) = pose.width {
            let clamped_w = w.max(0.0);
            if matches!(
                child_declared.width,
                iced::Length::Fill | iced::Length::FillPortion(_)
            ) {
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
        let (eff_cfg, _) = resolve_effective_config(self.config);
        let state = tree.state.downcast_mut::<DrakiMotionState>();
        if !is_subtree_operable(&state.controller, eff_cfg) {
            return;
        }
        let Some(child_layout) = layout.children().next() else {
            return;
        };
        state.may_hold_child_focus = true;
        self.child.as_widget_mut().operate(
            &mut tree.children[0],
            child_layout,
            renderer,
            operation,
        );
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
        let (eff_cfg, instant) = resolve_effective_config(self.config);
        let state = tree.state.downcast_mut::<DrakiMotionState>();
        if is_subtree_operable(&state.controller, eff_cfg) {
            state.may_hold_child_focus = true;
        }
        let bounds = layout.bounds();
        let now = match event {
            iced::Event::Window(iced::window::Event::RedrawRequested(t)) => *t,
            _ => iced::time::Instant::now(),
        };

        if !instant && (eff_cfg.layout || eff_cfg.layout_id.is_some()) {
            let rect = LayoutRect::new(bounds.x, bounds.y, bounds.width, bounds.height);
            if state.controller.observe_layout(eff_cfg, rect) {
                if state.last_tick.is_none() {
                    state.last_tick = Some(now);
                }
                shell.request_redraw();
            }
        }

        let controller_when_changed = state.controller.set_active_when(eff_cfg, self.active_when);
        if controller_when_changed
            && instant
            && !draki_runtime::anim_debug::is_anim_paused()
            && draki_runtime::anim_debug::anim_scrub_secs().is_none()
        {
            let _ = state.controller.tick(eff_cfg, f32::INFINITY);
        }
        let when_changed = controller_when_changed || std::mem::take(&mut state.pending_retarget);
        let (redraw_when, relayout_when) = state.sync_retarget(when_changed, eff_cfg, now);
        if redraw_when || (state.controller.is_animating() && state.last_tick.is_none()) {
            if state.last_tick.is_none() {
                state.last_tick = Some(now);
            }
            shell.request_redraw();
        }
        if relayout_when {
            shell.invalidate_layout();
        }

        match event {
            iced::Event::Window(iced::window::Event::RedrawRequested(redraw_now)) => {
                let (still_running, layout_changed) = state.tick(self.config, *redraw_now);
                let unmounted_now = if eff_cfg.unmount_on_exit {
                    state.unmount_reg.sync(
                        self.unmount_key.as_deref(),
                        state.controller.is_mounted(eff_cfg),
                    )
                } else {
                    state.unmount_reg.sync(None, false)
                };
                if layout_changed || unmounted_now {
                    shell.invalidate_layout();
                }
                if still_running || layout_changed || unmounted_now {
                    shell.request_redraw();
                }
            }
            iced::Event::Mouse(mouse_event) if is_subtree_operable(&state.controller, eff_cfg) => {
                let mut changed = false;
                match mouse_event {
                    iced::mouse::Event::CursorMoved { .. } => {
                        changed = state
                            .controller
                            .set_hovered(eff_cfg, cursor.is_over(bounds));
                    }
                    iced::mouse::Event::CursorLeft => {
                        changed = state.controller.clear_pointer(eff_cfg);
                    }
                    iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)
                        if cursor.is_over(bounds) =>
                    {
                        changed = state.controller.set_pressed(eff_cfg, true);
                    }
                    iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left) => {
                        changed = state.controller.set_pressed(eff_cfg, false);
                    }
                    _ => {}
                }
                if changed
                    && instant
                    && !draki_runtime::anim_debug::is_anim_paused()
                    && draki_runtime::anim_debug::anim_scrub_secs().is_none()
                {
                    let _ = state.controller.tick(eff_cfg, f32::INFINITY);
                }
                let (redraw, relayout) = state.sync_retarget(changed, eff_cfg, now);
                if redraw {
                    shell.request_redraw();
                }
                if relayout {
                    shell.invalidate_layout();
                }
            }
            _ => {}
        }

        let Some(child_layout) = layout.children().next() else {
            return;
        };
        if !state.controller.is_mounted(eff_cfg) {
            if state.may_hold_child_focus {
                state.may_hold_child_focus = false;
                let mut unfocus = UnfocusChildrenOp::default();
                self.child.as_widget_mut().operate(
                    &mut tree.children[0],
                    child_layout,
                    renderer,
                    &mut unfocus,
                );
                if unfocus.unfocused_any {
                    shell.request_redraw();
                }
            }
            return;
        }

        let interactive = is_subtree_operable(&state.controller, eff_cfg);
        if interactive {
            state.may_hold_child_focus = true;
        } else if state.may_hold_child_focus {
            state.may_hold_child_focus = false;
            let mut unfocus = UnfocusChildrenOp::default();
            self.child.as_widget_mut().operate(
                &mut tree.children[0],
                child_layout,
                renderer,
                &mut unfocus,
            );
            if unfocus.unfocused_any {
                shell.request_redraw();
            }
        }
        // Block user input while exiting/hidden, but always forward frame ticks and window
        // lifecycle events to mounted children so nested `<Motion>` animations never stall.
        if !interactive
            && matches!(
                event,
                iced::Event::Mouse(_)
                    | iced::Event::Keyboard(_)
                    | iced::Event::Touch(_)
                    | iced::Event::InputMethod(_)
            )
        {
            return;
        }
        let child_cursor = if interactive {
            cursor
        } else {
            iced::mouse::Cursor::Unavailable
        };

        let pose = state.controller.current_pose();
        let flip = state.controller.layout_delta();
        let clipped_vp = if eff_cfg.should_clip() {
            viewport
                .intersection(&bounds)
                .unwrap_or(iced::Rectangle::with_size(iced::Size::ZERO))
        } else {
            *viewport
        };

        if pose.is_transform_identity() && flip.is_identity() {
            self.child.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                child_cursor,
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
                child_cursor * inv,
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
        let (eff_cfg, _) = resolve_effective_config(self.config);
        let state = tree.state.downcast_ref::<DrakiMotionState>();
        if !is_subtree_operable(&state.controller, eff_cfg) {
            return iced::mouse::Interaction::None;
        }
        let bounds = layout.bounds();
        if eff_cfg.should_clip() && !cursor.is_over(bounds) {
            return iced::mouse::Interaction::None;
        }
        let pose = state.controller.current_pose();
        let flip = state.controller.layout_delta();
        let Some(child_layout) = layout.children().next() else {
            return iced::mouse::Interaction::None;
        };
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
        let (eff_cfg, _) = resolve_effective_config(self.config);
        let state = tree.state.downcast_ref::<DrakiMotionState>();
        if !state.controller.is_mounted(eff_cfg) {
            return;
        }

        let pose = state.controller.current_pose();
        if pose.is_collapsed_or_hidden() {
            return;
        }

        let bounds = layout.bounds();
        let Some(child_layout) = layout.children().next() else {
            return;
        };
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

        if eff_cfg.should_clip() {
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
        let (eff_cfg, _) = resolve_effective_config(self.config);
        let state = tree.state.downcast_ref::<DrakiMotionState>();
        if !is_subtree_operable(&state.controller, eff_cfg) {
            return None;
        }
        let pose = state.controller.current_pose();
        let flip = state.controller.layout_delta();
        let child_layout = layout.children().next()?;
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
        assert!(
            state
                .controller
                .current_pose()
                .approx_eq(MotionPose::transform(50.0, 0.0, 1.0))
        );

        // After repeat = 1 with reverse = true (total_cycles = 2.0 => t >= 2.2s), finishes at initial.
        assert!(state.tick(cfg, t0 + Duration::from_millis(1500)).0);
        assert!(!state.tick(cfg, t0 + Duration::from_millis(2300)).0);
        assert!(state.controller.current_pose().approx_eq(cfg.initial));

        // Hover retargets to while_hover and clears delay; tap takes priority over hover.
        assert!(state.controller.set_hovered(cfg, true));
        state.sync_retarget(true, cfg, t0);
        assert!(state.tick(cfg, t0 + Duration::from_millis(600)).0);
        assert!(!state.tick(cfg, t0 + Duration::from_millis(1100)).0);
        assert!(state.controller.current_pose().approx_eq(hover_pose));

        assert!(state.controller.set_pressed(cfg, true));
        state.sync_retarget(true, cfg, t0);
        assert!(state.tick(cfg, t0 + Duration::from_millis(600)).0);
        assert!(!state.tick(cfg, t0 + Duration::from_millis(1100)).0);
        assert!(state.controller.current_pose().approx_eq(tap_pose));

        // Releasing both returns to base target (`animate` when active_when = true).
        assert!(state.controller.clear_pointer(cfg));
        state.sync_retarget(true, cfg, t0);
        assert!(state.tick(cfg, t0 + Duration::from_millis(600)).0);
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
        assert!(state.tick(cfg, t0 + Duration::from_millis(1000)).0);
        assert!(state.tick(cfg, t0 + Duration::from_millis(2000)).0);
        assert!(state.tick(cfg, t0 + Duration::from_millis(2500)).0);
        assert!(
            state
                .controller
                .current_pose()
                .approx_eq(MotionPose::transform(0.0, 32.0, 1.0))
        );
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
        let limits =
            iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::new(800.0, 600.0));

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

        // Animated dimensions clamp to finite parent limits so narrow windows never overflow.
        let narrow_limits =
            iced::advanced::layout::Limits::new(iced::Size::ZERO, iced::Size::new(100.0, 120.0));
        let inner_wide = iced::advanced::layout::Node::new(iced::Size::new(280.0, 400.0));
        let clamped_animated = wrap_child_layout(
            inner_wide,
            MotionPose {
                width: Some(280.0),
                height: Some(300.0),
                ..MotionPose::IDENTITY
            },
            &narrow_limits,
        );
        assert_eq!(clamped_animated.size(), iced::Size::new(100.0, 120.0));
        assert_eq!(clamped_animated.children().len(), 1);
        assert_eq!(
            clamped_animated.children()[0].size(),
            iced::Size::new(280.0, 400.0)
        );

        // Negative animated dimensions clamp cleanly to zero while preserving child depth.
        let neg_inner = iced::advanced::layout::Node::new(iced::Size::new(48.0, 48.0));
        let clamped_neg = wrap_child_layout(
            neg_inner,
            MotionPose {
                width: Some(-10.0),
                height: Some(-5.0),
                ..MotionPose::IDENTITY
            },
            &limits,
        );
        assert_eq!(clamped_neg.size(), iced::Size::ZERO);
        assert_eq!(clamped_neg.children().len(), 1);
    }

    #[test]
    fn nested_motion_inside_collapsed_visible_collapsible_receives_redraws_and_clicks_while_exiting_blocks_clicks()
     {
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::{Layout, Shell};

        let _guard = crate::test_support::AnimDebugGuard::lock();
        let renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");

        let outer_cfg = MotionConfig {
            initial: MotionPose {
                width: Some(48.0),
                opacity: 1.0,
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                width: Some(224.0),
                opacity: 1.0,
                ..MotionPose::IDENTITY
            },
            exit: Some(MotionPose {
                width: Some(48.0),
                opacity: 1.0,
                ..MotionPose::IDENTITY
            }),
            driver: TransitionDriver::Spring(SpringParams::SIDEBAR),
            clip: true,
            unmount_on_exit: false,
            ..MotionConfig::default()
        };
        let inner_cfg = MotionConfig {
            initial: MotionPose {
                x: -48.0,
                opacity: 0.0,
                ..MotionPose::IDENTITY
            },
            animate: MotionPose::IDENTITY,
            exit: Some(MotionPose {
                x: -48.0,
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

        let make_tree =
            |outer_open: bool, inner_open: bool| -> iced::Element<'static, &'static str> {
                let btn = iced::widget::button(iced::widget::Space::new().width(32).height(32))
                    .on_press("clicked");
                let inner = DrakiMotion::new(btn, inner_cfg, inner_open);
                DrakiMotion::new(inner, outer_cfg, outer_open).into()
            };

        let viewport = iced::Rectangle::with_size(iced::Size::new(400.0, 400.0));
        let limits = iced::advanced::layout::Limits::new(iced::Size::ZERO, viewport.size());
        let mut clipboard = iced::advanced::clipboard::Null;
        let t0 = iced::time::Instant::now();

        // Outer collapsible starts closed (48px visible rail); inner motion starts active (when=true).
        let mut el = make_tree(false, true);
        let mut tree = Tree::new(&el);
        let mut node = el.as_widget_mut().layout(&mut tree, &renderer, &limits);
        assert_eq!(node.bounds().width, 48.0);

        // Redraw ticks must reach the nested motion so it animates from x=-48,opacity=0 to x=0,opacity=1.
        let mut msgs = Vec::new();
        for i in 0..=10 {
            let ev = iced::Event::Window(iced::window::Event::RedrawRequested(
                t0 + Duration::from_millis(i * 16),
            ));
            let mut shell = Shell::new(&mut msgs);
            el.as_widget_mut().update(
                &mut tree,
                &ev,
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard,
                &mut shell,
                &viewport,
            );
            if shell.is_layout_invalid() {
                node = el.as_widget_mut().layout(&mut tree, &renderer, &limits);
            }
        }
        let inner_state = tree.children[0].state.downcast_ref::<DrakiMotionState>();
        assert!(
            inner_state
                .controller
                .current_pose()
                .approx_eq(MotionPose::IDENTITY)
        );

        // Pointer hover & click inside the collapsed 48px visible rail must reach the button.
        let pt = iced::Point::new(16.0, 16.0);
        assert_eq!(
            el.as_widget().mouse_interaction(
                &tree,
                Layout::new(&node),
                iced::mouse::Cursor::Available(pt),
                &viewport,
                &renderer,
            ),
            iced::mouse::Interaction::Pointer
        );
        for ev in [
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
        ] {
            let mut shell = Shell::new(&mut msgs);
            el.as_widget_mut().update(
                &mut tree,
                &ev,
                Layout::new(&node),
                iced::mouse::Cursor::Available(pt),
                &renderer,
                &mut clipboard,
                &mut shell,
                &viewport,
            );
        }
        assert_eq!(msgs, vec!["clicked"]);

        // Now begin exiting the dismissing inner motion: layout() flips `when` and sets `pending_retarget`,
        // so update() must request redraw + relayout, block pointer clicks, AND still advance exit frames.
        msgs.clear();
        let mut el_exit = make_tree(false, false);
        tree.diff(el_exit.as_widget());
        node = el_exit
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);

        // Anchor `t_exit` BEFORE the mouse event so `t_exit <= Instant::now()`, making the first
        // `RedrawRequested(t_exit)` deterministically evaluate `dt = 0.0` and re-anchor `last_tick`.
        let t_exit = iced::time::Instant::now();
        let mut click_shell = Shell::new(&mut msgs);
        for ev in [
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
        ] {
            el_exit.as_widget_mut().update(
                &mut tree,
                &ev,
                Layout::new(&node),
                iced::mouse::Cursor::Available(pt),
                &renderer,
                &mut clipboard,
                &mut click_shell,
                &viewport,
            );
        }
        assert_eq!(
            click_shell.redraw_request(),
            iced::window::RedrawRequest::NextFrame,
            "pending_retarget from layout() must request a redraw"
        );
        assert!(
            click_shell.is_layout_invalid(),
            "pending_retarget from layout() must trigger relayout"
        );
        drop(click_shell);
        assert!(
            msgs.is_empty(),
            "exiting dismissing motion must block clicks"
        );
        assert_eq!(
            el_exit.as_widget().mouse_interaction(
                &tree,
                Layout::new(&node),
                iced::mouse::Cursor::Available(pt),
                &viewport,
                &renderer,
            ),
            iced::mouse::Interaction::None
        );

        // Frame 0 anchors the synthetic clock; 50ms is mid-exit (still mounted); 150ms unmounts.
        for (step_ms, expect_mounted) in [(0, true), (50, true), (150, false)] {
            let ev = iced::Event::Window(iced::window::Event::RedrawRequested(
                t_exit + Duration::from_millis(step_ms),
            ));
            let mut shell = Shell::new(&mut msgs);
            el_exit.as_widget_mut().update(
                &mut tree,
                &ev,
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard,
                &mut shell,
                &viewport,
            );
            let st = tree.children[0].state.downcast_ref::<DrakiMotionState>();
            assert_eq!(
                st.controller.is_mounted(inner_cfg),
                expect_mounted,
                "unexpected mount state at exit t={step_ms}ms"
            );
            if !expect_mounted {
                assert!(shell.is_layout_invalid(), "unmount must invalidate layout");
            }
        }

        // Non-interactive (hidden/non-unmounting) parent must still forward RedrawRequested
        // to mounted nested `<Motion>` children while blocking pointer events & interaction.
        let hidden_parent_cfg = MotionConfig {
            initial: MotionPose {
                opacity: 0.0,
                ..MotionPose::IDENTITY
            },
            animate: MotionPose::IDENTITY,
            driver: TransitionDriver::Tween {
                duration: 0.2,
                curve: &LINEAR_CURVE,
            },
            unmount_on_exit: false,
            ..MotionConfig::default()
        };
        let nested_btn = iced::widget::button(iced::widget::Space::new().width(32).height(32))
            .on_press("blocked");
        let mut hidden_tree_el: iced::Element<'static, &'static str> = DrakiMotion::new(
            DrakiMotion::new(nested_btn, inner_cfg, true),
            hidden_parent_cfg,
            false,
        )
        .into();
        let mut hidden_tree = Tree::new(&hidden_tree_el);
        let hidden_node =
            hidden_tree_el
                .as_widget_mut()
                .layout(&mut hidden_tree, &renderer, &limits);
        assert!(
            !hidden_tree
                .state
                .downcast_ref::<DrakiMotionState>()
                .controller
                .is_interactive(hidden_parent_cfg)
        );

        let mut blocked_msgs = Vec::new();
        for i in 0..=10 {
            let ev = iced::Event::Window(iced::window::Event::RedrawRequested(
                t0 + Duration::from_millis(i * 16),
            ));
            let mut shell = Shell::new(&mut blocked_msgs);
            hidden_tree_el.as_widget_mut().update(
                &mut hidden_tree,
                &ev,
                Layout::new(&hidden_node),
                iced::mouse::Cursor::Available(pt),
                &renderer,
                &mut clipboard,
                &mut shell,
                &viewport,
            );
        }
        assert!(
            hidden_tree.children[0]
                .state
                .downcast_ref::<DrakiMotionState>()
                .controller
                .current_pose()
                .approx_eq(MotionPose::IDENTITY)
        );

        for ev in [
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
        ] {
            let mut shell = Shell::new(&mut blocked_msgs);
            hidden_tree_el.as_widget_mut().update(
                &mut hidden_tree,
                &ev,
                Layout::new(&hidden_node),
                iced::mouse::Cursor::Available(pt),
                &renderer,
                &mut clipboard,
                &mut shell,
                &viewport,
            );
        }
        assert!(blocked_msgs.is_empty());
        assert_eq!(
            hidden_tree_el.as_widget().mouse_interaction(
                &hidden_tree,
                Layout::new(&hidden_node),
                iced::mouse::Cursor::Available(pt),
                &viewport,
                &renderer,
            ),
            iced::mouse::Interaction::None
        );
    }

    #[test]
    fn unmount_on_exit_key_mounts_while_active_or_exiting_and_unmounts_on_finish() {
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::{Layout, Shell};

        let _guard = crate::test_support::AnimDebugGuard::lock();
        reset_active_unmount_motions_for_test();
        let renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");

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
        let key = "page_home_toast_0";
        assert!(!should_mount_unmount_on_exit(key, false));
        assert!(should_mount_unmount_on_exit(key, true));

        let mut el: iced::Element<'static, ()> =
            DrakiMotion::new(iced::widget::Space::new().width(20).height(20), cfg, true)
                .with_unmount_key(key)
                .into();
        let mut tree = Tree::new(&el);
        let limits = iced::advanced::layout::Limits::NONE;
        let node_enter = el.as_widget_mut().layout(&mut tree, &renderer, &limits);
        assert!(should_mount_unmount_on_exit(key, false));

        // Settle entrance animation to opacity=1.0 before dismissing.
        let t0 = iced::time::Instant::now();
        let mut msgs = Vec::new();
        let mut clipboard = iced::advanced::clipboard::Null;
        let viewport = iced::Rectangle::with_size(iced::Size::new(200.0, 200.0));
        for ms in [0u64, 16, 150] {
            let ev = iced::Event::Window(iced::window::Event::RedrawRequested(
                t0 + Duration::from_millis(ms),
            ));
            let mut shell = Shell::new(&mut msgs);
            el.as_widget_mut().update(
                &mut tree,
                &ev,
                Layout::new(&node_enter),
                iced::mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard,
                &mut shell,
                &viewport,
            );
        }

        // Switch to exiting: remains mounted during exit animation.
        let mut exiting_el: iced::Element<'static, ()> =
            DrakiMotion::new(iced::widget::Space::new().width(20).height(20), cfg, false)
                .with_unmount_key(key)
                .into();
        tree.diff(exiting_el.as_widget());
        let node = exiting_el
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        assert!(should_mount_unmount_on_exit(key, false));

        // Advance past exit duration -> unmounts and removes key from active set.
        let t_exit = t0 + Duration::from_millis(200);
        for ms in [0u64, 16, 150] {
            let ev = iced::Event::Window(iced::window::Event::RedrawRequested(
                t_exit + Duration::from_millis(ms),
            ));
            let mut shell = Shell::new(&mut msgs);
            exiting_el.as_widget_mut().update(
                &mut tree,
                &ev,
                Layout::new(&node),
                iced::mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard,
                &mut shell,
                &viewport,
            );
        }
        assert!(!should_mount_unmount_on_exit(key, false));
    }

    #[test]
    fn unmount_motions_isolate_multi_window_trees_clean_up_on_drop_and_bound_growth() {
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;

        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        reset_active_unmount_motions_for_test();

        let renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");
        let limits = iced::advanced::layout::Limits::NONE;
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

        // 1. Multi-window isolation & Drop cleanup:
        //    Window A and Window B both mount the same motion key `"shared-toast"`.
        let shared_key = "shared-toast";
        let mut win_a_el: iced::Element<'_, ()> =
            DrakiMotion::new(iced::widget::Space::new().width(10).height(10), cfg, true)
                .with_unmount_key(shared_key)
                .into();
        let mut win_a_tree = Tree::new(&win_a_el);
        let _ = win_a_el
            .as_widget_mut()
            .layout(&mut win_a_tree, &renderer, &limits);

        let mut win_b_el: iced::Element<'_, ()> =
            DrakiMotion::new(iced::widget::Space::new().width(10).height(10), cfg, true)
                .with_unmount_key(shared_key)
                .into();
        let mut win_b_tree = Tree::new(&win_b_el);
        let _ = win_b_el
            .as_widget_mut()
            .layout(&mut win_b_tree, &renderer, &limits);

        assert!(should_mount_unmount_on_exit(shared_key, false));
        ACTIVE_UNMOUNT_MOTIONS.with(|store| {
            assert_eq!(store.borrow().len(), 1);
            assert_eq!(store.borrow().counts.get(shared_key), Some(&2));
        });

        // Steady-state re-layout of Window A performs zero duplicate insertion.
        let shared_arc_before = ACTIVE_UNMOUNT_MOTIONS.with(|store| {
            store
                .borrow()
                .counts
                .get_key_value(shared_key)
                .map(|(k, _)| Arc::as_ptr(k))
                .expect("shared key registered")
        });
        let _ = win_a_el
            .as_widget_mut()
            .layout(&mut win_a_tree, &renderer, &limits);
        ACTIVE_UNMOUNT_MOTIONS.with(|store| {
            let borrowed = store.borrow();
            let (k, &count) = borrowed
                .counts
                .get_key_value(shared_key)
                .expect("registered");
            assert_eq!(count, 2);
            assert_eq!(Arc::as_ptr(k), shared_arc_before);
        });

        // Closing Window B drops its widget::Tree -> decrements refcount 2 -> 1 without
        // colliding with or unmounting Window A's active motion!
        drop(win_b_tree);
        assert!(
            should_mount_unmount_on_exit(shared_key, false),
            "closing Window B must not unmount Window A's active motion with the same key"
        );

        // Closing Window A drops its widget::Tree -> refcount hits 0 and removes key.
        drop(win_a_tree);
        assert!(!should_mount_unmount_on_exit(shared_key, false));
        ACTIVE_UNMOUNT_MOTIONS.with(|store| assert_eq!(store.borrow().len(), 0));

        // 2. Bounded LRU growth when > MAX_ACTIVE_UNMOUNT_MOTIONS live registrations exist.
        let mut live_regs = Vec::with_capacity(MAX_ACTIVE_UNMOUNT_MOTIONS + 8);
        for idx in 0..(MAX_ACTIVE_UNMOUNT_MOTIONS + 8) {
            let mut reg = UnmountRegistration::default();
            let key = format!("bounded-iced-motion-{idx}");
            assert!(!reg.sync(Some(&key), true));
            live_regs.push(reg);
        }
        ACTIVE_UNMOUNT_MOTIONS.with(|store| {
            assert_eq!(store.borrow().len(), MAX_ACTIVE_UNMOUNT_MOTIONS);
        });
        assert!(!should_mount_unmount_on_exit(
            "bounded-iced-motion-0",
            false
        ));
        assert!(should_mount_unmount_on_exit(
            &format!("bounded-iced-motion-{MAX_ACTIVE_UNMOUNT_MOTIONS}"),
            false,
        ));
        drop(live_regs);
        ACTIVE_UNMOUNT_MOTIONS.with(|store| assert_eq!(store.borrow().len(), 0));
    }

    struct ReducedMotionResetGuard;

    impl Drop for ReducedMotionResetGuard {
        fn drop(&mut self) {
            set_reduced_motion_override(None);
            reset_active_unmount_motions_for_test();
        }
    }

    #[test]
    fn operate_skips_hidden_exiting_and_unmounted_children_and_unfocuses_on_hide() {
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::operation::{self, Operation, Outcome, focusable};
        use iced::advanced::widget::{Id, Tree};
        use iced::advanced::{Layout, Shell};

        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _rm_guard = ReducedMotionResetGuard;
        set_reduced_motion_override(Some(false));

        let renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::DEFAULT_FONT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("headless tiny-skia renderer");

        let count_focusable = |el: &mut iced::Element<'_, String>,
                               tree: &mut Tree,
                               node: &iced::advanced::layout::Node| {
            let mut op = focusable::count();
            el.as_widget_mut().operate(
                tree,
                Layout::new(node),
                &renderer,
                &mut operation::black_box(&mut op),
            );
            match Operation::finish(&op) {
                Outcome::Some(summary) => summary,
                _ => panic!("expected focusable::count outcome"),
            }
        };

        let modal_cfg = MotionConfig {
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
                duration: 0.2,
                curve: &LINEAR_CURVE,
            },
            unmount_on_exit: false,
            ..MotionConfig::default()
        };

        let make_modal = |open: bool| -> iced::Element<'static, String> {
            let input = iced::widget::text_input("Search", "")
                .id(Id::new("modal-input"))
                .on_input(|s| s);
            DrakiMotion::new(input, modal_cfg, open).into()
        };

        let viewport = iced::Rectangle::with_size(iced::Size::new(300.0, 120.0));
        let limits = iced::advanced::layout::Limits::new(iced::Size::ZERO, viewport.size());
        let mut clipboard = iced::advanced::clipboard::Null;

        // 1. Mounted with `when = false` (hidden, non-unmountOnExit): `operate` must skip child!
        let mut closed_el = make_modal(false);
        let mut tree = Tree::new(&closed_el);
        let closed_node = closed_el
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        assert_eq!(
            count_focusable(&mut closed_el, &mut tree, &closed_node).total,
            0
        );

        // 2. Flip `when = true`: even on frame 0 (`Entering` toward visible target), `focus("modal-input")` works!
        let mut open_el = make_modal(true);
        tree.diff(open_el.as_widget());
        let open_node = open_el
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        assert_eq!(
            count_focusable(&mut open_el, &mut tree, &open_node).total,
            1
        );

        let mut focus_op = focusable::focus(Id::new("modal-input"));
        open_el.as_widget_mut().operate(
            &mut tree,
            Layout::new(&open_node),
            &renderer,
            &mut focus_op,
        );
        assert_eq!(
            count_focusable(&mut open_el, &mut tree, &open_node).focused,
            Some(0)
        );

        // Settle entrance animation.
        let t0 = iced::time::Instant::now();
        let mut msgs = Vec::new();
        for ms in [0u64, 250] {
            let mut shell = Shell::new(&mut msgs);
            open_el.as_widget_mut().update(
                &mut tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(
                    t0 + Duration::from_millis(ms),
                )),
                Layout::new(&open_node),
                iced::mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard,
                &mut shell,
                &viewport,
            );
        }

        // 3. Flip `when = false`: `operate` immediately skips child during exit AND `update` unfocuses child!
        let mut closing_el = make_modal(false);
        tree.diff(closing_el.as_widget());
        let closing_node = closing_el
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        assert_eq!(
            count_focusable(&mut closing_el, &mut tree, &closing_node).total,
            0
        );

        let mut shell = Shell::new(&mut msgs);
        closing_el.as_widget_mut().update(
            &mut tree,
            &iced::Event::Window(iced::window::Event::RedrawRequested(
                t0 + Duration::from_millis(300),
            )),
            Layout::new(&closing_node),
            iced::mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard,
            &mut shell,
            &viewport,
        );
        drop(shell);

        // Keyboard input while exiting/hidden must not mutate the child text_input.
        let key_ev = iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Character("x".into()),
            modified_key: iced::keyboard::Key::Character("x".into()),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyX),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::empty(),
            text: Some("x".into()),
            repeat: false,
        });
        let mut key_shell = Shell::new(&mut msgs);
        closing_el.as_widget_mut().update(
            &mut tree,
            &key_ev,
            Layout::new(&closing_node),
            iced::mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard,
            &mut key_shell,
            &viewport,
        );
        drop(key_shell);
        assert!(msgs.is_empty(), "exiting motion must block keyboard input");

        // Reopen without focusing again: internal `text_input` focus was cleared when hidden!
        let mut reopened_el = make_modal(true);
        tree.diff(reopened_el.as_widget());
        let reopened_node = reopened_el
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let reopened_summary = count_focusable(&mut reopened_el, &mut tree, &reopened_node);
        assert_eq!(reopened_summary.total, 1);
        assert_eq!(reopened_summary.focused, None);

        // 4. Also exercise `unmount_on_exit: true` wrapping a `Container` (whose `operate`/`update`
        //    asserts `layout.children().next().is_some()`) both when booting unmounted and through
        //    focused -> instant/animated unmount -> reopen:
        let unmount_cfg = MotionConfig {
            unmount_on_exit: true,
            ..modal_cfg
        };
        let make_unmount_modal = |open: bool| -> iced::Element<'static, String> {
            let input = iced::widget::text_input("Search", "")
                .id(Id::new("unmount-modal-input"))
                .on_input(|s| s);
            DrakiMotion::new(iced::widget::container(input), unmount_cfg, open).into()
        };
        let mut um_boot_closed = make_unmount_modal(false);
        let mut um_boot_tree = Tree::new(&um_boot_closed);
        let um_boot_node =
            um_boot_closed
                .as_widget_mut()
                .layout(&mut um_boot_tree, &renderer, &limits);
        assert_eq!(um_boot_node.size(), iced::Size::ZERO);
        assert_eq!(
            count_focusable(&mut um_boot_closed, &mut um_boot_tree, &um_boot_node).total,
            0
        );
        let mut boot_sh = Shell::new(&mut msgs);
        um_boot_closed.as_widget_mut().update(
            &mut um_boot_tree,
            &iced::Event::Window(iced::window::Event::RedrawRequested(t0)),
            Layout::new(&um_boot_node),
            iced::mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard,
            &mut boot_sh,
            &viewport,
        );
        drop(boot_sh);

        let mut um_open = make_unmount_modal(true);
        let mut um_tree = Tree::new(&um_open);
        let um_open_node = um_open
            .as_widget_mut()
            .layout(&mut um_tree, &renderer, &limits);
        for ms in [0u64, 250] {
            let mut sh = Shell::new(&mut msgs);
            um_open.as_widget_mut().update(
                &mut um_tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(
                    t0 + Duration::from_millis(ms),
                )),
                Layout::new(&um_open_node),
                iced::mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard,
                &mut sh,
                &viewport,
            );
        }
        let mut focus_um = focusable::focus(Id::new("unmount-modal-input"));
        um_open.as_widget_mut().operate(
            &mut um_tree,
            Layout::new(&um_open_node),
            &renderer,
            &mut focus_um,
        );
        assert_eq!(
            count_focusable(&mut um_open, &mut um_tree, &um_open_node).focused,
            Some(0)
        );

        // Animated `unmount_on_exit`: while `Exiting`, `operate` skips child and `update` clears focus,
        // then after exit finishes layout collapses to `Size::ZERO` and reopening starts unfocused.
        let mut um_exiting = make_unmount_modal(false);
        um_tree.diff(um_exiting.as_widget());
        let um_exiting_node = um_exiting
            .as_widget_mut()
            .layout(&mut um_tree, &renderer, &limits);
        assert_eq!(
            count_focusable(&mut um_exiting, &mut um_tree, &um_exiting_node).total,
            0
        );
        for ms in [300u64, 550] {
            let mut sh = Shell::new(&mut msgs);
            um_exiting.as_widget_mut().update(
                &mut um_tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(
                    t0 + Duration::from_millis(ms),
                )),
                Layout::new(&um_exiting_node),
                iced::mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard,
                &mut sh,
                &viewport,
            );
        }
        let um_unmounted_node = um_exiting
            .as_widget_mut()
            .layout(&mut um_tree, &renderer, &limits);
        assert_eq!(um_unmounted_node.size(), iced::Size::ZERO);
        assert_eq!(
            count_focusable(&mut um_exiting, &mut um_tree, &um_unmounted_node).total,
            0
        );

        let mut um_reopen_anim = make_unmount_modal(true);
        um_tree.diff(um_reopen_anim.as_widget());
        let um_reopen_anim_node =
            um_reopen_anim
                .as_widget_mut()
                .layout(&mut um_tree, &renderer, &limits);
        assert_eq!(
            count_focusable(&mut um_reopen_anim, &mut um_tree, &um_reopen_anim_node).focused,
            None
        );
        for ms in [600u64, 850] {
            let mut sh = Shell::new(&mut msgs);
            um_reopen_anim.as_widget_mut().update(
                &mut um_tree,
                &iced::Event::Window(iced::window::Event::RedrawRequested(
                    t0 + Duration::from_millis(ms),
                )),
                Layout::new(&um_reopen_anim_node),
                iced::mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard,
                &mut sh,
                &viewport,
            );
        }
        let mut refocus_um = focusable::focus(Id::new("unmount-modal-input"));
        um_reopen_anim.as_widget_mut().operate(
            &mut um_tree,
            Layout::new(&um_reopen_anim_node),
            &renderer,
            &mut refocus_um,
        );
        assert_eq!(
            count_focusable(&mut um_reopen_anim, &mut um_tree, &um_reopen_anim_node).focused,
            Some(0)
        );

        // Under instant reduced motion, flipping `when = false` unmounts immediately and clears focus.
        set_reduced_motion_override(Some(true));
        let mut um_closed = make_unmount_modal(false);
        um_tree.diff(um_closed.as_widget());
        let um_closed_node = um_closed
            .as_widget_mut()
            .layout(&mut um_tree, &renderer, &limits);
        assert_eq!(um_closed_node.size(), iced::Size::ZERO);
        assert_eq!(
            count_focusable(&mut um_closed, &mut um_tree, &um_closed_node).total,
            0
        );
        let mut sh = Shell::new(&mut msgs);
        um_closed.as_widget_mut().update(
            &mut um_tree,
            &iced::Event::Window(iced::window::Event::RedrawRequested(
                t0 + Duration::from_millis(900),
            )),
            Layout::new(&um_closed_node),
            iced::mouse::Cursor::Unavailable,
            &renderer,
            &mut clipboard,
            &mut sh,
            &viewport,
        );
        drop(sh);
        let mut um_reopen = make_unmount_modal(true);
        um_tree.diff(um_reopen.as_widget());
        let um_reopen_node = um_reopen
            .as_widget_mut()
            .layout(&mut um_tree, &renderer, &limits);
        assert_eq!(
            count_focusable(&mut um_reopen, &mut um_tree, &um_reopen_node).focused,
            None
        );
    }

    #[test]
    fn reduced_motion_override_snaps_finite_transitions_and_fast_unmounts_exit_keys() {
        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _rm_guard = ReducedMotionResetGuard;
        reset_active_unmount_motions_for_test();
        set_reduced_motion_override(Some(true));
        assert!(is_reduced_motion_enabled());

        let cfg = MotionConfig {
            initial: MotionPose {
                opacity: 0.0,
                height: Some(0.0),
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                opacity: 1.0,
                height: Some(64.0),
                ..MotionPose::IDENTITY
            },
            exit: Some(MotionPose {
                opacity: 0.0,
                height: Some(0.0),
                ..MotionPose::IDENTITY
            }),
            driver: TransitionDriver::Spring(SpringParams::SNAPPY),
            delay: 0.25,
            unmount_on_exit: true,
            ..MotionConfig::default()
        };

        let mut st = DrakiMotionState::new(cfg, true);
        assert!(!st.controller.is_animating());
        assert_eq!(st.controller.current_pose().height, Some(64.0));
        assert!(st.controller.is_mounted(cfg));

        let mut reg = UnmountRegistration::default();
        let _ = reg.sync(Some("rm-toast"), true);
        assert!(should_mount_unmount_on_exit("rm-toast", true));
        assert!(
            !should_mount_unmount_on_exit("rm-toast", false),
            "reduced motion must omit inactive unmount_on_exit elements immediately"
        );
        draki_runtime::anim_debug::set_anim_paused(true);
        assert!(
            should_mount_unmount_on_exit("rm-toast", false),
            "paused anim_debug must keep active unmount_on_exit motion mounted even under reduced motion"
        );
        draki_runtime::anim_debug::reset_anim_debug();

        let changed = st
            .controller
            .set_active_when(resolve_effective_config(cfg).0, false);
        assert!(changed);
        let (running, layout_changed) = st.tick(cfg, iced::time::Instant::now());
        assert!(!running);
        assert!(layout_changed);
        assert!(!st.controller.is_mounted(cfg));

        // Ambient infinite repeat (`repeat = -1`) is preserved.
        let infinite_cfg = MotionConfig {
            repeat: -1,
            unmount_on_exit: false,
            ..cfg
        };
        assert!(!resolve_effective_config(infinite_cfg).1);
    }
}
