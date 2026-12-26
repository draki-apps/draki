//! GPUI test recorder bridge: passive input capture, real-time pointer trail & click ripple
//! overlay canvas, keypress HUD pills, and lazy cross-platform window frame capture.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::{self, JoinHandle};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
use web_time::Instant;

use draki_devtools::{
    ClickRipple, DevToolsHub, DevToolsInputEvent, KEY_BADGE_LIFETIME_MS, LivePointerTrailState,
    PointerButton, RIPPLE_LIFETIME_MS, TRAIL_LIFETIME_MS,
};
#[cfg(not(target_arch = "wasm32"))]
use draki_plugin_screenshot::{ScreenshotClient, ScreenshotError, XcapBackend};
#[cfg(target_arch = "wasm32")]
use draki_plugin_screenshot::WebCanvasCaptureBackend;
use draki_plugin_screenshot::{CaptureBackend, WindowCaptureInfo};
use gpui::{
    AnyElement, App, BorderStyle, Bounds, Corners, DispatchPhase, Edges, FontWeight,
    InteractiveElement as _, IntoElement as _, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PathBuilder,
    Pixels, ScrollEvent, SharedString, Styled as _, TextAlign, Window, canvas, div, point,
    prelude::FluentBuilder as _, px, quad, size,
};

use crate::color::{rgb_u8, rgba_f32};

const TRAIL_COLOR: (u8, u8, u8) = (56, 189, 248); // #38bdf8 cyan
const LEFT_RIPPLE_COLOR: (u8, u8, u8) = (56, 189, 248); // #38bdf8 cyan
const RIGHT_RIPPLE_COLOR: (u8, u8, u8) = (245, 158, 11); // #f59e0b amber
const MIDDLE_RIPPLE_COLOR: (u8, u8, u8) = (167, 139, 250); // #a78bfa violet
const OTHER_RIPPLE_COLOR: (u8, u8, u8) = (52, 211, 153); // #34d399 emerald
#[cfg(not(target_arch = "wasm32"))]
const MAX_CONSECUTIVE_CAPTURE_ERRORS: u32 = 5;

/// Maps a GPUI [`MouseButton`] into a [`draki_devtools::PointerButton`].
#[inline]
pub fn map_gpui_mouse_button(button: MouseButton) -> PointerButton {
    match button {
        MouseButton::Left => PointerButton::Left,
        MouseButton::Right => PointerButton::Right,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::Navigate(_) => PointerButton::Other,
    }
}

/// Formats active GPUI keyboard [`Modifiers`] into human-readable HUD labels.
pub fn format_gpui_modifiers(modifiers: &Modifiers) -> Vec<String> {
    let mut out = Vec::with_capacity(5);
    if modifiers.control {
        out.push("Ctrl".to_string());
    }
    if modifiers.alt {
        out.push("Alt".to_string());
    }
    if modifiers.shift {
        out.push("Shift".to_string());
    }
    if modifiers.platform {
        out.push("Cmd".to_string());
    }
    if modifiers.function {
        out.push("Fn".to_string());
    }
    out
}

fn extract_key_label(keystroke: &Keystroke) -> String {
    let key = keystroke.key.trim();
    if !key.is_empty() {
        return key.to_string();
    }
    keystroke
        .key_char
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_default()
}

