//! Sanctioned macOS own-window AppKit input dispatch (`NSView` / `NSEvent`) for headless/zero-TCC
//! automated testing of the current process's own window.
//!
//! Uses only Apple's public AppKit / CoreGraphics in-memory event constructors delivered directly
//! to our own process's `NSView` on the main dispatch queue — never calls `CGEventPost` and
//! requires zero macOS Accessibility TCC permissions.

/// Resolved macOS virtual key code, AppKit characters, and modifier flags for a key event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacKeySpec {
    pub key_code: u16,
    pub characters: String,
    pub characters_ignoring_modifiers: String,
    pub modifier_flags: u64,
}

pub const MOD_SHIFT: u64 = 1 << 17;
pub const MOD_CONTROL: u64 = 1 << 18;
pub const MOD_OPTION: u64 = 1 << 19;
pub const MOD_COMMAND: u64 = 1 << 20;
pub const MOD_FUNCTION: u64 = 1 << 23;

/// Parses modifier names (`"shift"`, `"ctrl"`, `"alt"`, `"cmd"`, `"meta"`, `"super"`) into AppKit
/// `NSEventModifierFlags` bitmask values.
pub fn parse_mac_modifiers(modifiers: &[String]) -> u64 {
    let mut flags = 0u64;
    for raw in modifiers {
        match raw.trim().to_ascii_lowercase().as_str() {
            "shift" => flags |= MOD_SHIFT,
            "ctrl" | "control" => flags |= MOD_CONTROL,
            "alt" | "opt" | "option" => flags |= MOD_OPTION,
            "cmd" | "command" | "meta" | "super" | "logo" => flags |= MOD_COMMAND,
            "fn" | "function" => flags |= MOD_FUNCTION,
            _ => {}
        }
    }
    flags
}

/// Resolves a key name (e.g. `"Return"`, `"BackSpace"`, `"Left"`, `"a"`, `"A"`, `"-"`) and modifier
/// list into a macOS ANSI virtual key code and AppKit character strings.
pub fn resolve_mac_key_spec(
    key: &str,
    modifiers: &[String],
    text: Option<&str>,
) -> Option<MacKeySpec> {
    let mut flags = parse_mac_modifiers(modifiers);
    let trimmed = key.trim();
    if key != " " && trimmed.is_empty() && text.is_none() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    let named: Option<(u16, &str, bool)> = match lower.as_str() {
        "return" | "enter" => Some((0x24, "\r", false)),
        "tab" => Some((0x30, "\t", false)),
        "space" => Some((0x31, " ", false)),
        "backspace" => Some((0x33, "\u{007f}", false)),
        "escape" | "esc" => Some((0x35, "\u{001b}", false)),
        "delete" => Some((0x75, "\u{f728}", true)),
        "left" | "arrowleft" => Some((0x7b, "\u{f702}", true)),
        "right" | "arrowright" => Some((0x7c, "\u{f703}", true)),
        "down" | "arrowdown" => Some((0x7d, "\u{f701}", true)),
        "up" | "arrowup" => Some((0x7e, "\u{f700}", true)),
        "home" => Some((0x73, "\u{f729}", true)),
        "end" => Some((0x77, "\u{f72b}", true)),
        "pageup" | "prior" => Some((0x74, "\u{f72c}", true)),
        "pagedown" | "next" => Some((0x79, "\u{f72d}", true)),
        "f1" => Some((0x7a, "\u{f704}", true)),
        "f2" => Some((0x78, "\u{f705}", true)),
        "f3" => Some((0x63, "\u{f706}", true)),
        "f4" => Some((0x76, "\u{f707}", true)),
        "f5" => Some((0x60, "\u{f708}", true)),
        "f6" => Some((0x61, "\u{f709}", true)),
        "f7" => Some((0x62, "\u{f70a}", true)),
        "f8" => Some((0x64, "\u{f70b}", true)),
        "f9" => Some((0x65, "\u{f70c}", true)),
        "f10" => Some((0x6d, "\u{f70d}", true)),
        "f11" => Some((0x67, "\u{f70e}", true)),
        "f12" => Some((0x6f, "\u{f70f}", true)),
        _ => None,
    };

    if let Some((key_code, ch, is_fn)) = named {
        if is_fn {
            flags |= MOD_FUNCTION;
        }
        return Some(MacKeySpec {
            key_code,
            characters: ch.to_string(),
            characters_ignoring_modifiers: ch.to_string(),
            modifier_flags: flags,
        });
    }

    // Handle space passed literally as " ".
    let source = text.filter(|s| !s.is_empty()).unwrap_or(key);
    let ch = source.chars().next()?;
    let (key_code, unshifted, needs_shift) = ascii_char_to_mac_keycode(ch);
    if needs_shift {
        flags |= MOD_SHIFT;
    }
    let characters = if flags & (MOD_COMMAND | MOD_CONTROL) != 0 {
        unshifted.to_string()
    } else {
        ch.to_string()
    };
    Some(MacKeySpec {
        key_code,
        characters,
        characters_ignoring_modifiers: unshifted.to_string(),
        modifier_flags: flags,
    })
}

