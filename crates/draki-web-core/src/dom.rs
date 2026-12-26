//! Live browser DOM mounting, RAII event listener management, and animation frame driver (`wasm32`).

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use draki_runtime::{AppCommand, ThemeMessage, ThemeMode};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen::closure::Closure;
use web_sys::{
    Document, Element, Event, EventTarget, HtmlElement, HtmlInputElement, HtmlSelectElement,
    HtmlTextAreaElement, KeyboardEvent, PointerEvent, Window,
};

use crate::error::WebError;
use crate::node::{WebKeyEvent, WebPointerEvent};
use crate::runtime::{WebApplication, WebController};

thread_local! {
    static ACTIVE_MOUNT: RefCell<Option<Box<dyn Any>>> = const { RefCell::new(None) };
}

/// RAII guard that removes a DOM event listener on drop, preventing closure leaks on re-render.
struct EventListenerGuard {
    target: EventTarget,
    event_type: &'static str,
    closure: Closure<dyn FnMut(Event)>,
}

impl EventListenerGuard {
    fn attach<F>(target: EventTarget, event_type: &'static str, cb: F) -> Result<Self, WebError>
    where
        F: FnMut(Event) + 'static,
    {
        let closure = Closure::wrap(Box::new(cb) as Box<dyn FnMut(Event)>);
        target
            .add_event_listener_with_callback(event_type, closure.as_ref().unchecked_ref())
            .map_err(|_| WebError::DomUnavailable {
                message: format!("failed to attach `{event_type}` listener"),
            })?;
        Ok(Self {
            target,
            event_type,
            closure,
        })
    }
}

impl Drop for EventListenerGuard {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback(
            self.event_type,
            self.closure.as_ref().unchecked_ref(),
        );
    }
}

struct BrowserMount<A: WebApplication + 'static> {
    window: Window,
    document: Document,
    root: Element,
    style_el: Element,
    controller: WebController<A>,
    node_guards: Vec<EventListenerGuard>,
    window_guards: Vec<EventListenerGuard>,
    last_synced_url: Option<String>,
    raf_scheduled: bool,
}

