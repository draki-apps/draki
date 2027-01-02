use std::collections::HashSet;

use crate::error::A11yError;
use crate::tree::{A11yNodeId, A11yTree};

/// Maximum permitted nested focus trap depth to prevent unbounded trap stack growth.
pub const MAX_FOCUS_TRAP_DEPTH: usize = 64;

/// Entry on the nested focus trap stack recording the trapped container and prior focus target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusTrapFrame {
    pub container_id: A11yNodeId,
    pub restore_focus: Option<A11yNodeId>,
}

/// Manages deterministic keyboard Tab/Shift+Tab traversal, nested focus traps,
/// and roving tabindex navigation across an [`A11yTree`].
#[derive(Debug, Default, Clone)]
pub struct FocusManager {
    focused: Option<A11yNodeId>,
    trap_stack: Vec<FocusTrapFrame>,
}

impl FocusManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn focused(&self) -> Option<&A11yNodeId> {
        self.focused.as_ref()
    }

    pub fn active_trap(&self) -> Option<&A11yNodeId> {
        self.trap_stack.last().map(|frame| &frame.container_id)
    }

    pub fn is_trapped(&self) -> bool {
        !self.trap_stack.is_empty()
    }

    pub fn trap_depth(&self) -> usize {
        self.trap_stack.len()
    }

    pub fn trap_stack(&self) -> &[FocusTrapFrame] {
        &self.trap_stack
    }

    /// Prunes stale traps and focus targets after the underlying tree is replaced.
    pub fn sync_with_tree(&mut self, tree: &mut A11yTree) {
        let mut pruned_any = false;
        let mut pending_restore: Option<Option<A11yNodeId>> = None;
        let mut kept: Vec<FocusTrapFrame> = Vec::with_capacity(self.trap_stack.len());

        for mut frame in self.trap_stack.drain(..) {
            if tree
                .node(&frame.container_id)
                .is_some_and(|n| !n.state.disabled)
                && !tree.is_hidden_in_tree(&frame.container_id)
            {
                if let Some(earlier) = pending_restore.take() {
                    frame.restore_focus = earlier;
                }
                kept.push(frame);
            } else {
                pruned_any = true;
                if pending_restore.is_none() {
                    pending_restore = Some(frame.restore_focus);
                }
            }
        }
        self.trap_stack = kept;

        let current_valid = self
            .focused
            .as_ref()
            .is_some_and(|current| self.can_focus_in_current_scope(tree, current));

        if !current_valid && (self.focused.is_some() || pruned_any) {
            self.focused = pending_restore
                .flatten()
                .filter(|id| self.can_focus_in_current_scope(tree, id))
                .or_else(|| {
                    if self.active_trap().is_some() {
                        self.tab_order(tree).into_iter().next()
                    } else {
                        None
                    }
                });
        }
        tree.set_focused_id(self.focused.clone());
    }

    /// Computes deterministic Tab order within the active scope (top trap container or tree root).
    ///
    /// Positive `tab_index` values come first in ascending order (ties broken by pre-order DFS),
    /// followed by `tab_index == 0` and naturally focusable controls in tree order. Disabled nodes,
    /// negative `tab_index` nodes, and hidden subtrees are excluded.
    pub fn tab_order(&self, tree: &A11yTree) -> Vec<A11yNodeId> {
        let scope_root = self.scope_root(tree);
        if tree.is_hidden_in_tree(scope_root) {
            return Vec::new();
        }
        let mut positive: Vec<(i32, usize, A11yNodeId)> = Vec::new();
        let mut natural: Vec<A11yNodeId> = Vec::new();
        let mut visited = HashSet::new();
        let mut order_counter = 0usize;

        collect_tabbable(
            tree,
            scope_root,
            &mut visited,
            &mut order_counter,
            &mut positive,
            &mut natural,
        );

        positive.sort_by_key(|(tab_idx, order, _)| (*tab_idx, *order));
        let mut result: Vec<A11yNodeId> = positive.into_iter().map(|(_, _, id)| id).collect();
        result.extend(natural);
        result
    }

    /// Moves focus directly to `id`, enforcing visibility, enabled state, focusability, and any
    /// active focus trap boundary.
    pub fn focus_node(
        &mut self,
        tree: &mut A11yTree,
        id: &A11yNodeId,
    ) -> Result<A11yNodeId, A11yError> {
        let Some(node) = tree.node(id) else {
            return Err(A11yError::NodeNotFound { id: id.to_string() });
        };
        if !node.is_programmatically_focusable() || tree.is_hidden_in_tree(id) {
            return Err(A11yError::NotFocusable { id: id.to_string() });
        }
        if let Some(trap_root) = self.active_trap()
            && !tree.is_descendant_or_self(trap_root, id)
        {
            return Err(A11yError::NotFocusable { id: id.to_string() });
        }

        self.focused = Some(id.clone());
        tree.set_focused_id(Some(id.clone()));
        Ok(id.clone())
    }

    /// Advances keyboard focus forward (Tab), wrapping around the active scope.
    pub fn focus_next(&mut self, tree: &mut A11yTree) -> Option<A11yNodeId> {
        let order = self.tab_order(tree);
        if order.is_empty() {
            if let Some(current) = &self.focused
                && self.can_focus_in_current_scope(tree, current)
            {
                tree.set_focused_id(Some(current.clone()));
                return Some(current.clone());
            }
            self.focused = None;
            tree.set_focused_id(None);
            return None;
        }

        let next = match &self.focused {
            Some(current) => match order.iter().position(|id| id == current) {
                Some(idx) => order[(idx + 1) % order.len()].clone(),
                None => self.neighbor_after_programmatic_focus(tree, current, &order, true),
            },
            None => order[0].clone(),
        };

        self.focused = Some(next.clone());
        tree.set_focused_id(Some(next.clone()));
        Some(next)
    }

    /// Moves keyboard focus backward (Shift+Tab), wrapping around the active scope.
    pub fn focus_prev(&mut self, tree: &mut A11yTree) -> Option<A11yNodeId> {
        let order = self.tab_order(tree);
        if order.is_empty() {
            if let Some(current) = &self.focused
                && self.can_focus_in_current_scope(tree, current)
            {
                tree.set_focused_id(Some(current.clone()));
                return Some(current.clone());
            }
            self.focused = None;
            tree.set_focused_id(None);
            return None;
        }

        let prev = match &self.focused {
            Some(current) => match order.iter().position(|id| id == current) {
                Some(idx) => order[(idx + order.len() - 1) % order.len()].clone(),
                None => self.neighbor_after_programmatic_focus(tree, current, &order, false),
            },
            None => order[order.len() - 1].clone(),
        };

        self.focused = Some(prev.clone());
        tree.set_focused_id(Some(prev.clone()));
        Some(prev)
    }

    /// Pushes a focus trap container onto the stack, saving the current focused node for
    /// restoration on [`Self::pop_trap`] and focusing the first tabbable descendant inside
    /// `container_id` (if any).
    pub fn push_trap(
        &mut self,
        tree: &mut A11yTree,
        container_id: A11yNodeId,
    ) -> Result<Option<A11yNodeId>, A11yError> {
        let Some(container_node) = tree.node(&container_id) else {
            return Err(A11yError::NodeNotFound {
                id: container_id.to_string(),
            });
        };
        if container_node.state.disabled || tree.is_hidden_in_tree(&container_id) {
            return Err(A11yError::NotFocusable {
                id: container_id.to_string(),
            });
        }

        if let Some(existing_pos) = self
            .trap_stack
            .iter()
            .position(|frame| frame.container_id == container_id)
        {
            if existing_pos + 1 < self.trap_stack.len() {
                let mut frame = self.trap_stack.remove(existing_pos);
                self.trap_stack[existing_pos].restore_focus = frame.restore_focus;
                frame.restore_focus = self.focused.clone();
                self.trap_stack.push(frame);
            }
        } else {
            if self.trap_stack.len() >= MAX_FOCUS_TRAP_DEPTH {
                return Err(A11yError::InvalidPayload(format!(
                    "focus trap stack depth exceeds maximum ({MAX_FOCUS_TRAP_DEPTH})"
                )));
            }
            let restore_focus = self.focused.clone();
            self.trap_stack.push(FocusTrapFrame {
                container_id: container_id.clone(),
                restore_focus,
            });
        }

        let order = self.tab_order(tree);
        let initial = if let Some(first) = order.into_iter().next() {
            Some(first)
        } else if tree
            .node(&container_id)
            .is_some_and(crate::tree::A11yNode::is_programmatically_focusable)
        {
            Some(container_id)
        } else {
            None
        };

        self.focused = initial.clone();
        tree.set_focused_id(initial.clone());
        Ok(initial)
    }

    /// Pops the top focus trap and restores focus to the node that was focused before the trap
    /// was pushed (falling back to the first tabbable node if the prior target became unavailable).
    pub fn pop_trap(&mut self, tree: &mut A11yTree) -> Result<Option<A11yNodeId>, A11yError> {
        let frame = self.trap_stack.pop().ok_or(A11yError::TrapStackEmpty)?;

        let restored = match frame.restore_focus {
            Some(id) if self.can_focus_in_current_scope(tree, &id) => Some(id),
            Some(_) => self.tab_order(tree).into_iter().next(),
            None => None,
        };

        self.focused = restored.clone();
        tree.set_focused_id(restored.clone());
        Ok(restored)
    }

    /// Performs roving tabindex navigation inside a composite widget container (such as `TabList`,
    /// `Menu`, or `Group`), updating `tab_index` to `0` on the active item and `-1` on siblings.
    pub fn move_in_group(
        &mut self,
        tree: &mut A11yTree,
        group_id: &A11yNodeId,
        delta: isize,
    ) -> Result<Option<A11yNodeId>, A11yError> {
        let Some(group_node) = tree.node(group_id) else {
            return Err(A11yError::NodeNotFound {
                id: group_id.to_string(),
            });
        };
        if group_node.state.disabled || tree.is_hidden_in_tree(group_id) {
            return Err(A11yError::NotFocusable {
                id: group_id.to_string(),
            });
        }
        if let Some(trap_root) = self.active_trap()
            && !tree.is_descendant_or_self(trap_root, group_id)
        {
            return Err(A11yError::NotFocusable {
                id: group_id.to_string(),
            });
        }

        let mut items = Vec::new();
        let mut visited = HashSet::new();
        collect_group_items(tree, group_id, true, &mut visited, &mut items);

        if items.is_empty() {
            return Ok(None);
        }

        let len = items.len() as isize;
        let current_idx = self
            .focused
            .as_ref()
            .and_then(|current| items.iter().position(|id| id == current));

        let target_idx = match current_idx {
            Some(idx) => {
                ((idx as isize).rem_euclid(len) + delta.rem_euclid(len)).rem_euclid(len) as usize
            }
            None if delta < 0 => items.len() - 1,
            None => 0,
        };

        let target = items[target_idx].clone();
        for item_id in &items {
            if let Some(node) = tree.node_mut(item_id) {
                node.state.tab_index = Some(if item_id == &target { 0 } else { -1 });
            }
        }

        self.focused = Some(target.clone());
        tree.set_focused_id(Some(target.clone()));
        Ok(Some(target))
    }

    fn neighbor_after_programmatic_focus(
        &self,
        tree: &A11yTree,
        current: &A11yNodeId,
        order: &[A11yNodeId],
        forward: bool,
    ) -> A11yNodeId {
        let scope_root = self.scope_root(tree);
        let mut dfs_order = Vec::new();
        if !tree.is_hidden_in_tree(scope_root) {
            let mut visited = HashSet::new();
            collect_visible_dfs(tree, scope_root, &mut visited, &mut dfs_order);
        }

        let Some(current_pos) = dfs_order.iter().position(|id| id == current) else {
            return if forward {
                order[0].clone()
            } else {
                order[order.len() - 1].clone()
            };
        };

        let tabbable: HashSet<&A11yNodeId> = order.iter().collect();
        if forward {
            dfs_order[current_pos + 1..]
                .iter()
                .find(|id| tabbable.contains(id))
                .cloned()
                .unwrap_or_else(|| order[0].clone())
        } else {
            dfs_order[..current_pos]
                .iter()
                .rev()
                .find(|id| tabbable.contains(id))
                .cloned()
                .unwrap_or_else(|| order[order.len() - 1].clone())
        }
    }

    fn scope_root<'a>(&'a self, tree: &'a A11yTree) -> &'a A11yNodeId {
        self.trap_stack
            .last()
            .map_or_else(|| tree.root_id(), |frame| &frame.container_id)
    }

    fn can_focus_in_current_scope(&self, tree: &A11yTree, id: &A11yNodeId) -> bool {
        let Some(node) = tree.node(id) else {
            return false;
        };
        if !node.is_programmatically_focusable() || tree.is_hidden_in_tree(id) {
            return false;
        }
        self.active_trap()
            .is_none_or(|trap_root| tree.is_descendant_or_self(trap_root, id))
    }
}

