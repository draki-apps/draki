use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::tree::{A11yNode, A11yNodeId, A11yRole, A11yTree};

/// WCAG 2.1 AA minimum contrast ratio for normal text.
pub const WCAG_AA_NORMAL_CONTRAST: f64 = 4.5;
/// WCAG 2.1 AA minimum contrast ratio for large text (18pt / 14pt bold).
pub const WCAG_AA_LARGE_CONTRAST: f64 = 3.0;
/// WCAG 2.1 AAA minimum contrast ratio for normal text.
pub const WCAG_AAA_NORMAL_CONTRAST: f64 = 7.0;

/// Porter-Duff source-over alpha compositing of `fg` over `bg`.
pub fn composite_over(fg: [u8; 4], bg: [u8; 4]) -> [u8; 4] {
    let fa = f64::from(fg[3]) / 255.0;
    let ba = f64::from(bg[3]) / 255.0;
    let out_a = fa + ba * (1.0 - fa);
    if out_a <= f64::EPSILON {
        return [0, 0, 0, 0];
    }

    let blend = |fc: u8, bc: u8| -> u8 {
        let num = f64::from(fc) * fa + f64::from(bc) * ba * (1.0 - fa);
        (num / out_a).round().clamp(0.0, 255.0) as u8
    };

    [
        blend(fg[0], bg[0]),
        blend(fg[1], bg[1]),
        blend(fg[2], bg[2]),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Computes WCAG 2.1 relative luminance in `[0.0, 1.0]` for an 8-bit sRGB color.
pub fn relative_luminance(rgb: [u8; 3]) -> f64 {
    fn channel_linear(byte: u8) -> f64 {
        let s = f64::from(byte) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }

    0.2126 * channel_linear(rgb[0])
        + 0.7152 * channel_linear(rgb[1])
        + 0.0722 * channel_linear(rgb[2])
}

/// Computes WCAG 2.1 contrast ratio in `[1.0, 21.0]`, compositing semi-transparent foreground
/// colors over the background (and translucent backgrounds over opaque white).
pub fn contrast_ratio(fg: [u8; 4], bg: [u8; 4]) -> f64 {
    let opaque_bg = if bg[3] < 255 {
        composite_over(bg, [255, 255, 255, 255])
    } else {
        bg
    };
    let effective_fg = if fg[3] < 255 {
        composite_over(fg, opaque_bg)
    } else {
        fg
    };

    let l1 = relative_luminance([effective_fg[0], effective_fg[1], effective_fg[2]]);
    let l2 = relative_luminance([opaque_bg[0], opaque_bg[1], opaque_bg[2]]);
    let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (lighter + 0.05) / (darker + 0.05)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum A11yAuditSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum A11yAuditRule {
    MissingAccessibleName,
    InsufficientContrast,
    DuplicateNodeId,
    FocusableInsideHidden,
    HeadingLevelSkip,
    ModalMissingLabel,
    ModalMissingFocusableChild,
    InvalidHeadingLevel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A11yAuditFinding {
    pub rule: A11yAuditRule,
    pub severity: A11yAuditSeverity,
    pub node_id: A11yNodeId,
    pub message: String,
    pub contrast_ratio: Option<f64>,
}

/// Configuration for [`audit_tree_with_options`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct A11yAuditOptions {
    pub min_contrast: f64,
}

impl Default for A11yAuditOptions {
    fn default() -> Self {
        Self {
            min_contrast: WCAG_AA_NORMAL_CONTRAST,
        }
    }
}

/// Aggregated WCAG 2.1 audit result for an [`A11yTree`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A11yAuditReport {
    pub findings: Vec<A11yAuditFinding>,
    pub nodes_checked: usize,
}

impl A11yAuditReport {
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }

    pub fn has_errors(&self) -> bool {
        self.error_count() > 0
    }

    pub fn error_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.severity == A11yAuditSeverity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.severity == A11yAuditSeverity::Warning)
            .count()
    }
}

