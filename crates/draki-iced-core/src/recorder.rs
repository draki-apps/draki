//! Iced 0.14 test recorder integration: input event tracking, non-blocking GPU pointer trail
//! and click ripple overlay canvas, and zero-permission GPU framebuffer screenshot capture.

use std::sync::Arc;
use std::time::{Duration, Instant};

use draki_devtools::{
    DevToolsHub, DevToolsInputEvent, LivePointerTrailState, PendingScreenshotRequest, PointerButton,
};
use iced::widget::canvas;

const SCROLL_LINE_PIXELS: f32 = 24.0;
const TRAIL_LIFETIME_MS: f32 = draki_devtools::recorder::TRAIL_LIFETIME_MS as f32;
const RIPPLE_LIFETIME_MS: f32 = draki_devtools::recorder::RIPPLE_LIFETIME_MS as f32;
const KEY_HUD_LIFETIME_MS: f32 = draki_devtools::recorder::KEY_BADGE_LIFETIME_MS as f32;

const COLOR_CYAN: iced::Color = iced::Color::from_rgb(
    0x38 as f32 / 255.0,
    0xbd as f32 / 255.0,
    0xf8 as f32 / 255.0,
);
const COLOR_AMBER: iced::Color = iced::Color::from_rgb(
    0xf5 as f32 / 255.0,
    0x9e as f32 / 255.0,
    0x0b as f32 / 255.0,
);
const COLOR_VIOLET: iced::Color = iced::Color::from_rgb(
    0xa7 as f32 / 255.0,
    0x8b as f32 / 255.0,
    0xfa as f32 / 255.0,
);
const COLOR_EMERALD: iced::Color = iced::Color::from_rgb(
    0x34 as f32 / 255.0,
    0xd3 as f32 / 255.0,
    0x99 as f32 / 255.0,
);
const COLOR_REC_RED: iced::Color = iced::Color::from_rgb(
    0xef as f32 / 255.0,
    0x44 as f32 / 255.0,
    0x44 as f32 / 255.0,
);
const COLOR_HUD_BG: iced::Color = iced::Color::from_rgb(
    0x0f as f32 / 255.0,
    0x17 as f32 / 255.0,
    0x2a as f32 / 255.0,
);
const COLOR_HUD_CHIP: iced::Color = iced::Color::from_rgb(
    0x1e as f32 / 255.0,
    0x29 as f32 / 255.0,
    0x3b as f32 / 255.0,
);
const COLOR_HUD_BORDER: iced::Color = iced::Color::from_rgb(
    0x94 as f32 / 255.0,
    0xa3 as f32 / 255.0,
    0xb8 as f32 / 255.0,
);
const COLOR_HUD_TEXT: iced::Color = iced::Color::from_rgb(
    0xf8 as f32 / 255.0,
    0xfa as f32 / 255.0,
    0xfc as f32 / 255.0,
);

/// Tracks the latest cursor position, active keyboard modifiers, and focused secure-input state
/// across Iced runtime events so mouse clicks, wheel scrolls, and key presses carry complete
/// context while redacting password keystrokes.
#[derive(Debug, Default, Clone)]
pub struct IcedInputTracker {
    last_cursor: (f32, f32),
    modifiers: iced::keyboard::Modifiers,
    focused_input_masked: bool,
}

impl IcedInputTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_cursor(&self) -> (f32, f32) {
        self.last_cursor
    }

    pub fn modifiers(&self) -> iced::keyboard::Modifiers {
        self.modifiers
    }

    /// Marks whether a masked (`<Input secure>`) field currently holds focus.
    #[inline]
    pub fn set_focused_input_masked(&mut self, masked: bool) {
        self.focused_input_masked = masked;
    }

    /// Returns `true` when a masked (`<Input secure>`) field currently holds focus.
    #[inline]
    pub fn is_focused_input_masked(&self) -> bool {
        self.focused_input_masked
    }
}

fn map_mouse_button(button: iced::mouse::Button) -> PointerButton {
    match button {
        iced::mouse::Button::Left => PointerButton::Left,
        iced::mouse::Button::Right => PointerButton::Right,
        iced::mouse::Button::Middle => PointerButton::Middle,
        iced::mouse::Button::Back
        | iced::mouse::Button::Forward
        | iced::mouse::Button::Other(_) => PointerButton::Other,
    }
}

fn format_modifiers(modifiers: iced::keyboard::Modifiers) -> Vec<String> {
    let mut out = Vec::with_capacity(4);
    if modifiers.logo() {
        out.push("Cmd".to_string());
    }
    if modifiers.control() {
        out.push("Ctrl".to_string());
    }
    if modifiers.alt() {
        out.push("Alt".to_string());
    }
    if modifiers.shift() {
        out.push("Shift".to_string());
    }
    out
}

fn format_iced_key(key: &iced::keyboard::Key) -> Option<String> {
    match key {
        iced::keyboard::Key::Named(named) => {
            use iced::keyboard::key::Named;
            let label = match named {
                Named::Super | Named::Meta => "Cmd".to_string(),
                Named::Control => "Ctrl".to_string(),
                other => format!("{other:?}"),
            };
            Some(label)
        }
        iced::keyboard::Key::Character(ch) => match ch.as_str() {
            " " => Some("Space".to_string()),
            "\r" | "\n" => Some("Enter".to_string()),
            "\t" => Some("Tab".to_string()),
            "\u{1b}" => Some("Escape".to_string()),
            "\u{8}" | "\u{7f}" => Some("Backspace".to_string()),
            raw if raw.chars().any(|c| !c.is_control()) => Some(raw.to_string()),
            _ => None,
        },
        iced::keyboard::Key::Unidentified => None,
    }
}

