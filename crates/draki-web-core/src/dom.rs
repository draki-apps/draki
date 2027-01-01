//! Live browser DOM mounting, incremental VDOM patcher, RAII event listeners, and RAF driver (`wasm32`).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

use draki_runtime::ThemeMode;
use draki_runtime::shortcut::{KeyCode, Shortcut, ShortcutKeyEvent, ShortcutModifiers};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Document, Element, Event, EventTarget, HtmlElement, HtmlInputElement, HtmlSelectElement,
    HtmlTextAreaElement, KeyboardEvent, Node, PointerEvent, Window,
};

use crate::error::WebError;
use crate::node::{WebKeyEvent, WebPointerEvent, compute_pane_resize_ratios, resize_dims_changed};
use crate::runtime::{PendingDomEffect, WebApplication, WebController};
use crate::vdom::{
    DomPatch, HydrateMatch, SsrDomSummary, VElement, VHandlerFlags, VNamespace, VNode,
    classify_ssr_node_match, collect_controlled_fields, diff_vdom, flatten_vnodes,
    is_live_form_prop_attr, raw_svg_effective_attrs,
};

const FOCUSABLE_SELECTOR: &str = "button:not([disabled]), input:not([disabled]):not([type=\"hidden\"]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex=\"-1\"]), [contenteditable=\"\"], [contenteditable=\"true\"]";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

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

/// RAII guard disconnecting a browser `ResizeObserver` on drop.
struct ResizeObserverGuard {
    observer: JsValue,
    alive: Rc<Cell<bool>>,
    _closure: Closure<dyn FnMut(js_sys::Array)>,
}

impl Drop for ResizeObserverGuard {
    fn drop(&mut self) {
        self.alive.set(false);
        if let Ok(disconnect) =
            js_sys::Reflect::get(&self.observer, &JsValue::from_str("disconnect"))
            && let Ok(func) = disconnect.dyn_into::<js_sys::Function>()
        {
            let _ = func.call0(&self.observer);
        }
    }
}

/// Live DOM node slot mirroring `node.childNodes` alongside per-node RAII event listener guards.
///
/// Dropping a `LiveDomNode` recursively drops all attached `EventListenerGuard`s and
/// `ResizeObserverGuard`s in its subtree.
struct LiveDomNode {
    node: Node,
    ns: VNamespace,
    handler_flags: VHandlerFlags,
    guards: Vec<EventListenerGuard>,
    widget_guards: Vec<EventListenerGuard>,
    resize_observer: Option<ResizeObserverGuard>,
    children: Vec<LiveDomNode>,
}

impl LiveDomNode {
    fn root(root: Element) -> Self {
        Self {
            node: root.into(),
            ns: VNamespace::Html,
            handler_flags: VHandlerFlags::default(),
            guards: Vec::new(),
            widget_guards: Vec::new(),
            resize_observer: None,
            children: Vec::new(),
        }
    }

    fn get_mut(&mut self, path: &[usize]) -> Option<&mut Self> {
        let mut cursor = self;
        for &idx in path {
            cursor = cursor.children.get_mut(idx)?;
        }
        Some(cursor)
    }

    fn get(&self, path: &[usize]) -> Option<&Self> {
        let mut cursor = self;
        for &idx in path {
            cursor = cursor.children.get(idx)?;
        }
        Some(cursor)
    }
}

enum DomUpdateOp {
    InitialMount(Vec<VNode>),
    Patch(Vec<DomPatch>),
}

struct DomSyncPlan {
    window: Window,
    document: Document,
    root: Element,
    style_el: Element,
    hydrate: bool,
    update_op: DomUpdateOp,
    next_vdom: Vec<VNode>,
    css_update: Option<String>,
    title_update: Option<String>,
    theme_update: Option<ThemeMode>,
    location_sync: Option<(String, bool)>,
    pending_dom_effects: Vec<PendingDomEffect>,
    needs_raf: bool,
    stale_raf_id: Option<i32>,
}

struct SyncGate {
    running: Cell<bool>,
    queued: Cell<bool>,
    queued_force: Cell<bool>,
}

impl SyncGate {
    fn new() -> Self {
        Self {
            running: Cell::new(false),
            queued: Cell::new(false),
            queued_force: Cell::new(false),
        }
    }
}

struct BrowserMount<A: WebApplication + 'static> {
    window: Window,
    gate: Rc<SyncGate>,
    document: Document,
    root: Element,
    style_el: Element,
    controller: WebController<A>,
    live_tree: Option<LiveDomNode>,
    mounted_vdom: Option<Vec<VNode>>,
    last_css: Option<String>,
    last_title: Option<String>,
    last_theme: Option<ThemeMode>,
    window_guards: Vec<EventListenerGuard>,
    last_synced_url: Option<String>,
    raf_id: Option<i32>,
    last_raf_ts: Option<f64>,
    raf_closure: Option<Closure<dyn FnMut(f64)>>,
    #[cfg(feature = "devtools")]
    devtools_closures: Vec<Box<dyn Any>>,
}

impl<A: WebApplication + 'static> Drop for BrowserMount<A> {
    fn drop(&mut self) {
        if let Some(id) = self.raf_id.take() {
            let _ = self.window.cancel_animation_frame(id);
        }
        #[cfg(feature = "devtools")]
        {
            let _ = js_sys::Reflect::delete_property(
                &self.window,
                &JsValue::from_str("__drakiDevTools"),
            );
            self.devtools_closures.clear();
        }
        self.live_tree = None;
        self.window_guards.clear();
        self.raf_closure = None;
        self.controller.shutdown();
    }
}