/// Wraps a GPUI root element with passive mouse/scroll/keyboard capture and, when recording or
/// overlay mode is active, a hitbox-free live pointer trail, click ripple, `REC` badge, and
/// keypress HUD overlay.
///
/// Passive capture never calls `cx.stop_propagation()`, so every interaction reaches the
/// underlying application normally.
pub fn wrap_root_with_recorder(content: AnyElement, hub: Arc<DevToolsHub>) -> AnyElement {
    let key_down_hub = Arc::clone(&hub);
    let key_up_hub = Arc::clone(&hub);
    let canvas_hub = Arc::clone(&hub);

    let overlay_active = hub.is_overlay_enabled() || hub.is_recording();
    let overlay_snapshot = if overlay_active {
        Some(hub.live_pointer_overlay())
    } else {
        None
    };

    let rec_badge = overlay_snapshot
        .as_ref()
        .filter(|state| state.recording)
        .map(|_| render_rec_badge());

    let key_hud = overlay_snapshot
        .as_ref()
        .filter(|state| state.overlay_enabled && !state.recent_keys.is_empty())
        .map(render_key_hud);
    let had_key_hud = key_hud.is_some();

    // Hitbox-free canvas: registers passive Capture-phase mouse/scroll listeners even when idle
    // (1ns AtomicBool check) so toggling Record/Overlay on captures immediately without blocking
    // clicks, popovers, or GPUI Inspector element picking.
    let overlay_canvas = canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            register_passive_mouse_listeners(bounds, Arc::clone(&canvas_hub), window);
            if canvas_hub.is_overlay_enabled() {
                let state = canvas_hub.live_pointer_overlay();
                paint_pointer_overlay(bounds, &state, window, cx);
                if had_key_hud
                    || !state.trail.is_empty()
                    || !state.ripples.is_empty()
                    || !state.recent_keys.is_empty()
                {
                    window.request_animation_frame();
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full();

    div()
        .relative()
        .size_full()
        .capture_key_down(move |ev: &KeyDownEvent, window, _cx| {
            if !key_down_hub.is_recording() && !key_down_hub.is_overlay_enabled() {
                return;
            }
            let key = extract_key_label(&ev.keystroke);
            if !key.is_empty() {
                let mods = format_gpui_modifiers(&ev.keystroke.modifiers);
                key_down_hub.record_key_down(key, mods);
                if key_down_hub.is_overlay_enabled() {
                    window.refresh();
                }
            }
        })
        .capture_key_up(move |ev: &KeyUpEvent, _window, _cx| {
            if !key_up_hub.is_recording() {
                return;
            }
            let key = extract_key_label(&ev.keystroke);
            if !key.is_empty() {
                key_up_hub.record_key_up(key);
            }
        })
        .child(crate::devtools::wrap_frame_bounds_scope(
            content,
            Arc::clone(&hub),
        ))
        .child(overlay_canvas)
        .when_some(rec_badge, |this, badge| this.child(badge))
        .when_some(key_hud, |this, hud| this.child(hud))
        .into_any_element()
}

fn register_passive_mouse_listeners(
    bounds: Bounds<Pixels>,
    hub: Arc<DevToolsHub>,
    window: &mut Window,
) {
    let move_hub = Arc::clone(&hub);
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _cx| {
        if phase != DispatchPhase::Capture
            || (!move_hub.is_recording() && !move_hub.is_overlay_enabled())
            || !bounds.contains(&ev.position)
        {
            return;
        }
        move_hub.record_pointer_move(f32::from(ev.position.x), f32::from(ev.position.y));
        if move_hub.is_overlay_enabled() {
            window.refresh();
        }
    });

    let down_hub = Arc::clone(&hub);
    window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, _cx| {
        if phase != DispatchPhase::Capture
            || (!down_hub.is_recording() && !down_hub.is_overlay_enabled())
            || !bounds.contains(&ev.position)
        {
            return;
        }
        down_hub.record_pointer_down(
            f32::from(ev.position.x),
            f32::from(ev.position.y),
            map_gpui_mouse_button(ev.button),
            None,
        );
        if down_hub.is_overlay_enabled() {
            window.refresh();
        }
    });

    let up_hub = Arc::clone(&hub);
    window.on_mouse_event(move |ev: &MouseUpEvent, phase, _window, _cx| {
        if phase != DispatchPhase::Capture
            || (!up_hub.is_recording() && !up_hub.is_overlay_enabled())
            || !bounds.contains(&ev.position)
        {
            return;
        }
        up_hub.record_pointer_up(
            f32::from(ev.position.x),
            f32::from(ev.position.y),
            map_gpui_mouse_button(ev.button),
        );
    });

    let scroll_hub = hub;
    window.on_mouse_event(move |ev: &ScrollEvent, phase, window, _cx| {
        if phase != DispatchPhase::Capture
            || (!scroll_hub.is_recording() && !scroll_hub.is_overlay_enabled())
            || !bounds.contains(&ev.position)
        {
            return;
        }
        let delta = ev.delta.pixel_delta(window.line_height());
        scroll_hub.record_pointer_scroll(
            f32::from(ev.position.x),
            f32::from(ev.position.y),
            f32::from(delta.x),
            f32::from(delta.y),
        );
    });
}

fn paint_pointer_overlay(
    bounds: Bounds<Pixels>,
    overlay: &LivePointerTrailState,
    window: &mut Window,
    cx: &mut App,
) {
    paint_mouse_trail(overlay, window);
    paint_click_ripples(bounds, &overlay.ripples, window, cx);
    if let Some((x, y)) = overlay.cursor
        && x.is_finite()
        && y.is_finite()
    {
        paint_cursor_ring(x, y, window);
    }
}

fn paint_mouse_trail(overlay: &LivePointerTrailState, window: &mut Window) {
    if overlay.trail.len() < 2 {
        return;
    }

    let (r, g, b) = TRAIL_COLOR;
    for pair in overlay.trail.windows(2) {
        let p0 = pair[0];
        let p1 = pair[1];
        if !p0.x.is_finite() || !p0.y.is_finite() || !p1.x.is_finite() || !p1.y.is_finite() {
            continue;
        }
        let dx = p1.x - p0.x;
        let dy = p1.y - p0.y;
        if dx * dx + dy * dy < 0.25 {
            continue;
        }

        let avg_age = p0.age_ms.saturating_add(p1.age_ms) / 2;
        if avg_age > TRAIL_LIFETIME_MS {
            continue;
        }
        let life = 1.0 - (avg_age as f32 / TRAIL_LIFETIME_MS as f32).clamp(0.0, 1.0);
        let alpha = life * life * 0.85;
        let stroke_width = 1.5 + 2.5 * life;

        let mut builder = PathBuilder::stroke(px(stroke_width));
        builder.move_to(point(px(p0.x), px(p0.y)));
        builder.line_to(point(px(p1.x), px(p1.y)));
        if let Ok(path) = builder.build() {
            window.paint_path(path, rgba_f32(r, g, b, alpha));
        }
    }
}

fn ripple_color(button: PointerButton) -> (u8, u8, u8) {
    match button {
        PointerButton::Left => LEFT_RIPPLE_COLOR,
        PointerButton::Right => RIGHT_RIPPLE_COLOR,
        PointerButton::Middle => MIDDLE_RIPPLE_COLOR,
        PointerButton::Other => OTHER_RIPPLE_COLOR,
    }
}

