//! GPUI test recorder bridge: passive input capture, real-time pointer trail & click ripple
//! overlay canvas, keypress HUD pills, and lazy cross-platform window frame capture.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
#[cfg(feature = "devtools-xcap")]
use std::sync::{Condvar, OnceLock};
#[cfg(any(
    all(feature = "devtools-xcap", not(target_arch = "wasm32")),
    all(
        feature = "devtools-capture",
        any(target_os = "macos", target_os = "windows")
    )
))]
use std::thread::{self, JoinHandle};
use std::time::Duration;
use web_time::Instant;

use draki_devtools::{
    ClickRipple, DevToolsHub, DevToolsInputEvent, KEY_BADGE_LIFETIME_MS, LivePointerTrailState,
    PointerButton, RIPPLE_LIFETIME_MS, TRAIL_LIFETIME_MS,
};
#[cfg(feature = "devtools-xcap")]
use draki_plugin_screenshot::CaptureBackend;
#[cfg(all(feature = "devtools-xcap", target_arch = "wasm32"))]
use draki_plugin_screenshot::WebCanvasCaptureBackend;
#[cfg(feature = "devtools-xcap")]
pub use draki_plugin_screenshot::WindowCaptureInfo;
#[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
use draki_plugin_screenshot::{
    CapturedImage, MonitorInfo, ScreenshotClient, ScreenshotError, XcapBackend,
};
use draki_runtime::PRIMARY_WINDOW_LABEL;
use gpui::{
    AnyElement, App, BorderStyle, Bounds, Corners, DispatchPhase, Edges, FontWeight,
    InteractiveElement as _, IntoElement as _, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PathBuilder,
    Pixels, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, SharedString, Styled as _,
    TextAlign, TouchPhase, Window, canvas, div, point, prelude::FluentBuilder as _, px, quad, size,
};

use crate::color::{rgb_u8, rgba_f32};

/// Lightweight window metadata matched by [`select_target_window`] when `devtools-xcap` is disabled.
#[cfg(not(feature = "devtools-xcap"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowCaptureInfo {
    pub id: u32,
    pub title: String,
    pub app_name: String,
    pub width: u32,
    pub height: u32,
}

const TRAIL_COLOR: (u8, u8, u8) = (56, 189, 248); // #38bdf8 cyan
const LEFT_RIPPLE_COLOR: (u8, u8, u8) = (56, 189, 248); // #38bdf8 cyan
const RIGHT_RIPPLE_COLOR: (u8, u8, u8) = (245, 158, 11); // #f59e0b amber
const MIDDLE_RIPPLE_COLOR: (u8, u8, u8) = (167, 139, 250); // #a78bfa violet
const OTHER_RIPPLE_COLOR: (u8, u8, u8) = (52, 211, 153); // #34d399 emerald
#[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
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
    wrap_root_with_recorder_for_window(content, hub, "")
}

/// Wraps `content` with recorder chrome and a per-window live-node frame scope.
///
/// Mounts the 4 Capture-phase mouse/scroll listeners and 2 `capture_key_down/up` listeners ONLY
/// when `hub.is_recording() || hub.is_overlay_enabled()`, so active DevTools inspection incurs
/// zero extra capture listeners per frame when not recording.
pub fn wrap_root_with_recorder_for_window(
    content: AnyElement,
    hub: Arc<DevToolsHub>,
    window_label: &str,
) -> AnyElement {
    let overlay_active = hub.is_overlay_enabled() || hub.is_recording();
    if !overlay_active {
        return crate::devtools::wrap_frame_bounds_scope_for_window(content, hub, window_label);
    }

    let key_down_hub = Arc::clone(&hub);
    let key_up_hub = Arc::clone(&hub);
    let canvas_hub = Arc::clone(&hub);

    let overlay_snapshot = hub.live_pointer_overlay();
    let rec_badge = overlay_snapshot.recording.then(render_rec_badge);
    let key_hud = (overlay_snapshot.overlay_enabled && !overlay_snapshot.recent_keys.is_empty())
        .then(|| render_key_hud(&overlay_snapshot));
    let had_key_hud = key_hud.is_some();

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
        .capture_key_down(move |ev: &KeyDownEvent, window, cx| {
            if !key_down_hub.is_recording() && !key_down_hub.is_overlay_enabled() {
                return;
            }
            let masked = crate::widgets::is_masked_input_focused(window, cx)
                || key_down_hub.is_focused_input_masked();
            key_down_hub.set_focused_input_masked(masked);
            if masked {
                let raw_char = ev.keystroke.key_char.as_deref();
                let key = extract_key_label(&ev.keystroke);
                if key.is_empty() {
                    if raw_char.is_some_and(|s| !s.is_empty()) {
                        key_down_hub.record_key_down(
                            draki_devtools::REDACTED_SECRET_INPUT.to_string(),
                            Vec::new(),
                        );
                        if key_down_hub.is_overlay_enabled() {
                            window.refresh();
                        }
                    }
                    return;
                }
                let mods = format_gpui_modifiers(&ev.keystroke.modifiers);
                if let Some((redacted_key, redacted_mods)) =
                    draki_devtools::redact_masked_key_event(&key, &mods, raw_char)
                {
                    key_down_hub.record_key_down(redacted_key, redacted_mods);
                    if key_down_hub.is_overlay_enabled() {
                        window.refresh();
                    }
                }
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
        .capture_key_up(move |ev: &KeyUpEvent, window, cx| {
            if !key_up_hub.is_recording() {
                return;
            }
            let masked = crate::widgets::is_masked_input_focused(window, cx)
                || key_up_hub.is_focused_input_masked();
            let key = extract_key_label(&ev.keystroke);
            if !key.is_empty() {
                if masked {
                    if let Some(redacted) = draki_devtools::redact_masked_key_up(&key) {
                        key_up_hub.record_key_up(redacted);
                    }
                } else {
                    key_up_hub.record_key_up(key);
                }
            }
        })
        .child(crate::devtools::wrap_frame_bounds_scope_for_window(
            content,
            Arc::clone(&hub),
            window_label,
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
        let shaped =
            window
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
/// 3. Case-insensitive partial title match (window title contains `expected_title`)
/// 4. Case-insensitive `app_name` match
///
/// Returns `None` when `expected_title` is empty or no window matches — never falls back to an
/// unrelated foreign window.
pub fn select_target_window(windows: &[WindowCaptureInfo], expected_title: &str) -> Option<u32> {
    if windows.is_empty() {
        return None;
    }

    let needle = expected_title.trim();
    if needle.is_empty() {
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
        let app_lower = w.app_name.trim().to_ascii_lowercase();
        !app_lower.is_empty() && (app_lower == needle_lower || app_lower.contains(&needle_lower))
    }) {
        return Some(id);
    }

    None
}

/// Selects the best target desktop window ID to capture for `expected_title`, matching an
/// optional native OS window ID (e.g. X11 window ID) first before falling back to title matching.
pub fn select_target_window_with_id(
    windows: &[WindowCaptureInfo],
    native_window_id: Option<u32>,
    expected_title: &str,
) -> Option<u32> {
    if let Some(id) = native_window_id
        && id != 0
        && let Some(found) = windows
            .iter()
            .find(|w| w.id == id && w.width > 0 && w.height > 0)
            .or_else(|| windows.iter().find(|w| w.id == id))
    {
        return Some(found.id);
    }
    select_target_window(windows, expected_title)
}

/// Physical-pixel screen rectangle of a window used for Linux Xvfb monitor-crop fallback.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowCaptureRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Extracts the native X11 window ID (`Xcb` / `Xlib`) from a GPUI window when running on X11.
pub fn extract_native_window_id(window: &Window) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Xcb(xcb) => Some(xcb.window.get()),
        #[allow(clippy::useless_conversion)]
        // `c_ulong` is `u32` on Windows LLP64 and `u64` on 64-bit Unix.
        RawWindowHandle::Xlib(xlib) => u32::try_from(xlib.window).ok().filter(|&id| id != 0),
        _ => None,
    }
}

/// Extracts the window's physical-pixel bounds on desktop displays for monitor-crop fallback.
pub fn extract_window_capture_rect(window: &Window) -> Option<WindowCaptureRect> {
    let bounds = window.bounds();
    let raw_scale = window.scale_factor();
    let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
        raw_scale
    } else {
        1.0
    };
    let width = (f32::from(bounds.size.width) * scale).round();
    let height = (f32::from(bounds.size.height) * scale).round();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let x = (f32::from(bounds.origin.x) * scale).round();
    let y = (f32::from(bounds.origin.y) * scale).round();
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    Some(WindowCaptureRect {
        x: x as i32,
        y: y as i32,
        width: width as u32,
        height: height as u32,
    })
}

/// Crops a captured monitor image to the overlapping physical-pixel bounds of `rect`.
#[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
pub fn crop_monitor_to_window_bounds(
    monitor_img: &CapturedImage,
    monitor: &MonitorInfo,
    rect: WindowCaptureRect,
) -> Option<CapturedImage> {
    if rect.width == 0 || rect.height == 0 || monitor_img.width == 0 || monitor_img.height == 0 {
        return None;
    }
    let img_w = i64::from(monitor_img.width);
    let img_h = i64::from(monitor_img.height);
    let mon_x = i64::from(monitor.x);
    let mon_y = i64::from(monitor.y);
    let rx0 = (i64::from(rect.x) - mon_x).clamp(0, img_w);
    let ry0 = (i64::from(rect.y) - mon_y).clamp(0, img_h);
    let rx1 = (i64::from(rect.x) + i64::from(rect.width) - mon_x).clamp(0, img_w);
    let ry1 = (i64::from(rect.y) + i64::from(rect.height) - mon_y).clamp(0, img_h);
    if rx1 <= rx0 || ry1 <= ry0 {
        return None;
    }
    monitor_img
        .crop(
            rx0 as u32,
            ry0 as u32,
            (rx1 - rx0) as u32,
            (ry1 - ry0) as u32,
        )
        .ok()
}

#[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
fn select_monitor_for_rect(
    monitors: &[MonitorInfo],
    rect: WindowCaptureRect,
) -> Option<&MonitorInfo> {
    if monitors.is_empty() {
        return None;
    }
    let r_left = i64::from(rect.x);
    let r_top = i64::from(rect.y);
    let r_right = r_left + i64::from(rect.width);
    let r_bottom = r_top + i64::from(rect.height);

    let mut best: Option<(i64, &MonitorInfo)> = None;
    for mon in monitors {
        let m_left = i64::from(mon.x);
        let m_top = i64::from(mon.y);
        let m_right = m_left + i64::from(mon.width);
        let m_bottom = m_top + i64::from(mon.height);
        let ox = (r_right.min(m_right) - r_left.max(m_left)).max(0);
        let oy = (r_bottom.min(m_bottom) - r_top.max(m_top)).max(0);
        let area = ox.saturating_mul(oy);
        if area > 0 && best.as_ref().is_none_or(|(best_area, _)| area > *best_area) {
            best = Some((area, mon));
        }
    }
    best.map(|(_, m)| m)
        .or_else(|| monitors.iter().find(|m| m.is_primary))
        .or_else(|| monitors.first())
}

#[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
fn capture_monitor_crop_fallback(
    client: &ScreenshotClient,
    rect: WindowCaptureRect,
) -> Option<CapturedImage> {
    let monitors = client.list_monitors().ok()?;
    let monitor = select_monitor_for_rect(&monitors, rect)?;
    let monitor_img = client.capture_monitor(monitor.id).ok()?;
    crop_monitor_to_window_bounds(&monitor_img, monitor, rect)
}

struct CaptureTargetState {
    label: String,
    title: String,
    native_window_id: Option<u32>,
    bounds: Option<WindowCaptureRect>,
}

#[cfg(feature = "devtools-xcap")]
struct StopSignal {
    stopped: AtomicBool,
    lock: Mutex<bool>,
    cvar: Condvar,
}

#[cfg(feature = "devtools-xcap")]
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
        {
            let mut guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            *guard = true;
        }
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
        let guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if *guard {
            return true;
        }
        let (guard, _) = self
            .cvar
            .wait_timeout(guard, duration)
            .unwrap_or_else(|e| e.into_inner());
        *guard || self.is_stopped()
    }
}