impl<A: WebApplication + 'static> BrowserMount<A> {
    fn sync_dom(mount: &Rc<RefCell<Self>>, force_render: bool) {
        let gate = {
            let Ok(inner) = mount.try_borrow() else {
                return;
            };
            Rc::clone(&inner.gate)
        };
        if gate.running.get() {
            gate.queued.set(true);
            if force_render {
                gate.queued_force.set(true);
            }
            return;
        }
        gate.running.set(true);
        let mut force = force_render;
        loop {
            let use_force = force || gate.queued_force.replace(false);
            force = false;
            gate.queued.set(false);
            Self::sync_dom_once(mount, use_force);
            if !gate.queued.get() {
                break;
            }
        }
        gate.running.set(false);
        if gate.queued.get() {
            let again = gate.queued_force.replace(false);
            Self::sync_dom(mount, again);
        }
    }

    fn sync_dom_once(mount: &Rc<RefCell<Self>>, force_render: bool) {
        let (plan, mut live_tree) = {
            let mut inner = mount.borrow_mut();
            if force_render || !inner.controller.is_rendered() {
                inner.controller.render();
            }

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

            let title = inner.controller.title().to_string();
            let title_update = if inner.last_title.as_deref() != Some(title.as_str()) {
                inner.last_title = Some(title.clone());
                Some(title)
            } else {
                None
            };

            let theme = inner.controller.app().theme_mode();
            let theme_update = if inner.last_theme != Some(theme) {
                inner.last_theme = Some(theme);
                Some(theme)
            } else {
                None
            };

            let (next_vdom, css) = {
                let rendered = inner.controller.rendered();
                (rendered.vdom.clone(), rendered.scoped_css.clone())
            };
            let css_update = if inner.last_css.as_deref() != Some(css.as_str()) {
                inner.last_css = Some(css.clone());
                Some(css)
            } else {
                None
            };

            let update_op = match &inner.mounted_vdom {
                Some(prev) => DomUpdateOp::Patch(diff_vdom(prev, &next_vdom)),
                None => DomUpdateOp::InitialMount(next_vdom.clone()),
            };

            let pending_dom_effects = inner.controller.take_pending_dom_effects();
            let live_tree = inner
                .live_tree
                .take()
                .unwrap_or_else(|| LiveDomNode::root(inner.root.clone()));

            let plan = DomSyncPlan {
                window: inner.window.clone(),
                document: inner.document.clone(),
                root: inner.root.clone(),
                style_el: inner.style_el.clone(),
                hydrate: inner.controller.config().hydrate,
                update_op,
                next_vdom,
                css_update,
                title_update,
                theme_update,
                location_sync,
                pending_dom_effects,
                needs_raf,
                stale_raf_id,
            };
            (plan, live_tree)
        };

        if let Some(id) = plan.stale_raf_id {
            let _ = plan.window.cancel_animation_frame(id);
        }

        if let Some(ref title) = plan.title_update {
            plan.document.set_title(title);
        }
        if let Some(theme) = plan.theme_update
            && let Some(doc_el) = plan.document.document_element()
        {
            let theme_str = match theme {
                ThemeMode::Dark => "dark",
                ThemeMode::Light => "light",
            };
            let _ = doc_el.set_attribute("data-theme", theme_str);
        }
        if let Some((ref url, use_hash)) = plan.location_sync {
            sync_browser_location(&plan.window, url, use_hash, false);
        }
        if let Some(ref css) = plan.css_update {
            plan.style_el.set_text_content(Some(css));
        }

        let weak = Rc::downgrade(mount);
        match &plan.update_op {
            DomUpdateOp::InitialMount(vnodes) => {
                if plan.hydrate && plan.root.child_nodes().length() > 0 {
                    hydrate_dom_children(&plan.document, &mut live_tree, vnodes, &weak);
                } else {
                    live_tree.children.clear();
                    plan.root.set_text_content(Some(""));
                    for vnode in flatten_vnodes(vnodes) {
                        if let Some(child) = create_dom_node(&plan.document, vnode, &weak) {
                            let _ = live_tree.node.append_child(&child.node);
                            live_tree.children.push(child);
                        }
                    }
                }
            }
            DomUpdateOp::Patch(patches) => {
                apply_dom_patches(&plan.document, &mut live_tree, patches, &weak);
            }
        }

        sync_controlled_form_fields(&live_tree, &plan.next_vdom);

        {
            // Re-entrant events only queue another flush; this borrow is free once they return.
            // `borrow_mut` keeps the live tree if a caller still holds the mount (panic > drop).
            let mut inner = mount.borrow_mut();
            inner.live_tree = Some(live_tree);
            inner.mounted_vdom = Some(plan.next_vdom);
        }

        if !plan.pending_dom_effects.is_empty() {
            execute_dom_effects(&plan.document, &plan.root, &plan.pending_dom_effects);
        }

        #[cfg(feature = "devtools")]
        sync_dom_devtools_bounds(mount);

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
                    let (changed, keep_raf) = {
                        let mut s = live.borrow_mut();
                        s.raf_id = None;
                        let dt = s
                            .last_raf_ts
                            .replace(ts)
                            .map_or(1.0 / 60.0, |prev| ((ts - prev) / 1000.0).clamp(0.0, 0.1) as f32);
                        let rev = s.controller.render_revision();
                        let active = s.controller.tick(dt);
                        let changed = s.controller.render_revision() != rev;
                        let keep_raf = active || s.controller.has_active_animations();
                        if !keep_raf {
                            s.last_raf_ts = None;
                        }
                        (changed, keep_raf)
                    };
                    if changed {
                        BrowserMount::sync_dom(&live, false);
                    } else if keep_raf {
                        BrowserMount::schedule_raf(&live);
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

/// Hydrates existing SSR child DOM nodes in place against `vnodes`, reusing matching nodes,
/// replacing mismatched nodes, appending missing nodes, and removing surplus trailing nodes.
fn hydrate_dom_children<A: WebApplication + 'static>(
    document: &Document,
    parent: &mut LiveDomNode,
    vnodes: &[VNode],
    weak_mount: &Weak<RefCell<BrowserMount<A>>>,
) {
    parent.children.clear();
    let targets = flatten_vnodes(vnodes);
    let node_list = parent.node.child_nodes();
    let mut existing = Vec::with_capacity(node_list.length() as usize);
    for idx in 0..node_list.length() {
        if let Some(node) = node_list.item(idx) {
            existing.push(node);
        }
    }

    for (idx, target) in targets.iter().enumerate() {
        if let Some(existing_node) = existing.get(idx) {
            let summary = summarize_dom_node(existing_node);
            match classify_ssr_node_match(&summary, target) {
                HydrateMatch::Reuse => {
                    if let Some(hydrated) =
                        hydrate_existing_node(document, existing_node.clone(), target, weak_mount)
                    {
                        parent.children.push(hydrated);
                    } else if let Some(fresh) = create_dom_node(document, target, weak_mount) {
                        let _ = parent.node.replace_child(&fresh.node, existing_node);
                        parent.children.push(fresh);
                    }
                }
                HydrateMatch::Replace => {
                    if let Some(fresh) = create_dom_node(document, target, weak_mount) {
                        let _ = parent.node.replace_child(&fresh.node, existing_node);
                        parent.children.push(fresh);
                    }
                }
            }
        } else if let Some(fresh) = create_dom_node(document, target, weak_mount) {
            let _ = parent.node.append_child(&fresh.node);
            parent.children.push(fresh);
        }
    }

    for extra_node in existing.iter().skip(targets.len()) {
        let _ = parent.node.remove_child(extra_node);
    }
}

fn summarize_dom_node(node: &Node) -> SsrDomSummary {
    match node.node_type() {
        Node::TEXT_NODE => SsrDomSummary::Text(node.text_content().unwrap_or_default()),
        Node::ELEMENT_NODE => {
            if let Ok(el) = node.clone().dyn_into::<Element>() {
                let ns = if el.namespace_uri().as_deref() == Some(VNamespace::SVG_NS) {
                    VNamespace::Svg
                } else {
                    VNamespace::Html
                };
                let tag = match ns {
                    VNamespace::Html => el.tag_name(),
                    VNamespace::Svg => el.local_name(),
                };
                SsrDomSummary::Element { tag, ns }
            } else {
                SsrDomSummary::Other
            }
        }
        _ => SsrDomSummary::Other,
    }
}

fn hydrate_existing_node<A: WebApplication + 'static>(
    document: &Document,
    existing_node: Node,
    target: &VNode,
    weak_mount: &Weak<RefCell<BrowserMount<A>>>,
) -> Option<LiveDomNode> {
    match target {
        VNode::Text(content) => {
            if existing_node.text_content().as_deref() != Some(content.as_str()) {
                existing_node.set_text_content(Some(content));
            }
            Some(LiveDomNode {
                node: existing_node,
                ns: VNamespace::Html,
                handler_flags: VHandlerFlags::default(),
                guards: Vec::new(),
                widget_guards: Vec::new(),
                resize_observer: None,
                children: Vec::new(),
            })
        }
        VNode::RawSvg {
            draki_id,
            markup,
            attrs,
            style,
            handlers,
            ..
        } => {
            let el = existing_node.clone().dyn_into::<Element>().ok()?;
            let eff = raw_svg_effective_attrs(draki_id, attrs, style);
            sync_hydrated_attrs(&el, VNamespace::Html, &eff, |_| false);
            if el.child_nodes().length() == 0 && !markup.is_empty() || el.inner_html() != *markup {
                el.set_inner_html(markup);
            }
            let guards = attach_element_guards(&el, *handlers, weak_mount);
            let resize_observer = if handlers.resize {
                attach_resize_observer(&el, weak_mount)
            } else {
                None
            };
            Some(LiveDomNode {
                node: existing_node,
                ns: VNamespace::Html,
                handler_flags: *handlers,
                guards,
                widget_guards: Vec::new(),
                resize_observer,
                children: Vec::new(),
            })
        }
        VNode::Element(vel) => {
            let el = existing_node.clone().dyn_into::<Element>().ok()?;
            sync_hydrated_attrs(&el, vel.ns, &vel.attrs, |name| {
                is_live_form_prop_attr(vel, name)
            });

            let mut live = LiveDomNode {
                node: existing_node,
                ns: vel.ns,
                handler_flags: vel.handlers,
                guards: Vec::new(),
                widget_guards: Vec::new(),
                resize_observer: None,
                children: Vec::new(),
            };

            if let Some(raw_html) = &vel.raw_html {
                if el.inner_html() != *raw_html {
                    el.set_inner_html(raw_html);
                }
            } else if vel.tag != "textarea" && !vel.is_void {
                hydrate_dom_children(document, &mut live, &vel.children, weak_mount);
            }

            if let Some(val) = &vel.input_value {
                sync_input_value(&el, val);
            }
            if let Some(checked) = vel.input_checked {
                sync_input_checked(&el, checked);
            }

            live.guards = attach_element_guards(&el, vel.handlers, weak_mount);
            live.widget_guards = attach_builtin_widget_guards(&el);
            live.resize_observer = if vel.handlers.resize {
                attach_resize_observer(&el, weak_mount)
            } else {
                None
            };
            Some(live)
        }
        VNode::Fragment(_) => None,
    }
}