fn ascii_char_to_mac_keycode(ch: char) -> (u16, char, bool) {
    match ch {
        'a' => (0x00, 'a', false),
        'A' => (0x00, 'a', true),
        's' => (0x01, 's', false),
        'S' => (0x01, 's', true),
        'd' => (0x02, 'd', false),
        'D' => (0x02, 'd', true),
        'f' => (0x03, 'f', false),
        'F' => (0x03, 'f', true),
        'h' => (0x04, 'h', false),
        'H' => (0x04, 'h', true),
        'g' => (0x05, 'g', false),
        'G' => (0x05, 'g', true),
        'z' => (0x06, 'z', false),
        'Z' => (0x06, 'z', true),
        'x' => (0x07, 'x', false),
        'X' => (0x07, 'x', true),
        'c' => (0x08, 'c', false),
        'C' => (0x08, 'c', true),
        'v' => (0x09, 'v', false),
        'V' => (0x09, 'v', true),
        'b' => (0x0b, 'b', false),
        'B' => (0x0b, 'b', true),
        'q' => (0x0c, 'q', false),
        'Q' => (0x0c, 'q', true),
        'w' => (0x0d, 'w', false),
        'W' => (0x0d, 'w', true),
        'e' => (0x0e, 'e', false),
        'E' => (0x0e, 'e', true),
        'r' => (0x0f, 'r', false),
        'R' => (0x0f, 'r', true),
        'y' => (0x10, 'y', false),
        'Y' => (0x10, 'y', true),
        't' => (0x11, 't', false),
        'T' => (0x11, 't', true),
        '1' => (0x12, '1', false),
        '!' => (0x12, '1', true),
        '2' => (0x13, '2', false),
        '@' => (0x13, '2', true),
        '3' => (0x14, '3', false),
        '#' => (0x14, '3', true),
        '4' => (0x15, '4', false),
        '$' => (0x15, '4', true),
        '6' => (0x16, '6', false),
        '^' => (0x16, '6', true),
        '5' => (0x17, '5', false),
        '%' => (0x17, '5', true),
        '=' => (0x18, '=', false),
        '+' => (0x18, '=', true),
        '9' => (0x19, '9', false),
        '(' => (0x19, '9', true),
        '7' => (0x1a, '7', false),
        '&' => (0x1a, '7', true),
        '-' => (0x1b, '-', false),
        '_' => (0x1b, '-', true),
        '8' => (0x1c, '8', false),
        '*' => (0x1c, '8', true),
        '0' => (0x1d, '0', false),
        ')' => (0x1d, '0', true),
        ']' => (0x1e, ']', false),
        '}' => (0x1e, ']', true),
        'o' => (0x1f, 'o', false),
        'O' => (0x1f, 'o', true),
        'u' => (0x20, 'u', false),
        'U' => (0x20, 'u', true),
        '[' => (0x21, '[', false),
        '{' => (0x21, '[', true),
        'i' => (0x22, 'i', false),
        'I' => (0x22, 'i', true),
        'p' => (0x23, 'p', false),
        'P' => (0x23, 'p', true),
        'l' => (0x25, 'l', false),
        'L' => (0x25, 'l', true),
        'j' => (0x26, 'j', false),
        'J' => (0x26, 'j', true),
        '\'' => (0x27, '\'', false),
        '"' => (0x27, '\'', true),
        'k' => (0x28, 'k', false),
        'K' => (0x28, 'k', true),
        ';' => (0x29, ';', false),
        ':' => (0x29, ';', true),
        '\\' => (0x2a, '\\', false),
        '|' => (0x2a, '\\', true),
        ',' => (0x2b, ',', false),
        '<' => (0x2b, ',', true),
        '/' => (0x2c, '/', false),
        '?' => (0x2c, '/', true),
        'n' => (0x2d, 'n', false),
        'N' => (0x2d, 'n', true),
        'm' => (0x2e, 'm', false),
        'M' => (0x2e, 'm', true),
        '.' => (0x2f, '.', false),
        '>' => (0x2f, '.', true),
        ' ' => (0x31, ' ', false),
        '`' => (0x32, '`', false),
        '~' => (0x32, '`', true),
        '\n' | '\r' => (0x24, '\r', false),
        '\t' => (0x30, '\t', false),
        other => (0x00, other, other.is_uppercase()),
    }
}