fn collect_visible_dfs(
    tree: &A11yTree,
    id: &A11yNodeId,
    visited: &mut HashSet<A11yNodeId>,
    out: &mut Vec<A11yNodeId>,
) {
    if !visited.insert(id.clone()) {
        return;
    }
    let Some(node) = tree.node(id) else {
        return;
    };
    if node.state.hidden {
        return;
    }
    out.push(node.id.clone());
    for child in &node.children {
        collect_visible_dfs(tree, child, visited, out);
    }
}

fn collect_tabbable(
    tree: &A11yTree,
    id: &A11yNodeId,
    visited: &mut HashSet<A11yNodeId>,
    order_counter: &mut usize,
    positive: &mut Vec<(i32, usize, A11yNodeId)>,
    natural: &mut Vec<A11yNodeId>,
) {
    if !visited.insert(id.clone()) {
        return;
    }
    let Some(node) = tree.node(id) else {
        return;
    };
    if node.state.hidden {
        return;
    }

    if node.is_tabbable() {
        let order = *order_counter;
        *order_counter += 1;
        match node.state.tab_index {
            Some(idx) if idx > 0 => positive.push((idx, order, node.id.clone())),
            _ => natural.push(node.id.clone()),
        }
    }

    for child in &node.children {
        collect_tabbable(tree, child, visited, order_counter, positive, natural);
    }
}

fn collect_group_items(
    tree: &A11yTree,
    id: &A11yNodeId,
    is_group_root: bool,
    visited: &mut HashSet<A11yNodeId>,
    items: &mut Vec<A11yNodeId>,
) {
    if !visited.insert(id.clone()) {
        return;
    }
    let Some(node) = tree.node(id) else {
        return;
    };
    if node.state.hidden {
        return;
    }

    if !is_group_root && node.is_programmatically_focusable() {
        items.push(node.id.clone());
    }

    for child in &node.children {
        collect_group_items(tree, child, false, visited, items);
    }
}