fn sync_hydrated_attrs<F>(
    el: &Element,
    ns: VNamespace,
    target_attrs: &BTreeMap<String, String>,
    skip_attr: F,
) where
    F: Fn(&str) -> bool,
{
    let existing_names = el.get_attribute_names();
    for idx in 0..existing_names.length() {
        let Some(name) = existing_names.get(idx).as_string() else {
            continue;
        };
        if skip_attr(&name) {
            continue;
        }
        if !target_attrs.contains_key(&name) {
            let _ = el.remove_attribute(&name);
        }
    }
    for (k, v) in target_attrs {
        if skip_attr(k) {
            continue;
        }
        if el.get_attribute(k).as_deref() != Some(v.as_str()) {
            set_dom_attr(el, ns, k, v);
        }
    }
}

/// Creates a live DOM node and attaches its initial RAII event listeners.
fn create_dom_node<A: WebApplication + 'static>(
    document: &Document,
    vnode: &VNode,
    weak_mount: &Weak<RefCell<BrowserMount<A>>>,
) -> Option<LiveDomNode> {
    match vnode {
        VNode::Text(content) => {
            let text_node: Node = document.create_text_node(content).into();
            Some(LiveDomNode {
                node: text_node,
                ns: VNamespace::Html,
                handler_flags: VHandlerFlags::default(),
                guards: Vec::new(),
                widget_guards: Vec::new(),
                resize_observer: None,
                children: Vec::new(),
            })
        }
        VNode::RawSvg {
            draki_id,
            markup,
            attrs,
            style,
            handlers,
            ..
        } => {
            let el = document.create_element("div").ok()?;
            let eff = raw_svg_effective_attrs(draki_id, attrs, style);
            for (k, v) in &eff {
                set_dom_attr(&el, VNamespace::Html, k, v);
            }
            el.set_inner_html(markup);
            let guards = attach_element_guards(&el, *handlers, weak_mount);
            let resize_observer = if handlers.resize {
                attach_resize_observer(&el, weak_mount)
            } else {
                None
            };
            Some(LiveDomNode {
                node: el.into(),
                ns: VNamespace::Html,
                handler_flags: *handlers,
                guards,
                widget_guards: Vec::new(),
                resize_observer,
                children: Vec::new(),
            })
        }
        VNode::Element(vel) => create_dom_element(document, vel, weak_mount),
        VNode::Fragment(children) => {
            // `diff_vdom` and `InitialMount` flatten fragments before calling `create_dom_node`,
            // so this branch is purely defensive for hand-constructed patches.
            flatten_vnodes(children)
                .into_iter()
                .next()
                .and_then(|first| create_dom_node(document, first, weak_mount))
        }
    }
}

fn create_dom_element<A: WebApplication + 'static>(
    document: &Document,
    vel: &VElement,
    weak_mount: &Weak<RefCell<BrowserMount<A>>>,
) -> Option<LiveDomNode> {
    let el = match vel.ns {
        VNamespace::Html => document.create_element(&vel.tag).ok()?,
        VNamespace::Svg => document
            .create_element_ns(Some(VNamespace::SVG_NS), &vel.tag)
            .ok()?,
    };

    for (k, v) in &vel.attrs {
        if is_live_form_prop_attr(vel, k) {
            continue;
        }
        set_dom_attr(&el, vel.ns, k, v);
    }

    let mut children = Vec::new();
    if let Some(raw_html) = &vel.raw_html {
        el.set_inner_html(raw_html);
    } else {
        for child_vnode in flatten_vnodes(&vel.children) {
            if let Some(child_live) = create_dom_node(document, child_vnode, weak_mount) {
                let _ = el.append_child(&child_live.node);
                children.push(child_live);
            }
        }
    }

    // Apply live form properties after attributes (`min`/`max`/`step`) and `<option>` children.
    if let Some(val) = &vel.input_value {
        sync_input_value(&el, val);
    }
    if let Some(checked) = vel.input_checked {
        sync_input_checked(&el, checked);
    }

    let guards = attach_element_guards(&el, vel.handlers, weak_mount);
    let widget_guards = attach_builtin_widget_guards(&el);
    let resize_observer = if vel.handlers.resize {
        attach_resize_observer(&el, weak_mount)
    } else {
        None
    };
    Some(LiveDomNode {
        node: el.into(),
        ns: vel.ns,
        handler_flags: vel.handlers,
        guards,
        widget_guards,
        resize_observer,
        children,
    })
}