/// Records a raw [`iced::Event`] into `hub` while keeping `tracker`'s cursor and modifier state
/// synchronized.
///
/// Returns `true` when the event is a tracked mouse or keyboard input event and recording or the
/// live pointer overlay is active.
pub fn record_iced_event(
    tracker: &mut IcedInputTracker,
    event: &iced::Event,
    hub: &DevToolsHub,
) -> bool {
    let active = hub.is_recording() || hub.is_overlay_enabled();
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            if !position.x.is_finite() || !position.y.is_finite() {
                return false;
            }
            tracker.last_cursor = (position.x, position.y);
            if active {
                hub.record_pointer_move(position.x, position.y);
                true
            } else {
                false
            }
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(button)) => {
            if !active {
                return false;
            }
            let (x, y) = tracker.last_cursor;
            hub.record_pointer_down(x, y, map_mouse_button(*button), None);
            true
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(button)) => {
            if !active {
                return false;
            }
            let (x, y) = tracker.last_cursor;
            hub.record_pointer_up(x, y, map_mouse_button(*button));
            true
        }
        iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta }) => {
            if !active {
                return false;
            }
            let (dx, dy) = match *delta {
                iced::mouse::ScrollDelta::Lines { x, y } => {
                    (x * SCROLL_LINE_PIXELS, y * SCROLL_LINE_PIXELS)
                }
                iced::mouse::ScrollDelta::Pixels { x, y } => (x, y),
            };
            let (x, y) = tracker.last_cursor;
            hub.record_pointer_scroll(x, y, dx, dy);
            true
        }
        iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
            tracker.modifiers = *modifiers;
            false
        }
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key,
            modifiers,
            text,
            ..
        }) => {
            // Trust the key event. An empty modifier set is authoritative, not a missing update.
            tracker.modifiers = *modifiers;
            let effective_modifiers = *modifiers;
            if !active {
                return false;
            }
            let masked = tracker.focused_input_masked || hub.is_focused_input_masked();
            if let Some(label) = format_iced_key(key) {
                let mods = format_modifiers(effective_modifiers);
                if masked {
                    if let Some((redacted_key, redacted_mods)) =
                        draki_devtools::redact_masked_key_event(
                            &label,
                            &mods,
                            text.as_ref().map(|s| s.as_str()),
                        )
                    {
                        hub.record_key_down(redacted_key, redacted_mods);
                        true
                    } else {
                        false
                    }
                } else {
                    hub.record_key_down(label, mods);
                    true
                }
            } else if masked && text.as_ref().is_some_and(|s| !s.is_empty()) {
                hub.record_key_down(
                    draki_devtools::REDACTED_SECRET_INPUT.to_string(),
                    Vec::new(),
                );
                true
            } else {
                false
            }
        }
        iced::Event::Keyboard(iced::keyboard::Event::KeyReleased { key, .. }) => {
            if !hub.is_recording() {
                return false;
            }
            let masked = tracker.focused_input_masked || hub.is_focused_input_masked();
            if let Some(label) = format_iced_key(key) {
                if masked {
                    if let Some(redacted) = draki_devtools::redact_masked_key_up(&label) {
                        hub.record_key_up(redacted);
                        true
                    } else {
                        false
                    }
                } else {
                    hub.record_key_up(label);
                    true
                }
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Non-blocking GPU canvas overlay that renders fading pointer trails, expanding click ripples
/// with `#N` badges, a subtle cursor halo, a top-right `REC` badge, and a bottom-center keypress
/// HUD pill without consuming any pointer or keyboard interaction.
#[derive(Debug, Clone)]
pub struct PointerOverlayProgram {
    pub state: LivePointerTrailState,
}

fn ripple_color(button: PointerButton) -> iced::Color {
    match button {
        PointerButton::Left => COLOR_CYAN,
        PointerButton::Right => COLOR_AMBER,
        PointerButton::Middle => COLOR_VIOLET,
        PointerButton::Other => COLOR_EMERALD,
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> canvas::Path {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    canvas::Path::new(|b| {
        b.move_to(iced::Point::new(x + r, y));
        b.line_to(iced::Point::new(x + w - r, y));
        b.bezier_curve_to(
            iced::Point::new(x + w, y),
            iced::Point::new(x + w, y),
            iced::Point::new(x + w, y + r),
        );
        b.line_to(iced::Point::new(x + w, y + h - r));
        b.bezier_curve_to(
            iced::Point::new(x + w, y + h),
            iced::Point::new(x + w, y + h),
            iced::Point::new(x + w - r, y + h),
        );
        b.line_to(iced::Point::new(x + r, y + h));
        b.bezier_curve_to(
            iced::Point::new(x, y + h),
            iced::Point::new(x, y + h),
            iced::Point::new(x, y + h - r),
        );
        b.line_to(iced::Point::new(x, y + r));
        b.bezier_curve_to(
            iced::Point::new(x, y),
            iced::Point::new(x, y),
            iced::Point::new(x + r, y),
        );
        b.close();
    })
}

fn bold_font() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Bold,
        ..crate::DEFAULT_FONT
    }
}

fn draw_trail(frame: &mut canvas::Frame, state: &LivePointerTrailState) {
    if state.trail.len() < 2 {
        return;
    }
    for pair in state.trail.windows(2) {
        let p0 = pair[0];
        let p1 = pair[1];
        if !p0.x.is_finite() || !p0.y.is_finite() || !p1.x.is_finite() || !p1.y.is_finite() {
            continue;
        }
        let avg_age = (p0.age_ms.saturating_add(p1.age_ms)) as f32 * 0.5;
        if avg_age > TRAIL_LIFETIME_MS {
            continue;
        }
        let life = (1.0 - avg_age / TRAIL_LIFETIME_MS).clamp(0.0, 1.0);
        let width = 1.0 + 3.0 * life;
        let alpha = life * life * 0.85;
        let seg = canvas::Path::line(iced::Point::new(p0.x, p0.y), iced::Point::new(p1.x, p1.y));
        frame.stroke(
            &seg,
            canvas::Stroke::default()
                .with_color(COLOR_CYAN.scale_alpha(alpha))
                .with_width(width)
                .with_line_cap(canvas::LineCap::Round)
                .with_line_join(canvas::LineJoin::Round),
        );
    }
}

fn draw_ripples(frame: &mut canvas::Frame, size: iced::Size, state: &LivePointerTrailState) {
    for ripple in &state.ripples {
        if !ripple.x.is_finite()
            || !ripple.y.is_finite()
            || ripple.age_ms as f32 > RIPPLE_LIFETIME_MS
        {
            continue;
        }
        let progress = (ripple.age_ms as f32 / RIPPLE_LIFETIME_MS).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - progress).powi(3);
        let fade = 1.0 - progress;
        let color = ripple_color(ripple.button);
        let center = iced::Point::new(ripple.x, ripple.y);

        let outer_radius = 6.0 + 26.0 * eased;
        let ring_path = canvas::Path::circle(center, outer_radius);
        frame.fill(&ring_path, color.scale_alpha(0.14 * fade));
        frame.stroke(
            &ring_path,
            canvas::Stroke::default()
                .with_color(color.scale_alpha(0.92 * fade))
                .with_width(2.6 * (1.0 - 0.35 * progress)),
        );

        let dot_radius = 4.5 * (1.0 - 0.45 * progress);
        let dot_path = canvas::Path::circle(center, dot_radius);
        frame.fill(&dot_path, color.scale_alpha(0.95 * fade));

        let label = format!("#{}", ripple.click_index);
        let badge_w = (label.len() as f32 * 6.4 + 10.0).max(24.0);
        let badge_h = 16.0;
        let bx = (ripple.x + 12.0).clamp(4.0, (size.width - badge_w - 4.0).max(4.0));
        let by = (ripple.y - 20.0).clamp(4.0, (size.height - badge_h - 4.0).max(4.0));
        let pill = rounded_rect_path(bx, by, badge_w, badge_h, 8.0);
        frame.fill(&pill, COLOR_HUD_BG.scale_alpha(0.86 * fade));
        frame.stroke(
            &pill,
            canvas::Stroke::default()
                .with_color(color.scale_alpha(0.85 * fade))
                .with_width(1.0),
        );
        frame.fill_text(canvas::Text {
            content: label,
            position: iced::Point::new(bx + badge_w * 0.5, by + badge_h * 0.5),
            color: COLOR_HUD_TEXT.scale_alpha(fade),
            size: 10.0.into(),
            font: bold_font(),
            align_x: iced::alignment::Horizontal::Center.into(),
            align_y: iced::alignment::Vertical::Center,
            ..Default::default()
        });
    }
}

fn draw_cursor_halo(frame: &mut canvas::Frame, state: &LivePointerTrailState) {
    let Some((cx, cy)) = state.cursor else {
        return;
    };
    if !cx.is_finite() || !cy.is_finite() {
        return;
    }
    let center = iced::Point::new(cx, cy);
    let halo = canvas::Path::circle(center, 11.0);
    frame.fill(&halo, COLOR_CYAN.scale_alpha(0.12));
    frame.stroke(
        &halo,
        canvas::Stroke::default()
            .with_color(COLOR_CYAN.scale_alpha(0.65))
            .with_width(1.5),
    );
    let dot = canvas::Path::circle(center, 2.2);
    frame.fill(&dot, COLOR_HUD_TEXT.scale_alpha(0.85));
}

fn draw_rec_pill(frame: &mut canvas::Frame, size: iced::Size) {
    let pill_w = 58.0;
    let pill_h = 24.0;
    let margin = 12.0;
    let px = (size.width - pill_w - margin).max(4.0);
    let py = margin.min((size.height - pill_h - 4.0).max(4.0));
    let pill = rounded_rect_path(px, py, pill_w, pill_h, 12.0);
    frame.fill(&pill, COLOR_HUD_BG.scale_alpha(0.88));
    frame.stroke(
        &pill,
        canvas::Stroke::default()
            .with_color(COLOR_REC_RED.scale_alpha(0.82))
            .with_width(1.2),
    );
    let dot = canvas::Path::circle(iced::Point::new(px + 13.0, py + pill_h * 0.5), 4.0);
    frame.fill(&dot, COLOR_REC_RED);
    frame.fill_text(canvas::Text {
        content: "REC".to_string(),
        position: iced::Point::new(px + 22.0, py + pill_h * 0.5),
        color: COLOR_HUD_TEXT,
        size: 11.0.into(),
        font: bold_font(),
        align_y: iced::alignment::Vertical::Center,
        ..Default::default()
    });
}

fn draw_key_hud(frame: &mut canvas::Frame, size: iced::Size, state: &LivePointerTrailState) {
    let active_keys: Vec<(&str, f32)> = state
        .recent_keys
        .iter()
        .filter_map(|k| {
            let trimmed = k.label.trim();
            if trimmed.is_empty() || k.age_ms as f32 > KEY_HUD_LIFETIME_MS {
                return None;
            }
            let alpha = (1.0 - k.age_ms as f32 / KEY_HUD_LIFETIME_MS).clamp(0.0, 1.0);
            Some((trimmed, alpha))
        })
        .collect();
    if active_keys.is_empty() {
        return;
    }

    let container_alpha = active_keys.iter().map(|(_, a)| *a).fold(0.0_f32, f32::max);
    let gap = 6.0;
    let pad_x = 8.0;
    let chip_widths: Vec<f32> = active_keys
        .iter()
        .map(|(label, _)| (label.chars().count() as f32 * 7.2 + 16.0).max(28.0))
        .collect();
    let content_w: f32 =
        chip_widths.iter().sum::<f32>() + gap * (active_keys.len().saturating_sub(1)) as f32;
    let max_pill_w = (size.width - 16.0).max(40.0);
    let pill_w = (content_w + pad_x * 2.0).min(max_pill_w);
    let pill_h = 32.0;
    let px = ((size.width - pill_w) * 0.5).max(8.0);
    let py = (size.height - pill_h - 18.0).max(8.0);

    let outer = rounded_rect_path(px, py, pill_w, pill_h, 10.0);
    frame.fill(&outer, COLOR_HUD_BG.scale_alpha(0.84 * container_alpha));
    frame.stroke(
        &outer,
        canvas::Stroke::default()
            .with_color(COLOR_HUD_BORDER.scale_alpha(0.32 * container_alpha))
            .with_width(1.0),
    );

    let mut cx = px + pad_x;
    let right_limit = px + pill_w - pad_x;
    for ((label, alpha), chip_w) in active_keys.iter().zip(chip_widths) {
        if cx + chip_w > right_limit + 0.5 {
            break;
        }
        let chip = rounded_rect_path(cx, py + 5.0, chip_w, 22.0, 6.0);
        frame.fill(&chip, COLOR_HUD_CHIP.scale_alpha(0.92 * alpha));
        frame.stroke(
            &chip,
            canvas::Stroke::default()
                .with_color(COLOR_HUD_BORDER.scale_alpha(0.45 * alpha))
                .with_width(1.0),
        );
        frame.fill_text(canvas::Text {
            content: (*label).to_string(),
            position: iced::Point::new(cx + chip_w * 0.5, py + pill_h * 0.5),
            color: COLOR_HUD_TEXT.scale_alpha(*alpha),
            size: 11.5.into(),
            font: bold_font(),
            align_x: iced::alignment::Horizontal::Center.into(),
            align_y: iced::alignment::Vertical::Center,
            ..Default::default()
        });
        cx += chip_w + gap;
    }
}

impl<Message> canvas::Program<Message> for PointerOverlayProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return Vec::new();
        }
        let size = bounds.size();
        let mut frame = canvas::Frame::new(renderer, size);

        if self.state.overlay_enabled {
            draw_trail(&mut frame, &self.state);
            draw_ripples(&mut frame, size, &self.state);
            draw_cursor_halo(&mut frame, &self.state);
            draw_key_hud(&mut frame, size, &self.state);
        }
        if self.state.recording {
            draw_rec_pill(&mut frame, size);
        }

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        _bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> iced::mouse::Interaction {
        iced::mouse::Interaction::None
    }
}

/// Stacks a non-blocking [`PointerOverlayProgram`] canvas over `content` while recording or the
/// live pointer overlay is active. Returns `content` untouched (zero widget overhead) otherwise.
pub fn wrap_with_pointer_overlay<'a, M: 'a>(
    content: iced::Element<'a, M>,
    hub: &DevToolsHub,
) -> iced::Element<'a, M> {
    if !hub.is_overlay_enabled() && !hub.is_recording() {
        return content;
    }
    let state = hub.live_pointer_overlay();
    iced::widget::stack![
        content,
        iced::widget::canvas(PointerOverlayProgram { state })
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
    ]
    .into()
}

/// Returns `true` when window frame ticks should stay subscribed so recording captures at full
/// cadence or active pointer trail/ripple/key-HUD fade animations remain smooth.
pub fn needs_overlay_redraw(hub: &DevToolsHub) -> bool {
    if hub.is_recording() {
        return true;
    }
    if !hub.is_overlay_enabled() {
        return false;
    }
    let state = hub.live_pointer_overlay();
    !state.trail.is_empty() || !state.ripples.is_empty() || !state.recent_keys.is_empty()
}

/// Creates a zero-permission GPU framebuffer screenshot [`iced::Task`] via
/// [`iced::window::screenshot`], falling back to [`iced::window::oldest`] when `primary_window`
/// is `None`.
pub fn capture_frame_task<M: Send + 'static>(
    primary_window: Option<iced::window::Id>,
    map: fn(iced::window::Screenshot) -> M,
) -> iced::Task<M> {
    match primary_window {
        Some(id) => iced::window::screenshot(id).map(map),
        None => iced::window::oldest().then(move |opt| match opt {
            Some(id) => iced::window::screenshot(id).map(map),
            None => iced::Task::none(),
        }),
    }
}

fn checked_window_screenshot_task<M: Send + 'static>(
    id: iced::window::Id,
    hub: Arc<DevToolsHub>,
    sync: Arc<crate::devtools::IcedSurfaceSync>,
    token: crate::devtools::SurfaceCleanToken,
    on_captured: fn(iced::window::Screenshot) -> M,
    on_skipped: fn() -> M,
) -> iced::Task<M> {
    let (clean_tx, clean_rx) = iced::futures::channel::oneshot::channel::<bool>();
    let verify_task = iced::window::run(id, move |_win| {
        let _ = clean_tx.send(sync.is_clean_at(&hub, token));
    })
    .discard();
    let mut rx_slot = Some(clean_rx);
    let shot_task = iced::window::screenshot(id).then(move |shot| {
        let Some(rx) = rx_slot.take() else {
            return iced::Task::done(on_skipped());
        };
        crate::perform_boxed_if_large(rx, move |res| {
            if matches!(res, Ok(true)) {
                on_captured(shot)
            } else {
                on_skipped()
            }
        })
    });
    iced::Task::batch([verify_task, shot_task])
}

/// Captures a GPU framebuffer screenshot only if `sync` remains draw-clean at `token` through
/// `iced_winit`'s `AboutToWait` view/layout rebuild right up to `compositor.screenshot`.
///
/// When a same-batch message, widget invalidation, window resize, or [`DevToolsHub`] visual
/// mutation dirties the surface before `compositor.screenshot` runs, emits `on_skipped()` so the
/// caller drops the stale capture and retries immediately after the next `RedrawRequested`.
pub fn capture_checked_frame_task<M: Send + 'static>(
    primary_window: Option<iced::window::Id>,
    hub: Arc<DevToolsHub>,
    sync: Arc<crate::devtools::IcedSurfaceSync>,
    token: crate::devtools::SurfaceCleanToken,
    on_captured: fn(iced::window::Screenshot) -> M,
    on_skipped: fn() -> M,
) -> iced::Task<M> {
    match primary_window {
        Some(id) => checked_window_screenshot_task(id, hub, sync, token, on_captured, on_skipped),
        None => iced::window::oldest().then(move |opt| match opt {
            Some(id) => {
                if !sync.is_clean_at(&hub, token) {
                    return iced::Task::done(on_skipped());
                }
                checked_window_screenshot_task(
                    id,
                    Arc::clone(&hub),
                    Arc::clone(&sync),
                    token,
                    on_captured,
                    on_skipped,
                )
            }
            None => iced::Task::done(on_skipped()),
        }),
    }
}

