//! GPUI DevTools bridge: live HTTP/WebSocket session, in-memory hub for the native GPUI
//! inspector, O(1) TSX node metadata lookup, live style overrides, and command mapping.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use draki_devtools::{
    CapabilityMode, CodeMap, CompactLoopKey, DevToolsCommand, DevToolsHub, DevToolsInputEvent,
    DevToolsSession, DevToolsSnapshot, PointerButton, StagedNodeBounds, parse_hex_rgba,
    parse_pointer_button, parse_uid_from_node_id,
};
use draki_runtime::{Location, PRIMARY_WINDOW_LABEL, RouterMessage, ThemeMessage};
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Stateful, Styled, Window, px,
};

use crate::color::{rgb_u8, rgba_f32};

/// High-bit tag identifying a static compact `uid: u32` GPUI [`ElementId::Integer`].
const DRAKI_UID_ELEMENT_TAG: u64 = 0xD8A1_0000_0000_0000;
/// High-bit tag identifying a single-loop compact `(uid, index)` GPUI [`ElementId::Integer`].
const DRAKI_LOOP_UID_ELEMENT_TAG: u64 = 0xD8A2_0000_0000_0000;
const DRAKI_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;

/// Compact zero-allocation GPUI [`ElementId`] for a static IR node `uid: u32`.
#[inline(always)]
pub fn debug_element_id(uid: u32) -> ElementId {
    ElementId::Integer(DRAKI_UID_ELEMENT_TAG | u64::from(uid))
}

/// Compact zero-allocation GPUI [`ElementId`] for a single-loop `(uid, index)` node.
#[inline(always)]
pub fn debug_loop_element_id(uid: u32, index: usize) -> ElementId {
    let encoded_uid = u64::from(uid) & 0x00FF_FFFF;
    let encoded_idx = (index as u64) & 0x00FF_FFFF;
    ElementId::Integer(DRAKI_LOOP_UID_ELEMENT_TAG | (encoded_uid << 24) | encoded_idx)
}

/// Decodes a compact Draki `uid: u32` from a GPUI [`ElementId`], if it carries one.
pub fn decode_debug_element_uid(element_id: &ElementId) -> Option<u32> {
    match element_id {
        ElementId::Integer(raw) => match raw & DRAKI_TAG_MASK {
            DRAKI_UID_ELEMENT_TAG => u32::try_from(raw & 0xFFFF_FFFF).ok().filter(|&u| u != 0),
            DRAKI_LOOP_UID_ELEMENT_TAG => u32::try_from((raw >> 24) & 0x00FF_FFFF)
                .ok()
                .filter(|&u| u != 0),
            _ => None,
        },
        ElementId::Name(name) | ElementId::NamedInteger(name, _) => {
            parse_uid_from_node_id(name.as_ref())
        }
        ElementId::NamedChild(parent, child_name) => {
            parse_uid_from_node_id(child_name.as_ref()).or_else(|| decode_debug_element_uid(parent))
        }
        _ => None,
    }
}

/// Compact compile-time descriptor for a tracked GPUI UI node (zero source-path strings in binary;
/// retains interned static `tag` and optional `test_id` so raw mode works without `DRAKI_CODEMAP`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackedNodeSpec {
    pub uid: u32,
    pub test_id: Option<&'static str>,
    pub tag: &'static str,
    pub clip_children: bool,
}

/// Highlight border color (`#38bdf8` sky-400) applied when a node is selected or hovered in DevTools.
const HIGHLIGHT_BORDER_RGB: (u8, u8, u8) = (56, 189, 248);
/// Highlight border width in logical pixels.
const HIGHLIGHT_BORDER_WIDTH: f32 = 2.0;
/// Translucent layout-explain outline alpha (`rgba(56, 189, 248, 0.35)`).
const LAYOUT_EXPLAIN_ALPHA: f32 = 0.35;

/// Static TSX/IR debug metadata for an emitted GPUI element, indexed by its deterministic node ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeDebugMeta {
    pub id: String,
    pub scope: String,
    pub tag: String,
    pub component_stack: Vec<String>,
    pub source_file: Option<String>,
    pub source_abs_file: Option<String>,
    pub source_line: Option<u32>,
    pub source_col: Option<u32>,
    pub class_name: Option<String>,
}

impl NodeDebugMeta {
    /// Formats the TSX source location as `file:line` or `file:line:col` when available.
    pub fn source_display(&self) -> Option<String> {
        let file = self.source_file.as_deref()?;
        match (self.source_line, self.source_col) {
            (Some(line), Some(col)) => Some(format!("{file}:{line}:{col}")),
            (Some(line), None) => Some(format!("{file}:{line}")),
            (None, _) => Some(file.to_string()),
        }
    }

    /// Returns a clickable `file://` URL pointing to the absolute (or relative) TSX file.
    pub fn source_href(&self) -> Option<String> {
        let path = self
            .source_abs_file
            .as_deref()
            .or(self.source_file.as_deref())?;
        match self.source_line {
            Some(line) => Some(format!("file://{path}:{line}")),
            None => Some(format!("file://{path}")),
        }
    }

    /// Formats the component breadcrumb stack (e.g. `Page > GlassSidebar > KitButton`).
    pub fn component_stack_display(&self) -> String {
        if self.component_stack.is_empty() {
            format!("{} > <{}>", self.scope, self.tag)
        } else {
            self.component_stack.join(" > ")
        }
    }
}

/// Registered route entry parsed from the embedded DevTools manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestRouteInfo {
    pub variant: String,
    pub pattern: String,
    pub params: Vec<String>,
    pub source: String,
}

impl ManifestRouteInfo {
    /// Converts a route pattern (e.g. `/docs/[slug]`) into a concrete navigable URL (`/docs/default`).
    pub fn navigable_url(&self) -> String {
        if self.pattern == "/" || !self.pattern.contains('[') {
            return self.pattern.clone();
        }
        let segments: Vec<&str> = self
            .pattern
            .trim_matches('/')
            .split('/')
            .map(|seg| {
                if seg.starts_with('[') && seg.ends_with(']') {
                    "default"
                } else {
                    seg
                }
            })
            .collect();
        format!("/{}", segments.join("/"))
    }
}

struct ActiveDevToolsSlot {
    hub: Arc<DevToolsHub>,
    node_index: Arc<HashMap<String, NodeDebugMeta>>,
}

struct SharedDevToolsLease {
    session: Option<DevToolsSession>,
    active_hub: Arc<DevToolsHub>,
    initial_title: String,
    capturer: OnceLock<Arc<crate::recorder::GpuiFrameCapturer>>,
}

impl SharedDevToolsLease {
    fn capturer(&self) -> &Arc<crate::recorder::GpuiFrameCapturer> {
        self.capturer.get_or_init(|| {
            shared_capturer().unwrap_or_else(|| {
                let created = Arc::new(crate::recorder::GpuiFrameCapturer::new(
                    Arc::clone(&self.active_hub),
                    &self.initial_title,
                ));
                register_shared_capturer(&created);
                created
            })
        })
    }
}

impl Drop for SharedDevToolsLease {
    fn drop(&mut self) {
        if let Some(capturer) = self.capturer.get() {
            capturer.stop();
        }
        if std::thread::panicking() {
            return;
        }
        let still_alive = SHARED_LEASE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upgrade()
            .is_some();
        if !still_alive {
            HAS_MATERIALIZED_LEASE.store(false, Ordering::Release);
        }
        if let Some(slots) = ACTIVE_DEVTOOLS.get() {
            let mut guard = slots.write().unwrap_or_else(|e| e.into_inner());
            guard.retain(|entry| !Arc::ptr_eq(&entry.hub, &self.active_hub));
        }
    }
}

enum InlineTitle {
    Inline { len: u8, buf: [u8; 63] },
    Heap(Box<str>),
}

impl InlineTitle {
    fn new(s: &str) -> Self {
        let bytes = s.as_bytes();
        if bytes.len() <= 63 {
            let mut buf = [0u8; 63];
            buf[..bytes.len()].copy_from_slice(bytes);
            Self::Inline {
                len: bytes.len() as u8,
                buf,
            }
        } else {
            Self::Heap(s.into())
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Self::Inline { len, buf } => {
                std::str::from_utf8(&buf[..usize::from(*len)]).unwrap_or_default()
            }
            Self::Heap(s) => s,
        }
    }
}

static ACTIVE_DEVTOOLS: OnceLock<RwLock<Vec<ActiveDevToolsSlot>>> = OnceLock::new();
static SHARED_HTTP_HUB: Mutex<Weak<DevToolsHub>> = Mutex::new(Weak::new());
static SHARED_CAPTURER: Mutex<Weak<crate::recorder::GpuiFrameCapturer>> = Mutex::new(Weak::new());
static SHARED_LEASE: Mutex<Weak<SharedDevToolsLease>> = Mutex::new(Weak::new());
static DORMANT_LEASE_COUNT: AtomicUsize = AtomicUsize::new(0);
static DORMANT_BUILD_ID: AtomicU64 = AtomicU64::new(0);
static HAS_MATERIALIZED_LEASE: AtomicBool = AtomicBool::new(false);
static EMPTY_NODE_INDEX: OnceLock<Arc<HashMap<String, NodeDebugMeta>>> = OnceLock::new();

fn register_shared_lease(lease: &Arc<SharedDevToolsLease>) {
    HAS_MATERIALIZED_LEASE.store(true, Ordering::Release);
    let mut guard = SHARED_LEASE.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Arc::downgrade(lease);
}

fn shared_lease() -> Option<Arc<SharedDevToolsLease>> {
    SHARED_LEASE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .upgrade()
}

/// Returns `true` when a process-wide shared GPUI DevTools lease is currently alive.
pub fn has_shared_lease() -> bool {
    DORMANT_LEASE_COUNT.load(Ordering::Acquire) > 0 || shared_lease().is_some()
}

/// Remembers the process-wide HTTP DevTools hub so secondary windows can share it.
pub fn register_shared_http_hub(hub: &Arc<DevToolsHub>) {
    let mut guard = SHARED_HTTP_HUB.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Arc::downgrade(hub);
}

/// Returns the live HTTP DevTools hub, falling back to the inspector stack.
pub fn shared_http_hub() -> Option<Arc<DevToolsHub>> {
    let upgraded = SHARED_HTTP_HUB
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .upgrade();
    upgraded.or_else(active_hub)
}

/// Alias for [`shared_http_hub`] returning the process-wide shared [`DevToolsHub`].
pub fn global_hub() -> Option<Arc<DevToolsHub>> {
    shared_http_hub()
}

