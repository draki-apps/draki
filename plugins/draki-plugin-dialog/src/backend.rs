use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, DESKTOP_TARGETS, EngineKind, NATIVE_GUI_ENGINES, TargetPlatform,
};

use crate::{
    DialogError, FileDialogOptions, MessageButtons, MessageDialogOptions, MessageDialogResult,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::MessageLevel;

/// Default maximum number of message dialog requests retained in [`WebDialogBackend`]'s ring
/// buffer.
pub const DEFAULT_WEB_HISTORY_CAPACITY: usize = 256;

/// Abstraction over native file pickers, folder pickers, save dialogs, and message dialogs.
pub trait DialogBackend: Send + Sync {
    fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError>;
    fn pick_files(&self, options: &FileDialogOptions) -> Result<Option<Vec<PathBuf>>, DialogError>;
    fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError>;
    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError>;
    fn message(&self, options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError>;

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    /// Declares the rendering engines supported by this backend.
    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}

impl<B: DialogBackend + ?Sized> DialogBackend for Arc<B> {
    fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        (**self).pick_file(options)
    }

    fn pick_files(&self, options: &FileDialogOptions) -> Result<Option<Vec<PathBuf>>, DialogError> {
        (**self).pick_files(options)
    }

    fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        (**self).pick_folder(options)
    }

    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        (**self).save_file(options)
    }

    fn message(&self, options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError> {
        (**self).message(options)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        (**self).supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        (**self).supported_engines()
    }
}

/// Native OS dialog backend powered by `rfd` (XDG Desktop Portal on Linux, AppKit on macOS, Win32 on Windows).
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeDialogBackend;

