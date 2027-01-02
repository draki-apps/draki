use std::collections::{HashMap, HashSet};

use derive_more::Display;
use serde::{Deserialize, Serialize};

use crate::announcer::is_bidi_override;
use crate::error::A11yError;

/// Maximum permitted byte length for a semantic accessibility node identifier.
pub const MAX_NODE_ID_BYTES: usize = 256;

pub(crate) fn sanitize_a11y_inline_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                out.push(' ');
            }
            '\n' | '\t' | '\u{2028}' | '\u{2029}' => out.push(' '),
            c if c.is_control() || is_bidi_override(c) => {}
            c => out.push(c),
        }
    }
    out
}

/// Validated non-empty semantic identifier for an accessibility node.
#[derive(Debug, Display, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct A11yNodeId(String);

impl A11yNodeId {
    pub fn new(id: impl Into<String>) -> Result<Self, A11yError> {
        let raw = id.into();
        if raw.contains('\0') {
            let safe_id: String = raw
                .trim()
                .chars()
                .filter(|c| !c.is_control() && !is_bidi_override(*c))
                .take(MAX_NODE_ID_BYTES)
                .collect();
            return Err(A11yError::InvalidNodeId { id: safe_id });
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(A11yError::EmptyNodeId);
        }
        if trimmed.len() > MAX_NODE_ID_BYTES
            || trimmed
                .chars()
                .any(|c| c.is_control() || is_bidi_override(c))
        {
            let safe_id: String = trimmed
                .chars()
                .filter(|c| !c.is_control() && !is_bidi_override(*c))
                .take(MAX_NODE_ID_BYTES)
                .collect();
            return Err(A11yError::InvalidNodeId { id: safe_id });
        }
        Ok(Self(trimmed.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for A11yNodeId {
    type Error = A11yError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<A11yNodeId> for String {
    fn from(value: A11yNodeId) -> Self {
        value.0
    }
}

/// WAI-ARIA semantic roles bridged onto [`accesskit::Role`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum A11yRole {
    Window,
    Main,
    Navigation,
    Banner,
    Complementary,
    ContentInfo,
    Region,
    Dialog,
    AlertDialog,
    Alert,
    Button,
    Link,
    Checkbox,
    Switch,
    Radio,
    #[serde(alias = "textbox")]
    TextInput,
    Slider,
    ProgressBar,
    TabList,
    Tab,
    TabPanel,
    Menu,
    MenuItem,
    List,
    ListItem,
    Tree,
    TreeItem,
    Table,
    Heading,
    Status,
    Tooltip,
    Group,
    Generic,
}

impl A11yRole {
    pub const fn to_accesskit(self) -> accesskit::Role {
        match self {
            Self::Window => accesskit::Role::Window,
            Self::Main => accesskit::Role::Main,
            Self::Navigation => accesskit::Role::Navigation,
            Self::Banner => accesskit::Role::Banner,
            Self::Complementary => accesskit::Role::Complementary,
            Self::ContentInfo => accesskit::Role::ContentInfo,
            Self::Region => accesskit::Role::Region,
            Self::Dialog => accesskit::Role::Dialog,
            Self::AlertDialog => accesskit::Role::AlertDialog,
            Self::Alert => accesskit::Role::Alert,
            Self::Button => accesskit::Role::Button,
            Self::Link => accesskit::Role::Link,
            Self::Checkbox => accesskit::Role::CheckBox,
            Self::Switch => accesskit::Role::Switch,
            Self::Radio => accesskit::Role::RadioButton,
            Self::TextInput => accesskit::Role::TextInput,
            Self::Slider => accesskit::Role::Slider,
            Self::ProgressBar => accesskit::Role::ProgressIndicator,
            Self::TabList => accesskit::Role::TabList,
            Self::Tab => accesskit::Role::Tab,
            Self::TabPanel => accesskit::Role::TabPanel,
            Self::Menu => accesskit::Role::Menu,
            Self::MenuItem => accesskit::Role::MenuItem,
            Self::List => accesskit::Role::List,
            Self::ListItem => accesskit::Role::ListItem,
            Self::Tree => accesskit::Role::Tree,
            Self::TreeItem => accesskit::Role::TreeItem,
            Self::Table => accesskit::Role::Table,
            Self::Heading => accesskit::Role::Heading,
            Self::Status => accesskit::Role::Status,
            Self::Tooltip => accesskit::Role::Tooltip,
            Self::Group => accesskit::Role::Group,
            Self::Generic => accesskit::Role::GenericContainer,
        }
    }

    /// Returns `true` for interactive controls that require an accessible name.
    pub const fn is_interactive(self) -> bool {
        matches!(
            self,
            Self::Button
                | Self::Link
                | Self::Checkbox
                | Self::Switch
                | Self::Radio
                | Self::TextInput
                | Self::Slider
                | Self::Tab
                | Self::MenuItem
                | Self::TreeItem
        )
    }

    /// Returns `true` for controls that participate in Tab navigation by default.
    pub const fn is_focusable_by_default(self) -> bool {
        self.is_interactive()
    }

    /// Returns `true` for dialog/modal semantic roles.
    pub const fn is_modal_role(self) -> bool {
        matches!(self, Self::Dialog | Self::AlertDialog)
    }

    /// Returns `true` for roles that support click/activation via assistive technologies.
    pub const fn supports_click(self) -> bool {
        matches!(
            self,
            Self::Button
                | Self::Link
                | Self::Checkbox
                | Self::Switch
                | Self::Radio
                | Self::Tab
                | Self::MenuItem
                | Self::TreeItem
        )
    }
}

/// Tri-state checked value (`aria-checked`) mapped onto [`accesskit::Toggled`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckedState {
    False,
    True,
    Mixed,
}

impl From<bool> for CheckedState {
    fn from(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }
}

impl From<CheckedState> for accesskit::Toggled {
    fn from(value: CheckedState) -> Self {
        match value {
            CheckedState::False => Self::False,
            CheckedState::True => Self::True,
            CheckedState::Mixed => Self::Mixed,
        }
    }
}

/// Live region politeness level (`aria-live`) mapped onto [`accesskit::Live`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum A11yLivePoliteness {
    #[default]
    Off,
    Polite,
    Assertive,
}

impl From<A11yLivePoliteness> for accesskit::Live {
    fn from(value: A11yLivePoliteness) -> Self {
        match value {
            A11yLivePoliteness::Off => Self::Off,
            A11yLivePoliteness::Polite => Self::Polite,
            A11yLivePoliteness::Assertive => Self::Assertive,
        }
    }
}

#[derive(Deserialize)]
struct RawA11yRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Logical/physical bounding box converted to [`accesskit::Rect`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawA11yRect")]
pub struct A11yRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl TryFrom<RawA11yRect> for A11yRect {
    type Error = A11yError;

    fn try_from(raw: RawA11yRect) -> Result<Self, Self::Error> {
        Self::new(raw.x, raw.y, raw.width, raw.height)
    }
}

impl A11yRect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Result<Self, A11yError> {
        if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
            return Err(A11yError::InvalidBounds {
                message: "bounds coordinates and dimensions must be finite".to_string(),
            });
        }
        if width < 0.0 || height < 0.0 {
            return Err(A11yError::InvalidBounds {
                message: format!(
                    "bounds width ({width}) and height ({height}) must be non-negative"
                ),
            });
        }
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub const fn x(self) -> f64 {
        self.x
    }

    pub const fn y(self) -> f64 {
        self.y
    }

    pub const fn width(self) -> f64 {
        self.width
    }

    pub const fn height(self) -> f64 {
        self.height
    }

    pub fn to_accesskit(self) -> accesskit::Rect {
        accesskit::Rect::new(self.x, self.y, self.x + self.width, self.y + self.height)
    }
}

/// WAI-ARIA properties, layout bounds, and visual colors attached to an [`A11yNode`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct A11yState {
    pub label: Option<String>,
    pub description: Option<String>,
    pub disabled: bool,
    pub checked: Option<CheckedState>,
    pub expanded: Option<bool>,
    pub selected: Option<bool>,
    pub pressed: Option<bool>,
    pub invalid: bool,
    pub required: bool,
    pub hidden: bool,
    pub modal: bool,
    pub live: A11yLivePoliteness,
    pub level: Option<u8>,
    pub tab_index: Option<i32>,
    pub value_now: Option<f64>,
    pub value_min: Option<f64>,
    pub value_max: Option<f64>,
    pub value_text: Option<String>,
    pub bounds: Option<A11yRect>,
    pub fg_rgba: Option<[u8; 4]>,
    pub bg_rgba: Option<[u8; 4]>,
}

/// Semantic node within an [`A11yTree`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A11yNode {
    pub id: A11yNodeId,
    pub role: A11yRole,
    pub state: A11yState,
    pub children: Vec<A11yNodeId>,
}

