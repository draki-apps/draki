//! Verifies `DRAKI_MOCK_IO` routing: `DialogPlugin::native()` never spawns OS modal panels.

use std::path::PathBuf;
use std::sync::Arc;

use draki_plugin_dialog::{
    DialogBackend, DialogPlugin, FileDialogOptions, FileFilter, MessageButtons,
    MessageDialogOptions, MessageDialogResult, MockIoDialogBackend, ScriptedDialogBackend,
};
use draki_runtime::mock_io::{MockIoHub, install_scoped};

#[test]
fn native_constructor_routes_through_scoped_hub_with_fifo_and_cancel() {
    let hub = Arc::new(MockIoHub::new());
    hub.dialog_push_pick_file(Some("/seed/one.txt".to_string()));
    hub.dialog_push_pick_file(None); // explicit user cancel
    hub.dialog_push_pick_files(Some(vec!["/seed/a".to_string(), "/seed/b".to_string()]));
    hub.dialog_push_pick_folder(None);
    hub.dialog_push_save_file(Some("/seed/out.json".to_string()));
    hub.dialog_push_message("yes");
    let _guard = install_scoped(Arc::clone(&hub));

    let plugin = DialogPlugin::native();
    let opts = FileDialogOptions::new();

    assert_eq!(
        plugin.pick_file(&opts).expect("pick"),
        Some(PathBuf::from("/seed/one.txt"))
    );
    assert_eq!(plugin.pick_file(&opts).expect("cancelled pick"), None);
    // Empty queue falls back to the hub's deterministic default.
    assert_eq!(
        plugin.pick_file(&opts).expect("default pick"),
        Some(PathBuf::from("/mock/file.txt"))
    );
    assert_eq!(
        plugin.pick_files(&opts).expect("pick files"),
        Some(vec![PathBuf::from("/seed/a"), PathBuf::from("/seed/b")])
    );
    assert_eq!(plugin.pick_folder(&opts).expect("cancelled folder"), None);
    assert_eq!(
        plugin.save_file(&opts).expect("save"),
        Some(PathBuf::from("/seed/out.json"))
    );
    let msg = MessageDialogOptions::new()
        .title("Confirm")
        .description("Proceed?")
        .buttons(MessageButtons::YesNo);
    assert_eq!(
        plugin.message(&msg).expect("seeded"),
        MessageDialogResult::Yes
    );
    assert_eq!(
        plugin.message(&msg).expect("default"),
        MessageDialogResult::Ok
    );

    let journal = hub.journal();
    let ops: Vec<_> = journal.iter().map(|e| e.op.as_str()).collect();
    assert_eq!(
        ops,
        [
            "pick_file",
            "pick_file",
            "pick_file",
            "pick_files",
            "pick_folder",
            "save_file",
            "message",
            "message"
        ]
    );
    assert!(journal.iter().all(|e| e.plugin == "dialog"));
    let seqs: Vec<_> = journal.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, (1..=8).collect::<Vec<u64>>());
}

#[test]
fn mock_backend_maps_custom_message_choices_and_validates_filters() {
    let hub = Arc::new(MockIoHub::new());
    hub.dialog_push_message("Save Changes");
    let backend = MockIoDialogBackend::new(Arc::clone(&hub));
    assert_eq!(
        backend
            .message(&MessageDialogOptions::new())
            .expect("custom"),
        MessageDialogResult::Custom("Save Changes".to_string())
    );

    let bad = FileDialogOptions::new().add_filter(FileFilter {
        name: String::new(),
        extensions: vec!["txt".to_string()],
    });
    assert!(backend.pick_file(&bad).is_err());
    assert!(
        hub.journal().iter().all(|e| e.op != "pick_file"),
        "invalid options must be rejected before reaching the hub"
    );
}

#[test]
fn scripted_backend_records_calls_and_supports_cancel_and_errors() {
    let scripted = ScriptedDialogBackend::new();
    let opts = FileDialogOptions::new().title("Pick");
    assert_eq!(scripted.pick_file(&opts).expect("default cancel"), None);

    scripted.set_next_file(Some(PathBuf::from("/tmp/x")));
    assert_eq!(
        scripted.pick_file(&opts).expect("scripted"),
        Some(PathBuf::from("/tmp/x"))
    );
    scripted.set_next_message(MessageDialogResult::Yes);
    assert_eq!(
        scripted.message(&MessageDialogOptions::new()).expect("msg"),
        MessageDialogResult::Yes
    );
    scripted.set_next_error(Some("boom"));
    assert!(scripted.save_file(&opts).is_err());
    assert_eq!(scripted.invocations(), 4);
    assert_eq!(scripted.recorded_file_options().len(), 3);
    assert_eq!(scripted.recorded_message_options().len(), 1);
}