fn paint_click_ripples(
    bounds: Bounds<Pixels>,
    ripples: &[ClickRipple],
    window: &mut Window,
    cx: &mut App,
) {
    for ripple in ripples {
        if !ripple.x.is_finite() || !ripple.y.is_finite() || ripple.age_ms > RIPPLE_LIFETIME_MS {
            continue;
        }

        let progress = (ripple.age_ms as f32 / RIPPLE_LIFETIME_MS as f32).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - progress).powi(3);
        let (r, g, b) = ripple_color(ripple.button);

        // Outer expanding ring.
        let radius = 6.0 + 26.0 * eased;
        let border_w = (2.6 * (1.0 - 0.35 * progress)).max(1.0);
        let alpha = 0.9 * (1.0 - progress);
        let outer_bounds = Bounds {
            origin: point(px(ripple.x - radius), px(ripple.y - radius)),
            size: size(px(radius * 2.0), px(radius * 2.0)),
        };
        window.paint_quad(quad(
            outer_bounds,
            Corners::all(px(radius)),
            rgba_f32(r, g, b, alpha * 0.14),
            Edges::all(px(border_w)),
            rgba_f32(r, g, b, alpha),
            BorderStyle::Solid,
        ));

        // Inner flash dot.
        let inner_r = (4.5 * (1.0 - 0.55 * progress)).max(1.5);
        let inner_alpha = 0.95 * (1.0 - progress);
        let inner_bounds = Bounds {
            origin: point(px(ripple.x - inner_r), px(ripple.y - inner_r)),
            size: size(px(inner_r * 2.0), px(inner_r * 2.0)),
        };
        window.paint_quad(quad(
            inner_bounds,
            Corners::all(px(inner_r)),
            rgba_f32(r, g, b, inner_alpha),
            Edges::all(px(0.0)),
            rgba_f32(r, g, b, 0.0),
            BorderStyle::Solid,
        ));

        // Small click `#N` indicator badge painted directly on canvas (zero hitboxes).
        let label = format!("#{}", ripple.click_index);
        let mut run = window.text_style().to_run(label.len());
        run.color = rgba_f32(248, 250, 252, alpha);
        let shaped = window
            .text_system()
            .shape_line(SharedString::from(label), px(10.0), &[run], None);
        let badge_w = f32::from(shaped.width) + 8.0;
        let badge_h = 15.0;
        let max_x = (f32::from(bounds.right()) - badge_w - 4.0).max(4.0);
        let badge_x = (ripple.x + 10.0).clamp(4.0, max_x);
        let badge_y = (ripple.y - 18.0).max(4.0);
        window.paint_quad(quad(
            Bounds {
                origin: point(px(badge_x), px(badge_y)),
                size: size(px(badge_w), px(badge_h)),
            },
            Corners::all(px(4.0)),
            rgba_f32(15, 23, 42, alpha * 0.85),
            Edges::all(px(1.0)),
            rgba_f32(r, g, b, alpha * 0.75),
            BorderStyle::Solid,
        ));
        let _ = shaped.paint(
            point(px(badge_x + 4.0), px(badge_y + 1.5)),
            px(12.0),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

fn paint_cursor_ring(x: f32, y: f32, window: &mut Window) {
    let (r, g, b) = TRAIL_COLOR;
    let outer_r = 11.0_f32;
    window.paint_quad(quad(
        Bounds {
            origin: point(px(x - outer_r), px(y - outer_r)),
            size: size(px(outer_r * 2.0), px(outer_r * 2.0)),
        },
        Corners::all(px(outer_r)),
        rgba_f32(r, g, b, 0.10),
        Edges::all(px(1.8)),
        rgba_f32(r, g, b, 0.78),
        BorderStyle::Solid,
    ));

    let dot_r = 3.5_f32;
    window.paint_quad(quad(
        Bounds {
            origin: point(px(x - dot_r), px(y - dot_r)),
            size: size(px(dot_r * 2.0), px(dot_r * 2.0)),
        },
        Corners::all(px(dot_r)),
        rgba_f32(248, 250, 252, 0.96),
        Edges::all(px(1.2)),
        rgba_f32(15, 23, 42, 0.92),
        BorderStyle::Solid,
    ));
}

fn render_rec_badge() -> AnyElement {
    div()
        .absolute()
        .top(px(10.0))
        .right(px(12.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(999.0))
        .bg(rgba_f32(15, 23, 42, 0.84))
        .border_1()
        .border_color(rgba_f32(239, 68, 68, 0.72))
        .child(
            div()
                .w(px(7.0))
                .h(px(7.0))
                .rounded(px(999.0))
                .bg(rgb_u8(239, 68, 68)),
        )
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb_u8(254, 202, 202))
                .child("REC"),
        )
        .into_any_element()
}

fn render_key_hud(overlay: &LivePointerTrailState) -> AnyElement {
    let pills: Vec<AnyElement> = overlay
        .recent_keys
        .iter()
        .filter(|badge| badge.age_ms <= KEY_BADGE_LIFETIME_MS)
        .map(|badge| {
            let life = 1.0 - (badge.age_ms as f32 / KEY_BADGE_LIFETIME_MS as f32).clamp(0.0, 1.0);
            let opacity = (life * 1.4).clamp(0.25, 1.0);
            div()
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(rgba_f32(15, 23, 42, 0.88 * opacity))
                .border_1()
                .border_color(rgba_f32(56, 189, 248, 0.65 * opacity))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba_f32(248, 250, 252, opacity))
                .child(badge.label.clone())
                .into_any_element()
        })
        .collect();

    div()
        .absolute()
        .bottom(px(16.0))
        .left_0()
        .right_0()
        .flex()
        .flex_row()
        .justify_center()
        .gap(px(6.0))
        .children(pills)
        .into_any_element()
}