fn register_shared_capturer(capturer: &Arc<crate::recorder::GpuiFrameCapturer>) {
    let mut guard = SHARED_CAPTURER.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Arc::downgrade(capturer);
}

fn shared_capturer() -> Option<Arc<crate::recorder::GpuiFrameCapturer>> {
    SHARED_CAPTURER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .upgrade()
}

/// Removes one window's live nodes from the shared hub when that window closes.
pub fn clear_shared_window_nodes(window_label: &str) {
    if let Some(hub) = shared_http_hub() {
        hub.clear_window_nodes(window_label);
    }
}

fn active_slots() -> &'static RwLock<Vec<ActiveDevToolsSlot>> {
    ACTIVE_DEVTOOLS.get_or_init(|| RwLock::new(Vec::new()))
}

/// Registers an active [`DevToolsHub`] in the process-wide stack used by the native GPUI Inspector.
/// Multiple windows can coexist safely: dropping a secondary window's [`GpuiDevTools`] removes only
/// its own entry and automatically exposes the remaining active hub.
pub fn register_active_hub(hub: Arc<DevToolsHub>) {
    let node_index = Arc::new(build_node_debug_index(&hub));
    register_active_hub_with_index(hub, node_index);
}

fn register_active_hub_with_index(
    hub: Arc<DevToolsHub>,
    node_index: Arc<HashMap<String, NodeDebugMeta>>,
) {
    let mut guard = active_slots().write().unwrap_or_else(|e| e.into_inner());
    guard.retain(|entry| !Arc::ptr_eq(&entry.hub, &hub));
    guard.push(ActiveDevToolsSlot { hub, node_index });
}

/// Clears all globally registered active [`DevToolsHub`] entries.
pub fn clear_active_hub() {
    if let Some(slots) = ACTIVE_DEVTOOLS.get() {
        let mut guard = slots.write().unwrap_or_else(|e| e.into_inner());
        guard.clear();
    }
}

/// Returns the most recently registered active [`DevToolsHub`], if any GPUI DevTools instance is active.
pub fn active_hub() -> Option<Arc<DevToolsHub>> {
    let slots = ACTIVE_DEVTOOLS.get()?;
    let guard = slots.read().unwrap_or_else(|e| e.into_inner());
    guard.last().map(|entry| Arc::clone(&entry.hub))
}

/// Returns the O(1) [`NodeDebugMeta`] lookup table for the active DevTools manifest.
pub fn active_node_index() -> Option<Arc<HashMap<String, NodeDebugMeta>>> {
    let slots = ACTIVE_DEVTOOLS.get()?;
    let guard = slots.read().unwrap_or_else(|e| e.into_inner());
    guard.last().map(|entry| Arc::clone(&entry.node_index))
}

/// Builds an O(1) [`NodeDebugMeta`] lookup index from a loaded sidecar [`CodeMap`], falling back
/// to an inline manifest JSON when no CodeMap is attached.
pub fn build_node_debug_index(hub: &DevToolsHub) -> HashMap<String, NodeDebugMeta> {
    if let Some(codemap) = hub.codemap() {
        return node_debug_index_from_codemap(&codemap);
    }
    parse_node_debug_index(&hub.manifest())
}

/// Builds an O(1) [`NodeDebugMeta`] index keyed by both readable `id` (`"page:Home#0"`) and
/// compact `uid:{uid}` from a parsed sidecar [`CodeMap`].
pub fn node_debug_index_from_codemap(codemap: &CodeMap) -> HashMap<String, NodeDebugMeta> {
    let mut out = HashMap::with_capacity(codemap.nodes.len() * 2);
    for node in &codemap.nodes {
        let meta = NodeDebugMeta {
            id: node.id.clone(),
            scope: node.scope.clone(),
            tag: node.tag.clone(),
            component_stack: node.component_stack.clone(),
            source_file: node.source.as_ref().map(|s| s.file.clone()),
            source_abs_file: node.source.as_ref().and_then(|s| s.abs_file.clone()),
            source_line: node.source.as_ref().map(|s| s.line),
            source_col: node.source.as_ref().and_then(|s| s.col),
            class_name: node.class_name.clone(),
        };
        if node.uid != 0 {
            out.insert(format!("uid:{}", node.uid), meta.clone());
        }
        if !node.id.is_empty() {
            out.insert(node.id.clone(), meta);
        }
    }
    out
}

/// Extracts inspector routes from a loaded sidecar [`CodeMap`] first, falling back to inline manifest JSON.
pub fn extract_inspector_routes(
    hub: &DevToolsHub,
    snap: &DevToolsSnapshot,
) -> Vec<ManifestRouteInfo> {
    if let Some(codemap) = hub.codemap() {
        return codemap
            .routes
            .iter()
            .map(|r| ManifestRouteInfo {
                variant: r.variant.clone(),
                pattern: r.pattern.clone(),
                params: r.params.clone(),
                source: r.source.clone(),
            })
            .collect();
    }
    extract_manifest_routes(&snap.manifest)
}

/// Recursively parses the `elements` tree of a Draki DevTools manifest JSON into an O(1) map
/// indexed by `node.id` (e.g. `"page:Home#0"`).
pub fn parse_node_debug_index(manifest: &serde_json::Value) -> HashMap<String, NodeDebugMeta> {
    let mut out = HashMap::new();
    if let Some(elements) = manifest.get("elements").and_then(|v| v.as_array()) {
        for el in elements {
            collect_node_meta(el, &mut out);
        }
    }
    out
}

fn collect_node_meta(node: &serde_json::Value, out: &mut HashMap<String, NodeDebugMeta>) {
    if let Some(id) = node.get("id").and_then(|v| v.as_str()) {
        let scope = node
            .get("scope")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let tag = node
            .get("tag")
            .and_then(|v| v.as_str())
            .unwrap_or("Element")
            .to_string();
        let component_stack = node
            .get("componentStack")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let source = node.get("source");
        let source_file = source
            .and_then(|s| s.get("file"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let source_abs_file = source
            .and_then(|s| s.get("absFile"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let source_line = source
            .and_then(|s| s.get("line"))
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok());
        let source_col = source
            .and_then(|s| s.get("col"))
            .and_then(|v| v.as_u64())
            .and_then(|v| u32::try_from(v).ok());
        let class_name = node
            .get("className")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        out.insert(
            id.to_string(),
            NodeDebugMeta {
                id: id.to_string(),
                scope,
                tag,
                component_stack,
                source_file,
                source_abs_file,
                source_line,
                source_col,
                class_name,
            },
        );
    }

    if let Some(children) = node.get("children").and_then(|v| v.as_array()) {
        for child in children {
            collect_node_meta(child, out);
        }
    }
}

/// Extracts registered route definitions from a DevTools manifest JSON.
pub fn extract_manifest_routes(manifest: &serde_json::Value) -> Vec<ManifestRouteInfo> {
    let Some(routes) = manifest.get("routes").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    routes
        .iter()
        .filter_map(|entry| {
            let pattern = entry.get("pattern")?.as_str()?.to_string();
            let variant = entry
                .get("variant")
                .and_then(|v| v.as_str())
                .unwrap_or(&pattern)
                .to_string();
            let source = entry
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let params = entry
                .get("params")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| p.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            Some(ManifestRouteInfo {
                variant,
                pattern,
                params,
                source,
            })
        })
        .collect()
}

/// Strips loop-disambiguation suffixes (`[0]`, `[0,1]`, `-0`, `_0_1`) after a Draki node ID
/// (`<scope>#<digits>`) so iterated elements resolve back to their manifest metadata entry.
pub fn normalize_debug_node_id(candidate: &str) -> &str {
    let without_brackets = candidate.split('[').next().unwrap_or(candidate);
    if let Some(hash_idx) = without_brackets.find('#') {
        let after_hash = &without_brackets[hash_idx + 1..];
        let digits_len = after_hash
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits_len > 0 {
            let end = hash_idx + 1 + digits_len;
            let tail = &without_brackets[end..];
            if tail.is_empty()
                || tail.starts_with('-')
                || tail.starts_with('_')
                || tail.starts_with('[')
            {
                return &without_brackets[..end];
            }
        }
    }
    without_brackets
}

fn lookup_element_id<'a>(
    element_id: &ElementId,
    index: &'a HashMap<String, NodeDebugMeta>,
) -> Option<&'a NodeDebugMeta> {
    if let Some(uid) = decode_debug_element_uid(element_id)
        && let Some(meta) = index.get(&format!("uid:{uid}"))
    {
        return Some(meta);
    }
    match element_id {
        ElementId::Name(name) | ElementId::NamedInteger(name, _) => {
            let raw = name.as_ref();
            index
                .get(raw)
                .or_else(|| index.get(normalize_debug_node_id(raw)))
        }
        ElementId::NamedChild(parent, child_name) => {
            let child_raw = child_name.as_ref();
            index
                .get(child_raw)
                .or_else(|| index.get(normalize_debug_node_id(child_raw)))
                .or_else(|| lookup_element_id(parent, index))
        }
        _ => None,
    }
}

/// Resolves the innermost Draki [`NodeDebugMeta`] along a GPUI [`GlobalElementId`] ancestor path.
pub fn resolve_node_meta_from_global_id<'a>(
    global_id: &GlobalElementId,
    index: &'a HashMap<String, NodeDebugMeta>,
) -> Option<&'a NodeDebugMeta> {
    for element_id in global_id.iter().rev() {
        if let Some(meta) = lookup_element_id(element_id, index) {
            return Some(meta);
        }
    }
    None
}

/// Resolves the innermost Draki [`NodeDebugMeta`] from a dot-separated formatted `GlobalElementId`
/// string (e.g. `"view-1.layout:Root#0.page:Home#5-2"`).
pub fn resolve_node_meta_from_id_path<'a>(
    global_id_path: &str,
    index: &'a HashMap<String, NodeDebugMeta>,
) -> Option<&'a NodeDebugMeta> {
    for segment in global_id_path.rsplit('.') {
        if let Some(meta) = index
            .get(segment)
            .or_else(|| index.get(normalize_debug_node_id(segment)))
        {
            return Some(meta);
        }
    }
    None
}

/// GPUI application DevTools controller owning an optional live JSON-RPC IPC [`DevToolsSession`],
/// a lazily-materialized [`DevToolsHub`] registered for the native GPUI Inspector, and a lazy
/// background window frame capturer for test recording.
pub struct GpuiDevTools {
    title: InlineTitle,
    build_id: Option<u64>,
    lease: OnceLock<Arc<SharedDevToolsLease>>,
    node_index: OnceLock<Arc<HashMap<String, NodeDebugMeta>>>,
    owns_hub: bool,
    claims_dormant_lease: AtomicBool,
}