/// Applies incremental [`DomPatch`] operations directly to the live DOM tree without destroying
/// unchanged nodes, IME composition, scroll positions, CSS transitions, or unaffected listeners.
fn apply_dom_patches<A: WebApplication + 'static>(
    document: &Document,
    live_root: &mut LiveDomNode,
    patches: &[DomPatch],
    weak_mount: &Weak<RefCell<BrowserMount<A>>>,
) {
    for patch in patches {
        match patch {
            DomPatch::SetText { path, text } => {
                if let Some(target) = live_root.get(path) {
                    target.node.set_text_content(Some(text));
                }
            }
            DomPatch::ReplaceNode { path, node } => {
                let Some((&last_idx, parent_path)) = path.split_last() else {
                    continue;
                };
                let Some(parent) = live_root.get_mut(parent_path) else {
                    continue;
                };
                if last_idx >= parent.children.len() {
                    continue;
                }
                if let Some(new_live) = create_dom_node(document, node, weak_mount) {
                    let old_node = parent.children[last_idx].node.clone();
                    let _ = parent.node.replace_child(&new_live.node, &old_node);
                    let dropped = std::mem::replace(&mut parent.children[last_idx], new_live);
                    drop(dropped);
                }
            }
            DomPatch::InsertChild {
                parent_path,
                index,
                node,
            } => {
                let Some(parent) = live_root.get_mut(parent_path) else {
                    continue;
                };
                let Some(new_live) = create_dom_node(document, node, weak_mount) else {
                    continue;
                };
                let insert_idx = (*index).min(parent.children.len());
                let ref_node = parent.children.get(insert_idx).map(|c| &c.node);
                let _ = parent.node.insert_before(&new_live.node, ref_node);
                parent.children.insert(insert_idx, new_live);
            }
            DomPatch::RemoveChild { parent_path, index } => {
                let Some(parent) = live_root.get_mut(parent_path) else {
                    continue;
                };
                if *index < parent.children.len() {
                    let removed = parent.children.remove(*index);
                    let _ = parent.node.remove_child(&removed.node);
                    drop(removed);
                }
            }
            DomPatch::MoveChild {
                parent_path,
                from,
                to,
            } => {
                let Some(parent) = live_root.get_mut(parent_path) else {
                    continue;
                };
                if *from >= parent.children.len() || *from == *to {
                    continue;
                }
                let moved = parent.children.remove(*from);
                let target_idx = (*to).min(parent.children.len());
                let ref_node = parent.children.get(target_idx).map(|c| &c.node);
                let _ = parent.node.insert_before(&moved.node, ref_node);
                parent.children.insert(target_idx, moved);
            }
            DomPatch::SetAttr { path, name, value } => {
                if let Some(target) = live_root.get_mut(path)
                    && let Ok(el) = target.node.clone().dyn_into::<Element>()
                {
                    set_dom_attr(&el, target.ns, name, value);
                    if matches!(name.as_str(), "data-draki-splitter" | "data-draki-editor-input") {
                        target.widget_guards.clear();
                        target.widget_guards = attach_builtin_widget_guards(&el);
                    }
                }
            }
            DomPatch::RemoveAttr { path, name } => {
                if let Some(target) = live_root.get_mut(path)
                    && let Ok(el) = target.node.clone().dyn_into::<Element>()
                {
                    let _ = el.remove_attribute(name);
                    if matches!(name.as_str(), "data-draki-splitter" | "data-draki-editor-input") {
                        target.widget_guards.clear();
                        target.widget_guards = attach_builtin_widget_guards(&el);
                    }
                }
            }
            DomPatch::SetInputValue { path, value } => {
                if let Some(target) = live_root.get(path)
                    && let Ok(el) = target.node.clone().dyn_into::<Element>()
                {
                    sync_input_value(&el, value);
                    if el.get_attribute("data-draki-editor-input").as_deref() == Some("true") {
                        sync_text_editor_syntax_scroll(&el);
                    }
                }
            }
            DomPatch::SetInputChecked { path, checked } => {
                if let Some(target) = live_root.get(path)
                    && let Ok(el) = target.node.clone().dyn_into::<Element>()
                {
                    sync_input_checked(&el, *checked);
                }
            }
            DomPatch::SetInnerHtml { path, html } => {
                if let Some(target) = live_root.get_mut(path)
                    && let Ok(el) = target.node.clone().dyn_into::<Element>()
                {
                    target.children.clear();
                    el.set_inner_html(html);
                }
            }
            DomPatch::UpdateHandlers { path, handlers } => {
                if let Some(target) = live_root.get_mut(path)
                    && target.handler_flags != *handlers
                    && let Ok(el) = target.node.clone().dyn_into::<Element>()
                {
                    let prev_resize = target.handler_flags.resize;
                    target.guards.clear();
                    target.guards = attach_element_guards(&el, *handlers, weak_mount);
                    if prev_resize != handlers.resize {
                        target.resize_observer = if handlers.resize {
                            attach_resize_observer(&el, weak_mount)
                        } else {
                            None
                        };
                    }
                    target.handler_flags = *handlers;
                }
            }
        }
    }
}


fn sync_controlled_form_fields(live: &LiveDomNode, vnodes: &[VNode]) {
    for field in collect_controlled_fields(vnodes) {
        let Some(target) = live.get(&field.path) else {
            continue;
        };
        let Ok(el) = target.node.clone().dyn_into::<Element>() else {
            continue;
        };
        if let Some(value) = &field.value {
            sync_input_value(&el, value);
        }
        if let Some(checked) = field.checked {
            sync_input_checked(&el, checked);
        }
    }
}

fn set_dom_attr(el: &Element, ns: VNamespace, name: &str, value: &str) {
    if ns == VNamespace::Svg && name == "xlink:href" {
        let _ = el.set_attribute_ns(Some(XLINK_NS), name, value);
    } else {
        let _ = el.set_attribute(name, value);
    }
}

fn sync_input_value(el: &Element, target_value: &str) {
    if let Ok(input) = el.clone().dyn_into::<HtmlInputElement>() {
        if input.value() != target_value {
            input.set_value(target_value);
        }
    } else if let Ok(area) = el.clone().dyn_into::<HtmlTextAreaElement>() {
        if area.value() != target_value {
            area.set_value(target_value);
        }
    } else if let Ok(sel) = el.clone().dyn_into::<HtmlSelectElement>()
        && sel.value() != target_value
    {
        sel.set_value(target_value);
    }
}