/// Selects the best target desktop window ID to capture for `expected_title`.
///
/// Priority order (preferring windows with non-zero dimensions within each tier):
/// 1. Exact title match
/// 2. Case-insensitive exact title match
/// 3. Case-insensitive partial title match
/// 4. Case-insensitive `app_name` match
/// 5. First non-zero-dimension window fallback (or first enumerated window)
pub fn select_target_window(windows: &[WindowCaptureInfo], expected_title: &str) -> Option<u32> {
    if windows.is_empty() {
        return None;
    }

    let pick_best = |predicate: &dyn Fn(&WindowCaptureInfo) -> bool| -> Option<u32> {
        windows
            .iter()
            .filter(|w| w.width > 0 && w.height > 0 && predicate(w))
            .map(|w| w.id)
            .next()
            .or_else(|| windows.iter().find(|w| predicate(w)).map(|w| w.id))
    };

    let needle = expected_title.trim();
    if !needle.is_empty() {
        let needle_lower = needle.to_ascii_lowercase();

        if let Some(id) = pick_best(&|w| w.title.trim() == needle) {
            return Some(id);
        }
        if let Some(id) = pick_best(&|w| w.title.trim().eq_ignore_ascii_case(needle)) {
            return Some(id);
        }
        if let Some(id) = pick_best(&|w| {
            let title_lower = w.title.trim().to_ascii_lowercase();
            !title_lower.is_empty() && title_lower.contains(&needle_lower)
        }) {
            return Some(id);
        }
        if let Some(id) = pick_best(&|w| {
            let title_lower = w.title.trim().to_ascii_lowercase();
            title_lower.len() >= 3 && needle_lower.contains(&title_lower)
        }) {
            return Some(id);
        }
        if let Some(id) = pick_best(&|w| {
            let app_lower = w.app_name.trim().to_ascii_lowercase();
            !app_lower.is_empty()
                && (app_lower == needle_lower
                    || app_lower.contains(&needle_lower)
                    || (app_lower.len() >= 3 && needle_lower.contains(&app_lower)))
        }) {
            return Some(id);
        }
    }

    windows
        .iter()
        .find(|w| w.width > 0 && w.height > 0)
        .or_else(|| windows.first())
        .map(|w| w.id)
}

struct StopSignal {
    stopped: AtomicBool,
    lock: Mutex<bool>,
    cvar: Condvar,
}

impl StopSignal {
    #[cfg(not(target_arch = "wasm32"))]
    fn new() -> Self {
        Self {
            stopped: AtomicBool::new(false),
            lock: Mutex::new(false),
            cvar: Condvar::new(),
        }
    }

    fn request_stop(&self) {
        self.stopped.store(true, Ordering::Release);
        let mut guard = self.lock.lock().expect("capturer stop lock poisoned");
        *guard = true;
        self.cvar.notify_all();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn wait_timeout(&self, duration: Duration) -> bool {
        if self.is_stopped() {
            return true;
        }
        let guard = self.lock.lock().expect("capturer stop lock poisoned");
        if *guard {
            return true;
        }
        let (guard, _) = self
            .cvar
            .wait_timeout(guard, duration)
            .expect("capturer stop condvar poisoned");
        *guard || self.is_stopped()
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct CapturerWorker {
    session_id: u64,
    stop_signal: Arc<StopSignal>,
    join_handle: JoinHandle<()>,
}

#[cfg(target_arch = "wasm32")]
struct CapturerWorker {
    session_id: u64,
    stop_signal: Arc<StopSignal>,
}

#[cfg(all(feature = "devtools-capture", any(target_os = "macos", target_os = "windows")))]
struct RawGpuFrame {
    width: u32,
    height: u32,
    scale_factor: f32,
    rgba: Vec<u8>,
}

#[cfg(all(feature = "devtools-capture", any(target_os = "macos", target_os = "windows")))]
struct GpuFrameEncoder {
    tx: Option<std::sync::mpsc::SyncSender<RawGpuFrame>>,
    join_handle: Option<JoinHandle<()>>,
}

#[cfg(all(feature = "devtools-capture", any(target_os = "macos", target_os = "windows")))]
impl GpuFrameEncoder {
    fn new(hub: Arc<DevToolsHub>) -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel::<RawGpuFrame>(2);
        let join_handle = thread::Builder::new()
            .name("draki-gpui-gpu-encoder".to_string())
            .spawn(move || {
                while let Ok(frame) = rx.recv() {
                    if !hub.is_recording() {
                        continue;
                    }
                    if frame.scale_factor.is_finite() && frame.scale_factor > 1.01 {
                        let dst_w = ((frame.width as f32) / frame.scale_factor)
                            .round()
                            .max(1.0) as u32;
                        let dst_h = ((frame.height as f32) / frame.scale_factor)
                            .round()
                            .max(1.0) as u32;
                        if let Ok(scaled) = draki_devtools::downsample_rgba(
                            frame.width,
                            frame.height,
                            &frame.rgba,
                            dst_w,
                            dst_h,
                        ) {
                            hub.record_frame_rgba(dst_w, dst_h, &scaled);
                            continue;
                        }
                    }
                    hub.record_frame_rgba(frame.width, frame.height, &frame.rgba);
                }
            })
            .ok();
        Self {
            tx: Some(tx),
            join_handle,
        }
    }

    fn try_send(&self, frame: RawGpuFrame) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.try_send(frame).is_ok())
    }
}

#[cfg(all(feature = "devtools-capture", any(target_os = "macos", target_os = "windows")))]
impl Drop for GpuFrameEncoder {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

/// Dispatches a synthetic [`DevToolsInputEvent`] to our own GPUI window on macOS via sanctioned
/// in-process AppKit `NSView` delivery (zero Accessibility TCC required, async on main queue to
/// avoid re-entering GPUI's `App`/`Window` borrows).
#[cfg(target_os = "macos")]
pub fn inject_input(window: &Window, event: DevToolsInputEvent) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::AppKit(appkit) = handle.as_raw()
    {
        // SAFETY: `appkit.ns_view` is our own live GPUI NSView on the main thread.
        unsafe {
            draki_devtools::macos_input::dispatch_input_to_ns_view_async(
                appkit.ns_view.as_ptr(),
                event,
            );
        }
    }
}