impl A11yNode {
    pub fn new(id: A11yNodeId, role: A11yRole) -> Self {
        Self {
            id,
            role,
            state: A11yState::default(),
            children: Vec::new(),
        }
    }

    pub fn with_state(mut self, state: A11yState) -> Self {
        self.state = state;
        self
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.state.label = Some(label.into());
        self
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.state.description = Some(description.into());
        self
    }

    pub fn with_children(mut self, children: Vec<A11yNodeId>) -> Self {
        self.children = children;
        self
    }

    /// Sets an ARIA heading level (`1..=6`), returning [`A11yError::InvalidHeadingLevel`] otherwise.
    pub fn with_heading_level(mut self, level: u8) -> Result<Self, A11yError> {
        if !(1..=6).contains(&level) {
            return Err(A11yError::InvalidHeadingLevel { level });
        }
        self.state.level = Some(level);
        Ok(self)
    }

    /// Returns `true` when this node can receive keyboard focus via Tab traversal.
    pub fn is_tabbable(&self) -> bool {
        if self.state.disabled || self.state.hidden {
            return false;
        }
        match self.state.tab_index {
            Some(idx) => idx >= 0,
            None => self.role.is_focusable_by_default(),
        }
    }

    /// Returns `true` when this node can receive programmatic focus (including `tab_index = -1`).
    pub fn is_programmatically_focusable(&self) -> bool {
        if self.state.disabled || self.state.hidden {
            return false;
        }
        self.state.tab_index.is_some() || self.role.is_focusable_by_default()
    }