impl<A: WebApplication + 'static> BrowserMount<A> {
    fn sync_dom(mount: &Rc<RefCell<Self>>) {
        let (html, css, title, theme, pathname, handler_ids, needs_raf) = {
            let mut inner = mount.borrow_mut();
            inner.controller.render();
            inner.node_guards.clear();
            let rendered = inner.controller.rendered();
            (
                rendered.html.clone(),
                rendered.scoped_css.clone(),
                inner.controller.title().to_string(),
                inner.controller.app().theme_mode(),
                inner.controller.app().pathname().map(ToString::to_string),
                rendered.handlers.keys().cloned().collect::<Vec<_>>(),
                inner.controller.has_active_animations(),
            )
        };

        {
            let mut inner = mount.borrow_mut();
            inner.document.set_title(&title);
            if let Some(doc_el) = inner.document.document_element() {
                let theme_str = match theme {
                    ThemeMode::Dark => "dark",
                    ThemeMode::Light => "light",
                };
                let _ = doc_el.set_attribute("data-theme", theme_str);
            }
            if inner.controller.config().sync_browser_history
                && let Some(path) = pathname
                && inner.last_synced_url.as_deref() != Some(path.as_str())
            {
                sync_browser_location(
                    &inner.window,
                    &path,
                    inner.controller.config().use_hash_routing,
                );
                inner.last_synced_url = Some(path);
            }
            inner.style_el.set_text_content(Some(&css));
            inner.root.set_inner_html(&html);

            for draki_id in handler_ids {
                let escaped_id = escape_css_attr_value(&draki_id);
                let selector = format!("[data-draki-id=\"{escaped_id}\"]");
                let Ok(Some(el)) = inner.root.query_selector(&selector) else {
                    continue;
                };
                let Some(handlers) = inner.controller.rendered().handlers.get(&draki_id) else {
                    continue;
                };
                let has_click = handlers.on_click.is_some();
                let has_input = handlers.on_input.is_some();
                let has_submit = handlers.on_submit.is_some();
                let has_toggle = handlers.on_toggle.is_some();
                let has_slide = handlers.on_slide.is_some();
                let has_select = handlers.on_select.is_some();
                let has_mouse_enter = handlers.on_mouse_enter.is_some();
                let has_mouse_leave = handlers.on_mouse_leave.is_some();
                let has_keydown = handlers.on_key_down.is_some();
                let has_pdown = handlers.on_pointer_down.is_some();
                let has_pmove = handlers.on_pointer_move.is_some();
                let has_pup = handlers.on_pointer_up.is_some();
                let has_scroll = handlers.on_scroll.is_some();

                let target: EventTarget = el.clone().into();
                if has_click {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) = EventListenerGuard::attach(target.clone(), "click", move |ev| {
                        ev.prevent_default();
                        {
                            let mut s = m.borrow_mut();
                            s.controller.click(&id);
                        }
                        BrowserMount::sync_dom(&m);
                    }) {
                        inner.node_guards.push(guard);
                    }
                }
                if has_input {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) = EventListenerGuard::attach(target.clone(), "input", move |ev| {
                        if let Some(val) = extract_string_value(&ev) {
                            {
                                let mut s = m.borrow_mut();
                                s.controller.input(&id, val);
                            }
                            BrowserMount::sync_dom(&m);
                        }
                    }) {
                        inner.node_guards.push(guard);
                    }
                }
                if has_submit {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) =
                        EventListenerGuard::attach(target.clone(), "keydown", move |ev| {
                            if let Ok(kev) = ev.dyn_into::<KeyboardEvent>()
                                && kev.key() == "Enter"
                            {
                                kev.prevent_default();
                                {
                                    let mut s = m.borrow_mut();
                                    s.controller.submit(&id);
                                }
                                BrowserMount::sync_dom(&m);
                            }
                        })
                    {
                        inner.node_guards.push(guard);
                    }
                }
                if has_toggle {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) = EventListenerGuard::attach(target.clone(), "change", move |ev| {
                        if let Some(input) = ev
                            .current_target()
                            .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
                        {
                            let checked = input.checked();
                            {
                                let mut s = m.borrow_mut();
                                s.controller.toggle(&id, checked);
                            }
                            BrowserMount::sync_dom(&m);
                        }
                    }) {
                        inner.node_guards.push(guard);
                    }
                }
                if has_slide {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) = EventListenerGuard::attach(target.clone(), "input", move |ev| {
                        if let Some(val) = extract_string_value(&ev)
                            && let Ok(num) = val.parse::<f32>()
                        {
                            {
                                let mut s = m.borrow_mut();
                                s.controller.slide(&id, num);
                            }
                            BrowserMount::sync_dom(&m);
                        }
                    }) {
                        inner.node_guards.push(guard);
                    }
                }
                if has_select {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) = EventListenerGuard::attach(target.clone(), "change", move |ev| {
                        if let Some(val) = extract_string_value(&ev) {
                            {
                                let mut s = m.borrow_mut();
                                s.controller.select(&id, val);
                            }
                            BrowserMount::sync_dom(&m);
                        }
                    }) {
                        inner.node_guards.push(guard);
                    }
                }
                if has_mouse_enter {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) =
                        EventListenerGuard::attach(target.clone(), "mouseenter", move |_| {
                            {
                                let mut s = m.borrow_mut();
                                s.controller.mouse_enter(&id);
                            }
                            BrowserMount::sync_dom(&m);
                        })
                    {
                        inner.node_guards.push(guard);
                    }
                }
                if has_mouse_leave {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) =
                        EventListenerGuard::attach(target.clone(), "mouseleave", move |_| {
                            {
                                let mut s = m.borrow_mut();
                                s.controller.mouse_leave(&id);
                            }
                            BrowserMount::sync_dom(&m);
                        })
                    {
                        inner.node_guards.push(guard);
                    }
                }
                if has_keydown {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) = EventListenerGuard::attach(target.clone(), "keydown", move |ev| {
                        if let Ok(kev) = ev.dyn_into::<KeyboardEvent>() {
                            let event = WebKeyEvent {
                                key: kev.key(),
                                ctrl: kev.ctrl_key(),
                                alt: kev.alt_key(),
                                shift: kev.shift_key(),
                                meta: kev.meta_key(),
                            };
                            {
                                let mut s = m.borrow_mut();
                                s.controller.key_down(&id, event);
                            }
                            BrowserMount::sync_dom(&m);
                        }
                    }) {
                        inner.node_guards.push(guard);
                    }
                }
                if has_pdown {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) =
                        EventListenerGuard::attach(target.clone(), "pointerdown", move |ev| {
                            if let Ok(pev) = ev.dyn_into::<PointerEvent>() {
                                let event = WebPointerEvent {
                                    x: pev.client_x() as f32,
                                    y: pev.client_y() as f32,
                                    button: pev.button(),
                                };
                                {
                                    let mut s = m.borrow_mut();
                                    s.controller.pointer_down(&id, event);
                                }
                                BrowserMount::sync_dom(&m);
                            }
                        })
                    {
                        inner.node_guards.push(guard);
                    }
                }
                if has_pmove {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) =
                        EventListenerGuard::attach(target.clone(), "pointermove", move |ev| {
                            if let Ok(pev) = ev.dyn_into::<PointerEvent>() {
                                let event = WebPointerEvent {
                                    x: pev.client_x() as f32,
                                    y: pev.client_y() as f32,
                                    button: pev.button(),
                                };
                                {
                                    let mut s = m.borrow_mut();
                                    s.controller.pointer_move(&id, event);
                                }
                                BrowserMount::sync_dom(&m);
                            }
                        })
                    {
                        inner.node_guards.push(guard);
                    }
                }
                if has_pup {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) =
                        EventListenerGuard::attach(target.clone(), "pointerup", move |ev| {
                            if let Ok(pev) = ev.dyn_into::<PointerEvent>() {
                                let event = WebPointerEvent {
                                    x: pev.client_x() as f32,
                                    y: pev.client_y() as f32,
                                    button: pev.button(),
                                };
                                {
                                    let mut s = m.borrow_mut();
                                    s.controller.pointer_up(&id, event);
                                }
                                BrowserMount::sync_dom(&m);
                            }
                        })
                    {
                        inner.node_guards.push(guard);
                    }
                }
                if has_scroll {
                    let m = Rc::clone(mount);
                    let id = draki_id.clone();
                    if let Ok(guard) = EventListenerGuard::attach(target, "scroll", move |ev| {
                        if let Some(el) = ev
                            .current_target()
                            .and_then(|t| t.dyn_into::<HtmlElement>().ok())
                        {
                            let offset = el.scroll_top() as f32;
                            {
                                let mut s = m.borrow_mut();
                                s.controller.scroll(&id, offset);
                            }
                            BrowserMount::sync_dom(&m);
                        }
                    }) {
                        inner.node_guards.push(guard);
                    }
                }
            }
        }

        if needs_raf {
            Self::schedule_raf(mount);
        }
    }

    fn schedule_raf(mount: &Rc<RefCell<Self>>) {
        let window = {
            let mut inner = mount.borrow_mut();
            if inner.raf_scheduled {
                return;
            }
            inner.raf_scheduled = true;
            inner.window.clone()
        };
        let m = Rc::clone(mount);
        let cb = Closure::once_into_js(move |_ts: f64| {
            {
                let mut inner = m.borrow_mut();
                inner.raf_scheduled = false;
                inner.controller.tick(1.0 / 60.0);
            }
            BrowserMount::sync_dom(&m);
        });
        if window
            .request_animation_frame(cb.as_ref().unchecked_ref())
            .is_err()
        {
            mount.borrow_mut().raf_scheduled = false;
        }
    }
}