/// No-op input injector on non-macOS targets (Linux uses X11 xdotool; Windows uses Win32 SendInput).
#[cfg(not(target_os = "macos"))]
pub fn inject_input(_window: &Window, _event: DevToolsInputEvent) {}
/// Lazy, RAII cross-platform background window capturer feeding RGBA frames into [`DevToolsHub`].
///
/// Spawns zero background threads until recording starts, stops cleanly when recording stops, and
/// signals + joins its worker thread automatically on [`Drop`].
pub struct GpuiFrameCapturer {
    hub: Arc<DevToolsHub>,
    backend: Arc<dyn CaptureBackend>,
    target_title: Arc<RwLock<String>>,
    worker: Mutex<Option<CapturerWorker>>,
    use_gpu_capture: bool,
    last_gpu_capture: Mutex<Option<Instant>>,
    #[cfg(all(feature = "devtools-capture", any(target_os = "macos", target_os = "windows")))]
    gpu_encoder: Mutex<Option<GpuFrameEncoder>>,
}

impl GpuiFrameCapturer {
    /// Creates a frame capturer backed by in-process GPU capture (when `devtools-capture` is
    /// enabled on macOS/Windows), native desktop `XcapBackend`, or `WebCanvasCaptureBackend`
    /// on `wasm32`.
    pub fn new(hub: Arc<DevToolsHub>, initial_title: impl Into<String>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let backend: Arc<dyn CaptureBackend> = Arc::new(XcapBackend::new());
        #[cfg(target_arch = "wasm32")]
        let backend: Arc<dyn CaptureBackend> = Arc::new(WebCanvasCaptureBackend::new());
        let mut capturer = Self::with_backend(hub, initial_title, backend);
        capturer.use_gpu_capture = cfg!(all(
            feature = "devtools-capture",
            any(target_os = "macos", target_os = "windows")
        ));
        capturer
    }

    /// Creates a frame capturer with a custom [`CaptureBackend`] (useful for deterministic tests).
    pub fn with_backend(
        hub: Arc<DevToolsHub>,
        initial_title: impl Into<String>,
        backend: Arc<dyn CaptureBackend>,
    ) -> Self {
        Self {
            hub,
            backend,
            target_title: Arc::new(RwLock::new(initial_title.into())),
            worker: Mutex::new(None),
            use_gpu_capture: false,
            last_gpu_capture: Mutex::new(None),
            #[cfg(all(feature = "devtools-capture", any(target_os = "macos", target_os = "windows")))]
            gpu_encoder: Mutex::new(None),
        }
    }

    /// Captures one in-process GPU framebuffer frame from `window` if recording is active and the
    /// configured FPS interval has elapsed. Returns `true` when a frame was queued for encoding.
    #[cfg(all(feature = "devtools-capture", any(target_os = "macos", target_os = "windows")))]
    pub fn capture_window_frame_if_due(&self, window: &Window) -> bool {
        #[cfg(target_os = "macos")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if (self.hub.is_recording() || self.hub.is_overlay_enabled())
                && let Ok(handle) = HasWindowHandle::window_handle(window)
                && let RawWindowHandle::AppKit(appkit) = handle.as_raw()
            {
                // SAFETY: `appkit.ns_view` is our own live GPUI NSView on the main thread.
                unsafe {
                    draki_devtools::macos_input::pump_occluded_frame_async(
                        appkit.ns_view.as_ptr(),
                    );
                }
            }
        }

        if !self.use_gpu_capture || !self.hub.is_recording() {
            if let Ok(mut last) = self.last_gpu_capture.lock() {
                *last = None;
            }
            return false;
        }

        let fps = self.hub.recorder_fps().clamp(1, 60);
        let interval = Duration::from_millis((1000 / u64::from(fps)).max(1));
        let now = Instant::now();
        {
            let mut last = self
                .last_gpu_capture
                .lock()
                .expect("capturer last_gpu_capture lock poisoned");
            if let Some(prev) = *last
                && now.saturating_duration_since(prev) < interval
            {
                return false;
            }
            *last = Some(now);
        }

        let Ok(img) = window.render_to_image() else {
            return false;
        };
        let width = img.width();
        let height = img.height();
        if width == 0 || height == 0 {
            return false;
        }
        let scale_factor = window.scale_factor();
        let frame = RawGpuFrame {
            width,
            height,
            scale_factor,
            rgba: img.into_raw(),
        };

