use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::DialogError;

/// Maximum permitted raw JSON payload byte length for `"dialog"` plugin events (64 KiB).
pub const MAX_DIALOG_EVENT_PAYLOAD_BYTES: usize = 64 * 1024;

/// Maximum number of file type filters allowed in a single [`FileDialogOptions`].
pub const MAX_DIALOG_FILTERS: usize = 64;

/// Maximum number of extensions allowed in a single [`FileFilter`].
pub const MAX_EXTENSIONS_PER_FILTER: usize = 128;

/// Maximum byte length allowed for a [`FileFilter`] display label.
pub const MAX_FILTER_NAME_BYTES: usize = 256;

/// Maximum byte length allowed for an individual file extension in a [`FileFilter`].
pub const MAX_EXTENSION_BYTES: usize = 64;

/// Maximum byte length allowed for a dialog window title.
pub const MAX_DIALOG_TITLE_BYTES: usize = 512;

/// Maximum byte length allowed for a message dialog body description (16 KiB).
pub const MAX_DIALOG_DESCRIPTION_BYTES: usize = 16 * 1024;

/// Maximum byte length allowed for a default save-dialog file name.
pub const MAX_DIALOG_FILE_NAME_BYTES: usize = 255;

/// Maximum byte length allowed for a custom message-dialog button label.
pub const MAX_DIALOG_BUTTON_LABEL_BYTES: usize = 128;

