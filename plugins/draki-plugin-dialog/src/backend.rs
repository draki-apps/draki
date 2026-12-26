use std::path::PathBuf;
use std::sync::Arc;

use crate::{DialogError, FileDialogOptions, MessageDialogOptions, MessageDialogResult};
#[cfg(not(target_arch = "wasm32"))]
use crate::{MessageButtons, MessageLevel};

/// Abstraction over native file pickers, folder pickers, save dialogs, and message dialogs.
pub trait DialogBackend: Send + Sync {
    fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError>;
    fn pick_files(&self, options: &FileDialogOptions) -> Result<Option<Vec<PathBuf>>, DialogError>;
    fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError>;
    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError>;
    fn message(&self, options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError>;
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
}