/// Expands a [`DevToolsInputEvent`] into atomic key specs when inserting text.
pub fn expand_insert_text_specs(text: &str) -> Vec<MacKeySpec> {
    text.chars()
        .filter_map(|ch| {
            let s = ch.to_string();
            resolve_mac_key_spec(&s, &[], Some(&s))
        })
        .collect()
}

#[cfg(all(target_os = "macos", feature = "input-injection"))]
pub use appkit::{dispatch_input_to_ns_view_async, pump_occluded_frame_async};

#[cfg(all(target_os = "macos", not(feature = "input-injection")))]
pub use stub::{dispatch_input_to_ns_view_async, pump_occluded_frame_async};

#[cfg(all(target_os = "macos", not(feature = "input-injection")))]
mod stub {
    use std::ffi::c_void;

    use crate::protocol::DevToolsInputEvent;

    /// No-op fallback when the `input-injection` feature is disabled.
    ///
    /// # Safety
    /// Matches the `input-injection` signature; does not dereference `ns_view`.
    pub unsafe fn pump_occluded_frame_async(_ns_view: *mut c_void) {}

    /// No-op fallback when the `input-injection` feature is disabled.
    ///
    /// # Safety
    /// Matches the `input-injection` signature; does not dereference `ns_view`.
    pub unsafe fn dispatch_input_to_ns_view_async(
        _ns_view: *mut c_void,
        _event: DevToolsInputEvent,
    ) {
    }
}

