//! Cross-platform native file picker, folder picker, save, and message dialog plugin for Draki.

mod backend;
mod error;
mod options;

use std::path::PathBuf;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use draki_runtime::PluginTaskWorker;
use draki_runtime::{
    AppHandle, BootContext, DrakiPlugin, EngineKind, PluginError, SystemEvent, TargetPlatform,
};
use serde::Serialize;

pub use backend::{
    DEFAULT_WEB_HISTORY_CAPACITY, DialogBackend, MockIoDialogBackend, NativeDialogBackend,
    ScriptedDialogBackend, WebDialogBackend,
};
pub use error::DialogError;
pub use options::{
    FileDialogOptions, FileFilter, MAX_DIALOG_BUTTON_LABEL_BYTES, MAX_DIALOG_DESCRIPTION_BYTES,
    MAX_DIALOG_EVENT_PAYLOAD_BYTES, MAX_DIALOG_FILE_NAME_BYTES, MAX_DIALOG_FILTERS,
    MAX_DIALOG_TITLE_BYTES, MAX_EXTENSION_BYTES, MAX_EXTENSIONS_PER_FILTER, MAX_FILTER_NAME_BYTES,
    MessageButtons, MessageDialogOptions, MessageDialogResult, MessageLevel,
    sanitize_dialog_multiline, sanitize_dialog_single_line,
};

/// Cross-platform dialog plugin with runtime filter validation and `AppHandle` result dispatch.
pub struct DialogPlugin<B: DialogBackend = NativeDialogBackend> {
    backend: Arc<B>,
    handle: Option<AppHandle>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: PluginTaskWorker,
}

impl DialogPlugin<NativeDialogBackend> {
    /// Creates a dialog plugin backed by [`NativeDialogBackend`].
    ///
    /// When `draki_runtime::mock_io::global_hub()` is active (e.g. `DRAKI_MOCK_IO=1`), the
    /// native backend transparently routes every dialog through [`MockIoDialogBackend`], so no
    /// modal OS panel is ever spawned and responses are deterministic.
    pub fn native() -> Self {
        Self::new(NativeDialogBackend::new())
    }
}

impl DialogPlugin<WebDialogBackend> {
    /// Creates a dialog plugin backed by [`WebDialogBackend`] for Web/DOM targets.
    pub fn web() -> Self {
        Self::new(WebDialogBackend::new())
    }
}

impl<B: DialogBackend> DialogPlugin<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend: Arc::new(backend),
            handle: None,
            #[cfg(not(target_arch = "wasm32"))]
            worker: PluginTaskWorker::new("draki-dialog-worker"),
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.pick_file(&validated)?;
        self.emit_if_attached("pick_file_result", &result)?;
        Ok(result)
    }

    pub fn pick_files(
        &self,
        options: &FileDialogOptions,
    ) -> Result<Option<Vec<PathBuf>>, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.pick_files(&validated)?;
        self.emit_if_attached("pick_files_result", &result)?;
        Ok(result)
    }

    pub fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.pick_folder(&validated)?;
        self.emit_if_attached("pick_folder_result", &result)?;
        Ok(result)
    }

    pub fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.save_file(&validated)?;
        self.emit_if_attached("save_file_result", &result)?;
        Ok(result)
    }

    pub fn message(
        &self,
        options: &MessageDialogOptions,
    ) -> Result<MessageDialogResult, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.message(&validated)?;
        self.emit_if_attached("message_result", &result)?;
        Ok(result)
    }

    pub fn pick_file_and_emit(
        &self,
        handle: &AppHandle,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.pick_file(&validated)?;
        emit_result(handle, "pick_file_result", &result)?;
        Ok(result)
    }

    pub fn pick_files_and_emit(
        &self,
        handle: &AppHandle,
        options: &FileDialogOptions,
    ) -> Result<Option<Vec<PathBuf>>, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.pick_files(&validated)?;
        emit_result(handle, "pick_files_result", &result)?;
        Ok(result)
    }

    pub fn pick_folder_and_emit(
        &self,
        handle: &AppHandle,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.pick_folder(&validated)?;
        emit_result(handle, "pick_folder_result", &result)?;
        Ok(result)
    }

    pub fn save_file_and_emit(
        &self,
        handle: &AppHandle,
        options: &FileDialogOptions,
    ) -> Result<Option<PathBuf>, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.save_file(&validated)?;
        emit_result(handle, "save_file_result", &result)?;
        Ok(result)
    }

    pub fn message_and_emit(
        &self,
        handle: &AppHandle,
        options: &MessageDialogOptions,
    ) -> Result<MessageDialogResult, DialogError> {
        let validated = options.validated()?;
        let result = self.backend.message(&validated)?;
        emit_result(handle, "message_result", &result)?;
        Ok(result)
    }

    fn emit_if_attached<T: Serialize>(&self, kind: &str, value: &T) -> Result<(), DialogError> {
        let Some(ref handle) = self.handle else {
            return Ok(());
        };
        emit_result(handle, kind, value)
    }
}

