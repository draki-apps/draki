//! Verifies `DRAKI_MOCK_IO` routing: `OpenerPlugin::system()` launches nothing and never
//! inspects the host filesystem, while `PathPolicy` is still enforced.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use draki_plugin_opener::{
    MockIoOpenerBackend, OpenerBackend, OpenerError, OpenerPlugin, RecordedOpenerAction,
    RecordingOpenerBackend,
};
use draki_runtime::mock_io::{MockIoHub, install_scoped};

#[test]
fn system_constructor_routes_through_scoped_hub_without_touching_host_fs() {
    let hub = Arc::new(MockIoHub::new());
    // These paths do not exist on the host; only the hub knows about them.
    hub.opener_add_existing_path("/virtual/docs/readme.md");
    hub.opener_add_existing_path("/virtual/docs");
    let _guard = install_scoped(Arc::clone(&hub));

    let plugin = OpenerPlugin::system();
    plugin.open_url("https://draki.dev").expect("open url");
    plugin
        .open_path("/virtual/docs/readme.md")
        .expect("open virtual path");
    plugin
        .reveal_path("/virtual/docs")
        .expect("reveal virtual dir");
    assert!(matches!(
        plugin.open_path("/virtual/missing.md"),
        Err(OpenerError::PathNotFound { .. })
    ));
    assert!(matches!(
        plugin.open_url("javascript:alert(1)"),
        Err(OpenerError::BlockedScheme { .. })
    ));

    let snapshot = hub.opener_snapshot();
    assert_eq!(snapshot.opened_urls, ["https://draki.dev/"]);
    assert_eq!(snapshot.opened_paths, ["/virtual/docs/readme.md"]);
    assert_eq!(snapshot.revealed_paths, ["/virtual/docs"]);

    let journal = hub.journal();
    let ops: Vec<_> = journal.iter().map(|e| e.op.as_str()).collect();
    assert_eq!(ops, ["open_url", "open_path", "reveal_path"]);
    assert_eq!(journal.iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3]);
}

#[test]
fn virtual_paths_still_enforce_executable_and_root_policy() {
    let hub = Arc::new(MockIoHub::new());
    for path in [
        "/virtual/safe/notes.txt",
        "/virtual/safe/script.sh",
        "/virtual/safe/chmodded.txt",
        "/virtual/elsewhere/notes.txt",
        "/virtual/safe/../elsewhere/escape.txt",
    ] {
        hub.opener_add_existing_path(path);
    }
    hub.opener_add_executable_path("/virtual/safe/chmodded.txt");
    let _guard = install_scoped(Arc::clone(&hub));

    let plugin = OpenerPlugin::system().with_allowed_roots(["/virtual/safe"]);
    plugin
        .open_path("/virtual/safe/notes.txt")
        .expect("inside root and not executable");
    for blocked in ["/virtual/safe/script.sh", "/virtual/safe/chmodded.txt"] {
        assert!(
            matches!(
                plugin.open_path(blocked),
                Err(OpenerError::BlockedExecutable { .. })
            ),
            "{blocked} must be blocked"
        );
    }
    for outside in [
        "/virtual/elsewhere/notes.txt",
        "/virtual/safe/../elsewhere/escape.txt",
    ] {
        assert!(
            matches!(
                plugin.open_path(outside),
                Err(OpenerError::OutsideAllowedRoot { .. })
            ),
            "{outside} must be outside the allowed root"
        );
    }

    let permissive = OpenerPlugin::system().allow_executable_paths(true);
    permissive
        .open_path("/virtual/safe/chmodded.txt")
        .expect("executables allowed when opted in");
    assert_eq!(hub.opener_snapshot().opened_paths.len(), 2);
}

#[test]
fn mock_backend_checks_hub_tables_directly() {
    let hub = Arc::new(MockIoHub::new());
    hub.opener_add_existing_path("/v/a");
    hub.opener_add_executable_path("/v/bin/run.txt");
    let backend = MockIoOpenerBackend::new(Arc::clone(&hub));
    assert!(backend.path_exists(Path::new("/v/a")));
    assert!(backend.path_exists(Path::new(r"\v\a")));
    assert!(!backend.path_exists(Path::new("/v/b")));
    assert!(backend.is_executable_path(Path::new("/v/bin/run.txt")));
    assert!(backend.is_executable_path(Path::new(r"\v\bin\run.txt")));
    assert!(!backend.is_executable_path(Path::new(r"\v\a")));
    assert_eq!(
        backend
            .canonicalize_path(Path::new("/v/x/../a/./b"))
            .expect("lexical"),
        PathBuf::from("/v/a/b")
    );
    backend
        .open_path(Path::new(r"\v\a"))
        .expect("backslash open_path resolves against forward-slash seeded hub entry");
    backend
        .reveal_in_file_manager(Path::new(r"\v\a"))
        .expect("backslash reveal resolves against forward-slash seeded hub entry");
    assert_eq!(hub.opener_snapshot().opened_paths, [r"\v\a"]);
    assert_eq!(hub.opener_snapshot().revealed_paths, [r"\v\a"]);
    assert!(matches!(
        backend.open_path(Path::new("/v/b")),
        Err(OpenerError::PathNotFound { .. })
    ));
    assert!(matches!(
        backend.reveal_in_file_manager(Path::new(r"\v\b")),
        Err(OpenerError::PathNotFound { .. })
    ));
}

#[test]
fn recording_backend_records_and_injects_errors() {
    let backend = Arc::new(RecordingOpenerBackend::new());
    let plugin = OpenerPlugin::new(Arc::clone(&backend));
    plugin.open_url("https://draki.dev").expect("open");
    assert_eq!(
        backend.actions(),
        [RecordedOpenerAction::Url("https://draki.dev/".to_string())]
    );
    backend.set_next_error(Some("launcher crashed"));
    assert!(matches!(
        plugin.open_url("https://draki.dev"),
        Err(OpenerError::ExecutionFailed { .. })
    ));
    backend.clear();
    assert!(backend.actions().is_empty());
}
