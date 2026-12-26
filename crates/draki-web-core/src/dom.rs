//! Live browser DOM mounting, RAII event listener management, and animation frame driver (`wasm32`).

use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use draki_runtime::ThemeMode;
use draki_runtime::shortcut::{KeyCode, Shortcut, ShortcutKeyEvent, ShortcutModifiers};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Document, Element, Event, EventTarget, HtmlElement, HtmlInputElement, HtmlSelectElement,
    HtmlTextAreaElement, KeyboardEvent, PointerEvent, Window,
};

use crate::error::WebError;
use crate::node::{WebHandlers, WebKeyEvent, WebPointerEvent};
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

#[derive(Clone, Copy)]
struct HandlerBindingFlags {
    click: bool,
    input: bool,
    submit: bool,
    toggle: bool,
    slide: bool,
    select: bool,
    mouse_enter: bool,
    mouse_leave: bool,
    key_down: bool,
    pointer_down: bool,
    pointer_move: bool,
    pointer_up: bool,
    scroll: bool,
}

impl HandlerBindingFlags {
    fn from_handlers<M>(h: &WebHandlers<M>) -> Self {
        Self {
            click: h.on_click.is_some(),
            input: h.on_input.is_some(),
            submit: h.on_submit.is_some(),
            toggle: h.on_toggle.is_some(),
            slide: h.on_slide.is_some(),
            select: h.on_select.is_some(),
            mouse_enter: h.on_mouse_enter.is_some(),
            mouse_leave: h.on_mouse_leave.is_some(),
            key_down: h.on_key_down.is_some() || h.on_key_down_many.is_some(),
            pointer_down: h.on_pointer_down.is_some() || h.on_pointer_down_many.is_some(),
            pointer_move: h.on_pointer_move.is_some() || h.on_pointer_move_many.is_some(),
            pointer_up: h.on_pointer_up.is_some() || h.on_pointer_up_many.is_some(),
            scroll: h.on_scroll.is_some(),
        }
    }
}

struct DomSyncPlan {
    window: Window,
    document: Document,
    root: Element,
    style_el: Element,
    html: String,
    css: String,
    title: String,
    theme: ThemeMode,
    location_sync: Option<(String, bool)>,
    bindings: Vec<(String, HandlerBindingFlags)>,
    needs_raf: bool,
    stale_raf_id: Option<i32>,
}

struct ElementKey {
    attr: &'static str,
    value: String,
}

impl ElementKey {
    fn from_element(el: &Element) -> Option<Self> {
        for attr in ["id", "data-testid", "data-draki-id"] {
            if let Some(value) = el.get_attribute(attr)
                && !value.is_empty()
            {
                return Some(Self { attr, value });
            }
        }
        None
    }

    fn selector(&self) -> String {
        format!("[{}=\"{}\"]", self.attr, escape_css_attr_value(&self.value))
    }
}

struct FocusSnapshot {
    key: ElementKey,
    selection: Option<(u32, u32)>,
}

struct DomSnapshot {
    focus: Option<FocusSnapshot>,
    scroll_positions: Vec<(ElementKey, i32, i32)>,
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
    raf_id: Option<i32>,
    last_raf_ts: Option<f64>,
    raf_closure: Option<Closure<dyn FnMut(f64)>>,
}

impl<A: WebApplication + 'static> Drop for BrowserMount<A> {
    fn drop(&mut self) {
        if let Some(id) = self.raf_id.take() {
            let _ = self.window.cancel_animation_frame(id);
        }
        self.node_guards.clear();
        self.window_guards.clear();
        self.raf_closure = None;
        self.controller.shutdown();
    }
}