fn emit_result<T: Serialize>(handle: &AppHandle, kind: &str, value: &T) -> Result<(), DialogError> {
    let payload = serde_json::to_string(value)?;
    handle.emit_plugin_event("dialog", kind, payload)?;
    Ok(())
}

fn execute_dialog_command<B: DialogBackend>(
    backend: &B,
    handle: &AppHandle,
    kind: &str,
    payload: &str,
) {
    if payload.len() > MAX_DIALOG_EVENT_PAYLOAD_BYTES {
        let err = DialogError::Backend(format!(
            "dialog event payload exceeds maximum length ({} > {MAX_DIALOG_EVENT_PAYLOAD_BYTES} bytes)",
            payload.len()
        ));
        let _ = handle.emit_plugin_event("dialog", "error", err.to_string());
        return;
    }

    let outcome: Result<(), DialogError> = match kind {
        "pick_file" => serde_json::from_str::<FileDialogOptions>(payload)
            .map_err(DialogError::from)
            .and_then(|opts| opts.validated())
            .and_then(|validated| {
                let res = backend.pick_file_offloaded(&validated)?;
                emit_result(handle, "pick_file_result", &res)
            }),
        "pick_files" => serde_json::from_str::<FileDialogOptions>(payload)
            .map_err(DialogError::from)
            .and_then(|opts| opts.validated())
            .and_then(|validated| {
                let res = backend.pick_files_offloaded(&validated)?;
                emit_result(handle, "pick_files_result", &res)
            }),
        "pick_folder" => serde_json::from_str::<FileDialogOptions>(payload)
            .map_err(DialogError::from)
            .and_then(|opts| opts.validated())
            .and_then(|validated| {
                let res = backend.pick_folder_offloaded(&validated)?;
                emit_result(handle, "pick_folder_result", &res)
            }),
        "save_file" => serde_json::from_str::<FileDialogOptions>(payload)
            .map_err(DialogError::from)
            .and_then(|opts| opts.validated())
            .and_then(|validated| {
                let res = backend.save_file_offloaded(&validated)?;
                emit_result(handle, "save_file_result", &res)
            }),
        "message" => serde_json::from_str::<MessageDialogOptions>(payload)
            .map_err(DialogError::from)
            .and_then(|opts| opts.validated())
            .and_then(|validated| {
                let res = backend.message_offloaded(&validated)?;
                emit_result(handle, "message_result", &res)
            }),
        _ => return,
    };

    if let Err(err) = outcome {
        let _ = handle.emit_plugin_event("dialog", "error", err.to_string());
    }
}