        let mut encoder_guard = self
            .gpu_encoder
            .lock()
            .expect("capturer gpu_encoder lock poisoned");
        let encoder = encoder_guard
            .get_or_insert_with(|| GpuFrameEncoder::new(Arc::clone(&self.hub)));
        encoder.try_send(frame)
    }

    /// No-op when `devtools-capture` is disabled or on platforms using `XcapBackend`.
    #[cfg(not(all(feature = "devtools-capture", any(target_os = "macos", target_os = "windows"))))]
    pub fn capture_window_frame_if_due(&self, _window: &Window) -> bool {
        let _ = &self.last_gpu_capture;
        false
    }

    /// Updates the target window title matched when enumerating desktop windows.
    pub fn set_window_title(&self, title: &str) {
        let mut guard = self
            .target_title
            .write()
            .expect("capturer target_title lock poisoned");
        if guard.as_str() != title {
            guard.clear();
            guard.push_str(title);
        }
    }

    /// Returns the currently configured target window title.
    pub fn window_title(&self) -> String {
        self.target_title
            .read()
            .expect("capturer target_title lock poisoned")
            .clone()
    }

    /// Synchronizes the background capture worker with `hub.is_recording()` and its active
    /// `recording_session_id()`.
    ///
    /// Lazily spawns one worker per recording session, avoids respawning within the same session
    /// if a worker bailed out (e.g., permission denied), and replaces stale workers cleanly when
    /// recording stops and restarts between sync ticks.
    pub fn sync(&self) {
        if self.use_gpu_capture {
            if !self.hub.is_recording() {
                self.stop();
            }
            return;
        }
        if !self.hub.is_recording() {
            self.stop();
            return;
        }

        let session_id = self.hub.recording_session_id();
        let stale_worker = {
            let mut guard = self.worker.lock().expect("capturer worker lock poisoned");
            match guard.as_ref() {
                Some(worker) if worker.session_id == session_id => return,
                Some(_) => guard.take(),
                None => None,
            }
        };

        if let Some(worker) = stale_worker {
            worker.stop_signal.request_stop();
            #[cfg(not(target_arch = "wasm32"))]
            let _ = worker.join_handle.join();
        }

        if !self.hub.is_recording() || self.hub.recording_session_id() != session_id {
            return;
        }

        let mut guard = self.worker.lock().expect("capturer worker lock poisoned");
        if guard.is_none() {
            *guard = self.spawn_worker(session_id);
        }
    }

    /// Stops and joins the background capture worker if one was spawned.
    pub fn stop(&self) {
        let worker = {
            let mut guard = self.worker.lock().expect("capturer worker lock poisoned");
            guard.take()
        };
        if let Some(worker) = worker {
            worker.stop_signal.request_stop();
            #[cfg(not(target_arch = "wasm32"))]
            let _ = worker.join_handle.join();
        }
        #[cfg(all(feature = "devtools-capture", any(target_os = "macos", target_os = "windows")))]
        {
            let encoder = {
                let mut guard = self
                    .gpu_encoder
                    .lock()
                    .expect("capturer gpu_encoder lock poisoned");
                guard.take()
            };
            drop(encoder);
        }
    }

    /// Returns `true` when a capture worker thread has been spawned for the current session.
    pub fn has_worker(&self) -> bool {
        self.worker
            .lock()
            .expect("capturer worker lock poisoned")
            .is_some()
    }

    /// Returns `true` when a capture worker thread is actively running.
    pub fn is_worker_running(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.worker
                .lock()
                .expect("capturer worker lock poisoned")
                .as_ref()
                .is_some_and(|worker| !worker.join_handle.is_finished())
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn spawn_worker(&self, session_id: u64) -> Option<CapturerWorker> {
        let stop_signal = Arc::new(StopSignal::new());
        let worker_stop = Arc::clone(&stop_signal);
        let hub = Arc::clone(&self.hub);
        let backend = Arc::clone(&self.backend);
        let target_title = Arc::clone(&self.target_title);

        let join_handle = thread::Builder::new()
            .name("draki-gpui-frame-capturer".to_string())
            .spawn(move || {
                run_capture_loop(hub, backend, target_title, session_id, worker_stop);
            })
            .ok()?;

        Some(CapturerWorker {
            session_id,
            stop_signal,
            join_handle,
        })
    }

    #[cfg(target_arch = "wasm32")]
    fn spawn_worker(&self, _session_id: u64) -> Option<CapturerWorker> {
        let _ = (&self.backend, &self.target_title);
        None
    }
}