/// Downsamples an [`iced::window::Screenshot`] to logical pixels when HiDPI scaling is active,
/// returning `(width, height, rgba_bytes)`.
fn logical_screenshot_rgba(shot: &iced::window::Screenshot) -> (u32, u32, Vec<u8>) {
    if shot.scale_factor.is_finite() && shot.scale_factor > 1.01 {
        let dst_w = ((shot.size.width as f32) / shot.scale_factor)
            .round()
            .max(1.0) as u32;
        let dst_h = ((shot.size.height as f32) / shot.scale_factor)
            .round()
            .max(1.0) as u32;
        if let Ok(scaled) = draki_devtools::downsample_rgba(
            shot.size.width,
            shot.size.height,
            &shot.rgba,
            dst_w,
            dst_h,
        ) {
            return (dst_w, dst_h, scaled);
        }
    }
    (shot.size.width, shot.size.height, shot.rgba.to_vec())
}

/// Encodes an [`iced::window::Screenshot`] to logical-dimension PNG bytes for on-demand
/// `GET /api/screenshot` responses.
pub fn encode_screenshot_png(shot: &iced::window::Screenshot) -> Result<Vec<u8>, String> {
    let (w, h, rgba) = logical_screenshot_rgba(shot);
    draki_devtools::encode_rgba_to_png(w, h, &rgba)
}

/// Offloads HiDPI RGBA downsampling, PNG compression, and Base64 encoding of an
/// [`iced::window::Screenshot`] onto `hub`'s background FIFO frame encoder so the Iced UI
/// thread never blocks during video recording.
pub fn record_screenshot(shot: &iced::window::Screenshot, hub: &DevToolsHub) {
    if !hub.is_recording() {
        return;
    }
    hub.record_frame_rgba_scaled_off_thread(
        shot.size.width,
        shot.size.height,
        shot.scale_factor,
        shot.rgba.to_vec(),
    );
}

/// Fulfills pending on-demand `StateApi.screenshot` requests targeting `window_label` using a
/// single zero-permission GPU framebuffer capture via [`iced::window::screenshot`] and
/// off-thread PNG encoding on `hub.export_coordinator()`.
pub fn fulfill_screenshot_requests_task<M: Send + 'static>(
    window_id: Option<iced::window::Id>,
    requests: Vec<PendingScreenshotRequest>,
    hub: Arc<DevToolsHub>,
    window_label: String,
    map_noop: fn() -> M,
) -> iced::Task<M> {
    if requests.is_empty() {
        return iced::Task::none();
    }
    let Some(id) = window_id else {
        for req in requests {
            req.respond(Err(format!("window `{window_label}` is not open")));
        }
        return iced::Task::none();
    };
    let reqs = Arc::new(std::sync::Mutex::new(Some(requests)));
    iced::window::screenshot(id).then(move |shot| {
        let (done_tx, done_rx) = iced::futures::channel::oneshot::channel::<()>();
        let payload = Arc::new(std::sync::Mutex::new(Some((shot, done_tx))));
        let worker_payload = Arc::clone(&payload);
        let worker_reqs = Arc::clone(&reqs);
        let worker_hub = Arc::clone(&hub);
        let worker_label = window_label.clone();
        let submitted = hub
            .export_coordinator()
            .submit_queued(None, move |_cancel| {
                if let Some((shot, done_tx)) = worker_payload
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                {
                    let encoded = encode_screenshot_png(&shot);
                    if let Ok(ref png) = encoded {
                        worker_hub.set_window_screenshot_png(&worker_label, png.clone());
                    }
                    if let Some(pending) =
                        worker_reqs.lock().unwrap_or_else(|e| e.into_inner()).take()
                    {
                        for req in pending {
                            req.respond(encoded.clone());
                        }
                    }
                    let _ = done_tx.send(());
                }
                Ok(())
            });
        if submitted.is_err()
            && let Some((shot, done_tx)) = payload.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            let encoded = encode_screenshot_png(&shot);
            if let Ok(ref png) = encoded {
                hub.set_window_screenshot_png(&window_label, png.clone());
            }
            if let Some(pending) = reqs.lock().unwrap_or_else(|e| e.into_inner()).take() {
                for req in pending {
                    req.respond(encoded.clone());
                }
            }
            let _ = done_tx.send(());
        }
        iced::Task::perform(done_rx, move |_| map_noop())
    })
}

/// Expands a high-level click into atomic `MouseMove -> MouseDown -> MouseUp` input events.
pub fn build_click_events(x: f32, y: f32, button: PointerButton) -> Vec<DevToolsInputEvent> {
    if !x.is_finite() || !y.is_finite() {
        return Vec::new();
    }
    vec![
        DevToolsInputEvent::MouseMove { x, y },
        DevToolsInputEvent::MouseDown { x, y, button },
        DevToolsInputEvent::MouseUp { x, y, button },
    ]
}

/// Expands a high-level `TypeInto` operation into atomic click, optional select-all + backspace,
/// and UTF-8 `InsertText` input events.
pub fn build_type_into_events(
    click_pos: Option<(f32, f32)>,
    text: String,
    clear: bool,
) -> Vec<DevToolsInputEvent> {
    let mut events = Vec::new();
    if let Some((x, y)) = click_pos {
        events.extend(build_click_events(x, y, PointerButton::Left));
    }
    if clear {
        let select_all_mod = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        events.push(DevToolsInputEvent::KeyDown {
            key: "a".to_string(),
            modifiers: vec![select_all_mod.to_string()],
            text: None,
        });
        events.push(DevToolsInputEvent::KeyUp {
            key: "a".to_string(),
            modifiers: vec![select_all_mod.to_string()],
        });
        events.push(DevToolsInputEvent::KeyDown {
            key: "backspace".to_string(),
            modifiers: Vec::new(),
            text: None,
        });
        events.push(DevToolsInputEvent::KeyUp {
            key: "backspace".to_string(),
            modifiers: Vec::new(),
        });
    }
    if !text.is_empty() {
        events.push(DevToolsInputEvent::InsertText { text });
    }
    events
}

/// Dispatches an ordered sequence of synthetic [`DevToolsInputEvent`]s directly to the specified
/// Iced application window across macOS (`NSView`), Windows (`PostMessageW`), and Linux X11
/// (`XSendEvent`).
pub fn inject_input_sequence_task<M: Send + 'static>(
    target_window: Option<iced::window::Id>,
    events: Vec<DevToolsInputEvent>,
    map_noop: fn() -> M,
) -> iced::Task<M> {
    if events.is_empty() {
        return iced::Task::none();
    }
    let run_on = move |id: iced::window::Id| {
        let batch = events.clone();
        iced::window::run(id, move |win| {
            dispatch_window_input_sequence(win, batch);
        })
        .map(move |()| map_noop())
    };
    match target_window {
        Some(id) => run_on(id),
        None => iced::window::oldest().then(move |opt| match opt {
            Some(id) => run_on(id),
            None => iced::Task::none(),
        }),
    }
}

/// Dispatches a single synthetic [`DevToolsInputEvent`] to `target_window` (or the oldest open
/// window when `None`) across macOS, Windows, and Linux X11.
pub fn inject_input_task<M: Send + 'static>(
    target_window: Option<iced::window::Id>,
    event: DevToolsInputEvent,
    map_noop: fn() -> M,
) -> iced::Task<M> {
    inject_input_sequence_task(target_window, vec![event], map_noop)
}

/// Bounded per-window queue of synthetic [`DevToolsInputEvent`]s drained inside
/// `FrameBoundsScope::update` so high-level DevTools commands (`click_node`, `type_into`, and
/// non-macOS `inject_input`) execute deterministically in-process without XInput2/Win32 cursor races.
const MAX_SYNTHETIC_WINDOWS: usize = 64;
const MAX_SYNTHETIC_EVENTS_PER_WINDOW: usize = 256;

type SyntheticQueueMap =
    std::collections::HashMap<(usize, String), std::collections::VecDeque<DevToolsInputEvent>>;

fn synthetic_queues() -> &'static std::sync::Mutex<SyntheticQueueMap> {
    static QUEUES: std::sync::OnceLock<std::sync::Mutex<SyntheticQueueMap>> =
        std::sync::OnceLock::new();
    QUEUES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn hub_queue_key(hub: &DevToolsHub) -> usize {
    std::ptr::from_ref(hub) as usize
}

/// Enqueues synthetic [`DevToolsInputEvent`]s to be dispatched directly into `window_label`'s
/// Iced widget tree on its next `FrameBoundsScope::update` pass.
pub fn enqueue_synthetic_window_events(
    hub: &DevToolsHub,
    window_label: &str,
    events: Vec<DevToolsInputEvent>,
) {
    if events.is_empty() {
        return;
    }
    let normalized = {
        let trimmed = window_label.trim();
        if trimmed.is_empty() {
            draki_runtime::PRIMARY_WINDOW_LABEL.to_string()
        } else {
            trimmed.to_string()
        }
    };
    let key = (hub_queue_key(hub), normalized);
    {
        let mut map = synthetic_queues()
            .lock()
            .expect("iced synthetic input queue mutex poisoned");
        if !map.contains_key(&key) && map.len() >= MAX_SYNTHETIC_WINDOWS {
            map.retain(|_, q| !q.is_empty());
            if map.len() >= MAX_SYNTHETIC_WINDOWS
                && let Some(first_key) = map.keys().next().cloned()
            {
                map.remove(&first_key);
            }
        }
        let queue = map.entry(key).or_default();
        for ev in events {
            if queue.len() >= MAX_SYNTHETIC_EVENTS_PER_WINDOW {
                queue.pop_front();
            }
            queue.push_back(ev);
        }
    }
}

/// Drains all queued synthetic [`DevToolsInputEvent`]s for `(hub, window_label)`.
pub fn drain_synthetic_window_events(
    hub: &DevToolsHub,
    window_label: &str,
) -> Vec<DevToolsInputEvent> {
    let normalized = {
        let trimmed = window_label.trim();
        if trimmed.is_empty() {
            draki_runtime::PRIMARY_WINDOW_LABEL
        } else {
            trimmed
        }
    };
    let mut map = synthetic_queues()
        .lock()
        .expect("iced synthetic input queue mutex poisoned");
    let Some(queue) = map.remove(&(hub_queue_key(hub), normalized.to_string())) else {
        return Vec::new();
    };
    queue.into_iter().collect()
}

/// Removes all queued synthetic events associated with `hub` when an `IcedDevTools` drops.
pub fn clear_synthetic_hub_events(hub: &DevToolsHub) {
    let target = hub_queue_key(hub);
    let mut map = synthetic_queues()
        .lock()
        .expect("iced synthetic input queue mutex poisoned");
    map.retain(|(hub_id, _), _| *hub_id != target);
}

fn map_pointer_to_iced_button(button: PointerButton) -> iced::mouse::Button {
    match button {
        PointerButton::Left | PointerButton::Other => iced::mouse::Button::Left,
        PointerButton::Right => iced::mouse::Button::Right,
        PointerButton::Middle => iced::mouse::Button::Middle,
    }
}

fn parse_iced_modifiers(raw_mods: &[String]) -> iced::keyboard::Modifiers {
    let mut mods = iced::keyboard::Modifiers::empty();
    for raw in raw_mods {
        match raw.trim().to_ascii_lowercase().as_str() {
            "shift" => mods |= iced::keyboard::Modifiers::SHIFT,
            "ctrl" | "control" => mods |= iced::keyboard::Modifiers::CTRL,
            "alt" | "opt" | "option" => mods |= iced::keyboard::Modifiers::ALT,
            "cmd" | "command" | "meta" | "super" | "win" | "logo" => {
                mods |= iced::keyboard::Modifiers::LOGO;
            }
            "secondary" => mods |= iced::keyboard::Modifiers::COMMAND,
            _ => {}
        }
    }
    mods
}