    /// Converts this semantic node into an [`accesskit::Node`].
    ///
    /// ARIA heading levels (`1..=6`) are converted to AccessKit's zero-based `Level` property
    /// (`0..=5`).
    pub fn to_accesskit_node(&self, child_ids: Vec<accesskit::NodeId>) -> accesskit::Node {
        self.to_accesskit_node_with_visibility(child_ids, false)
    }

    pub(crate) fn to_accesskit_node_with_visibility(
        &self,
        child_ids: Vec<accesskit::NodeId>,
        ancestor_hidden: bool,
    ) -> accesskit::Node {
        let effectively_hidden = ancestor_hidden || self.state.hidden;
        let mut node = accesskit::Node::new(self.role.to_accesskit());
        node.set_author_id(self.id.as_str());

        if let Some(label) = &self.state.label {
            let clean = sanitize_a11y_inline_text(label);
            node.set_label(clean.as_str());
        }
        if let Some(description) = &self.state.description {
            let clean = sanitize_a11y_inline_text(description);
            node.set_description(clean.as_str());
        }
        if self.state.disabled {
            node.set_disabled();
        }
        if let Some(checked) = self.state.checked {
            node.set_toggled(checked.into());
        } else if let Some(pressed) = self.state.pressed {
            node.set_toggled(pressed.into());
        }
        if let Some(expanded) = self.state.expanded {
            node.set_expanded(expanded);
            if !self.state.disabled && !effectively_hidden {
                node.add_action(accesskit::Action::Expand);
                node.add_action(accesskit::Action::Collapse);
            }
        }
        if let Some(selected) = self.state.selected {
            node.set_selected(selected);
        }
        if self.state.invalid {
            node.set_invalid(accesskit::Invalid::True);
        }
        if self.state.required {
            node.set_required();
        }
        if self.state.hidden {
            node.set_hidden();
        }
        if self.state.modal {
            node.set_modal();
        }
        if self.state.live != A11yLivePoliteness::Off {
            node.set_live(self.state.live.into());
        }
        if let Some(level) = self.state.level
            && (1..=6).contains(&level)
        {
            node.set_level((level - 1) as usize);
        }
        if let Some(val) = self.state.value_now {
            node.set_numeric_value(val);
        }
        if let Some(min) = self.state.value_min {
            node.set_min_numeric_value(min);
        }
        if let Some(max) = self.state.value_max {
            node.set_max_numeric_value(max);
        }
        if let Some(value_text) = &self.state.value_text {
            let clean = sanitize_a11y_inline_text(value_text);
            node.set_value(clean.as_str());
        }
        if let Some(bounds) = self.state.bounds {
            node.set_bounds(bounds.to_accesskit());
        }
        if let Some([red, green, blue, alpha]) = self.state.fg_rgba {
            node.set_foreground_color(accesskit::Color {
                red,
                green,
                blue,
                alpha,
            });
        }
        if let Some([red, green, blue, alpha]) = self.state.bg_rgba {
            node.set_background_color(accesskit::Color {
                red,
                green,
                blue,
                alpha,
            });
        }
        if !child_ids.is_empty() {
            node.set_children(child_ids);
        }

        if !effectively_hidden && self.is_programmatically_focusable() {
            node.add_action(accesskit::Action::Focus);
        }
        if !self.state.disabled && !effectively_hidden {
            if self.role.supports_click() {
                node.add_action(accesskit::Action::Click);
            }
            if matches!(self.role, A11yRole::TextInput | A11yRole::Slider) {
                node.add_action(accesskit::Action::SetValue);
            }
            if self.role == A11yRole::Slider {
                node.add_action(accesskit::Action::Increment);
                node.add_action(accesskit::Action::Decrement);
            }
        }

        node
    }
}