fn sync_input_checked(el: &Element, checked: bool) {
    if let Ok(input) = el.clone().dyn_into::<HtmlInputElement>()
        && input.checked() != checked
    {
        input.set_checked(checked);
    }
}

fn execute_dom_effects(document: &Document, root: &Element, effects: &[PendingDomEffect]) {
    for effect in effects {
        match effect {
            PendingDomEffect::Focus(id) => {
                if let Some(el) = find_target_element(root, id)
                    && let Ok(html_el) = el.dyn_into::<HtmlElement>()
                {
                    let _ = html_el.focus();
                }
            }
            PendingDomEffect::FocusNext => cycle_browser_focus(document, root, true),
            PendingDomEffect::FocusPrevious => cycle_browser_focus(document, root, false),
            PendingDomEffect::SnapToEnd(id) => {
                if let Some(el) = find_target_element(root, id) {
                    el.set_scroll_top(el.scroll_height());
                }
            }
        }
    }
}

fn find_target_element(root: &Element, id: &str) -> Option<Element> {
    let escaped = escape_css_attr_value(id);
    for attr in ["id", "data-testid", "data-draki-id"] {
        let selector = format!("[{attr}=\"{escaped}\"]");
        if let Ok(Some(el)) = root.query_selector(&selector) {
            return Some(el);
        }
    }
    None
}

fn cycle_browser_focus(document: &Document, root: &Element, forward: bool) {
    let Ok(nodes) = root.query_selector_all(FOCUSABLE_SELECTOR) else {
        return;
    };
    let mut focusables: Vec<HtmlElement> = Vec::new();
    for idx in 0..nodes.length() {
        let Some(el) = nodes.item(idx).and_then(|n| n.dyn_into::<Element>().ok()) else {
            continue;
        };
        if el.get_attribute("aria-disabled").as_deref() == Some("true")
            || el
                .get_attribute("tabindex")
                .and_then(|v| v.trim().parse::<i32>().ok())
                .is_some_and(|t| t < 0)
        {
            continue;
        }
        if let Ok(html_el) = el.dyn_into::<HtmlElement>() {
            focusables.push(html_el);
        }
    }
    if focusables.is_empty() {
        return;
    }

    let active_node: Option<Node> = document.active_element().map(Into::into);
    let current_idx = active_node.as_ref().and_then(|active| {
        focusables.iter().position(|el| {
            let node: &Node = el.as_ref();
            node.is_same_node(Some(active))
        })
    });
    let next_idx = match (current_idx, forward) {
        (Some(i), true) => (i + 1) % focusables.len(),
        (Some(i), false) => (i + focusables.len() - 1) % focusables.len(),
        (None, true) => 0,
        (None, false) => focusables.len() - 1,
    };
    let _ = focusables[next_idx].focus();
}

fn current_target_draki_id(ev: &Event) -> Option<String> {
    ev.current_target()?
        .dyn_into::<Element>()
        .ok()?
        .get_attribute("data-draki-id")
}

