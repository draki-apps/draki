use std::path::Path;

use draki_cli::dev::is_watched_source_path;

#[test]
fn watched_source_path_case_insensitive_extensions_and_codemap_exclusion() {
    assert!(is_watched_source_path(Path::new("src/App.TSX")));
    assert!(is_watched_source_path(Path::new("src/theme.Css")));
    assert!(is_watched_source_path(Path::new("assets/logo.PNG")));
    assert!(is_watched_source_path(Path::new("assets/font.WOFF2")));
    assert!(is_watched_source_path(Path::new("Cargo.TOML")));

    // Mixed-case codemap sidecars must be excluded cleanly even with multi-byte UTF-8 prefixes.
    assert!(!is_watched_source_path(Path::new(
        "app/demo.DRAKI-CODEMAP.JSON"
    )));
    assert!(!is_watched_source_path(Path::new(
        "app/测试.draki-codemap.json"
    )));
    assert!(!is_watched_source_path(Path::new("app/short.json.bak")));
}