/// Sanitizes a single-line dialog string (filter label, title, button label) by collapsing
/// line breaks and tabs (`\r\n`, `\r`, `\n`, `\t`, U+2028, U+2029) into single spaces and
/// stripping all remaining C0/C1 control characters.
pub fn sanitize_dialog_single_line(raw: &str) -> String {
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
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Sanitizes a multi-line message dialog description by normalizing `\r\n`, `\r`, U+2028, and
/// U+2029 to `\n`, preserving `\n` and `\t`, and stripping all remaining C0/C1 control characters.
pub fn sanitize_dialog_multiline(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                out.push('\n');
            }
            '\n' | '\t' => out.push(ch),
            '\u{2028}' | '\u{2029}' => out.push('\n'),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn validate_single_line_field(
    field_name: &str,
    raw: &str,
    max_bytes: usize,
) -> Result<String, DialogError> {
    if raw.contains('\0') {
        return Err(DialogError::Backend(format!(
            "dialog {field_name} must not contain NUL bytes"
        )));
    }
    if raw.len() > max_bytes {
        return Err(DialogError::Backend(format!(
            "dialog {field_name} exceeds maximum length ({} > {max_bytes} bytes)",
            raw.len()
        )));
    }
    Ok(sanitize_dialog_single_line(raw))
}

/// File type filter entry specifying a display label and normalized extensions (without leading dots).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

impl FileFilter {
    /// Creates a validated [`FileFilter`], normalizing leading dots, control chars, and ASCII casing.
    pub fn new(
        name: impl Into<String>,
        extensions: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, DialogError> {
        let raw = Self {
            name: name.into(),
            extensions: extensions
                .into_iter()
                .map(|ext| ext.as_ref().to_string())
                .collect(),
        };
        raw.normalized()
    }

    /// Validates and normalizes filter name and extensions (sanitizes control chars/newlines,
    /// strips leading `.`, lowercases, deduplicates, and blocks mask/wildcard/path injection).
    pub fn normalized(&self) -> Result<Self, DialogError> {
        if self.name.contains('\0') {
            return Err(DialogError::InvalidFilterName {
                name: self.name.trim().to_string(),
            });
        }
        if self.name.len() > MAX_FILTER_NAME_BYTES {
            return Err(DialogError::Backend(format!(
                "file dialog filter name exceeds maximum length ({} > {MAX_FILTER_NAME_BYTES} bytes)",
                self.name.len()
            )));
        }

        let name = sanitize_dialog_single_line(&self.name).trim().to_string();
        if name.is_empty() {
            return Err(DialogError::EmptyFilterName);
        }
        if self.extensions.is_empty() {
            return Err(DialogError::EmptyFilterExtensions { filter: name });
        }
        if self.extensions.len() > MAX_EXTENSIONS_PER_FILTER {
            return Err(DialogError::Backend(format!(
                "file dialog filter `{name}` exceeds maximum extension count ({} > {MAX_EXTENSIONS_PER_FILTER})",
                self.extensions.len()
            )));
        }

        let mut normalized = Vec::with_capacity(self.extensions.len());
        for raw_ext in &self.extensions {
            if raw_ext.len() > MAX_EXTENSION_BYTES || raw_ext.chars().any(char::is_control) {
                return Err(DialogError::InvalidExtension {
                    filter: name,
                    extension: raw_ext.clone(),
                });
            }
            let trimmed = raw_ext.trim();
            let stripped = trimmed.trim_start_matches('.');
            if stripped.is_empty()
                || stripped.ends_with('.')
                || stripped.contains("..")
                || stripped.chars().any(char::is_whitespace)
                || stripped.chars().any(|ch| {
                    matches!(
                        ch,
                        '/' | '\\' | '*' | '?' | ';' | ':' | ',' | '|' | '<' | '>' | '"'
                    )
                })
            {
                return Err(DialogError::InvalidExtension {
                    filter: name,
                    extension: raw_ext.clone(),
                });
            }
            let lower = stripped.to_ascii_lowercase();
            if !normalized.contains(&lower) {
                normalized.push(lower);
            }
        }

        Ok(Self {
            name,
            extensions: normalized,
        })
    }
}

/// Builder configuration for file open, folder open, and file save dialogs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDialogOptions {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub directory: Option<PathBuf>,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub filters: Vec<FileFilter>,
}

impl FileDialogOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.directory = Some(directory.into());
        self
    }

    pub fn file_name(mut self, file_name: impl Into<String>) -> Self {
        self.file_name = Some(file_name.into());
        self
    }

    pub fn add_filter(mut self, filter: FileFilter) -> Self {
        self.filters.push(filter);
        self
    }

    pub fn filter(
        mut self,
        name: impl Into<String>,
        extensions: &[&str],
    ) -> Result<Self, DialogError> {
        let filter = FileFilter::new(name, extensions.iter().copied())?;
        self.filters.push(filter);
        Ok(self)
    }

    /// Returns a validated clone with bounds checked, titles sanitized, and every filter normalized.
    pub fn validated(&self) -> Result<Self, DialogError> {
        if self.filters.len() > MAX_DIALOG_FILTERS {
            return Err(DialogError::Backend(format!(
                "file dialog exceeds maximum filter count ({} > {MAX_DIALOG_FILTERS})",
                self.filters.len()
            )));
        }

        let title = match &self.title {
            Some(raw) => Some(validate_single_line_field(
                "title",
                raw,
                MAX_DIALOG_TITLE_BYTES,
            )?),
            None => None,
        };

        if let Some(dir) = &self.directory {
            let lossy = dir.as_os_str().to_string_lossy();
            if lossy.chars().any(char::is_control) {
                return Err(DialogError::Backend(
                    "dialog directory path must not contain control characters or NUL bytes"
                        .to_string(),
                ));
            }
        }

        let file_name = match &self.file_name {
            Some(raw) => {
                if raw.contains('\0') || raw.chars().any(char::is_control) {
                    return Err(DialogError::Backend(
                        "dialog file_name must not contain control characters or NUL bytes"
                            .to_string(),
                    ));
                }
                if raw.len() > MAX_DIALOG_FILE_NAME_BYTES {
                    return Err(DialogError::Backend(format!(
                        "dialog file_name exceeds maximum length ({} > {MAX_DIALOG_FILE_NAME_BYTES} bytes)",
                        raw.len()
                    )));
                }
                if raw == "."
                    || raw == ".."
                    || raw.contains('/')
                    || raw.contains('\\')
                    || raw.contains("..")
                {
                    return Err(DialogError::Backend(
                        "dialog file_name must be a plain file name without path separators or `..`"
                            .to_string(),
                    ));
                }
                Some(raw.clone())
            }
            None => None,
        };

        let mut filters = Vec::with_capacity(self.filters.len());
        for filter in &self.filters {
            filters.push(filter.normalized()?);
        }
        Ok(Self {
            title,
            directory: self.directory.clone(),
            file_name,
            filters,
        })
    }
}

