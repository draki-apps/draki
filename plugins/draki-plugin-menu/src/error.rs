use thiserror::Error;

/// Typed errors produced by menu configuration validation, runtime mutation, and backend lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MenuError {
    #[error("context menu id must not be empty")]
    EmptyMenuId,

    #[error("duplicate context menu id `{id}`")]
    DuplicateMenuId { id: String },

    #[error("menu item id must not be empty")]
    EmptyItemId,

    #[error("duplicate menu item id `{id}`")]
    DuplicateItemId { id: String },

    #[error("menu item `{id}` label must not be empty")]
    EmptyLabel { id: String },

    #[error("submenu `{id}` nesting depth exceeds maximum ({max_depth})")]
    SubmenuDepthExceeded { id: String, max_depth: usize },

    #[error("menu configuration exceeds maximum item count ({max_items})")]
    TooManyItems { max_items: usize },

    #[error("accelerator string must not be empty")]
    EmptyAccelerator,

    #[error("invalid accelerator `{input}`: {reason}")]
    InvalidAccelerator { input: String, reason: String },

    #[error("menu item `{id}` was not found")]
    ItemNotFound { id: String },

    #[error("menu item `{id}` is not a check item")]
    ItemNotCheckable { id: String },

    #[error("context menu `{id}` was not found")]
    ContextMenuNotFound { id: String },

    #[error("menu plugin has not been booted")]
    NotInitialized,

    #[error("invalid `{kind}` plugin payload: {reason}")]
    InvalidPayload { kind: String, reason: String },

    #[error("menu backend operation failed: {0}")]
    BackendFailed(String),
}