impl<A: WebApplication + 'static> BrowserMount<A> {
    fn sync_dom(mount: &Rc<RefCell<Self>>, force_render: bool) {
        let (plan, old_guards) = {
            let mut inner = mount.borrow_mut();
            if force_render || !inner.controller.is_rendered() {
                inner.controller.render();
            }
            let old_guards = std::mem::take(&mut inner.node_guards);
            let sync_history = inner.controller.config().sync_browser_history;
            let use_hash = inner.controller.config().use_hash_routing;
            let location_sync = if sync_history
                && let Some(url) = inner.controller.current_url()
                && inner.last_synced_url.as_deref() != Some(url.as_str())
            {
                inner.last_synced_url = Some(url.clone());
                Some((url, use_hash))
            } else {
                None
            };
            let needs_raf = inner.controller.has_active_animations();
            let stale_raf_id = if needs_raf {
                None
            } else {
                inner.last_raf_ts = None;
                inner.raf_id.take()
            };
            let rendered = inner.controller.rendered();
            let bindings = rendered
                .handlers
                .iter()
                .map(|(id, h)| (id.clone(), HandlerBindingFlags::from_handlers(h)))
                .collect();
            let plan = DomSyncPlan {
                window: inner.window.clone(),
                document: inner.document.clone(),
                root: inner.root.clone(),
                style_el: inner.style_el.clone(),
                html: rendered.html.clone(),
                css: rendered.scoped_css.clone(),
                title: inner.controller.title().to_string(),
                theme: inner.controller.app().theme_mode(),
                location_sync,
                bindings,
                needs_raf,
                stale_raf_id,
            };
            (plan, old_guards)
        };

        drop(old_guards);
        if let Some(id) = plan.stale_raf_id {
            let _ = plan.window.cancel_animation_frame(id);
        }

        let snapshot = capture_dom_snapshot(&plan.document, &plan.root);
        plan.document.set_title(&plan.title);
        if let Some(doc_el) = plan.document.document_element() {
            let theme_str = match plan.theme {
                ThemeMode::Dark => "dark",
                ThemeMode::Light => "light",
            };
            let _ = doc_el.set_attribute("data-theme", theme_str);
        }
        if let Some((ref url, use_hash)) = plan.location_sync {
            sync_browser_location(&plan.window, url, use_hash, false);
        }
        plan.style_el.set_text_content(Some(&plan.css));
        plan.root.set_inner_html(&plan.html);
        restore_dom_snapshot(&plan.root, snapshot);

        let weak = Rc::downgrade(mount);
        let new_guards = attach_node_guards(&plan.root, &plan.bindings, &weak);

        {
            let mut inner = mount.borrow_mut();
            inner.node_guards = new_guards;
        }

        if plan.needs_raf {
            Self::schedule_raf(mount);
        }
    }

    fn schedule_raf(mount: &Rc<RefCell<Self>>) {
        let (window, callback_fn) = {
            let mut inner = mount.borrow_mut();
            if inner.raf_id.is_some() {
                return;
            }
            if inner.raf_closure.is_none() {
                let weak = Rc::downgrade(mount);
                inner.raf_closure = Some(Closure::wrap(Box::new(move |ts: f64| {
                    let Some(live) = weak.upgrade() else {
                        return;
                    };
                    let changed = {
                        let mut s = live.borrow_mut();
                        s.raf_id = None;
                        let dt = s
                            .last_raf_ts
                            .replace(ts)
                            .map_or(1.0 / 60.0, |prev| ((ts - prev) / 1000.0).clamp(0.0, 0.1) as f32);
                        let rev = s.controller.render_revision();
                        s.controller.tick(dt);
                        s.controller.render_revision() != rev
                    };
                    if changed {
                        BrowserMount::sync_dom(&live, false);
                    }
                }) as Box<dyn FnMut(f64)>));
            }
            let Some(closure) = inner.raf_closure.as_ref() else {
                return;
            };
            let js_fn: js_sys::Function =
                closure.as_ref().unchecked_ref::<js_sys::Function>().clone();
            (inner.window.clone(), js_fn)
        };

        if let Ok(id) = window.request_animation_frame(&callback_fn) {
            mount.borrow_mut().raf_id = Some(id);
        }
    }
}

