use thiserror::Error;

/// Typed errors produced by accessibility tree construction, focus management,
/// live announcements, payload parsing, and backend delivery.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum A11yError {
    #[error("accessibility node id must not be empty")]
    EmptyNodeId,

    #[error("accessibility node id `{id}` must not contain control characters")]
    InvalidNodeId { id: String },

    #[error("duplicate accessibility node id `{id}`")]
    DuplicateNodeId { id: String },

    #[error("accessibility node `{id}` was not found in the tree")]
    NodeNotFound { id: String },

    #[error("accessibility node `{id}` is not focusable in the active scope")]
    NotFocusable { id: String },

    #[error("cannot remove accessibility tree root node `{id}`")]
    CannotRemoveRoot { id: String },

    #[error("live region announcement message must not be empty")]
    EmptyAnnouncement,

    #[error("live region announcement politeness must be `polite` or `assertive`")]
    AnnouncementPolitenessOff,

    #[error("heading level `{level}` is invalid; expected 1..=6")]
    InvalidHeadingLevel { level: u8 },

    #[error("invalid accessibility bounds: {message}")]
    InvalidBounds { message: String },

    #[error("focus trap stack is empty")]
    TrapStackEmpty,

    #[error("invalid accessibility plugin payload: {0}")]
    InvalidPayload(String),

    #[error("accessibility backend error: {0}")]
    BackendError(String),
}