/// Mounts a [`WebController`] into the browser DOM and registers history/theme listeners.
/// Replaces and cleanly tears down any previously mounted application instance.
pub fn mount_web_app<A: WebApplication + 'static>(
    mut controller: WebController<A>,
) -> Result<(), WebError> {
    let window = web_sys::window().ok_or_else(|| WebError::DomUnavailable {
        message: "window object is unavailable".to_string(),
    })?;
    let document = window.document().ok_or_else(|| WebError::DomUnavailable {
        message: "document object is unavailable".to_string(),
    })?;

    let selector = controller.config().mount_selector.clone();
    let root = document
        .query_selector(&selector)
        .ok()
        .flatten()
        .or_else(|| document.body().map(Into::into))
        .ok_or(WebError::MountTargetNotFound { selector })?;

    let style_el = document
        .query_selector("style[data-draki-styles]")
        .ok()
        .flatten()
        .or_else(|| {
            let el = document.create_element("style").ok()?;
            let _ = el.set_attribute("data-draki-styles", "true");
            if let Some(head) = document.head() {
                let _ = head.append_child(&el);
            }
            Some(el)
        })
        .ok_or_else(|| WebError::DomUnavailable {
            message: "failed to create <style> element".to_string(),
        })?;

    controller.mount()?;

    if controller.config().sync_system_theme
        && let Ok(Some(mql)) = window.match_media("(prefers-color-scheme: dark)")
    {
        let theme_msg = if mql.matches() {
            ThemeMessage::SetDark
        } else {
            ThemeMessage::SetLight
        };
        if let Some(handle) = controller.handle() {
            let _ = handle.send(AppCommand::Theme(theme_msg));
        }
    }

    let sync_history = controller.config().sync_browser_history;
    let use_hash = controller.config().use_hash_routing;
    let initial_url = current_browser_path(&window, use_hash);
    let mount = Rc::new(RefCell::new(BrowserMount {
        window: window.clone(),
        document,
        root,
        style_el,
        controller,
        node_guards: Vec::new(),
        window_guards: Vec::new(),
        last_synced_url: Some(initial_url),
        raf_scheduled: false,
    }));

    {
        let weak_mount = Rc::downgrade(&mount);
        mount.borrow_mut().controller.set_async_wake(Rc::new(move || {
            if let Some(live) = weak_mount.upgrade() {
                BrowserMount::sync_dom(&live);
            }
        }));
    }

    if sync_history {
        let m = Rc::clone(&mount);
        let event_name = if use_hash { "hashchange" } else { "popstate" };
        let win_target: EventTarget = window.clone().into();
        let win_for_cb = window.clone();
        if let Ok(guard) = EventListenerGuard::attach(win_target, event_name, move |_| {
            let raw = current_browser_path(&win_for_cb, use_hash);
            {
                let mut inner = m.borrow_mut();
                inner.last_synced_url = Some(raw.clone());
                inner.controller.navigate(&raw);
            }
            BrowserMount::sync_dom(&m);
        }) {
            mount.borrow_mut().window_guards.push(guard);
        }
    }

    BrowserMount::sync_dom(&mount);
    ACTIVE_MOUNT.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(mount));
    });
    Ok(())
}