impl<B: DialogBackend + 'static> DrakiPlugin for DialogPlugin<B> {
    fn name(&self) -> &'static str {
        "dialog"
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        self.backend.supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        self.backend.supported_engines()
    }

    fn on_boot(&mut self, ctx: &BootContext) -> Result<(), PluginError> {
        self.handle = Some(ctx.handle().clone());
        Ok(())
    }

    fn on_event(&mut self, ctx: &BootContext, event: &SystemEvent) {
        let SystemEvent::Plugin(plugin_event) = event else {
            return;
        };
        if plugin_event.plugin != self.name() {
            return;
        }
        if !matches!(
            plugin_event.kind.as_str(),
            "pick_file" | "pick_files" | "pick_folder" | "save_file" | "message"
        ) {
            return;
        }

        if plugin_event.payload.len() > MAX_DIALOG_EVENT_PAYLOAD_BYTES {
            let err_msg = DialogError::Backend(format!(
                "dialog event payload exceeds maximum length ({} > {MAX_DIALOG_EVENT_PAYLOAD_BYTES} bytes)",
                plugin_event.payload.len()
            ))
            .to_string();
            #[cfg(not(target_arch = "wasm32"))]
            {
                let handle = ctx.handle().clone();
                if let Err(submit_err) = self.worker.submit(move || {
                    let _ = handle.emit_plugin_event("dialog", "error", err_msg);
                }) {
                    let _ =
                        ctx.handle()
                            .emit_plugin_event("dialog", "error", submit_err.to_string());
                }
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = ctx.handle().emit_plugin_event("dialog", "error", err_msg);
            }
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let backend = Arc::clone(&self.backend);
            let handle = ctx.handle().clone();
            let kind = plugin_event.kind.clone();
            let payload = plugin_event.payload.clone();
            if let Err(err) = self.worker.submit(move || {
                execute_dialog_command(&*backend, &handle, &kind, &payload);
            }) {
                let _ = ctx
                    .handle()
                    .emit_plugin_event("dialog", "error", err.to_string());
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            execute_dialog_command(
                &*self.backend,
                ctx.handle(),
                &plugin_event.kind,
                &plugin_event.payload,
            );
        }
    }

    fn on_shutdown(&mut self, _ctx: &BootContext) {
        #[cfg(not(target_arch = "wasm32"))]
        self.worker.stop();
        self.handle = None;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use draki_runtime::{
        ALL_ENGINES, ALL_TARGETS, AppCommand, AppLifecycle, CommandTryRecvError, DESKTOP_TARGETS,
        EngineKind, NATIVE_GUI_ENGINES, PluginEvent, lock_or_recover,
    };

    use super::*;

    #[derive(Default)]
    struct MockState {
        next_file: Option<PathBuf>,
        next_files: Option<Vec<PathBuf>>,
        next_folder: Option<PathBuf>,
        next_save: Option<PathBuf>,
        next_message: Option<MessageDialogResult>,
        next_error: Option<String>,
        seen_file_options: Vec<FileDialogOptions>,
        seen_message_options: Vec<MessageDialogOptions>,
    }

    #[derive(Default)]
    struct MockDialogBackend {
        state: Mutex<MockState>,
    }

    impl MockDialogBackend {
        fn set_next_file(&self, path: Option<PathBuf>) {
            lock_or_recover(&self.state).next_file = path;
        }

        fn set_next_files(&self, paths: Option<Vec<PathBuf>>) {
            lock_or_recover(&self.state).next_files = paths;
        }

        fn set_next_folder(&self, path: Option<PathBuf>) {
            lock_or_recover(&self.state).next_folder = path;
        }

        fn set_next_save(&self, path: Option<PathBuf>) {
            lock_or_recover(&self.state).next_save = path;
        }

        fn set_next_message(&self, result: MessageDialogResult) {
            lock_or_recover(&self.state).next_message = Some(result);
        }

        fn set_next_error(&self, error: Option<&str>) {
            lock_or_recover(&self.state).next_error = error.map(str::to_string);
        }

        fn recorded_file_options(&self) -> Vec<FileDialogOptions> {
            lock_or_recover(&self.state).seen_file_options.clone()
        }

        fn recorded_message_options(&self) -> Vec<MessageDialogOptions> {
            lock_or_recover(&self.state).seen_message_options.clone()
        }
    }

    impl DialogBackend for MockDialogBackend {
        fn pick_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
            let mut guard = lock_or_recover(&self.state);
            guard.seen_file_options.push(options.clone());
            if let Some(msg) = guard.next_error.clone() {
                return Err(DialogError::Backend(msg));
            }
            Ok(guard.next_file.clone())
        }

        fn pick_files(
            &self,
            options: &FileDialogOptions,
        ) -> Result<Option<Vec<PathBuf>>, DialogError> {
            let mut guard = lock_or_recover(&self.state);
            guard.seen_file_options.push(options.clone());
            if let Some(msg) = guard.next_error.clone() {
                return Err(DialogError::Backend(msg));
            }
            Ok(guard.next_files.clone())
        }

        fn pick_folder(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
            let mut guard = lock_or_recover(&self.state);
            guard.seen_file_options.push(options.clone());
            if let Some(msg) = guard.next_error.clone() {
                return Err(DialogError::Backend(msg));
            }
            Ok(guard.next_folder.clone())
        }

        fn save_file(&self, options: &FileDialogOptions) -> Result<Option<PathBuf>, DialogError> {
            let mut guard = lock_or_recover(&self.state);
            guard.seen_file_options.push(options.clone());
            if let Some(msg) = guard.next_error.clone() {
                return Err(DialogError::Backend(msg));
            }
            Ok(guard.next_save.clone())
        }

        fn message(
            &self,
            options: &MessageDialogOptions,
        ) -> Result<MessageDialogResult, DialogError> {
            let mut guard = lock_or_recover(&self.state);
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

    #[test]
    fn filter_normalizes_leading_dots_compound_extensions_and_rejects_invalid_inputs() {
        let normalized = FileFilter::new(
            "  Archives  ",
            [".MD", "markdown", "..md", " .txt ", ".TAR.GZ"],
        )
        .expect("valid filter");
        assert_eq!(normalized.name, "Archives");
        assert_eq!(
            normalized.extensions,
            vec!["md", "markdown", "txt", "tar.gz"]
        );

        assert!(matches!(
            FileFilter::new("   ", ["rs"]),
            Err(DialogError::EmptyFilterName)
        ));
        assert!(matches!(
            FileFilter::new("\t\n\x07", ["rs"]),
            Err(DialogError::EmptyFilterName)
        ));
        for bad_name in ["\0", "Docs\0evil", "\0Docs"] {
            assert!(
                matches!(
                    FileFilter::new(bad_name, ["rs"]),
                    Err(DialogError::InvalidFilterName { ref name }) if name == bad_name.trim()
                ),
                "expected InvalidFilterName for `{bad_name:?}`"
            );
        }
        assert!(matches!(
            FileFilter::new("Images", Vec::<&str>::new()),
            Err(DialogError::EmptyFilterExtensions { ref filter }) if filter == "Images"
        ));

        for bad_ext in [
            "",
            "   ",
            "...",
            "rs.",
            "tar..gz",
            "*.rs",
            "r?s",
            "txt;*.exe",
            "c:exe",
            "a,b",
            "a|b",
            "a<b",
            "a>b",
            "a\"b",
            "foo/bar",
            "foo\\bar",
            "tar gz",
            "rs\nexe",
            "rs\x1b",
            "\0",
            "rs\0",
            ".\0md",
        ] {
            assert!(
                matches!(
                    FileFilter::new("Strict", [bad_ext]),
                    Err(DialogError::InvalidExtension {
                        ref filter,
                        ref extension,
                    }) if filter == "Strict" && extension == bad_ext
                ),
                "expected InvalidExtension for `{bad_ext:?}`"
            );
        }
    }

    #[test]
    fn sanitizes_control_chars_and_enforces_bounds_across_file_and_message_dialogs() {
        // 1. Filter names and dialog titles sanitize newlines, tabs, and ANSI/C0 controls.
        let filter = FileFilter::new("  Rust\r\nSource\x1b[31m\tFiles  ", [".rs"])
            .expect("filter name with control chars must sanitize");
        assert_eq!(filter.name, "Rust Source[31m Files");

        let opts = FileDialogOptions::new()
            .title("Open\r\nProject\x07\tFile")
            .directory("/tmp/workspace")
            .file_name("report.json")
            .add_filter(filter)
            .validated()
            .expect("valid file dialog options");
        assert_eq!(opts.title.as_deref(), Some("Open Project File"));

        // 2. Reject path traversal, separators, control chars, and bounds violations in FileDialogOptions.
        for bad_file_name in [
            "../evil.txt",
            "sub/evil.txt",
            r"sub\evil.txt",
            "bad\0.txt",
            "bad\n.txt",
            "..",
            ".",
        ] {
            assert!(
                matches!(
                    FileDialogOptions::new()
                        .file_name(bad_file_name)
                        .validated(),
                    Err(DialogError::Backend(_))
                ),
                "bad file_name `{bad_file_name:?}` must be rejected"
            );
        }
        assert!(matches!(
            FileDialogOptions::new()
                .directory("/tmp/bad\0dir")
                .validated(),
            Err(DialogError::Backend(_))
        ));
        assert!(matches!(
            FileDialogOptions::new()
                .directory("/tmp/bad\ndir")
                .validated(),
            Err(DialogError::Backend(_))
        ));
        assert!(matches!(
            FileDialogOptions::new()
                .title("T".repeat(MAX_DIALOG_TITLE_BYTES + 1))
                .validated(),
            Err(DialogError::Backend(ref msg)) if msg.contains("title exceeds maximum length")
        ));
        assert!(matches!(
            FileDialogOptions::new()
                .file_name("f".repeat(MAX_DIALOG_FILE_NAME_BYTES + 1))
                .validated(),
            Err(DialogError::Backend(ref msg)) if msg.contains("file_name exceeds maximum length")
        ));
        assert!(matches!(
            FileFilter::new("N".repeat(MAX_FILTER_NAME_BYTES + 1), ["txt"]),
            Err(DialogError::Backend(ref msg)) if msg.contains("filter name exceeds maximum length")
        ));
        assert!(matches!(
            FileFilter::new("LongExt", ["e".repeat(MAX_EXTENSION_BYTES + 1)]),
            Err(DialogError::InvalidExtension { .. })
        ));
        let too_many_exts: Vec<String> = (0..=MAX_EXTENSIONS_PER_FILTER)
            .map(|idx| format!("ext{idx}"))
            .collect();
        assert!(matches!(
            FileFilter::new("TooManyExts", &too_many_exts),
            Err(DialogError::Backend(ref msg)) if msg.contains("exceeds maximum extension count")
        ));
        let mut too_many_filters = FileDialogOptions::new();
        for idx in 0..=MAX_DIALOG_FILTERS {
            too_many_filters = too_many_filters.add_filter(FileFilter {
                name: format!("F{idx}"),
                extensions: vec!["txt".to_string()],
            });
        }
        assert!(matches!(
            too_many_filters.validated(),
            Err(DialogError::Backend(ref msg)) if msg.contains("exceeds maximum filter count")
        ));

        // 3. MessageDialogOptions sanitizes single-line titles/buttons, preserves clean multiline
        // descriptions while stripping control chars, and rejects NUL/oversized fields.
        let msg = MessageDialogOptions::new()
            .title("Confirm\r\nSave\x1b")
            .description("Line 1\r\nLine 2\x07\x1b!")
            .buttons(MessageButtons::OkCancelCustom(
                "Save\nNow\x07".to_string(),
                "Cancel\tLater".to_string(),
            ))
            .validated()
            .expect("valid message dialog options");
        assert_eq!(msg.title, "Confirm Save");
        assert_eq!(msg.description, "Line 1\nLine 2!");
        assert_eq!(
            msg.buttons,
            MessageButtons::OkCancelCustom("Save Now".to_string(), "Cancel Later".to_string())
        );

        let mock = Arc::new(MockDialogBackend::default());
        let plugin = DialogPlugin::new(Arc::clone(&mock));
        assert!(matches!(
            plugin.message(&MessageDialogOptions::new().title("Bad\0Title")),
            Err(DialogError::Backend(ref msg)) if msg.contains("NUL")
        ));
        assert!(matches!(
            plugin.message(&MessageDialogOptions::new().description("Bad\0Desc")),
            Err(DialogError::Backend(ref msg)) if msg.contains("NUL")
        ));
        assert!(matches!(
            plugin.message(
                &MessageDialogOptions::new()
                    .buttons(MessageButtons::OkCustom("Bad\0Btn".to_string()))
            ),
            Err(DialogError::Backend(ref msg)) if msg.contains("NUL")
        ));
        assert!(matches!(
            plugin.message(
                &MessageDialogOptions::new()
                    .description("D".repeat(MAX_DIALOG_DESCRIPTION_BYTES + 1))
            ),
            Err(DialogError::Backend(ref msg)) if msg.contains("description exceeds maximum length")
        ));
        assert!(matches!(
            plugin.message(&MessageDialogOptions::new().buttons(MessageButtons::OkCustom(
                "B".repeat(MAX_DIALOG_BUTTON_LABEL_BYTES + 1)
            ))),
            Err(DialogError::Backend(ref msg)) if msg.contains("button label exceeds maximum length")
        ));
    }

    #[test]
    fn dialog_plugin_executes_pick_cancel_multi_save_confirm_and_error_paths() {
        let mock = Arc::new(MockDialogBackend::default());
        let plugin = DialogPlugin::new(Arc::clone(&mock));

        // 1. Single file selection with raw unnormalized filter in options struct
        mock.set_next_file(Some(PathBuf::from("/tmp/readme.md")));
        let pick_opts = FileDialogOptions::new()
            .title("Open Document")
            .directory("/tmp")
            .add_filter(FileFilter {
                name: "  Docs  ".to_string(),
                extensions: vec![".MD".to_string(), ".Txt".to_string()],
            });
        assert_eq!(
            plugin.pick_file(&pick_opts).expect("pick file succeeds"),
            Some(PathBuf::from("/tmp/readme.md"))
        );
        let recorded = mock.recorded_file_options();
        assert_eq!(
            recorded[0],
            FileDialogOptions {
                title: Some("Open Document".to_string()),
                directory: Some(PathBuf::from("/tmp")),
                file_name: None,
                filters: vec![FileFilter {
                    name: "Docs".to_string(),
                    extensions: vec!["md".to_string(), "txt".to_string()],
                }],
            }
        );

        // 2. User cancellation returns Ok(None)
        mock.set_next_file(None);
        assert_eq!(plugin.pick_file(&FileDialogOptions::new()).unwrap(), None);

        // 3. Multi-select files
        let multi_paths = vec![PathBuf::from("/tmp/a.rs"), PathBuf::from("/tmp/b.rs")];
        mock.set_next_files(Some(multi_paths.clone()));
        let multi_opts = FileDialogOptions::new()
            .title("Pick Sources")
            .filter("Rust", &[".rs", "toml"])
            .expect("valid filter");
        assert_eq!(
            plugin.pick_files(&multi_opts).expect("pick files"),
            Some(multi_paths)
        );
        assert_eq!(mock.recorded_file_options()[2], multi_opts);

        // 4. Folder picker
        mock.set_next_folder(Some(PathBuf::from("/tmp/project")));
        assert_eq!(
            plugin.pick_folder(&FileDialogOptions::new()).unwrap(),
            Some(PathBuf::from("/tmp/project"))
        );

        // 5. Save file dialog
        mock.set_next_save(Some(PathBuf::from("/tmp/export.json")));
        let save_opts = FileDialogOptions::new()
            .title("Export")
            .file_name("export.json")
            .filter("JSON", &[".json"])
            .expect("valid json filter");
        assert_eq!(
            plugin.save_file(&save_opts).expect("save file"),
            Some(PathBuf::from("/tmp/export.json"))
        );
        assert_eq!(mock.recorded_file_options()[4], save_opts);

        // 6. Confirmation message dialog + complete is_confirmed truth table
        let msg_opts = MessageDialogOptions::new()
            .title("Overwrite?")
            .description("Existing file will be replaced.")
            .level(MessageLevel::Warning)
            .buttons(MessageButtons::YesNo);
        for (variant, expected_confirmed) in [
            (MessageDialogResult::Yes, true),
            (MessageDialogResult::Ok, true),
            (MessageDialogResult::No, false),
            (MessageDialogResult::Cancel, false),
            (MessageDialogResult::Custom("Later".to_string()), false),
        ] {
            mock.set_next_message(variant.clone());
            let answer = plugin.message(&msg_opts).expect("message dialog");
            assert_eq!(answer, variant);
            assert_eq!(answer.is_confirmed(), expected_confirmed);
        }
        assert_eq!(mock.recorded_message_options()[0], msg_opts);

        // 7. Invalid filter rejected BEFORE invoking backend
        let invalid_opts = FileDialogOptions::new().add_filter(FileFilter {
            name: "Broken".to_string(),
            extensions: Vec::new(),
        });
        let count_before = mock.recorded_file_options().len();
        assert!(matches!(
            plugin.pick_file(&invalid_opts),
            Err(DialogError::EmptyFilterExtensions { ref filter }) if filter == "Broken"
        ));
        assert_eq!(mock.recorded_file_options().len(), count_before);

        // 8. Backend errors and full command queue errors propagate cleanly without emitting results
        let small_host = AppLifecycle::with_target_and_capacity(
            "Small",
            "dev.draki.small",
            EngineKind::Gpui,
            TargetPlatform::Linux,
            1,
        );
        let small_rx = small_host.command_receiver();
        mock.set_next_error(Some("portal dbus unavailable"));
        assert!(matches!(
            plugin.pick_file_and_emit(&small_host.handle(), &FileDialogOptions::new()),
            Err(DialogError::Backend(ref msg)) if msg == "portal dbus unavailable"
        ));
        assert_eq!(small_rx.try_recv(), Err(CommandTryRecvError::Empty));

        mock.set_next_error(None);
        mock.set_next_file(Some(PathBuf::from("/tmp/ok.txt")));
        plugin
            .pick_file_and_emit(&small_host.handle(), &FileDialogOptions::new())
            .expect("first event fits capacity 1");
        assert!(matches!(
            plugin.pick_file_and_emit(&small_host.handle(), &FileDialogOptions::new()),
            Err(DialogError::EventDispatch(PluginError::CommandQueueFull))
        ));
    }

    #[test]
    fn dialog_plugin_integrates_with_app_lifecycle_across_all_routes_and_errors() {
        let mock = Arc::new(MockDialogBackend::default());
        mock.set_next_file(Some(PathBuf::from("/workspace/open.md")));
        mock.set_next_files(Some(vec![
            PathBuf::from("/workspace/a.rs"),
            PathBuf::from("/workspace/b.rs"),
        ]));
        mock.set_next_folder(Some(PathBuf::from("/workspace")));
        mock.set_next_save(Some(PathBuf::from("/workspace/notes.md")));
        mock.set_next_message(MessageDialogResult::Ok);

        let mut host = AppLifecycle::with_target_and_capacity(
            "Notes",
            "dev.draki.notes",
            EngineKind::Iced,
            TargetPlatform::Wasm,
            16,
        );
        let rx = host.command_receiver();
        host.register_plugin(DialogPlugin::new(Arc::clone(&mock)))
            .expect("dialog supports ALL_TARGETS including WASM");
        host.boot().expect("boot dialog plugin");

        let empty_opts = serde_json::to_string(&FileDialogOptions::new()).expect("serialize opts");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "pick_file",
            empty_opts.clone(),
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "pick_files",
            empty_opts.clone(),
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "pick_folder",
            empty_opts,
        )));

        let save_payload = serde_json::to_string(
            &FileDialogOptions::new()
                .title("Save Note")
                .file_name("notes.md")
                .filter("Markdown", &[".md"])
                .expect("valid filter"),
        )
        .expect("serialize save options");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "save_file",
            save_payload,
        )));

        let msg_payload = serde_json::to_string(
            &MessageDialogOptions::new()
                .title("Saved")
                .description("Done")
                .buttons(MessageButtons::Ok),
        )
        .expect("serialize message options");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "message",
            msg_payload,
        )));

        let recv_dialog_events = |count: usize| -> Vec<PluginEvent> {
            let mut out = Vec::with_capacity(count);
            while out.len() < count {
                if let AppCommand::Plugin(ev) = rx
                    .recv_timeout(std::time::Duration::from_secs(2))
                    .expect("expected offloaded dialog event")
                {
                    out.push(ev);
                }
            }
            out
        };

        let mut events = recv_dialog_events(5);
        let backend_calls_before_errors = mock.recorded_file_options().len();

        // Malformed JSON, oversized payload, and invalid filter payloads must emit `"error"`
        // without calling backend.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "pick_file",
            "{invalid json",
        )));
        let bad_filter_payload =
            serde_json::to_string(&FileDialogOptions::new().add_filter(FileFilter {
                name: "Empty".to_string(),
                extensions: Vec::new(),
            }))
            .expect("serialize bad filter");
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "pick_file",
            bad_filter_payload,
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "pick_file",
            "x".repeat(MAX_DIALOG_EVENT_PAYLOAD_BYTES + 1),
        )));
        events.extend(recv_dialog_events(3));
        assert_eq!(
            mock.recorded_file_options().len(),
            backend_calls_before_errors
        );

        // Backend error during `on_event` emits `"error"` with the backend cause.
        mock.set_next_error(Some("xdg-portal crashed"));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "pick_folder",
            "{}",
        )));

        // Foreign plugin events and unknown dialog kinds must be silently ignored.
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "other-plugin",
            "pick_file",
            "{}",
        )));
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "unknown_kind",
            "{}",
        )));

        events.extend(recv_dialog_events(1));
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

        assert_eq!(events.len(), 9);
        assert!(events.iter().all(|ev| ev.plugin == "dialog"));

        assert_eq!(events[0].kind, "pick_file_result");
        assert_eq!(
            serde_json::from_str::<Option<PathBuf>>(&events[0].payload).unwrap(),
            Some(PathBuf::from("/workspace/open.md"))
        );

        assert_eq!(events[1].kind, "pick_files_result");
        assert_eq!(
            serde_json::from_str::<Option<Vec<PathBuf>>>(&events[1].payload).unwrap(),
            Some(vec![
                PathBuf::from("/workspace/a.rs"),
                PathBuf::from("/workspace/b.rs"),
            ])
        );

        assert_eq!(events[2].kind, "pick_folder_result");
        assert_eq!(
            serde_json::from_str::<Option<PathBuf>>(&events[2].payload).unwrap(),
            Some(PathBuf::from("/workspace"))
        );

        assert_eq!(events[3].kind, "save_file_result");
        assert_eq!(
            serde_json::from_str::<Option<PathBuf>>(&events[3].payload).unwrap(),
            Some(PathBuf::from("/workspace/notes.md"))
        );

        assert_eq!(events[4].kind, "message_result");
        assert_eq!(
            serde_json::from_str::<MessageDialogResult>(&events[4].payload).unwrap(),
            MessageDialogResult::Ok
        );

        assert_eq!(events[5].kind, "error");
        assert!(
            events[5].payload.contains("serialize or deserialize"),
            "unexpected payload: {}",
            events[5].payload
        );

        assert_eq!(events[6].kind, "error");
        assert!(
            events[6].payload.contains("at least one extension"),
            "unexpected payload: {}",
            events[6].payload
        );

        assert_eq!(events[7].kind, "error");
        assert!(
            events[7].payload.contains("exceeds maximum length"),
            "unexpected payload: {}",
            events[7].payload
        );

        assert_eq!(events[8].kind, "error");
        assert!(
            events[8].payload.contains("xdg-portal crashed"),
            "unexpected payload: {}",
            events[8].payload
        );
    }

    #[test]
    fn on_shutdown_detaches_app_handle_so_direct_calls_stop_emitting() {
        let mock = Arc::new(MockDialogBackend::default());
        mock.set_next_file(Some(PathBuf::from("/workspace/attached.txt")));

        let mut host = AppLifecycle::with_target_and_capacity(
            "DetachDialog",
            "dev.draki.detachdialog",
            EngineKind::Iced,
            TargetPlatform::Macos,
            8,
        );
        let cmd_rx = host.command_receiver();
        let booted_ctx = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&booted_ctx);
        host.on_boot(move |ctx| {
            *lock_or_recover(&slot) = Some(ctx.clone());
            Ok(())
        });
        host.boot().expect("boot host");
        let ctx = lock_or_recover(&booted_ctx).take().unwrap();

        let mut plugin = DialogPlugin::new(Arc::clone(&mock));
        plugin.on_boot(&ctx).expect("boot dialog plugin");

        assert_eq!(
            plugin.pick_file(&FileDialogOptions::new()).unwrap(),
            Some(PathBuf::from("/workspace/attached.txt"))
        );
        assert!(matches!(
            cmd_rx.try_recv(),
            Ok(AppCommand::Plugin(ev))
                if ev.plugin == "dialog" && ev.kind == "pick_file_result"
        ));

        plugin.on_shutdown(&ctx);

        mock.set_next_file(Some(PathBuf::from("/workspace/detached.txt")));
        assert_eq!(
            plugin.pick_file(&FileDialogOptions::new()).unwrap(),
            Some(PathBuf::from("/workspace/detached.txt"))
        );
        assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
    }

    #[test]
    fn web_dialog_backend_handles_messages_rejects_fs_pickers_and_registers_on_web_engine() {
        let plugin = DialogPlugin::web();
        assert_eq!(plugin.supported_engines(), ALL_ENGINES);
        assert!(plugin.metadata().supports_engine(EngineKind::Gpui));
        assert!(plugin.metadata().supports_target(TargetPlatform::Wasm));

        assert_eq!(
            backend::format_web_dialog_message(
                &MessageDialogOptions::new()
                    .title("Confirm")
                    .description("Proceed?")
            ),
            "Confirm\n\nProceed?"
        );
        assert_eq!(
            plugin
                .message(
                    &MessageDialogOptions::new()
                        .title("Notice")
                        .buttons(MessageButtons::Ok)
                )
                .unwrap(),
            MessageDialogResult::Ok
        );
        assert_eq!(
            plugin
                .message(
                    &MessageDialogOptions::new()
                        .title("Delete")
                        .buttons(MessageButtons::YesNo)
                )
                .unwrap(),
            MessageDialogResult::Yes
        );
        assert_eq!(plugin.backend().history().len(), 2);

        let declined = DialogPlugin::new(WebDialogBackend::with_default_confirm(false));
        assert_eq!(
            declined
                .message(&MessageDialogOptions::new().buttons(MessageButtons::OkCancel))
                .unwrap(),
            MessageDialogResult::Cancel
        );
        assert_eq!(
            declined
                .message(&MessageDialogOptions::new().buttons(MessageButtons::YesNo))
                .unwrap(),
            MessageDialogResult::No
        );

        assert!(matches!(
            plugin.pick_file(&FileDialogOptions::new()),
            Err(DialogError::Unsupported(_))
        ));
        assert!(matches!(
            plugin.pick_files(&FileDialogOptions::new()),
            Err(DialogError::Unsupported(_))
        ));
        assert!(matches!(
            plugin.pick_folder(&FileDialogOptions::new()),
            Err(DialogError::Unsupported(_))
        ));
        assert!(matches!(
            plugin.save_file(&FileDialogOptions::new()),
            Err(DialogError::Unsupported(_))
        ));

        let mut host = AppLifecycle::with_target_and_capacity(
            "WebDialogApp",
            "dev.draki.webdialog",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            8,
        );
        host.register_plugin(plugin)
            .expect("dialog plugin must support EngineKind::Gpui + TargetPlatform::Wasm");
        host.boot().unwrap();
    }

    #[test]
    fn web_dialog_bounds_history_ring_buffer_and_native_backend_is_desktop_only() {
        let bounded = WebDialogBackend::new().with_history_capacity(2);
        for idx in 1..=4 {
            let opts = MessageDialogOptions::new()
                .title(format!("Notice {idx}"))
                .buttons(MessageButtons::Ok);
            assert_eq!(bounded.message(&opts).unwrap(), MessageDialogResult::Ok);
        }
        let titles: Vec<String> = bounded.history().into_iter().map(|o| o.title).collect();
        assert_eq!(titles, vec!["Notice 3", "Notice 4"]);

        let cap_one = WebDialogBackend::new().with_history_capacity(0);
        cap_one
            .message(&MessageDialogOptions::new().title("A"))
            .unwrap();
        cap_one
            .message(&MessageDialogOptions::new().title("B"))
            .unwrap();
        assert_eq!(
            cap_one
                .history()
                .into_iter()
                .map(|o| o.title)
                .collect::<Vec<_>>(),
            vec!["B"]
        );

        // Backend-driven capabilities: NativeDialogBackend is desktop native GUI only.
        let native = DialogPlugin::native();
        assert_eq!(native.supported_targets(), DESKTOP_TARGETS);
        assert_eq!(native.supported_engines(), NATIVE_GUI_ENGINES);
        assert!(!native.metadata().supports_target(TargetPlatform::Wasm));

        let mut wasm_host = AppLifecycle::with_target_and_capacity(
            "WebNativeDialogReject",
            "dev.draki.webnativedialogreject",
            EngineKind::Gpui,
            TargetPlatform::Wasm,
            4,
        );
        assert!(matches!(
            wasm_host.register_plugin(native),
            Err(PluginError::UnsupportedPlatform {
                plugin: "dialog",
                target: TargetPlatform::Wasm,
            })
        ));

        let web = DialogPlugin::web();
        assert_eq!(web.supported_targets(), ALL_TARGETS);
        assert_eq!(web.supported_engines(), ALL_ENGINES);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn on_event_offloads_blocking_modal_dialog_without_stalling_caller_thread() {
        struct GatedDialogBackend {
            entered_tx: std::sync::mpsc::SyncSender<()>,
            release_rx: Mutex<std::sync::mpsc::Receiver<()>>,
        }

        impl DialogBackend for GatedDialogBackend {
            fn pick_file(
                &self,
                _options: &FileDialogOptions,
            ) -> Result<Option<PathBuf>, DialogError> {
                let _ = self.entered_tx.send(());
                let _ = lock_or_recover(&self.release_rx).recv();
                Ok(Some(PathBuf::from("/mock/unblocked.txt")))
            }

            fn pick_files(
                &self,
                _options: &FileDialogOptions,
            ) -> Result<Option<Vec<PathBuf>>, DialogError> {
                Ok(None)
            }

            fn pick_folder(
                &self,
                _options: &FileDialogOptions,
            ) -> Result<Option<PathBuf>, DialogError> {
                Ok(None)
            }

            fn save_file(
                &self,
                _options: &FileDialogOptions,
            ) -> Result<Option<PathBuf>, DialogError> {
                Ok(None)
            }

            fn message(
                &self,
                _options: &MessageDialogOptions,
            ) -> Result<MessageDialogResult, DialogError> {
                Ok(MessageDialogResult::Ok)
            }
        }

        let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
        let mut host = AppLifecycle::with_target_and_capacity(
            "NonBlockingDialog",
            "dev.draki.nonblocking.dialog",
            EngineKind::Gpui,
            TargetPlatform::Macos,
            8,
        );
        let rx = host.command_receiver();
        host.register_plugin(DialogPlugin::new(GatedDialogBackend {
            entered_tx,
            release_rx: Mutex::new(release_rx),
        }))
        .unwrap();
        host.boot().unwrap();

        // `dispatch_event` must return immediately while the worker thread blocks on `release_rx`!
        host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
            "dialog",
            "pick_file",
            "{}",
        )));
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("worker thread must enter pick_file while caller thread is already free");
        assert_eq!(rx.try_recv(), Err(CommandTryRecvError::Empty));

        release_tx.send(()).unwrap();
        match rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("dialog completion event must arrive after release")
        {
            AppCommand::Plugin(ev) => {
                assert_eq!(ev.plugin, "dialog");
                assert_eq!(ev.kind, "pick_file_result");
                assert_eq!(
                    serde_json::from_str::<Option<PathBuf>>(&ev.payload).unwrap(),
                    Some(PathBuf::from("/mock/unblocked.txt"))
                );
            }
            other => panic!("expected AppCommand::Plugin, got {other:?}"),
        }
    }
}