fn attach_node_guards<A: WebApplication + 'static>(
    root: &Element,
    bindings: &[(String, HandlerBindingFlags)],
    weak_mount: &Weak<RefCell<BrowserMount<A>>>,
) -> Vec<EventListenerGuard> {
    struct NodeBinder<'a, A: WebApplication + 'static> {
        guards: &'a mut Vec<EventListenerGuard>,
        target: EventTarget,
        weak_mount: &'a Weak<RefCell<BrowserMount<A>>>,
        draki_id: &'a str,
    }

    impl<A: WebApplication + 'static> NodeBinder<'_, A> {
        fn on<F>(&mut self, event_type: &'static str, mut handler: F)
        where
            F: FnMut(&Event, &mut WebController<A>, &str) -> bool + 'static,
        {
            let weak = Weak::clone(self.weak_mount);
            let id = self.draki_id.to_string();
            if let Ok(guard) =
                EventListenerGuard::attach(self.target.clone(), event_type, move |ev| {
                    let Some(m) = weak.upgrade() else {
                        return;
                    };
                    let dispatched = handler(&ev, &mut m.borrow_mut().controller, &id);
                    if dispatched {
                        BrowserMount::sync_dom(&m, false);
                    }
                })
            {
                self.guards.push(guard);
            }
        }
    }

    let mut guards = Vec::new();
    for (draki_id, flags) in bindings {
        let escaped_id = escape_css_attr_value(draki_id);
        let selector = format!("[data-draki-id=\"{escaped_id}\"]");
        let Ok(Some(el)) = root.query_selector(&selector) else {
            continue;
        };
        let mut binder = NodeBinder {
            guards: &mut guards,
            target: el.into(),
            weak_mount,
            draki_id,
        };

        if flags.click {
            binder.on("click", |ev, ctrl, id| {
                ev.prevent_default();
                ctrl.click(id)
            });
        }
        if flags.input || flags.slide {
            let has_slide = flags.slide;
            binder.on("input", move |ev, ctrl, id| {
                let Some(val) = extract_string_value(ev) else {
                    return false;
                };
                let slide = if has_slide {
                    val.parse::<f32>().ok()
                } else {
                    None
                };
                ctrl.dispatch_input_event(id, val, slide)
            });
        }
        if flags.submit || flags.key_down {
            let has_submit = flags.submit;
            binder.on("keydown", move |ev, ctrl, id| {
                let Ok(kev) = ev.clone().dyn_into::<KeyboardEvent>() else {
                    return false;
                };
                let submit = has_submit && !kev.is_composing() && kev.key() == "Enter";
                if submit {
                    kev.prevent_default();
                }
                let event = WebKeyEvent {
                    key: kev.key(),
                    ctrl: kev.ctrl_key(),
                    alt: kev.alt_key(),
                    shift: kev.shift_key(),
                    meta: kev.meta_key(),
                };
                ctrl.dispatch_keydown_event(id, submit, event)
            });
        }
        if flags.toggle {
            binder.on("change", |ev, ctrl, id| {
                ev.current_target()
                    .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
                    .is_some_and(|input| ctrl.toggle(id, input.checked()))
            });
        }
        if flags.select {
            binder.on("change", |ev, ctrl, id| {
                extract_string_value(ev).is_some_and(|val| ctrl.select(id, val))
            });
        }
        if flags.mouse_enter {
            binder.on("mouseenter", |_, ctrl, id| ctrl.mouse_enter(id));
        }
        if flags.mouse_leave {
            binder.on("mouseleave", |_, ctrl, id| ctrl.mouse_leave(id));
        }
        if flags.pointer_down {
            binder.on("pointerdown", |ev, ctrl, id| {
                ev.clone()
                    .dyn_into::<PointerEvent>()
                    .ok()
                    .is_some_and(|pev| ctrl.pointer_down(id, pointer_event_payload(&pev)))
            });
        }
        if flags.pointer_move {
            binder.on("pointermove", |ev, ctrl, id| {
                ev.clone()
                    .dyn_into::<PointerEvent>()
                    .ok()
                    .is_some_and(|pev| ctrl.pointer_move(id, pointer_event_payload(&pev)))
            });
        }
        if flags.pointer_up {
            binder.on("pointerup", |ev, ctrl, id| {
                ev.clone()
                    .dyn_into::<PointerEvent>()
                    .ok()
                    .is_some_and(|pev| ctrl.pointer_up(id, pointer_event_payload(&pev)))
            });
        }
        if flags.scroll {
            binder.on("scroll", |ev, ctrl, id| {
                ev.current_target()
                    .and_then(|t| t.dyn_into::<HtmlElement>().ok())
                    .is_some_and(|el| ctrl.scroll(id, el.scroll_top() as f32))
            });
        }
    }
    guards
}

/// Mounts a [`WebController`] into the browser DOM and registers history, theme, and shortcut listeners.
/// Replaces and cleanly tears down any previously mounted application instance.
pub fn mount_web_app<A: WebApplication + 'static>(
    controller: WebController<A>,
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

    let sync_theme = controller.config().sync_system_theme;
    let sync_history = controller.config().sync_browser_history;
    let use_hash = controller.config().use_hash_routing;
    let theme_mql = if sync_theme {
        window
            .match_media("(prefers-color-scheme: dark)")
            .ok()
            .flatten()
    } else {
        None
    };
    let initial_url = current_browser_path(&window, use_hash);

    let mount = Rc::new(RefCell::new(BrowserMount {
        window: window.clone(),
        document: document.clone(),
        root,
        style_el,
        controller,
        node_guards: Vec::new(),
        window_guards: Vec::new(),
        last_synced_url: Some(initial_url.clone()),
        raf_id: None,
        last_raf_ts: None,
        raf_closure: None,
    }));

    // Install async wake before mount/theme/navigate so startup Spawn/ClipboardRead effects wake the DOM.
    {
        let weak_mount = Rc::downgrade(&mount);
        mount.borrow_mut().controller.set_async_wake(Rc::new(move || {
            if let Some(live) = weak_mount.upgrade() {
                BrowserMount::sync_dom(&live, true);
            }
        }));
    }

    {
        mount.borrow_mut().controller.mount()?;
    }

    if let Some(ref mql) = theme_mql {
        let mode = if mql.matches() {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        mount.borrow_mut().controller.sync_system_theme(mode);
    }

    let initial_redirect = if sync_history && !initial_url.is_empty() {
        let mut inner = mount.borrow_mut();
        inner.controller.navigate(&initial_url);
        if let Some(resulting_url) = inner.controller.current_url() {
            if resulting_url != initial_url {
                inner.last_synced_url = Some(resulting_url.clone());
                Some(resulting_url)
            } else {
                inner.last_synced_url = Some(initial_url.clone());
                None
            }
        } else {
            None
        }
    } else {
        None
    };
    if let Some(ref redirect_url) = initial_redirect {
        sync_browser_location(&window, redirect_url, use_hash, true);
    }

    // Release ACTIVE_MOUNT's RefCell borrow before dropping the previous mount and its shutdown hooks.
    let previous_mount = ACTIVE_MOUNT.with(|slot| slot.borrow_mut().take());
    drop(previous_mount);

    let mut window_guards = Vec::new();

    if sync_history {
        let weak = Rc::downgrade(&mount);
        let event_name = if use_hash { "hashchange" } else { "popstate" };
        let win_target: EventTarget = window.clone().into();
        let win_for_cb = window.clone();
        if let Ok(guard) = EventListenerGuard::attach(win_target, event_name, move |_| {
            let Some(m) = weak.upgrade() else {
                return;
            };
            let raw = current_browser_path(&win_for_cb, use_hash);
            let outcome = {
                let mut inner = m.borrow_mut();
                if inner.last_synced_url.as_deref() == Some(raw.as_str()) {
                    None
                } else {
                    inner.last_synced_url = Some(raw.clone());
                    inner.controller.navigate(&raw);
                    let redirect = inner
                        .controller
                        .current_url()
                        .filter(|url| url != &raw);
                    if let Some(ref url) = redirect {
                        inner.last_synced_url = Some(url.clone());
                    }
                    Some(redirect)
                }
            };
            let Some(redirect_url) = outcome else {
                return;
            };
            if let Some(ref url) = redirect_url {
                sync_browser_location(&win_for_cb, url, use_hash, true);
            }
            BrowserMount::sync_dom(&m, false);
        }) {
            window_guards.push(guard);
        }
    }

    if let Some(mql) = theme_mql {
        let weak = Rc::downgrade(&mount);
        let mql_for_cb = mql.clone();
        let mql_target: EventTarget = mql.into();
        if let Ok(guard) = EventListenerGuard::attach(mql_target, "change", move |_| {
            let Some(m) = weak.upgrade() else {
                return;
            };
            let mode = if mql_for_cb.matches() {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let changed = {
                let mut inner = m.borrow_mut();
                let rev = inner.controller.render_revision();
                inner.controller.sync_system_theme(mode);
                inner.controller.render_revision() != rev
            };
            if changed {
                BrowserMount::sync_dom(&m, false);
            }
        }) {
            window_guards.push(guard);
        }
    }

    {
        let weak = Rc::downgrade(&mount);
        let win_target: EventTarget = window.clone().into();
        let doc_for_cb = document;
        if let Ok(guard) = EventListenerGuard::attach(win_target, "keydown", move |ev| {
            let Ok(kev) = ev.dyn_into::<KeyboardEvent>() else {
                return;
            };
            if kev.is_composing() {
                return;
            }
            let Some(shortcut_event) = keyboard_event_to_shortcut(&kev) else {
                return;
            };
            let Some(m) = weak.upgrade() else {
                return;
            };
            let focused_in_input = is_focused_in_input(&doc_for_cb);
            let handled = m
                .borrow_mut()
                .controller
                .shortcut_key(shortcut_event, focused_in_input);
            if handled {
                kev.prevent_default();
                BrowserMount::sync_dom(&m, false);
            }
        }) {
            window_guards.push(guard);
        }
    }

    mount.borrow_mut().window_guards = window_guards;
    BrowserMount::sync_dom(&mount, false);
    ACTIVE_MOUNT.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(mount));
    });
    Ok(())
}

