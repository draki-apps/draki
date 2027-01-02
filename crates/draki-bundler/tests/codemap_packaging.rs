use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use aws_lc_rs::digest;
use draki_bundler::linux::{LinuxPackageAssets, appimage, deb, rpm_pkg};
use draki_bundler::macos::app::build_app_bundle;
use draki_bundler::wasm::bundle_wasm;
use draki_bundler::windows::{
    build_msi_installer, build_nsis_installer, build_portable_zip, generate_nsis_script,
    generate_wix_manifest,
};
use draki_bundler::{
    BundleConfig, BundleOptions, BundlerError, MAX_CODEMAP_BYTES, UpdateManifest, WasmBundleConfig,
    bundle_project, bundle_project_with_codemap, is_forbidden_bundle_resource,
    package_codemap_sidecar,
};
use draki_runtime::{BundleFormat, PluginBundleMetadata, TargetPlatform};
use flate2::read::GzDecoder;
use serde_json::Value;
use tempfile::TempDir;

struct FixtureProject {
    _tmp: TempDir,
    project_dir: PathBuf,
    binary_path: PathBuf,
    out_dir: PathBuf,
}

impl FixtureProject {
    fn new() -> Self {
        let tmp = TempDir::new().expect("create temp workspace");
        let project_dir = tmp.path().join("app-project");
        let out_dir = tmp.path().join("bundle-out");
        fs::create_dir_all(&project_dir).expect("create project_dir");
        let binary_path = project_dir.join("draki-sample");
        fs::write(&binary_path, b"\x7fELF-dummy-draki-binary").expect("write dummy binary");

        Self {
            _tmp: tmp,
            project_dir,
            binary_path,
            out_dir,
        }
    }

    fn options(
        &self,
        platform: TargetPlatform,
        triple: &str,
        formats: Vec<BundleFormat>,
    ) -> BundleOptions {
        BundleOptions {
            project_dir: self.project_dir.clone(),
            binary_path: self.binary_path.clone(),
            binary_name: "draki-sample".to_string(),
            out_dir: self.out_dir.join(triple),
            target_triple: triple.to_string(),
            target_platform: platform,
            formats,
            config: BundleConfig {
                identifier: Some("dev.draki.sample".to_string()),
                product_name: Some("Draki Sample".to_string()),
                version: Some("1.4.2".to_string()),
                ..BundleConfig::default()
            },
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        }
    }

    fn populate_mixed_assets_dir(&self) -> PathBuf {
        let assets = self.project_dir.join("assets");
        fs::create_dir_all(assets.join("nested")).expect("create assets/nested");
        fs::create_dir_all(assets.join(".draki/cache")).expect("create assets/.draki/cache");

        fs::write(assets.join("public.txt"), b"keep-public").expect("write public.txt");
        fs::write(assets.join("nested/icon.svg"), b"<svg/>").expect("write icon.svg");
        fs::write(assets.join("theme.draki.json"), b"{\"accent\":\"blue\"}")
            .expect("write theme.draki.json");

        fs::write(
            assets.join(".draki/foo.draki-codemap.json"),
            br#"{"version":1,"buildId":"1122334455667788","nodes":[]}"#,
        )
        .expect("write nested .draki codemap");
        fs::write(assets.join(".draki/cache/state.json"), b"{}")
            .expect("write nested .draki cache");
        fs::write(
            assets.join("nested/LEAK.DRAKI-CODEMAP.JSON"),
            b"{\"secret\":true}",
        )
        .expect("write uppercase codemap");
        fs::write(
            assets.join("nested/leak.draki-codemap.json.sha256"),
            b"0000  leak.draki-codemap.json\n",
        )
        .expect("write codemap sha256");

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                ".draki/foo.draki-codemap.json",
                assets.join("sneaky-link.txt"),
            )
            .expect("create relative symlink to .draki file");
        }

        PathBuf::from("assets")
    }
}