impl NativeDialogBackend {
    pub fn new() -> Self {
        Self
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn pick_file_async(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        let dialog = build_async_file_dialog(options)?;
        Ok(dialog
            .pick_file()
            .await
            .map(|handle| handle.path().to_path_buf()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn pick_files_async(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<Vec<PathBuf>>, DialogError> {
        let dialog = build_async_file_dialog(options)?;
        Ok(dialog
            .pick_files()
            .await
            .map(|handles| handles.into_iter().map(|h| h.path().to_path_buf()).collect()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn pick_folder_async(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        let dialog = build_async_file_dialog(options)?;
        Ok(dialog
            .pick_folder()
            .await
            .map(|handle| handle.path().to_path_buf()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn save_file_async(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        let dialog = build_async_file_dialog(options)?;
        Ok(dialog
            .save_file()
            .await
            .map(|handle| handle.path().to_path_buf()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn message_async(
        &self,
        options: &MessageDialogOptions,
    ) -> Result<MessageDialogResult, DialogError> {
        let dialog = build_async_message_dialog(options);
        Ok(map_rfd_message_result(dialog.show().await))
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn pick_file_async(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "native async file dialog requires a desktop target".to_string(),
        ))
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn pick_files_async(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<Vec<PathBuf>>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "native async multi-file dialog requires a desktop target".to_string(),
        ))
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn pick_folder_async(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "native async folder dialog requires a desktop target".to_string(),
        ))
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn save_file_async(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "native async save file dialog requires a desktop target".to_string(),
        ))
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn message_async(
        &self,
        _options: &MessageDialogOptions,
    ) -> Result<MessageDialogResult, DialogError> {
        Err(DialogError::Unsupported(
            "native async message dialog requires a desktop target".to_string(),
        ))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn build_sync_file_dialog(options: &FileDialogOptions) -> Result<rfd::FileDialog, DialogError> {
    let validated = options.validated()?;
    let mut dialog = rfd::FileDialog::new();
    if let Some(title) = validated.title {
        dialog = dialog.set_title(title);
    }
    if let Some(directory) = validated.directory {
        dialog = dialog.set_directory(directory);
    }
    if let Some(file_name) = validated.file_name {
        dialog = dialog.set_file_name(file_name);
    }
    for filter in validated.filters {
        dialog = dialog.add_filter(filter.name, &filter.extensions);
    }
    Ok(dialog)
}

#[cfg(not(target_arch = "wasm32"))]
fn build_async_file_dialog(
    options: &FileDialogOptions,
) -> Result<rfd::AsyncFileDialog, DialogError> {
    let validated = options.validated()?;
    let mut dialog = rfd::AsyncFileDialog::new();
    if let Some(title) = validated.title {
        dialog = dialog.set_title(title);
    }
    if let Some(directory) = validated.directory {
        dialog = dialog.set_directory(directory);
    }
    if let Some(file_name) = validated.file_name {
        dialog = dialog.set_file_name(file_name);
    }
    for filter in validated.filters {
        dialog = dialog.add_filter(filter.name, &filter.extensions);
    }
    Ok(dialog)
}

#[cfg(not(target_arch = "wasm32"))]
fn map_level(level: MessageLevel) -> rfd::MessageLevel {
    match level {
        MessageLevel::Info => rfd::MessageLevel::Info,
        MessageLevel::Warning => rfd::MessageLevel::Warning,
        MessageLevel::Error => rfd::MessageLevel::Error,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn map_buttons(buttons: &MessageButtons) -> rfd::MessageButtons {
    match buttons {
        MessageButtons::Ok => rfd::MessageButtons::Ok,
        MessageButtons::OkCancel => rfd::MessageButtons::OkCancel,
        MessageButtons::YesNo => rfd::MessageButtons::YesNo,
        MessageButtons::YesNoCancel => rfd::MessageButtons::YesNoCancel,
        MessageButtons::OkCustom(ok) => rfd::MessageButtons::OkCustom(ok.clone()),
        MessageButtons::OkCancelCustom(ok, cancel) => {
            rfd::MessageButtons::OkCancelCustom(ok.clone(), cancel.clone())
        }
        MessageButtons::YesNoCancelCustom(yes, no, cancel) => {
            rfd::MessageButtons::YesNoCancelCustom(yes.clone(), no.clone(), cancel.clone())
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn build_sync_message_dialog(options: &MessageDialogOptions) -> rfd::MessageDialog {
    rfd::MessageDialog::new()
        .set_title(&options.title)
        .set_description(&options.description)
        .set_level(map_level(options.level))
        .set_buttons(map_buttons(&options.buttons))
}

#[cfg(not(target_arch = "wasm32"))]
fn build_async_message_dialog(options: &MessageDialogOptions) -> rfd::AsyncMessageDialog {
    rfd::AsyncMessageDialog::new()
        .set_title(&options.title)
        .set_description(&options.description)
        .set_level(map_level(options.level))
        .set_buttons(map_buttons(&options.buttons))
}

#[cfg(not(target_arch = "wasm32"))]
fn map_rfd_message_result(result: rfd::MessageDialogResult) -> MessageDialogResult {
    match result {
        rfd::MessageDialogResult::Yes => MessageDialogResult::Yes,
        rfd::MessageDialogResult::No => MessageDialogResult::No,
        rfd::MessageDialogResult::Ok => MessageDialogResult::Ok,
        rfd::MessageDialogResult::Cancel => MessageDialogResult::Cancel,
        rfd::MessageDialogResult::Custom(label) => MessageDialogResult::Custom(label),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl DialogBackend for NativeDialogBackend {
    fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        Ok(build_sync_file_dialog(options)?.pick_file())
    }

    fn pick_files(&self, options: &FileDialogOptions) -> Result<Option<Vec<PathBuf>>, DialogError> {
        Ok(build_sync_file_dialog(options)?.pick_files())
    }

    fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        Ok(build_sync_file_dialog(options)?.pick_folder())
    }

    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        Ok(build_sync_file_dialog(options)?.save_file())
    }

    fn message(&self, options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError> {
        Ok(map_rfd_message_result(
            build_sync_message_dialog(options).show(),
        ))
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
    }
}

#[cfg(target_arch = "wasm32")]
impl DialogBackend for NativeDialogBackend {
    fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "synchronous file dialogs are unavailable on wasm32".to_string(),
        ))
    }

    fn pick_files(&self, options: &FileDialogOptions) -> Result<Option<Vec<PathBuf>>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "synchronous multi-file dialogs are unavailable on wasm32".to_string(),
        ))
    }

    fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "folder picker dialogs are unavailable on wasm32".to_string(),
        ))
    }

    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "synchronous save file dialogs are unavailable on wasm32".to_string(),
        ))
    }

    fn message(&self, _options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError> {
        Err(DialogError::Unsupported(
            "synchronous message dialogs are unavailable on wasm32".to_string(),
        ))
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        DESKTOP_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        NATIVE_GUI_ENGINES
    }
}

/// Web / browser [`DialogBackend`] implementing message alerts/confirmations via
/// `window.alert` / `window.confirm` on `wasm32` (and deterministic headless simulation on native
/// test targets), while returning [`DialogError::Unsupported`] for synchronous filesystem pickers.
#[derive(Debug)]
pub struct WebDialogBackend {
    default_confirm: bool,
    history: Mutex<VecDeque<MessageDialogOptions>>,
    max_history: usize,
}

impl Default for WebDialogBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WebDialogBackend {
    pub fn new() -> Self {
        Self::with_default_confirm(true)
    }

    pub fn with_default_confirm(default_confirm: bool) -> Self {
        Self {
            default_confirm,
            history: Mutex::new(VecDeque::with_capacity(DEFAULT_WEB_HISTORY_CAPACITY)),
            max_history: DEFAULT_WEB_HISTORY_CAPACITY,
        }
    }

    /// Limits the number of message dialog requests retained in memory (minimum 1, FIFO eviction).
    pub fn with_history_capacity(mut self, max_history: usize) -> Self {
        let cap = max_history.max(1);
        self.max_history = cap;
        self.history = Mutex::new(VecDeque::with_capacity(
            cap.min(DEFAULT_WEB_HISTORY_CAPACITY),
        ));
        self
    }

    /// Returns the fallback confirmation answer used in headless non-browser environments.
    pub fn default_confirm(&self) -> bool {
        self.default_confirm
    }

    /// Returns bounded message dialog requests successfully shown through this backend.
    pub fn history(&self) -> Vec<MessageDialogOptions> {
        let guard = self.history.lock().expect("web dialog mutex poisoned");
        guard.iter().cloned().collect()
    }

    fn record_history(&self, options: &MessageDialogOptions) {
        let mut guard = self.history.lock().expect("web dialog mutex poisoned");
        while guard.len() >= self.max_history {
            guard.pop_front();
        }
        guard.push_back(options.clone());
    }
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn format_web_dialog_message(options: &MessageDialogOptions) -> String {
    match (options.title.trim(), options.description.trim()) {
        ("", desc) => desc.to_string(),
        (title, "") => title.to_string(),
        (title, desc) => format!("{title}\n\n{desc}"),
    }
}

impl DialogBackend for WebDialogBackend {
    fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "synchronous filesystem file picker is unavailable in web browsers".to_string(),
        ))
    }

    fn pick_files(&self, options: &FileDialogOptions) -> Result<Option<Vec<PathBuf>>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "synchronous filesystem multi-file picker is unavailable in web browsers".to_string(),
        ))
    }

    fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "synchronous filesystem folder picker is unavailable in web browsers".to_string(),
        ))
    }

    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Err(DialogError::Unsupported(
            "synchronous filesystem save dialog is unavailable in web browsers".to_string(),
        ))
    }

    fn message(&self, options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError> {
        #[cfg(target_arch = "wasm32")]
        let result = {
            let window = web_sys::window()
                .ok_or_else(|| DialogError::Backend("browser window is unavailable".to_string()))?;
            let text = format_web_dialog_message(options);
            match &options.buttons {
                MessageButtons::Ok => {
                    window
                        .alert_with_message(&text)
                        .map_err(|_| DialogError::Backend("window.alert failed".to_string()))?;
                    MessageDialogResult::Ok
                }
                MessageButtons::OkCustom(label) => {
                    window
                        .alert_with_message(&text)
                        .map_err(|_| DialogError::Backend("window.alert failed".to_string()))?;
                    MessageDialogResult::Custom(label.clone())
                }
                MessageButtons::OkCancel => {
                    let confirmed = window
                        .confirm_with_message(&text)
                        .map_err(|_| DialogError::Backend("window.confirm failed".to_string()))?;
                    if confirmed {
                        MessageDialogResult::Ok
                    } else {
                        MessageDialogResult::Cancel
                    }
                }
                MessageButtons::YesNo => {
                    let confirmed = window
                        .confirm_with_message(&text)
                        .map_err(|_| DialogError::Backend("window.confirm failed".to_string()))?;
                    if confirmed {
                        MessageDialogResult::Yes
                    } else {
                        MessageDialogResult::No
                    }
                }
                MessageButtons::YesNoCancel => {
                    let confirmed = window
                        .confirm_with_message(&text)
                        .map_err(|_| DialogError::Backend("window.confirm failed".to_string()))?;
                    if confirmed {
                        MessageDialogResult::Yes
                    } else {
                        MessageDialogResult::Cancel
                    }
                }
                MessageButtons::OkCancelCustom(ok_label, cancel_label) => {
                    let confirmed = window
                        .confirm_with_message(&text)
                        .map_err(|_| DialogError::Backend("window.confirm failed".to_string()))?;
                    MessageDialogResult::Custom(if confirmed {
                        ok_label.clone()
                    } else {
                        cancel_label.clone()
                    })
                }
                MessageButtons::YesNoCancelCustom(yes_label, _no_label, cancel_label) => {
                    let confirmed = window
                        .confirm_with_message(&text)
                        .map_err(|_| DialogError::Backend("window.confirm failed".to_string()))?;
                    MessageDialogResult::Custom(if confirmed {
                        yes_label.clone()
                    } else {
                        cancel_label.clone()
                    })
                }
            }
        };

        #[cfg(not(target_arch = "wasm32"))]
        let result = {
            let confirmed = self.default_confirm;
            match &options.buttons {
                MessageButtons::Ok => MessageDialogResult::Ok,
                MessageButtons::OkCustom(label) => MessageDialogResult::Custom(label.clone()),
                MessageButtons::OkCancel => {
                    if confirmed {
                        MessageDialogResult::Ok
                    } else {
                        MessageDialogResult::Cancel
                    }
                }
                MessageButtons::YesNo => {
                    if confirmed {
                        MessageDialogResult::Yes
                    } else {
                        MessageDialogResult::No
                    }
                }
                MessageButtons::YesNoCancel => {
                    if confirmed {
                        MessageDialogResult::Yes
                    } else {
                        MessageDialogResult::Cancel
                    }
                }
                MessageButtons::OkCancelCustom(ok_label, cancel_label) => {
                    MessageDialogResult::Custom(if confirmed {
                        ok_label.clone()
                    } else {
                        cancel_label.clone()
                    })
                }
                MessageButtons::YesNoCancelCustom(yes_label, _no_label, cancel_label) => {
                    MessageDialogResult::Custom(if confirmed {
                        yes_label.clone()
                    } else {
                        cancel_label.clone()
                    })
                }
            }
        };

        self.record_history(options);
        Ok(result)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}