/// Engine-agnostic semantic accessibility tree convertible to [`accesskit::TreeUpdate`].
#[derive(Debug, Clone)]
pub struct A11yTree {
    root: A11yNodeId,
    nodes: HashMap<A11yNodeId, A11yNode>,
    ak_ids: HashMap<A11yNodeId, accesskit::NodeId>,
    reverse_ak_ids: HashMap<accesskit::NodeId, A11yNodeId>,
    next_ak_id: u64,
    focused: Option<A11yNodeId>,
    duplicate_ids: Vec<A11yNodeId>,
}

impl A11yTree {
    pub fn new(root: A11yNode) -> Self {
        let root_id = root.id.clone();
        let mut tree = Self {
            root: root_id.clone(),
            nodes: HashMap::new(),
            ak_ids: HashMap::new(),
            reverse_ak_ids: HashMap::new(),
            next_ak_id: 1,
            focused: None,
            duplicate_ids: Vec::new(),
        };
        tree.allocate_ak_id(&root_id);
        tree.nodes.insert(root_id, root);
        tree
    }

    /// Builds a tree from an unvalidated node snapshot (such as lowered IR) while recording
    /// any duplicate node IDs so [`crate::audit_tree`] can report them.
    pub fn from_raw_nodes(root: A11yNodeId, nodes: Vec<A11yNode>) -> Result<Self, A11yError> {
        let mut tree = Self {
            root: root.clone(),
            nodes: HashMap::with_capacity(nodes.len()),
            ak_ids: HashMap::with_capacity(nodes.len()),
            reverse_ak_ids: HashMap::with_capacity(nodes.len()),
            next_ak_id: 1,
            focused: None,
            duplicate_ids: Vec::new(),
        };

        for node in nodes {
            if node.id.as_str().trim().is_empty() {
                return Err(A11yError::EmptyNodeId);
            }
            if tree.nodes.contains_key(&node.id) {
                tree.duplicate_ids.push(node.id.clone());
                continue;
            }
            tree.allocate_ak_id(&node.id);
            tree.nodes.insert(node.id.clone(), node);
        }

        if !tree.nodes.contains_key(&root) {
            return Err(A11yError::NodeNotFound {
                id: root.to_string(),
            });
        }
        Ok(tree)
    }

    pub fn root_id(&self) -> &A11yNodeId {
        &self.root
    }

    pub fn focused_id(&self) -> Option<&A11yNodeId> {
        self.focused.as_ref()
    }

