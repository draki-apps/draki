use std::path::PathBuf;

use thiserror::Error;

/// Errors returned by BCP-47 locale parsing, catalog loading, message formatting, and runtime commands.
#[derive(Debug, Error)]
pub enum I18nError {
    #[error("invalid BCP-47 locale `{raw}`: {reason}")]
    InvalidLocale { raw: String, reason: String },

    #[error("invalid translation key: {reason}")]
    InvalidKey { reason: String },

    #[error("failed to parse JSON catalog for locale `{locale}`: {message}")]
    InvalidJson { locale: String, message: String },

    #[error("invalid catalog structure for locale `{locale}`: {reason}")]
    CatalogFormat { locale: String, reason: String },

    #[error("i18n catalog validation failed: {reason}")]
    CatalogValidation { reason: String },

    #[error("failed to read catalog file `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("invalid ICU message template `{template}`: {message}")]
    MessageSyntax { template: String, message: String },

    #[error("invalid i18n plugin payload for command `{command}`: {message}")]
    InvalidEventPayload { command: String, message: String },
}