/// Audits `tree` against WCAG 2.1 AA defaults (`4.5:1` contrast, accessible names, heading
/// hierarchy, hidden focusables, duplicate IDs, and modal invariants).
pub fn audit_tree(tree: &A11yTree) -> A11yAuditReport {
    audit_tree_with_options(tree, A11yAuditOptions::default())
}

/// Audits `tree` with custom [`A11yAuditOptions`].
pub fn audit_tree_with_options(tree: &A11yTree, options: A11yAuditOptions) -> A11yAuditReport {
    let mut ctx = AuditContext {
        options,
        findings: Vec::new(),
        nodes_checked: 0,
        last_heading_level: None,
        visited: HashSet::new(),
    };

    for dup_id in tree.duplicate_ids() {
        ctx.findings.push(A11yAuditFinding {
            rule: A11yAuditRule::DuplicateNodeId,
            severity: A11yAuditSeverity::Error,
            node_id: dup_id.clone(),
            message: format!("duplicate accessibility node id `{dup_id}`"),
            contrast_ratio: None,
        });
    }

    walk_audit(tree, tree.root_id(), false, None, &mut ctx);

    A11yAuditReport {
        findings: ctx.findings,
        nodes_checked: ctx.nodes_checked,
    }
}

struct AuditContext {
    options: A11yAuditOptions,
    findings: Vec<A11yAuditFinding>,
    nodes_checked: usize,
    last_heading_level: Option<u8>,
    visited: HashSet<A11yNodeId>,
}

fn walk_audit(
    tree: &A11yTree,
    id: &A11yNodeId,
    ancestor_hidden: bool,
    inherited_bg: Option<[u8; 4]>,
    ctx: &mut AuditContext,
) {
    if !ctx.visited.insert(id.clone()) {
        return;
    }
    let Some(node) = tree.node(id) else {
        return;
    };
    ctx.nodes_checked += 1;

    let hidden = ancestor_hidden || node.state.hidden;
    let effective_bg = match (node.state.bg_rgba, inherited_bg) {
        (Some(own), Some(parent)) if own[3] < 255 => Some(composite_over(own, parent)),
        (Some(own), _) => Some(own),
        (None, parent) => parent,
    };

    if hidden {
        if is_tabbable_ignoring_hidden(node) {
            ctx.findings.push(A11yAuditFinding {
                rule: A11yAuditRule::FocusableInsideHidden,
                severity: A11yAuditSeverity::Error,
                node_id: node.id.clone(),
                message: format!(
                    "node `{}` remains keyboard-focusable inside a hidden subtree",
                    node.id
                ),
                contrast_ratio: None,
            });
        }
    } else {
        audit_visible_node(tree, node, effective_bg, ctx);
    }

    for child in &node.children {
        walk_audit(tree, child, hidden, effective_bg, ctx);
    }
}

fn audit_visible_node(
    tree: &A11yTree,
    node: &A11yNode,
    effective_bg: Option<[u8; 4]>,
    ctx: &mut AuditContext,
) {
    if node.role.is_interactive() && !has_accessible_name(tree, node) {
        ctx.findings.push(A11yAuditFinding {
            rule: A11yAuditRule::MissingAccessibleName,
            severity: A11yAuditSeverity::Error,
            node_id: node.id.clone(),
            message: format!(
                "interactive {:?} `{}` is missing an accessible name",
                node.role, node.id
            ),
            contrast_ratio: None,
        });
    }

    if let (Some(fg), Some(bg)) = (node.state.fg_rgba, effective_bg) {
        let ratio = contrast_ratio(fg, bg);
        if ratio < ctx.options.min_contrast {
            ctx.findings.push(A11yAuditFinding {
                rule: A11yAuditRule::InsufficientContrast,
                severity: A11yAuditSeverity::Error,
                node_id: node.id.clone(),
                message: format!(
                    "node `{}` contrast ratio {ratio:.2}:1 is below minimum {:.1}:1",
                    node.id, ctx.options.min_contrast
                ),
                contrast_ratio: Some(ratio),
            });
        }
    }

    if node.role == A11yRole::Heading {
        audit_heading(node, ctx);
    } else if let Some(level) = node.state.level
        && !(1..=6).contains(&level)
    {
        ctx.findings.push(A11yAuditFinding {
            rule: A11yAuditRule::InvalidHeadingLevel,
            severity: A11yAuditSeverity::Error,
            node_id: node.id.clone(),
            message: format!(
                "node `{}` specifies invalid heading level `{level}` (expected 1..=6)",
                node.id
            ),
            contrast_ratio: None,
        });
    }

    if node.state.modal || node.role.is_modal_role() {
        if !has_non_empty_label(node) {
            ctx.findings.push(A11yAuditFinding {
                rule: A11yAuditRule::ModalMissingLabel,
                severity: A11yAuditSeverity::Error,
                node_id: node.id.clone(),
                message: format!("modal/dialog `{}` must have an accessible label", node.id),
                contrast_ratio: None,
            });
        }
        if !has_focusable_descendant(tree, node) {
            ctx.findings.push(A11yAuditFinding {
                rule: A11yAuditRule::ModalMissingFocusableChild,
                severity: A11yAuditSeverity::Error,
                node_id: node.id.clone(),
                message: format!(
                    "modal/dialog `{}` contains no focusable descendant",
                    node.id
                ),
                contrast_ratio: None,
            });
        }
    }
}