/// Visual severity level for a message dialog.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageLevel {
    #[default]
    Info,
    Warning,
    Error,
}

/// Button configuration displayed by a message dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageButtons {
    #[default]
    Ok,
    OkCancel,
    YesNo,
    YesNoCancel,
    OkCustom(String),
    OkCancelCustom(String, String),
    YesNoCancelCustom(String, String, String),
}

impl MessageButtons {
    pub fn validated(&self) -> Result<Self, DialogError> {
        match self {
            Self::Ok => Ok(Self::Ok),
            Self::OkCancel => Ok(Self::OkCancel),
            Self::YesNo => Ok(Self::YesNo),
            Self::YesNoCancel => Ok(Self::YesNoCancel),
            Self::OkCustom(ok) => Ok(Self::OkCustom(validate_single_line_field(
                "button label",
                ok,
                MAX_DIALOG_BUTTON_LABEL_BYTES,
            )?)),
            Self::OkCancelCustom(ok, cancel) => Ok(Self::OkCancelCustom(
                validate_single_line_field("button label", ok, MAX_DIALOG_BUTTON_LABEL_BYTES)?,
                validate_single_line_field("button label", cancel, MAX_DIALOG_BUTTON_LABEL_BYTES)?,
            )),
            Self::YesNoCancelCustom(yes, no, cancel) => Ok(Self::YesNoCancelCustom(
                validate_single_line_field("button label", yes, MAX_DIALOG_BUTTON_LABEL_BYTES)?,
                validate_single_line_field("button label", no, MAX_DIALOG_BUTTON_LABEL_BYTES)?,
                validate_single_line_field("button label", cancel, MAX_DIALOG_BUTTON_LABEL_BYTES)?,
            )),
        }
    }
}

/// User selection returned by a message dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageDialogResult {
    Yes,
    No,
    Ok,
    Cancel,
    Custom(String),
}

impl MessageDialogResult {
    pub fn is_confirmed(&self) -> bool {
        matches!(self, Self::Yes | Self::Ok)
    }
}

/// Builder configuration for native alert / confirmation message dialogs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDialogOptions {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub level: MessageLevel,
    #[serde(default)]
    pub buttons: MessageButtons,
}

impl MessageDialogOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn level(mut self, level: MessageLevel) -> Self {
        self.level = level;
        self
    }

    pub fn buttons(mut self, buttons: MessageButtons) -> Self {
        self.buttons = buttons;
        self
    }

    /// Validates byte bounds, rejects NUL bytes, and sanitizes control characters in title,
    /// description, and custom button labels.
    pub fn validated(&self) -> Result<Self, DialogError> {
        let title = validate_single_line_field("title", &self.title, MAX_DIALOG_TITLE_BYTES)?;
        if self.description.contains('\0') {
            return Err(DialogError::Backend(
                "dialog description must not contain NUL bytes".to_string(),
            ));
        }
        if self.description.len() > MAX_DIALOG_DESCRIPTION_BYTES {
            return Err(DialogError::Backend(format!(
                "dialog description exceeds maximum length ({} > {MAX_DIALOG_DESCRIPTION_BYTES} bytes)",
                self.description.len()
            )));
        }
        let description = sanitize_dialog_multiline(&self.description);
        let buttons = self.buttons.validated()?;

        Ok(Self {
            title,
            description,
            level: self.level,
            buttons,
        })
    }
}