fn independent_sha256_hex(bytes: &[u8]) -> String {
    digest::digest(&digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn create_mock_wasm_bindgen(tools_dir: &Path) {
    fs::create_dir_all(tools_dir).expect("create mock tools dir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let script = tools_dir.join("wasm-bindgen");
        fs::write(
            &script,
            "#!/bin/sh\n\
             set -eu\n\
             out_dir=\"\"\n\
             out_name=\"\"\n\
             input=\"\"\n\
             while [ \"$#\" -gt 0 ]; do\n\
               case \"$1\" in\n\
                 --target) shift 2 ;;\n\
                 --out-dir) out_dir=\"$2\"; shift 2 ;;\n\
                 --out-name) out_name=\"$2\"; shift 2 ;;\n\
                 --*) shift ;;\n\
                 *) input=\"$1\"; shift ;;\n\
               esac\n\
             done\n\
             printf 'export default async function init() {}\\n' > \"$out_dir/$out_name.js\"\n\
             cp \"$input\" \"$out_dir/${out_name}_bg.wasm\"\n",
        )
        .expect("write mock wasm-bindgen");
        let mut perms = fs::metadata(&script).expect("stat script").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms).expect("chmod script");
    }
    #[cfg(windows)]
    {
        let script = tools_dir.join("wasm-bindgen.cmd");
        fs::write(
            &script,
            "@echo off\r\n\
             setlocal enabledelayedexpansion\r\n\
             set \"out_dir=\"\r\n\
             set \"out_name=\"\r\n\
             set \"input=\"\r\n\
             :loop\r\n\
             if \"%~1\"==\"\" goto done\r\n\
             if \"%~1\"==\"--target\" (shift & shift & goto loop)\r\n\
             if \"%~1\"==\"--out-dir\" (set \"out_dir=%~2\" & shift & shift & goto loop)\r\n\
             if \"%~1\"==\"--out-name\" (set \"out_name=%~2\" & shift & shift & goto loop)\r\n\
             set \"arg=%~1\"\r\n\
             if \"!arg:~0,2!\"==\"--\" (shift & goto loop)\r\n\
             set \"input=%~1\"\r\n\
             shift\r\n\
             goto loop\r\n\
             :done\r\n\
             >\"%out_dir%\\%out_name%.js\" echo export default async function init() {}\r\n\
             copy /Y \"%input%\" \"%out_dir%\\%out_name%_bg.wasm\" >nul\r\n",
        )
        .expect("write mock wasm-bindgen.cmd");
    }
}

fn assert_invalid_config_containing<T: std::fmt::Debug>(
    result: draki_bundler::Result<T>,
    expected_substring: &str,
) {
    let err = result.expect_err("expected BundlerError::InvalidConfig");
    match err {
        BundlerError::InvalidConfig { message } => {
            assert!(
                message.contains(expected_substring),
                "expected InvalidConfig message containing `{expected_substring}`, got `{message}`"
            );
        }
        other => panic!("expected BundlerError::InvalidConfig, got {other:?}"),
    }
}

fn extract_deb_data_tar_paths(deb_path: &Path) -> Vec<String> {
    let deb_bytes = fs::read(deb_path).expect("read .deb");
    let mut ar_archive = ar::Archive::new(Cursor::new(&deb_bytes));
    let mut data_tar_gz = Vec::new();
    while let Some(entry) = ar_archive.next_entry() {
        let mut entry = entry.expect("read ar entry");
        if entry.header().identifier() == b"data.tar.gz" {
            entry
                .read_to_end(&mut data_tar_gz)
                .expect("read data.tar.gz");
        }
    }
    assert!(
        !data_tar_gz.is_empty(),
        "data.tar.gz must be present in .deb"
    );

    let mut tar = tar::Archive::new(GzDecoder::new(Cursor::new(data_tar_gz)));
    tar.entries()
        .expect("read tar entries")
        .map(|entry| {
            entry
                .expect("valid tar entry")
                .path()
                .expect("tar entry path")
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn extract_tar_gz_paths(tar_gz_path: &Path) -> Vec<String> {
    let bytes = fs::read(tar_gz_path).expect("read .tar.gz");
    let mut tar = tar::Archive::new(GzDecoder::new(Cursor::new(bytes)));
    tar.entries()
        .expect("read tar entries")
        .map(|entry| {
            entry
                .expect("valid tar entry")
                .path()
                .expect("tar entry path")
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn collect_relative_files(root: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .expect("read_dir")
            .map(|e| e.expect("dir entry"))
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).expect("symlink_metadata");
            let rel = path
                .strip_prefix(base)
                .expect("strip_prefix")
                .to_string_lossy()
                .replace('\\', "/");
            if meta.is_dir() && !meta.file_type().is_symlink() {
                walk(base, &path, out);
            } else {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn explicit_forbidden_resources_fail_closed_across_orchestrator_and_direct_platform_bundlers() {
    let fixture = FixtureProject::new();
    fs::create_dir_all(fixture.project_dir.join(".draki")).expect("create .draki");
    let codemap_rel = PathBuf::from("leak.draki-codemap.json");
    let sha_rel = PathBuf::from("leak.draki-codemap.json.sha256");
    let dot_draki_rel = PathBuf::from(".draki");

    fs::write(fixture.project_dir.join(&codemap_rel), b"{}").expect("write codemap_rel");
    fs::write(fixture.project_dir.join(&sha_rel), b"").expect("write sha_rel");

    let dummy_linux_assets = LinuxPackageAssets {
        desktop_entry: "[Desktop Entry]\nType=Application\nName=Draki Sample\nExec=draki-sample\n",
        icon_256: b"\x89PNG\r\n\x1a\n",
        icon_512: b"\x89PNG\r\n\x1a\n",
    };

    for forbidden in [&codemap_rel, &sha_rel, &dot_draki_rel] {
        assert!(is_forbidden_bundle_resource(forbidden));
        let expected_msg = format!(
            "refusing to embed DevTools CodeMap resource `{}`",
            forbidden.display()
        );

        let mut mac_opts = fixture.options(
            TargetPlatform::Macos,
            "aarch64-apple-darwin",
            vec![BundleFormat::App],
        );
        mac_opts.config.resources = vec![forbidden.clone()];
        assert_invalid_config_containing(bundle_project(&mac_opts), &expected_msg);
        assert_invalid_config_containing(
            build_app_bundle(&mac_opts, &mac_opts.out_dir.join("macos")),
            &expected_msg,
        );

        let mut mac_fw_opts = fixture.options(
            TargetPlatform::Macos,
            "aarch64-apple-darwin",
            vec![BundleFormat::App],
        );
        mac_fw_opts.config.macos.frameworks = vec![forbidden.clone()];
        assert_invalid_config_containing(bundle_project(&mac_fw_opts), &expected_msg);
        assert_invalid_config_containing(
            build_app_bundle(&mac_fw_opts, &mac_fw_opts.out_dir.join("macos")),
            &expected_msg,
        );

        let mut linux_opts = fixture.options(
            TargetPlatform::Linux,
            "x86_64-unknown-linux-gnu",
            vec![BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage],
        );
        linux_opts.config.resources = vec![forbidden.clone()];
        assert_invalid_config_containing(bundle_project(&linux_opts), &expected_msg);
        assert_invalid_config_containing(
            deb::build_deb_package(&linux_opts, &dummy_linux_assets),
            &expected_msg,
        );
        assert_invalid_config_containing(
            rpm_pkg::build_rpm_package(&linux_opts, &dummy_linux_assets),
            &expected_msg,
        );
        assert_invalid_config_containing(
            appimage::build_appimage(&linux_opts, &dummy_linux_assets),
            &expected_msg,
        );

        let mut win_opts = fixture.options(
            TargetPlatform::Windows,
            "x86_64-pc-windows-msvc",
            vec![BundleFormat::PortableZip],
        );
        win_opts.config.resources = vec![forbidden.clone()];
        assert_invalid_config_containing(bundle_project(&win_opts), &expected_msg);
        assert_invalid_config_containing(build_portable_zip(&win_opts), &expected_msg);
        assert_invalid_config_containing(build_nsis_installer(&win_opts), &expected_msg);
        assert_invalid_config_containing(build_msi_installer(&win_opts), &expected_msg);

        let mut wasm_opts = fixture.options(
            TargetPlatform::Wasm,
            "wasm32-unknown-unknown",
            vec![BundleFormat::Wasm],
        );
        wasm_opts.config.resources = vec![forbidden.clone()];
        assert_invalid_config_containing(bundle_project(&wasm_opts), &expected_msg);
        assert_invalid_config_containing(bundle_wasm(&wasm_opts), &expected_msg);
    }

    let mut wasm_pub_opts = fixture.options(
        TargetPlatform::Wasm,
        "wasm32-unknown-unknown",
        vec![BundleFormat::Wasm],
    );
    wasm_pub_opts.config.wasm = WasmBundleConfig {
        public_dir: Some(PathBuf::from(".draki")),
        ..WasmBundleConfig::default()
    };
    assert_invalid_config_containing(
        bundle_project(&wasm_pub_opts),
        "refusing to embed DevTools CodeMap resource `.draki`",
    );
    assert_invalid_config_containing(
        bundle_wasm(&wasm_pub_opts),
        "refusing to embed DevTools CodeMap resource `.draki`",
    );
}

#[test]
fn nested_codemap_files_and_dot_draki_dirs_are_skipped_across_macos_linux_windows_and_wasm() {
    let fixture = FixtureProject::new();
    let assets_rel = fixture.populate_mixed_assets_dir();

    let mut mac_opts = fixture.options(
        TargetPlatform::Macos,
        "aarch64-apple-darwin",
        vec![BundleFormat::App],
    );
    mac_opts.config.resources = vec![assets_rel.clone()];
    let mac_out = bundle_project(&mac_opts).expect("macOS app bundle with nested .draki");
    assert_eq!(mac_out.symbol_artifact, None);
    assert!(!mac_opts.out_dir.join("symbols").exists());
    let app_resources = mac_out.artifacts[0].path.join("Contents/Resources/assets");
    let mac_files = collect_relative_files(&app_resources);
    assert_eq!(
        mac_files,
        vec![
            "nested/icon.svg".to_string(),
            "public.txt".to_string(),
            "theme.draki.json".to_string(),
        ],
        "macOS .app must retain legitimate assets and strip all .draki / *.draki-codemap.json entries"
    );
    assert!(!app_resources.join(".draki").exists());

    let mut linux_opts = fixture.options(
        TargetPlatform::Linux,
        "x86_64-unknown-linux-gnu",
        vec![BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage],
    );
    linux_opts.config.resources = vec![assets_rel.clone()];
    let linux_out = bundle_project(&linux_opts).expect("Linux bundles with nested .draki");

    let deb_entries = extract_deb_data_tar_paths(&linux_out.artifacts[0].path);
    assert!(
        deb_entries
            .iter()
            .any(|p| p.ends_with("usr/share/draki-sample/assets/public.txt"))
    );
    assert!(
        deb_entries
            .iter()
            .any(|p| p.ends_with("usr/share/draki-sample/assets/nested/icon.svg"))
    );
    assert!(
        deb_entries
            .iter()
            .any(|p| p.ends_with("usr/share/draki-sample/assets/theme.draki.json"))
    );
    assert!(
        !deb_entries.iter().any(|p| {
            let lower = p.to_ascii_lowercase();
            lower.contains("/.draki")
                || lower.contains(".draki-codemap.json")
                || lower.ends_with("sneaky-link.txt")
        }),
        ".deb must not contain nested .draki or codemap entries: {deb_entries:?}"
    );

    let rpm_pkg = rpm::Package::open(&linux_out.artifacts[1].path).expect("parse .rpm");
    let rpm_paths: Vec<String> = rpm_pkg
        .metadata
        .get_file_paths()
        .expect("rpm file paths")
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert!(rpm_paths.contains(&"/usr/share/draki-sample/assets/public.txt".to_string()));
    assert!(rpm_paths.contains(&"/usr/share/draki-sample/assets/nested/icon.svg".to_string()));
    assert!(rpm_paths.contains(&"/usr/share/draki-sample/assets/theme.draki.json".to_string()));
    assert!(
        !rpm_paths.iter().any(|p| {
            let lower = p.to_ascii_lowercase();
            lower.contains("/.draki")
                || lower.contains(".draki-codemap.json")
                || lower.ends_with("sneaky-link.txt")
        }),
        ".rpm must not contain nested .draki or codemap entries: {rpm_paths:?}"
    );

    let staged_appdir_assets = linux_opts
        .out_dir
        .join("appimage/Draki Sample.AppDir/usr/share/draki-sample/assets");
    assert_eq!(
        collect_relative_files(&staged_appdir_assets),
        vec![
            "nested/icon.svg".to_string(),
            "public.txt".to_string(),
            "theme.draki.json".to_string(),
        ]
    );
    let appdir_tar_entries = extract_tar_gz_paths(&linux_out.artifacts[2].path);
    assert!(
        !appdir_tar_entries.iter().any(|p| {
            let lower = p.to_ascii_lowercase();
            lower.contains("/.draki")
                || lower.contains(".draki-codemap.json")
                || lower.ends_with("sneaky-link.txt")
        }),
        "AppDir.tar.gz must not contain nested .draki or codemap entries: {appdir_tar_entries:?}"
    );

    let mut win_opts = fixture.options(
        TargetPlatform::Windows,
        "x86_64-pc-windows-msvc",
        vec![BundleFormat::PortableZip],
    );
    win_opts.config.resources = vec![assets_rel.clone()];
    let win_out = bundle_project(&win_opts).expect("Windows portable zip with nested .draki");
    let zip_file = File::open(&win_out.artifacts[0].path).expect("open portable zip");
    let mut zip_archive = zip::ZipArchive::new(zip_file).expect("parse portable zip");
    let zip_names: Vec<String> = (0..zip_archive.len())
        .map(|idx| {
            zip_archive
                .by_index(idx)
                .expect("zip entry")
                .name()
                .expect("zip entry name")
                .into_owned()
        })
        .collect();
    assert_eq!(
        zip_names,
        vec![
            "Draki Sample/assets/nested/icon.svg",
            "Draki Sample/assets/public.txt",
            "Draki Sample/assets/theme.draki.json",
            "Draki Sample/draki-sample.exe",
        ]
    );

    let wxs = generate_wix_manifest(&win_opts);
    assert!(
        wxs.contains("public.txt") && wxs.contains("icon.svg") && wxs.contains("theme.draki.json"),
        "WiX manifest must retain legitimate assets including theme.draki.json: {wxs}"
    );
    let wxs_lower = wxs.to_ascii_lowercase();
    assert!(
        !wxs_lower.contains(".draki-codemap.json")
            && !wxs_lower.contains("\".draki\"")
            && !wxs_lower.contains("/.draki")
            && !wxs_lower.contains("\\.draki")
            && !wxs_lower.contains("state.json")
            && !wxs_lower.contains("sneaky-link.txt"),
        "WiX manifest must exclude nested .draki dirs, codemaps, and symlinks across Unix/Windows: {wxs}"
    );

    let nsi = generate_nsis_script(&win_opts, Path::new("nsis/setup.exe"));
    assert!(
        nsi.contains(
            r#"File /r /x ".draki" /x "*.draki-codemap.json" /x "*.draki-codemap.json.sha256""#
        ),
        "NSIS recursive File directive must exclude .draki and *.draki-codemap.json: {nsi}"
    );

    let mut direct_win_opts = win_opts.clone();
    direct_win_opts.config.resources = vec![
        PathBuf::from(".draki"),
        PathBuf::from("assets/nested/LEAK.DRAKI-CODEMAP.JSON"),
        PathBuf::from("assets/public.txt"),
    ];
    let direct_wxs = generate_wix_manifest(&direct_win_opts);
    assert!(direct_wxs.contains("public.txt"));
    assert!(
        !direct_wxs
            .to_ascii_lowercase()
            .contains("draki-codemap.json")
            && !direct_wxs.to_ascii_lowercase().contains("\".draki\"")
    );
    let direct_nsi = generate_nsis_script(&direct_win_opts, Path::new("nsis/setup.exe"));
    assert!(direct_nsi.contains("public.txt"));
    assert!(
        !direct_nsi
            .to_ascii_lowercase()
            .contains("leak.draki-codemap.json")
            && !direct_nsi.contains(".draki\"")
    );

    let mock_tools = fixture.project_dir.join("mock-tools");
    create_mock_wasm_bindgen(&mock_tools);
    let public_dir = fixture.project_dir.join("public");
    fs::create_dir_all(public_dir.join(".draki")).expect("create public/.draki");
    fs::write(public_dir.join("robots.txt"), b"User-agent: *\n").expect("write robots.txt");
    fs::write(
        public_dir.join(".draki/web.draki-codemap.json"),
        b"{\"version\":1}",
    )
    .expect("write public/.draki codemap");
    fs::write(public_dir.join("app.draki-codemap.json"), b"{}")
        .expect("write public top-level codemap");

    let mut wasm_opts = fixture.options(
        TargetPlatform::Wasm,
        "wasm32-unknown-unknown",
        vec![BundleFormat::Wasm],
    );
    wasm_opts.tool_search_paths = Some(vec![mock_tools]);
    wasm_opts.config.resources = vec![assets_rel];
    wasm_opts.config.wasm = WasmBundleConfig {
        public_dir: Some(PathBuf::from("public")),
        optimize: Some(false),
        ..WasmBundleConfig::default()
    };
    let wasm_out = bundle_project(&wasm_opts).expect("WASM bundle with nested .draki");
    let wasm_files = collect_relative_files(&wasm_out.artifacts[0].path);
    assert!(wasm_files.contains(&"robots.txt".to_string()));
    assert!(wasm_files.contains(&"assets/public.txt".to_string()));
    assert!(wasm_files.contains(&"assets/nested/icon.svg".to_string()));
    assert!(wasm_files.contains(&"assets/theme.draki.json".to_string()));
    assert!(
        !wasm_files.iter().any(|p| {
            let lower = p.to_ascii_lowercase();
            lower.contains(".draki/")
                || lower.starts_with(".draki")
                || lower.contains(".draki-codemap.json")
        }),
        "WASM output must exclude all .draki and *.draki-codemap.json entries: {wasm_files:?}"
    );
}

#[test]
fn bundle_project_with_codemap_emits_stripped_sidecar_and_excludes_it_from_update_manifest() {
    let fixture = FixtureProject::new();
    let assets_rel = fixture.populate_mixed_assets_dir();

    let codemap_dir = fixture.project_dir.join(".draki");
    fs::create_dir_all(&codemap_dir).expect("create project .draki");
    let codemap_input = codemap_dir.join("release.draki-codemap.json");
    fs::write(
        &codemap_input,
        r#"{
            "version": 1,
            "buildId": "0123456789ABCDEF",
            "nodes": [
                {
                    "id": "layout:Root#0",
                    "source": {
                        "file": "app/layout.tsx",
                        "absFile": "/build-machine/workspace/app/layout.tsx",
                        "line": 8,
                        "col": 2
                    },
                    "children": [
                        {
                            "id": "page:Dashboard#0",
                            "source": {
                                "file": "app/dashboard/page.tsx",
                                "absFile": "/build-machine/workspace/app/dashboard/page.tsx",
                                "line": 42,
                                "col": 6
                            }
                        }
                    ]
                },
                {
                    "id": "page:Settings#0",
                    "source": {
                        "file": "app/settings/page.tsx",
                        "absFile": "/build-machine/workspace/app/settings/page.tsx",
                        "line": 19
                    }
                }
            ]
        }"#,
    )
    .expect("write release codemap");

    let mut linux_opts = fixture.options(
        TargetPlatform::Linux,
        "x86_64-unknown-linux-gnu",
        vec![BundleFormat::Deb],
    );
    linux_opts.config.resources = vec![assets_rel];
    linux_opts.emit_updater_manifest = true;
    linux_opts.config.updater.endpoints =
        vec!["https://releases.example.test/{{target}}/{{version}}".to_string()];
    linux_opts.config.updater.pub_date = Some("2026-06-01T00:00:00Z".to_string());

    let output = bundle_project_with_codemap(
        &linux_opts,
        Some(Path::new(".draki/release.draki-codemap.json")),
        true,
    )
    .expect("bundle_project_with_codemap must succeed");

    assert_eq!(output.artifacts.len(), 1);
    assert_eq!(output.artifacts[0].format, BundleFormat::Deb);

    let symbol = output
        .symbol_artifact
        .expect("symbol_artifact must be populated");
    assert_eq!(symbol.build_id, "0123456789abcdef");
    assert_eq!(symbol.stripped_abs_paths, 3);
    assert_eq!(
        symbol.path,
        linux_opts.out_dir.join(
            "symbols/draki-sample-1.4.2-x86_64-unknown-linux-gnu-0123456789abcdef.draki-codemap.json"
        )
    );
    assert_eq!(
        symbol.sha256_path,
        linux_opts.out_dir.join(
            "symbols/draki-sample-1.4.2-x86_64-unknown-linux-gnu-0123456789abcdef.draki-codemap.json.sha256"
        )
    );

    let emitted_bytes = fs::read(&symbol.path).expect("read emitted symbol bytes");
    let expected_sha = independent_sha256_hex(&emitted_bytes);
    assert_eq!(symbol.sha256.len(), 64);
    assert!(
        symbol
            .sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_eq!(symbol.sha256, expected_sha);

    let emitted_json_str = std::str::from_utf8(&emitted_bytes).expect("utf-8 symbol json");
    assert!(emitted_json_str.ends_with('\n'));
    assert!(
        !emitted_json_str.contains("absFile") && !emitted_json_str.contains("/build-machine/"),
        "all local machine paths must be stripped from sidecar symbol file: {emitted_json_str}"
    );
    let parsed_symbol: Value = serde_json::from_str(emitted_json_str).expect("parse symbol json");
    assert_eq!(parsed_symbol["version"], 1);
    assert_eq!(parsed_symbol["buildId"], "0123456789abcdef");
    assert_eq!(
        parsed_symbol["nodes"][0]["source"]["file"],
        "app/layout.tsx"
    );
    assert_eq!(
        parsed_symbol["nodes"][0]["children"][0]["source"]["file"],
        "app/dashboard/page.tsx"
    );
    assert_eq!(
        parsed_symbol["nodes"][1]["source"]["file"],
        "app/settings/page.tsx"
    );

    let sha256_file_contents =
        fs::read_to_string(&symbol.sha256_path).expect("read emitted .sha256");
    assert_eq!(
        sha256_file_contents,
        format!(
            "{expected_sha}  draki-sample-1.4.2-x86_64-unknown-linux-gnu-0123456789abcdef.draki-codemap.json\n"
        )
    );

    let manifest_path = output
        .updater_manifest
        .expect("updater_manifest must be emitted");
    let raw_manifest = fs::read_to_string(&manifest_path).expect("read update-manifest.json");
    assert!(
        !raw_manifest.contains("draki-codemap.json") && !raw_manifest.contains("symbols/"),
        "update-manifest.json must never include sidecar symbol artifacts: {raw_manifest}"
    );
    let manifest: UpdateManifest =
        serde_json::from_str(&raw_manifest).expect("deserialize UpdateManifest");
    assert_eq!(manifest.artifacts.len(), 1);
    assert_eq!(manifest.artifacts[0].format, BundleFormat::Deb);
    assert_eq!(
        manifest.artifacts[0].relative_path,
        "deb/draki-sample_1.4.2_amd64.deb"
    );
    assert!(
        !symbol
            .path
            .with_file_name(format!(
                "{}.blockmap",
                symbol.path.file_name().expect("name").to_string_lossy()
            ))
            .exists(),
        "updater blockmap must never be generated for sidecar symbol files"
    );
}

#[test]
fn invalid_codemap_inputs_fail_before_emitting_bundles_or_orphan_symbols() {
    let fixture = FixtureProject::new();
    let opts = fixture.options(
        TargetPlatform::Windows,
        "x86_64-pc-windows-msvc",
        vec![BundleFormat::PortableZip],
    );

    assert_invalid_config_containing(
        bundle_project_with_codemap(&opts, Some(Path::new("../outside.json")), true),
        "containing `..` traversal",
    );
    assert_invalid_config_containing(
        package_codemap_sidecar(Path::new(r"sub\..\outside.json"), &opts, true),
        "containing `..` traversal",
    );

    let raw_bin_map = fixture.project_dir.join("codemap.bin");
    fs::write(
        &raw_bin_map,
        r#"{"version":1,"buildId":"0123456789abcdef","nodes":[]}"#,
    )
    .expect("write codemap.bin");
    assert_invalid_config_containing(
        bundle_project_with_codemap(&opts, Some(&raw_bin_map), true),
        "must have a `.json` extension",
    );

    let v2_map = fixture.project_dir.join("v2.json");
    fs::write(
        &v2_map,
        r#"{"version":2,"buildId":"0123456789abcdef","nodes":[]}"#,
    )
    .expect("write v2.json");
    assert_invalid_config_containing(
        bundle_project_with_codemap(&opts, Some(&v2_map), true),
        "must have `version == 1`",
    );

    let zero_hex_map = fixture.project_dir.join("zero.json");
    fs::write(
        &zero_hex_map,
        r#"{"version":1,"buildId":"0000000000000000","nodes":[]}"#,
    )
    .expect("write zero.json");
    assert_invalid_config_containing(
        bundle_project_with_codemap(&opts, Some(&zero_hex_map), true),
        "has zero `buildId`",
    );

    let malformed_id_map = fixture.project_dir.join("malformed.json");
    fs::write(
        &malformed_id_map,
        r#"{"version":1,"buildId":"not-16-hex","nodes":[]}"#,
    )
    .expect("write malformed.json");
    assert_invalid_config_containing(
        bundle_project_with_codemap(&opts, Some(&malformed_id_map), true),
        "has malformed `buildId`",
    );

    let huge_map = fixture.project_dir.join("oversized.json");
    let file = File::create(&huge_map).expect("create oversized.json");
    file.set_len(MAX_CODEMAP_BYTES + 1)
        .expect("set sparse length > 32 MiB");
    assert_invalid_config_containing(
        bundle_project_with_codemap(&opts, Some(&huge_map), true),
        "exceeds maximum size of 33554432 bytes",
    );

    #[cfg(unix)]
    {
        let valid_map = fixture.project_dir.join("valid.json");
        fs::write(
            &valid_map,
            r#"{"version":1,"buildId":"0123456789abcdef","nodes":[]}"#,
        )
        .expect("write valid.json");
        let symlink_map = fixture.project_dir.join("symlink.json");
        std::os::unix::fs::symlink(&valid_map, &symlink_map).expect("create symlink.json");
        assert_invalid_config_containing(
            bundle_project_with_codemap(&opts, Some(&symlink_map), true),
            "refusing symlinked codemap at",
        );
    }

    assert!(
        !opts.out_dir.exists(),
        "rejected codemap runs must fail before leaving partial bundles or symbols in out_dir"
    );
}