fn audit_heading(node: &A11yNode, ctx: &mut AuditContext) {
    let Some(level) = node.state.level else {
        return;
    };
    if !(1..=6).contains(&level) {
        ctx.findings.push(A11yAuditFinding {
            rule: A11yAuditRule::InvalidHeadingLevel,
            severity: A11yAuditSeverity::Error,
            node_id: node.id.clone(),
            message: format!(
                "heading `{}` has invalid level `{level}` (expected 1..=6)",
                node.id
            ),
            contrast_ratio: None,
        });
        return;
    }

    if let Some(prev) = ctx.last_heading_level
        && level > prev + 1
    {
        ctx.findings.push(A11yAuditFinding {
            rule: A11yAuditRule::HeadingLevelSkip,
            severity: A11yAuditSeverity::Warning,
            node_id: node.id.clone(),
            message: format!("heading `{}` skips from H{prev} to H{level}", node.id),
            contrast_ratio: None,
        });
    }
    ctx.last_heading_level = Some(level);
}

fn is_tabbable_ignoring_hidden(node: &A11yNode) -> bool {
    if node.state.disabled {
        return false;
    }
    match node.state.tab_index {
        Some(idx) => idx >= 0,
        None => node.role.is_focusable_by_default(),
    }
}

fn has_non_empty_label(node: &A11yNode) -> bool {
    node.state
        .label
        .as_deref()
        .is_some_and(|label| !label.trim().is_empty())
}

fn has_accessible_name(tree: &A11yTree, node: &A11yNode) -> bool {
    if has_non_empty_label(node) {
        return true;
    }
    let mut visited = HashSet::new();
    visited.insert(node.id.clone());
    has_named_visible_descendant(tree, &node.children, &mut visited)
}

fn has_named_visible_descendant(
    tree: &A11yTree,
    children: &[A11yNodeId],
    visited: &mut HashSet<A11yNodeId>,
) -> bool {
    for child_id in children {
        if !visited.insert(child_id.clone()) {
            continue;
        }
        let Some(child) = tree.node(child_id) else {
            continue;
        };
        if child.state.hidden {
            continue;
        }
        if has_non_empty_label(child) {
            return true;
        }
        if has_named_visible_descendant(tree, &child.children, visited) {
            return true;
        }
    }
    false
}

fn has_focusable_descendant(tree: &A11yTree, root: &A11yNode) -> bool {
    let mut visited = HashSet::new();
    visited.insert(root.id.clone());
    let mut stack: Vec<&A11yNodeId> = root.children.iter().collect();

    while let Some(child_id) = stack.pop() {
        if !visited.insert(child_id.clone()) {
            continue;
        }
        let Some(child) = tree.node(child_id) else {
            continue;
        };
        if child.state.hidden {
            continue;
        }
        if child.is_tabbable() {
            return true;
        }
        for nested in &child.children {
            stack.push(nested);
        }
    }
    false
}