/// Best-effort browser clipboard write helper invoked by `WebEffect::ClipboardWrite`.
/// Feature-detects `navigator.clipboard` and handles promise rejections cleanly.
pub(crate) fn write_browser_clipboard(text: &str) {
    let Some(clipboard) = browser_clipboard() else {
        return;
    };
    let Ok(write_fn) = js_sys::Reflect::get(&clipboard, &JsValue::from_str("writeText")) else {
        return;
    };
    if !write_fn.is_function() {
        return;
    }
    let promise = clipboard.write_text(text);
    wasm_bindgen_futures::spawn_local(async move {
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    });
}

/// Feature-detects `navigator.clipboard.readText()` and returns its pending `Promise`.
pub(crate) fn read_browser_clipboard_promise() -> Option<js_sys::Promise> {
    let clipboard = browser_clipboard()?;
    let read_fn = js_sys::Reflect::get(&clipboard, &JsValue::from_str("readText")).ok()?;
    if !read_fn.is_function() {
        return None;
    }
    Some(clipboard.read_text())
}

fn browser_clipboard() -> Option<web_sys::Clipboard> {
    let window = web_sys::window()?;
    let navigator = window.navigator();
    let val = js_sys::Reflect::get(&navigator, &JsValue::from_str("clipboard")).ok()?;
    val.dyn_into::<web_sys::Clipboard>().ok()
}