fn attach_element_guards<A: WebApplication + 'static>(
    el: &Element,
    flags: VHandlerFlags,
    weak_mount: &Weak<RefCell<BrowserMount<A>>>,
) -> Vec<EventListenerGuard> {
    if !flags.any() {
        return Vec::new();
    }

    struct NodeBinder<'a, A: WebApplication + 'static> {
        guards: &'a mut Vec<EventListenerGuard>,
        target: EventTarget,
        weak_mount: &'a Weak<RefCell<BrowserMount<A>>>,
        gate: Rc<SyncGate>,
    }

    impl<A: WebApplication + 'static> NodeBinder<'_, A> {
        fn on<F>(&mut self, event_type: &'static str, mut handler: F)
        where
            F: FnMut(&Event, &mut WebController<A>, &str) -> bool + 'static,
        {
            let weak = Weak::clone(self.weak_mount);
            let gate = Rc::clone(&self.gate);
            if let Ok(guard) =
                EventListenerGuard::attach(self.target.clone(), event_type, move |ev| {
                    let Some(id) = current_target_draki_id(&ev) else {
                        return;
                    };
                    let Some(m) = weak.upgrade() else {
                        return;
                    };
                    if gate.running.get() {
                        if let Ok(mut inner) = m.try_borrow_mut() {
                            let _ = handler(&ev, &mut inner.controller, &id);
                        }
                        gate.queued.set(true);
                        gate.queued_force.set(true);
                        return;
                    }
                    let dispatched = {
                        let Ok(mut inner) = m.try_borrow_mut() else {
                            gate.queued.set(true);
                            gate.queued_force.set(true);
                            return;
                        };
                        handler(&ev, &mut inner.controller, &id)
                    };
                    if dispatched {
                        BrowserMount::sync_dom(&m, false);
                    }
                })
            {
                self.guards.push(guard);
            }
        }
    }

    let Some(gate) = weak_mount.upgrade().and_then(|live| {
        live.try_borrow().ok().map(|inner| Rc::clone(&inner.gate))
    }) else {
        return Vec::new();
    };
    let mut guards = Vec::new();
    let mut binder = NodeBinder {
        guards: &mut guards,
        target: el.clone().into(),
        weak_mount,
        gate,
    };

    if flags.click || flags.link_click {
        let has_click = flags.click;
        let has_link_click = flags.link_click;
        binder.on("click", move |ev, ctrl, id| {
            let mut dispatched = false;
            if has_link_click
                && let Some(href) = find_clicked_anchor_href(ev)
            {
                ev.prevent_default();
                dispatched |= ctrl.click_markdown_link(id, href);
            }
            if has_click {
                ev.prevent_default();
                dispatched |= ctrl.click(id);
            }
            dispatched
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
        let mut last_scroll_offset: Option<i32> = None;
        binder.on("scroll", move |ev, ctrl, id| {
            ev.current_target()
                .and_then(|t| t.dyn_into::<HtmlElement>().ok())
                .is_some_and(|el| {
                    let horizontal = el
                        .get_attribute("data-virtual-orientation")
                        .as_deref()
                        == Some("horizontal")
                        || el.get_attribute("data-scroll-axis").as_deref() == Some("horizontal");
                    let offset = if horizontal {
                        el.scroll_left() as f32
                    } else {
                        el.scroll_top() as f32
                    };
                    let rounded = offset.round() as i32;
                    if last_scroll_offset == Some(rounded) {
                        return false;
                    }
                    last_scroll_offset = Some(rounded);
                    ctrl.scroll(id, offset)
                })
        });
    }
    guards
}

fn find_clicked_anchor_href(ev: &Event) -> Option<String> {
    let container: Option<Node> = ev.current_target().and_then(|t| t.dyn_into::<Node>().ok());
    let mut current: Option<Node> = ev.target().and_then(|t| t.dyn_into::<Node>().ok());
    while let Some(node) = current {
        if let Ok(el) = node.clone().dyn_into::<Element>()
            && el.tag_name().eq_ignore_ascii_case("a")
            && let Some(href) = el.get_attribute("href")
        {
            return Some(href);
        }
        if let Some(ref root) = container
            && node.is_same_node(Some(root))
        {
            break;
        }
        current = node.parent_node();
    }
    None
}

struct SplitterDragGuards {
    _move_guard: EventListenerGuard,
    _up_guard: EventListenerGuard,
    _cancel_guard: EventListenerGuard,
}

fn defer_microtask(task: impl FnOnce() + 'static) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(task);
    if let Ok(func) = callback.dyn_into::<js_sys::Function>() {
        window.queue_microtask(&func);
    }
}

fn release_splitter_drag(slot: Rc<RefCell<Option<SplitterDragGuards>>>) {
    // Own the drag state outside the executing closure and drop it on a later turn.
    defer_microtask(move || {
        let _ = slot.borrow_mut().take();
    });
}

fn attach_builtin_widget_guards(el: &Element) -> Vec<EventListenerGuard> {
    let mut guards = Vec::new();
    if el.get_attribute("data-draki-splitter").as_deref() == Some("true")
        && let Some(guard) = attach_pane_splitter_guard(el)
    {
        guards.push(guard);
    }
    if el.get_attribute("data-draki-editor-input").as_deref() == Some("true")
        && let Some(guard) = attach_text_editor_scroll_guard(el)
    {
        guards.push(guard);
    }
    guards
}

fn attach_pane_splitter_guard(splitter: &Element) -> Option<EventListenerGuard> {
    let drag_slot: Rc<RefCell<Option<SplitterDragGuards>>> = Rc::new(RefCell::new(None));
    let splitter_el = splitter.clone();
    let target: EventTarget = splitter.clone().into();
    let weak_slot = Rc::downgrade(&drag_slot);

    EventListenerGuard::attach(target, "pointerdown", move |ev| {
        let Ok(pev) = ev.clone().dyn_into::<PointerEvent>() else {
            return;
        };
        if pev.button() > 0 {
            return;
        }
        let Some(prev_pane) = splitter_el.previous_element_sibling() else {
            return;
        };
        let Some(next_pane) = splitter_el.next_element_sibling() else {
            return;
        };
        if prev_pane.get_attribute("data-draki-pane").as_deref() != Some("true")
            || next_pane.get_attribute("data-draki-pane").as_deref() != Some("true")
        {
            return;
        }
        let Some(parent) = splitter_el.parent_element() else {
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };

        ev.prevent_default();
        let pointer_id = pev.pointer_id();
        let _ = splitter_el.set_pointer_capture(pointer_id);

        let horizontal = parent.get_attribute("data-axis").as_deref() == Some("horizontal")
            || splitter_el.get_attribute("aria-orientation").as_deref() == Some("horizontal");
        let parent_rect = parent.get_bounding_client_rect();
        let prev_rect = prev_pane.get_bounding_client_rect();
        let next_rect = next_pane.get_bounding_client_rect();

        let (parent_px, prev_px, next_px, start_pos) = if horizontal {
            (
                parent_rect.height(),
                prev_rect.height(),
                next_rect.height(),
                pev.client_y() as f64,
            )
        } else {
            (
                parent_rect.width(),
                prev_rect.width(),
                next_rect.width(),
                pev.client_x() as f64,
            )
        };
        if parent_px <= 0.0 || prev_px + next_px <= 0.0 {
            return;
        }

        let win_target: EventTarget = window.into();
        let move_prev = prev_pane.clone();
        let move_next = next_pane.clone();
        let Ok(move_guard) =
            EventListenerGuard::attach(win_target.clone(), "pointermove", move |mev| {
                let Ok(mpev) = mev.dyn_into::<PointerEvent>() else {
                    return;
                };
                let cur_pos = if horizontal {
                    mpev.client_y() as f64
                } else {
                    mpev.client_x() as f64
                };
                let delta = cur_pos - start_pos;
                if let Some((prev_ratio, next_ratio, prev_pct, next_pct)) =
                    compute_pane_resize_ratios(prev_px, next_px, delta, parent_px)
                {
                    if let Ok(prev_html) = move_prev.clone().dyn_into::<HtmlElement>() {
                        let _ = prev_html
                            .style()
                            .set_property("flex", &format!("0 0 {prev_pct:.4}%"));
                    }
                    if let Ok(next_html) = move_next.clone().dyn_into::<HtmlElement>() {
                        let _ = next_html
                            .style()
                            .set_property("flex", &format!("0 0 {next_pct:.4}%"));
                    }
                    let _ = move_prev.set_attribute("data-pane-ratio", &format!("{prev_ratio:.4}"));
                    let _ = move_next.set_attribute("data-pane-ratio", &format!("{next_ratio:.4}"));
                }
            })
        else {
            return;
        };

        let end_slot_up = Weak::clone(&weak_slot);
        let end_splitter_up = splitter_el.clone();
        let Ok(up_guard) = EventListenerGuard::attach(win_target.clone(), "pointerup", move |_| {
            let _ = end_splitter_up.release_pointer_capture(pointer_id);
            // Keep the executing closure alive until this callback returns.
            let Some(strong) = end_slot_up.upgrade() else {
                return;
            };
            release_splitter_drag(strong);
        }) else {
            return;
        };

        let end_slot_cancel = Weak::clone(&weak_slot);
        let end_splitter_cancel = splitter_el.clone();
        let Ok(cancel_guard) =
            EventListenerGuard::attach(win_target, "pointercancel", move |_| {
                let _ = end_splitter_cancel.release_pointer_capture(pointer_id);
                let Some(strong) = end_slot_cancel.upgrade() else {
                    return;
                };
                release_splitter_drag(strong);
            })
        else {
            return;
        };

        *drag_slot.borrow_mut() = Some(SplitterDragGuards {
            _move_guard: move_guard,
            _up_guard: up_guard,
            _cancel_guard: cancel_guard,
        });
    })
    .ok()
}

fn attach_text_editor_scroll_guard(textarea: &Element) -> Option<EventListenerGuard> {
    let textarea_el = textarea.clone();
    let target: EventTarget = textarea.clone().into();
    EventListenerGuard::attach(target, "scroll", move |_| {
        sync_text_editor_syntax_scroll(&textarea_el);
    })
    .ok()
}

fn sync_text_editor_syntax_scroll(textarea: &Element) {
    let Some(parent) = textarea.parent_element() else {
        return;
    };
    let Ok(Some(syntax_layer)) = parent.query_selector("[data-draki-syntax-layer=\"true\"]") else {
        return;
    };
    syntax_layer.set_scroll_top(textarea.scroll_top());
    syntax_layer.set_scroll_left(textarea.scroll_left());
}

fn attach_resize_observer<A: WebApplication + 'static>(
    el: &Element,
    weak_mount: &Weak<RefCell<BrowserMount<A>>>,
) -> Option<ResizeObserverGuard> {
    let window = web_sys::window()?;
    let ctor = js_sys::Reflect::get(&window, &JsValue::from_str("ResizeObserver"))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;

    let alive = Rc::new(Cell::new(true));
    let last_dims: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));

    let cb_alive = Rc::clone(&alive);
    let cb_dims = Rc::clone(&last_dims);
    let cb_el = el.clone();
    let cb_weak = Weak::clone(weak_mount);

    let closure = Closure::wrap(Box::new(move |entries: js_sys::Array| {
        if !cb_alive.get() {
            return;
        }
        let Some((width, height)) = extract_resize_dimensions(&entries, &cb_el) else {
            return;
        };
        dispatch_resize_if_changed(&cb_el, &cb_dims, &cb_weak, width, height);
    }) as Box<dyn FnMut(js_sys::Array)>);

    let args = js_sys::Array::of1(closure.as_ref());
    let observer = js_sys::Reflect::construct(&ctor, &args).ok()?;
    let observe_fn = js_sys::Reflect::get(&observer, &JsValue::from_str("observe"))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    observe_fn.call1(&observer, el.as_ref()).ok()?;

    let init_alive = Rc::clone(&alive);
    let init_dims = Rc::clone(&last_dims);
    let init_el = el.clone();
    let init_weak = Weak::clone(weak_mount);
    wasm_bindgen_futures::spawn_local(async move {
        if !init_alive.get() {
            return;
        }
        let use_border_box =
            init_el.get_attribute("data-resize-box").as_deref() == Some("border-box");
        let (w, h) = if use_border_box {
            let rect = init_el.get_bounding_client_rect();
            (rect.width() as f32, rect.height() as f32)
        } else {
            (init_el.client_width() as f32, init_el.client_height() as f32)
        };
        if w > 0.0 || h > 0.0 {
            dispatch_resize_if_changed(&init_el, &init_dims, &init_weak, w, h);
        }
    });

    Some(ResizeObserverGuard {
        observer,
        alive,
        _closure: closure,
    })
}