fn parse_iced_key(raw: &str) -> Option<(iced::keyboard::Key, iced::keyboard::key::Physical)> {
    use iced::keyboard::Key;
    use iced::keyboard::key::{Code, Named, NativeCode, Physical};

    if raw == " " {
        return Some((Key::Named(Named::Space), Physical::Code(Code::Space)));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let unnamed = Physical::Unidentified(NativeCode::Unidentified);
    let named = match trimmed.to_ascii_lowercase().as_str() {
        "backspace" | "back_space" => Some((Named::Backspace, Physical::Code(Code::Backspace))),
        "delete" | "del" => Some((Named::Delete, Physical::Code(Code::Delete))),
        "enter" | "return" => Some((Named::Enter, Physical::Code(Code::Enter))),
        "tab" => Some((Named::Tab, Physical::Code(Code::Tab))),
        "escape" | "esc" => Some((Named::Escape, Physical::Code(Code::Escape))),
        "space" | "spacebar" => Some((Named::Space, Physical::Code(Code::Space))),
        "home" => Some((Named::Home, Physical::Code(Code::Home))),
        "end" => Some((Named::End, Physical::Code(Code::End))),
        "pageup" | "page_up" | "prior" => Some((Named::PageUp, Physical::Code(Code::PageUp))),
        "pagedown" | "page_down" | "next" => {
            Some((Named::PageDown, Physical::Code(Code::PageDown)))
        }
        "left" | "arrowleft" | "arrow_left" => {
            Some((Named::ArrowLeft, Physical::Code(Code::ArrowLeft)))
        }
        "right" | "arrowright" | "arrow_right" => {
            Some((Named::ArrowRight, Physical::Code(Code::ArrowRight)))
        }
        "up" | "arrowup" | "arrow_up" => Some((Named::ArrowUp, Physical::Code(Code::ArrowUp))),
        "down" | "arrowdown" | "arrow_down" => {
            Some((Named::ArrowDown, Physical::Code(Code::ArrowDown)))
        }
        _ => None,
    };
    if let Some((n, phys)) = named {
        return Some((Key::Named(n), phys));
    }
    let phys = if trimmed.len() == 1 {
        match trimmed.as_bytes()[0].to_ascii_lowercase() {
            b'a' => Physical::Code(Code::KeyA),
            b'c' => Physical::Code(Code::KeyC),
            b'v' => Physical::Code(Code::KeyV),
            b'x' => Physical::Code(Code::KeyX),
            b'z' => Physical::Code(Code::KeyZ),
            _ => unnamed,
        }
    } else {
        unnamed
    };
    Some((Key::Character(trimmed.into()), phys))
}

/// Translates synthetic [`DevToolsInputEvent`]s into concrete [`iced::Event`] steps paired with
/// the active logical cursor position for in-process widget tree dispatch.
pub(crate) fn expand_synthetic_iced_events(
    events: &[DevToolsInputEvent],
    cursor: &mut Option<iced::Point>,
    modifiers: &mut iced::keyboard::Modifiers,
) -> Vec<(iced::Event, Option<iced::Point>)> {
    use iced::keyboard::key::{Code, Named, NativeCode, Physical};
    use iced::keyboard::{Event as KeyEv, Key, Location, Modifiers};
    use iced::mouse::{Event as MouseEv, ScrollDelta};

    let mut out = Vec::with_capacity(events.len() * 2);
    let sync_mods = |target: Modifiers,
                     cur: &mut Modifiers,
                     buf: &mut Vec<(iced::Event, Option<iced::Point>)>,
                     pt: Option<iced::Point>| {
        if *cur != target {
            *cur = target;
            buf.push((iced::Event::Keyboard(KeyEv::ModifiersChanged(target)), pt));
        }
    };

    for event in events {
        match event {
            DevToolsInputEvent::MouseMove { x, y } if x.is_finite() && y.is_finite() => {
                let pt = iced::Point::new(*x, *y);
                *cursor = Some(pt);
                out.push((
                    iced::Event::Mouse(MouseEv::CursorMoved { position: pt }),
                    *cursor,
                ));
            }
            DevToolsInputEvent::MouseDown { x, y, button } if x.is_finite() && y.is_finite() => {
                let pt = iced::Point::new(*x, *y);
                *cursor = Some(pt);
                out.push((
                    iced::Event::Mouse(MouseEv::ButtonPressed(map_pointer_to_iced_button(*button))),
                    *cursor,
                ));
            }
            DevToolsInputEvent::MouseUp { x, y, button } if x.is_finite() && y.is_finite() => {
                let pt = iced::Point::new(*x, *y);
                *cursor = Some(pt);
                out.push((
                    iced::Event::Mouse(MouseEv::ButtonReleased(map_pointer_to_iced_button(
                        *button,
                    ))),
                    *cursor,
                ));
            }
            DevToolsInputEvent::Scroll {
                x,
                y,
                delta_x,
                delta_y,
            } if x.is_finite() && y.is_finite() && delta_x.is_finite() && delta_y.is_finite() => {
                let pt = iced::Point::new(*x, *y);
                *cursor = Some(pt);
                out.push((
                    iced::Event::Mouse(MouseEv::WheelScrolled {
                        delta: ScrollDelta::Lines {
                            x: *delta_x,
                            y: *delta_y,
                        },
                    }),
                    *cursor,
                ));
            }
            DevToolsInputEvent::KeyDown {
                key,
                modifiers: raw_mods,
                text,
            } => {
                let Some((iced_key, physical_key)) = parse_iced_key(key) else {
                    continue;
                };
                let next_mods = parse_iced_modifiers(raw_mods);
                sync_mods(next_mods, modifiers, &mut out, *cursor);
                let has_cmd = next_mods.control() || next_mods.logo() || next_mods.alt();
                let resolved_text = if has_cmd {
                    None
                } else if let Some(explicit) = text.as_deref().filter(|s| !s.is_empty()) {
                    Some(explicit.into())
                } else {
                    match &iced_key {
                        Key::Named(Named::Space) => Some(" ".into()),
                        Key::Character(ch) if ch.chars().count() == 1 => Some(ch.clone()),
                        _ => None,
                    }
                };
                out.push((
                    iced::Event::Keyboard(KeyEv::KeyPressed {
                        key: iced_key.clone(),
                        modified_key: iced_key,
                        physical_key,
                        location: Location::Standard,
                        modifiers: next_mods,
                        text: resolved_text,
                        repeat: false,
                    }),
                    *cursor,
                ));
            }
            DevToolsInputEvent::KeyUp {
                key,
                modifiers: raw_mods,
            } => {
                if let Some((iced_key, physical_key)) = parse_iced_key(key) {
                    out.push((
                        iced::Event::Keyboard(KeyEv::KeyReleased {
                            key: iced_key.clone(),
                            modified_key: iced_key,
                            physical_key,
                            location: Location::Standard,
                            modifiers: *modifiers,
                        }),
                        *cursor,
                    ));
                }
                if !raw_mods.is_empty() {
                    sync_mods(Modifiers::empty(), modifiers, &mut out, *cursor);
                }
            }
            DevToolsInputEvent::InsertText { text } => {
                sync_mods(Modifiers::empty(), modifiers, &mut out, *cursor);
                let unnamed = Physical::Unidentified(NativeCode::Unidentified);
                for ch in text.chars().filter(|c| !c.is_control()) {
                    let (iced_key, phys, txt): (
                        Key,
                        Physical,
                        iced::advanced::graphics::core::SmolStr,
                    ) = if ch == ' ' {
                        (
                            Key::Named(Named::Space),
                            Physical::Code(Code::Space),
                            " ".into(),
                        )
                    } else {
                        let mut buf = [0u8; 4];
                        let s: iced::advanced::graphics::core::SmolStr =
                            ch.encode_utf8(&mut buf).into();
                        (Key::Character(s.clone()), unnamed, s)
                    };
                    out.push((
                        iced::Event::Keyboard(KeyEv::KeyPressed {
                            key: iced_key.clone(),
                            modified_key: iced_key.clone(),
                            physical_key: phys,
                            location: Location::Standard,
                            modifiers: Modifiers::empty(),
                            text: Some(txt),
                            repeat: false,
                        }),
                        *cursor,
                    ));
                    out.push((
                        iced::Event::Keyboard(KeyEv::KeyReleased {
                            key: iced_key.clone(),
                            modified_key: iced_key,
                            physical_key: phys,
                            location: Location::Standard,
                            modifiers: Modifiers::empty(),
                        }),
                        *cursor,
                    ));
                }
            }
            _ => {}
        }
    }
    out
}

fn wake_synthetic_window_task<M: Send + 'static>(
    target_window: Option<iced::window::Id>,
    wake_x: f32,
    wake_y: f32,
    map_noop: fn() -> M,
) -> iced::Task<M> {
    #[cfg(target_os = "windows")]
    if let Some(win_id) = target_window {
        // Post a FIFO `WM_MOUSEMOVE` via `dispatch_window_input_sequence` so `iced_winit` queues
        // a `WindowEvent::CursorMoved` for `win_id` and runs `FrameBoundsScope::update` even when
        // `WM_PAINT` is starved on unfocused windows under multi-window software WARP rendering.
        let wake = iced::window::run(win_id, move |win| {
            dispatch_window_input_sequence(
                win,
                vec![DevToolsInputEvent::MouseMove {
                    x: wake_x,
                    y: wake_y,
                }],
            );
        })
        .discard();
        return iced::Task::batch([wake, iced::Task::done(map_noop())]);
    }
    let _ = (target_window, wake_x, wake_y);
    iced::Task::done(map_noop())
}

/// Dispatches a single synthetic [`DevToolsInputEvent`] to `window_label`: uses native `NSView`
/// dispatch on macOS (preserving window-level shortcut subscriptions) and deterministic in-process
/// `FrameBoundsScope` widget dispatch on Linux and Windows.
pub fn inject_window_input_task<M: Send + 'static>(
    target_window: Option<iced::window::Id>,
    hub: &DevToolsHub,
    window_label: &str,
    event: DevToolsInputEvent,
    map_noop: fn() -> M,
) -> iced::Task<M> {
    #[cfg(target_os = "macos")]
    {
        let _ = (hub, window_label);
        inject_input_task(target_window, event, map_noop)
    }
    #[cfg(not(target_os = "macos"))]
    {
        enqueue_synthetic_window_events(hub, window_label, vec![event]);
        wake_synthetic_window_task(target_window, 1.0, 1.0, map_noop)
    }
}

/// Resolves `test_id` within `window_label` from `hub` and clicks its center in-process.
pub fn inject_click_node_task<M: Send + 'static>(
    target_window: Option<iced::window::Id>,
    hub: &DevToolsHub,
    window_label: Option<&str>,
    test_id: &str,
    button: PointerButton,
    map_noop: fn() -> M,
) -> iced::Task<M> {
    let Some((resolved_window, x, y)) = hub.resolve_click_node(test_id, window_label) else {
        return iced::Task::none();
    };
    enqueue_synthetic_window_events(hub, &resolved_window, build_click_events(x, y, button));
    wake_synthetic_window_task(target_window, x, y, map_noop)
}

/// Parameters for [`inject_type_into_task`].
#[derive(Debug, Clone)]
pub struct TypeIntoRequest<'a> {
    pub window_label: Option<&'a str>,
    pub test_id: &'a str,
    pub text: String,
    pub clear: bool,
}