fn capture_dom_snapshot(document: &Document, root: &Element) -> DomSnapshot {
    let focus = document.active_element().and_then(|active| {
        if !root.contains(Some(active.as_ref())) {
            return None;
        }
        let key = ElementKey::from_element(&active)?;
        let selection = if let Ok(input) = active.clone().dyn_into::<HtmlInputElement>() {
            input
                .selection_start()
                .ok()
                .flatten()
                .zip(input.selection_end().ok().flatten())
        } else if let Ok(area) = active.dyn_into::<HtmlTextAreaElement>() {
            area.selection_start()
                .ok()
                .flatten()
                .zip(area.selection_end().ok().flatten())
        } else {
            None
        };
        Some(FocusSnapshot { key, selection })
    });

    let mut scroll_positions = Vec::new();
    if let Ok(nodes) = root.query_selector_all("[data-draki-id]") {
        for idx in 0..nodes.length() {
            let Some(el) = nodes.item(idx).and_then(|n| n.dyn_into::<Element>().ok()) else {
                continue;
            };
            let top = el.scroll_top();
            let left = el.scroll_left();
            if (top != 0 || left != 0)
                && let Some(key) = ElementKey::from_element(&el)
            {
                scroll_positions.push((key, top, left));
            }
        }
    }

    DomSnapshot {
        focus,
        scroll_positions,
    }
}