#[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
struct CapturerWorker {
    session_id: u64,
    stop_signal: Arc<StopSignal>,
    join_handle: JoinHandle<()>,
}

#[cfg(all(feature = "devtools-xcap", target_arch = "wasm32"))]
struct CapturerWorker {
    session_id: u64,
    stop_signal: Arc<StopSignal>,
}

#[cfg(feature = "devtools-xcap")]
impl CapturerWorker {
    fn is_finished(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.join_handle.is_finished()
        }
        #[cfg(target_arch = "wasm32")]
        {
            true
        }
    }

    fn stop_and_join(self) {
        self.stop_signal.request_stop();
        #[cfg(not(target_arch = "wasm32"))]
        let _ = self.join_handle.join();
    }
}

#[cfg(feature = "devtools-xcap")]
#[derive(Default)]
struct WorkerSlot {
    active: Option<CapturerWorker>,
    finished_session_id: Option<u64>,
}

#[cfg(all(
    feature = "devtools-capture",
    any(target_os = "macos", target_os = "windows")
))]
struct RawGpuFrame {
    window_label: String,
    width: u32,
    height: u32,
    scale_factor: f32,
    rgba: Vec<u8>,
}

#[cfg(all(
    feature = "devtools-capture",
    any(target_os = "macos", target_os = "windows")
))]
struct GpuFrameEncoder {
    tx: Option<std::sync::mpsc::SyncSender<RawGpuFrame>>,
    join_handle: Option<JoinHandle<()>>,
}

#[cfg(all(
    feature = "devtools-capture",
    any(target_os = "macos", target_os = "windows")
))]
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
                    let (dst_w, dst_h, rgba) = downsample_gpu_rgba(
                        frame.width,
                        frame.height,
                        frame.scale_factor,
                        frame.rgba,
                    );
                    if let Ok(png) = draki_devtools::encode_rgba_to_png(dst_w, dst_h, &rgba) {
                        hub.set_window_screenshot_png(&frame.window_label, png.clone());
                        hub.record_frame_png(dst_w, dst_h, &png);
                    }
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

#[cfg(all(
    feature = "devtools-capture",
    any(target_os = "macos", target_os = "windows")
))]
fn downsample_gpu_rgba(
    width: u32,
    height: u32,
    scale_factor: f32,
    rgba: Vec<u8>,
) -> (u32, u32, Vec<u8>) {
    if scale_factor.is_finite() && scale_factor > 1.01 {
        let dst_w = ((width as f32) / scale_factor).round().max(1.0) as u32;
        let dst_h = ((height as f32) / scale_factor).round().max(1.0) as u32;
        if let Ok(scaled) = draki_devtools::downsample_rgba(width, height, &rgba, dst_w, dst_h) {
            return (dst_w, dst_h, scaled);
        }
    }
    (width, height, rgba)
}

#[cfg(all(
    feature = "devtools-capture",
    any(target_os = "macos", target_os = "windows")
))]
impl Drop for GpuFrameEncoder {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

thread_local! {
    static SYNTHETIC_PRESSED_BUTTON: RefCell<Option<MouseButton>> = const { RefCell::new(None) };
}

/// Maps a [`draki_devtools::PointerButton`] to a GPUI [`MouseButton`].
#[inline]
pub fn map_pointer_button_to_gpui(button: PointerButton) -> MouseButton {
    match button {
        PointerButton::Left | PointerButton::Other => MouseButton::Left,
        PointerButton::Right => MouseButton::Right,
        PointerButton::Middle => MouseButton::Middle,
    }
}

/// Parses modifier names (`"ctrl"`, `"alt"`, `"shift"`, `"cmd"`, `"meta"`, `"platform"`, `"fn"`,
/// `"secondary"`) into GPUI [`Modifiers`].
pub fn parse_gpui_modifiers(modifiers: &[String]) -> Modifiers {
    let mut out = Modifiers::none();
    for raw in modifiers {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => out.control = true,
            "alt" | "opt" | "option" => out.alt = true,
            "shift" => out.shift = true,
            "cmd" | "command" | "meta" | "super" | "win" | "logo" | "platform" => {
                out.platform = true;
            }
            "fn" | "function" => out.function = true,
            "secondary" => {
                if cfg!(target_os = "macos") {
                    out.platform = true;
                } else {
                    out.control = true;
                }
            }
            _ => {}
        }
    }
    out
}

fn is_named_function_key(lower: &str) -> bool {
    lower
        .strip_prefix('f')
        .and_then(|digits| digits.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
}

fn normalize_named_key(lower: &str) -> Option<(&'static str, bool)> {
    match lower {
        "enter" | "return" | "kp_enter" => Some(("enter", false)),
        "escape" | "esc" => Some(("escape", false)),
        "tab" => Some(("tab", false)),
        "backspace" | "back_space" => Some(("backspace", false)),
        "delete" | "del" => Some(("delete", false)),
        "insert" | "ins" => Some(("insert", false)),
        "space" | "spacebar" => Some(("space", true)),
        "up" | "arrowup" | "arrow_up" => Some(("up", false)),
        "down" | "arrowdown" | "arrow_down" => Some(("down", false)),
        "left" | "arrowleft" | "arrow_left" => Some(("left", false)),
        "right" | "arrowright" | "arrow_right" => Some(("right", false)),
        "home" => Some(("home", false)),
        "end" => Some(("end", false)),
        "pageup" | "page_up" | "prior" => Some(("pageup", false)),
        "pagedown" | "page_down" | "next" => Some(("pagedown", false)),
        "shift" => Some(("shift", false)),
        "ctrl" | "control" => Some(("control", false)),
        "alt" | "opt" | "option" => Some(("alt", false)),
        "cmd" | "command" | "meta" | "super" | "win" | "logo" | "platform" => {
            Some(("platform", false))
        }
        "fn" | "function" => Some(("function", false)),
        _ => None,
    }
}

/// Normalizes a DevTools key name, modifier list, and optional typed text into a cross-platform
/// GPUI [`Keystroke`] and a boolean indicating whether character input should be forwarded to the
/// active `EntityInputHandler` if no keybinding stops propagation.
pub fn normalize_gpui_keystroke(
    key: &str,
    modifiers: &[String],
    text: Option<&str>,
) -> Option<(Keystroke, bool)> {
    let mut mods = parse_gpui_modifiers(modifiers);
    let explicit_text = text.filter(|s| !s.is_empty()).map(str::to_string);

    // Handle literal single space before trimming whitespace.
    if key == " " {
        let has_shortcut_mod = mods.control || mods.platform || mods.alt || mods.function;
        let key_char = explicit_text.or_else(|| (!has_shortcut_mod).then(|| " ".to_string()));
        let dispatch_text = key_char.is_some();
        return Some((
            Keystroke {
                modifiers: mods,
                key: "space".to_string(),
                key_char,
            },
            dispatch_text,
        ));
    }

    let trimmed = key.trim();
    if trimmed.is_empty() {
        let text_val = explicit_text?;
        return Some((
            Keystroke {
                modifiers: mods,
                key: String::new(),
                key_char: Some(text_val),
            },
            true,
        ));
    }

    let has_shortcut_mod = mods.control || mods.platform || mods.alt || mods.function;
    let lower = trimmed.to_ascii_lowercase();

    if let Some((canonical, is_space)) = normalize_named_key(&lower) {
        let key_char = if is_space {
            explicit_text.or_else(|| (!has_shortcut_mod).then(|| " ".to_string()))
        } else {
            explicit_text
        };
        let dispatch_text = key_char.is_some();
        return Some((
            Keystroke {
                modifiers: mods,
                key: canonical.to_string(),
                key_char,
            },
            dispatch_text,
        ));
    }

    if is_named_function_key(&lower) {
        let dispatch_text = explicit_text.is_some();
        return Some((
            Keystroke {
                modifiers: mods,
                key: lower,
                key_char: explicit_text,
            },
            dispatch_text,
        ));
    }

    // Single Unicode scalar value (ASCII letter, digit, punctuation, CJK, emoji, etc.).
    let mut chars = trimmed.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        if ch.is_ascii_uppercase() {
            mods.shift = true;
            let key_char = explicit_text.or_else(|| (!has_shortcut_mod).then(|| ch.to_string()));
            let dispatch_text = key_char.is_some();
            return Some((
                Keystroke {
                    modifiers: mods,
                    key: ch.to_ascii_lowercase().to_string(),
                    key_char,
                },
                dispatch_text,
            ));
        }

        let norm_key = ch.to_string();
        let default_char = if ch.is_ascii_lowercase() && mods.shift {
            ch.to_ascii_uppercase().to_string()
        } else {
            norm_key.clone()
        };
        let key_char = explicit_text.or_else(|| (!has_shortcut_mod).then_some(default_char));
        let dispatch_text = key_char.is_some();
        return Some((
            Keystroke {
                modifiers: mods,
                key: norm_key,
                key_char,
            },
            dispatch_text,
        ));
    }

    // Fallback for multi-character key strings (e.g. "cmd+k" when modifiers list is empty).
    if modifiers.is_empty() && trimmed.contains('+') {
        let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
        if parts.len() >= 2
            && let Some((last, prefix)) = parts.split_last()
        {
            let prefix_mods: Vec<String> = prefix.iter().map(|p| (*p).to_string()).collect();
            let parsed_prefix = parse_gpui_modifiers(&prefix_mods);
            if usize::from(parsed_prefix.number_of_modifiers()) == prefix.len() {
                return normalize_gpui_keystroke(last, &prefix_mods, text);
            }
        }
    }

    let key_char = explicit_text.or_else(|| (!has_shortcut_mod).then(|| trimmed.to_string()));
    let dispatch_text = key_char.is_some();
    Some((
        Keystroke {
            modifiers: mods,
            key: lower,
            key_char,
        },
        dispatch_text,
    ))
}