impl Drop for GpuiDevTools {
    fn drop(&mut self) {
        if self.claims_dormant_lease.swap(false, Ordering::AcqRel) {
            DORMANT_LEASE_COUNT.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

impl GpuiDevTools {
    fn from_hub_and_session(
        session: Option<DevToolsSession>,
        active_hub: Arc<DevToolsHub>,
        app_title: &str,
    ) -> Self {
        let build_id = active_hub.build_id();
        let node_index = Arc::new(build_node_debug_index(&active_hub));
        register_active_hub_with_index(Arc::clone(&active_hub), Arc::clone(&node_index));
        register_shared_http_hub(&active_hub);
        let lease = Arc::new(SharedDevToolsLease {
            session,
            active_hub,
            initial_title: app_title.to_string(),
            capturer: OnceLock::new(),
        });
        register_shared_lease(&lease);
        let lease_cell = OnceLock::new();
        let _ = lease_cell.set(lease);
        let index_cell = OnceLock::new();
        let _ = index_cell.set(node_index);
        Self {
            title: InlineTitle::new(app_title),
            build_id: Some(build_id),
            lease: lease_cell,
            node_index: index_cell,
            owns_hub: true,
            claims_dormant_lease: AtomicBool::new(false),
        }
    }

    fn from_session(
        session: Option<DevToolsSession>,
        app_title: &str,
        manifest_json: &str,
    ) -> Self {
        let active_hub = match &session {
            Some(sess) => Arc::clone(sess.hub()),
            None => DevToolsHub::new("gpui", app_title, manifest_json),
        };
        Self::from_hub_and_session(session, active_hub, app_title)
    }

    /// Constructs a truly zero-heap-allocation dormant [`GpuiDevTools`] identified by `build_id`
    /// (for `app_title.len() <= 63`) without consulting environment variables, allocating a
    /// [`DevToolsHub`], touching sidecar disk I/O, or starting a capturer.
    pub fn dormant_with_build_id(app_title: &str, build_id: u64) -> Self {
        DORMANT_BUILD_ID.store(build_id, Ordering::Release);
        DORMANT_LEASE_COUNT.fetch_add(1, Ordering::AcqRel);
        Self {
            title: InlineTitle::new(app_title),
            build_id: Some(build_id),
            lease: OnceLock::new(),
            node_index: OnceLock::new(),
            owns_hub: true,
            claims_dormant_lease: AtomicBool::new(true),
        }
    }

    /// Returns `true` when the underlying [`DevToolsHub`] has already been materialized.
    #[inline]
    pub fn is_hub_materialized(&self) -> bool {
        self.lease.get().is_some()
    }

    fn ensure_lease(&self) -> &Arc<SharedDevToolsLease> {
        self.lease.get_or_init(|| {
            if let Some(existing) = shared_lease() {
                return existing;
            }
            let build_id = self
                .build_id
                .unwrap_or_else(|| DORMANT_BUILD_ID.load(Ordering::Acquire));
            let active_hub = shared_http_hub().unwrap_or_else(|| {
                DevToolsHub::with_build_id("gpui", self.title.as_str(), build_id)
            });
            let node_index = active_node_index()
                .unwrap_or_else(|| Arc::new(build_node_debug_index(&active_hub)));
            register_active_hub_with_index(Arc::clone(&active_hub), Arc::clone(&node_index));
            register_shared_http_hub(&active_hub);
            let _ = self.node_index.set(node_index);
            let capturer = OnceLock::new();
            if let Some(existing) = shared_capturer() {
                let _ = capturer.set(existing);
            }
            let created = Arc::new(SharedDevToolsLease {
                session: None,
                active_hub,
                initial_title: self.title.as_str().to_string(),
                capturer,
            });
            register_shared_lease(&created);
            created
        })
    }

    #[inline]
    fn active_lease(&self) -> Option<&Arc<SharedDevToolsLease>> {
        if let Some(lease) = self.lease.get() {
            return Some(lease);
        }
        if !HAS_MATERIALIZED_LEASE.load(Ordering::Acquire) {
            return None;
        }
        if shared_lease().is_some() {
            Some(self.ensure_lease())
        } else {
            None
        }
    }

    /// Initializes GPUI DevTools with a compact deterministic `build_id` (zero embedded manifest).
    /// Starts dormant (`is_hub_materialized() == false`) with zero `DevToolsHub` allocation, zero
    /// sidecar disk I/O, and zero capturer initialization unless `DRAKI_DEVTOOLS` /
    /// `DRAKI_DEVTOOLS_ENDPOINT` or an explicit inspector/hub consumer activates DevTools.
    pub fn with_build_id(app_title: &str, build_id: u64) -> Self {
        match DevToolsSession::start_from_env_with_build_id("gpui", app_title, build_id) {
            Some(sess) => {
                let active_hub = Arc::clone(sess.hub());
                Self::from_hub_and_session(Some(sess), active_hub, app_title)
            }
            None => Self::dormant_with_build_id(app_title, build_id),
        }
    }

    /// Explicitly starts GPUI DevTools on `endpoint` with a compact deterministic `build_id`.
    pub fn start_on_endpoint_with_build_id(
        endpoint: &str,
        mode: CapabilityMode,
        app_title: &str,
        build_id: u64,
    ) -> io::Result<Self> {
        let session = DevToolsSession::start_on_endpoint_with_build_id(
            endpoint, mode, "gpui", app_title, build_id,
        )?;
        let active_hub = Arc::clone(session.hub());
        Ok(Self::from_hub_and_session(
            Some(session),
            active_hub,
            app_title,
        ))
    }

    /// Attaches a secondary window to the process-wide shared DevTools lease using `build_id`.
    pub fn attach_shared_with_build_id(app_title: &str, build_id: u64) -> Self {
        if !HAS_MATERIALIZED_LEASE.load(Ordering::Acquire)
            && DORMANT_LEASE_COUNT.load(Ordering::Acquire) > 0
        {
            DORMANT_LEASE_COUNT.fetch_add(1, Ordering::AcqRel);
            return Self {
                title: InlineTitle::new(app_title),
                build_id: Some(build_id),
                lease: OnceLock::new(),
                node_index: OnceLock::new(),
                owns_hub: false,
                claims_dormant_lease: AtomicBool::new(true),
            };
        }
        let lease = shared_lease().unwrap_or_else(|| {
            let active_hub = shared_http_hub()
                .unwrap_or_else(|| DevToolsHub::with_build_id("gpui", app_title, build_id));
            let capturer = OnceLock::new();
            if let Some(existing) = shared_capturer() {
                let _ = capturer.set(existing);
            }
            let created = Arc::new(SharedDevToolsLease {
                session: None,
                active_hub,
                initial_title: app_title.to_string(),
                capturer,
            });
            register_shared_lease(&created);
            created
        });
        let node_index = active_node_index()
            .unwrap_or_else(|| Arc::new(build_node_debug_index(&lease.active_hub)));
        let lease_cell = OnceLock::new();
        let _ = lease_cell.set(lease);
        let index_cell = OnceLock::new();
        let _ = index_cell.set(node_index);
        Self {
            title: InlineTitle::new(app_title),
            build_id: Some(build_id),
            lease: lease_cell,
            node_index: index_cell,
            owns_hub: false,
            claims_dormant_lease: AtomicBool::new(false),
        }
    }

    /// Initializes GPUI DevTools. Starts the embedded JSON-RPC IPC server only when
    /// `DRAKI_DEVTOOLS` or `DRAKI_DEVTOOLS_ENDPOINT` is set, while always populating the
    /// in-memory hub and global inspector registry.
    pub fn new(app_title: &str, manifest_json: &str) -> Self {
        let session = DevToolsSession::start_from_env("gpui", app_title, manifest_json);
        Self::from_session(session, app_title, manifest_json)
    }

    /// Initializes GPUI DevTools with an explicit JSON-RPC server bound to `endpoint`.
    pub fn start_on_endpoint(
        endpoint: &str,
        mode: CapabilityMode,
        app_title: &str,
        manifest_json: &str,
    ) -> io::Result<Self> {
        let session =
            DevToolsSession::start_on_endpoint(endpoint, mode, "gpui", app_title, manifest_json)?;
        Ok(Self::from_session(Some(session), app_title, manifest_json))
    }

    /// Attaches a secondary window to the process-wide shared [`DevToolsHub`],
    /// [`DevToolsSession`] lease, and [`crate::recorder::GpuiFrameCapturer`] without starting a
    /// duplicate JSON-RPC IPC server.
    ///
    /// Primary and secondary windows co-own the shared session lease via RAII `Arc`: closing
    /// either window keeps DevTools alive until the last window attached to the lease closes
    /// (required for `ClosePolicy::ExitWhenAllClosed`).
    pub fn attach_shared(app_title: &str, manifest_json: &str) -> Self {
        let lease = shared_lease().unwrap_or_else(|| {
            let active_hub = shared_http_hub()
                .unwrap_or_else(|| DevToolsHub::new("gpui", app_title, manifest_json));
            let capturer = OnceLock::new();
            if let Some(existing) = shared_capturer() {
                let _ = capturer.set(existing);
            }
            let created = Arc::new(SharedDevToolsLease {
                session: None,
                active_hub,
                initial_title: app_title.to_string(),
                capturer,
            });
            register_shared_lease(&created);
            created
        });
        let node_index = active_node_index()
            .unwrap_or_else(|| Arc::new(build_node_debug_index(&lease.active_hub)));
        let lease_cell = OnceLock::new();
        let _ = lease_cell.set(lease);
        let index_cell = OnceLock::new();
        let _ = index_cell.set(node_index);
        Self {
            title: InlineTitle::new(app_title),
            build_id: None,
            lease: lease_cell,
            node_index: index_cell,
            owns_hub: false,
            claims_dormant_lease: AtomicBool::new(false),
        }
    }

    /// Returns `true` when `window_label` should drive the shared video recorder (focused/active
    /// window first, then primary window if live, then the first remaining live window).
    pub fn should_capture_window(&self, window: &Window, window_label: &str) -> bool {
        if window.is_window_active() {
            return true;
        }
        let Some(lease) = self.active_lease() else {
            return window_label == PRIMARY_WINDOW_LABEL;
        };
        let live = lease.active_hub.live_windows();
        if let Some(ref focused) = live.focused_window
            && live.windows.iter().any(|w| w.label == *focused)
        {
            return focused == window_label;
        }
        if live.windows.iter().any(|w| w.label == PRIMARY_WINDOW_LABEL) {
            return window_label == PRIMARY_WINDOW_LABEL;
        }
        live.windows
            .first()
            .map(|w| w.label == window_label)
            .unwrap_or(window_label == PRIMARY_WINDOW_LABEL)
    }

    /// Synchronizes the background window frame capturer with the current recording state and
    /// active window title, skipping capturer initialization when recording is inactive.
    pub fn sync_recorder(&self, window_title: &str) {
        let Some(lease) = self.active_lease() else {
            return;
        };
        if !lease.active_hub.is_recording() && lease.capturer.get().is_none() {
            return;
        }
        let capturer = lease.capturer();
        capturer.set_window_title(window_title);
        capturer.sync();
    }

    /// Updates the shared capture target (label, title, X11 window ID, bounds) when this window
    /// is the active capture target and synchronizes the background capture worker.
    pub fn sync_recorder_for_window(
        &self,
        window: &Window,
        window_label: &str,
        window_title: &str,
    ) {
        let Some(lease) = self.active_lease() else {
            return;
        };
        if !lease.active_hub.is_recording() && lease.capturer.get().is_none() {
            return;
        }
        let capturer = lease.capturer();
        if self.should_capture_window(window, window_label) {
            capturer.update_capture_target_from_window(window, window_label, window_title);
        }
        capturer.sync();
    }

    /// Captures a zero-permission GPU framebuffer frame directly from GPUI's Metal/D3D11 scene
    /// when `devtools-capture` is enabled on macOS/Windows and recording is active, and pumps
    /// occluded frames on all 3 OSes.
    pub fn capture_gpu_frame_if_due(&self, window: &mut Window) -> bool {
        let Some(lease) = self.active_lease() else {
            return false;
        };
        if !lease.active_hub.is_recording()
            && !lease.active_hub.is_overlay_enabled()
            && lease.capturer.get().is_none()
        {
            return false;
        }
        lease.capturer().capture_window_frame_if_due(window)
    }

    /// Multi-window counterpart to [`Self::capture_gpu_frame_if_due`]: captures frames from
    /// whichever window is currently active/focused (or primary/first live if none focused) into
    /// the shared recording session, and pumps occluded frames across all 3 OSes.
    pub fn capture_gpu_frame_for_window_if_due(
        &self,
        window: &mut Window,
        window_label: &str,
    ) -> bool {
        let Some(lease) = self.active_lease() else {
            return false;
        };
        if !lease.active_hub.is_recording()
            && !lease.active_hub.is_overlay_enabled()
            && lease.capturer.get().is_none()
        {
            return false;
        }
        if !self.should_capture_window(window, window_label) {
            return false;
        }
        lease
            .capturer()
            .capture_window_frame_for_label_if_due(window, window_label)
    }

    /// Drains and fulfills any pending on-demand `StateApi.screenshot` requests targeting
    /// `window_label`, offloading RGBA downsampling + PNG encoding off the GPUI UI thread.
    pub fn fulfill_screenshot_requests(
        &self,
        window: &Window,
        window_label: &str,
        window_title: &str,
    ) {
        let Some(lease) = self.active_lease() else {
            return;
        };
        if !lease.active_hub.has_pending_screenshot_requests() {
            return;
        }
        let requests = lease
            .active_hub
            .drain_screenshot_requests_for_window(window_label);
        if requests.is_empty() {
            return;
        }
        lease
            .capturer()
            .capture_window_png_async(window, window_label, window_title, requests);
    }

    /// Returns the shared [`DevToolsHub`] used by both the JSON-RPC IPC server and the native GPUI Inspector.
    #[inline]
    pub fn hub(&self) -> &Arc<DevToolsHub> {
        &self.ensure_lease().active_hub
    }

    /// Returns `true` when the embedded JSON-RPC IPC server is running.
    #[inline]
    pub fn is_server_active(&self) -> bool {
        self.active_lease()
            .is_some_and(|lease| lease.session.is_some())
    }

    /// Returns `true` when background DevTools polling should run (active JSON-RPC server,
    /// active hub consumer such as an open GPUI Inspector / recording / overlay, or pending
    /// screenshot request). Stays `false` while dormant without allocating [`DevToolsHub`].
    #[inline]
    pub fn should_poll(&self) -> bool {
        self.active_lease().is_some_and(|lease| {
            lease.session.is_some()
                || lease.active_hub.is_active()
                || lease.active_hub.has_pending_screenshot_requests()
        })
    }

    /// Returns the running JSON-RPC IPC [`DevToolsSession`] if DevTools is active.
    #[inline]
    pub fn session(&self) -> Option<&DevToolsSession> {
        if self.owns_hub {
            self.active_lease().and_then(|lease| lease.session.as_ref())
        } else {
            None
        }
    }

    /// Returns the local JSON-RPC IPC endpoint URI of the embedded DevTools server, if started.
    pub fn endpoint(&self) -> Option<&str> {
        self.active_lease()
            .and_then(|lease| lease.session.as_ref())
            .map(DevToolsSession::endpoint)
    }

    /// Looks up static TSX debug metadata by Draki node ID in O(1).
    pub fn node_meta(&self, node_id: &str) -> Option<&NodeDebugMeta> {
        let idx = self.node_index();
        if idx.is_empty() {
            return None;
        }
        idx.get(node_id)
            .or_else(|| idx.get(normalize_debug_node_id(node_id)))
    }

    /// Returns the full O(1) node debug metadata map.
    #[inline]
    pub fn node_index(&self) -> &Arc<HashMap<String, NodeDebugMeta>> {
        if let Some(idx) = self.node_index.get() {
            return idx;
        }
        if let Some(lease) = self.active_lease() {
            return self.node_index.get_or_init(|| {
                active_node_index()
                    .unwrap_or_else(|| Arc::new(build_node_debug_index(&lease.active_hub)))
            });
        }
        EMPTY_NODE_INDEX.get_or_init(|| Arc::new(HashMap::new()))
    }
}

/// Applies live DevTools style overrides, selection/hover highlight ring, and layout-explain
/// outline to any GPUI [`Styled`] element (`Div`, `Stateful<Div>`, `Img`, `Svg`, `Button`, etc.).
pub fn apply_devtools_style<E: Styled>(mut el: E, node_id: &str, hub: &DevToolsHub) -> E {
    if !hub.has_visual_state() {
        return el;
    }
    apply_devtools_style_refinement(
        el.style(),
        hub.style_override(node_id),
        hub.is_highlighted(node_id),
        hub.layout_explain(),
    );
    el
}

/// Zero-cost dormant-path style override hook keyed by compact binary `uid: u32`.
#[inline(always)]
pub fn apply_devtools_style_uid<E: Styled>(
    mut el: E,
    uid: u32,
    active: bool,
    hub: &DevToolsHub,
) -> E {
    if !active || !hub.has_visual_state() || uid == 0 {
        return el;
    }
    apply_devtools_style_refinement(
        el.style(),
        hub.style_override_by_uid(uid),
        hub.is_highlighted_uid(uid),
        hub.layout_explain(),
    );
    el
}

/// Zero-cost dormant-path **in-place** style override hook keyed by compact binary `uid: u32`.
///
/// Takes `el: &mut E` (8-byte pointer) instead of moving `E` by value, avoiding both inherent
/// `.style(...)` method shadowing (e.g. `gpui_component::text::TextView::style`) and multi-KiB
/// Debug stack temporaries on large `Styled` elements.
#[inline(always)]
pub fn apply_devtools_style_uid_in_place<E: Styled>(
    el: &mut E,
    uid: u32,
    active: bool,
    hub: &DevToolsHub,
) {
    if !active || !hub.has_visual_state() || uid == 0 {
        return;
    }
    apply_devtools_style_refinement(
        el.style(),
        hub.style_override_by_uid(uid),
        hub.is_highlighted_uid(uid),
        hub.layout_explain(),
    );
}

/// Mutates a GPUI [`gpui::StyleRefinement`] in place with live DevTools overrides,
/// selection/hover highlight ring, and layout-explain outline.
///
/// Non-generic and `#[inline(never)]` so huge `Styled` elements never pay 13+ by-value `E`
/// moves in Debug builds (`apply_devtools_style::<TextView>` drops from ~249 KiB to < 1 KiB).
#[inline(never)]
pub fn apply_devtools_style_refinement(
    style: &mut gpui::StyleRefinement,
    ov: Option<draki_devtools::StyleOverride>,
    highlighted: bool,
    layout_explain: bool,
) {
    if let Some(ov) = ov {
        if let Some(hex) = ov.bg.as_deref()
            && let Some((r, g, b, a)) = parse_hex_rgba(hex)
        {
            style.background = Some(gpui::Fill::Color(rgba_f32(r, g, b, a).into()));
        }
        if let Some(hex) = ov.color.as_deref()
            && let Some((r, g, b, a)) = parse_hex_rgba(hex)
        {
            style.text.color = Some(rgba_f32(r, g, b, a));
        }
        if let Some(hex) = ov.border_color.as_deref()
            && let Some((r, g, b, a)) = parse_hex_rgba(hex)
        {
            style.border_color = Some(rgba_f32(r, g, b, a));
            if ov.border_width.is_none() && style.border_widths.top.is_none() {
                let w: gpui::AbsoluteLength = px(1.0).into();
                style.border_widths.top = Some(w);
                style.border_widths.right = Some(w);
                style.border_widths.bottom = Some(w);
                style.border_widths.left = Some(w);
            }
        }
        if let Some(w) = ov.border_width {
            let w: gpui::AbsoluteLength = px(w).into();
            style.border_widths.top = Some(w);
            style.border_widths.right = Some(w);
            style.border_widths.bottom = Some(w);
            style.border_widths.left = Some(w);
        }
        if let Some(p) = ov.padding {
            let p: gpui::DefiniteLength = px(p).into();
            style.padding.top = Some(p);
            style.padding.right = Some(p);
            style.padding.bottom = Some(p);
            style.padding.left = Some(p);
        }
        if let Some(r) = ov.radius {
            let r: gpui::AbsoluteLength = px(r).into();
            style.corner_radii.top_left = Some(r);
            style.corner_radii.top_right = Some(r);
            style.corner_radii.bottom_right = Some(r);
            style.corner_radii.bottom_left = Some(r);
        }
        if let Some(op) = ov.opacity {
            let op = if op.is_finite() {
                op.clamp(0.0, 1.0)
            } else {
                0.0
            };
            style.opacity = Some(op);
        }
        if ov.hidden == Some(true) {
            style.visibility = Some(gpui::Visibility::Hidden);
        }
    }

    if highlighted {
        let (r, g, b) = HIGHLIGHT_BORDER_RGB;
        let w: gpui::AbsoluteLength = px(HIGHLIGHT_BORDER_WIDTH).into();
        style.border_widths.top = Some(w);
        style.border_widths.right = Some(w);
        style.border_widths.bottom = Some(w);
        style.border_widths.left = Some(w);
        style.border_color = Some(rgb_u8(r, g, b));
    } else if layout_explain {
        let (r, g, b) = HIGHLIGHT_BORDER_RGB;
        let w: gpui::AbsoluteLength = px(1.0).into();
        style.border_widths.top = Some(w);
        style.border_widths.right = Some(w);
        style.border_widths.bottom = Some(w);
        style.border_widths.left = Some(w);
        style.border_color = Some(rgba_f32(r, g, b, LAYOUT_EXPLAIN_ALPHA));
    }
}

/// Applies DevTools style overrides and highlight borders directly to a plain GPUI [`Div`].
#[inline]
pub fn apply_node_devtools_style(div: Div, node_id: &str, hub: &DevToolsHub) -> Div {
    apply_devtools_style(div, node_id, hub)
}

/// Applies DevTools style overrides and highlight borders directly to a [`Stateful<Div>`].
#[inline]
pub fn apply_stateful_devtools_style(
    div: Stateful<Div>,
    node_id: &str,
    hub: &DevToolsHub,
) -> Stateful<Div> {
    apply_devtools_style(div, node_id, hub)
}

/// Wraps a GPUI root element to atomically begin and commit per-frame live node bounds into `hub`.
pub fn wrap_frame_bounds_scope(child: AnyElement, hub: Arc<DevToolsHub>) -> AnyElement {
    wrap_frame_bounds_scope_for_window(child, hub, "")
}

/// Same as [`wrap_frame_bounds_scope`], isolating the frame under `window_label`.
pub fn wrap_frame_bounds_scope_for_window(
    child: AnyElement,
    hub: Arc<DevToolsHub>,
    window_label: impl Into<String>,
) -> AnyElement {
    FrameBoundsScopeElement {
        child: Some(child),
        hub,
        window_label: window_label.into(),
    }
    .into_any_element()
}

/// Zero-cost dormant-path element tracker for generated GPUI views.
///
/// When `active` is `false`, returns `child` untouched without evaluating `loop_key`/`text`
/// closures, cloning `Arc<DevToolsHub>`, locking any global registry, or allocating a wrapper.
#[inline(always)]
pub fn track_node_if_active(
    active: bool,
    child: AnyElement,
    spec: TrackedNodeSpec,
    loop_key: impl FnOnce() -> Option<String>,
    text: impl FnOnce() -> Option<String>,
    hub: &DevToolsHub,
) -> AnyElement {
    if !active {
        return child;
    }
    track_node_slow(child, spec, loop_key(), text(), hub)
}

#[cold]
#[inline(never)]
fn track_node_slow(
    child: AnyElement,
    spec: TrackedNodeSpec,
    loop_key: Option<String>,
    text: Option<String>,
    hub: &DevToolsHub,
) -> AnyElement {
    let Some(arc_hub) = hub.upgrade_arc() else {
        return child;
    };
    TrackedBoundsElement {
        child: Some(child),
        uid: spec.uid,
        loop_key: loop_key.map(CompactLoopKey::from),
        node_id: None,
        test_id: spec.test_id,
        tag: Some(spec.tag),
        text,
        clip_children: spec.clip_children,
        hub: arc_hub,
    }
    .into_any_element()
}

/// Wraps an emitted GPUI element with transparent per-frame bounding-box + optional rendered-text
/// reporting to the active [`DevToolsHub`], preserving the child's exact `LayoutId` and hit-testing.
pub fn track_node_bounds(
    child: AnyElement,
    node_id: &'static str,
    test_id: Option<&'static str>,
    tag: &'static str,
    text: Option<String>,
) -> AnyElement {
    let Some(hub) = active_hub() else {
        return child;
    };
    track_node_bounds_with_hub(child, node_id, test_id, tag, text, hub)
}

/// Same as [`track_node_bounds`] with an explicit [`DevToolsHub`] handle (useful in unit tests).
pub fn track_node_bounds_with_hub(
    child: AnyElement,
    node_id: &'static str,
    test_id: Option<&'static str>,
    tag: &'static str,
    text: Option<String>,
    hub: Arc<DevToolsHub>,
) -> AnyElement {
    TrackedBoundsElement {
        child: Some(child),
        uid: 0,
        loop_key: None,
        node_id: Some(node_id),
        test_id,
        tag: Some(tag),
        text,
        clip_children: false,
        hub,
    }
    .into_any_element()
}

struct FrameBoundsScopeElement {
    child: Option<AnyElement>,
    hub: Arc<DevToolsHub>,
    window_label: String,
}

impl Element for FrameBoundsScopeElement {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(mut child) = self.child.take() {
            let layout_id = child.request_layout(window, cx);
            (layout_id, Some(child))
        } else {
            let mut fallback = gpui::Empty.into_any_element();
            let layout_id = fallback.request_layout(window, cx);
            (layout_id, None)
        }
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(child) = child.as_mut() {
            child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(child) = child.as_mut() else {
            return;
        };
        let paint_start = self.hub.is_active().then(web_time::Instant::now);
        self.hub.begin_frame_nodes_for(
            &self.window_label,
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        );
        child.paint(window, cx);
        self.hub.commit_frame_nodes_for(&self.window_label);
        if let Some(started) = paint_start {
            let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            self.hub.record_frame_duration_us(elapsed_us);
        }
    }
}

struct TrackedBoundsElement {
    child: Option<AnyElement>,
    uid: u32,
    loop_key: Option<CompactLoopKey>,
    node_id: Option<&'static str>,
    test_id: Option<&'static str>,
    tag: Option<&'static str>,
    text: Option<String>,
    clip_children: bool,
    hub: Arc<DevToolsHub>,
}

impl Element for TrackedBoundsElement {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(mut child) = self.child.take() {
            let layout_id = child.request_layout(window, cx);
            (layout_id, Some(child))
        } else {
            let mut fallback = gpui::Empty.into_any_element();
            let layout_id = fallback.request_layout(window, cx);
            (layout_id, None)
        }
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(child) = child.as_mut() {
            child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(child) = child.as_mut() else {
            return;
        };
        let _node_guard = self.hub.push_staged_node(StagedNodeBounds {
            uid: self.uid,
            loop_key: self.loop_key.clone(),
            parent_idx: None,
            node_id: self.node_id.map(Cow::Borrowed),
            test_id: self.test_id.map(Cow::Borrowed),
            tag: self.tag.map(Cow::Borrowed),
            text: self.text.take().map(Cow::Owned),
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            clip_children: self.clip_children,
        });
        child.paint(window, cx);
    }
}

/// Translated action dispatched by a generated GPUI `App` in response to a [`DevToolsCommand`].
#[derive(Debug, Clone, PartialEq)]
pub enum GpuiDevToolsAction {
    Router(RouterMessage),
    Theme(ThemeMessage),
    Input(DevToolsInputEvent),
    FocusWindow,
    CloseWindow,
    FocusInput(String),
    ClickNode {
        test_id: String,
        button: PointerButton,
    },
    TypeInto {
        test_id: String,
        text: String,
        clear: bool,
    },
    Refresh,
}

/// Maps a wire [`DevToolsCommand`] into a GPUI runtime action.
pub fn map_command(cmd: DevToolsCommand) -> GpuiDevToolsAction {
    match cmd {
        DevToolsCommand::RouterPush { url } => {
            GpuiDevToolsAction::Router(RouterMessage::Push(Location::parse(&url)))
        }
        DevToolsCommand::RouterReplace { url } => {
            GpuiDevToolsAction::Router(RouterMessage::Replace(Location::parse(&url)))
        }
        DevToolsCommand::RouterBack => GpuiDevToolsAction::Router(RouterMessage::Back),
        DevToolsCommand::RouterForward => GpuiDevToolsAction::Router(RouterMessage::Forward),
        DevToolsCommand::RouterJump { index } => {
            GpuiDevToolsAction::Router(RouterMessage::Jump(index))
        }
        DevToolsCommand::ThemeSet { mode } => match mode.trim().to_ascii_lowercase().as_str() {
            "light" => GpuiDevToolsAction::Theme(ThemeMessage::SetLight),
            "dark" => GpuiDevToolsAction::Theme(ThemeMessage::SetDark),
            "system" => GpuiDevToolsAction::Theme(ThemeMessage::SetSystem),
            "toggle" => GpuiDevToolsAction::Theme(ThemeMessage::Toggle),
            _ => GpuiDevToolsAction::Refresh,
        },
        DevToolsCommand::InjectInput { event, .. } => GpuiDevToolsAction::Input(event),
        DevToolsCommand::FocusWindow { .. } => GpuiDevToolsAction::FocusWindow,
        DevToolsCommand::CloseWindow { .. } => GpuiDevToolsAction::CloseWindow,
        DevToolsCommand::FocusInput { id, .. } => GpuiDevToolsAction::FocusInput(id),
        DevToolsCommand::ClickNode {
            test_id, button, ..
        } => GpuiDevToolsAction::ClickNode {
            test_id,
            button: parse_pointer_button(button.as_deref()),
        },
        DevToolsCommand::TypeInto {
            test_id,
            text,
            clear,
            ..
        } => GpuiDevToolsAction::TypeInto {
            test_id,
            text,
            clear: clear.unwrap_or(true),
        },
        DevToolsCommand::SetStyleOverride { .. }
        | DevToolsCommand::ClearStyleOverride { .. }
        | DevToolsCommand::SelectElement { .. }
        | DevToolsCommand::HoverElement { .. }
        | DevToolsCommand::ToggleLayoutExplain { .. }
        | DevToolsCommand::ClearLogs
        | DevToolsCommand::AnimSetPaused { .. }
        | DevToolsCommand::AnimSetTimeScale { .. }
        | DevToolsCommand::AnimSetScrub { .. }
        | DevToolsCommand::AnimReplay
        | DevToolsCommand::AnimReset
        | DevToolsCommand::ChartSetOverride { .. }
        | DevToolsCommand::ChartClearOverride { .. }
        | DevToolsCommand::RecordStart { .. }
        | DevToolsCommand::RecordStop
        | DevToolsCommand::RecordClear
        | DevToolsCommand::RecordToggleOverlay { .. }
        | DevToolsCommand::RecordExport { .. } => GpuiDevToolsAction::Refresh,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_devtools::{LiveNodeBounds, LiveNodesSnapshot, StyleOverride};
    use gpui::{AbsoluteLength, DefiniteLength, InteractiveElement as _, Rgba, Visibility, div};

    static GLOBAL_SLOT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct ActiveHubGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    fn clear_all_shared_slots() {
        clear_active_hub();
        *SHARED_HTTP_HUB.lock().unwrap_or_else(|e| e.into_inner()) = Weak::new();
        *SHARED_CAPTURER.lock().unwrap_or_else(|e| e.into_inner()) = Weak::new();
        *SHARED_LEASE.lock().unwrap_or_else(|e| e.into_inner()) = Weak::new();
        DORMANT_LEASE_COUNT.store(0, Ordering::Release);
        DORMANT_BUILD_ID.store(0, Ordering::Release);
        HAS_MATERIALIZED_LEASE.store(false, Ordering::Release);
    }

    impl ActiveHubGuard {
        fn acquire() -> Self {
            let guard = GLOBAL_SLOT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            clear_all_shared_slots();
            Self(guard)
        }
    }

    impl Drop for ActiveHubGuard {
        fn drop(&mut self) {
            clear_all_shared_slots();
        }
    }

    fn assert_rgba_eq(actual: Rgba, r: u8, g: u8, b: u8, a: f32) {
        assert!((actual.r - f32::from(r) / 255.0).abs() < 0.01);
        assert!((actual.g - f32::from(g) / 255.0).abs() < 0.01);
        assert!((actual.b - f32::from(b) / 255.0).abs() < 0.01);
        assert!((actual.a - a).abs() < 0.01);
    }

    const SAMPLE_MANIFEST: &str = r#"{
        "version": 1,
        "engine": "gpui",
        "routes": [
            { "variant": "Home", "pattern": "/", "params": [], "source": "app/page.tsx", "layoutIds": ["Root"], "slots": [] },
            { "variant": "DocsSlug", "pattern": "/docs/[slug]", "params": ["slug"], "source": "app/docs/[slug]/page.tsx", "layoutIds": ["Root"], "slots": [] }
        ],
        "elements": [
            {
                "id": "page:Home#0",
                "scope": "page:Home",
                "tag": "Container",
                "componentStack": ["HomePage"],
                "source": { "file": "app/page.tsx", "absFile": "/repo/app/page.tsx", "line": 10, "col": 4 },
                "className": "w-full h-full p-6",
                "children": [
                    {
                        "id": "page:Home#1",
                        "scope": "page:Home",
                        "tag": "Button",
                        "componentStack": ["HomePage", "GlassSidebar", "KitButton"],
                        "source": { "file": "app/page.tsx", "line": 22, "col": 8 },
                        "className": "px-4 py-2 rounded-lg bg-blue-600",
                        "children": []
                    }
                ]
            }
        ]
    }"#;

    #[test]
    fn parses_manifest_node_index_and_resolves_nested_and_loop_ids() {
        let manifest: serde_json::Value =
            serde_json::from_str(SAMPLE_MANIFEST).expect("valid sample manifest");
        let index = parse_node_debug_index(&manifest);
        assert_eq!(index.len(), 2);

        let root = index.get("page:Home#0").expect("root meta");
        assert_eq!(root.tag, "Container");
        assert_eq!(root.source_display().as_deref(), Some("app/page.tsx:10:4"));
        assert_eq!(
            root.source_href().as_deref(),
            Some("file:///repo/app/page.tsx:10")
        );

        let btn = index.get("page:Home#1").expect("btn meta");
        assert_eq!(
            btn.component_stack_display(),
            "HomePage > GlassSidebar > KitButton"
        );
        assert_eq!(
            btn.class_name.as_deref(),
            Some("px-4 py-2 rounded-lg bg-blue-600")
        );

        // Loop suffixes normalize back to canonical node IDs.
        assert_eq!(normalize_debug_node_id("page:Home#1[0]"), "page:Home#1");
        assert_eq!(normalize_debug_node_id("page:Home#1[2,3]"), "page:Home#1");
        assert_eq!(normalize_debug_node_id("page:Home#1-4"), "page:Home#1");
        assert_eq!(normalize_debug_node_id("page:Home#1_0_1"), "page:Home#1");

        // Dot-separated GPUI GlobalElementId path resolves innermost matching Draki node.
        let resolved = resolve_node_meta_from_id_path(
            "view-1.page:Home#0.page:Home#1-3.internal-label",
            &index,
        )
        .expect("resolved inner button");
        assert_eq!(resolved.id, "page:Home#1");

        // Falls back to ancestor when leaf is not a Draki node.
        let fallback = resolve_node_meta_from_id_path("view-1.page:Home#0.anonymous", &index)
            .expect("resolved ancestor container");
        assert_eq!(fallback.id, "page:Home#0");

        // Routes extraction + navigable URL substitution for dynamic params.
        let routes = extract_manifest_routes(&manifest);
        assert_eq!(routes.len(), 2);
        assert_eq!(routes[0].navigable_url(), "/");
        assert_eq!(routes[1].navigable_url(), "/docs/default");
    }

    #[test]
    fn gpui_devtools_starts_on_ipc_endpoint_and_registers_active_hub() {
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let _guard = ActiveHubGuard::acquire();
        assert!(active_hub().is_none());

        let ep = draki_devtools::default_ipc_endpoint("gpui-unit");
        let dt = GpuiDevTools::start_on_endpoint(
            &ep,
            CapabilityMode::Control,
            "GPUI Studio",
            SAMPLE_MANIFEST,
        )
        .expect("start devtools session");
        assert!(dt.session().is_some());
        assert_eq!(dt.endpoint(), Some(ep.as_str()));
        assert_eq!(dt.hub().snapshot().engine, "gpui");
        assert_eq!(
            dt.node_meta("page:Home#1").map(|m| m.tag.as_str()),
            Some("Button")
        );
        assert_eq!(
            dt.node_meta("page:Home#1[7]").map(|m| m.tag.as_str()),
            Some("Button")
        );

        let global_hub = active_hub().expect("active hub registered");
        assert!(Arc::ptr_eq(&global_hub, dt.hub()));
        let global_index = active_node_index().expect("active node index registered");
        assert!(global_index.contains_key("page:Home#0"));

        // Dropping the owning GpuiDevTools clears ACTIVE_DEVTOOLS when it is still the active hub.
        drop(global_hub);
        drop(dt);
        assert!(active_hub().is_none());
        assert!(active_node_index().is_none());

        // Dropping a superseded GpuiDevTools leaves the newer registered hub intact.
        let ep_old = draki_devtools::default_ipc_endpoint("gpui-old");
        let dt_old = GpuiDevTools::start_on_endpoint(
            &ep_old,
            CapabilityMode::Control,
            "Old Studio",
            SAMPLE_MANIFEST,
        )
        .expect("start old devtools session");
        let standalone = DevToolsHub::new("gpui", "Standalone", SAMPLE_MANIFEST);
        register_active_hub(Arc::clone(&standalone));
        drop(dt_old);
        assert!(Arc::ptr_eq(
            &active_hub().expect("standalone hub"),
            &standalone
        ));
        assert_eq!(
            active_node_index()
                .expect("standalone index")
                .get("page:Home#0")
                .map(|m| m.tag.as_str()),
            Some("Container")
        );
    }

    #[test]
    fn map_command_translates_router_theme_and_refresh_commands() {
        assert_eq!(
            map_command(DevToolsCommand::RouterPush {
                url: "/docs/intro?tab=api#top".into()
            }),
            GpuiDevToolsAction::Router(RouterMessage::Push(Location::parse(
                "/docs/intro?tab=api#top"
            )))
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterReplace {
                url: "/settings".into()
            }),
            GpuiDevToolsAction::Router(RouterMessage::Replace(Location::parse("/settings")))
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterBack),
            GpuiDevToolsAction::Router(RouterMessage::Back)
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterForward),
            GpuiDevToolsAction::Router(RouterMessage::Forward)
        );
        assert_eq!(
            map_command(DevToolsCommand::RouterJump { index: 3 }),
            GpuiDevToolsAction::Router(RouterMessage::Jump(3))
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "Light".into()
            }),
            GpuiDevToolsAction::Theme(ThemeMessage::SetLight)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "dark".into()
            }),
            GpuiDevToolsAction::Theme(ThemeMessage::SetDark)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "system".into()
            }),
            GpuiDevToolsAction::Theme(ThemeMessage::SetSystem)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "toggle".into()
            }),
            GpuiDevToolsAction::Theme(ThemeMessage::Toggle)
        );
        assert_eq!(
            map_command(DevToolsCommand::ThemeSet {
                mode: "unknown".into()
            }),
            GpuiDevToolsAction::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::AnimReplay),
            GpuiDevToolsAction::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::ToggleLayoutExplain { enabled: true }),
            GpuiDevToolsAction::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordStart {
                fps: Some(30),
                show_overlay: Some(true),
            }),
            GpuiDevToolsAction::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordStop),
            GpuiDevToolsAction::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordClear),
            GpuiDevToolsAction::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordToggleOverlay { enabled: false }),
            GpuiDevToolsAction::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::RecordExport {
                format: "mp4".into(),
                path: None,
                draw_cursor: Some(true),
            }),
            GpuiDevToolsAction::Refresh
        );
        assert_eq!(
            map_command(DevToolsCommand::FocusWindow {
                label: "settings".into(),
            }),
            GpuiDevToolsAction::FocusWindow
        );
        assert_eq!(
            map_command(DevToolsCommand::CloseWindow {
                label: "settings".into(),
            }),
            GpuiDevToolsAction::CloseWindow
        );
        assert_eq!(
            map_command(DevToolsCommand::FocusInput {
                id: "email".into(),
                window_label: None,
            }),
            GpuiDevToolsAction::FocusInput("email".into())
        );
        assert_eq!(
            map_command(DevToolsCommand::ClickNode {
                test_id: "save-btn".into(),
                button: Some("right".into()),
                window_label: None,
            }),
            GpuiDevToolsAction::ClickNode {
                test_id: "save-btn".into(),
                button: PointerButton::Right,
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::ClickNode {
                test_id: "save-btn".into(),
                button: None,
                window_label: None,
            }),
            GpuiDevToolsAction::ClickNode {
                test_id: "save-btn".into(),
                button: PointerButton::Left,
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::TypeInto {
                test_id: "search".into(),
                text: "简体中文".into(),
                clear: None,
                window_label: None,
            }),
            GpuiDevToolsAction::TypeInto {
                test_id: "search".into(),
                text: "简体中文".into(),
                clear: true,
            }
        );
        assert_eq!(
            map_command(DevToolsCommand::TypeInto {
                test_id: "search".into(),
                text: " append".into(),
                clear: Some(false),
                window_label: None,
            }),
            GpuiDevToolsAction::TypeInto {
                test_id: "search".into(),
                text: " append".into(),
                clear: false,
            }
        );
    }

    #[test]
    fn apply_devtools_style_applies_overrides_highlight_and_layout_explain_to_div_and_stateful() {
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let hub = DevToolsHub::new("gpui", "Style Test", SAMPLE_MANIFEST);
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#1".into(),
            patch: StyleOverride {
                bg: Some("#112233".into()),
                color: Some("#abcdef".into()),
                border_color: Some("#ff00aa".into()),
                border_width: Some(3.0),
                padding: Some(12.0),
                radius: Some(8.0),
                opacity: Some(0.65),
                hidden: Some(true),
            },
        });

        let mut styled_div = apply_node_devtools_style(div(), "page:Home#1", &hub);
        let st = styled_div.style();
        let bg = Rgba::from(
            st.background
                .as_ref()
                .and_then(|fill| fill.color())
                .and_then(|color| color.as_solid())
                .expect("solid bg override"),
        );
        assert_rgba_eq(bg, 0x11, 0x22, 0x33, 1.0);
        let tc = Rgba::from(st.text.color.expect("text color override"));
        assert_rgba_eq(tc, 0xab, 0xcd, 0xef, 1.0);
        let bc = Rgba::from(st.border_color.expect("border color override"));
        assert_rgba_eq(bc, 0xff, 0x00, 0xaa, 1.0);
        assert_eq!(st.opacity, Some(0.65));
        assert_eq!(st.visibility, Some(Visibility::Hidden));
        assert_eq!(
            st.padding.top,
            Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(px(12.0))))
        );
        assert_eq!(
            st.corner_radii.top_left,
            Some(AbsoluteLength::Pixels(px(8.0)))
        );
        assert_eq!(st.border_widths.top, Some(AbsoluteLength::Pixels(px(3.0))));

        // Highlight overrides border with crisp 2px #38bdf8 on Stateful<Div>.
        hub.apply_command(DevToolsCommand::SelectElement {
            node_id: Some("page:Home#1".into()),
        });
        let mut highlighted =
            apply_stateful_devtools_style(div().id("page:Home#1"), "page:Home#1", &hub);
        let hst = highlighted.style();
        assert_eq!(hst.border_widths.top, Some(AbsoluteLength::Pixels(px(2.0))));
        let bc = Rgba::from(hst.border_color.expect("highlight border color"));
        assert!((bc.r - 56.0 / 255.0).abs() < 0.01);
        assert!((bc.g - 189.0 / 255.0).abs() < 0.01);
        assert!((bc.b - 248.0 / 255.0).abs() < 0.01);

        // Layout explain adds 1px translucent cyan outline to non-highlighted elements.
        hub.apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: true });
        let mut explained = apply_devtools_style(div(), "page:Home#0", &hub);
        let est = explained.style();
        assert_eq!(est.border_widths.top, Some(AbsoluteLength::Pixels(px(1.0))));
        let ebc = Rgba::from(est.border_color.expect("layout explain border color"));
        assert!((ebc.a - LAYOUT_EXPLAIN_ALPHA).abs() < 0.01);
    }

    #[test]
    fn multi_window_active_hub_stack_restores_primary_on_secondary_drop() {
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let _guard = ActiveHubGuard::acquire();
        let secondary_manifest = r#"{
            "elements": [{
                "id": "page:Secondary#0",
                "tag": "Column",
                "children": []
            }]
        }"#;
        let ep_primary = draki_devtools::default_ipc_endpoint("gpui-mw-primary");
        let primary = GpuiDevTools::start_on_endpoint(
            &ep_primary,
            CapabilityMode::Control,
            "Primary Window",
            SAMPLE_MANIFEST,
        )
        .expect("start primary devtools");
        assert!(
            active_hub().is_some_and(|h| Arc::ptr_eq(&h, primary.hub())),
            "primary hub should be active"
        );
        assert!(
            active_node_index().is_some_and(
                |idx| idx.contains_key("page:Home#0") && !idx.contains_key("page:Secondary#0")
            ),
            "primary manifest index should be active"
        );
        {
            let ep_secondary = draki_devtools::default_ipc_endpoint("gpui-mw-secondary");
            let secondary = GpuiDevTools::start_on_endpoint(
                &ep_secondary,
                CapabilityMode::Control,
                "Secondary Window",
                secondary_manifest,
            )
            .expect("start secondary devtools");
            assert!(
                active_hub().is_some_and(|h| Arc::ptr_eq(&h, secondary.hub())),
                "secondary hub should become top of stack"
            );
            assert!(
                active_node_index()
                    .is_some_and(|idx| idx.contains_key("page:Secondary#0")
                        && !idx.contains_key("page:Home#0")),
                "secondary manifest index should shadow primary while open"
            );
        }
        assert!(
            active_hub().is_some_and(|h| Arc::ptr_eq(&h, primary.hub())),
            "primary hub should remain active after secondary drops"
        );
        assert!(
            active_node_index().is_some_and(
                |idx| idx.contains_key("page:Home#0") && !idx.contains_key("page:Secondary#0")
            ),
            "primary manifest index should be restored after secondary drops"
        );
        drop(primary);
        assert!(active_hub().is_none());
        assert!(active_node_index().is_none());
    }

    fn routed_node(node_id: &str, test_id: &str) -> LiveNodeBounds {
        LiveNodeBounds {
            uid: 0,
            loop_key: None,
            parent_idx: None,
            node_id: node_id.to_string(),
            test_id: Some(test_id.to_string()),
            tag: Some("Button".to_string()),
            text: Some(test_id.to_string()),
            window_label: String::new(),
            x: 8.0,
            y: 8.0,
            width: 40.0,
            height: 16.0,
            clip_children: false,
        }
    }

    #[test]
    fn shared_http_hub_merges_window_nodes_and_routes_input_by_label() {
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let _guard = ActiveHubGuard::acquire();
        let ep = draki_devtools::default_ipc_endpoint("gpui-shared");
        let primary = GpuiDevTools::start_on_endpoint(
            &ep,
            CapabilityMode::Control,
            "Primary",
            SAMPLE_MANIFEST,
        )
        .expect("start primary devtools");
        let hub = shared_http_hub().expect("primary http hub");
        assert!(Arc::ptr_eq(&hub, primary.hub()));

        hub.begin_frame_nodes_for("main", 640.0, 480.0);
        hub.record_node_bounds(routed_node("page:Home#1", "main-btn"));
        hub.commit_frame_nodes_for("main");
        hub.begin_frame_nodes_for("settings", 320.0, 240.0);
        hub.record_node_bounds(routed_node("page:Settings#1", "settings-btn"));
        hub.commit_frame_nodes_for("settings");

        let body = serde_json::to_string(&hub.live_nodes()).expect("api nodes json");
        let parsed: LiveNodesSnapshot = serde_json::from_str(&body).expect("parse api nodes");
        let ids: Vec<_> = parsed
            .nodes
            .iter()
            .filter_map(|node| node.test_id.as_deref())
            .collect();
        assert_eq!(ids, vec!["main-btn", "settings-btn"]);

        clear_shared_window_nodes("settings");
        let remaining = shared_http_hub().expect("hub").live_nodes();
        assert_eq!(remaining.nodes.len(), 1);
        assert_eq!(remaining.nodes[0].test_id.as_deref(), Some("main-btn"));

        hub.set_focused_window_label("settings");
        assert_eq!(hub.resolve_input_window(Some("main"), None), "main");
        assert_eq!(hub.resolve_input_window(None, Some("main-btn")), "main");
        assert_eq!(hub.resolve_input_window(None, None), "settings");

        hub.apply_command(DevToolsCommand::InjectInput {
            event: DevToolsInputEvent::MouseMove { x: 1.0, y: 2.0 },
            window_label: Some("settings".to_string()),
            test_id: None,
        });
        hub.apply_command(DevToolsCommand::InjectInput {
            event: DevToolsInputEvent::KeyDown {
                key: "Enter".to_string(),
                modifiers: Vec::new(),
                text: None,
            },
            window_label: None,
            test_id: Some("main-btn".to_string()),
        });
        let settings = hub.drain_commands_for_window("settings");
        assert_eq!(settings.len(), 1);
        assert!(matches!(
            &settings[0],
            DevToolsCommand::InjectInput {
                window_label: Some(label),
                ..
            } if label == "settings"
        ));
        let main = hub.drain_commands_for_window("main");
        assert_eq!(main.len(), 1);
        assert!(matches!(
            &main[0],
            DevToolsCommand::InjectInput {
                test_id: Some(test_id),
                ..
            } if test_id == "main-btn"
        ));
    }

    #[test]
    fn attach_shared_shares_hub_and_capturer_and_dropping_secondary_keeps_primary_active() {
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let _guard = ActiveHubGuard::acquire();
        let ep = draki_devtools::default_ipc_endpoint("gpui-attach");
        let primary = GpuiDevTools::start_on_endpoint(
            &ep,
            CapabilityMode::Control,
            "Primary Studio",
            SAMPLE_MANIFEST,
        )
        .expect("primary devtools");
        assert!(global_hub().is_some_and(|h| Arc::ptr_eq(&h, primary.hub())));

        {
            let secondary = GpuiDevTools::attach_shared("Settings", SAMPLE_MANIFEST);
            assert!(secondary.session().is_none());
            assert!(Arc::ptr_eq(secondary.hub(), primary.hub()));
            assert!(
                primary.ensure_lease().capturer.get().is_none(),
                "capturer must stay uninitialized until recording or screenshot capture runs"
            );
            assert!(Arc::ptr_eq(
                secondary.ensure_lease().capturer(),
                primary.ensure_lease().capturer()
            ));
        }

        // Dropping secondary must keep primary registered and active.
        assert!(active_hub().is_some_and(|h| Arc::ptr_eq(&h, primary.hub())));
        assert!(global_hub().is_some_and(|h| Arc::ptr_eq(&h, primary.hub())));

        // Closing primary while a secondary window remains open (ExitWhenAllClosed) must keep
        // the shared DevTools IPC server and hub alive until the secondary also drops.
        let surviving_secondary = GpuiDevTools::attach_shared("Inspector", SAMPLE_MANIFEST);
        let shared_endpoint = primary
            .endpoint()
            .expect("primary devtools endpoint")
            .to_string();
        drop(primary);
        assert_eq!(
            surviving_secondary.endpoint(),
            Some(shared_endpoint.as_str())
        );
        assert!(active_hub().is_some_and(|h| Arc::ptr_eq(&h, surviving_secondary.hub())));
        drop(surviving_secondary);
        assert!(active_hub().is_none());
    }

    #[test]
    fn gpui_compact_uid_ids_dormant_tracking_and_codemap_inspector_resolution() {
        use draki_devtools::{CodeMap, StyleOverride};
        use std::sync::atomic::{AtomicBool, Ordering};

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        assert_eq!(decode_debug_element_uid(&debug_element_id(42)), Some(42));
        assert_eq!(
            decode_debug_element_uid(&debug_loop_element_id(42, 7)),
            Some(42)
        );
        assert_eq!(decode_debug_element_uid(&debug_element_id(0)), None);
        assert_eq!(decode_debug_element_uid(&debug_loop_element_id(0, 7)), None);
        assert_eq!(decode_debug_element_uid(&ElementId::Integer(42)), None);
        assert_eq!(
            decode_debug_element_uid(&ElementId::Name("uid:19[row-1]".into())),
            Some(19)
        );
        assert_eq!(
            decode_debug_element_uid(&ElementId::NamedInteger("uid:9".into(), 2)),
            Some(9)
        );

        let build_id = 0x5566_7788_99aa_bbcc_u64;
        let hub = DevToolsHub::with_build_id("gpui", "Dormant GPUI", build_id);
        assert!(!hub.is_active());

        // Dormant fast path must skip closure evaluation and wrapper allocation.
        let loop_ran = AtomicBool::new(false);
        let text_ran = AtomicBool::new(false);
        let _el = track_node_if_active(
            hub.is_active(),
            div().into_any_element(),
            TrackedNodeSpec {
                uid: 7,
                test_id: Some("idle-btn"),
                tag: "Button",
                clip_children: false,
            },
            || {
                loop_ran.store(true, Ordering::SeqCst);
                Some("0".into())
            },
            || {
                text_ran.store(true, Ordering::SeqCst);
                Some("Idle".into())
            },
            &hub,
        );
        assert!(!loop_ran.load(Ordering::SeqCst));
        assert!(!text_ran.load(Ordering::SeqCst));

        // CodeMap attachment populates Inspector node index, routes, and uid style overrides.
        let cm = CodeMap::from_json_str(
            &serde_json::json!({
                "version": 1,
                "buildId": "5566778899aabbcc",
                "engine": "gpui",
                "routes": [
                    {
                        "variant": "Docs",
                        "pattern": "/docs/[slug]",
                        "params": ["slug"],
                        "source": "app/docs/[slug]/page.tsx",
                        "layoutIds": ["Root"],
                        "slots": []
                    }
                ],
                "nodes": [
                    {
                        "uid": 7,
                        "id": "page:Home#7",
                        "testId": "idle-btn",
                        "scope": "page:Home",
                        "tag": "Button",
                        "componentStack": ["HomePage", "ActionBtn"],
                        "source": { "file": "app/page.tsx", "line": 12, "col": 9 },
                        "className": "px-4",
                        "clipChildren": false,
                        "props": {},
                        "hasDark": false,
                        "hasHover": false,
                        "dataAttrs": []
                    }
                ]
            })
            .to_string(),
        )
        .expect("parse codemap");
        hub.attach_codemap(cm).expect("attach codemap");

        let idx = build_node_debug_index(&hub);
        assert_eq!(
            lookup_element_id(&debug_element_id(7), &idx).map(|m| m.id.as_str()),
            Some("page:Home#7")
        );
        assert_eq!(
            lookup_element_id(&debug_loop_element_id(7, 3), &idx).and_then(|m| m.source_display()),
            Some("app/page.tsx:12:9".to_string())
        );

        let routes = extract_inspector_routes(&hub, &hub.snapshot());
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].navigable_url(), "/docs/default");

        // Active path invokes lazy loop_key and text closures to build TrackedBoundsElement.
        hub.set_inspection_active(true);
        let active_loop_ran = AtomicBool::new(false);
        let active_text_ran = AtomicBool::new(false);
        let _active_el = track_node_if_active(
            hub.is_active(),
            div().into_any_element(),
            TrackedNodeSpec {
                uid: 7,
                test_id: Some("idle-btn"),
                tag: "GpuiInput",
                clip_children: true,
            },
            || {
                active_loop_ran.store(true, Ordering::SeqCst);
                Some("row-0".into())
            },
            || {
                active_text_ran.store(true, Ordering::SeqCst);
                Some("Active".into())
            },
            &hub,
        );
        assert!(active_loop_ran.load(Ordering::SeqCst));
        assert!(active_text_ran.load(Ordering::SeqCst));
        hub.set_inspection_active(false);

        // Style override set via readable node ID resolves via compact uid fast path.
        hub.apply_command(DevToolsCommand::SetStyleOverride {
            node_id: "page:Home#7".into(),
            patch: StyleOverride {
                bg: Some("#10b981".into()),
                ..Default::default()
            },
        });
        assert!(hub.is_active());
        let mut dormant_styled = apply_devtools_style_uid(div(), 7, false, &hub);
        assert!(dormant_styled.style().background.is_none());
        let mut zero_uid_styled = apply_devtools_style_uid(div(), 0, true, &hub);
        assert!(zero_uid_styled.style().background.is_none());
        let mut active_styled = apply_devtools_style_uid(div(), 7, true, &hub);
        let bg = Rgba::from(
            active_styled
                .style()
                .background
                .as_ref()
                .and_then(|fill| fill.color())
                .and_then(|color| color.as_solid())
                .expect("solid bg override via uid"),
        );
        assert_rgba_eq(bg, 0x10, 0xb9, 0x81, 1.0);
    }

    #[test]
    fn dormant_gpui_devtools_skips_polling_and_capturer_and_handles_repeated_layout_and_frame_timings()
     {
        use draki_devtools::CodeMapStatus;
        use gpui::{Render, TestAppContext};

        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        let _guard = ActiveHubGuard::acquire();
        assert!(!has_shared_lease());

        // Dormant instance (no IPC server) does not allocate a DevToolsHub, skips codemap I/O,
        // skips capturer init, and does not poll.
        let dt = GpuiDevTools::dormant_with_build_id("Dormant App", 0x9988_7766);
        assert!(has_shared_lease());
        assert!(!dt.is_hub_materialized());
        assert!(!dt.is_server_active());
        assert!(!dt.should_poll());
        assert!(dt.session().is_none());
        assert!(dt.endpoint().is_none());
        assert!(dt.node_meta("page:Home#1").is_none());
        // Idle sync_recorder must NOT materialize DevToolsHub or capturer while dormant.
        dt.sync_recorder("Dormant App");
        assert!(!dt.is_hub_materialized());

        // Accessing hub() lazily materializes the dormant hub while keeping it inactive.
        assert!(!dt.hub().is_active());
        assert!(dt.is_hub_materialized());
        assert!(!dt.should_poll());
        assert!(dt.ensure_lease().capturer.get().is_none());
        assert!(matches!(dt.hub().codemap_status(), CodeMapStatus::None));
        dt.sync_recorder("Dormant App");
        assert!(dt.ensure_lease().capturer.get().is_none());

        // Opening the in-app inspector activates polling; dropping the guard returns to dormant.
        let inspector_guard = dt.hub().register_inspector_active();
        assert!(dt.hub().is_active());
        assert!(dt.should_poll());
        drop(inspector_guard);
        assert!(!dt.hub().is_active());
        assert!(!dt.should_poll());

        // Repeated request_layout on FrameBoundsScopeElement and TrackedBoundsElement must not panic,
        // and painting while active must record frame durations into hub diagnostics.
        struct LayoutSafetyView {
            hub: Arc<DevToolsHub>,
        }
        impl Render for LayoutSafetyView {
            fn render(
                &mut self,
                window: &mut Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                let mut tracked = TrackedBoundsElement {
                    child: Some(div().w(px(40.0)).h(px(20.0)).into_any_element()),
                    uid: 1,
                    loop_key: None,
                    node_id: Some("page:Home#1"),
                    test_id: Some("safe-box"),
                    tag: Some("Container"),
                    text: None,
                    clip_children: false,
                    hub: Arc::clone(&self.hub),
                };
                let (_, tracked_state1) = tracked.request_layout(None, None, window, cx);
                let (_, mut tracked_state2) = tracked.request_layout(None, None, window, cx);
                assert!(tracked_state1.is_some());
                assert!(tracked_state2.is_none());
                tracked.prepaint(
                    None,
                    None,
                    Bounds::default(),
                    &mut tracked_state2,
                    window,
                    cx,
                );
                tracked.paint(
                    None,
                    None,
                    Bounds::default(),
                    &mut tracked_state2,
                    &mut (),
                    window,
                    cx,
                );

                let mut scope = FrameBoundsScopeElement {
                    child: Some(div().w(px(80.0)).h(px(40.0)).into_any_element()),
                    hub: Arc::clone(&self.hub),
                    window_label: "main".to_string(),
                };
                let (_, scope_state1) = scope.request_layout(None, None, window, cx);
                let (_, mut scope_state2) = scope.request_layout(None, None, window, cx);
                assert!(scope_state1.is_some());
                assert!(scope_state2.is_none());
                scope.prepaint(None, None, Bounds::default(), &mut scope_state2, window, cx);
                scope.paint(
                    None,
                    None,
                    Bounds::default(),
                    &mut scope_state2,
                    &mut (),
                    window,
                    cx,
                );

                wrap_frame_bounds_scope_for_window(
                    track_node_bounds_with_hub(
                        div().w(px(100.0)).h(px(50.0)).into_any_element(),
                        "page:Home#2",
                        Some("live-box"),
                        "Container",
                        None,
                        Arc::clone(&self.hub),
                    ),
                    Arc::clone(&self.hub),
                    "main",
                )
            }
        }

        let hub = Arc::clone(dt.hub());
        let mut cx = TestAppContext::single();
        let (_view, visual_cx) = cx.add_window_view(|_w, _cx| LayoutSafetyView {
            hub: Arc::clone(&hub),
        });
        visual_cx.run_until_parked();
        assert_eq!(
            hub.diagnostics_snapshot().frame_count,
            0,
            "dormant FrameBoundsScopeElement must not record frame timings"
        );

        let _active = hub.register_inspector_active();
        visual_cx.update(|window, _app| window.refresh());
        visual_cx.run_until_parked();
        assert!(
            hub.diagnostics_snapshot().frame_count >= 1,
            "active FrameBoundsScopeElement::paint must record frame duration"
        );
    }
}