fn restore_dom_snapshot(root: &Element, snapshot: DomSnapshot) {
    if let Some(focus) = snapshot.focus
        && let Ok(Some(el)) = root.query_selector(&focus.key.selector())
    {
        if let Ok(html_el) = el.clone().dyn_into::<HtmlElement>() {
            let _ = html_el.focus();
        }
        if let Some((start, end)) = focus.selection {
            if let Ok(input) = el.clone().dyn_into::<HtmlInputElement>() {
                let _ = input.set_selection_range(start, end);
            } else if let Ok(area) = el.dyn_into::<HtmlTextAreaElement>() {
                let _ = area.set_selection_range(start, end);
            }
        }
    }

    // Restore scroll offsets after focus so default focus scroll-into-view does not clobber them.
    for (key, top, left) in snapshot.scroll_positions {
        if let Ok(Some(el)) = root.query_selector(&key.selector()) {
            el.set_scroll_top(top);
            el.set_scroll_left(left);
        }
    }
}

fn is_focused_in_input(document: &Document) -> bool {
    let Some(active) = document.active_element() else {
        return false;
    };
    let tag = active.tag_name();
    if tag.eq_ignore_ascii_case("input")
        || tag.eq_ignore_ascii_case("textarea")
        || tag.eq_ignore_ascii_case("select")
    {
        return true;
    }
    active
        .dyn_into::<HtmlElement>()
        .is_ok_and(|el| el.is_content_editable())
}

fn keyboard_event_to_shortcut(kev: &KeyboardEvent) -> Option<ShortcutKeyEvent> {
    let raw_key = kev.key();
    let key = KeyCode::parse_token(&raw_key)
        .or_else(|| {
            if kev.shift_key() {
                KeyCode::from_shifted_symbol(&raw_key)
            } else {
                None
            }
        })
        .or_else(|| KeyCode::parse_token(&kev.code()))?;

    let mut mods = ShortcutModifiers::NONE;
    if kev.ctrl_key() {
        mods.insert(ShortcutModifiers::CONTROL);
    }
    if kev.shift_key() {
        mods.insert(ShortcutModifiers::SHIFT);
    }
    if kev.alt_key() {
        mods.insert(ShortcutModifiers::ALT);
    }
    if kev.meta_key() {
        mods.insert(ShortcutModifiers::META);
    }

    Some(ShortcutKeyEvent::new(
        Shortcut::new(mods, key),
        kev.repeat(),
        kev.default_prevented(),
    ))
}

fn pointer_event_payload(pev: &PointerEvent) -> WebPointerEvent {
    WebPointerEvent {
        x: pev.client_x() as f32,
        y: pev.client_y() as f32,
        button: pev.button(),
    }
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
        let hash = loc.hash().unwrap_or_default();
        format!("{path}{search}{hash}")
    }
}

fn sync_browser_location(window: &Window, path: &str, use_hash: bool, replace: bool) {
    if use_hash {
        let expected = if path.starts_with('#') {
            path.to_string()
        } else {
            format!("#{path}")
        };
        if window.location().hash().ok().as_deref() != Some(expected.as_str()) {
            if let Ok(history) = window.history() {
                let res = if replace {
                    history.replace_state_with_url(&JsValue::NULL, "", Some(&expected))
                } else {
                    history.push_state_with_url(&JsValue::NULL, "", Some(&expected))
                };
                if res.is_ok() {
                    return;
                }
            }
            let _ = window.location().set_hash(&expected);
        }
    } else if current_browser_path(window, false) != path
        && let Ok(history) = window.history()
    {
        if replace {
            let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(path));
        } else {
            let _ = history.push_state_with_url(&JsValue::NULL, "", Some(path));
        }
    }
}

fn escape_css_attr_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\0' => out.push('\u{FFFD}'),
            '\n' => out.push_str("\\a "),
            '\r' => out.push_str("\\d "),
            '\x0c' => out.push_str("\\c "),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out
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