impl Drop for GpuiFrameCapturer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run_capture_loop(
    hub: Arc<DevToolsHub>,
    backend: Arc<dyn CaptureBackend>,
    target_title: Arc<RwLock<String>>,
    session_id: u64,
    stop_signal: Arc<StopSignal>,
) {
    let client = ScreenshotClient::new(backend);
    if !client.has_screen_permission() {
        return;
    }

    let mut consecutive_errors: u32 = 0;

    while !stop_signal.is_stopped()
        && hub.is_recording()
        && hub.recording_session_id() == session_id
    {
        let expected_title = target_title
            .read()
            .expect("capturer target_title lock poisoned")
            .clone();

        let capture_result = match client.list_windows() {
            Ok(windows) => match select_target_window(&windows, &expected_title) {
                Some(window_id) => client.capture_window_by_id(window_id),
                None => client.capture_primary(),
            },
            Err(err) => Err(err),
        };

        match capture_result {
            Ok(img) => {
                consecutive_errors = 0;
                hub.record_frame_rgba(img.width, img.height, &img.rgba);
            }
            Err(ScreenshotError::PermissionDenied | ScreenshotError::NoMonitors) => {
                break;
            }
            Err(_) => {
                consecutive_errors = consecutive_errors.saturating_add(1);
                if consecutive_errors >= MAX_CONSECUTIVE_CAPTURE_ERRORS {
                    break;
                }
            }
        }

        let fps = hub.recorder_fps().clamp(1, 60);
        let interval = Duration::from_millis((1000 / u64::from(fps)).max(1));
        if stop_signal.wait_timeout(interval) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_devtools::RecorderConfig;
    use draki_plugin_screenshot::{CapturedImage, MonitorInfo};
    use gpui::NavigationDirection;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{self, SyncSender};

    struct MockCaptureBackend {
        permission_granted: bool,
        windows: Vec<WindowCaptureInfo>,
        frame: Option<CapturedImage>,
        capture_calls: Arc<AtomicUsize>,
        permission_checks: Arc<AtomicUsize>,
        on_capture: Option<Mutex<SyncSender<()>>>,
        on_permission_check: Option<Mutex<SyncSender<()>>>,
    }

    impl CaptureBackend for MockCaptureBackend {
        fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
            Ok(Vec::new())
        }

        fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
            Err(ScreenshotError::MonitorNotFound { id: monitor_id })
        }

        fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
            Ok(self.windows.clone())
        }

        fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
            self.capture_calls.fetch_add(1, Ordering::SeqCst);
            if let Some(tx) = &self.on_capture {
                let _ = tx.lock().expect("on_capture lock poisoned").try_send(());
            }
            if !self.permission_granted {
                return Err(ScreenshotError::PermissionDenied);
            }
            if self.windows.iter().any(|w| w.id == window_id) {
                self.frame
                    .clone()
                    .ok_or(ScreenshotError::WindowNotFound { id: window_id })
            } else {
                Err(ScreenshotError::WindowNotFound { id: window_id })
            }
        }

        fn has_screen_permission(&self) -> bool {
            self.permission_checks.fetch_add(1, Ordering::SeqCst);
            if let Some(tx) = &self.on_permission_check {
                let _ = tx
                    .lock()
                    .expect("on_permission_check lock poisoned")
                    .try_send(());
            }
            self.permission_granted
        }
    }

    fn sample_rgba_frame(width: u32, height: u32) -> CapturedImage {
        let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for _ in 0..(width * height) {
            rgba.extend_from_slice(&[56, 189, 248, 255]);
        }
        CapturedImage::new(width, height, rgba).expect("valid RGBA image")
    }

    #[test]
    fn maps_gpui_mouse_buttons_and_formats_modifiers() {
        assert_eq!(map_gpui_mouse_button(MouseButton::Left), PointerButton::Left);
        assert_eq!(
            map_gpui_mouse_button(MouseButton::Right),
            PointerButton::Right
        );
        assert_eq!(
            map_gpui_mouse_button(MouseButton::Middle),
            PointerButton::Middle
        );
        assert_eq!(
            map_gpui_mouse_button(MouseButton::Navigate(NavigationDirection::Back)),
            PointerButton::Other
        );
        assert_eq!(
            map_gpui_mouse_button(MouseButton::Navigate(NavigationDirection::Forward)),
            PointerButton::Other
        );

        assert!(format_gpui_modifiers(&Modifiers::none()).is_empty());
        assert_eq!(
            format_gpui_modifiers(&Modifiers {
                control: true,
                alt: false,
                shift: true,
                platform: true,
                function: false,
            }),
            vec!["Ctrl", "Shift", "Cmd"]
        );
        assert_eq!(
            format_gpui_modifiers(&Modifiers {
                control: true,
                alt: true,
                shift: true,
                platform: true,
                function: true,
            }),
            vec!["Ctrl", "Alt", "Shift", "Cmd", "Fn"]
        );
    }

    #[test]
    fn select_target_window_handles_exact_case_insensitive_partial_app_empty_and_fallback() {
        assert_eq!(select_target_window(&[], "Draki Studio"), None);

        let windows = vec![
            WindowCaptureInfo {
                id: 1,
                title: "Ghost".to_string(),
                app_name: "System".to_string(),
                width: 0,
                height: 0,
            },
            WindowCaptureInfo {
                id: 10,
                title: "Draki Studio - Settings".to_string(),
                app_name: "draki-studio".to_string(),
                width: 800,
                height: 600,
            },
            WindowCaptureInfo {
                id: 20,
                title: "Draki Studio".to_string(),
                app_name: "draki-studio".to_string(),
                width: 1280,
                height: 820,
            },
            WindowCaptureInfo {
                id: 30,
                title: "Browser".to_string(),
                app_name: "Firefox".to_string(),
                width: 1024,
                height: 768,
            },
        ];

        // Exact title wins over partial title.
        assert_eq!(select_target_window(&windows, "Draki Studio"), Some(20));

        // Case-insensitive exact title match.
        assert_eq!(select_target_window(&windows, "draki studio"), Some(20));

        // Partial title match.
        assert_eq!(select_target_window(&windows, "Settings"), Some(10));

        // App name fallback when title differs.
        assert_eq!(select_target_window(&windows, "firefox"), Some(30));

        // Unmatched title falls back to first non-zero-dimension window (skipping 0x0 Ghost).
        assert_eq!(select_target_window(&windows, "Nonexistent Window"), Some(10));

        // Blank title falls back to first non-zero-dimension window.
        assert_eq!(select_target_window(&windows, "   "), Some(10));

        // All zero-dimension windows still fall back to the first entry.
        let zero_only = vec![WindowCaptureInfo {
            id: 99,
            title: "Tiny".to_string(),
            app_name: "Test".to_string(),
            width: 0,
            height: 0,
        }];
        assert_eq!(select_target_window(&zero_only, "Other"), Some(99));
    }

    #[test]
    fn frame_capturer_spawns_lazily_records_frames_and_stops_cleanly_on_stop_and_drop() {
        let hub = DevToolsHub::new("gpui", "Capture Test", "{}");
        let calls = Arc::new(AtomicUsize::new(0));
        let permission_checks = Arc::new(AtomicUsize::new(0));
        let (capture_tx, capture_rx) = mpsc::sync_channel::<()>(16);
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: true,
            windows: vec![WindowCaptureInfo {
                id: 42,
                title: "Capture Test".to_string(),
                app_name: "Draki".to_string(),
                width: 8,
                height: 6,
            }],
            frame: Some(sample_rgba_frame(8, 6)),
            capture_calls: Arc::clone(&calls),
            permission_checks: Arc::clone(&permission_checks),
            on_capture: Some(Mutex::new(capture_tx)),
            on_permission_check: None,
        });
        let backend_weak = Arc::downgrade(&backend);

        let capturer = GpuiFrameCapturer::with_backend(Arc::clone(&hub), "Initial", backend);
        // Must not spawn any thread before recording begins.
        capturer.sync();
        assert!(!capturer.has_worker());
        assert!(!capturer.is_worker_running());
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        capturer.set_window_title("Capture Test");
        assert_eq!(capturer.window_title(), "Capture Test");

        hub.start_recording(RecorderConfig {
            fps: 60,
            show_overlay: true,
            ..RecorderConfig::default()
        });
        capturer.sync();
        assert!(capturer.has_worker());

        // Wait deterministically for 2 ticks so tick 1's frame push is guaranteed complete.
        capture_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("first capture tick");
        capture_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("second capture tick");
        assert!(
            hub.recorder_status().frame_count >= 1,
            "expected capturer worker to record at least one frame"
        );
        assert!(calls.load(Ordering::SeqCst) >= 2);

        // Stopping recording returns recorded frames with expected dimensions; sync tears down worker.
        let bundle = hub.stop_recording();
        assert!(!bundle.frames.is_empty());
        assert_eq!((bundle.frames[0].width, bundle.frames[0].height), (8, 6));
        capturer.sync();
        assert!(!capturer.has_worker());
        assert!(!capturer.is_worker_running());

        while capture_rx.try_recv().is_ok() {}

        // Restarting, awaiting 1 capture tick, and dropping joins the worker cleanly (no leaked refs).
        hub.start_recording(RecorderConfig {
            fps: 60,
            ..RecorderConfig::default()
        });
        capturer.sync();
        assert!(capturer.has_worker());
        capture_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("restarted capture tick");
        drop(capturer);

        assert!(
            backend_weak.upgrade().is_none(),
            "capture worker must exit and release backend Arc on drop"
        );
    }

    #[test]
    fn frame_capturer_respawns_for_new_session_after_stop_and_start_without_intermediate_sync() {
        let hub = DevToolsHub::new("gpui", "Session Restart", "{}");
        let calls = Arc::new(AtomicUsize::new(0));
        let permission_checks = Arc::new(AtomicUsize::new(0));
        let (capture_tx, capture_rx) = mpsc::sync_channel::<()>(16);
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: true,
            windows: vec![WindowCaptureInfo {
                id: 55,
                title: "Session Restart".to_string(),
                app_name: "Draki".to_string(),
                width: 8,
                height: 6,
            }],
            frame: Some(sample_rgba_frame(8, 6)),
            capture_calls: Arc::clone(&calls),
            permission_checks: Arc::clone(&permission_checks),
            on_capture: Some(Mutex::new(capture_tx)),
            on_permission_check: None,
        });

        let capturer =
            GpuiFrameCapturer::with_backend(Arc::clone(&hub), "Session Restart", backend);
        hub.start_recording(RecorderConfig {
            fps: 60,
            ..RecorderConfig::default()
        });
        let session_1 = hub.recording_session_id();
        capturer.sync();
        capture_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("session 1 first tick");
        capture_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("session 1 second tick");
        assert!(hub.recorder_status().frame_count >= 1);

        // Stop and immediately start a new session WITHOUT calling capturer.sync() in between.
        let _ = hub.stop_recording();
        hub.start_recording(RecorderConfig {
            fps: 60,
            ..RecorderConfig::default()
        });
        let session_2 = hub.recording_session_id();
        assert_ne!(session_1, session_2);

        while capture_rx.try_recv().is_ok() {}

        // Sync detects the new session_id, joins the stale worker, and spawns a fresh worker.
        capturer.sync();
        capture_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("session 2 first tick");
        capture_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("session 2 second tick");

        let bundle = hub.stop_recording();
        assert!(
            !bundle.frames.is_empty(),
            "new recording session must capture frames after stop+start without intermediate sync"
        );
        assert_eq!((bundle.frames[0].width, bundle.frames[0].height), (8, 6));
        capturer.stop();
    }

    #[test]
    fn frame_capturer_bails_out_after_consecutive_capture_failures() {
        let hub = DevToolsHub::new("gpui", "Failing Backend", "{}");
        let calls = Arc::new(AtomicUsize::new(0));
        let permission_checks = Arc::new(AtomicUsize::new(0));
        let (capture_tx, capture_rx) = mpsc::sync_channel::<()>(16);
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: true,
            windows: vec![WindowCaptureInfo {
                id: 9,
                title: "Failing Backend".to_string(),
                app_name: "Draki".to_string(),
                width: 8,
                height: 6,
            }],
            frame: None, // Simulates failing window capture on every attempt.
            capture_calls: Arc::clone(&calls),
            permission_checks: Arc::clone(&permission_checks),
            on_capture: Some(Mutex::new(capture_tx)),
            on_permission_check: None,
        });

        let capturer =
            GpuiFrameCapturer::with_backend(Arc::clone(&hub), "Failing Backend", backend);
        hub.start_recording(RecorderConfig {
            fps: 60,
            ..RecorderConfig::default()
        });
        capturer.sync();

        for idx in 0..MAX_CONSECUTIVE_CAPTURE_ERRORS {
            capture_rx
                .recv_timeout(Duration::from_secs(2))
                .unwrap_or_else(|err| panic!("expected capture attempt #{idx}: {err}"));
        }

        // Same-session sync must not respawn; stop joins the bailed-out worker deterministically.
        capturer.sync();
        capturer.stop();
        assert_eq!(
            calls.load(Ordering::SeqCst),
            MAX_CONSECUTIVE_CAPTURE_ERRORS as usize
        );
        assert_eq!(hub.recorder_status().frame_count, 0);
    }

    #[test]
    fn frame_capturer_exits_gracefully_when_screen_permission_denied() {
        let hub = DevToolsHub::new("gpui", "Permission Test", "{}");
        let calls = Arc::new(AtomicUsize::new(0));
        let permission_checks = Arc::new(AtomicUsize::new(0));
        let (perm_tx, perm_rx) = mpsc::sync_channel::<()>(4);
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: false,
            windows: vec![WindowCaptureInfo {
                id: 7,
                title: "Permission Test".to_string(),
                app_name: "Draki".to_string(),
                width: 8,
                height: 6,
            }],
            frame: Some(sample_rgba_frame(8, 6)),
            capture_calls: Arc::clone(&calls),
            permission_checks: Arc::clone(&permission_checks),
            on_capture: None,
            on_permission_check: Some(Mutex::new(perm_tx)),
        });

        let capturer =
            GpuiFrameCapturer::with_backend(Arc::clone(&hub), "Permission Test", backend);
        hub.start_recording(RecorderConfig::default());
        capturer.sync();

        perm_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("initial permission check");
        assert_eq!(permission_checks.load(Ordering::SeqCst), 1);

        // Repeated sync during the same recording session must not respawn the worker.
        capturer.sync();
        capturer.stop();
        assert_eq!(permission_checks.load(Ordering::SeqCst), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(hub.recorder_status().frame_count, 0);
    }
}