fn activate_window_if_needed(window: &Window) {
    if !window.is_window_active() {
        window.activate_window();
    }
}

/// Synchronously dispatches a cross-platform synthetic [`DevToolsInputEvent`] directly into
/// GPUI's in-process event/input pipeline on macOS, Linux, and Windows.
///
/// Must NOT be called while an entity update lease that an event listener may re-enter is held;
/// prefer [`inject_input`] from inside `entity.update_in` or `render`.
pub fn inject_input_now(window: &mut Window, cx: &mut App, event: DevToolsInputEvent) {
    activate_window_if_needed(window);

    match event {
        DevToolsInputEvent::MouseMove { x, y } => {
            if !x.is_finite() || !y.is_finite() {
                return;
            }
            let pressed_button = SYNTHETIC_PRESSED_BUTTON.with(|slot| *slot.borrow());
            let _ = window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(x), px(y)),
                    pressed_button,
                    modifiers: Modifiers::none(),
                }),
                cx,
            );
        }
        DevToolsInputEvent::MouseDown { x, y, button } => {
            if !x.is_finite() || !y.is_finite() {
                return;
            }
            let gpui_btn = map_pointer_button_to_gpui(button);
            SYNTHETIC_PRESSED_BUTTON.with(|slot| {
                *slot.borrow_mut() = Some(gpui_btn);
            });
            let _ = window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: gpui_btn,
                    position: point(px(x), px(y)),
                    modifiers: Modifiers::none(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        }
        DevToolsInputEvent::MouseUp { x, y, button } => {
            if !x.is_finite() || !y.is_finite() {
                return;
            }
            let gpui_btn = map_pointer_button_to_gpui(button);
            SYNTHETIC_PRESSED_BUTTON.with(|slot| {
                let mut guard = slot.borrow_mut();
                if *guard == Some(gpui_btn) {
                    *guard = None;
                }
            });
            let _ = window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: gpui_btn,
                    position: point(px(x), px(y)),
                    modifiers: Modifiers::none(),
                    click_count: 1,
                }),
                cx,
            );
        }
        DevToolsInputEvent::Scroll {
            x,
            y,
            delta_x,
            delta_y,
        } => {
            if !x.is_finite() || !y.is_finite() || !delta_x.is_finite() || !delta_y.is_finite() {
                return;
            }
            let _ = window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(x), px(y)),
                    delta: ScrollDelta::Pixels(point(px(delta_x), px(delta_y))),
                    modifiers: Modifiers::none(),
                    touch_phase: TouchPhase::Moved,
                    source: ScrollSource::Pointer,
                }),
                cx,
            );
        }
        DevToolsInputEvent::KeyDown {
            key,
            modifiers,
            text,
        } => {
            let Some((keystroke, should_dispatch_text)) =
                normalize_gpui_keystroke(&key, &modifiers, text.as_deref())
            else {
                return;
            };
            if should_dispatch_text {
                let _ = window.dispatch_keystroke(keystroke, cx);
            } else {
                let _ = window.dispatch_event(
                    PlatformInput::KeyDown(KeyDownEvent {
                        keystroke,
                        is_held: false,
                        prefer_character_input: false,
                    }),
                    cx,
                );
            }
        }
        DevToolsInputEvent::KeyUp { key, modifiers } => {
            let Some((keystroke, _)) = normalize_gpui_keystroke(&key, &modifiers, None) else {
                return;
            };
            let _ = window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        }
        DevToolsInputEvent::InsertText { text } => {
            if text.is_empty() {
                return;
            }
            // Deliver full UTF-8 / CJK / Emoji directly through GPUI's keystroke + active
            // `EntityInputHandler::replace_text_in_range` pipeline on all 3 OSes.
            let keystroke = Keystroke {
                modifiers: Modifiers::none(),
                key: String::new(),
                key_char: Some(text),
            };
            let _ = window.dispatch_keystroke(keystroke, cx);
        }
    }
}

/// Defers a cross-platform synthetic [`DevToolsInputEvent`] onto `window` via `window.defer`,
/// ensuring safe in-process GPUI dispatch on macOS, Linux, and Windows without re-entering
/// active entity update borrows.
pub fn inject_input(window: &mut Window, cx: &mut App, event: DevToolsInputEvent) {
    window.defer(cx, move |window, cx| {
        inject_input_now(window, cx, event);
        window.refresh();
    });
}

/// Atomically dispatches `MouseMove -> MouseDown -> MouseUp` at logical coordinates `(x, y)`.
pub fn inject_click(window: &mut Window, cx: &mut App, x: f32, y: f32, button: PointerButton) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    window.defer(cx, move |window, cx| {
        inject_input_now(window, cx, DevToolsInputEvent::MouseMove { x, y });
        inject_input_now(window, cx, DevToolsInputEvent::MouseDown { x, y, button });
        inject_input_now(window, cx, DevToolsInputEvent::MouseUp { x, y, button });
        window.refresh();
    });
}

/// Resolves `test_id` within `window_label` from `hub` and atomically clicks its center.
pub fn inject_click_node(
    window: &mut Window,
    cx: &mut App,
    hub: &DevToolsHub,
    window_label: &str,
    test_id: &str,
    button: PointerButton,
) -> bool {
    let Some((_, x, y)) = hub.resolve_click_node(test_id, Some(window_label)) else {
        return false;
    };
    inject_click(window, cx, x, y, button);
    true
}

/// Synchronously clicks `click_pos` (if supplied), refreshes layout/input handler registration,
/// optionally clears existing text via Select-All + Backspace, and inserts UTF-8 `text`.
pub fn inject_type_into_now(
    window: &mut Window,
    cx: &mut App,
    click_pos: Option<(f32, f32)>,
    text: String,
    clear: bool,
) {
    activate_window_if_needed(window);
    if let Some((x, y)) = click_pos
        && x.is_finite()
        && y.is_finite()
    {
        inject_input_now(window, cx, DevToolsInputEvent::MouseMove { x, y });
        inject_input_now(
            window,
            cx,
            DevToolsInputEvent::MouseDown {
                x,
                y,
                button: PointerButton::Left,
            },
        );
        inject_input_now(
            window,
            cx,
            DevToolsInputEvent::MouseUp {
                x,
                y,
                button: PointerButton::Left,
            },
        );
    }
    // Marking the window dirty ensures GPUI's next `dispatch_key_event` redraws synchronously
    // and registers the newly focused `EntityInputHandler` with the platform window.
    window.refresh();

    if clear {
        let select_all_mod = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        inject_input_now(
            window,
            cx,
            DevToolsInputEvent::KeyDown {
                key: "a".to_string(),
                modifiers: vec![select_all_mod.to_string()],
                text: None,
            },
        );
        inject_input_now(
            window,
            cx,
            DevToolsInputEvent::KeyUp {
                key: "a".to_string(),
                modifiers: vec![select_all_mod.to_string()],
            },
        );
        inject_input_now(
            window,
            cx,
            DevToolsInputEvent::KeyDown {
                key: "backspace".to_string(),
                modifiers: Vec::new(),
                text: None,
            },
        );
        inject_input_now(
            window,
            cx,
            DevToolsInputEvent::KeyUp {
                key: "backspace".to_string(),
                modifiers: Vec::new(),
            },
        );
    }

    if !text.is_empty() {
        inject_input_now(window, cx, DevToolsInputEvent::InsertText { text });
    }
    window.refresh();
}

/// Defers a high-level `TypeInto` interaction targeting `test_id` within `window_label`.
#[allow(clippy::too_many_arguments)]
pub fn inject_type_into_node(
    window: &mut Window,
    cx: &mut App,
    hub: &DevToolsHub,
    window_label: &str,
    test_id: &str,
    text: String,
    clear: bool,
    click_if_available: bool,
) {
    let click_pos = if click_if_available {
        hub.resolve_click_node(test_id, Some(window_label))
            .map(|(_, x, y)| (x, y))
    } else {
        None
    };
    window.defer(cx, move |window, cx| {
        inject_type_into_now(window, cx, click_pos, text, clear);
    });
}

/// Lazy, RAII cross-platform background window capturer feeding RGBA frames into [`DevToolsHub`].
///
/// Spawns zero background threads until recording starts, stops cleanly when recording stops, and
/// signals + joins its worker thread automatically on [`Drop`].
pub struct GpuiFrameCapturer {
    hub: Arc<DevToolsHub>,
    #[cfg(feature = "devtools-xcap")]
    backend: OnceLock<Arc<dyn CaptureBackend>>,
    target: Arc<RwLock<CaptureTargetState>>,
    monitor_crop_fallback: Arc<AtomicBool>,
    missed_window_matches: Arc<AtomicU64>,
    #[cfg(feature = "devtools-xcap")]
    worker: Mutex<WorkerSlot>,
    use_gpu_capture: bool,
    last_gpu_capture: Mutex<Option<Instant>>,
    last_pump_tick: Mutex<Option<Instant>>,
    #[cfg(all(
        feature = "devtools-capture",
        any(target_os = "macos", target_os = "windows")
    ))]
    gpu_encoder: Mutex<Option<GpuFrameEncoder>>,
}