fn extract_resize_dimensions(entries: &js_sys::Array, el: &Element) -> Option<(f32, f32)> {
    if el.get_attribute("data-resize-box").as_deref() == Some("border-box") {
        let rect = el.get_bounding_client_rect();
        let (wf, hf) = (rect.width() as f32, rect.height() as f32);
        if wf.is_finite() && hf.is_finite() && (wf > 0.0 || hf > 0.0) {
            return Some((wf, hf));
        }
    }
    let len = entries.length();
    if len > 0 {
        let last = entries.get(len - 1);
        if let Ok(rect) = js_sys::Reflect::get(&last, &JsValue::from_str("contentRect"))
            && let (Ok(w_val), Ok(h_val)) = (
                js_sys::Reflect::get(&rect, &JsValue::from_str("width")),
                js_sys::Reflect::get(&rect, &JsValue::from_str("height")),
            )
            && let (Some(w), Some(h)) = (w_val.as_f64(), h_val.as_f64())
        {
            let (wf, hf) = (w as f32, h as f32);
            if wf.is_finite() && hf.is_finite() {
                return Some((wf, hf));
            }
        }
    }
    let cw = el.client_width();
    let ch = el.client_height();
    if cw > 0 || ch > 0 {
        Some((cw as f32, ch as f32))
    } else {
        None
    }
}

fn dispatch_resize_if_changed<A: WebApplication + 'static>(
    el: &Element,
    last_dims: &Cell<Option<(f32, f32)>>,
    weak_mount: &Weak<RefCell<BrowserMount<A>>>,
    width: f32,
    height: f32,
) {
    if !resize_dims_changed(last_dims.get(), width, height) {
        return;
    }
    let Some(id) = el.get_attribute("data-draki-id") else {
        return;
    };
    let Some(m) = weak_mount.upgrade() else {
        return;
    };
    let dispatched = {
        let Ok(mut inner) = m.try_borrow_mut() else {
            return;
        };
        last_dims.set(Some((width, height)));
        inner.controller.resize(&id, width, height)
    };
    if dispatched {
        BrowserMount::sync_dom(&m, false);
    }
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
        gate: Rc::new(SyncGate::new()),
        document: document.clone(),
        root: root.clone(),
        style_el,
        controller,
        live_tree: Some(LiveDomNode::root(root)),
        mounted_vdom: None,
        last_css: None,
        last_title: None,
        last_theme: None,
        window_guards: Vec::new(),
        last_synced_url: Some(initial_url.clone()),
        raf_id: None,
        last_raf_ts: None,
        raf_closure: None,
        #[cfg(feature = "devtools")]
        devtools_closures: Vec::new(),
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
        let gate = Rc::clone(&mount.borrow().gate);
        let event_name = if use_hash { "hashchange" } else { "popstate" };
        let win_target: EventTarget = window.clone().into();
        let win_for_cb = window.clone();
        if let Ok(guard) = EventListenerGuard::attach(win_target, event_name, move |_| {
            let Some(m) = weak.upgrade() else {
                return;
            };
            let raw = current_browser_path(&win_for_cb, use_hash);
            let outcome = {
                let Ok(mut inner) = m.try_borrow_mut() else {
                    gate.queued.set(true);
                    return;
                };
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
        let gate = Rc::clone(&mount.borrow().gate);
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
                let Ok(mut inner) = m.try_borrow_mut() else {
                    gate.queued.set(true);
                    gate.queued_force.set(true);
                    return;
                };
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
        let gate = Rc::clone(&mount.borrow().gate);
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
            let handled = {
                let Ok(mut inner) = m.try_borrow_mut() else {
                    gate.queued.set(true);
                    return;
                };
                inner
                    .controller
                    .shortcut_key(shortcut_event, focused_in_input)
            };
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
    #[cfg(feature = "devtools")]
    install_browser_devtools_bridge(&mount);
    ACTIVE_MOUNT.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(mount));
    });
    Ok(())
}

#[cfg(feature = "devtools")]
fn read_browser_viewport(window: &Window) -> (f32, f32) {
    let w = window
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(1280.0) as f32;
    let h = window
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(900.0) as f32;
    (w.max(1.0), h.max(1.0))
}