    pub(crate) fn set_focused_id(&mut self, focused: Option<A11yNodeId>) {
        self.focused = focused;
    }

    pub fn node(&self, id: &A11yNodeId) -> Option<&A11yNode> {
        self.nodes.get(id)
    }

    pub(crate) fn node_mut(&mut self, id: &A11yNodeId) -> Option<&mut A11yNode> {
        self.nodes.get_mut(id)
    }

    pub fn state_mut(&mut self, id: &A11yNodeId) -> Option<&mut A11yState> {
        self.nodes.get_mut(id).map(|node| &mut node.state)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn duplicate_ids(&self) -> &[A11yNodeId] {
        &self.duplicate_ids
    }

    pub fn accesskit_node_id(&self, id: &A11yNodeId) -> Option<accesskit::NodeId> {
        self.ak_ids.get(id).copied()
    }

    pub fn node_id_for_accesskit(&self, ak_id: accesskit::NodeId) -> Option<&A11yNodeId> {
        self.reverse_ak_ids.get(&ak_id)
    }

    /// Inserts `node` and appends its ID to `parent_id`'s child list.
    pub fn insert_child(
        &mut self,
        parent_id: &A11yNodeId,
        node: A11yNode,
    ) -> Result<(), A11yError> {
        if !self.nodes.contains_key(parent_id) {
            return Err(A11yError::NodeNotFound {
                id: parent_id.to_string(),
            });
        }
        if self.nodes.contains_key(&node.id) {
            return Err(A11yError::DuplicateNodeId {
                id: node.id.to_string(),
            });
        }
        let child_id = node.id.clone();
        self.allocate_ak_id(&child_id);
        self.nodes.insert(child_id.clone(), node);
        if let Some(parent) = self.nodes.get_mut(parent_id) {
            parent.children.push(child_id);
        }
        Ok(())
    }

    /// Replaces an existing node's role, state, and children while preserving its AccessKit ID.
    pub fn update_node(&mut self, node: A11yNode) -> Result<(), A11yError> {
        if !self.nodes.contains_key(&node.id) {
            return Err(A11yError::NodeNotFound {
                id: node.id.to_string(),
            });
        }
        let id = node.id.clone();
        self.nodes.insert(id.clone(), node);
        if let Some(focused) = &self.focused
            && (self.is_hidden_in_tree(focused)
                || self
                    .nodes
                    .get(focused)
                    .is_none_or(|n| !n.is_programmatically_focusable()))
        {
            self.focused = None;
        }
        Ok(())
    }

    /// Removes a non-root node and all descendants no longer reachable from `root`.
    pub fn remove_subtree(&mut self, id: &A11yNodeId) -> Result<(), A11yError> {
        if id == &self.root {
            return Err(A11yError::CannotRemoveRoot { id: id.to_string() });
        }
        if !self.nodes.contains_key(id) {
            return Err(A11yError::NodeNotFound { id: id.to_string() });
        }

        for node in self.nodes.values_mut() {
            node.children.retain(|child| child != id);
        }

        let mut reachable = HashSet::new();
        let mut stack = vec![self.root.clone()];
        while let Some(current) = stack.pop() {
            if current == *id || !reachable.insert(current.clone()) {
                continue;
            }
            if let Some(node) = self.nodes.get(&current) {
                for child in &node.children {
                    stack.push(child.clone());
                }
            }
        }

        let to_remove: Vec<A11yNodeId> = self
            .nodes
            .keys()
            .filter(|node_id| !reachable.contains(*node_id))
            .cloned()
            .collect();

        for dead_id in &to_remove {
            self.nodes.remove(dead_id);
            if let Some(ak_id) = self.ak_ids.remove(dead_id) {
                self.reverse_ak_ids.remove(&ak_id);
            }
        }

        if let Some(focused) = &self.focused
            && !reachable.contains(focused)
        {
            self.focused = None;
        }
        Ok(())
    }

    /// Returns `true` if `target` is reachable from `ancestor` (including when `target == ancestor`).
    pub fn is_descendant_or_self(&self, ancestor: &A11yNodeId, target: &A11yNodeId) -> bool {
        if ancestor == target {
            return self.nodes.contains_key(ancestor);
        }
        let mut stack = vec![ancestor];
        let mut visited = HashSet::new();
        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }
            let Some(node) = self.nodes.get(current) else {
                continue;
            };
            for child in &node.children {
                if child == target {
                    return self.nodes.contains_key(child);
                }
                stack.push(child);
            }
        }
        false
    }

    /// Returns `true` if `target` itself or any ancestor on the path from root has `hidden == true`.
    pub fn is_hidden_in_tree(&self, target: &A11yNodeId) -> bool {
        fn search(
            tree: &A11yTree,
            current: &A11yNodeId,
            target: &A11yNodeId,
            ancestor_hidden: bool,
            visited: &mut HashSet<A11yNodeId>,
        ) -> Option<bool> {
            if !visited.insert(current.clone()) {
                return None;
            }
            let node = tree.nodes.get(current)?;
            let hidden = ancestor_hidden || node.state.hidden;
            if current == target {
                return Some(hidden);
            }
            for child in &node.children {
                if let Some(result) = search(tree, child, target, hidden, visited) {
                    return Some(result);
                }
            }
            None
        }

        let mut visited = HashSet::new();
        search(self, &self.root, target, false, &mut visited).unwrap_or(true)
    }

    /// Exports the reachable tree from `root` as a valid [`accesskit::TreeUpdate`].
    pub fn to_accesskit_update(&self) -> accesskit::TreeUpdate {
        let mut claimed = HashSet::new();
        claimed.insert(self.root.clone());
        let mut emitted_nodes = Vec::new();
        self.collect_accesskit_nodes(&self.root, false, &mut claimed, &mut emitted_nodes);

        let root_ak_id = self
            .ak_ids
            .get(&self.root)
            .copied()
            .unwrap_or(accesskit::NodeId(1));

        let focus_ak_id = self
            .focused
            .as_ref()
            .filter(|id| claimed.contains(*id))
            .and_then(|id| self.ak_ids.get(id).copied())
            .unwrap_or(root_ak_id);

        let mut tree_info = accesskit::Tree::new(root_ak_id);
        tree_info.toolkit_name = Some("draki".to_string());
        tree_info.toolkit_version = Some(env!("CARGO_PKG_VERSION").to_string());

        accesskit::TreeUpdate {
            nodes: emitted_nodes,
            tree: Some(tree_info),
            tree_id: accesskit::TreeId::ROOT,
            focus: focus_ak_id,
        }
    }

    fn collect_accesskit_nodes(
        &self,
        id: &A11yNodeId,
        ancestor_hidden: bool,
        claimed: &mut HashSet<A11yNodeId>,
        out: &mut Vec<(accesskit::NodeId, accesskit::Node)>,
    ) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let Some(&ak_id) = self.ak_ids.get(id) else {
            return;
        };

        let mut child_ak_ids = Vec::with_capacity(node.children.len());
        let mut valid_children = Vec::with_capacity(node.children.len());
        for child_id in &node.children {
            if let Some(&child_ak_id) = self.ak_ids.get(child_id)
                && self.nodes.contains_key(child_id)
                && claimed.insert(child_id.clone())
            {
                child_ak_ids.push(child_ak_id);
                valid_children.push(child_id);
            }
        }

        let effective_hidden = ancestor_hidden || node.state.hidden;
        out.push((
            ak_id,
            node.to_accesskit_node_with_visibility(child_ak_ids, ancestor_hidden),
        ));
        for child_id in valid_children {
            self.collect_accesskit_nodes(child_id, effective_hidden, claimed, out);
        }
    }

    fn allocate_ak_id(&mut self, id: &A11yNodeId) -> accesskit::NodeId {
        if let Some(&existing) = self.ak_ids.get(id) {
            return existing;
        }
        let ak_id = accesskit::NodeId(self.next_ak_id);
        self.next_ak_id = self.next_ak_id.saturating_add(1);
        self.ak_ids.insert(id.clone(), ak_id);
        self.reverse_ak_ids.insert(ak_id, id.clone());
        ak_id
    }
}

impl Default for A11yTree {
    fn default() -> Self {
        let root_id = A11yNodeId("root".to_string());
        Self::new(A11yNode::new(root_id, A11yRole::Window).with_label("Application"))
    }
}