#[cfg(all(target_os = "macos", feature = "input-injection"))]
mod appkit {
    use std::ffi::{CString, c_void};
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};

    use objc2::encode::{Encode, Encoding, RefEncode};
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};

    use super::{MacKeySpec, expand_insert_text_specs, resolve_mac_key_spec};
    use crate::protocol::DevToolsInputEvent;
    use crate::recorder::PointerButton;

    static LEFT_BUTTON_DOWN: AtomicBool = AtomicBool::new(false);

    const CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
    const CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
    const CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
    const CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
    const CG_EVENT_MOUSE_MOVED: u32 = 5;
    const CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
    const CG_EVENT_OTHER_MOUSE_DOWN: u32 = 25;
    const CG_EVENT_OTHER_MOUSE_UP: u32 = 26;

    const CG_MOUSE_BUTTON_LEFT: u32 = 0;
    const CG_MOUSE_BUTTON_RIGHT: u32 = 1;
    const CG_MOUSE_BUTTON_CENTER: u32 = 2;
    const CG_MOUSE_EVENT_CLICK_STATE: u32 = 1;
    const CG_SCROLL_EVENT_UNIT_LINE: u32 = 1;

    const NS_EVENT_TYPE_KEY_DOWN: u64 = 10;
    const NS_EVENT_TYPE_KEY_UP: u64 = 11;

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    unsafe impl Encode for CGPoint {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }

    unsafe impl RefEncode for CGPoint {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    unsafe impl Encode for CGSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }

    unsafe impl RefEncode for CGSize {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    unsafe impl Encode for CGRect {
        const ENCODING: Encoding =
            Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
    }

    unsafe impl RefEncode for CGRect {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    #[repr(C)]
    struct __CGEvent {
        _private: [u8; 0],
    }

    unsafe impl RefEncode for __CGEvent {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CGEvent", &[]));
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> CGRect;
        fn CGEventCreateMouseEvent(
            source: *const c_void,
            mouse_type: u32,
            mouse_cursor_position: CGPoint,
            mouse_button: u32,
        ) -> *mut __CGEvent;
        fn CGEventCreateScrollWheelEvent(
            source: *const c_void,
            units: u32,
            wheel_count: u32,
            wheel1: i32,
            wheel2: i32,
        ) -> *mut __CGEvent;
        fn CGEventSetLocation(event: *mut __CGEvent, location: CGPoint);
        fn CGEventSetIntegerValueField(event: *mut __CGEvent, field: u32, value: i64);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }

    struct CfGuard(*mut __CGEvent);

    impl Drop for CfGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0.cast::<c_void>()) };
            }
        }
    }

    struct RetainedObjGuard(*mut AnyObject);

    impl Drop for RetainedObjGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _: () = msg_send![self.0, release];
                }
            }
        }
    }

    struct AsyncDispatchPayload {
        ns_view: *mut AnyObject,
        event: DevToolsInputEvent,
    }

    const NS_WINDOW_OCCLUSION_STATE_VISIBLE: usize = 1 << 1;

    /// Schedules a `displayLayer:` tick on the main queue when our own macOS window is occluded
    /// (e.g. behind another window or on a headless CI display where `CVDisplayLink` pauses).
    ///
    /// # Safety
    /// `ns_view` must be a valid Objective-C `NSView` pointer owned by the current process.
    pub unsafe fn pump_occluded_frame_async(ns_view: *mut c_void) {
        if ns_view.is_null() {
            return;
        }
        let view_obj = ns_view.cast::<AnyObject>();
        let retained: *mut AnyObject = unsafe { msg_send![view_obj, retain] };
        unsafe {
            dispatch_async_f(
                ptr::addr_of!(_dispatch_main_q),
                retained.cast::<c_void>(),
                run_pump_occluded_frame,
            );
        }
    }

    extern "C" fn run_pump_occluded_frame(ctx: *mut c_void) {
        if ctx.is_null() {
            return;
        }
        let ns_view = ctx.cast::<AnyObject>();
        let _view_guard = RetainedObjGuard(ns_view);
        unsafe {
            let ns_window: *mut AnyObject = msg_send![ns_view, window];
            if ns_window.is_null() {
                return;
            }
            let occlusion: usize = msg_send![ns_window, occlusionState];
            if (occlusion & NS_WINDOW_OCCLUSION_STATE_VISIBLE) == 0 {
                let display_sel = objc2::sel!(displayLayer:);
                let responds: Bool = msg_send![ns_view, respondsToSelector: display_sel];
                if responds.as_bool() {
                    let _: () = msg_send![ns_view, displayLayer: ptr::null::<AnyObject>()];
                }
            }
        }
    }

    /// Schedules an input event to be dispatched onto our own `NSView` on the next main-queue
    /// RunLoop turn, preventing re-entrancy into active UI engine borrows.
    ///
    /// # Safety
    /// `ns_view` must be a valid Objective-C `NSView` pointer owned by the current process.
    pub unsafe fn dispatch_input_to_ns_view_async(ns_view: *mut c_void, event: DevToolsInputEvent) {
        if ns_view.is_null() {
            return;
        }
        let view_obj = ns_view.cast::<AnyObject>();
        let retained: *mut AnyObject = unsafe { msg_send![view_obj, retain] };
        let payload = Box::into_raw(Box::new(AsyncDispatchPayload {
            ns_view: retained,
            event,
        }));
        unsafe {
            dispatch_async_f(
                ptr::addr_of!(_dispatch_main_q),
                payload.cast::<c_void>(),
                run_dispatched_input,
            );
        }
    }

    extern "C" fn run_dispatched_input(ctx: *mut c_void) {
        if ctx.is_null() {
            return;
        }
        let payload = unsafe { Box::from_raw(ctx.cast::<AsyncDispatchPayload>()) };
        let _view_guard = RetainedObjGuard(payload.ns_view);
        unsafe {
            dispatch_input_to_ns_view_sync(payload.ns_view, &payload.event);
        }
    }

    unsafe fn view_logical_to_window_point(ns_view: *mut AnyObject, x: f32, y: f32) -> CGPoint {
        let is_flipped: Bool = unsafe { msg_send![ns_view, isFlipped] };
        let bounds: CGRect = unsafe { msg_send![ns_view, bounds] };
        let view_pt = if is_flipped.as_bool() {
            CGPoint {
                x: f64::from(x),
                y: f64::from(y),
            }
        } else {
            CGPoint {
                x: f64::from(x),
                y: bounds.size.height - f64::from(y),
            }
        };
        unsafe { msg_send![ns_view, convertPoint: view_pt, toView: ptr::null::<AnyObject>()] }
    }

    unsafe fn window_point_to_cgevent_point(win_pt: CGPoint) -> CGPoint {
        let main_h = unsafe { CGDisplayBounds(CGMainDisplayID()).size.height };
        CGPoint {
            x: win_pt.x,
            y: main_h - win_pt.y,
        }
    }

    unsafe fn make_ns_string(s: &str) -> Option<*mut AnyObject> {
        let cls = AnyClass::get(c"NSString")?;
        let cstr = CString::new(s).ok()?;
        let obj: *mut AnyObject = unsafe { msg_send![cls, stringWithUTF8String: cstr.as_ptr()] };
        (!obj.is_null()).then_some(obj)
    }

    unsafe fn current_uptime() -> f64 {
        let Some(cls) = AnyClass::get(c"NSProcessInfo") else {
            return 0.0;
        };
        let info: *mut AnyObject = unsafe { msg_send![cls, processInfo] };
        if info.is_null() {
            return 0.0;
        }
        unsafe { msg_send![info, systemUptime] }
    }

    unsafe fn dispatch_cg_mouse(
        ns_view: *mut AnyObject,
        x: f32,
        y: f32,
        cg_type: u32,
        cg_button: u32,
        selector: &str,
    ) {
        let win_pt = unsafe { view_logical_to_window_point(ns_view, x, y) };
        let cg_pt = unsafe { window_point_to_cgevent_point(win_pt) };
        let cg_ev = unsafe { CGEventCreateMouseEvent(ptr::null(), cg_type, cg_pt, cg_button) };
        let _cg_guard = CfGuard(cg_ev);
        if cg_ev.is_null() {
            return;
        }
        unsafe { CGEventSetIntegerValueField(cg_ev, CG_MOUSE_EVENT_CLICK_STATE, 1) };

        let Some(ns_event_cls) = AnyClass::get(c"NSEvent") else {
            return;
        };
        let ns_ev: *mut AnyObject = unsafe { msg_send![ns_event_cls, eventWithCGEvent: cg_ev] };
        if ns_ev.is_null() {
            return;
        }
        unsafe {
            match selector {
                "mouseMoved:" => {
                    let _: () = msg_send![ns_view, mouseMoved: ns_ev];
                }
                "mouseDragged:" => {
                    let _: () = msg_send![ns_view, mouseDragged: ns_ev];
                }
                "mouseDown:" => {
                    let _: () = msg_send![ns_view, mouseDown: ns_ev];
                }
                "mouseUp:" => {
                    let _: () = msg_send![ns_view, mouseUp: ns_ev];
                }
                "rightMouseDown:" => {
                    let _: () = msg_send![ns_view, rightMouseDown: ns_ev];
                }
                "rightMouseUp:" => {
                    let _: () = msg_send![ns_view, rightMouseUp: ns_ev];
                }
                "otherMouseDown:" => {
                    let _: () = msg_send![ns_view, otherMouseDown: ns_ev];
                }
                "otherMouseUp:" => {
                    let _: () = msg_send![ns_view, otherMouseUp: ns_ev];
                }
                _ => {}
            }
        }
    }

    unsafe fn dispatch_scroll(ns_view: *mut AnyObject, x: f32, y: f32, delta_x: f32, delta_y: f32) {
        let win_pt = unsafe { view_logical_to_window_point(ns_view, x, y) };
        let cg_pt = unsafe { window_point_to_cgevent_point(win_pt) };
        let dy = delta_y.round().clamp(-50.0, 50.0) as i32;
        let dx = delta_x.round().clamp(-50.0, 50.0) as i32;
        let cg_ev = unsafe {
            CGEventCreateScrollWheelEvent(ptr::null(), CG_SCROLL_EVENT_UNIT_LINE, 2, dy, dx)
        };
        let _cg_guard = CfGuard(cg_ev);
        if cg_ev.is_null() {
            return;
        }
        unsafe { CGEventSetLocation(cg_ev, cg_pt) };
        let Some(ns_event_cls) = AnyClass::get(c"NSEvent") else {
            return;
        };
        let ns_ev: *mut AnyObject = unsafe { msg_send![ns_event_cls, eventWithCGEvent: cg_ev] };
        if ns_ev.is_null() {
            return;
        }
        unsafe {
            let _: () = msg_send![ns_view, scrollWheel: ns_ev];
        }
    }

    unsafe fn dispatch_key(ns_view: *mut AnyObject, spec: &MacKeySpec, is_down: bool) {
        let Some(ns_event_cls) = AnyClass::get(c"NSEvent") else {
            return;
        };
        let Some(chars) = (unsafe { make_ns_string(&spec.characters) }) else {
            return;
        };
        let Some(chars_unmod) = (unsafe { make_ns_string(&spec.characters_ignoring_modifiers) })
        else {
            return;
        };
        let ns_window: *mut AnyObject = unsafe { msg_send![ns_view, window] };
        let window_number: isize = if ns_window.is_null() {
            0
        } else {
            unsafe { msg_send![ns_window, windowNumber] }
        };
        let timestamp = unsafe { current_uptime() };
        let event_type = if is_down {
            NS_EVENT_TYPE_KEY_DOWN
        } else {
            NS_EVENT_TYPE_KEY_UP
        };
        let origin = CGPoint { x: 0.0, y: 0.0 };
        let ns_ev: *mut AnyObject = unsafe {
            msg_send![
                ns_event_cls,
                keyEventWithType: event_type,
                location: origin,
                modifierFlags: spec.modifier_flags,
                timestamp: timestamp,
                windowNumber: window_number,
                context: ptr::null::<AnyObject>(),
                characters: chars,
                charactersIgnoringModifiers: chars_unmod,
                isARepeat: Bool::NO,
                keyCode: spec.key_code
            ]
        };
        if ns_ev.is_null() {
            return;
        }
        unsafe {
            if is_down {
                let _: () = msg_send![ns_view, keyDown: ns_ev];
            } else {
                let _: () = msg_send![ns_view, keyUp: ns_ev];
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct NSRange {
        location: usize,
        length: usize,
    }

    unsafe impl Encode for NSRange {
        const ENCODING: Encoding =
            Encoding::Struct("_NSRange", &[usize::ENCODING, usize::ENCODING]);
    }

    unsafe impl RefEncode for NSRange {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    const NS_NOT_FOUND: usize = usize::MAX;

    unsafe fn is_winit_view(ns_view: *mut AnyObject) -> bool {
        if ns_view.is_null() {
            return false;
        }
        unsafe {
            (*ns_view)
                .class()
                .name()
                .to_string_lossy()
                .contains("Winit")
        }
    }

    unsafe fn dispatch_insert_text(ns_view: *mut AnyObject, text: &str) {
        if text.is_empty() {
            return;
        }
        // Winit's `WinitView::insertText:replacementRange:` ignores calls unless IME marked text
        // is already active, so Winit views must receive synthetic `keyDown:`/`keyUp:` events
        // carrying the UTF-8 characters (which `WinitView::key_down` forwards into `KeyboardInput`).
        if !(unsafe { is_winit_view(ns_view) })
            && let Some(ns_text) = unsafe { make_ns_string(text) }
        {
            let replace_sel = objc2::sel!(insertText:replacementRange:);
            let responds_replace: Bool =
                unsafe { msg_send![ns_view, respondsToSelector: replace_sel] };
            if responds_replace.as_bool() {
                let range = NSRange {
                    location: NS_NOT_FOUND,
                    length: 0,
                };
                unsafe {
                    let _: () = msg_send![ns_view, insertText: ns_text, replacementRange: range];
                }
                return;
            }
            let simple_sel = objc2::sel!(insertText:);
            let responds_simple: Bool =
                unsafe { msg_send![ns_view, respondsToSelector: simple_sel] };
            if responds_simple.as_bool() {
                unsafe {
                    let _: () = msg_send![ns_view, insertText: ns_text];
                }
                return;
            }
        }
        for spec in expand_insert_text_specs(text) {
            unsafe {
                dispatch_key(ns_view, &spec, true);
                dispatch_key(ns_view, &spec, false);
            }
        }
    }

    unsafe fn dispatch_input_to_ns_view_sync(ns_view: *mut AnyObject, event: &DevToolsInputEvent) {
        if ns_view.is_null() {
            return;
        }
        let ns_window: *mut AnyObject = unsafe { msg_send![ns_view, window] };
        if ns_window.is_null() {
            return;
        }

        match event {
            DevToolsInputEvent::MouseMove { x, y } => {
                if !x.is_finite() || !y.is_finite() {
                    return;
                }
                if LEFT_BUTTON_DOWN.load(Ordering::Acquire) {
                    unsafe {
                        dispatch_cg_mouse(
                            ns_view,
                            *x,
                            *y,
                            CG_EVENT_LEFT_MOUSE_DRAGGED,
                            CG_MOUSE_BUTTON_LEFT,
                            "mouseDragged:",
                        );
                    }
                } else {
                    unsafe {
                        dispatch_cg_mouse(
                            ns_view,
                            *x,
                            *y,
                            CG_EVENT_MOUSE_MOVED,
                            CG_MOUSE_BUTTON_LEFT,
                            "mouseMoved:",
                        );
                    }
                }
            }
            DevToolsInputEvent::MouseDown { x, y, button } => {
                if !x.is_finite() || !y.is_finite() {
                    return;
                }
                let (cg_type, cg_btn, sel) = match button {
                    PointerButton::Left => {
                        LEFT_BUTTON_DOWN.store(true, Ordering::Release);
                        (CG_EVENT_LEFT_MOUSE_DOWN, CG_MOUSE_BUTTON_LEFT, "mouseDown:")
                    }
                    PointerButton::Right => (
                        CG_EVENT_RIGHT_MOUSE_DOWN,
                        CG_MOUSE_BUTTON_RIGHT,
                        "rightMouseDown:",
                    ),
                    PointerButton::Middle | PointerButton::Other => (
                        CG_EVENT_OTHER_MOUSE_DOWN,
                        CG_MOUSE_BUTTON_CENTER,
                        "otherMouseDown:",
                    ),
                };
                unsafe { dispatch_cg_mouse(ns_view, *x, *y, cg_type, cg_btn, sel) };
            }
            DevToolsInputEvent::MouseUp { x, y, button } => {
                if !x.is_finite() || !y.is_finite() {
                    return;
                }
                let (cg_type, cg_btn, sel) = match button {
                    PointerButton::Left => {
                        LEFT_BUTTON_DOWN.store(false, Ordering::Release);
                        (CG_EVENT_LEFT_MOUSE_UP, CG_MOUSE_BUTTON_LEFT, "mouseUp:")
                    }
                    PointerButton::Right => (
                        CG_EVENT_RIGHT_MOUSE_UP,
                        CG_MOUSE_BUTTON_RIGHT,
                        "rightMouseUp:",
                    ),
                    PointerButton::Middle | PointerButton::Other => (
                        CG_EVENT_OTHER_MOUSE_UP,
                        CG_MOUSE_BUTTON_CENTER,
                        "otherMouseUp:",
                    ),
                };
                unsafe { dispatch_cg_mouse(ns_view, *x, *y, cg_type, cg_btn, sel) };
            }
            DevToolsInputEvent::Scroll {
                x,
                y,
                delta_x,
                delta_y,
            } => {
                if !x.is_finite() || !y.is_finite() {
                    return;
                }
                unsafe { dispatch_scroll(ns_view, *x, *y, *delta_x, *delta_y) };
            }
            DevToolsInputEvent::KeyDown {
                key,
                modifiers,
                text,
            } => {
                if let Some(spec) = resolve_mac_key_spec(key, modifiers, text.as_deref()) {
                    unsafe { dispatch_key(ns_view, &spec, true) };
                }
            }
            DevToolsInputEvent::KeyUp { key, modifiers } => {
                if let Some(spec) = resolve_mac_key_spec(key, modifiers, None) {
                    unsafe { dispatch_key(ns_view, &spec, false) };
                }
            }
            DevToolsInputEvent::InsertText { text } => {
                unsafe { dispatch_insert_text(ns_view, text) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_mac_modifiers_normalizes_aliases_case_whitespace_and_ignores_unknown() {
        assert_eq!(parse_mac_modifiers(&[]), 0);
        assert_eq!(
            parse_mac_modifiers(&[
                " Ctrl ".into(),
                "SHIFT".into(),
                "opt".into(),
                "meta".into(),
                "fn".into(),
            ]),
            MOD_CONTROL | MOD_SHIFT | MOD_OPTION | MOD_COMMAND | MOD_FUNCTION
        );
        assert_eq!(
            parse_mac_modifiers(&[
                "control".into(),
                "option".into(),
                "super".into(),
                "function".into(),
            ]),
            MOD_CONTROL | MOD_OPTION | MOD_COMMAND | MOD_FUNCTION
        );
        assert_eq!(
            parse_mac_modifiers(&["logo".into(), "unknown".into(), "".into()]),
            MOD_COMMAND
        );
    }

    #[test]
    fn resolve_mac_key_spec_maps_named_shortcuts_and_shifted_ascii() {
        // Cmd+Shift+A verifies unshifted-character normalization under MOD_COMMAND.
        assert_eq!(
            resolve_mac_key_spec("A", &["cmd".into()], None),
            Some(MacKeySpec {
                key_code: 0x00,
                characters: "a".into(),
                characters_ignoring_modifiers: "a".into(),
                modifier_flags: MOD_COMMAND | MOD_SHIFT,
            })
        );
        assert_eq!(
            resolve_mac_key_spec("Left", &["alt".into()], None),
            Some(MacKeySpec {
                key_code: 0x7b,
                characters: "\u{f702}".into(),
                characters_ignoring_modifiers: "\u{f702}".into(),
                modifier_flags: MOD_OPTION | MOD_FUNCTION,
            })
        );
        assert_eq!(
            resolve_mac_key_spec("BackSpace", &[], None),
            Some(MacKeySpec {
                key_code: 0x33,
                characters: "\u{007f}".into(),
                characters_ignoring_modifiers: "\u{007f}".into(),
                modifier_flags: 0,
            })
        );
        assert_eq!(
            resolve_mac_key_spec("Return", &[], None),
            Some(MacKeySpec {
                key_code: 0x24,
                characters: "\r".into(),
                characters_ignoring_modifiers: "\r".into(),
                modifier_flags: 0,
            })
        );
        assert_eq!(
            resolve_mac_key_spec(" ", &[], None),
            Some(MacKeySpec {
                key_code: 0x31,
                characters: " ".into(),
                characters_ignoring_modifiers: " ".into(),
                modifier_flags: 0,
            })
        );
        assert_eq!(
            resolve_mac_key_spec("D", &[], Some("D")),
            Some(MacKeySpec {
                key_code: 0x02,
                characters: "D".into(),
                characters_ignoring_modifiers: "d".into(),
                modifier_flags: MOD_SHIFT,
            })
        );

        assert_eq!(
            expand_insert_text_specs("Hi !"),
            vec![
                MacKeySpec {
                    key_code: 0x04,
                    characters: "H".into(),
                    characters_ignoring_modifiers: "h".into(),
                    modifier_flags: MOD_SHIFT,
                },
                MacKeySpec {
                    key_code: 0x22,
                    characters: "i".into(),
                    characters_ignoring_modifiers: "i".into(),
                    modifier_flags: 0,
                },
                MacKeySpec {
                    key_code: 0x31,
                    characters: " ".into(),
                    characters_ignoring_modifiers: " ".into(),
                    modifier_flags: 0,
                },
                MacKeySpec {
                    key_code: 0x12,
                    characters: "!".into(),
                    characters_ignoring_modifiers: "1".into(),
                    modifier_flags: MOD_SHIFT,
                },
            ]
        );
        assert!(expand_insert_text_specs("").is_empty());
        assert_eq!(resolve_mac_key_spec("", &[], None), None);
        assert_eq!(resolve_mac_key_spec("", &[], Some("")), None);

        // Function keys F1-F12 map to Apple virtual keycodes with MOD_FUNCTION.
        assert_eq!(
            resolve_mac_key_spec("F1", &[], None),
            Some(MacKeySpec {
                key_code: 0x7a,
                characters: "\u{f704}".into(),
                characters_ignoring_modifiers: "\u{f704}".into(),
                modifier_flags: MOD_FUNCTION,
            })
        );
        assert_eq!(
            resolve_mac_key_spec("f12", &["cmd".into()], None),
            Some(MacKeySpec {
                key_code: 0x6f,
                characters: "\u{f70f}".into(),
                characters_ignoring_modifiers: "\u{f70f}".into(),
                modifier_flags: MOD_COMMAND | MOD_FUNCTION,
            })
        );
    }
}