#[cfg(feature = "devtools")]
fn sync_dom_devtools_bounds<A: WebApplication + 'static>(mount: &Rc<RefCell<BrowserMount<A>>>) {
    let (window, root, hub, title, route, page_debug) = {
        let Ok(inner) = mount.try_borrow() else {
            return;
        };
        let Some(hub) = inner.controller.devtools_hub() else {
            return;
        };
        let (page_dbg, _, _) = inner.controller.app().devtools_state_debug();
        (
            inner.window.clone(),
            inner.root.clone(),
            std::sync::Arc::clone(hub),
            inner.controller.title().to_string(),
            inner
                .controller
                .current_url()
                .unwrap_or_else(|| "/".to_string()),
            page_dbg,
        )
    };

    let (vw, vh) = read_browser_viewport(&window);
    hub.begin_frame_nodes_for(draki_runtime::PRIMARY_WINDOW_LABEL, vw, vh);
    if let Ok(list) = root.query_selector_all("[data-testid], [data-draki-node-id]") {
        let len = list.length();
        for idx in 0..len {
            let Some(node) = list.item(idx) else {
                continue;
            };
            let Ok(el) = node.dyn_into::<Element>() else {
                continue;
            };
            let test_id = el.get_attribute("data-testid").filter(|s| !s.is_empty());
            let node_id = el
                .get_attribute("data-draki-node-id")
                .filter(|s| !s.is_empty())
                .or_else(|| test_id.clone())
                .unwrap_or_else(|| format!("dom:{idx}"));
            let rect = el.get_bounding_client_rect();
            let text = if let Some(inp) = el.dyn_ref::<HtmlInputElement>() {
                Some(inp.value())
            } else if let Some(ta) = el.dyn_ref::<HtmlTextAreaElement>() {
                Some(ta.value())
            } else if let Some(sel) = el.dyn_ref::<HtmlSelectElement>() {
                Some(sel.value())
            } else {
                el.text_content()
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
            };
            hub.record_node_bounds(draki_devtools::LiveNodeBounds {
                node_id,
                test_id,
                tag: Some(el.tag_name().to_ascii_lowercase()),
                text,
                window_label: draki_runtime::PRIMARY_WINDOW_LABEL.to_string(),
                x: rect.x() as f32,
                y: rect.y() as f32,
                width: rect.width() as f32,
                height: rect.height() as f32,
            });
        }
    }
    hub.commit_frame_nodes_for(draki_runtime::PRIMARY_WINDOW_LABEL);
    hub.upsert_window_info(draki_devtools::LiveWindowInfo {
        label: draki_runtime::PRIMARY_WINDOW_LABEL.to_string(),
        title,
        route,
        visible: true,
        focused: true,
        viewport_width: vw,
        viewport_height: vh,
        frame_seq: 0,
        page_state_debug: page_debug,
    });
}

#[cfg(feature = "devtools")]
fn install_browser_devtools_bridge<A: WebApplication + 'static>(
    mount: &Rc<RefCell<BrowserMount<A>>>,
) {
    let (window, has_devtools) = {
        let inner = mount.borrow();
        (inner.window.clone(), inner.controller.devtools_hub().is_some())
    };
    if !has_devtools {
        return;
    }

    let bridge = js_sys::Object::new();
    let mut closures: Vec<Box<dyn Any>> = Vec::new();

    fn register_json_getter(
        bridge: &js_sys::Object,
        closures: &mut Vec<Box<dyn Any>>,
        name: &str,
        handler: impl FnMut() -> String + 'static,
    ) {
        let cb = Closure::wrap(Box::new(handler) as Box<dyn FnMut() -> String>);
        let _ = js_sys::Reflect::set(bridge, &JsValue::from_str(name), cb.as_ref());
        closures.push(Box::new(cb));
    }

    register_json_getter(&bridge, &mut closures, "health", || {
        serde_json::json!({
            "ok": true,
            "engine": crate::runtime::WEB_ENGINE_NAME,
            "port": 0,
        })
        .to_string()
    });

    let weak_snap = Rc::downgrade(mount);
    register_json_getter(&bridge, &mut closures, "snapshot", move || {
        let Some(live) = weak_snap.upgrade() else {
            return "{}".to_string();
        };
        let inner = live.borrow();
        inner
            .controller
            .devtools_hub()
            .and_then(|hub| serde_json::to_string(&hub.snapshot()).ok())
            .unwrap_or_else(|| "{}".to_string())
    });

    let weak_nodes = Rc::downgrade(mount);
    register_json_getter(&bridge, &mut closures, "nodes", move || {
        let Some(live) = weak_nodes.upgrade() else {
            return "{}".to_string();
        };
        sync_dom_devtools_bounds(&live);
        let inner = live.borrow();
        inner
            .controller
            .devtools_hub()
            .and_then(|hub| serde_json::to_string(&hub.live_nodes()).ok())
            .unwrap_or_else(|| "{}".to_string())
    });

    let weak_windows = Rc::downgrade(mount);
    register_json_getter(&bridge, &mut closures, "windows", move || {
        let Some(live) = weak_windows.upgrade() else {
            return "{}".to_string();
        };
        sync_dom_devtools_bounds(&live);
        let inner = live.borrow();
        inner
            .controller
            .devtools_hub()
            .and_then(|hub| serde_json::to_string(&hub.live_windows()).ok())
            .unwrap_or_else(|| "{}".to_string())
    });

    let weak_trace = Rc::downgrade(mount);
    register_json_getter(&bridge, &mut closures, "trace", move || {
        let Some(live) = weak_trace.upgrade() else {
            return "{}".to_string();
        };
        let inner = live.borrow();
        inner
            .controller
            .devtools_hub()
            .and_then(|hub| serde_json::to_string(&hub.export_trace_bundle()).ok())
            .unwrap_or_else(|| "{}".to_string())
    });

    let weak_cmd = Rc::downgrade(mount);
    let cmd_cb = Closure::wrap(Box::new(move |cmd_json: String| -> Result<String, JsValue> {
        let Some(live) = weak_cmd.upgrade() else {
            return Err(JsValue::from_str("Draki Web app is no longer mounted"));
        };
        let cmd: draki_devtools::DevToolsCommand = serde_json::from_str(&cmd_json)
            .map_err(|err| JsValue::from_str(&format!("invalid DevToolsCommand: {err}")))?;
        {
            let mut inner = live.borrow_mut();
            let _ = inner.controller.apply_devtools_command(cmd);
        }
        BrowserMount::sync_dom(&live, true);
        sync_dom_devtools_bounds(&live);
        let inner = live.borrow();
        let snap_json = inner
            .controller
            .devtools_hub()
            .and_then(|hub| serde_json::to_string(&hub.snapshot()).ok())
            .unwrap_or_else(|| "{}".to_string());
        Ok(snap_json)
    }) as Box<dyn FnMut(String) -> Result<String, JsValue>>);
    let _ = js_sys::Reflect::set(
        &bridge,
        &JsValue::from_str("command"),
        cmd_cb.as_ref(),
    );
    closures.push(Box::new(cmd_cb));

    let _ = js_sys::Reflect::set(
        &window,
        &JsValue::from_str("__drakiDevTools"),
        &bridge,
    );
    mount.borrow_mut().devtools_closures = closures;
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