impl GpuiFrameCapturer {
    fn new_uninitialized(hub: Arc<DevToolsHub>, initial_title: impl Into<String>) -> Self {
        Self {
            hub,
            #[cfg(feature = "devtools-xcap")]
            backend: OnceLock::new(),
            target: Arc::new(RwLock::new(CaptureTargetState {
                label: PRIMARY_WINDOW_LABEL.to_string(),
                title: initial_title.into(),
                native_window_id: None,
                bounds: None,
            })),
            monitor_crop_fallback: Arc::new(AtomicBool::new(false)),
            missed_window_matches: Arc::new(AtomicU64::new(0)),
            #[cfg(feature = "devtools-xcap")]
            worker: Mutex::new(WorkerSlot::default()),
            use_gpu_capture: false,
            last_gpu_capture: Mutex::new(None),
            last_pump_tick: Mutex::new(None),
            #[cfg(all(
                feature = "devtools-capture",
                any(target_os = "macos", target_os = "windows")
            ))]
            gpu_encoder: Mutex::new(None),
        }
    }

    #[cfg(feature = "devtools-xcap")]
    fn backend(&self) -> &Arc<dyn CaptureBackend> {
        self.backend.get_or_init(|| {
            #[cfg(not(target_arch = "wasm32"))]
            {
                Arc::new(XcapBackend::new())
            }
            #[cfg(target_arch = "wasm32")]
            {
                Arc::new(WebCanvasCaptureBackend::new())
            }
        })
    }

    /// Creates a lazy frame capturer backed by in-process GPU capture (when `devtools-capture` is
    /// enabled on macOS/Windows), native desktop `XcapBackend` (when `devtools-xcap` is enabled),
    /// or `WebCanvasCaptureBackend` on `wasm32`. Does not initialize `XcapBackend` until capture
    /// actually starts.
    pub fn new(hub: Arc<DevToolsHub>, initial_title: impl Into<String>) -> Self {
        let mut capturer = Self::new_uninitialized(hub, initial_title);
        capturer.use_gpu_capture = cfg!(all(
            feature = "devtools-capture",
            any(target_os = "macos", target_os = "windows")
        ));
        capturer
            .monitor_crop_fallback
            .store(cfg!(target_os = "linux"), Ordering::Release);
        capturer
    }

    /// Creates a frame capturer with a custom [`CaptureBackend`] (useful for deterministic tests).
    #[cfg(feature = "devtools-xcap")]
    pub fn with_backend(
        hub: Arc<DevToolsHub>,
        initial_title: impl Into<String>,
        backend: Arc<dyn CaptureBackend>,
    ) -> Self {
        let capturer = Self::new_uninitialized(hub, initial_title);
        let _ = capturer.backend.set(backend);
        capturer
    }

    /// Enables or disables cropping the primary monitor to the active window's bounds when
    /// OS window enumeration fails (enabled by default on Linux for bare `Xvfb`).
    pub fn set_monitor_crop_fallback(&self, enabled: bool) {
        self.monitor_crop_fallback.store(enabled, Ordering::Release);
    }

    /// Updates the live capture target (label, title, optional native X11 window ID, and bounds).
    pub fn update_capture_target(
        &self,
        label: &str,
        title: &str,
        native_window_id: Option<u32>,
        bounds: Option<WindowCaptureRect>,
    ) {
        let mut guard = self.target.write().unwrap_or_else(|e| e.into_inner());
        let norm_label = if label.trim().is_empty() {
            PRIMARY_WINDOW_LABEL
        } else {
            label.trim()
        };
        if guard.label != norm_label {
            guard.label.clear();
            guard.label.push_str(norm_label);
        }
        if guard.title != title {
            guard.title.clear();
            guard.title.push_str(title);
        }
        guard.native_window_id = native_window_id;
        guard.bounds = bounds;
    }

    /// Updates the live capture target directly from a GPUI [`Window`].
    pub fn update_capture_target_from_window(&self, window: &Window, label: &str, title: &str) {
        self.update_capture_target(
            label,
            title,
            extract_native_window_id(window),
            extract_window_capture_rect(window),
        );
    }

    /// Pumps frame redraws at the configured recording FPS across macOS, Linux, and Windows
    /// so occluded, headless, or Xvfb CI windows continue producing frames during recording.
    pub fn pump_occluded_frame_if_due(&self, window: &mut Window) -> bool {
        let recording = self.hub.is_recording();
        let overlay = self.hub.is_overlay_enabled();
        if !recording && !overlay {
            *self
                .last_pump_tick
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
            return false;
        }

        #[cfg(target_os = "macos")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = HasWindowHandle::window_handle(window)
                && let RawWindowHandle::AppKit(appkit) = handle.as_raw()
            {
                // SAFETY: `appkit.ns_view` is our own live GPUI NSView on the main thread.
                unsafe {
                    draki_devtools::macos_input::pump_occluded_frame_async(appkit.ns_view.as_ptr());
                }
            }
        }

        if !recording {
            return false;
        }

        let fps = self.hub.recorder_fps().clamp(1, 60);
        let interval = Duration::from_millis((1000 / u64::from(fps)).max(1));
        let now = Instant::now();
        let due = {
            let mut last = self
                .last_pump_tick
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(prev) = *last
                && now.saturating_duration_since(prev) < interval
            {
                false
            } else {
                *last = Some(now);
                true
            }
        };
        if due {
            window.refresh();
        }
        due
    }

    /// Captures one in-process GPU framebuffer frame from `window` if recording is active and the
    /// configured FPS interval has elapsed, and pumps occluded frames across all 3 OSes.
    /// Returns `true` when a frame was queued for encoding.
    pub fn capture_window_frame_if_due(&self, window: &mut Window) -> bool {
        self.capture_window_frame_for_label_if_due(window, PRIMARY_WINDOW_LABEL)
    }

    /// Same as [`Self::capture_window_frame_if_due`], tagging cached screenshot frames with `window_label`.
    #[cfg(all(
        feature = "devtools-capture",
        any(target_os = "macos", target_os = "windows")
    ))]
    pub fn capture_window_frame_for_label_if_due(
        &self,
        window: &mut Window,
        window_label: &str,
    ) -> bool {
        let _ = self.pump_occluded_frame_if_due(window);

        if !self.use_gpu_capture || !self.hub.is_recording() {
            *self
                .last_gpu_capture
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
            return false;
        }

        let fps = self.hub.recorder_fps().clamp(1, 60);
        let interval = Duration::from_millis((1000 / u64::from(fps)).max(1));
        let now = Instant::now();
        {
            let mut last = self
                .last_gpu_capture
                .lock()
                .unwrap_or_else(|e| e.into_inner());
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
            window_label: if window_label.trim().is_empty() {
                PRIMARY_WINDOW_LABEL.to_string()
            } else {
                window_label.trim().to_string()
            },
            width,
            height,
            scale_factor,
            rgba: img.into_raw(),
        };

        let mut encoder_guard = self.gpu_encoder.lock().unwrap_or_else(|e| e.into_inner());
        let encoder =
            encoder_guard.get_or_insert_with(|| GpuFrameEncoder::new(Arc::clone(&self.hub)));
        encoder.try_send(frame)
    }

    /// Pumps occluded frames during recording on platforms using `XcapBackend` (Linux) or when
    /// `devtools-capture` is disabled.
    #[cfg(not(all(
        feature = "devtools-capture",
        any(target_os = "macos", target_os = "windows")
    )))]
    pub fn capture_window_frame_for_label_if_due(
        &self,
        window: &mut Window,
        _window_label: &str,
    ) -> bool {
        let _ = &self.last_gpu_capture;
        self.pump_occluded_frame_if_due(window)
    }

    /// Fulfills pending `StateApi.screenshot` requests for `window` by capturing raw GPU pixels
    /// (or window handle metadata) on the GPUI thread and offloading RGBA downsampling + PNG
    /// encoding onto `hub.export_coordinator()`.
    pub fn capture_window_png_async(
        &self,
        window: &Window,
        window_label: &str,
        title: &str,
        requests: Vec<draki_devtools::PendingScreenshotRequest>,
    ) {
        if requests.is_empty() {
            return;
        }

        #[cfg(all(
            feature = "devtools-capture",
            any(target_os = "macos", target_os = "windows")
        ))]
        if self.use_gpu_capture {
            let rendered = window
                .render_to_image()
                .map_err(|err| format!("gpu render_to_image failed: {err}"));
            let img = match rendered {
                Ok(img) => img,
                Err(err) => {
                    for req in requests {
                        req.respond(Err(err.clone()));
                    }
                    return;
                }
            };
            let width = img.width();
            let height = img.height();
            if width == 0 || height == 0 {
                let err = "gpu render_to_image returned empty image".to_string();
                for req in requests {
                    req.respond(Err(err.clone()));
                }
                return;
            }
            let scale_factor = window.scale_factor();
            let raw_rgba = img.into_raw();
            let hub = Arc::clone(&self.hub);
            let label_owned = window_label.to_string();
            let payload = Arc::new(Mutex::new(Some((raw_rgba, requests))));
            let worker_payload = Arc::clone(&payload);
            let worker_hub = Arc::clone(&hub);
            let worker_label = label_owned.clone();
            let submitted = hub
                .export_coordinator()
                .submit_queued(None, move |_cancel| {
                    if let Some((raw_rgba, requests)) = worker_payload
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take()
                    {
                        let (dst_w, dst_h, rgba) =
                            downsample_gpu_rgba(width, height, scale_factor, raw_rgba);
                        let result = draki_devtools::encode_rgba_to_png(dst_w, dst_h, &rgba)
                            .map_err(|err| format!("png encode failed: {err}"));
                        if let Ok(ref png) = result {
                            worker_hub.set_window_screenshot_png(&worker_label, png.clone());
                        }
                        for req in requests {
                            req.respond(result.clone());
                        }
                    }
                    Ok(())
                });
            if submitted.is_err()
                && let Some((raw_rgba, requests)) =
                    payload.lock().unwrap_or_else(|e| e.into_inner()).take()
            {
                let (dst_w, dst_h, rgba) =
                    downsample_gpu_rgba(width, height, scale_factor, raw_rgba);
                let result = draki_devtools::encode_rgba_to_png(dst_w, dst_h, &rgba)
                    .map_err(|err| format!("png encode failed: {err}"));
                if let Ok(ref png) = result {
                    hub.set_window_screenshot_png(&label_owned, png.clone());
                }
                for req in requests {
                    req.respond(result.clone());
                }
            }
            return;
        }

        #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
        {
            let native_window_id = extract_native_window_id(window);
            let bounds = extract_window_capture_rect(window);
            let title_owned = title.to_string();
            let label_owned = window_label.to_string();
            let backend = Arc::clone(self.backend());
            let allow_crop = self.monitor_crop_fallback.load(Ordering::Acquire);
            let hub = Arc::clone(&self.hub);
            let payload = Arc::new(Mutex::new(Some(requests)));
            let worker_payload = Arc::clone(&payload);
            let worker_hub = Arc::clone(&hub);
            let worker_label = label_owned.clone();
            let worker_title = title_owned.clone();
            let worker_backend = Arc::clone(&backend);
            let encode_backend = move |backend_ref: Arc<dyn CaptureBackend>, title_str: &str| {
                let client = ScreenshotClient::new(backend_ref);
                if !client.has_screen_permission() {
                    return Err("screen capture permission denied".to_string());
                }
                let img = capture_once_with_fallback(
                    &client,
                    native_window_id,
                    title_str,
                    bounds,
                    allow_crop,
                )
                .ok_or_else(|| format!("no matching window found for `{title_str}`"))?;
                draki_devtools::encode_rgba_to_png(img.width, img.height, &img.rgba)
                    .map_err(|err| format!("png encode failed: {err}"))
            };
            let submitted = hub
                .export_coordinator()
                .submit_queued(None, move |_cancel| {
                    if let Some(requests) = worker_payload
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take()
                    {
                        let result = encode_backend(worker_backend, &worker_title);
                        if let Ok(ref png) = result {
                            worker_hub.set_window_screenshot_png(&worker_label, png.clone());
                        }
                        for req in requests {
                            req.respond(result.clone());
                        }
                    }
                    Ok(())
                });
            if submitted.is_err()
                && let Some(requests) = payload.lock().unwrap_or_else(|e| e.into_inner()).take()
            {
                let result = self.capture_backend_png_now(native_window_id, &title_owned, bounds);
                if let Ok(ref png) = result {
                    hub.set_window_screenshot_png(&label_owned, png.clone());
                }
                for req in requests {
                    req.respond(result.clone());
                }
            }
        }
        #[cfg(any(
            all(feature = "devtools-xcap", target_arch = "wasm32"),
            not(feature = "devtools-xcap")
        ))]
        {
            let result = self.capture_window_png_now(window, window_label, title);
            if let Ok(ref png) = result {
                self.hub
                    .set_window_screenshot_png(window_label, png.clone());
            }
            for req in requests {
                req.respond(result.clone());
            }
        }
    }

    /// Captures a single on-demand PNG screenshot for `window` (`GET /api/screenshot`).
    ///
    /// Uses GPUI's native GPU `window.render_to_image()` on macOS/Windows when `devtools-capture`
    /// is enabled, and falls back to `CaptureBackend` (when `devtools-xcap` is enabled).
    pub fn capture_window_png_now(
        &self,
        window: &Window,
        _window_label: &str,
        title: &str,
    ) -> Result<Vec<u8>, String> {
        #[cfg(all(
            feature = "devtools-capture",
            any(target_os = "macos", target_os = "windows")
        ))]
        if self.use_gpu_capture {
            let img = window
                .render_to_image()
                .map_err(|err| format!("gpu render_to_image failed: {err}"))?;
            let width = img.width();
            let height = img.height();
            if width == 0 || height == 0 {
                return Err("gpu render_to_image returned empty image".to_string());
            }
            let (dst_w, dst_h, rgba) =
                downsample_gpu_rgba(width, height, window.scale_factor(), img.into_raw());
            return draki_devtools::encode_rgba_to_png(dst_w, dst_h, &rgba)
                .map_err(|err| format!("png encode failed: {err}"));
        }

        #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
        {
            self.capture_backend_png_now(
                extract_native_window_id(window),
                title,
                extract_window_capture_rect(window),
            )
        }
        #[cfg(all(feature = "devtools-xcap", target_arch = "wasm32"))]
        {
            let _ = (window, title);
            Err("screenshot capture is unsupported on wasm32".to_string())
        }
        #[cfg(not(feature = "devtools-xcap"))]
        {
            let _ = (window, title);
            Err(
                "screenshot capture requires the `draki-gpui-core/devtools-xcap` or `devtools-capture` feature"
                    .to_string(),
            )
        }
    }

    /// Captures a single PNG via the configured [`CaptureBackend`] (matching native ID -> title ->
    /// optional Linux Xvfb monitor crop fallback).
    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    pub fn capture_backend_png_now(
        &self,
        native_window_id: Option<u32>,
        expected_title: &str,
        bounds: Option<WindowCaptureRect>,
    ) -> Result<Vec<u8>, String> {
        let client = ScreenshotClient::new(Arc::clone(self.backend()));
        if !client.has_screen_permission() {
            return Err("screen capture permission denied".to_string());
        }
        let img = capture_once_with_fallback(
            &client,
            native_window_id,
            expected_title,
            bounds,
            self.monitor_crop_fallback.load(Ordering::Acquire),
        )
        .ok_or_else(|| format!("no matching window found for `{expected_title}`"))?;
        draki_devtools::encode_rgba_to_png(img.width, img.height, &img.rgba)
            .map_err(|err| format!("png encode failed: {err}"))
    }

    /// Updates the target window title matched when enumerating desktop windows.
    pub fn set_window_title(&self, title: &str) {
        let mut guard = self.target.write().unwrap_or_else(|e| e.into_inner());
        if guard.title.as_str() != title {
            guard.title.clear();
            guard.title.push_str(title);
        }
    }

    /// Returns the currently configured target window title.
    pub fn window_title(&self) -> String {
        self.target
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .title
            .clone()
    }

    /// Returns the number of capture ticks skipped because no desktop window matched this app.
    pub fn missed_window_matches(&self) -> u64 {
        self.missed_window_matches.load(Ordering::Acquire)
    }

    /// Synchronizes the background capture worker with `hub.is_recording()` and its active
    /// `recording_session_id()`.
    ///
    /// Lazily spawns one worker per recording session, reaps finished workers so their thread
    /// handles are never leaked, avoids spin-respawning within the same failed session, and
    /// restarts cleanly when a new recording session begins.
    pub fn sync(&self) {
        if !self.hub.is_recording() {
            self.stop();
        } else if !self.use_gpu_capture {
            #[cfg(feature = "devtools-xcap")]
            self.sync_xcap_worker();
        }
    }

    #[cfg(feature = "devtools-xcap")]
    fn sync_xcap_worker(&self) {
        let session_id = self.hub.recording_session_id();
        let (reaped_worker, should_spawn) = {
            let mut guard = self.worker.lock().unwrap_or_else(|e| e.into_inner());
            if guard
                .active
                .as_ref()
                .is_some_and(CapturerWorker::is_finished)
            {
                if let Some(finished) = guard.active.take() {
                    let respawn = finished.session_id != session_id;
                    guard.finished_session_id = if respawn {
                        None
                    } else {
                        Some(finished.session_id)
                    };
                    (Some(finished), respawn)
                } else {
                    (None, false)
                }
            } else {
                match guard.active.as_ref() {
                    Some(worker) if worker.session_id == session_id => (None, false),
                    Some(_) => {
                        guard.finished_session_id = None;
                        (guard.active.take(), true)
                    }
                    None if guard.finished_session_id == Some(session_id) => (None, false),
                    None => {
                        guard.finished_session_id = None;
                        (None, true)
                    }
                }
            }
        };

        if let Some(worker) = reaped_worker {
            worker.stop_and_join();
        }

        if !should_spawn
            || !self.hub.is_recording()
            || self.hub.recording_session_id() != session_id
        {
            return;
        }

        // Spawn outside the worker mutex so thread creation never holds the lock.
        let Some(candidate) = self.spawn_worker(session_id) else {
            return;
        };

        let discarded = {
            let mut guard = self.worker.lock().unwrap_or_else(|e| e.into_inner());
            let still_valid = guard.active.is_none()
                && guard.finished_session_id != Some(session_id)
                && self.hub.is_recording()
                && self.hub.recording_session_id() == session_id;
            if still_valid {
                guard.active = Some(candidate);
                None
            } else {
                Some(candidate)
            }
        };

        if let Some(worker) = discarded {
            worker.stop_and_join();
        }
    }

    /// Stops and joins the background capture worker if one was spawned.
    pub fn stop(&self) {
        #[cfg(feature = "devtools-xcap")]
        {
            let worker = {
                let mut guard = self.worker.lock().unwrap_or_else(|e| e.into_inner());
                guard.finished_session_id = None;
                guard.active.take()
            };
            if let Some(worker) = worker {
                worker.stop_and_join();
            }
        }
        #[cfg(all(
            feature = "devtools-capture",
            any(target_os = "macos", target_os = "windows")
        ))]
        {
            let encoder = {
                let mut guard = self.gpu_encoder.lock().unwrap_or_else(|e| e.into_inner());
                guard.take()
            };
            drop(encoder);
        }
    }

    /// Returns `true` when a capture worker thread handle is currently retained.
    pub fn has_worker(&self) -> bool {
        #[cfg(feature = "devtools-xcap")]
        {
            self.worker
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .active
                .is_some()
        }
        #[cfg(not(feature = "devtools-xcap"))]
        {
            false
        }
    }

    /// Returns `true` when a capture worker thread is actively running.
    pub fn is_worker_running(&self) -> bool {
        #[cfg(feature = "devtools-xcap")]
        {
            self.worker
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .active
                .as_ref()
                .is_some_and(|worker| !worker.is_finished())
        }
        #[cfg(not(feature = "devtools-xcap"))]
        {
            false
        }
    }

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    fn spawn_worker(&self, session_id: u64) -> Option<CapturerWorker> {
        let stop_signal = Arc::new(StopSignal::new());
        let worker_stop = Arc::clone(&stop_signal);
        let hub = Arc::clone(&self.hub);
        let backend = Arc::clone(self.backend());
        let target = Arc::clone(&self.target);
        let monitor_crop_fallback = Arc::clone(&self.monitor_crop_fallback);
        let missed_window_matches = Arc::clone(&self.missed_window_matches);

        let join_handle = thread::Builder::new()
            .name("draki-gpui-frame-capturer".to_string())
            .spawn(move || {
                run_capture_loop(
                    hub,
                    backend,
                    target,
                    monitor_crop_fallback,
                    missed_window_matches,
                    session_id,
                    worker_stop,
                );
            })
            .ok()?;

        Some(CapturerWorker {
            session_id,
            stop_signal,
            join_handle,
        })
    }

    #[cfg(all(feature = "devtools-xcap", target_arch = "wasm32"))]
    fn spawn_worker(&self, _session_id: u64) -> Option<CapturerWorker> {
        let _ = (&self.backend, &self.target);
        None
    }
}

