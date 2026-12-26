use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::DialogError;

/// File type filter entry specifying a display label and normalized extensions (without leading dots).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

impl FileFilter {
    /// Creates a validated [`FileFilter`], normalizing leading dots and ASCII casing.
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

    /// Validates and normalizes filter name and extensions (strips leading `.`, lowercases, deduplicates).
    pub fn normalized(&self) -> Result<Self, DialogError> {
        let name = self.name.trim().to_string();
        if name.is_empty() {
            return Err(DialogError::EmptyFilterName);
        }
        if self.extensions.is_empty() {
            return Err(DialogError::EmptyFilterExtensions { filter: name });
        }

        let mut normalized = Vec::with_capacity(self.extensions.len());
        for raw_ext in &self.extensions {
            let trimmed = raw_ext.trim();
            let stripped = trimmed.trim_start_matches('.');
            if stripped.is_empty()
                || stripped.ends_with('.')
                || stripped.contains("..")
                || stripped.contains('/')
                || stripped.contains('\\')
                || stripped.contains('*')
                || stripped.chars().any(char::is_whitespace)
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
    #[serde(default)]
    pub multiple: bool,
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

    pub fn multiple(mut self, multiple: bool) -> Self {
        self.multiple = multiple;
        self
    }

    /// Returns a validated clone with every filter normalized.
    pub fn validated(&self) -> Result<Self, DialogError> {
        let mut filters = Vec::with_capacity(self.filters.len());
        for filter in &self.filters {
            filters.push(filter.normalized()?);
        }
        Ok(Self {
            title: self.title.clone(),
            directory: self.directory.clone(),
            file_name: self.file_name.clone(),
            filters,
            multiple: self.multiple,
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
}