/// Focuses `req.test_id` (via both widget `Id` operation and bounds center click when available),
/// optionally clears its content, and injects UTF-8 `req.text` in-process.
pub fn inject_type_into_task<M: Send + 'static>(
    target_window: Option<iced::window::Id>,
    hub: &DevToolsHub,
    req: TypeIntoRequest<'_>,
    map_noop: fn() -> M,
) -> iced::Task<M> {
    let resolved = hub.resolve_click_node(req.test_id, req.window_label);
    let resolved_window = resolved
        .as_ref()
        .map(|(w, _, _)| w.as_str())
        .or(req.window_label)
        .unwrap_or(draki_runtime::PRIMARY_WINDOW_LABEL);
    let click_pos = resolved.as_ref().map(|(_, x, y)| (*x, *y));
    let (wake_x, wake_y) = click_pos.unwrap_or((1.0, 1.0));
    let focus_win_task = match target_window {
        Some(id) => iced::window::gain_focus(id),
        None => iced::Task::none(),
    };
    let focus_widget_task =
        iced::widget::operation::focus(iced::widget::Id::from(req.test_id.to_string()));
    let mut events = build_type_into_events(click_pos, req.text, req.clear);
    if !req.clear && click_pos.is_some() {
        let insert_idx = events
            .iter()
            .position(|ev| matches!(ev, DevToolsInputEvent::InsertText { .. }))
            .unwrap_or(events.len());
        events.insert(
            insert_idx,
            DevToolsInputEvent::KeyUp {
                key: "End".to_string(),
                modifiers: Vec::new(),
            },
        );
        events.insert(
            insert_idx,
            DevToolsInputEvent::KeyDown {
                key: "End".to_string(),
                modifiers: Vec::new(),
                text: None,
            },
        );
    }
    enqueue_synthetic_window_events(hub, resolved_window, events);
    iced::Task::batch([
        focus_win_task,
        focus_widget_task,
        wake_synthetic_window_task(target_window, wake_x, wake_y, map_noop),
    ])
}

