use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::{self, MockIoHub};
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, DESKTOP_TARGETS, EngineKind, NATIVE_GUI_ENGINES, TargetPlatform,
    lock_or_recover,
};

#[cfg(not(target_arch = "wasm32"))]
use crate::MessageLevel;
use crate::{
    DialogError, FileDialogOptions, MessageButtons, MessageDialogOptions, MessageDialogResult,
};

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

    /// Background-worker entrypoints invoked when `DialogPlugin::on_event` offloads modal work.
    ///
    /// Defaults to the synchronous trait methods; [`NativeDialogBackend`] overrides these to
    /// drive `rfd::AsyncFileDialog` / `rfd::AsyncMessageDialog` so AppKit / Win32 / XDG Portal
    /// dispatch safely from a worker thread without blocking or re-entering `Mutex<AppLifecycle>`.
    fn pick_file_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        self.pick_file(options)
    }

    fn pick_files_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<Vec<PathBuf>>, DialogError> {
        self.pick_files(options)
    }

    fn pick_folder_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        self.pick_folder(options)
    }

    fn save_file_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        self.save_file(options)
    }

    fn message_offloaded(
        &self,
        options: &MessageDialogOptions,
    ) -> Result<MessageDialogResult, DialogError> {
        self.message(options)
    }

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

    fn pick_file_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        (**self).pick_file_offloaded(options)
    }

    fn pick_files_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<Vec<PathBuf>>, DialogError> {
        (**self).pick_files_offloaded(options)
    }

    fn pick_folder_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        (**self).pick_folder_offloaded(options)
    }

    fn save_file_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        (**self).save_file_offloaded(options)
    }

    fn message_offloaded(
        &self,
        options: &MessageDialogOptions,
    ) -> Result<MessageDialogResult, DialogError> {
        (**self).message_offloaded(options)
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
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.pick_file(options);
        }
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
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.pick_files(options);
        }
        let dialog = build_async_file_dialog(options)?;
        Ok(dialog.pick_files().await.map(|handles| {
            handles
                .into_iter()
                .map(|h| h.path().to_path_buf())
                .collect()
        }))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn pick_folder_async(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.pick_folder(options);
        }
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
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.save_file(options);
        }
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
        let validated = options.validated()?;
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.message(&validated);
        }
        let dialog = build_async_message_dialog(&validated);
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
        options: &MessageDialogOptions,
    ) -> Result<MessageDialogResult, DialogError> {
        options.validated()?;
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
fn block_on_dialog_future<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Wake, Waker};

    struct ThreadUnparkWaker(std::thread::Thread);
    impl Wake for ThreadUnparkWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(ThreadUnparkWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut pinned = std::pin::pin!(fut);
    loop {
        match pinned.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => std::thread::park(),
        }
    }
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
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.pick_file(options);
        }
        Ok(build_sync_file_dialog(options)?.pick_file())
    }

    fn pick_files(&self, options: &FileDialogOptions) -> Result<Option<Vec<PathBuf>>, DialogError> {
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.pick_files(options);
        }
        Ok(build_sync_file_dialog(options)?.pick_files())
    }

    fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.pick_folder(options);
        }
        Ok(build_sync_file_dialog(options)?.pick_folder())
    }

    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.save_file(options);
        }
        Ok(build_sync_file_dialog(options)?.save_file())
    }

    fn message(&self, options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError> {
        let validated = options.validated()?;
        if let Some(mock) = MockIoDialogBackend::from_global() {
            return mock.message(&validated);
        }
        Ok(map_rfd_message_result(
            build_sync_message_dialog(&validated).show(),
        ))
    }

    fn pick_file_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        block_on_dialog_future(self.pick_file_async(options))
    }

    fn pick_files_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<Vec<PathBuf>>, DialogError> {
        block_on_dialog_future(self.pick_files_async(options))
    }

    fn pick_folder_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        block_on_dialog_future(self.pick_folder_async(options))
    }

    fn save_file_offloaded(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        block_on_dialog_future(self.save_file_async(options))
    }

    fn message_offloaded(
        &self,
        options: &MessageDialogOptions,
    ) -> Result<MessageDialogResult, DialogError> {
        block_on_dialog_future(self.message_async(options))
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

    fn message(&self, options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError> {
        options.validated()?;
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
        let guard = lock_or_recover(&self.history);
        guard.iter().cloned().collect()
    }

    fn record_history(&self, options: &MessageDialogOptions) {
        let mut guard = lock_or_recover(&self.history);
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
        let validated = options.validated()?;

        #[cfg(target_arch = "wasm32")]
        let result = {
            let window = web_sys::window()
                .ok_or_else(|| DialogError::Backend("browser window is unavailable".to_string()))?;
            let text = format_web_dialog_message(&validated);
            match &validated.buttons {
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
            match &validated.buttons {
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

        self.record_history(&validated);
        Ok(result)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}

#[derive(Debug, Default)]
struct ScriptedState {
    next_file: Option<PathBuf>,
    next_files: Option<Vec<PathBuf>>,
    next_folder: Option<PathBuf>,
    next_save: Option<PathBuf>,
    next_message: Option<MessageDialogResult>,
    next_error: Option<String>,
    invocations: usize,
    seen_file_options: Vec<FileDialogOptions>,
    seen_message_options: Vec<MessageDialogOptions>,
}

/// Deterministic scripted [`DialogBackend`] for unit tests and headless hosts.
///
/// Every picker returns the value configured through the `set_next_*` setters (`None`
/// simulates a user cancel), message dialogs default to [`MessageDialogResult::Cancel`], and
/// [`Self::set_next_error`] makes every subsequent call fail with [`DialogError::Backend`].
/// All invocations and the options they received are recorded.
#[derive(Debug, Default)]
pub struct ScriptedDialogBackend {
    state: Mutex<ScriptedState>,
}

impl ScriptedDialogBackend {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ScriptedState> {
        lock_or_recover(&self.state)
    }

    pub fn set_next_file(&self, path: Option<PathBuf>) {
        self.lock().next_file = path;
    }

    pub fn set_next_files(&self, paths: Option<Vec<PathBuf>>) {
        self.lock().next_files = paths;
    }

    pub fn set_next_folder(&self, path: Option<PathBuf>) {
        self.lock().next_folder = path;
    }

    pub fn set_next_save(&self, path: Option<PathBuf>) {
        self.lock().next_save = path;
    }

    pub fn set_next_message(&self, result: MessageDialogResult) {
        self.lock().next_message = Some(result);
    }

    /// Arms (or clears with `None`) a persistent backend error returned by every call.
    pub fn set_next_error(&self, error: Option<&str>) {
        self.lock().next_error = error.map(str::to_string);
    }

    /// Total number of backend calls received.
    pub fn invocations(&self) -> usize {
        self.lock().invocations
    }

    pub fn recorded_file_options(&self) -> Vec<FileDialogOptions> {
        self.lock().seen_file_options.clone()
    }

    pub fn recorded_message_options(&self) -> Vec<MessageDialogOptions> {
        self.lock().seen_message_options.clone()
    }

    fn file_call<T>(
        &self,
        options: &FileDialogOptions,
        pick: impl FnOnce(&ScriptedState) -> T,
    ) -> Result<T, DialogError> {
        let mut guard = self.lock();
        guard.invocations += 1;
        guard.seen_file_options.push(options.clone());
        if let Some(msg) = guard.next_error.clone() {
            return Err(DialogError::Backend(msg));
        }
        Ok(pick(&guard))
    }
}

impl DialogBackend for ScriptedDialogBackend {
    fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        self.file_call(options, |state| state.next_file.clone())
    }

    fn pick_files(&self, options: &FileDialogOptions) -> Result<Option<Vec<PathBuf>>, DialogError> {
        self.file_call(options, |state| state.next_files.clone())
    }

    fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        self.file_call(options, |state| state.next_folder.clone())
    }

    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        self.file_call(options, |state| state.next_save.clone())
    }

    fn message(&self, options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError> {
        let mut guard = self.lock();
        guard.invocations += 1;
        guard.seen_message_options.push(options.clone());
        if let Some(msg) = guard.next_error.clone() {
            return Err(DialogError::Backend(msg));
        }
        Ok(guard
            .next_message
            .clone()
            .unwrap_or(MessageDialogResult::Cancel))
    }
}

/// [`DialogBackend`] routing every dialog through a shared [`MockIoHub`] so no OS modal panel
/// is ever spawned.
///
/// Responses come from the hub's FIFO queues (a queued `None` simulates user cancel) and fall
/// back to the hub's deterministic defaults when empty. Every call is journaled by the hub.
#[derive(Debug, Clone)]
pub struct MockIoDialogBackend {
    hub: Arc<MockIoHub>,
}

impl MockIoDialogBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self { hub }
    }

    /// Returns a backend bound to [`mock_io::global_hub`] when Mock IO is active.
    pub fn from_global() -> Option<Self> {
        mock_io::global_hub().map(Self::new)
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }
}

fn map_mock_message_choice(choice: &str) -> MessageDialogResult {
    match choice.trim().to_ascii_lowercase().as_str() {
        "ok" => MessageDialogResult::Ok,
        "yes" => MessageDialogResult::Yes,
        "no" => MessageDialogResult::No,
        "cancel" => MessageDialogResult::Cancel,
        _ => MessageDialogResult::Custom(choice.to_string()),
    }
}

impl DialogBackend for MockIoDialogBackend {
    fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Ok(self.hub.dialog_pick_file().map(PathBuf::from))
    }

    fn pick_files(&self, options: &FileDialogOptions) -> Result<Option<Vec<PathBuf>>, DialogError> {
        options.validated()?;
        Ok(self
            .hub
            .dialog_pick_files()
            .map(|paths| paths.into_iter().map(PathBuf::from).collect()))
    }

    fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Ok(self.hub.dialog_pick_folder().map(PathBuf::from))
    }

    fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        options.validated()?;
        Ok(self.hub.dialog_save_file().map(PathBuf::from))
    }

    fn message(&self, options: &MessageDialogOptions) -> Result<MessageDialogResult, DialogError> {
        let validated = options.validated()?;
        let choice = self
            .hub
            .dialog_message(&validated.title, &validated.description);
        Ok(map_mock_message_choice(&choice))
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}