/// Best-effort browser clipboard write helper invoked by `WebEffect::ClipboardWrite`.
pub(crate) fn write_browser_clipboard(text: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let clipboard = window.navigator().clipboard();
    let _ = clipboard.write_text(text);
}

fn current_browser_path(window: &Window, use_hash: bool) -> String {
    let loc = window.location();
    if use_hash {
        loc.hash()
            .ok()
            .map(|h| h.trim_start_matches('#').to_string())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "/".to_string())
    } else {
        let path = loc.pathname().unwrap_or_else(|_| "/".to_string());
        let search = loc.search().unwrap_or_default();
        format!("{path}{search}")
    }
}

fn sync_browser_location(window: &Window, path: &str, use_hash: bool) {
    if use_hash {
        let expected = if path.starts_with('#') {
            path.to_string()
        } else {
            format!("#{path}")
        };
        if window.location().hash().ok().as_deref() != Some(expected.as_str()) {
            let _ = window.location().set_hash(&expected);
        }
    } else if current_browser_path(window, false) != path
        && let Ok(history) = window.history()
    {
        let _ = history.push_state_with_url(&JsValue::NULL, "", Some(path));
    }
}

fn escape_css_attr_value(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('"', "\\\"")
}

fn extract_string_value(ev: &Event) -> Option<String> {
    let target = ev.current_target()?;
    if let Ok(input) = target.clone().dyn_into::<HtmlInputElement>() {
        return Some(input.value());
    }
    if let Ok(area) = target.clone().dyn_into::<HtmlTextAreaElement>() {
        return Some(area.value());
    }
    if let Ok(sel) = target.dyn_into::<HtmlSelectElement>() {
        return Some(sel.value());
    }
    None
}