#[cfg(target_os = "macos")]
fn dispatch_window_input_sequence(win: &dyn iced::window::Window, events: Vec<DevToolsInputEvent>) {
    if let Ok(handle) = win.window_handle()
        && let raw_window_handle::RawWindowHandle::AppKit(appkit) = handle.as_raw()
    {
        for ev in events {
            // SAFETY: `appkit.ns_view` is our own live NSView returned by winit on the main thread.
            unsafe {
                draki_devtools::macos_input::dispatch_input_to_ns_view_async(
                    appkit.ns_view.as_ptr(),
                    ev,
                );
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn dispatch_window_input_sequence(win: &dyn iced::window::Window, events: Vec<DevToolsInputEvent>) {
    if let Ok(handle) = win.window_handle()
        && let raw_window_handle::RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        let hwnd = win32.hwnd.get() as *mut std::ffi::c_void;
        let scale = win32_window_scale(hwnd);
        for ev in events {
            win32_dispatch_input(hwnd, scale, &ev);
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn dispatch_window_input_sequence(win: &dyn iced::window::Window, events: Vec<DevToolsInputEvent>) {
    let (Ok(wh), Ok(dh)) = (win.window_handle(), win.display_handle()) else {
        return;
    };
    if let (
        raw_window_handle::RawWindowHandle::Xlib(xlib),
        raw_window_handle::RawDisplayHandle::Xlib(xdisp),
    ) = (wh.as_raw(), dh.as_raw())
        && let Some(display_ptr) = xdisp.display
    {
        x11_input::dispatch_sequence(display_ptr.as_ptr(), xlib.window, &events);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", unix)))]
fn dispatch_window_input_sequence(
    _win: &dyn iced::window::Window,
    _events: Vec<DevToolsInputEvent>,
) {
}

/// Resolves a key name into a Win32 virtual key code (kept cross-platform for unit testing).
pub fn resolve_win32_vk_code(key: &str) -> Option<u16> {
    let low = key.trim().to_ascii_lowercase();
    let vk = match low.as_str() {
        "backspace" => 0x08,
        "tab" => 0x09,
        "return" | "enter" => 0x0D,
        "shift" => 0x10,
        "ctrl" | "control" => 0x11,
        "alt" | "opt" | "option" => 0x12,
        "escape" | "esc" => 0x1B,
        "space" => 0x20,
        "pageup" | "prior" => 0x21,
        "pagedown" | "next" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" | "arrowleft" => 0x25,
        "up" | "arrowup" => 0x26,
        "right" | "arrowright" => 0x27,
        "down" | "arrowdown" => 0x28,
        "delete" => 0x2E,
        "cmd" | "command" | "meta" | "super" | "win" => 0x5B,
        "f1" => 0x70,
        "f2" => 0x71,
        "f3" => 0x72,
        "f4" => 0x73,
        "f5" => 0x74,
        "f6" => 0x75,
        "f7" => 0x76,
        "f8" => 0x77,
        "f9" => 0x78,
        "f10" => 0x79,
        "f11" => 0x7A,
        "f12" => 0x7B,
        _ => {
            let mut chars = low.chars();
            let ch = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            if ch.is_ascii_lowercase() {
                return Some(ch.to_ascii_uppercase() as u16);
            }
            if ch.is_ascii_digit() {
                return Some(ch as u16);
            }
            if ch == ' ' {
                return Some(0x20);
            }
            return None;
        }
    };
    Some(vk)
}

#[cfg(target_os = "windows")]
fn win32_window_scale(hwnd: *mut std::ffi::c_void) -> f32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDpiForWindow(hwnd: *mut std::ffi::c_void) -> u32;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 }
}

#[cfg(target_os = "windows")]
fn win32_dispatch_input(hwnd: *mut std::ffi::c_void, scale: f32, event: &DevToolsInputEvent) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn PostMessageW(hwnd: *mut std::ffi::c_void, msg: u32, wparam: usize, lparam: isize)
        -> i32;
    }
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_KEYUP: u32 = 0x0101;
    const WM_CHAR: u32 = 0x0102;
    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONDOWN: u32 = 0x0204;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_MBUTTONDOWN: u32 = 0x0207;
    const WM_MBUTTONUP: u32 = 0x0208;
    const WM_MOUSEWHEEL: u32 = 0x020A;
    const WM_MOUSEHWHEEL: u32 = 0x020E;

    let pack_xy = |x: f32, y: f32| -> isize {
        let px = (x * scale).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16 as u16;
        let py = (y * scale).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16 as u16;
        (((py as u32) << 16) | (px as u32)) as isize
    };

    unsafe {
        match event {
            DevToolsInputEvent::MouseMove { x, y } if x.is_finite() && y.is_finite() => {
                let _ = PostMessageW(hwnd, WM_MOUSEMOVE, 0, pack_xy(*x, *y));
            }
            DevToolsInputEvent::MouseDown { x, y, button } if x.is_finite() && y.is_finite() => {
                let (msg, wparam) = match button {
                    PointerButton::Right => (WM_RBUTTONDOWN, 0x0002usize),
                    PointerButton::Middle => (WM_MBUTTONDOWN, 0x0010usize),
                    PointerButton::Left | PointerButton::Other => (WM_LBUTTONDOWN, 0x0001usize),
                };
                let _ = PostMessageW(hwnd, msg, wparam, pack_xy(*x, *y));
            }
            DevToolsInputEvent::MouseUp { x, y, button } if x.is_finite() && y.is_finite() => {
                let msg = match button {
                    PointerButton::Right => WM_RBUTTONUP,
                    PointerButton::Middle => WM_MBUTTONUP,
                    PointerButton::Left | PointerButton::Other => WM_LBUTTONUP,
                };
                let _ = PostMessageW(hwnd, msg, 0, pack_xy(*x, *y));
            }
            DevToolsInputEvent::Scroll {
                x,
                y,
                delta_x,
                delta_y,
            } if x.is_finite() && y.is_finite() && delta_x.is_finite() && delta_y.is_finite() => {
                let lparam = pack_xy(*x, *y);
                if delta_y.abs() > f32::EPSILON {
                    let wheel = (delta_y * 40.0).round().clamp(-32000.0, 32000.0) as i16 as u16;
                    let _ = PostMessageW(hwnd, WM_MOUSEWHEEL, (wheel as usize) << 16, lparam);
                }
                if delta_x.abs() > f32::EPSILON {
                    let wheel = (delta_x * 40.0).round().clamp(-32000.0, 32000.0) as i16 as u16;
                    let _ = PostMessageW(hwnd, WM_MOUSEHWHEEL, (wheel as usize) << 16, lparam);
                }
            }
            DevToolsInputEvent::KeyDown {
                key,
                modifiers,
                text,
            } => {
                for m in modifiers {
                    if let Some(vk) = resolve_win32_vk_code(m) {
                        let _ = PostMessageW(hwnd, WM_KEYDOWN, vk as usize, 1);
                    }
                }
                if let Some(vk) = resolve_win32_vk_code(key) {
                    let _ = PostMessageW(hwnd, WM_KEYDOWN, vk as usize, 1);
                }
                let has_ctrl_meta = modifiers.iter().any(|m| {
                    matches!(
                        m.trim().to_ascii_lowercase().as_str(),
                        "ctrl" | "control" | "alt" | "cmd" | "meta" | "super"
                    )
                });
                if !has_ctrl_meta && let Some(s) = text {
                    for unit in s.encode_utf16() {
                        let _ = PostMessageW(hwnd, WM_CHAR, unit as usize, 1);
                    }
                }
            }
            DevToolsInputEvent::KeyUp { key, modifiers } => {
                if let Some(vk) = resolve_win32_vk_code(key) {
                    let _ = PostMessageW(hwnd, WM_KEYUP, vk as usize, 0xC000_0001u32 as isize);
                }
                for m in modifiers.iter().rev() {
                    if let Some(vk) = resolve_win32_vk_code(m) {
                        let _ = PostMessageW(hwnd, WM_KEYUP, vk as usize, 0xC000_0001u32 as isize);
                    }
                }
            }
            DevToolsInputEvent::InsertText { text } => {
                for unit in text.encode_utf16() {
                    let _ = PostMessageW(hwnd, WM_CHAR, unit as usize, 1);
                }
            }
            _ => {}
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod x11_input {
    use std::ffi::{CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};

    use draki_devtools::{DevToolsInputEvent, PointerButton};

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    const RTLD_LAZY: c_int = 1;
    const RTLD_NOLOAD: c_int = 4;
    const KEY_PRESS: c_int = 2;
    const KEY_RELEASE: c_int = 3;
    const BUTTON_PRESS: c_int = 4;
    const BUTTON_RELEASE: c_int = 5;
    const MOTION_NOTIFY: c_int = 6;
    const KEY_PRESS_MASK: c_long = 1 << 0;
    const KEY_RELEASE_MASK: c_long = 1 << 1;
    const BUTTON_PRESS_MASK: c_long = 1 << 2;
    const BUTTON_RELEASE_MASK: c_long = 1 << 3;
    const POINTER_MOTION_MASK: c_long = 1 << 6;
    const SHIFT_MASK: c_uint = 1 << 0;
    const CONTROL_MASK: c_uint = 1 << 2;
    const MOD1_MASK: c_uint = 1 << 3;
    const MOD4_MASK: c_uint = 1 << 6;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct XButtonEvent {
        event_type: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut c_void,
        window: c_ulong,
        root: c_ulong,
        subwindow: c_ulong,
        time: c_ulong,
        x: c_int,
        y: c_int,
        x_root: c_int,
        y_root: c_int,
        state: c_uint,
        button: c_uint,
        same_screen: c_int,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct XMotionEvent {
        event_type: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut c_void,
        window: c_ulong,
        root: c_ulong,
        subwindow: c_ulong,
        time: c_ulong,
        x: c_int,
        y: c_int,
        x_root: c_int,
        y_root: c_int,
        state: c_uint,
        is_hint: c_char,
        same_screen: c_int,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct XKeyEvent {
        event_type: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut c_void,
        window: c_ulong,
        root: c_ulong,
        subwindow: c_ulong,
        time: c_ulong,
        x: c_int,
        y: c_int,
        x_root: c_int,
        y_root: c_int,
        state: c_uint,
        keycode: c_uint,
        same_screen: c_int,
    }

    #[repr(C)]
    union XEventPad {
        button: XButtonEvent,
        motion: XMotionEvent,
        key: XKeyEvent,
        pad: [c_long; 24],
    }

    type XSendEventFn =
        unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_long, *mut XEventPad) -> c_int;
    type XFlushFn = unsafe extern "C" fn(*mut c_void) -> c_int;
    type XDefaultRootWindowFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
    type XStringToKeysymFn = unsafe extern "C" fn(*const c_char) -> c_ulong;
    type XKeysymToKeycodeFn = unsafe extern "C" fn(*mut c_void, c_ulong) -> u8;

    struct X11Api {
        display: *mut c_void,
        window: c_ulong,
        root: c_ulong,
        send_event: XSendEventFn,
        flush: XFlushFn,
        string_to_keysym: XStringToKeysymFn,
        keysym_to_keycode: XKeysymToKeycodeFn,
    }

    impl X11Api {
        fn load(display: *mut c_void, window: c_ulong) -> Option<Self> {
            let handle = unsafe {
                let mut h = dlopen(c"libX11.so.6".as_ptr(), RTLD_LAZY | RTLD_NOLOAD);
                if h.is_null() {
                    h = dlopen(c"libX11.so.6".as_ptr(), RTLD_LAZY);
                }
                h
            };
            if handle.is_null() {
                return None;
            }
            let send_ptr = unsafe { dlsym(handle, c"XSendEvent".as_ptr()) };
            let flush_ptr = unsafe { dlsym(handle, c"XFlush".as_ptr()) };
            let root_ptr = unsafe { dlsym(handle, c"XDefaultRootWindow".as_ptr()) };
            let str_keysym_ptr = unsafe { dlsym(handle, c"XStringToKeysym".as_ptr()) };
            let keysym_code_ptr = unsafe { dlsym(handle, c"XKeysymToKeycode".as_ptr()) };
            if send_ptr.is_null()
                || flush_ptr.is_null()
                || root_ptr.is_null()
                || str_keysym_ptr.is_null()
                || keysym_code_ptr.is_null()
            {
                return None;
            }
            let default_root =
                unsafe { std::mem::transmute::<*mut c_void, XDefaultRootWindowFn>(root_ptr) };
            let root = unsafe { default_root(display) };
            Some(Self {
                display,
                window,
                root,
                send_event: unsafe { std::mem::transmute::<*mut c_void, XSendEventFn>(send_ptr) },
                flush: unsafe { std::mem::transmute::<*mut c_void, XFlushFn>(flush_ptr) },
                string_to_keysym: unsafe {
                    std::mem::transmute::<*mut c_void, XStringToKeysymFn>(str_keysym_ptr)
                },
                keysym_to_keycode: unsafe {
                    std::mem::transmute::<*mut c_void, XKeysymToKeycodeFn>(keysym_code_ptr)
                },
            })
        }

        fn send_motion(&self, x: f32, y: f32) {
            let mut ev = XEventPad { pad: [0; 24] };
            let (ix, iy) = (x.round() as c_int, y.round() as c_int);
            ev.motion = XMotionEvent {
                event_type: MOTION_NOTIFY,
                serial: 0,
                send_event: 1,
                display: self.display,
                window: self.window,
                root: self.root,
                subwindow: 0,
                time: 0,
                x: ix,
                y: iy,
                x_root: ix,
                y_root: iy,
                state: 0,
                is_hint: 0,
                same_screen: 1,
            };
            unsafe {
                let _ =
                    (self.send_event)(self.display, self.window, 1, POINTER_MOTION_MASK, &mut ev);
            }
        }

        fn send_button(&self, x: f32, y: f32, button: c_uint, is_down: bool) {
            let mut ev = XEventPad { pad: [0; 24] };
            let (ix, iy) = (x.round() as c_int, y.round() as c_int);
            ev.button = XButtonEvent {
                event_type: if is_down {
                    BUTTON_PRESS
                } else {
                    BUTTON_RELEASE
                },
                serial: 0,
                send_event: 1,
                display: self.display,
                window: self.window,
                root: self.root,
                subwindow: 0,
                time: 0,
                x: ix,
                y: iy,
                x_root: ix,
                y_root: iy,
                state: 0,
                button,
                same_screen: 1,
            };
            let mask = if is_down {
                BUTTON_PRESS_MASK
            } else {
                BUTTON_RELEASE_MASK
            };
            unsafe {
                let _ = (self.send_event)(self.display, self.window, 1, mask, &mut ev);
            }
        }

        fn resolve_keysym(&self, key: &str) -> (c_ulong, c_uint) {
            let trimmed = key.trim();
            let sym_name = match trimmed.to_ascii_lowercase().as_str() {
                "backspace" => "BackSpace",
                "return" | "enter" => "Return",
                "tab" => "Tab",
                "escape" | "esc" => "Escape",
                "space" => "space",
                "delete" => "Delete",
                "left" | "arrowleft" => "Left",
                "right" | "arrowright" => "Right",
                "up" | "arrowup" => "Up",
                "down" | "arrowdown" => "Down",
                "home" => "Home",
                "end" => "End",
                "pageup" => "Page_Up",
                "pagedown" => "Page_Down",
                _ => trimmed,
            };
            let mut chars = sym_name.chars();
            if let (Some(ch), None) = (chars.next(), chars.next()) {
                let shift = if ch.is_ascii_uppercase() {
                    SHIFT_MASK
                } else {
                    0
                };
                if ch == ' ' {
                    return (unsafe { (self.string_to_keysym)(c"space".as_ptr()) }, shift);
                }
                if ch.is_ascii()
                    && let Ok(cs) = CString::new(ch.to_string())
                {
                    let sym = unsafe { (self.string_to_keysym)(cs.as_ptr()) };
                    if sym != 0 {
                        return (sym, shift);
                    }
                }
                // X11 Unicode keysym encoding: 0x0100_0000 | Unicode scalar value.
                return (0x0100_0000 | (ch as c_ulong), shift);
            }
            let sym = CString::new(sym_name)
                .map(|cs| unsafe { (self.string_to_keysym)(cs.as_ptr()) })
                .unwrap_or(0);
            (sym, 0)
        }

        fn send_key(&self, sym: c_ulong, state: c_uint, is_down: bool) {
            if sym == 0 {
                return;
            }
            let code = unsafe { (self.keysym_to_keycode)(self.display, sym) };
            if code == 0 {
                return;
            }
            let mut ev = XEventPad { pad: [0; 24] };
            ev.key = XKeyEvent {
                event_type: if is_down { KEY_PRESS } else { KEY_RELEASE },
                serial: 0,
                send_event: 1,
                display: self.display,
                window: self.window,
                root: self.root,
                subwindow: 0,
                time: 0,
                x: 1,
                y: 1,
                x_root: 1,
                y_root: 1,
                state,
                keycode: c_uint::from(code),
                same_screen: 1,
            };
            let mask = if is_down {
                KEY_PRESS_MASK
            } else {
                KEY_RELEASE_MASK
            };
            unsafe {
                let _ = (self.send_event)(self.display, self.window, 1, mask, &mut ev);
            }
        }

        fn dispatch_event(&self, event: &DevToolsInputEvent) {
            match event {
                DevToolsInputEvent::MouseMove { x, y } if x.is_finite() && y.is_finite() => {
                    self.send_motion(*x, *y);
                }
                DevToolsInputEvent::MouseDown { x, y, button }
                | DevToolsInputEvent::MouseUp { x, y, button }
                    if x.is_finite() && y.is_finite() =>
                {
                    let is_down = matches!(event, DevToolsInputEvent::MouseDown { .. });
                    let btn = match button {
                        PointerButton::Middle => 2,
                        PointerButton::Right => 3,
                        PointerButton::Left | PointerButton::Other => 1,
                    };
                    self.send_button(*x, *y, btn, is_down);
                }
                DevToolsInputEvent::Scroll { x, y, delta_y, .. }
                    if x.is_finite() && y.is_finite() && delta_y.is_finite() =>
                {
                    let btn = if *delta_y < 0.0 { 5 } else { 4 };
                    let ticks = delta_y.abs().round().clamp(1.0, 10.0) as usize;
                    for _ in 0..ticks {
                        self.send_button(*x, *y, btn, true);
                        self.send_button(*x, *y, btn, false);
                    }
                }
                DevToolsInputEvent::KeyDown { key, modifiers, .. } => {
                    let (sym, shift) = self.resolve_keysym(key);
                    self.send_key(sym, parse_modifiers(modifiers) | shift, true);
                }
                DevToolsInputEvent::KeyUp { key, modifiers } => {
                    let (sym, shift) = self.resolve_keysym(key);
                    self.send_key(sym, parse_modifiers(modifiers) | shift, false);
                }
                DevToolsInputEvent::InsertText { text } => {
                    for ch in text.chars() {
                        let s = ch.to_string();
                        let (sym, shift) = self.resolve_keysym(&s);
                        self.send_key(sym, shift, true);
                        self.send_key(sym, shift, false);
                    }
                }
                _ => {}
            }
        }
    }

    fn parse_modifiers(mods: &[String]) -> c_uint {
        let mut mask = 0u32;
        for m in mods {
            match m.trim().to_ascii_lowercase().as_str() {
                "shift" => mask |= SHIFT_MASK,
                "ctrl" | "control" => mask |= CONTROL_MASK,
                "alt" | "opt" | "option" => mask |= MOD1_MASK,
                "cmd" | "command" | "meta" | "super" => mask |= MOD4_MASK,
                _ => {}
            }
        }
        mask
    }

    pub(super) fn dispatch_sequence(
        display: *mut c_void,
        window: c_ulong,
        events: &[DevToolsInputEvent],
    ) {
        let Some(api) = X11Api::load(display, window) else {
            return;
        };
        for event in events {
            api.dispatch_event(event);
        }
        unsafe {
            let _ = (api.flush)(api.display);
        }
    }
}

/// Returns `true` when enough time has elapsed since `last_capture` to capture the next frame at
/// `fps` (clamped to `1..=60`).
pub fn should_capture_next_frame(last_capture: Option<Instant>, fps: u32, now: Instant) -> bool {
    let clamped_fps = fps.clamp(1, 60);
    let interval = Duration::from_millis((1000 / clamped_fps) as u64);
    match last_capture {
        None => true,
        Some(last) => now.saturating_duration_since(last) >= interval,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_devtools::{RecordedInputKind, RecorderConfig, decode_png_to_rgba};
    use iced::keyboard::key::{Code, Named, Physical};

    fn key_pressed_event(
        key: iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> iced::Event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(Code::KeyA),
            location: iced::keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    fn key_released_event(key: iced::keyboard::Key) -> iced::Event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(Code::KeyA),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::NONE,
        })
    }

    #[test]
    fn record_iced_event_tracks_mouse_buttons_scroll_modifiers_and_keys() {
        let hub = DevToolsHub::new("iced", "Recorder Unit", "{}");
        let mut tracker = IcedInputTracker::new();

        // While disabled, tracker still updates cursor & modifiers but returns false and records nothing.
        assert!(!record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: iced::Point::new(42.0, 84.0),
            }),
            &hub,
        ));
        assert_eq!(tracker.last_cursor(), (42.0, 84.0));
        assert!(!record_iced_event(
            &mut tracker,
            &iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(
                iced::keyboard::Modifiers::SHIFT,
            )),
            &hub,
        ));
        assert_eq!(tracker.modifiers(), iced::keyboard::Modifiers::SHIFT);
        assert_eq!(hub.recorder_status().event_count, 0);

        // Start recording and exercise every supported input event.
        hub.start_recording(RecorderConfig::default());

        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: iced::Point::new(120.0, 240.0),
            }),
            &hub,
        ));
        assert_eq!(tracker.last_cursor(), (120.0, 240.0));

        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Right
            )),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Middle
            )),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Back)),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Forward,
            )),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Other(9),
            )),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left
            )),
            &hub,
        ));

        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                delta: iced::mouse::ScrollDelta::Lines { x: 1.0, y: -2.0 },
            }),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                delta: iced::mouse::ScrollDelta::Pixels { x: 10.0, y: -30.0 },
            }),
            &hub,
        ));

        // ModifiersChanged updates the tracker, but KeyPressed reports its own modifiers.
        assert!(!record_iced_event(
            &mut tracker,
            &iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(
                iced::keyboard::Modifiers::LOGO | iced::keyboard::Modifiers::ALT,
            )),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &key_pressed_event(
                iced::keyboard::Key::Character("s".into()),
                iced::keyboard::Modifiers::NONE,
            ),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &key_pressed_event(
                iced::keyboard::Key::Named(Named::Enter),
                iced::keyboard::Modifiers::CTRL | iced::keyboard::Modifiers::SHIFT,
            ),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &key_released_event(iced::keyboard::Key::Named(Named::Enter)),
            &hub,
        ));

        // Non-finite cursor coordinates and irrelevant events are rejected without corrupting state.
        assert!(!record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: iced::Point::new(f32::NAN, 10.0),
            }),
            &hub,
        ));
        assert_eq!(tracker.last_cursor(), (120.0, 240.0));
        assert!(!record_iced_event(
            &mut tracker,
            &iced::Event::Mouse(iced::mouse::Event::CursorEntered),
            &hub,
        ));
        assert!(!record_iced_event(
            &mut tracker,
            &key_pressed_event(
                iced::keyboard::Key::Unidentified,
                iced::keyboard::Modifiers::NONE,
            ),
            &hub,
        ));

        let bundle = hub.stop_recording();
        assert_eq!(bundle.events.len(), 13);
        assert_eq!(
            bundle.events[0].event,
            RecordedInputKind::PointerMove { x: 120.0, y: 240.0 }
        );
        assert_eq!(
            bundle.events[1].event,
            RecordedInputKind::PointerDown {
                x: 120.0,
                y: 240.0,
                button: PointerButton::Left,
                click_index: 1,
            }
        );
        assert_eq!(
            bundle.events[2].event,
            RecordedInputKind::PointerDown {
                x: 120.0,
                y: 240.0,
                button: PointerButton::Right,
                click_index: 2,
            }
        );
        assert_eq!(
            bundle.events[3].event,
            RecordedInputKind::PointerDown {
                x: 120.0,
                y: 240.0,
                button: PointerButton::Middle,
                click_index: 3,
            }
        );
        assert_eq!(
            bundle.events[4].event,
            RecordedInputKind::PointerDown {
                x: 120.0,
                y: 240.0,
                button: PointerButton::Other,
                click_index: 4,
            }
        );
        assert_eq!(
            bundle.events[5].event,
            RecordedInputKind::PointerDown {
                x: 120.0,
                y: 240.0,
                button: PointerButton::Other,
                click_index: 5,
            }
        );
        assert_eq!(
            bundle.events[6].event,
            RecordedInputKind::PointerDown {
                x: 120.0,
                y: 240.0,
                button: PointerButton::Other,
                click_index: 6,
            }
        );
        assert_eq!(
            bundle.events[7].event,
            RecordedInputKind::PointerUp {
                x: 120.0,
                y: 240.0,
                button: PointerButton::Left,
            }
        );
        assert_eq!(
            bundle.events[8].event,
            RecordedInputKind::PointerScroll {
                x: 120.0,
                y: 240.0,
                dx: SCROLL_LINE_PIXELS,
                dy: -2.0 * SCROLL_LINE_PIXELS,
            }
        );
        assert_eq!(
            bundle.events[9].event,
            RecordedInputKind::PointerScroll {
                x: 120.0,
                y: 240.0,
                dx: 10.0,
                dy: -30.0,
            }
        );
        assert_eq!(
            bundle.events[10].event,
            RecordedInputKind::KeyDown {
                key: "s".into(),
                modifiers: Vec::new(),
            }
        );
        assert_eq!(
            bundle.events[11].event,
            RecordedInputKind::KeyDown {
                key: "Enter".into(),
                modifiers: vec!["Ctrl".into(), "Shift".into()],
            }
        );
        assert_eq!(
            bundle.events[12].event,
            RecordedInputKind::KeyUp {
                key: "Enter".into(),
            }
        );

        // Overlay-only mode (not recording) updates live trail/ripples/keys without recording trace events.
        let overlay_hub = DevToolsHub::new("iced", "Overlay Only", "{}");
        overlay_hub.set_pointer_overlay(true);
        let mut overlay_tracker = IcedInputTracker::new();
        assert!(record_iced_event(
            &mut overlay_tracker,
            &iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: iced::Point::new(15.0, 25.0),
            }),
            &overlay_hub,
        ));
        assert!(record_iced_event(
            &mut overlay_tracker,
            &iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            &overlay_hub,
        ));
        assert!(record_iced_event(
            &mut overlay_tracker,
            &key_pressed_event(
                iced::keyboard::Key::Named(Named::Escape),
                iced::keyboard::Modifiers::NONE,
            ),
            &overlay_hub,
        ));
        assert!(!record_iced_event(
            &mut overlay_tracker,
            &key_released_event(iced::keyboard::Key::Named(Named::Escape)),
            &overlay_hub,
        ));
        assert_eq!(overlay_hub.recorder_status().event_count, 0);
        let live = overlay_hub.live_pointer_overlay();
        assert_eq!(live.cursor, Some((15.0, 25.0)));
        assert_eq!(live.ripples.len(), 1);
        assert_eq!(live.recent_keys.len(), 1);
        assert_eq!(live.recent_keys[0].label, "Escape");
    }

    #[test]
    fn should_capture_next_frame_enforces_clamped_fps_intervals() {
        let t0 = Instant::now();

        // First capture always triggers immediately.
        assert!(should_capture_next_frame(None, 15, t0));
        assert!(should_capture_next_frame(None, 0, t0));

        // At 15 FPS: 1000 / 15 = 66ms interval.
        assert!(!should_capture_next_frame(
            Some(t0),
            15,
            t0 + Duration::from_millis(65)
        ));
        assert!(should_capture_next_frame(
            Some(t0),
            15,
            t0 + Duration::from_millis(66)
        ));

        // FPS clamps to [1, 60]: 0 -> 1 FPS (1000ms), 240 -> 60 FPS (16ms).
        assert!(!should_capture_next_frame(
            Some(t0),
            0,
            t0 + Duration::from_millis(999)
        ));
        assert!(should_capture_next_frame(
            Some(t0),
            0,
            t0 + Duration::from_millis(1000)
        ));
        assert!(!should_capture_next_frame(
            Some(t0),
            240,
            t0 + Duration::from_millis(15)
        ));
        assert!(should_capture_next_frame(
            Some(t0),
            240,
            t0 + Duration::from_millis(16)
        ));

        // Clock skew / reversed instants never panic and wait for interval.
        let later = t0 + Duration::from_millis(50);
        assert!(!should_capture_next_frame(Some(later), 60, t0));
    }

    #[test]
    fn wrap_with_pointer_overlay_passes_through_when_disabled_and_stacks_when_enabled() {
        let hub = DevToolsHub::new("iced", "Overlay Wrap Test", "{}");
        assert!(!needs_overlay_redraw(&hub));

        // Disabled fast-path returns the exact original widget instance untouched.
        let el: iced::Element<'_, ()> = iced::widget::Space::new()
            .width(iced::Length::Fixed(300.0))
            .height(iced::Length::Fixed(200.0))
            .into();
        let orig_ptr = el.as_widget() as *const _ as *const ();
        let passthrough = wrap_with_pointer_overlay(el, &hub);
        assert_eq!(passthrough.as_widget() as *const _ as *const (), orig_ptr);

        // Overlay enabled stacks PointerOverlayProgram on top while preserving base size.
        hub.set_pointer_overlay(true);
        assert!(!needs_overlay_redraw(&hub)); // Still idle until input arrives.
        hub.record_pointer_down(50.0, 60.0, PointerButton::Left, None);
        assert!(needs_overlay_redraw(&hub));

        let el2: iced::Element<'_, ()> = iced::widget::Space::new()
            .width(iced::Length::Fixed(300.0))
            .height(iced::Length::Fixed(200.0))
            .into();
        let orig_ptr2 = el2.as_widget() as *const _ as *const ();
        let stacked = wrap_with_pointer_overlay(el2, &hub);
        assert_ne!(stacked.as_widget() as *const _ as *const (), orig_ptr2);
        assert_eq!(
            stacked.as_widget().size(),
            iced::Size::new(iced::Length::Shrink, iced::Length::Shrink)
        );

        let fill_el: iced::Element<'_, ()> = iced::widget::Space::new()
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into();
        let fill_ptr = fill_el.as_widget() as *const _ as *const ();
        let stacked_fill = wrap_with_pointer_overlay(fill_el, &hub);
        assert_ne!(stacked_fill.as_widget() as *const _ as *const (), fill_ptr);
        assert_eq!(
            stacked_fill.as_widget().size(),
            iced::Size::new(iced::Length::Fill, iced::Length::Fill)
        );

        // Recording enabled with overlay disabled still stacks so the REC pill can draw.
        hub.start_recording(RecorderConfig {
            show_overlay: false,
            ..RecorderConfig::default()
        });
        assert!(needs_overlay_redraw(&hub));
        let el3: iced::Element<'_, ()> = iced::widget::text("root").into();
        let orig_ptr3 = el3.as_widget() as *const _ as *const ();
        let stacked_rec = wrap_with_pointer_overlay(el3, &hub);
        assert_ne!(stacked_rec.as_widget() as *const _ as *const (), orig_ptr3);

        // PointerOverlayProgram never intercepts mouse interaction or consumes events.
        let program = PointerOverlayProgram {
            state: hub.live_pointer_overlay(),
        };
        let bounds = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 600.0));
        let cursor = iced::mouse::Cursor::Available(iced::Point::new(50.0, 60.0));
        assert_eq!(
            <PointerOverlayProgram as canvas::Program<()>>::mouse_interaction(
                &program,
                &(),
                bounds,
                cursor,
            ),
            iced::mouse::Interaction::None
        );
        let click_ev =
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
        assert!(
            <PointerOverlayProgram as canvas::Program<()>>::update(
                &program,
                &mut (),
                &click_ev,
                bounds,
                cursor,
            )
            .is_none()
        );
    }

    fn decode_standard_base64(input: &str) -> Vec<u8> {
        fn val(b: u8) -> Option<u8> {
            match b {
                b'A'..=b'Z' => Some(b - b'A'),
                b'a'..=b'z' => Some(b - b'a' + 26),
                b'0'..=b'9' => Some(b - b'0' + 52),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        }
        let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        assert_eq!(clean.len() % 4, 0, "base64 length must be multiple of 4");
        let mut out = Vec::with_capacity((clean.len() / 4) * 3);
        for &[c0, c1, c2, c3] in clean.as_chunks::<4>().0 {
            let a = val(c0).expect("valid base64 char 0");
            let b = val(c1).expect("valid base64 char 1");
            out.push((a << 2) | (b >> 4));
            if c2 != b'=' {
                let c = val(c2).expect("valid base64 char 2");
                out.push((b << 4) | (c >> 2));
                if c3 != b'=' {
                    let d = val(c3).expect("valid base64 char 3");
                    out.push((c << 6) | d);
                }
            }
        }
        out
    }

    #[test]
    fn record_screenshot_pushes_valid_png_frame_into_hub_and_capture_task_builds() {
        let hub = DevToolsHub::new("iced", "Screenshot Test", "{}");
        hub.start_recording(RecorderConfig::default());

        // Build a synthetic 4x3 RGBA framebuffer with distinct pixel values.
        let width = 4u32;
        let height = 3u32;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[(x * 60) as u8, (y * 80) as u8, 0xab, 0xff]);
            }
        }
        let shot_1x =
            iced::window::Screenshot::new(rgba.clone(), iced::Size::new(width, height), 1.0);
        record_screenshot(&shot_1x, &hub);

        // Patterned 8x6 HiDPI 2x screenshot so decoded 4x3 pixels verify actual 2x2 downsampling.
        let mut retina_rgba = vec![0u8; (8 * 6 * 4) as usize];
        let mut expected_retina = Vec::with_capacity((4 * 3 * 4) as usize);
        for ly in 0..3u32 {
            for lx in 0..4u32 {
                let r_base = (lx * 40) as u8;
                let g_base = (ly * 60) as u8;
                expected_retina.extend_from_slice(&[r_base + 2, g_base + 4, 100, 255]);
                let sub = [
                    (0, 0, [r_base, g_base, 100, 255]),
                    (1, 0, [r_base + 4, g_base, 100, 255]),
                    (0, 1, [r_base, g_base + 8, 100, 255]),
                    (1, 1, [r_base + 4, g_base + 8, 100, 255]),
                ];
                for (ox, oy, px) in sub {
                    let idx = (((ly * 2 + oy) * 8 + (lx * 2 + ox)) * 4) as usize;
                    retina_rgba[idx..idx + 4].copy_from_slice(&px);
                }
            }
        }
        let shot_2x = iced::window::Screenshot::new(retina_rgba, iced::Size::new(8, 6), 2.0);
        record_screenshot(&shot_2x, &hub);

        // Non-finite scale_factor bypasses downsampling; tiny 1x1@2x clamps target to 1x1.
        let shot_nan =
            iced::window::Screenshot::new(rgba.clone(), iced::Size::new(width, height), f32::NAN);
        record_screenshot(&shot_nan, &hub);

        let shot_tiny =
            iced::window::Screenshot::new(vec![10, 20, 30, 255], iced::Size::new(1, 1), 2.0);
        record_screenshot(&shot_tiny, &hub);

        // Undersized buffer with 2x scale fails cleanly without pushing a corrupt frame.
        let shot_bad = iced::window::Screenshot::new(vec![0u8; 4], iced::Size::new(8, 6), 2.0);
        record_screenshot(&shot_bad, &hub);

        let bundle = hub.stop_recording();
        // Stopped recorder ignores subsequent screenshots.
        record_screenshot(&shot_1x, &hub);
        assert_eq!(hub.recorder_status().frame_count, 4);
        assert_eq!(bundle.frames.len(), 4);

        let frame = &bundle.frames[0];
        assert_eq!((frame.width, frame.height, frame.seq), (width, height, 1));
        let png_bytes = decode_standard_base64(&frame.png_base64);
        assert_eq!(&png_bytes[..8], b"\x89PNG\r\n\x1a\n");
        let (dw, dh, decoded_rgba) = decode_png_to_rgba(&png_bytes).expect("valid 1x png");
        assert_eq!((dw, dh), (width, height));
        assert_eq!(decoded_rgba, rgba);

        let retina_frame = &bundle.frames[1];
        assert_eq!(
            (retina_frame.width, retina_frame.height, retina_frame.seq),
            (4, 3, 2)
        );
        let retina_png = decode_standard_base64(&retina_frame.png_base64);
        assert_eq!(&retina_png[..8], b"\x89PNG\r\n\x1a\n");
        let (rw, rh, decoded_retina) = decode_png_to_rgba(&retina_png).expect("valid 2x png");
        assert_eq!((rw, rh), (4, 3));
        assert_eq!(decoded_retina, expected_retina);

        assert_eq!(
            (bundle.frames[2].width, bundle.frames[2].height),
            (width, height)
        );
        let tiny_png = decode_standard_base64(&bundle.frames[3].png_base64);
        assert_eq!(
            decode_png_to_rgba(&tiny_png).expect("valid 1x1 png"),
            (1, 1, vec![10, 20, 30, 255])
        );

        // Verify capture_frame_task, capture_checked_frame_task, and inject_input_task build cleanly
        // for both Some(id) and None.
        let task_some: iced::Task<iced::window::Screenshot> =
            capture_frame_task(Some(iced::window::Id::unique()), |s| s);
        let task_none: iced::Task<iced::window::Screenshot> = capture_frame_task(None, |s| s);
        assert!(
            task_some.units() >= 1,
            "capture_frame_task(Some(id)) should produce an active screenshot task unit"
        );
        assert!(
            task_none.units() >= 1,
            "capture_frame_task(None) should produce an active oldest()-fallback task unit"
        );

        let sync = Arc::new(crate::devtools::IcedSurfaceSync::new());
        sync.mark_drawn(&hub);
        let token = sync
            .clean_token(&hub)
            .expect("clean token after mark_drawn");
        let checked_some: iced::Task<Option<iced::window::Screenshot>> = capture_checked_frame_task(
            Some(iced::window::Id::unique()),
            Arc::clone(&hub),
            Arc::clone(&sync),
            token,
            Some,
            || None,
        );
        let checked_none: iced::Task<Option<iced::window::Screenshot>> = capture_checked_frame_task(
            None,
            Arc::clone(&hub),
            Arc::clone(&sync),
            token,
            Some,
            || None,
        );
        assert!(
            checked_some.units() >= 2,
            "capture_checked_frame_task(Some(id)) must batch main-thread run verifier + screenshot"
        );
        assert!(
            checked_none.units() >= 1,
            "capture_checked_frame_task(None) must produce an active oldest()-fallback task"
        );

        let inject_task = inject_input_task(
            Some(iced::window::Id::unique()),
            DevToolsInputEvent::MouseMove { x: 10.0, y: 20.0 },
            || (),
        );
        if cfg!(any(target_os = "macos", target_os = "windows", unix)) {
            assert!(inject_task.units() >= 1);
        } else {
            assert_eq!(inject_task.units(), 0);
        }
    }

    #[test]
    fn encode_screenshot_png_and_input_builders_are_consistent() {
        let rgba = vec![10, 20, 30, 255, 40, 50, 60, 255];
        let shot = iced::window::Screenshot::new(rgba.clone(), iced::Size::new(2, 1), 1.0);
        let png = encode_screenshot_png(&shot).expect("valid PNG bytes");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let (w, h, decoded) = decode_png_to_rgba(&png).expect("decode PNG");
        assert_eq!((w, h), (2, 1));
        assert_eq!(decoded, rgba);

        assert_eq!(
            build_click_events(12.5, 34.5, PointerButton::Left),
            vec![
                DevToolsInputEvent::MouseMove { x: 12.5, y: 34.5 },
                DevToolsInputEvent::MouseDown {
                    x: 12.5,
                    y: 34.5,
                    button: PointerButton::Left,
                },
                DevToolsInputEvent::MouseUp {
                    x: 12.5,
                    y: 34.5,
                    button: PointerButton::Left,
                },
            ]
        );
        assert!(build_click_events(f32::NAN, 34.5, PointerButton::Left).is_empty());
        assert!(build_click_events(12.5, f32::INFINITY, PointerButton::Left).is_empty());

        let expected_mod = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        assert_eq!(
            build_type_into_events(Some((10.0, 20.0)), "你好 Draki 123".to_string(), true),
            vec![
                DevToolsInputEvent::MouseMove { x: 10.0, y: 20.0 },
                DevToolsInputEvent::MouseDown {
                    x: 10.0,
                    y: 20.0,
                    button: PointerButton::Left,
                },
                DevToolsInputEvent::MouseUp {
                    x: 10.0,
                    y: 20.0,
                    button: PointerButton::Left,
                },
                DevToolsInputEvent::KeyDown {
                    key: "a".into(),
                    modifiers: vec![expected_mod.into()],
                    text: None,
                },
                DevToolsInputEvent::KeyUp {
                    key: "a".into(),
                    modifiers: vec![expected_mod.into()],
                },
                DevToolsInputEvent::KeyDown {
                    key: "backspace".into(),
                    modifiers: Vec::new(),
                    text: None,
                },
                DevToolsInputEvent::KeyUp {
                    key: "backspace".into(),
                    modifiers: Vec::new(),
                },
                DevToolsInputEvent::InsertText {
                    text: "你好 Draki 123".into(),
                },
            ]
        );
        assert_eq!(
            build_type_into_events(None, "hello".to_string(), false),
            vec![DevToolsInputEvent::InsertText {
                text: "hello".into(),
            }]
        );
        assert!(build_type_into_events(None, String::new(), false).is_empty());
        assert_eq!(build_type_into_events(None, String::new(), true).len(), 4);

        assert_eq!(resolve_win32_vk_code("Enter"), Some(0x0D));
        assert_eq!(resolve_win32_vk_code("Backspace"), Some(0x08));
        assert_eq!(resolve_win32_vk_code("a"), Some(b'A' as u16));
        assert_eq!(resolve_win32_vk_code("7"), Some(b'7' as u16));
        assert_eq!(resolve_win32_vk_code("unknown-key"), None);

        // On-demand screenshot request with no pending requests is a no-op task.
        let hub = DevToolsHub::new("iced", "Empty Screenshot Test", "{}");
        let empty_task: iced::Task<()> = fulfill_screenshot_requests_task(
            None,
            Vec::new(),
            Arc::clone(&hub),
            "main".to_string(),
            || (),
        );
        assert_eq!(empty_task.units(), 0);

        // Pending screenshot request targeting an unopened window must fail fast, never hang.
        let _poller = hub.register_live_poller();
        hub.begin_frame_nodes_for("ghost", 100.0, 100.0);
        hub.commit_frame_nodes_for("ghost");
        let hub_bg = Arc::clone(&hub);
        let waiter = std::thread::spawn(move || {
            hub_bg.request_screenshot(Some("ghost"), Duration::from_secs(2))
        });
        let reqs = loop {
            let drained = hub.drain_screenshot_requests_for_window("ghost");
            if !drained.is_empty() {
                break drained;
            }
            std::thread::yield_now();
        };
        let fail_task: iced::Task<()> = fulfill_screenshot_requests_task(
            None,
            reqs,
            Arc::clone(&hub),
            "ghost".to_string(),
            || (),
        );
        assert_eq!(fail_task.units(), 0);
        assert!(waiter.join().expect("waiter thread").is_err());
    }

    #[test]
    fn record_iced_event_redacts_secret_password_keystrokes_when_masked_input_is_focused() {
        use draki_devtools::REDACTED_SECRET_INPUT;

        let hub = DevToolsHub::new("iced", "Password Redaction Unit", "{}");
        hub.start_recording(RecorderConfig {
            fps: 30,
            show_overlay: true,
            ..Default::default()
        });

        let mut tracker = IcedInputTracker::new();
        tracker.set_focused_input_masked(true);
        assert!(tracker.is_focused_input_masked());

        // Modifier-only Shift press is suppressed so password capitalization is never leaked.
        assert!(!record_iced_event(
            &mut tracker,
            &key_pressed_event(
                iced::keyboard::Key::Named(Named::Shift),
                iced::keyboard::Modifiers::SHIFT,
            ),
            &hub,
        ));

        // Typing `s3cr3t-pw` + Space + Cmd+V + Backspace redacts all characters and modifiers.
        for ch in ["s", "3", "c", "r", "3", "t", "-", "p", "w"] {
            assert!(record_iced_event(
                &mut tracker,
                &key_pressed_event(
                    iced::keyboard::Key::Character(ch.into()),
                    iced::keyboard::Modifiers::NONE,
                ),
                &hub,
            ));
            assert!(record_iced_event(
                &mut tracker,
                &key_released_event(iced::keyboard::Key::Character(ch.into())),
                &hub,
            ));
        }
        assert!(record_iced_event(
            &mut tracker,
            &key_pressed_event(
                iced::keyboard::Key::Named(Named::Space),
                iced::keyboard::Modifiers::NONE,
            ),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &key_pressed_event(
                iced::keyboard::Key::Character("v".into()),
                iced::keyboard::Modifiers::LOGO,
            ),
            &hub,
        ));
        assert!(record_iced_event(
            &mut tracker,
            &key_pressed_event(
                iced::keyboard::Key::Named(Named::Enter),
                iced::keyboard::Modifiers::NONE,
            ),
            &hub,
        ));

        let overlay = hub.live_pointer_overlay();
        let hud_labels: Vec<&str> = overlay
            .recent_keys
            .iter()
            .map(|b| b.label.as_str())
            .collect();
        assert_eq!(hud_labels, vec![REDACTED_SECRET_INPUT, "Enter"]);

        let trace = hub.export_trace_bundle();
        let trace_json = trace.to_json_string().expect("trace json");
        assert!(!trace_json.contains("s3cr3t"));
        assert!(trace.events.iter().any(|ev| matches!(
            &ev.event,
            RecordedInputKind::KeyDown { key, modifiers } if key == REDACTED_SECRET_INPUT && modifiers.is_empty()
        )));
        assert!(trace.events.iter().any(|ev| matches!(
            &ev.event,
            RecordedInputKind::KeyDown { key, .. } if key == "Enter"
        )));
    }
}