impl Drop for GpuiFrameCapturer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
fn capture_once_with_fallback(
    client: &ScreenshotClient,
    native_window_id: Option<u32>,
    expected_title: &str,
    bounds: Option<WindowCaptureRect>,
    allow_monitor_crop: bool,
) -> Option<CapturedImage> {
    if let Ok(windows) = client.list_windows()
        && let Some(window_id) =
            select_target_window_with_id(&windows, native_window_id, expected_title)
        && let Ok(img) = client.capture_window_by_id(window_id)
    {
        return Some(img);
    }
    if allow_monitor_crop && let Some(rect) = bounds {
        return capture_monitor_crop_fallback(client, rect);
    }
    None
}

#[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
fn run_capture_loop(
    hub: Arc<DevToolsHub>,
    backend: Arc<dyn CaptureBackend>,
    target: Arc<RwLock<CaptureTargetState>>,
    monitor_crop_fallback: Arc<AtomicBool>,
    missed_window_matches: Arc<AtomicU64>,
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
        let (target_label, expected_title, native_window_id, bounds) = {
            let guard = target.read().unwrap_or_else(|e| e.into_inner());
            (
                guard.label.clone(),
                guard.title.clone(),
                guard.native_window_id,
                guard.bounds,
            )
        };
        let allow_monitor_crop = monitor_crop_fallback.load(Ordering::Acquire);

        let mut push_captured = |img: CapturedImage| {
            consecutive_errors = 0;
            if let Ok(png) = draki_devtools::encode_rgba_to_png(img.width, img.height, &img.rgba) {
                hub.set_window_screenshot_png(&target_label, png.clone());
                hub.record_frame_png(img.width, img.height, &png);
            } else {
                hub.record_frame_rgba(img.width, img.height, &img.rgba);
            }
        };

        match client.list_windows() {
            Ok(windows) => {
                match select_target_window_with_id(&windows, native_window_id, &expected_title) {
                    Some(window_id) => match client.capture_window_by_id(window_id) {
                        Ok(img) => push_captured(img),
                        Err(ScreenshotError::PermissionDenied | ScreenshotError::NoMonitors) => {
                            break;
                        }
                        Err(_) => {
                            if allow_monitor_crop
                                && let Some(rect) = bounds
                                && let Some(cropped) = capture_monitor_crop_fallback(&client, rect)
                            {
                                push_captured(cropped);
                            } else {
                                consecutive_errors = consecutive_errors.saturating_add(1);
                                if consecutive_errors >= MAX_CONSECUTIVE_CAPTURE_ERRORS {
                                    break;
                                }
                            }
                        }
                    },
                    None => {
                        if allow_monitor_crop
                            && let Some(rect) = bounds
                            && let Some(cropped) = capture_monitor_crop_fallback(&client, rect)
                        {
                            push_captured(cropped);
                        } else {
                            // Never fall back to foreign windows or uncropped desktop capture.
                            missed_window_matches.fetch_add(1, Ordering::Release);
                        }
                    }
                }
            }
            Err(ScreenshotError::PermissionDenied | ScreenshotError::NoMonitors) => {
                break;
            }
            Err(_) => {
                if allow_monitor_crop
                    && let Some(rect) = bounds
                    && let Some(cropped) = capture_monitor_crop_fallback(&client, rect)
                {
                    push_captured(cropped);
                } else {
                    consecutive_errors = consecutive_errors.saturating_add(1);
                    if consecutive_errors >= MAX_CONSECUTIVE_CAPTURE_ERRORS {
                        break;
                    }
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
    #[cfg(any(feature = "devtools-xcap", target_arch = "wasm32"))]
    use draki_devtools::RecorderConfig;
    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    use draki_plugin_screenshot::{CapturedImage, MonitorInfo};
    use gpui::NavigationDirection;
    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    use std::sync::atomic::AtomicUsize;
    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    use std::sync::mpsc::{self, SyncSender};

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    struct MockCaptureBackend {
        permission_granted: Arc<AtomicBool>,
        monitors: Vec<MonitorInfo>,
        windows: Vec<WindowCaptureInfo>,
        frame: Option<CapturedImage>,
        capture_calls: Arc<AtomicUsize>,
        monitor_capture_calls: Arc<AtomicUsize>,
        permission_checks: Arc<AtomicUsize>,
        on_list_windows: Option<Mutex<SyncSender<()>>>,
        on_capture: Option<Mutex<SyncSender<()>>>,
        on_permission_check: Option<Mutex<SyncSender<()>>>,
    }

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    impl CaptureBackend for MockCaptureBackend {
        fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
            Ok(self.monitors.clone())
        }

        fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
            self.monitor_capture_calls.fetch_add(1, Ordering::SeqCst);
            if self.monitors.iter().any(|m| m.id == monitor_id) {
                self.frame
                    .clone()
                    .ok_or(ScreenshotError::MonitorNotFound { id: monitor_id })
            } else {
                Err(ScreenshotError::MonitorNotFound { id: monitor_id })
            }
        }

        fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
            if let Some(tx) = &self.on_list_windows {
                let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).try_send(());
            }
            Ok(self.windows.clone())
        }

        fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
            self.capture_calls.fetch_add(1, Ordering::SeqCst);
            if let Some(tx) = &self.on_capture {
                let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).try_send(());
            }
            if !self.permission_granted.load(Ordering::SeqCst) {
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
            let granted = self.permission_granted.load(Ordering::SeqCst);
            if let Some(tx) = &self.on_permission_check {
                let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).try_send(());
            }
            granted
        }
    }

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    fn sample_rgba_frame(width: u32, height: u32) -> CapturedImage {
        let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for _ in 0..(width * height) {
            rgba.extend_from_slice(&[56, 189, 248, 255]);
        }
        CapturedImage::new(width, height, rgba).expect("valid RGBA image")
    }

    #[test]
    fn maps_gpui_mouse_buttons_and_formats_modifiers() {
        assert_eq!(
            map_gpui_mouse_button(MouseButton::Left),
            PointerButton::Left
        );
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
    fn select_target_window_matches_app_and_never_falls_back_to_foreign_windows() {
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
                id: 19,
                title: "Draki Studio".to_string(),
                app_name: "draki-studio".to_string(),
                width: 0,
                height: 0,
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

        // App name match when title differs.
        assert_eq!(select_target_window(&windows, "firefox"), Some(30));

        // Unmatched title MUST return None instead of capturing an unrelated window.
        assert_eq!(select_target_window(&windows, "Nonexistent Window"), None);

        // Blank title MUST return None instead of capturing an unrelated window.
        assert_eq!(select_target_window(&windows, "   "), None);

        // Unmatched zero-dimension window MUST also return None, while exact zero-dim match works.
        let zero_only = vec![WindowCaptureInfo {
            id: 99,
            title: "Tiny".to_string(),
            app_name: "Test".to_string(),
            width: 0,
            height: 0,
        }];
        assert_eq!(select_target_window(&zero_only, "Other"), None);
        assert_eq!(select_target_window(&zero_only, "Tiny"), Some(99));
    }

    #[test]
    fn frame_capturer_updates_title_and_stays_idle_without_worker() {
        let hub = DevToolsHub::new("gpui", "Idle App", "{}");
        let capturer = GpuiFrameCapturer::new(Arc::clone(&hub), "Initial Title");
        assert_eq!(capturer.window_title(), "Initial Title");
        capturer.set_window_title("Updated Title");
        assert_eq!(capturer.window_title(), "Updated Title");
        assert_eq!(capturer.missed_window_matches(), 0);
        capturer.sync();
        assert!(!capturer.has_worker());
        assert!(!capturer.is_worker_running());

        #[cfg(feature = "devtools-xcap")]
        assert!(
            capturer.backend.get().is_none(),
            "GpuiFrameCapturer::new must not initialize XcapBackend while idle"
        );

        #[cfg(target_arch = "wasm32")]
        {
            hub.start_recording(RecorderConfig::default());
            capturer.sync();
            assert!(!capturer.has_worker());
            assert!(!capturer.is_worker_running());
        }

        capturer.stop();
        assert!(!capturer.has_worker());
        assert!(!capturer.is_worker_running());
    }

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    #[test]
    fn frame_capturer_skips_unmatched_windows_without_leaking_foreign_or_desktop_captures() {
        let hub = DevToolsHub::new("gpui", "My Private Draki App", "{}");
        let calls = Arc::new(AtomicUsize::new(0));
        let monitor_calls = Arc::new(AtomicUsize::new(0));
        let permission_checks = Arc::new(AtomicUsize::new(0));
        let (list_tx, list_rx) = mpsc::sync_channel::<()>(16);
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: Arc::new(AtomicBool::new(true)),
            monitors: vec![MonitorInfo {
                id: 1,
                name: "Primary Display".to_string(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                scale_factor: 2.0,
                is_primary: true,
            }],
            windows: vec![WindowCaptureInfo {
                id: 77,
                title: "1Password Vault".to_string(),
                app_name: "1Password".to_string(),
                width: 900,
                height: 700,
            }],
            frame: Some(sample_rgba_frame(8, 6)),
            capture_calls: Arc::clone(&calls),
            monitor_capture_calls: Arc::clone(&monitor_calls),
            permission_checks: Arc::clone(&permission_checks),
            on_list_windows: Some(Mutex::new(list_tx)),
            on_capture: None,
            on_permission_check: None,
        });

        let capturer =
            GpuiFrameCapturer::with_backend(Arc::clone(&hub), "My Private Draki App", backend);
        hub.start_recording(RecorderConfig {
            fps: 60,
            ..RecorderConfig::default()
        });
        capturer.sync();

        list_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("first window enumeration tick");
        list_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("second window enumeration tick");

        capturer.stop();
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "must not capture foreign windows"
        );
        assert_eq!(
            monitor_calls.load(Ordering::SeqCst),
            0,
            "must not fall back to capturing primary monitor"
        );
        assert_eq!(hub.recorder_status().frame_count, 0);
        assert!(
            capturer.missed_window_matches() >= 1,
            "missed matches must be tracked cleanly"
        );
    }

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    #[test]
    fn frame_capturer_spawns_lazily_records_frames_and_stops_cleanly_on_stop_and_drop() {
        let hub = DevToolsHub::new("gpui", "Capture Test", "{}");
        let calls = Arc::new(AtomicUsize::new(0));
        let permission_checks = Arc::new(AtomicUsize::new(0));
        let (capture_tx, capture_rx) = mpsc::sync_channel::<()>(16);
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: Arc::new(AtomicBool::new(true)),
            monitors: Vec::new(),
            windows: vec![WindowCaptureInfo {
                id: 42,
                title: "Capture Test".to_string(),
                app_name: "Draki".to_string(),
                width: 8,
                height: 6,
            }],
            frame: Some(sample_rgba_frame(8, 6)),
            capture_calls: Arc::clone(&calls),
            monitor_capture_calls: Arc::new(AtomicUsize::new(0)),
            permission_checks: Arc::clone(&permission_checks),
            on_list_windows: None,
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

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    #[test]
    fn frame_capturer_respawns_for_new_session_after_stop_and_start_without_intermediate_sync() {
        let hub = DevToolsHub::new("gpui", "Session Restart", "{}");
        let calls = Arc::new(AtomicUsize::new(0));
        let permission_checks = Arc::new(AtomicUsize::new(0));
        let (capture_tx, capture_rx) = mpsc::sync_channel::<()>(16);
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: Arc::new(AtomicBool::new(true)),
            monitors: Vec::new(),
            windows: vec![WindowCaptureInfo {
                id: 55,
                title: "Session Restart".to_string(),
                app_name: "Draki".to_string(),
                width: 8,
                height: 6,
            }],
            frame: Some(sample_rgba_frame(8, 6)),
            capture_calls: Arc::clone(&calls),
            monitor_capture_calls: Arc::new(AtomicUsize::new(0)),
            permission_checks: Arc::clone(&permission_checks),
            on_list_windows: None,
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

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    #[test]
    fn frame_capturer_bails_out_after_consecutive_capture_failures() {
        let hub = DevToolsHub::new("gpui", "Failing Backend", "{}");
        let calls = Arc::new(AtomicUsize::new(0));
        let permission_checks = Arc::new(AtomicUsize::new(0));
        let (capture_tx, capture_rx) = mpsc::sync_channel::<()>(16);
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: Arc::new(AtomicBool::new(true)),
            monitors: Vec::new(),
            windows: vec![WindowCaptureInfo {
                id: 9,
                title: "Failing Backend".to_string(),
                app_name: "Draki".to_string(),
                width: 8,
                height: 6,
            }],
            frame: None, // Simulates failing window capture on every attempt.
            capture_calls: Arc::clone(&calls),
            monitor_capture_calls: Arc::new(AtomicUsize::new(0)),
            permission_checks: Arc::clone(&permission_checks),
            on_list_windows: None,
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

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    #[test]
    fn frame_capturer_reaps_finished_worker_and_restarts_when_permission_is_granted() {
        let hub = DevToolsHub::new("gpui", "Permission Test", "{}");
        let permission_granted = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(AtomicUsize::new(0));
        let permission_checks = Arc::new(AtomicUsize::new(0));
        let (perm_tx, perm_rx) = mpsc::sync_channel::<()>(8);
        let (capture_tx, capture_rx) = mpsc::sync_channel::<()>(16);
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: Arc::clone(&permission_granted),
            monitors: Vec::new(),
            windows: vec![WindowCaptureInfo {
                id: 7,
                title: "Permission Test".to_string(),
                app_name: "Draki".to_string(),
                width: 8,
                height: 6,
            }],
            frame: Some(sample_rgba_frame(8, 6)),
            capture_calls: Arc::clone(&calls),
            monitor_capture_calls: Arc::new(AtomicUsize::new(0)),
            permission_checks: Arc::clone(&permission_checks),
            on_list_windows: None,
            on_capture: Some(Mutex::new(capture_tx)),
            on_permission_check: Some(Mutex::new(perm_tx)),
        });

        let capturer =
            GpuiFrameCapturer::with_backend(Arc::clone(&hub), "Permission Test", backend);
        hub.start_recording(RecorderConfig {
            fps: 60,
            ..RecorderConfig::default()
        });
        capturer.sync();

        perm_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("initial permission check");
        let wait_deadline = std::time::Instant::now() + Duration::from_secs(2);
        while capturer.is_worker_running() && std::time::Instant::now() < wait_deadline {
            std::thread::yield_now();
        }
        assert!(
            !capturer.is_worker_running(),
            "worker should exit immediately when permission is denied"
        );

        // Sync reaps the finished worker without spin-respawning during the same session.
        capturer.sync();
        assert!(
            !capturer.has_worker(),
            "finished worker handle must be reaped by sync()"
        );
        assert_eq!(permission_checks.load(Ordering::SeqCst), 1);

        // Second sync in the same session exercises the `None` + `finished_session_id` guard.
        capturer.sync();
        assert!(!capturer.has_worker());
        assert_eq!(permission_checks.load(Ordering::SeqCst), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(hub.recorder_status().frame_count, 0);

        // Grant permission and start a fresh recording session (without calling capturer.stop()).
        permission_granted.store(true, Ordering::SeqCst);
        hub.start_recording(RecorderConfig {
            fps: 60,
            ..RecorderConfig::default()
        });
        capturer.sync();
        assert!(
            capturer.has_worker(),
            "next recording session must cleanly spawn a fresh worker"
        );

        perm_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("second session permission check");
        capture_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("restarted session first capture tick");
        capture_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("restarted session second capture tick");

        capturer.stop();
        let total_captures = calls.load(Ordering::SeqCst);
        assert!(total_captures >= 2);
        // Each capture_window_by_id calls has_screen_permission once; loop startup calls it once per session.
        assert_eq!(
            permission_checks.load(Ordering::SeqCst),
            2 + total_captures,
            "expected exactly 2 session-start permission checks (1 denied + 1 restarted)"
        );
        assert!(hub.recorder_status().frame_count >= 1);
    }

    #[test]
    fn normalize_gpui_keystroke_covers_named_function_punctuation_modifiers_and_unicode() {
        let (ks, disp) = normalize_gpui_keystroke("Return", &[], None).expect("return");
        assert_eq!(ks.key, "enter");
        assert_eq!(ks.key_char, None);
        assert!(!disp);

        let (ks, disp) = normalize_gpui_keystroke("Esc", &[], None).expect("esc");
        assert_eq!(ks.key, "escape");
        assert!(!disp);

        let (ks, disp) =
            normalize_gpui_keystroke("Tab", &["shift".into()], None).expect("shift-tab");
        assert_eq!(ks.key, "tab");
        assert!(ks.modifiers.shift);
        assert!(!disp);

        for n in 1..=12u8 {
            let name = format!("F{n}");
            let (ks, disp) = normalize_gpui_keystroke(&name, &[], None).expect("f-key");
            assert_eq!(ks.key, format!("f{n}"));
            assert!(!disp);
        }

        let (ks, disp) = normalize_gpui_keystroke("k", &["cmd".into()], None).expect("cmd+k");
        assert_eq!(ks.key, "k");
        assert!(ks.modifiers.platform);
        assert_eq!(ks.key_char, None);
        assert!(!disp);

        let (ks, disp) = normalize_gpui_keystroke("1", &["alt".into()], None).expect("alt+1");
        assert_eq!(ks.key, "1");
        assert!(ks.modifiers.alt);
        assert_eq!(ks.key_char, None);
        assert!(!disp);

        let (ks, disp) = normalize_gpui_keystroke("j", &[], None).expect("j");
        assert_eq!(ks.key, "j");
        assert_eq!(ks.key_char.as_deref(), Some("j"));
        assert!(disp);

        let (ks, disp) = normalize_gpui_keystroke("A", &[], None).expect("A");
        assert_eq!(ks.key, "a");
        assert!(ks.modifiers.shift);
        assert_eq!(ks.key_char.as_deref(), Some("A"));
        assert!(disp);

        let (ks, disp) = normalize_gpui_keystroke(" ", &[], None).expect("space");
        assert_eq!(ks.key, "space");
        assert_eq!(ks.key_char.as_deref(), Some(" "));
        assert!(disp);

        let (ks, disp) = normalize_gpui_keystroke("简", &[], None).expect("cjk");
        assert_eq!(ks.key, "简");
        assert_eq!(ks.key_char.as_deref(), Some("简"));
        assert!(disp);

        assert!(normalize_gpui_keystroke("", &[], None).is_none());
    }

    #[cfg(all(feature = "devtools-xcap", not(target_arch = "wasm32")))]
    #[test]
    fn select_target_window_with_id_and_monitor_crop_fallback_handle_linux_xvfb_and_multi_window() {
        let windows = vec![
            WindowCaptureInfo {
                id: 1001,
                title: "Main Window".to_string(),
                app_name: "draki".to_string(),
                width: 800,
                height: 600,
            },
            WindowCaptureInfo {
                id: 1002,
                title: "Settings".to_string(),
                app_name: "draki".to_string(),
                width: 500,
                height: 400,
            },
        ];
        // Exact native X11 window ID wins even if title differs.
        assert_eq!(
            select_target_window_with_id(&windows, Some(1002), "Main Window"),
            Some(1002)
        );
        // Falls back to title matching when native ID is absent or stale.
        assert_eq!(
            select_target_window_with_id(&windows, Some(9999), "Settings"),
            Some(1002)
        );

        // Monitor crop extracts exact window sub-rectangle relative to monitor origin.
        let monitor = MonitorInfo {
            id: 1,
            name: "Xvfb :99".to_string(),
            x: 100,
            y: 50,
            width: 16,
            height: 12,
            scale_factor: 1.0,
            is_primary: true,
        };
        let mon_img = sample_rgba_frame(16, 12);
        let cropped = crop_monitor_to_window_bounds(
            &mon_img,
            &monitor,
            WindowCaptureRect {
                x: 104,
                y: 52,
                width: 8,
                height: 6,
            },
        )
        .expect("cropped monitor frame");
        assert_eq!((cropped.width, cropped.height), (8, 6));

        // When window enumeration is empty (bare Xvfb) and monitor_crop_fallback is enabled,
        // GpuiFrameCapturer crops the primary monitor to the window's bounds cleanly.
        let hub = DevToolsHub::new("gpui", "Xvfb App", "{}");
        let monitor_calls = Arc::new(AtomicUsize::new(0));
        let backend = Arc::new(MockCaptureBackend {
            permission_granted: Arc::new(AtomicBool::new(true)),
            monitors: vec![monitor],
            windows: Vec::new(),
            frame: Some(mon_img),
            capture_calls: Arc::new(AtomicUsize::new(0)),
            monitor_capture_calls: Arc::clone(&monitor_calls),
            permission_checks: Arc::new(AtomicUsize::new(0)),
            on_list_windows: None,
            on_capture: None,
            on_permission_check: None,
        });
        let capturer = GpuiFrameCapturer::with_backend(Arc::clone(&hub), "Xvfb App", backend);
        capturer.set_monitor_crop_fallback(true);
        capturer.update_capture_target(
            "settings",
            "Settings",
            Some(1002),
            Some(WindowCaptureRect {
                x: 104,
                y: 52,
                width: 8,
                height: 6,
            }),
        );
        let png = capturer
            .capture_backend_png_now(
                Some(1002),
                "Settings",
                Some(WindowCaptureRect {
                    x: 104,
                    y: 52,
                    width: 8,
                    height: 6,
                }),
            )
            .expect("xvfb monitor crop png");
        let (w, h, _) = draki_devtools::decode_png_to_rgba(&png).expect("decode cropped png");
        assert_eq!((w, h), (8, 6));
        assert_eq!(monitor_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn inject_input_writes_utf8_cjk_into_focused_input_clicks_nodes_and_triggers_keybindings() {
        use gpui::{
            Action, AppContext as _, Context, Entity, FocusHandle, Focusable as _, KeyBinding,
            Render, StatefulInteractiveElement as _, TestAppContext,
        };
        use gpui_component::input::{Input, InputState};

        #[derive(Clone, PartialEq, Action)]
        #[action(namespace = draki_recorder_test, no_json)]
        struct TestEsc;
        #[derive(Clone, PartialEq, Action)]
        #[action(namespace = draki_recorder_test, no_json)]
        struct TestTab;
        #[derive(Clone, PartialEq, Action)]
        #[action(namespace = draki_recorder_test, no_json)]
        struct TestCmdK;
        #[derive(Clone, PartialEq, Action)]
        #[action(namespace = draki_recorder_test, no_json)]
        struct TestAlt1;
        #[derive(Clone, PartialEq, Action)]
        #[action(namespace = draki_recorder_test, no_json)]
        struct TestKeyJ;
        #[derive(Clone, PartialEq, Action)]
        #[action(namespace = draki_recorder_test, no_json)]
        struct TestKeyK;

        struct HarnessView {
            hub: Arc<DevToolsHub>,
            root_focus: FocusHandle,
            input: Entity<InputState>,
            clicks: usize,
            triggered: Vec<&'static str>,
            scroll_deltas: Vec<(f32, f32)>,
        }

        impl Render for HarnessView {
            fn render(
                &mut self,
                _window: &mut Window,
                cx: &mut Context<Self>,
            ) -> impl gpui::IntoElement {
                let root = div()
                    .id("harness-root")
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(12.0))
                    .key_context("RecorderTestRoot")
                    .track_focus(&self.root_focus)
                    .on_action(cx.listener(|this, _: &TestEsc, _, _| this.triggered.push("esc")))
                    .on_action(cx.listener(|this, _: &TestTab, _, _| this.triggered.push("tab")))
                    .on_action(cx.listener(|this, _: &TestCmdK, _, _| this.triggered.push("cmd-k")))
                    .on_action(cx.listener(|this, _: &TestAlt1, _, _| this.triggered.push("alt-1")))
                    .on_action(cx.listener(|this, _: &TestKeyJ, _, _| this.triggered.push("j")))
                    .on_action(cx.listener(|this, _: &TestKeyK, _, _| this.triggered.push("k")))
                    .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, _| {
                        let d = ev.delta.pixel_delta(window.line_height());
                        this.scroll_deltas.push((f32::from(d.x), f32::from(d.y)));
                    }))
                    .child(crate::devtools::track_node_bounds_with_hub(
                        div()
                            .id("action-btn")
                            .w(px(140.0))
                            .h(px(36.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clicks += 1;
                                cx.notify();
                            }))
                            .child("Click Me")
                            .into_any_element(),
                        "page:Test#btn",
                        Some("action-btn"),
                        "Button",
                        Some("Click Me".into()),
                        Arc::clone(&self.hub),
                    ))
                    .child(crate::devtools::track_node_bounds_with_hub(
                        div()
                            .w(px(240.0))
                            .h(px(36.0))
                            .child(Input::new(&self.input))
                            .into_any_element(),
                        "page:Test#input",
                        Some("text-input"),
                        "Input",
                        None,
                        Arc::clone(&self.hub),
                    ))
                    .into_any_element();

                wrap_root_with_recorder_for_window(root, Arc::clone(&self.hub), "main")
            }
        }

        let hub = DevToolsHub::new("gpui", "Input Harness", "{}");
        let mut cx = TestAppContext::single();
        cx.update(|app| {
            gpui_component::init(app);
            app.bind_keys([
                KeyBinding::new("escape", TestEsc, Some("RecorderTestRoot")),
                KeyBinding::new("tab", TestTab, Some("RecorderTestRoot")),
                KeyBinding::new("cmd-k", TestCmdK, Some("RecorderTestRoot")),
                KeyBinding::new("alt-1", TestAlt1, Some("RecorderTestRoot")),
                KeyBinding::new("j", TestKeyJ, Some("RecorderTestRoot")),
                KeyBinding::new("k", TestKeyK, Some("RecorderTestRoot")),
            ]);
        });

        let view_hub = Arc::clone(&hub);
        let (view, visual_cx) = cx.add_window_view(|window, cx| {
            let root_focus = cx.focus_handle();
            let input = cx.new(|cx| InputState::new(window, cx).default_value("seed"));
            window.focus(&root_focus, cx);
            HarnessView {
                hub: view_hub,
                root_focus,
                input,
                clicks: 0,
                triggered: Vec::new(),
                scroll_deltas: Vec::new(),
            }
        });
        visual_cx.run_until_parked();

        // 1. Shortcuts (Escape, Tab, Cmd+K, Alt+1, j, k) fire GPUI keybindings when root is focused.
        visual_cx.update(|window, app| {
            for (key, mods) in [
                ("Escape", vec![]),
                ("Tab", vec![]),
                ("k", vec!["cmd".to_string()]),
                ("1", vec!["alt".to_string()]),
                ("j", vec![]),
                ("k", vec![]),
            ] {
                inject_input(
                    window,
                    app,
                    DevToolsInputEvent::KeyDown {
                        key: key.to_string(),
                        modifiers: mods,
                        text: None,
                    },
                );
            }
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_, app| {
            assert_eq!(
                view.read(app).triggered,
                vec!["esc", "tab", "cmd-k", "alt-1", "j", "k"]
            );
        });

        // 2. ClickNode resolves button bounds in DevToolsHub and clicks the GPUI button.
        visual_cx.update(|window, app| {
            let clicked =
                inject_click_node(window, app, &hub, "main", "action-btn", PointerButton::Left);
            assert!(clicked, "expected action-btn bounds to resolve");
            inject_input(
                window,
                app,
                DevToolsInputEvent::Scroll {
                    x: 40.0,
                    y: 40.0,
                    delta_x: 0.0,
                    delta_y: -48.0,
                },
            );
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_, app| {
            assert_eq!(view.read(app).clicks, 1);
            assert_eq!(view.read(app).scroll_deltas, vec![(0.0, -48.0)]);
        });

        // 3. Direct InsertText writes full UTF-8 + CJK + Emoji into a focused InputState.
        visual_cx.update(|window, app| {
            let input_entity = view.read(app).input.clone();
            let focus = input_entity.read(app).focus_handle(app);
            window.focus(&focus, app);
            window.refresh();
        });
        visual_cx.run_until_parked();
        visual_cx.update(|window, app| {
            inject_input(
                window,
                app,
                DevToolsInputEvent::InsertText {
                    text: "简体中文 rust! 🎉 ".to_string(),
                },
            );
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_, app| {
            let val = view.read(app).input.read(app).value().to_string();
            assert_eq!(val, "简体中文 rust! 🎉 seed");
        });

        // 4. High-level TypeInto clicks an UNFOCUSED input, clears existing value, and inserts CJK.
        visual_cx.update(|window, app| {
            let root_focus = view.read(app).root_focus.clone();
            window.focus(&root_focus, app);
            window.refresh();
        });
        visual_cx.run_until_parked();
        visual_cx.update(|window, app| {
            inject_type_into_node(
                window,
                app,
                &hub,
                "main",
                "text-input",
                "简体中文 rust!".to_string(),
                true,
                true,
            );
        });
        visual_cx.run_until_parked();
        visual_cx.update(|_, app| {
            let val = view.read(app).input.read(app).value().to_string();
            assert_eq!(val, "简体中文 rust!");
        });
    }

    #[test]
    fn masked_password_input_redacts_key_hud_and_trace_bundle_without_leaking_plaintext() {
        use draki_devtools::{REDACTED_SECRET_INPUT, RecordedInputKind, RecorderConfig};
        use gpui::{Context, Render, TestAppContext};
        use gpui_component::input::Input;

        struct LoginHarness {
            hub: Arc<DevToolsHub>,
            host: crate::widgets::InputHost,
            username: String,
            password: String,
        }

        impl Render for LoginHarness {
            fn render(
                &mut self,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) -> impl gpui::IntoElement {
                self.host.begin_frame();
                let user_state = self.host.ensure_input_with_events(
                    "page_login_user",
                    Some("user"),
                    &self.username,
                    "Username",
                    false,
                    window,
                    cx,
                    Some(Box::new(|this: &mut Self, next, _, _| {
                        this.username = next;
                    })),
                    None,
                    None,
                    None,
                );
                let pw_state = self.host.ensure_input_with_events(
                    "page_login_pw",
                    Some("pw"),
                    &self.password,
                    "Password",
                    true,
                    window,
                    cx,
                    Some(Box::new(|this: &mut Self, next, _, _| {
                        this.password = next;
                    })),
                    None,
                    None,
                    None,
                );
                self.host.end_frame();

                let root = div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(12.0))
                    .child(crate::devtools::track_node_bounds_with_hub(
                        div()
                            .w(px(220.0))
                            .h(px(36.0))
                            .child(Input::new(&user_state))
                            .into_any_element(),
                        "page:Login#user",
                        Some("user-input"),
                        "Input",
                        None,
                        Arc::clone(&self.hub),
                    ))
                    .child(crate::devtools::track_node_bounds_with_hub(
                        div()
                            .w(px(220.0))
                            .h(px(36.0))
                            .child(Input::new(&pw_state))
                            .into_any_element(),
                        "page:Login#pw",
                        Some("pw-input"),
                        "Input",
                        None,
                        Arc::clone(&self.hub),
                    ))
                    .into_any_element();

                wrap_root_with_recorder_for_window(root, Arc::clone(&self.hub), "main")
            }
        }

        let hub = DevToolsHub::new("gpui", "Secret Redaction Test", "{}");
        hub.start_recording(RecorderConfig {
            fps: 30,
            show_overlay: true,
            ..RecorderConfig::default()
        });

        let mut cx = TestAppContext::single();
        cx.update(gpui_component::init);
        let view_hub = Arc::clone(&hub);
        let (view, visual_cx) = cx.add_window_view(|_window, _cx| LoginHarness {
            hub: view_hub,
            host: crate::widgets::InputHost::new(),
            username: String::new(),
            password: String::new(),
        });
        visual_cx.run_until_parked();

        // Plaintext username input records normally.
        visual_cx.update(|window, app| {
            view.update(app, |this, cx| {
                assert!(this.host.focus_by_id("user", window, cx));
            });
            inject_input(
                window,
                app,
                DevToolsInputEvent::KeyDown {
                    key: "a".to_string(),
                    modifiers: Vec::new(),
                    text: None,
                },
            );
        });
        visual_cx.run_until_parked();

        // Focus `<Input secure>` and type + InsertText secret password characters.
        visual_cx.update(|window, app| {
            view.update(app, |this, cx| {
                assert!(this.host.focus_by_id("pw", window, cx));
            });
            window.refresh();
        });
        visual_cx.run_until_parked();

        visual_cx.update(|window, app| {
            for ch in ["s", "3", "c"] {
                inject_input(
                    window,
                    app,
                    DevToolsInputEvent::KeyDown {
                        key: ch.to_string(),
                        modifiers: Vec::new(),
                        text: None,
                    },
                );
                inject_input(
                    window,
                    app,
                    DevToolsInputEvent::KeyUp {
                        key: ch.to_string(),
                        modifiers: Vec::new(),
                    },
                );
            }
            inject_input(
                window,
                app,
                DevToolsInputEvent::InsertText {
                    text: "r3t-pw".to_string(),
                },
            );
            inject_input(
                window,
                app,
                DevToolsInputEvent::KeyDown {
                    key: "Enter".to_string(),
                    modifiers: Vec::new(),
                    text: None,
                },
            );
        });
        visual_cx.run_until_parked();

        // InputState itself received the full secret password!
        visual_cx.update(|_, app| {
            assert_eq!(view.read(app).password, "s3cr3t-pw");
        });

        // Live key-HUD badges MUST contain REDACTED_SECRET_INPUT and zero secret characters!
        let overlay = hub.live_pointer_overlay();
        let hud_labels: Vec<&str> = overlay
            .recent_keys
            .iter()
            .map(|b| b.label.as_str())
            .collect();
        assert!(hud_labels.contains(&REDACTED_SECRET_INPUT));
        for leaked in ["s", "3", "c", "r3t-pw", "s3cr3t-pw"] {
            assert!(
                !hud_labels.iter().any(|label| label.contains(leaked)),
                "key HUD leaked secret `{leaked}` in {hud_labels:?}"
            );
        }

        // Exported `.draki-trace.json` bundle MUST redact all secret keystrokes while preserving Enter.
        let trace = hub.export_trace_bundle();
        let trace_json = serde_json::to_string(&trace).expect("serialize trace bundle");
        assert!(!trace_json.contains("s3cr3t-pw"));
        assert!(!trace_json.contains("r3t-pw"));
        assert!(trace.events.iter().any(|ev| matches!(
            &ev.event,
            RecordedInputKind::KeyDown { key, .. } if key == REDACTED_SECRET_INPUT
        )));
        assert!(trace.events.iter().any(|ev| matches!(
            &ev.event,
            RecordedInputKind::KeyDown { key, .. } if key == "enter"
        )));
    }
}
