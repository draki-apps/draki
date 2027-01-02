use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use aws_lc_rs::digest;
use draki_bundler::macos::ds_store::{DmgWindowLayout, generate_ds_store};
use draki_bundler::windows::{build_msi_installer, generate_nsis_script, generate_wix_manifest};
use draki_bundler::{
    BlockMap, BuildPlanInput, BuildRunner, BundleConfig, BundleOptions, BundlePlanRequest,
    BundlerError, ChunkerConfig, DownloadPlan, FileAssociation, LinuxBundleConfig,
    MacosBundleConfig, PlanOptions, UpdateManifest, UpdaterBundleConfig, WasmBundleConfig,
    WindowsBundleConfig, bundle_project, plan_build_command, plan_bundle,
    resolve_built_binary_path, resolve_runner, resolve_target_triple, sha256_bytes,
};
use draki_runtime::{BundleFormat, EngineKind, PluginBundleMetadata, TargetPlatform};
use flate2::read::GzDecoder;
use fstool::block::MemoryBackend;
use fstool::fs::hfs_plus::HfsPlus;
use fstool::fs::hfs_plus::catalog::ROOT_FOLDER_ID;
use fstool::fs::hfs_plus::finder::flags as hfs_flags;
use fstool::fs::hfs_plus::verify as hfs_verify;
use fstool::fs::verify::VerifyOpts;
use tempfile::TempDir;

fn create_dummy_binary(dir: &Path, name: &str, contents: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    fs::write(&path, contents).expect("write dummy binary");
    path
}

fn sample_bundle_config() -> BundleConfig {
    BundleConfig {
        identifier: Some("dev.draki.sample".to_string()),
        product_name: Some("Draki Sample".to_string()),
        version: Some("1.4.2".to_string()),
        description: Some("Sample Draki application".to_string()),
        publisher: Some("Draki Labs".to_string()),
        homepage: Some("https://draki.dev".to_string()),
        copyright: Some("Copyright 2026 Draki Labs".to_string()),
        icon: None,
        inline_asset_max_bytes: None,
        resources: Vec::new(),
        url_schemes: vec!["drakisample".to_string()],
        file_associations: vec![FileAssociation {
            ext: vec!["drk".to_string(), ".md".to_string()],
            name: Some("Draki Document".to_string()),
            description: Some("Draki project document".to_string()),
            mime_type: Some("application/x-draki-doc".to_string()),
            role: Some("Editor".to_string()),
        }],
        category: None,
        targets: Vec::new(),
        macos: MacosBundleConfig {
            minimum_system_version: Some("12.0".to_string()),
            category: Some("public.app-category.developer-tools".to_string()),
            ..MacosBundleConfig::default()
        },
        linux: LinuxBundleConfig {
            desktop_categories: vec!["Development".to_string(), "Utility".to_string()],
            depends: vec!["libc6".to_string()],
            ..LinuxBundleConfig::default()
        },
        windows: WindowsBundleConfig {
            install_mode: Some("currentUser".to_string()),
            ..WindowsBundleConfig::default()
        },
        wasm: WasmBundleConfig {
            title: Some("Draki Sample Web".to_string()),
            theme_color: Some("#111827".to_string()),
            background_color: Some("#030712".to_string()),
            canvas_id: Some("sample-canvas".to_string()),
            mount_id: None,
            public_dir: None,
            optimize: Some(false),
        },
        updater: UpdaterBundleConfig {
            enabled: Some(false),
            endpoints: vec!["https://updates.draki.dev/{{target}}/latest.json".to_string()],
            channel: Some("stable".to_string()),
            pubkey: None,
            pub_date: None,
            flat_asset_urls: None,
            signing: Default::default(),
        },
    }
}

fn sample_plugin_metadata() -> PluginBundleMetadata {
    PluginBundleMetadata {
        macos_info_plist: vec![(
            "NSScreenCaptureUsageDescription".to_string(),
            "Draki Sample needs screen recording permission for screenshots.".to_string(),
        )],
        macos_url_schemes: vec!["draki-plugin".to_string()],
        linux_mime_types: vec!["x-scheme-handler/draki-plugin".to_string()],
        windows_url_schemes: vec!["draki-plugin".to_string()],
        entitlements: Vec::new(),
    }
}

#[test]
fn runner_resolution_covers_native_wasm_cross_and_xwin() {
    // Native host -> Cargo
    assert_eq!(
        resolve_runner(
            BuildRunner::Auto,
            "aarch64-apple-darwin",
            "aarch64-apple-darwin",
            TargetPlatform::Macos
        ),
        BuildRunner::Cargo
    );
    assert_eq!(
        resolve_runner(
            BuildRunner::Auto,
            "x86_64-unknown-linux-gnu",
            "x86_64-unknown-linux-gnu",
            TargetPlatform::Linux
        ),
        BuildRunner::Cargo
    );

    // WASM always -> Cargo
    assert_eq!(
        resolve_runner(
            BuildRunner::Auto,
            "x86_64-unknown-linux-gnu",
            "wasm32-unknown-unknown",
            TargetPlatform::Wasm
        ),
        BuildRunner::Cargo
    );

    // Linux -> macOS and Linux -> Linux-cross -> Cross
    assert_eq!(
        resolve_runner(
            BuildRunner::Auto,
            "x86_64-unknown-linux-gnu",
            "aarch64-apple-darwin",
            TargetPlatform::Macos
        ),
        BuildRunner::Cross
    );
    assert_eq!(
        resolve_runner(
            BuildRunner::Auto,
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
            TargetPlatform::Linux
        ),
        BuildRunner::Cross
    );

    // Linux/macOS -> Windows MSVC -> CargoXwin
    assert_eq!(
        resolve_runner(
            BuildRunner::Auto,
            "x86_64-unknown-linux-gnu",
            "x86_64-pc-windows-msvc",
            TargetPlatform::Windows
        ),
        BuildRunner::CargoXwin
    );
    assert_eq!(
        resolve_runner(
            BuildRunner::Auto,
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
            TargetPlatform::Windows
        ),
        BuildRunner::CargoXwin
    );

    // Explicit override always wins.
    assert_eq!(
        resolve_runner(
            BuildRunner::Cross,
            "aarch64-apple-darwin",
            "aarch64-apple-darwin",
            TargetPlatform::Macos
        ),
        BuildRunner::Cross
    );

    // Build command spec for cargo-xwin and wasm.
    let xwin_spec = plan_build_command(&BuildPlanInput {
        target_dir: Path::new("/work/target"),
        binary_name: "my-app",
        host_triple: "aarch64-apple-darwin",
        target_triple: "x86_64-pc-windows-msvc",
        target_platform: TargetPlatform::Windows,
        requested_runner: BuildRunner::Auto,
        release: true,
        profile: None,
        build_lib: false,
    });
    assert_eq!(xwin_spec.program, "cargo");
    assert_eq!(
        xwin_spec.args,
        vec![
            "xwin",
            "build",
            "--release",
            "--target",
            "x86_64-pc-windows-msvc",
            "--bin",
            "my-app"
        ]
    );
    assert_eq!(
        xwin_spec.expected_binary_path,
        Path::new("/work/target/x86_64-pc-windows-msvc/release/my-app.exe")
    );

    let wasm_spec = plan_build_command(&BuildPlanInput {
        target_dir: Path::new("/work/target"),
        binary_name: "my-app",
        host_triple: "aarch64-apple-darwin",
        target_triple: "wasm32-unknown-unknown",
        target_platform: TargetPlatform::Wasm,
        requested_runner: BuildRunner::Auto,
        release: true,
        profile: None,
        build_lib: false,
    });
    assert_eq!(wasm_spec.program, "cargo");
    assert_eq!(
        wasm_spec.args,
        vec!["build", "--release", "--target", "wasm32-unknown-unknown"]
    );
    assert_eq!(
        wasm_spec.expected_binary_path,
        Path::new("/work/target/wasm32-unknown-unknown/release/my_app.wasm")
    );

    let web_lib_spec = plan_build_command(&BuildPlanInput {
        target_dir: Path::new("/work/target"),
        binary_name: "webapp",
        host_triple: "aarch64-apple-darwin",
        target_triple: "wasm32-unknown-unknown",
        target_platform: TargetPlatform::Wasm,
        requested_runner: BuildRunner::Auto,
        release: true,
        profile: None,
        build_lib: true,
    });
    assert_eq!(
        web_lib_spec.args,
        vec![
            "build",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--lib"
        ]
    );

    // plan_bundle passes --lib for WASM builds when the project declares a library target
    let wasm_lib_project = TempDir::new().expect("wasm lib temp dir");
    fs::create_dir_all(wasm_lib_project.path().join("src")).unwrap();
    fs::write(
        wasm_lib_project.path().join("Cargo.toml"),
        "[package]\nname = \"webapp\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n",
    )
    .unwrap();
    fs::write(wasm_lib_project.path().join("src/lib.rs"), "").unwrap();
    let wasm_lib_plan = plan_bundle(&BundlePlanRequest {
        engine: EngineKind::Gpui,
        target_dir: PathBuf::from("/work/target"),
        binary_name: "webapp".to_string(),
        host_triple: "aarch64-apple-darwin".to_string(),
        target: Some("wasm".to_string()),
        requested_formats: None,
        configured_formats: Vec::new(),
        runner: BuildRunner::Auto,
        out_dir: None,
        explicit_binary: None,
        project_dir: Some(wasm_lib_project.path().to_path_buf()),
        release: true,
        profile: None,
        emit_updater_manifest: false,
    })
    .expect("gpui wasm lib bundle plan should succeed");
    let wasm_lib_cmd = wasm_lib_plan
        .build_command
        .expect("wasm lib build command present");
    assert_eq!(
        wasm_lib_cmd.args,
        vec![
            "build",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--lib"
        ]
    );

    // resolve_built_binary_path falls back to hyphenated `<binary_name>.wasm` for WASM bins.
    let tmp = TempDir::new().expect("temp dir");
    let wasm_rel_dir = tmp.path().join("wasm32-unknown-unknown/release");
    fs::create_dir_all(&wasm_rel_dir).unwrap();
    let hyphen_wasm = wasm_rel_dir.join("my-app.wasm");
    fs::write(&hyphen_wasm, b"\0asm\x01\x00\x00\x00").unwrap();
    let spec_in_tmp = plan_build_command(&BuildPlanInput {
        target_dir: tmp.path(),
        binary_name: "my-app",
        host_triple: "aarch64-apple-darwin",
        target_triple: "wasm32-unknown-unknown",
        target_platform: TargetPlatform::Wasm,
        requested_runner: BuildRunner::Auto,
        release: true,
        profile: None,
        build_lib: false,
    });
    assert_eq!(
        resolve_built_binary_path(&spec_in_tmp, "my-app"),
        hyphen_wasm
    );
    let underscore_wasm = wasm_rel_dir.join("my_app.wasm");
    fs::write(&underscore_wasm, b"\0asm\x01\x00\x00\x00").unwrap();
    assert_eq!(
        resolve_built_binary_path(&spec_in_tmp, "my-app"),
        underscore_wasm
    );
}

#[test]
fn macos_app_and_pure_rust_dmg_produce_valid_plist_icns_ds_store_hfs_and_udif() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&project_dir).unwrap();

    let bin_path = create_dummy_binary(
        &project_dir,
        "draki-sample",
        b"#!/bin/sh\necho hello draki\n",
    );

    let mut config = sample_bundle_config();
    // Pin pub_date so a second generate_update_manifest call matches the written manifest.
    config.updater.pub_date = Some("2026-12-31T00:00:00Z".to_string());
    let options = BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: bin_path,
        binary_name: "draki-sample".to_string(),
        out_dir: out_dir.clone(),
        target_triple: "aarch64-apple-darwin".to_string(),
        target_platform: TargetPlatform::Macos,
        formats: vec![BundleFormat::App, BundleFormat::Dmg],
        config,
        plugin_metadata: sample_plugin_metadata(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: true,
        tool_search_paths: Some(Vec::new()),
    };

    let output = bundle_project(&options).expect("macOS app + dmg bundling should succeed");
    assert_eq!(output.artifacts.len(), 2);

    // 1. Verify `.app` bundle contents, Info.plist, permissions, and `.icns`.
    let app_path = &output.artifacts[0].path;
    assert_eq!(output.artifacts[0].format, BundleFormat::App);
    assert!(app_path.ends_with("Draki Sample.app"));

    let exec_path = app_path.join("Contents/MacOS/draki-sample");
    assert!(exec_path.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&exec_path).unwrap().permissions().mode();
        assert_eq!(
            mode & 0o777,
            0o755,
            "executable must have 0o755 permissions"
        );
    }

    let icns_path = app_path.join("Contents/Resources/AppIcon.icns");
    let icns_bytes = fs::read(&icns_path).expect("read generated AppIcon.icns");
    assert_eq!(&icns_bytes[..4], b"icns", "valid ICNS header magic");
    let family = tauri_icns::IconFamily::read(std::io::Cursor::new(&icns_bytes))
        .expect("tauri-icns parses generated .icns");
    assert!(
        family.available_icons().len() >= 4,
        "should encode multiple icon sizes"
    );

    let plist_val =
        plist::Value::from_file(app_path.join("Contents/Info.plist")).expect("parse Info.plist");
    let dict = plist_val.as_dictionary().expect("Info.plist root dict");
    assert_eq!(
        dict.get("CFBundleIdentifier")
            .and_then(plist::Value::as_string),
        Some("dev.draki.sample")
    );
    assert_eq!(
        dict.get("CFBundleShortVersionString")
            .and_then(plist::Value::as_string),
        Some("1.4.2")
    );
    assert_eq!(
        dict.get("NSScreenCaptureUsageDescription")
            .and_then(plist::Value::as_string),
        Some("Draki Sample needs screen recording permission for screenshots.")
    );
    assert_eq!(
        dict.get("NSHighResolutionCapable")
            .and_then(plist::Value::as_boolean),
        Some(true)
    );

    let url_types = dict
        .get("CFBundleURLTypes")
        .and_then(plist::Value::as_array)
        .expect("CFBundleURLTypes array");
    let schemes: Vec<&str> = url_types[0]
        .as_dictionary()
        .unwrap()
        .get("CFBundleURLSchemes")
        .and_then(plist::Value::as_array)
        .unwrap()
        .iter()
        .filter_map(plist::Value::as_string)
        .collect();
    assert_eq!(schemes, vec!["draki-plugin", "drakisample"]);

    let doc_types = dict
        .get("CFBundleDocumentTypes")
        .and_then(plist::Value::as_array)
        .expect("CFBundleDocumentTypes array");
    let exts: Vec<&str> = doc_types[0]
        .as_dictionary()
        .unwrap()
        .get("CFBundleTypeExtensions")
        .and_then(plist::Value::as_array)
        .unwrap()
        .iter()
        .filter_map(plist::Value::as_string)
        .collect();
    assert_eq!(exts, vec!["drk", "md"]);

    // 2. Verify pure-Rust `.dmg` UDIF trailer (`koly`), HFS+ filesystem integrity,
    //    `/Applications` symlink, `.DS_Store`, `.VolumeIcon.icns`, `kHasCustomIcon`, and `open_folder`.
    let dmg_path = &output.artifacts[1].path;
    assert_eq!(output.artifacts[1].format, BundleFormat::Dmg);
    let dmg_bytes = fs::read(dmg_path).expect("read .dmg");
    assert!(dmg_bytes.len() > 512);
    assert_eq!(
        &dmg_bytes[dmg_bytes.len() - 512..dmg_bytes.len() - 508],
        b"koly",
        "UDIF trailer must start with `koly` magic"
    );
    assert_eq!(
        &dmg_bytes[dmg_bytes.len() - 512 + 488..dmg_bytes.len() - 512 + 492],
        &2u32.to_be_bytes(),
        "pure-Rust UDIF trailer image_variant must be kUDIFPartitionImageType (2) to avoid macOS Error -192"
    );

    let mut archive = udif::DmgArchive::open(dmg_path).expect("udif opens generated DMG");
    let partitions = archive.partitions();
    assert_eq!(partitions.len(), 1);
    assert_eq!(partitions[0].name, "Apple_HFS");

    let hfs_bytes = archive
        .extract_main_partition()
        .expect("extract HFS+ partition from DMG");
    assert_eq!(
        &hfs_bytes[1024..1026],
        b"H+",
        "extracted partition must carry HFS+ volume header signature"
    );

    let mut mem_dev = MemoryBackend::from_bytes(hfs_bytes);
    let verify_report =
        hfs_verify::verify(&mut mem_dev, &VerifyOpts::default()).expect("run HFS+ verify");
    assert!(
        verify_report.is_clean(),
        "HFS+ image must pass pure-Rust fsck cleanly: {verify_report:?}"
    );

    let hfs = HfsPlus::open(&mut mem_dev).expect("open HFS+ volume");
    assert_eq!(hfs.volume_name(), "Draki Sample");
    assert_eq!(
        hfs.read_symlink_target_path(&mut mem_dev, "/Applications")
            .expect("Applications symlink"),
        "/Applications"
    );
    assert!(
        hfs.file_size(&mut mem_dev, "/Draki Sample.app/Contents/Info.plist")
            .expect("Info.plist inside HFS+")
            > 100
    );

    // Check `kHasCustomIcon` on root folder catalog record & `open_folder` in volume header.
    let root_fi = hfs.finder_info("/").expect("root finder info");
    assert_ne!(
        root_fi.finder_flags() & hfs_flags::HAS_CUSTOM_ICON,
        0,
        "root folder must set kHasCustomIcon when .VolumeIcon.icns is present"
    );
    let vfi = hfs.volume_finder_info().expect("volume finder info");
    assert_eq!(
        vfi.open_folder(),
        ROOT_FOLDER_ID,
        "volume header finderInfo word 2 must open root folder on mount"
    );

    // Read `.DS_Store` back out of the HFS+ volume and verify Buddy header.
    let mut ds_reader = hfs
        .open_file_reader(&mut mem_dev, "/.DS_Store")
        .expect("open /.DS_Store");
    let mut ds_bytes = Vec::new();
    ds_reader.read_to_end(&mut ds_bytes).unwrap();
    assert_eq!(&ds_bytes[0..4], &1u32.to_be_bytes());
    assert_eq!(&ds_bytes[4..8], b"Bud1");

    // 3. Verify `update-manifest.json` SHA-256 digest via `aws-lc-rs` and `.blockmap` generation.
    let manifest_path = output
        .updater_manifest
        .as_ref()
        .expect("updater manifest should be emitted");
    let manifest_raw = fs::read_to_string(manifest_path).unwrap();
    let manifest_json: serde_json::Value =
        serde_json::from_str(&manifest_raw).expect("parse raw JSON");
    let manifest: UpdateManifest =
        serde_json::from_str(&manifest_raw).expect("parse update-manifest.json");
    assert_eq!(manifest.version, "1.4.2");
    assert_eq!(manifest.artifacts.len(), 2);

    // Directory artifact (`.app`) must NOT emit a blockmap.
    let app_entry = manifest
        .artifacts
        .iter()
        .find(|a| a.format == BundleFormat::App)
        .expect("app entry in update-manifest.json");
    assert_eq!(app_entry.kind, "directory");
    assert!(app_entry.blockmap_file.is_none());
    assert!(app_entry.blockmap_sha256.is_none());
    let app_json = manifest_json["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["format"] == "app")
        .unwrap();
    assert!(app_json.get("blockmapFile").is_none());
    assert!(app_json.get("blockmapSha256").is_none());
    assert!(
        !out_dir
            .join(format!("{}.blockmap", app_entry.relative_path))
            .exists(),
        ".app directory artifact must not emit a .blockmap file on disk"
    );

    // File artifact (`.dmg`) must emit an adjacent v2 `.blockmap` with `blockmapFile` + `blockmapSha256`.
    let dmg_entry = manifest
        .artifacts
        .iter()
        .find(|a| a.format == BundleFormat::Dmg)
        .expect("dmg entry in update-manifest.json");
    assert_eq!(dmg_entry.size, dmg_bytes.len() as u64);
    let expected_sha = sha256_bytes(&dmg_bytes);
    assert_eq!(dmg_entry.sha256, expected_sha);
    assert_eq!(dmg_entry.sha256.len(), 64);

    let dmg_bm_rel = dmg_entry
        .blockmap_file
        .as_deref()
        .expect("dmg entry must populate blockmapFile");
    assert_eq!(dmg_bm_rel, format!("{}.blockmap", dmg_entry.relative_path));
    let dmg_bm_path = out_dir.join(dmg_bm_rel);
    let dmg_bm_bytes = fs::read(&dmg_bm_path).expect("read generated .dmg.blockmap");
    assert_eq!(
        &dmg_bm_bytes[..2],
        &[0x1f, 0x8b],
        ".dmg.blockmap must be gzip-compressed"
    );
    assert_eq!(
        dmg_entry.blockmap_sha256.as_deref(),
        Some(sha256_bytes(&dmg_bm_bytes).as_str())
    );
    let dmg_blockmap = BlockMap::from_bytes(&dmg_bm_bytes).expect("decode v2 .dmg.blockmap");
    assert_eq!(dmg_blockmap.version, "2");
    assert_eq!(dmg_blockmap.total_size(), dmg_bytes.len() as u64);
    assert_eq!(dmg_blockmap.chunker_config(), ChunkerConfig::default());
    let expected_dmg_bm = BlockMap::generate(
        std::io::Cursor::new(&dmg_bytes),
        "file",
        ChunkerConfig::default(),
    )
    .unwrap()
    .blockmap;
    let dmg_self_plan =
        DownloadPlan::build(&dmg_blockmap, &expected_dmg_bm, PlanOptions::default()).unwrap();
    assert_eq!(
        dmg_self_plan.download_bytes, 0,
        ".dmg.blockmap chunks must match actual .dmg bytes"
    );
    assert_eq!(dmg_self_plan.reused_bytes, dmg_bytes.len() as u64);

    let dmg_json = manifest_json["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["format"] == "dmg")
        .unwrap();
    assert_eq!(dmg_json["blockmapFile"], dmg_bm_rel);
    assert_eq!(
        dmg_json["blockmapSha256"],
        dmg_entry.blockmap_sha256.as_deref().unwrap()
    );

    // Cross-check directly against raw `aws_lc_rs::digest::SHA256`.
    let direct = digest::digest(&digest::SHA256, &dmg_bytes);
    let direct_hex: String = direct.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(dmg_entry.sha256, direct_hex);

    // 4. Verify unified `platforms[target]` snake_case schema matches `draki-plugin-updater`.
    let platform_entry = manifest
        .platforms
        .get("aarch64-apple-darwin")
        .expect("update-manifest.json must populate platforms[target]");
    assert_eq!(
        platform_entry.url,
        "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_1.4.2_aarch64.dmg"
    );
    assert_eq!(platform_entry.sha256, dmg_entry.sha256);
    assert_eq!(platform_entry.size, dmg_entry.size);
    assert_eq!(
        platform_entry.blockmap_url.as_deref(),
        Some(
            "https://updates.draki.dev/aarch64-apple-darwin/dmg/Draki%20Sample_1.4.2_aarch64.dmg.blockmap"
        )
    );
    assert_eq!(platform_entry.blockmap_sha256, dmg_entry.blockmap_sha256);
    assert_eq!(platform_entry.signature, None);

    let platform_json = manifest_json["platforms"]["aarch64-apple-darwin"]
        .as_object()
        .expect("platforms[target] JSON object");
    assert_eq!(platform_json["url"], platform_entry.url);
    assert_eq!(platform_json["sha256"], platform_entry.sha256);
    assert_eq!(platform_json["size"], platform_entry.size);
    assert_eq!(
        platform_json["blockmap_url"],
        platform_entry.blockmap_url.as_deref().unwrap()
    );
    assert_eq!(
        platform_json["blockmap_sha256"],
        platform_entry.blockmap_sha256.as_deref().unwrap()
    );
    assert!(!platform_json.contains_key("blockmapUrl"));
    assert!(!platform_json.contains_key("blockmapSha256"));

    let generated = draki_bundler::updater::generate_update_manifest(&options, &output.artifacts)
        .expect("generate_update_manifest should succeed");
    assert_eq!(generated, manifest);
}

#[test]
fn macos_app_preserves_framework_symlinks_and_notes_unapplied_dmg_background() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&project_dir).unwrap();

    let bin_path = create_dummy_binary(&project_dir, "draki-sample", b"#!/bin/sh\necho ok\n");

    let fw_dir = project_dir.join("Demo.framework");
    let ver_a = fw_dir.join("Versions/A");
    fs::create_dir_all(&ver_a).unwrap();
    fs::write(ver_a.join("Demo"), b"macho-dylib").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("A", fw_dir.join("Versions/Current")).unwrap();
        std::os::unix::fs::symlink("Versions/Current/Demo", fw_dir.join("Demo")).unwrap();
    }

    let mut cfg = sample_bundle_config();
    cfg.macos.frameworks.push(PathBuf::from("Demo.framework"));
    cfg.macos.dmg_background = Some(PathBuf::from("assets/dmg-bg.png"));

    let options = BundleOptions {
        project_dir,
        binary_path: bin_path,
        binary_name: "draki-sample".to_string(),
        out_dir,
        target_triple: "aarch64-apple-darwin".to_string(),
        target_platform: TargetPlatform::Macos,
        formats: vec![BundleFormat::App, BundleFormat::Dmg],
        config: cfg,
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    };

    let output = bundle_project(&options).expect("macOS bundle with framework should succeed");
    let app_path = &output.artifacts[0].path;
    let copied_fw = app_path.join("Contents/Frameworks/Demo.framework");
    assert!(copied_fw.join("Versions/A/Demo").is_file());

    #[cfg(unix)]
    {
        let current_link = copied_fw.join("Versions/Current");
        assert!(
            fs::symlink_metadata(&current_link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "framework Versions/Current must remain a symlink"
        );
        assert_eq!(fs::read_link(&current_link).unwrap(), Path::new("A"));

        let top_link = copied_fw.join("Demo");
        assert!(
            fs::symlink_metadata(&top_link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "framework top-level binary symlink must be preserved"
        );
        assert_eq!(
            fs::read_link(&top_link).unwrap(),
            Path::new("Versions/Current/Demo")
        );
    }

    let dmg_artifact = &output.artifacts[1];
    assert_eq!(dmg_artifact.format, BundleFormat::Dmg);
    assert!(
        dmg_artifact
            .notes
            .iter()
            .any(|n| n.contains("dmgBackground") && n.contains(".DS_Store")),
        "configuring dmgBackground must record a clear note instead of silently packing unused art: {:?}",
        dmg_artifact.notes
    );

    let mut archive = udif::DmgArchive::open(&dmg_artifact.path).unwrap();
    let hfs_bytes = archive.extract_main_partition().unwrap();
    let mut mem_dev = MemoryBackend::from_bytes(hfs_bytes);
    let hfs = HfsPlus::open(&mut mem_dev).unwrap();
    assert!(
        hfs.file_size(&mut mem_dev, "/.background/background.png")
            .is_err(),
        "unreferenced /.background/background.png must not be packed into HFS+"
    );
    #[cfg(unix)]
    assert_eq!(
        hfs.read_symlink_target_path(
            &mut mem_dev,
            "/Draki Sample.app/Contents/Frameworks/Demo.framework/Versions/Current"
        )
        .expect("framework symlink inside HFS+"),
        "A"
    );
}

#[test]
fn ds_store_encodes_buddy_header_dsdb_toc_and_five_sorted_records() {
    let layout = DmgWindowLayout::standard("Example.app", 640, 420, 128);
    let bytes = generate_ds_store(&layout).expect("generate .DS_Store");

    let read_u32 = |slice: &[u8], off: usize| -> u32 {
        u32::from_be_bytes(slice[off..off + 4].try_into().unwrap())
    };

    // 1. Buddy alignment header + header magic & root block descriptor.
    assert_eq!(read_u32(&bytes, 0), 1);
    let alloc = &bytes[4..];
    assert_eq!(&alloc[0..4], b"Bud1");
    let root_offset = read_u32(alloc, 4) as usize;
    let root_size = read_u32(alloc, 8) as usize;
    let root_offset_copy = read_u32(alloc, 12) as usize;
    assert_eq!(root_offset, root_offset_copy);
    assert!(root_offset + root_size <= alloc.len());

    // 2. Dynamically walk root block -> block address table -> directory TOC ("DSDB").
    let root = &alloc[root_offset..root_offset + root_size];
    let block_count = read_u32(root, 0) as usize;
    assert!(block_count >= 3);
    let table_entries = block_count.div_ceil(256) * 256;
    let mut blocks = Vec::with_capacity(block_count);
    for idx in 0..block_count {
        let addr = read_u32(root, 8 + idx * 4);
        let width = addr & 0x1f;
        let offset = (addr & !0x1f) as usize;
        let size = 1usize << width;
        assert!(offset + size <= alloc.len());
        blocks.push((offset, size));
    }

    let mut pos = 8 + table_entries * 4;
    let toc_count = read_u32(root, pos) as usize;
    pos += 4;
    let mut dsdb_block_id = None;
    for _ in 0..toc_count {
        let name_len = root[pos] as usize;
        pos += 1;
        let name = std::str::from_utf8(&root[pos..pos + name_len]).unwrap();
        pos += name_len;
        let block_id = read_u32(root, pos) as usize;
        pos += 4;
        if name == "DSDB" {
            dsdb_block_id = Some(block_id);
        }
    }
    let dsdb_block_id = dsdb_block_id.expect("TOC must contain DSDB entry");

    // 3. Read DSDB superblock from its dynamically resolved block address.
    let (dsdb_off, dsdb_size) = blocks[dsdb_block_id];
    let dsdb = &alloc[dsdb_off..dsdb_off + dsdb_size];
    let root_node_id = read_u32(dsdb, 0) as usize;
    let levels = read_u32(dsdb, 4);
    let record_count = read_u32(dsdb, 8);
    let node_count = read_u32(dsdb, 12);
    let page_size = read_u32(dsdb, 16);
    assert_eq!(levels, 0);
    assert_eq!(record_count, 5);
    assert_eq!(node_count, 1);
    assert_eq!(page_size, 0x1000);

    // 4. Read B-tree leaf node and decode all 5 records dynamically.
    let (leaf_off, leaf_size) = blocks[root_node_id];
    let leaf = &alloc[leaf_off..leaf_off + leaf_size];
    let p_flag = read_u32(leaf, 0);
    let leaf_records = read_u32(leaf, 4) as usize;
    assert_eq!(p_flag, 0);
    assert_eq!(leaf_records, 5);

    #[derive(Debug)]
    enum DecodedVal {
        Type([u8; 4]),
        Blob(Vec<u8>),
    }

    let mut cursor = 8usize;
    let mut keys: Vec<(Vec<u16>, [u8; 4])> = Vec::with_capacity(leaf_records);
    let mut decoded: BTreeMap<(String, [u8; 4]), DecodedVal> = BTreeMap::new();

    for _ in 0..leaf_records {
        let name_units = read_u32(leaf, cursor) as usize;
        cursor += 4;
        let mut utf16 = Vec::with_capacity(name_units);
        for _ in 0..name_units {
            utf16.push(u16::from_be_bytes(
                leaf[cursor..cursor + 2].try_into().unwrap(),
            ));
            cursor += 2;
        }
        let filename = String::from_utf16(&utf16).expect("valid UTF-16 filename");
        let structure_id: [u8; 4] = leaf[cursor..cursor + 4].try_into().unwrap();
        cursor += 4;
        let data_type: [u8; 4] = leaf[cursor..cursor + 4].try_into().unwrap();
        cursor += 4;
        let value = match &data_type {
            b"type" => {
                let fourcc: [u8; 4] = leaf[cursor..cursor + 4].try_into().unwrap();
                cursor += 4;
                DecodedVal::Type(fourcc)
            }
            b"blob" => {
                let len = read_u32(leaf, cursor) as usize;
                cursor += 4;
                let blob = leaf[cursor..cursor + len].to_vec();
                cursor += len;
                DecodedVal::Blob(blob)
            }
            other => panic!("unexpected DS_Store data type: {other:?}"),
        };
        keys.push((
            filename.to_lowercase().encode_utf16().collect(),
            structure_id,
        ));
        decoded.insert((filename, structure_id), value);
    }

    // Verify strict ascending B-tree sort order across all 5 records.
    for pair in keys.windows(2) {
        assert!(
            pair[0] < pair[1],
            "DS_Store records must be strictly sorted: {:?} < {:?}",
            pair[0],
            pair[1]
        );
    }

    // Verify `vstl` = `icnv`.
    match decoded.get(&(".".to_string(), *b"vstl")) {
        Some(DecodedVal::Type(fourcc)) => assert_eq!(fourcc, b"icnv"),
        other => panic!("expected vstl=type(icnv), got {other:?}"),
    }

    // Verify `Iloc` blobs for `Example.app` and `Applications`.
    for (entry, expected_pos) in [
        ("Example.app", layout.app_icon_pos),
        ("Applications", layout.applications_icon_pos),
    ] {
        match decoded.get(&(entry.to_string(), *b"Iloc")) {
            Some(DecodedVal::Blob(blob)) => {
                assert_eq!(blob.len(), 16);
                let x = u32::from_be_bytes(blob[0..4].try_into().unwrap());
                let y = u32::from_be_bytes(blob[4..8].try_into().unwrap());
                assert_eq!((x, y), expected_pos, "Iloc coordinates for {entry}");
            }
            other => panic!("expected Iloc blob for {entry}, got {other:?}"),
        }
    }

    // Verify `bwsp` binary plist.
    let DecodedVal::Blob(bwsp_bytes) = decoded
        .get(&(".".to_string(), *b"bwsp"))
        .expect("bwsp record present")
    else {
        panic!("bwsp must be a blob");
    };
    let bwsp_val = plist::Value::from_reader(std::io::Cursor::new(bwsp_bytes))
        .expect("parse bwsp binary plist");
    let bwsp = bwsp_val.as_dictionary().unwrap();
    assert_eq!(
        bwsp.get("WindowBounds").and_then(plist::Value::as_string),
        Some("{{200, 120}, {640, 420}}")
    );
    assert_eq!(
        bwsp.get("ShowToolbar").and_then(plist::Value::as_boolean),
        Some(false)
    );
    assert_eq!(
        bwsp.get("ShowSidebar").and_then(plist::Value::as_boolean),
        Some(false)
    );

    // Verify `icvp` binary plist.
    let DecodedVal::Blob(icvp_bytes) = decoded
        .get(&(".".to_string(), *b"icvp"))
        .expect("icvp record present")
    else {
        panic!("icvp must be a blob");
    };
    let icvp_val = plist::Value::from_reader(std::io::Cursor::new(icvp_bytes))
        .expect("parse icvp binary plist");
    let icvp = icvp_val.as_dictionary().unwrap();
    assert_eq!(
        icvp.get("arrangeBy").and_then(plist::Value::as_string),
        Some("none")
    );
    assert_eq!(
        icvp.get("backgroundType")
            .and_then(plist::Value::as_signed_integer),
        Some(0)
    );
    assert_eq!(
        icvp.get("iconSize").and_then(plist::Value::as_real),
        Some(128.0)
    );
}

#[test]
fn linux_deb_rpm_and_appimage_packages_have_valid_binary_structures() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(project_dir.join("assets")).unwrap();
    fs::write(project_dir.join("assets/hello.txt"), b"resource-payload").unwrap();

    let bin_path = create_dummy_binary(&project_dir, "draki-sample", b"\x7fELFdummy-linux-bin");

    let mut cfg = sample_bundle_config();
    cfg.resources.push(PathBuf::from("assets/hello.txt"));

    let options = BundleOptions {
        project_dir,
        binary_path: bin_path,
        binary_name: "draki-sample".to_string(),
        out_dir: out_dir.clone(),
        target_triple: "x86_64-unknown-linux-gnu".to_string(),
        target_platform: TargetPlatform::Linux,
        formats: vec![BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage],
        config: cfg,
        plugin_metadata: sample_plugin_metadata(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    };

    let output = bundle_project(&options).expect("Linux bundling should succeed cross-platform");
    assert_eq!(output.artifacts.len(), 3);

    // 1. Verify `.deb` ar archive, `debian-binary`, `control.tar.gz`, and `data.tar.gz`.
    let deb_path = &output.artifacts[0].path;
    assert_eq!(output.artifacts[0].format, BundleFormat::Deb);
    let deb_bytes = fs::read(deb_path).expect("read .deb");
    assert_eq!(&deb_bytes[..8], b"!<arch>\n", "valid ar archive magic");

    let mut archive = ar::Archive::new(std::io::Cursor::new(&deb_bytes));
    let mut entry_names = Vec::new();
    let mut control_tar_bytes = Vec::new();
    let mut data_tar_bytes = Vec::new();

    while let Some(entry_res) = archive.next_entry() {
        let mut entry = entry_res.expect("read ar entry");
        let name = String::from_utf8_lossy(entry.header().identifier()).into_owned();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        match name.as_str() {
            "debian-binary" => assert_eq!(buf, b"2.0\n"),
            "control.tar.gz" => control_tar_bytes = buf,
            "data.tar.gz" => data_tar_bytes = buf,
            _ => {}
        }
        entry_names.push(name);
    }
    assert_eq!(
        entry_names,
        vec!["debian-binary", "control.tar.gz", "data.tar.gz"]
    );

    let mut control_tar =
        tar::Archive::new(GzDecoder::new(std::io::Cursor::new(control_tar_bytes)));
    let mut control_text = String::new();
    for entry in control_tar.entries().unwrap() {
        let mut entry = entry.unwrap();
        if entry.path().unwrap().ends_with("control") {
            entry.read_to_string(&mut control_text).unwrap();
        }
    }
    assert!(control_text.contains("Package: draki-sample"));
    assert!(control_text.contains("Version: 1.4.2"));
    assert!(control_text.contains("Architecture: amd64"));
    assert!(control_text.contains("Depends: libc6"));

    let mut data_tar = tar::Archive::new(GzDecoder::new(std::io::Cursor::new(data_tar_bytes)));
    let mut found_bin = false;
    let mut found_icon = false;
    let mut found_share_dir_idx = None;
    let mut found_resource_idx = None;
    let mut desktop_text = String::new();
    for (idx, entry) in data_tar.entries().unwrap().enumerate() {
        let mut entry = entry.unwrap();
        let path = entry.path().unwrap().to_string_lossy().into_owned();
        if path.ends_with("usr/bin/draki-sample") {
            found_bin = true;
            assert_eq!(entry.header().mode().unwrap() & 0o777, 0o755);
        } else if path.ends_with(".desktop") {
            entry.read_to_string(&mut desktop_text).unwrap();
        } else if path.ends_with("256x256/apps/draki-sample.png") {
            let mut png = Vec::new();
            entry.read_to_end(&mut png).unwrap();
            assert_eq!(&png[..4], b"\x89PNG");
            found_icon = true;
        } else if path
            .trim_end_matches('/')
            .ends_with("usr/share/draki-sample")
            && entry.header().entry_type().is_dir()
        {
            found_share_dir_idx = Some(idx);
        } else if path.ends_with("usr/share/draki-sample/hello.txt") {
            let mut body = Vec::new();
            entry.read_to_end(&mut body).unwrap();
            assert_eq!(body, b"resource-payload");
            found_resource_idx = Some(idx);
        }
    }
    assert!(found_bin, "binary must exist under usr/bin/");
    assert!(found_icon, "256x256 PNG icon must exist in data.tar.gz");
    assert!(
        found_share_dir_idx.is_some()
            && found_resource_idx.is_some()
            && found_share_dir_idx < found_resource_idx,
        "./usr/share/draki-sample/ directory entry must precede packaged resources"
    );
    assert!(desktop_text.contains("MimeType="));
    assert!(desktop_text.contains("x-scheme-handler/draki-plugin"));
    assert!(desktop_text.contains("x-scheme-handler/drakisample"));
    assert!(desktop_text.contains("application/x-draki-doc"));

    // 2. Verify `.rpm` lead magic (`\xED\xAB\xEE\xDB`) and parse package metadata.
    let rpm_path = &output.artifacts[1].path;
    assert_eq!(output.artifacts[1].format, BundleFormat::Rpm);
    let rpm_bytes = fs::read(rpm_path).expect("read .rpm");
    assert_eq!(&rpm_bytes[..4], b"\xED\xAB\xEE\xDB", "valid RPM lead magic");

    let parsed_rpm = rpm::Package::open(rpm_path).expect("rpm crate parses generated RPM");
    assert_eq!(parsed_rpm.metadata.get_name().unwrap(), "draki-sample");
    assert_eq!(parsed_rpm.metadata.get_version().unwrap(), "1.4.2");
    assert_eq!(parsed_rpm.metadata.get_arch().unwrap(), "x86_64");

    // 3. Verify `.AppDir` layout, AppRun contents/permissions, and `.AppDir.tar.gz` archive entries.
    let app_dir = out_dir.join("appimage/Draki Sample.AppDir");
    let app_run = app_dir.join("AppRun");
    assert!(app_run.is_file());
    let app_run_contents = fs::read_to_string(&app_run).expect("read AppRun");
    assert!(app_run_contents.starts_with("#!/bin/sh\n"));
    assert!(
        app_run_contents.contains(r#"exec "${HERE}/usr/bin/"'draki-sample' "$@""#),
        "AppRun must single-quote the binary name, got {app_run_contents}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&app_run).unwrap().permissions().mode() & 0o777,
            0o755,
            "AppRun must be executable (0o755)"
        );
        assert_eq!(
            fs::metadata(app_dir.join("usr/bin/draki-sample"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755,
            "usr/bin binary must be executable (0o755)"
        );
    }
    assert!(app_dir.join("draki-sample.desktop").is_file());
    assert!(app_dir.join("draki-sample.png").is_file());
    assert!(app_dir.join(".DirIcon").is_file());

    let tarball_path = &output.artifacts[2].path;
    assert!(
        tarball_path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.ends_with(".AppDir.tar.gz")),
        "hermetic fallback must emit .AppDir.tar.gz, got {}",
        tarball_path.display()
    );
    let tar_file = fs::File::open(tarball_path).expect("open AppDir.tar.gz");
    let mut appdir_tar = tar::Archive::new(GzDecoder::new(tar_file));
    let mut tar_entries = Vec::new();
    let mut tar_apprun_mode = None;
    for entry in appdir_tar.entries().unwrap() {
        let entry = entry.unwrap();
        let path = entry.path().unwrap().to_string_lossy().replace('\\', "/");
        if path == "Draki Sample.AppDir/AppRun" {
            tar_apprun_mode = Some(entry.header().mode().unwrap() & 0o777);
        }
        tar_entries.push(path);
    }
    assert!(tar_entries.contains(&"Draki Sample.AppDir/AppRun".to_string()));
    assert!(tar_entries.contains(&"Draki Sample.AppDir/usr/bin/draki-sample".to_string()));
    assert!(tar_entries.contains(&"Draki Sample.AppDir/draki-sample.desktop".to_string()));
    assert!(tar_entries.contains(&"Draki Sample.AppDir/draki-sample.png".to_string()));
    assert!(tar_entries.contains(&"Draki Sample.AppDir/.DirIcon".to_string()));
    assert!(
        tar_entries.contains(&"Draki Sample.AppDir/usr/share/draki-sample/hello.txt".to_string())
    );
    assert_eq!(tar_apprun_mode, Some(0o755));
}

#[test]
fn linux_deb_sanitizes_punctuation_only_binary_name() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&project_dir).unwrap();
    let bin_path = create_dummy_binary(&project_dir, "bin", b"\x7fELF");

    let options = BundleOptions {
        project_dir,
        binary_path: bin_path,
        binary_name: "---".to_string(),
        out_dir,
        target_triple: "x86_64-unknown-linux-gnu".to_string(),
        target_platform: TargetPlatform::Linux,
        formats: vec![BundleFormat::Deb],
        config: BundleConfig::default(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    };

    let output = bundle_project(&options).expect("deb with punctuation binary_name should succeed");
    let deb_path = &output.artifacts[0].path;
    let file_name = deb_path.file_name().unwrap().to_string_lossy();
    assert!(
        file_name.starts_with("draki-app_"),
        "expected sanitized package name draki-app, got {file_name}"
    );

    let deb_bytes = fs::read(deb_path).unwrap();
    let mut archive = ar::Archive::new(std::io::Cursor::new(&deb_bytes));
    let mut control_text = String::new();
    while let Some(entry_res) = archive.next_entry() {
        let mut entry = entry_res.unwrap();
        if entry.header().identifier() == b"control.tar.gz" {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf).unwrap();
            let mut control_tar = tar::Archive::new(GzDecoder::new(std::io::Cursor::new(buf)));
            for tar_entry in control_tar.entries().unwrap() {
                let mut tar_entry = tar_entry.unwrap();
                if tar_entry.path().unwrap().ends_with("control") {
                    tar_entry.read_to_string(&mut control_text).unwrap();
                }
            }
        }
    }
    assert!(control_text.contains("Package: draki-app\n"));
}

#[test]
fn windows_zip_nsis_script_and_wix_manifest_are_valid() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(project_dir.join("assets")).unwrap();
    fs::write(project_dir.join("assets/readme.txt"), b"hello assets").unwrap();

    let bin_path = create_dummy_binary(&project_dir, "draki-sample.exe", b"MZdummy-pe-binary");

    let mut cfg = sample_bundle_config();
    cfg.resources.push(PathBuf::from("assets/readme.txt"));
    cfg.file_associations.push(FileAssociation {
        ext: vec!["txt".to_string()],
        name: Some("Plain Text".to_string()),
        description: None,
        mime_type: Some("text/plain".to_string()),
        role: Some("Viewer".to_string()),
    });

    let options = BundleOptions {
        project_dir,
        binary_path: bin_path,
        binary_name: "draki-sample".to_string(),
        out_dir: out_dir.clone(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        target_platform: TargetPlatform::Windows,
        formats: vec![BundleFormat::PortableZip],
        config: cfg,
        plugin_metadata: sample_plugin_metadata(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    };

    let output = bundle_project(&options).expect("Windows portable zip should succeed");
    assert_eq!(output.artifacts.len(), 1);
    assert_eq!(output.artifacts[0].format, BundleFormat::PortableZip);

    let zip_file = fs::File::open(&output.artifacts[0].path).unwrap();
    let mut archive = zip::ZipArchive::new(zip_file).expect("open generated zip");
    {
        let mut exe_entry = archive
            .by_name("Draki Sample/draki-sample.exe")
            .expect("exe inside portable zip");
        let mut buf = Vec::new();
        exe_entry.read_to_end(&mut buf).unwrap();
        assert_eq!(buf, b"MZdummy-pe-binary");
    }
    {
        let mut asset_entry = archive
            .by_name("Draki Sample/readme.txt")
            .expect("resource inside portable zip");
        let mut buf = Vec::new();
        asset_entry.read_to_end(&mut buf).unwrap();
        assert_eq!(buf, b"hello assets");
    }

    // Verify NSIS `.nsi` script: non-solid `SetCompressor zlib`, URL schemes, per-association unique prog_id,
    // single shell\open\command per association, and non-destructive OpenWithProgids uninstall.
    let nsi = generate_nsis_script(&options, &out_dir.join("nsis/setup.exe"));
    let nsi_preamble = nsi
        .split("Section \"Install\"")
        .next()
        .expect("NSIS script must contain Install section");
    let compressor_lines: Vec<&str> = nsi_preamble
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("SetCompressor"))
        .collect();
    assert_eq!(
        compressor_lines,
        vec!["SetCompressor zlib"],
        "NSIS preamble must specify exactly one non-solid `SetCompressor zlib` directive"
    );
    assert!(
        !nsi.to_ascii_uppercase().contains("/SOLID"),
        "NSIS script must NOT emit `/SOLID` compression"
    );
    assert!(nsi.contains(r#"Software\Classes\draki-plugin"#));
    assert!(nsi.contains(r#"Software\Classes\drakisample"#));
    assert!(nsi.contains(r#""URL Protocol" """#));
    assert!(nsi.contains(r#"DeleteRegKey HKCU "Software\Classes\draki-plugin""#));
    assert_eq!(
        nsi.matches(r#"Software\Classes\dev.draki.sample.assoc.0\shell\open\command"#)
            .count(),
        1,
        "prog_id shell open command must be written once per association"
    );
    assert_eq!(
        nsi.matches(r#"Software\Classes\dev.draki.sample.assoc.1\shell\open\command"#)
            .count(),
        1
    );
    assert!(nsi.contains(
        r#"WriteRegStr HKCU "Software\Classes\.drk\OpenWithProgids" "dev.draki.sample.assoc.0" """#
    ));
    assert!(nsi.contains(
        r#"WriteRegStr HKCU "Software\Classes\.md\OpenWithProgids" "dev.draki.sample.assoc.0" """#
    ));
    assert!(nsi.contains(
        r#"WriteRegStr HKCU "Software\Classes\.txt\OpenWithProgids" "dev.draki.sample.assoc.1" """#
    ));
    assert!(nsi.contains(r#"DeleteRegKey HKCU "Software\Classes\dev.draki.sample.assoc.0""#));
    assert!(nsi.contains(r#"DeleteRegKey HKCU "Software\Classes\dev.draki.sample.assoc.1""#));
    assert!(nsi.contains(
        r#"DeleteRegValue HKCU "Software\Classes\.drk\OpenWithProgids" "dev.draki.sample.assoc.0""#
    ));
    assert!(
        !nsi.contains(r#"DeleteRegKey HKCU "Software\Classes\.drk""#),
        "uninstall must not wipe the entire extension key"
    );
    assert!(
        !nsi.contains(r#"DeleteRegKey HKCU "Software\Classes\.md""#),
        "uninstall must not wipe the entire extension key"
    );

    // Verify WiX v4 `.wxs` manifest: default per-user mode (`LocalAppDataFolder` + `HKCU` + `Scope="perUser"` + ICE38/ICE64).
    let wxs = generate_wix_manifest(&options);
    assert!(wxs.contains("<Package Name=\"Draki Sample\""));
    assert!(wxs.contains("Version=\"1.4.2\""));
    assert!(wxs.contains("Scope=\"perUser\""));
    assert!(wxs.contains("<StandardDirectory Id=\"LocalAppDataFolder\">"));
    assert!(wxs.contains(r#"<RegistryKey Root="HKCU" Key="Software\Classes\draki-plugin">"#));
    let per_user_file_line = wxs
        .lines()
        .find(|line| line.contains("<File Id=\"MainExecutable\""))
        .expect("perUser MainExecutable File element");
    assert!(
        !per_user_file_line.contains("KeyPath=\"yes\""),
        "perUser <File> must not be the KeyPath (ICE38): {per_user_file_line}"
    );
    assert!(wxs.contains(
        r#"<RegistryValue Root="HKCU" Key="Software\Draki Labs\dev.draki.sample" Name="Installed" Type="integer" Value="1" KeyPath="yes" />"#
    ));
    assert!(wxs.contains(r#"<RemoveFolder Id="RemoveInstallFolder" On="uninstall" />"#));
    assert!(
        !wxs.contains("Guid=\"*\""),
        "perUser WiX components must use deterministic GUIDs instead of Guid=\"*\""
    );
    assert!(wxs.contains(r#"<File Id="ResourceFile_0" Name="readme.txt""#));
    assert!(wxs.contains(r#"<ComponentRef Id="ResourceComponent_0" />"#));
    assert!(
        !wxs.contains("<ProgId"),
        "perUser WiX manifest must register file associations under HKCU Software\\Classes"
    );
    assert!(
        wxs.contains(
            r#"<RegistryKey Root="HKCU" Key="Software\Classes\dev.draki.sample.assoc.0">"#
        )
    );
    assert!(wxs.contains(r#"<RegistryValue Type="string" Value="Draki project document" />"#));
    assert!(
        wxs.contains(
            r#"<RegistryKey Root="HKCU" Key="Software\Classes\dev.draki.sample.assoc.1">"#
        )
    );
    assert!(wxs.contains(r#"<RegistryValue Type="string" Value="Plain Text" />"#));
    assert!(wxs.contains(r#"<RegistryKey Root="HKCU" Key="Software\Classes\.drk">"#));
    assert!(wxs.contains(
        r#"<RegistryValue Type="string" Name="Content Type" Value="application/x-draki-doc" />"#
    ));
    assert!(wxs.contains(r#"<RegistryKey Root="HKCU" Key="Software\Classes\.md">"#));
    assert!(wxs.contains(r#"<RegistryKey Root="HKCU" Key="Software\Classes\.txt">"#));
    assert!(
        wxs.contains(r#"<RegistryValue Type="string" Name="Content Type" Value="text/plain" />"#)
    );
    assert!(
        wxs.contains(r#"<RegistryValue Type="string" Name="dev.draki.sample.assoc.0" Value="" />"#)
    );
    assert!(
        wxs.contains(r#"<RegistryValue Type="string" Name="dev.draki.sample.assoc.1" Value="" />"#)
    );

    // Verify WiX v4 `perMachine` mode (`File ... KeyPath="yes"`), `upgrade_code` XML escaping, and MSI version clamping.
    let mut machine_opts = options.clone();
    machine_opts.config.version = Some("2026.300.1".to_string());
    machine_opts.config.windows.install_mode = Some("perMachine".to_string());
    machine_opts.config.windows.upgrade_code = Some("A&B<\"GUID\">".to_string());
    let machine_wxs = generate_wix_manifest(&machine_opts);
    assert!(machine_wxs.contains("Version=\"255.255.1\""));
    assert!(machine_wxs.contains("UpgradeCode=\"A&amp;B&lt;&quot;GUID&quot;&gt;\""));
    assert!(machine_wxs.contains("Scope=\"perMachine\""));
    assert!(machine_wxs.contains("<StandardDirectory Id=\"ProgramFiles64Folder\">"));
    assert!(
        machine_wxs.contains(r#"<RegistryKey Root="HKLM" Key="Software\Classes\draki-plugin">"#)
    );
    let per_machine_file_line = machine_wxs
        .lines()
        .find(|line| line.contains("<File Id=\"MainExecutable\""))
        .expect("perMachine MainExecutable File element");
    assert!(
        per_machine_file_line.contains("KeyPath=\"yes\" />"),
        "perMachine <File> must keep KeyPath=\"yes\": {per_machine_file_line}"
    );
    let per_machine_res_line = machine_wxs
        .lines()
        .find(|line| line.contains("<File Id=\"ResourceFile_0\""))
        .expect("perMachine ResourceFile_0 element");
    assert!(
        per_machine_res_line.contains("Name=\"readme.txt\"")
            && per_machine_res_line.contains("KeyPath=\"yes\" />"),
        "perMachine resource <File> must set KeyPath=\"yes\": {per_machine_res_line}"
    );
    assert!(machine_wxs.contains(
        r#"<ProgId Id="dev.draki.sample.assoc.0" Description="Draki project document" Icon="MainExecutable" IconIndex="0" Advertise="no">"#
    ));
    assert!(machine_wxs.contains(
        r#"<ProgId Id="dev.draki.sample.assoc.1" Description="Plain Text" Icon="MainExecutable" IconIndex="0" Advertise="no">"#
    ));
    assert!(machine_wxs.contains(r#"<Extension Id="drk" ContentType="application/x-draki-doc">"#));
    assert!(machine_wxs.contains(r#"<Extension Id="md" ContentType="application/x-draki-doc">"#));
    assert!(machine_wxs.contains(r#"<Extension Id="txt" ContentType="text/plain">"#));
    assert!(machine_wxs.contains(
        r#"<Verb Id="open" Command="Open" TargetFile="MainExecutable" Argument="&quot;%1&quot;" />"#
    ));
    assert!(!machine_wxs.contains("Name=\"Installed\""));
    assert!(!machine_wxs.contains("RemoveInstallFolder"));

    // Verify NSIS string escaping for `$`, `"`, `\r`, `\n`, `\t` while preserving intentional NSIS variables.
    let mut esc_opts = options.clone();
    esc_opts.config.product_name = Some("Cash$App \"Pro\"".to_string());
    esc_opts.config.publisher = Some("Acme\tLabs\r\n$1".to_string());
    esc_opts.config.file_associations = vec![
        FileAssociation {
            ext: vec!["drk".to_string()],
            name: None,
            description: Some("Doc \"$NAME\"".to_string()),
            mime_type: None,
            role: None,
        },
        FileAssociation {
            ext: vec!["bak".to_string()],
            name: None,
            description: None,
            mime_type: None,
            role: None,
        },
    ];
    let esc_nsi = generate_nsis_script(&esc_opts, &out_dir.join("nsis/cash$setup.exe"));
    assert!(esc_nsi.contains("Name \"Cash$$App $\\\"Pro$\\\" 1.4.2\""));
    assert!(esc_nsi.contains("OutFile \"") && esc_nsi.contains("cash$$setup.exe\""));
    assert!(esc_nsi.contains("InstallDir \"$LOCALAPPDATA\\Programs\\Cash$$App $\\\"Pro$\\\"\""));
    assert!(esc_nsi.contains(
        "CreateShortcut \"$SMPROGRAMS\\Cash$$App $\\\"Pro$\\\"\\Cash$$App $\\\"Pro$\\\".lnk\" \"$INSTDIR\\draki-sample.exe\""
    ));
    assert!(esc_nsi.contains(
        "CreateShortcut \"$DESKTOP\\Cash$$App $\\\"Pro$\\\".lnk\" \"$INSTDIR\\draki-sample.exe\""
    ));
    assert!(esc_nsi.contains("\"Publisher\" \"Acme$\\tLabs$\\r$\\n$$1\""));
    assert!(esc_nsi.contains("\"Doc $\\\"$$NAME$\\\"\""));
    assert!(
        esc_nsi.contains("\"Cash$$App $\\\"Pro$\\\"\"") && !esc_nsi.contains("Cash$$$$App"),
        "fallback association description must escape product_name once, not twice"
    );

    esc_opts.config.windows.install_mode = Some("perMachine".to_string());
    let esc_machine_nsi = generate_nsis_script(&esc_opts, &out_dir.join("nsis/setup.exe"));
    assert!(esc_machine_nsi.contains("InstallDir \"$PROGRAMFILES64\\Cash$$App $\\\"Pro$\\\"\""));

    // Missing `wix` fails cleanly without attempting incompatible WiX v3 `candle`/`light`.
    let msi_err = build_msi_installer(&machine_opts).expect_err("missing wix must error");
    assert!(matches!(
        msi_err,
        BundlerError::MissingExternalTool { ref tool, .. } if tool == "wix"
    ));
}

#[cfg(unix)]
fn create_mock_wasm_bindgen(tools_dir: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(tools_dir).unwrap();
    let mock_bindgen = tools_dir.join("wasm-bindgen");
    fs::write(
        &mock_bindgen,
        "#!/bin/sh\n\
         target=\"\"\n\
         out_dir=\"\"\n\
         out_name=\"\"\n\
         input=\"\"\n\
         while [ \"$#\" -gt 0 ]; do\n\
           case \"$1\" in\n\
             --target) target=\"$2\"; shift 2 ;;\n\
             --out-dir) out_dir=\"$2\"; shift 2 ;;\n\
             --out-name) out_name=\"$2\"; shift 2 ;;\n\
             *) input=\"$1\"; shift ;;\n\
           esac\n\
         done\n\
         if [ \"$target\" != \"web\" ]; then\n\
           echo \"expected --target web, got '$target'\" >&2\n\
           exit 1\n\
         fi\n\
         printf 'export default async function init() {}\\n' > \"$out_dir/$out_name.js\"\n\
         cp \"$input\" \"$out_dir/${out_name}_bg.wasm\"\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&mock_bindgen).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&mock_bindgen, perms).unwrap();
}

#[test]
fn wasm_bundle_fails_fast_when_wasm_bindgen_is_missing() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&project_dir).unwrap();
    let wasm_bin = create_dummy_binary(&project_dir, "draki_sample.wasm", b"\0asm\x01\x00\x00\x00");

    let options = BundleOptions {
        project_dir,
        binary_path: wasm_bin,
        binary_name: "draki-sample".to_string(),
        out_dir: out_dir.clone(),
        target_triple: "wasm32-unknown-unknown".to_string(),
        target_platform: TargetPlatform::Wasm,
        formats: vec![BundleFormat::Wasm],
        config: sample_bundle_config(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    };

    let err = bundle_project(&options).expect_err("missing wasm-bindgen must fail fast");
    assert!(matches!(
        err,
        BundlerError::MissingExternalTool { ref tool, ref purpose }
            if tool == "wasm-bindgen" && purpose.contains("cargo install wasm-bindgen-cli")
    ));
    assert!(
        !out_dir.join("wasm").exists(),
        "must not create wasm output directory when wasm-bindgen is absent"
    );
}

#[cfg(unix)]
#[test]
fn wasm_bundle_emits_html_pwa_manifest_icons_wasm_and_static_assets() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let public_dir = project_dir.join("public");
    let out_dir = tmp.path().join("out");
    let mock_tools = tmp.path().join("tools");
    fs::create_dir_all(&public_dir).unwrap();
    fs::write(public_dir.join("robots.txt"), b"User-agent: *\nAllow: /\n").unwrap();
    create_mock_wasm_bindgen(&mock_tools);

    // Minimal valid WebAssembly module header (`\0asm` version 1).
    let wasm_payload = b"\0asm\x01\x00\x00\x00";
    let wasm_bin = create_dummy_binary(&project_dir, "draki_sample.wasm", wasm_payload);

    let mut cfg = sample_bundle_config();
    cfg.wasm.public_dir = Some(PathBuf::from("public"));

    let options = BundleOptions {
        project_dir,
        binary_path: wasm_bin,
        binary_name: "draki-sample".to_string(),
        out_dir: out_dir.clone(),
        target_triple: "wasm32-unknown-unknown".to_string(),
        target_platform: TargetPlatform::Wasm,
        formats: vec![BundleFormat::Wasm],
        config: cfg,
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: true,
        tool_search_paths: Some(vec![mock_tools]),
    };

    let output = bundle_project(&options).expect("WASM bundle should succeed");
    assert_eq!(output.artifacts.len(), 1);
    let wasm_out = &output.artifacts[0].path;
    assert!(wasm_out.join("draki_sample.js").is_file());
    assert!(wasm_out.join("draki_sample_bg.wasm").is_file());
    assert_eq!(
        fs::read(wasm_out.join("draki_sample_bg.wasm")).unwrap(),
        wasm_payload
    );
    assert!(wasm_out.join("robots.txt").is_file());
    assert_eq!(
        &fs::read(wasm_out.join("icon-192.png")).unwrap()[..4],
        b"\x89PNG"
    );
    assert_eq!(
        &fs::read(wasm_out.join("icon-512.png")).unwrap()[..4],
        b"\x89PNG"
    );

    let index_html = fs::read_to_string(wasm_out.join("index.html")).unwrap();
    assert!(index_html.contains("<canvas id=\"sample-canvas\"></canvas>"));
    assert!(index_html.contains("<title>Draki Sample Web</title>"));
    assert!(index_html.contains("./manifest.json"));
    assert!(index_html.contains("import init from './draki_sample.js';"));
    assert!(!index_html.contains("WebAssembly.instantiate"));

    let pwa: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(wasm_out.join("manifest.json")).unwrap())
            .expect("valid PWA manifest.json");
    assert_eq!(pwa["name"], "Draki Sample");
    assert_eq!(pwa["display"], "standalone");
    assert_eq!(pwa["theme_color"], "#111827");

    let manifest_path = output.updater_manifest.expect("updater manifest emitted");
    let manifest: UpdateManifest =
        serde_json::from_str(&fs::read_to_string(manifest_path).unwrap()).unwrap();
    assert_eq!(manifest.platform, TargetPlatform::Wasm);
    assert_eq!(manifest.artifacts[0].kind, "directory");
    assert_eq!(manifest.artifacts[0].sha256.len(), 64);
    assert!(manifest.artifacts[0].blockmap_file.is_none());
    assert!(manifest.artifacts[0].blockmap_sha256.is_none());
    assert!(
        manifest.platforms.is_empty(),
        "WASM directory bundle must not populate single-file platforms map"
    );
    assert!(
        !out_dir
            .join(format!("{}.blockmap", manifest.artifacts[0].relative_path))
            .exists(),
        "WASM directory artifact must not emit a .blockmap file on disk"
    );
}

#[cfg(unix)]
#[test]
fn wasm_bundle_escapes_html_and_sanitizes_unsafe_canvas_id() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    let mock_tools = tmp.path().join("tools");
    fs::create_dir_all(&project_dir).unwrap();
    create_mock_wasm_bindgen(&mock_tools);
    let wasm_bin = create_dummy_binary(&project_dir, "demo.wasm", b"\0asm\x01\x00\x00\x00");

    let cfg = BundleConfig {
        wasm: WasmBundleConfig {
            title: Some("<script>alert('xss')</script> & \"Demo\"".to_string()),
            theme_color: Some("\"><img src=x>".to_string()),
            background_color: Some("#000</style><script>bad()</script>".to_string()),
            canvas_id: Some("bad} body{display:none".to_string()),
            mount_id: None,
            public_dir: None,
            optimize: Some(false),
        },
        ..BundleConfig::default()
    };

    let options = BundleOptions {
        project_dir,
        binary_path: wasm_bin,
        binary_name: "demo".to_string(),
        out_dir,
        target_triple: "wasm32-unknown-unknown".to_string(),
        target_platform: TargetPlatform::Wasm,
        formats: vec![BundleFormat::Wasm],
        config: cfg,
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(vec![mock_tools]),
    };

    let output = bundle_project(&options).expect("WASM bundle should succeed");
    let index_html = fs::read_to_string(output.artifacts[0].path.join("index.html")).unwrap();
    assert!(index_html.contains(
        "<title>&lt;script&gt;alert(&#39;xss&#39;)&lt;/script&gt; &amp; &quot;Demo&quot;</title>"
    ));
    assert!(index_html.contains("content=\"&quot;&gt;&lt;img src=x&gt;\""));
    assert!(
        index_html.contains("background: #000&lt;/style&gt;&lt;script&gt;bad()&lt;/script&gt;;")
    );
    assert!(!index_html.contains("<script>alert"));
    assert!(!index_html.contains("</style><script>bad()"));
    assert!(index_html.contains("<canvas id=\"draki-canvas\"></canvas>"));
    assert!(index_html.contains("#draki-canvas {"));
}

#[cfg(unix)]
#[test]
fn wasm_bundle_mount_id_renders_dom_root_and_rejects_unsafe_mount_id() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_valid = tmp.path().join("out-valid");
    let out_unsafe = tmp.path().join("out-unsafe");
    let mock_tools = tmp.path().join("tools");
    fs::create_dir_all(&project_dir).unwrap();
    create_mock_wasm_bindgen(&mock_tools);
    let wasm_bin = create_dummy_binary(&project_dir, "web_demo.wasm", b"\0asm\x01\x00\x00\x00");

    let valid_opts = BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: wasm_bin.clone(),
        binary_name: "web-demo".to_string(),
        out_dir: out_valid,
        target_triple: "wasm32-unknown-unknown".to_string(),
        target_platform: TargetPlatform::Wasm,
        formats: vec![BundleFormat::Wasm],
        config: BundleConfig {
            wasm: WasmBundleConfig {
                mount_id: Some("draki-app".to_string()),
                optimize: Some(false),
                ..WasmBundleConfig::default()
            },
            ..BundleConfig::default()
        },
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(vec![mock_tools.clone()]),
    };
    let valid_out = bundle_project(&valid_opts).expect("valid mount_id bundle should succeed");
    let valid_html = fs::read_to_string(valid_out.artifacts[0].path.join("index.html")).unwrap();
    assert!(valid_html.contains("<div id=\"draki-app\"></div>"));
    assert!(valid_html.contains("#draki-app {"));
    assert!(!valid_html.contains("<canvas"));

    let unsafe_opts = BundleOptions {
        project_dir,
        binary_path: wasm_bin,
        binary_name: "web-demo".to_string(),
        out_dir: out_unsafe,
        target_triple: "wasm32-unknown-unknown".to_string(),
        target_platform: TargetPlatform::Wasm,
        formats: vec![BundleFormat::Wasm],
        config: BundleConfig {
            wasm: WasmBundleConfig {
                mount_id: Some("bad} body{display:none".to_string()),
                optimize: Some(false),
                ..WasmBundleConfig::default()
            },
            ..BundleConfig::default()
        },
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(vec![mock_tools]),
    };
    let unsafe_out =
        bundle_project(&unsafe_opts).expect("unsafe mount_id should fall back cleanly");
    let unsafe_html = fs::read_to_string(unsafe_out.artifacts[0].path.join("index.html")).unwrap();
    assert!(!unsafe_html.contains("body{display:none"));
    assert!(unsafe_html.contains("<div id=\"draki-app\"></div>"));
    assert!(!unsafe_html.contains("<canvas"));
}

#[cfg(unix)]
#[test]
fn wasm_bundle_sanitizes_unsafe_binary_stem_in_index_html_script_tag() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    let mock_tools = tmp.path().join("tools");
    fs::create_dir_all(&project_dir).unwrap();
    create_mock_wasm_bindgen(&mock_tools);

    let unsafe_wasm = create_dummy_binary(
        &project_dir,
        "app';alert(1) <x>.wasm",
        b"\0asm\x01\x00\x00\x00",
    );

    let opts = BundleOptions {
        project_dir,
        binary_path: unsafe_wasm,
        binary_name: "app';alert(1) <x>".to_string(),
        out_dir,
        target_triple: "wasm32-unknown-unknown".to_string(),
        target_platform: TargetPlatform::Wasm,
        formats: vec![BundleFormat::Wasm],
        config: BundleConfig {
            wasm: WasmBundleConfig {
                mount_id: Some("draki-app".to_string()),
                optimize: Some(false),
                ..WasmBundleConfig::default()
            },
            ..BundleConfig::default()
        },
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(vec![mock_tools]),
    };

    let out = bundle_project(&opts).expect("unsafe binary stem should sanitize cleanly");
    let wasm_dir = &out.artifacts[0].path;
    assert!(wasm_dir.join("app__alert_1___x_.js").is_file());
    assert!(wasm_dir.join("app__alert_1___x__bg.wasm").is_file());
    let index_html = fs::read_to_string(wasm_dir.join("index.html")).unwrap();
    let script_start = index_html
        .find("<script type=\"module\">")
        .expect("module script tag present");
    let script_end = index_html[script_start..]
        .find("</script>")
        .expect("closing script tag present");
    let script_block = &index_html[script_start..script_start + script_end];
    assert!(script_block.contains("import init from './app__alert_1___x_.js';"));
    assert!(!script_block.contains("alert(1)"));
    assert!(!script_block.contains("<x>"));
    assert!(index_html.contains("<title>app&#39;;alert(1) &lt;x&gt;</title>"));
}

#[cfg(unix)]
#[test]
fn wasm_bundle_invokes_mock_wasm_bindgen_hermetically() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    let mock_tools = tmp.path().join("tools");
    fs::create_dir_all(&project_dir).unwrap();
    fs::create_dir_all(&mock_tools).unwrap();

    let mock_bindgen = mock_tools.join("wasm-bindgen");
    fs::write(
        &mock_bindgen,
        "#!/bin/sh\n\
         out_dir=\"\"\n\
         out_name=\"\"\n\
         while [ \"$#\" -gt 0 ]; do\n\
           case \"$1\" in\n\
             --out-dir) out_dir=\"$2\"; shift 2 ;;\n\
             --out-name) out_name=\"$2\"; shift 2 ;;\n\
             *) shift ;;\n\
           esac\n\
         done\n\
         printf 'export default async function init() {}\\n' > \"$out_dir/$out_name.js\"\n\
         printf '\\000asm\\001\\000\\000\\000' > \"$out_dir/${out_name}_bg.wasm\"\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&mock_bindgen).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&mock_bindgen, perms).unwrap();

    let wasm_bin = create_dummy_binary(&project_dir, "draki-sample.wasm", b"\0asm\x01\x00\x00\x00");
    let options = BundleOptions {
        project_dir,
        binary_path: wasm_bin,
        binary_name: "draki-sample".to_string(),
        out_dir,
        target_triple: "wasm32-unknown-unknown".to_string(),
        target_platform: TargetPlatform::Wasm,
        formats: vec![BundleFormat::Wasm],
        config: sample_bundle_config(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(vec![mock_tools]),
    };

    let output = bundle_project(&options).expect("mock wasm-bindgen bundle should succeed");
    let artifact = &output.artifacts[0];
    assert!(
        artifact.notes.is_empty(),
        "expected no fallback notes when wasm-bindgen succeeds: {:?}",
        artifact.notes
    );
    assert!(artifact.path.join("draki_sample.js").is_file());
    assert!(artifact.path.join("draki_sample_bg.wasm").is_file());

    let index_html = fs::read_to_string(artifact.path.join("index.html")).unwrap();
    assert!(index_html.contains("import init from './draki_sample.js';"));
    assert!(index_html.contains("init();"));
    assert!(
        !index_html.contains("init('./draki_sample_bg.wasm')"),
        "must not emit deprecated wasm-bindgen init(path) call"
    );
}

#[test]
fn rejects_missing_binary_mismatched_formats_and_unsupported_targets() {
    let tmp = TempDir::new().expect("temp dir");

    // 1. Unsupported target triple.
    let err = resolve_target_triple(Some("mips64-unknown-plan9"))
        .expect_err("unknown triple must be rejected");
    assert!(matches!(err, BundlerError::UnsupportedTarget { .. }));

    // 2. Incompatible bundle format for target platform during planning.
    let plan_err = plan_bundle(&BundlePlanRequest {
        engine: EngineKind::Iced,
        target_dir: tmp.path().join("target"),
        binary_name: "demo".to_string(),
        host_triple: "aarch64-apple-darwin".to_string(),
        target: Some("x86_64-unknown-linux-gnu".to_string()),
        requested_formats: Some(vec![BundleFormat::Dmg]),
        configured_formats: Vec::new(),
        runner: BuildRunner::Auto,
        out_dir: None,
        explicit_binary: None,
        project_dir: None,
        release: true,
        profile: None,
        emit_updater_manifest: false,
    })
    .expect_err("dmg on linux must fail in plan_bundle");
    assert!(matches!(
        plan_err,
        BundlerError::IncompatibleBundleFormat {
            format: BundleFormat::Dmg,
            target: TargetPlatform::Linux
        }
    ));

    // 2c. Positive plan_bundle controls: GPUI succeeds for desktop and WASM, Iced succeeds for WASM.
    let gpui_desktop_plan = plan_bundle(&BundlePlanRequest {
        engine: EngineKind::Gpui,
        target_dir: tmp.path().join("target"),
        binary_name: "demo".to_string(),
        host_triple: "aarch64-apple-darwin".to_string(),
        target: Some("aarch64-apple-darwin".to_string()),
        requested_formats: None,
        configured_formats: Vec::new(),
        runner: BuildRunner::Auto,
        out_dir: None,
        explicit_binary: None,
        project_dir: None,
        release: true,
        profile: None,
        emit_updater_manifest: false,
    })
    .expect("GPUI desktop bundle plan should succeed");
    assert_eq!(gpui_desktop_plan.engine, EngineKind::Gpui);
    assert_eq!(gpui_desktop_plan.target_platform, TargetPlatform::Macos);
    assert_eq!(
        gpui_desktop_plan.formats,
        vec![BundleFormat::App, BundleFormat::AppTarGz, BundleFormat::Dmg,]
    );

    let gpui_wasm_plan = plan_bundle(&BundlePlanRequest {
        engine: EngineKind::Gpui,
        target_dir: tmp.path().join("target"),
        binary_name: "demo".to_string(),
        host_triple: "aarch64-apple-darwin".to_string(),
        target: Some("wasm".to_string()),
        requested_formats: None,
        configured_formats: Vec::new(),
        runner: BuildRunner::Auto,
        out_dir: None,
        explicit_binary: None,
        project_dir: None,
        release: true,
        profile: None,
        emit_updater_manifest: false,
    })
    .expect("GPUI WASM bundle plan should succeed");
    assert_eq!(gpui_wasm_plan.engine, EngineKind::Gpui);
    assert_eq!(gpui_wasm_plan.target_triple, "wasm32-unknown-unknown");
    assert_eq!(gpui_wasm_plan.target_platform, TargetPlatform::Wasm);
    assert_eq!(gpui_wasm_plan.formats, vec![BundleFormat::Wasm]);

    let iced_wasm_plan = plan_bundle(&BundlePlanRequest {
        engine: EngineKind::Iced,
        target_dir: tmp.path().join("target"),
        binary_name: "demo".to_string(),
        host_triple: "aarch64-apple-darwin".to_string(),
        target: Some("wasm".to_string()),
        requested_formats: None,
        configured_formats: Vec::new(),
        runner: BuildRunner::Auto,
        out_dir: None,
        explicit_binary: None,
        project_dir: None,
        release: true,
        profile: None,
        emit_updater_manifest: false,
    })
    .expect("Iced WASM bundle plan should succeed");
    assert_eq!(iced_wasm_plan.engine, EngineKind::Iced);
    assert_eq!(iced_wasm_plan.target_triple, "wasm32-unknown-unknown");
    assert_eq!(iced_wasm_plan.target_platform, TargetPlatform::Wasm);
    assert_eq!(iced_wasm_plan.formats, vec![BundleFormat::Wasm]);

    // 3. Missing binary file during bundle execution.
    let missing_err = bundle_project(&BundleOptions {
        project_dir: tmp.path().to_path_buf(),
        binary_path: tmp.path().join("does-not-exist"),
        binary_name: "demo".to_string(),
        out_dir: tmp.path().join("out"),
        target_triple: "aarch64-apple-darwin".to_string(),
        target_platform: TargetPlatform::Macos,
        formats: vec![BundleFormat::App],
        config: BundleConfig::default(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    })
    .expect_err("missing binary must fail");
    assert!(matches!(missing_err, BundlerError::MissingBinary { .. }));

    // 4. Mismatched format during bundle execution.
    let bin = create_dummy_binary(tmp.path(), "demo", b"bin");
    let mismatch_err = bundle_project(&BundleOptions {
        project_dir: tmp.path().to_path_buf(),
        binary_path: bin,
        binary_name: "demo".to_string(),
        out_dir: tmp.path().join("out"),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        target_platform: TargetPlatform::Windows,
        formats: vec![BundleFormat::Deb],
        config: BundleConfig::default(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    })
    .expect_err("deb on windows must fail");
    assert!(matches!(
        mismatch_err,
        BundlerError::IncompatibleBundleFormat {
            format: BundleFormat::Deb,
            target: TargetPlatform::Windows
        }
    ));
}

fn deterministic_pseudo_binary(len: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut state = seed;
    let mut i = 0usize;
    while out.len() < len {
        if i.is_multiple_of(4) {
            let line = format!("DRAKI_SYM_{i:06}_RENDER_PIPELINE_ENTRY\0");
            out.extend_from_slice(line.as_bytes());
        } else {
            for _ in 0..96 {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                out.push((state >> 56) as u8);
            }
        }
        i += 1;
    }
    out.truncate(len);
    out
}

#[test]
fn deterministic_zip_deb_and_appdir_builds_are_byte_identical_with_zeroed_timestamps() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let assets_dir = project_dir.join("assets");
    fs::create_dir_all(assets_dir.join("nested")).unwrap();
    fs::write(assets_dir.join("zeta.txt"), b"zeta payload").unwrap();
    fs::write(assets_dir.join("alpha.txt"), b"alpha payload").unwrap();
    fs::write(assets_dir.join("nested/b.dat"), b"nested b").unwrap();
    fs::write(assets_dir.join("nested/a.dat"), b"nested a").unwrap();
    fs::write(project_dir.join("extra.txt"), b"extra file").unwrap();

    let bin_payload = deterministic_pseudo_binary(96 * 1024, 0xCAFE_BABE_0001);
    let linux_bin = create_dummy_binary(&project_dir, "draki-det", &bin_payload);
    let win_bin = create_dummy_binary(&project_dir, "draki-det.exe", &bin_payload);

    let mut cfg_a = sample_bundle_config();
    cfg_a.resources = vec![PathBuf::from("assets"), PathBuf::from("extra.txt")];
    let mut cfg_b = sample_bundle_config();
    // Reverse top-level resource listing order to verify deterministic resource sorting.
    cfg_b.resources = vec![PathBuf::from("extra.txt"), PathBuf::from("assets")];

    // 1. Repeated Linux `.deb` + `.AppDir.tar.gz` builds produce byte-for-byte identical files.
    let linux_out_1 = tmp.path().join("linux-1");
    let linux_out_2 = tmp.path().join("linux-2");
    let linux_1 = bundle_project(&BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: linux_bin.clone(),
        binary_name: "draki-det".to_string(),
        out_dir: linux_out_1,
        target_triple: "x86_64-unknown-linux-gnu".to_string(),
        target_platform: TargetPlatform::Linux,
        formats: vec![BundleFormat::Deb, BundleFormat::AppImage],
        config: cfg_a.clone(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("first linux bundle");
    let linux_2 = bundle_project(&BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: linux_bin,
        binary_name: "draki-det".to_string(),
        out_dir: linux_out_2,
        target_triple: "x86_64-unknown-linux-gnu".to_string(),
        target_platform: TargetPlatform::Linux,
        formats: vec![BundleFormat::Deb, BundleFormat::AppImage],
        config: cfg_b.clone(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("second linux bundle");

    let deb_1 = fs::read(&linux_1.artifacts[0].path).unwrap();
    let deb_2 = fs::read(&linux_2.artifacts[0].path).unwrap();
    assert_eq!(
        deb_1, deb_2,
        ".deb builds must be byte-for-byte deterministic"
    );

    let appdir_1 = fs::read(&linux_1.artifacts[1].path).unwrap();
    let appdir_2 = fs::read(&linux_2.artifacts[1].path).unwrap();
    assert_eq!(
        appdir_1, appdir_2,
        ".AppDir.tar.gz builds must be byte-for-byte deterministic"
    );

    // Verify ar/gzip/tar timestamps, uid/gid normalization, and sorted recursive entries in `.deb`.
    let mut ar_reader = ar::Archive::new(std::io::Cursor::new(&deb_1));
    let mut deb_data_paths = Vec::new();
    while let Some(entry_res) = ar_reader.next_entry() {
        let mut entry = entry_res.unwrap();
        let name = String::from_utf8_lossy(entry.header().identifier()).into_owned();
        assert_eq!(entry.header().mtime(), 0, "ar entry {name} mtime must be 0");
        assert_eq!(entry.header().uid(), 0, "ar entry {name} uid must be 0");
        assert_eq!(entry.header().gid(), 0, "ar entry {name} gid must be 0");
        if name.ends_with(".tar.gz") {
            let mut gz_bytes = Vec::new();
            entry.read_to_end(&mut gz_bytes).unwrap();
            assert_eq!(
                &gz_bytes[4..8],
                &[0, 0, 0, 0],
                "{name} gzip MTIME must be 0"
            );
            assert_eq!(gz_bytes[9], 0x03, "{name} gzip OS must be Unix (3)");
            let mut tar_archive = tar::Archive::new(GzDecoder::new(std::io::Cursor::new(gz_bytes)));
            for tar_entry in tar_archive.entries().unwrap() {
                let tar_entry = tar_entry.unwrap();
                let path = tar_entry
                    .path()
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                assert_eq!(
                    tar_entry.header().mtime().unwrap(),
                    0,
                    "tar entry {path} inside {name} must have mtime == 0"
                );
                assert_eq!(
                    tar_entry.header().uid().unwrap(),
                    0,
                    "tar entry {path} inside {name} must have uid == 0"
                );
                assert_eq!(
                    tar_entry.header().gid().unwrap(),
                    0,
                    "tar entry {path} inside {name} must have gid == 0"
                );
                if name == "data.tar.gz" && tar_entry.header().entry_type().is_file() {
                    deb_data_paths.push(path);
                }
            }
        }
    }
    let deb_res_paths: Vec<&str> = deb_data_paths
        .iter()
        .map(String::as_str)
        .filter(|p| p.contains("usr/share/draki-det/"))
        .map(|p| p.trim_start_matches("./"))
        .collect();
    assert_eq!(
        deb_res_paths,
        vec![
            "usr/share/draki-det/assets/alpha.txt",
            "usr/share/draki-det/assets/nested/a.dat",
            "usr/share/draki-det/assets/nested/b.dat",
            "usr/share/draki-det/assets/zeta.txt",
            "usr/share/draki-det/extra.txt",
        ],
        ".deb resources and nested directory entries must be sorted deterministically"
    );

    assert_eq!(
        &appdir_1[4..8],
        &[0, 0, 0, 0],
        "AppDir.tar.gz MTIME must be 0"
    );
    assert_eq!(appdir_1[9], 0x03, "AppDir.tar.gz OS must be Unix (3)");
    let mut appdir_tar = tar::Archive::new(GzDecoder::new(std::io::Cursor::new(&appdir_1)));
    let mut appdir_file_paths = Vec::new();
    for entry in appdir_tar.entries().unwrap() {
        let entry = entry.unwrap();
        let path = entry.path().unwrap().to_string_lossy().replace('\\', "/");
        assert_eq!(
            entry.header().mtime().unwrap(),
            0,
            "AppDir tar entry {path} must have mtime == 0"
        );
        assert_eq!(
            entry.header().uid().unwrap(),
            0,
            "AppDir tar entry {path} must have uid == 0"
        );
        assert_eq!(
            entry.header().gid().unwrap(),
            0,
            "AppDir tar entry {path} must have gid == 0"
        );
        if entry.header().entry_type().is_file() {
            appdir_file_paths.push(path);
        }
    }
    let appdir_res_paths: Vec<&str> = appdir_file_paths
        .iter()
        .map(String::as_str)
        .filter(|p| p.contains("/usr/share/draki-det/"))
        .collect();
    assert_eq!(
        appdir_res_paths,
        vec![
            "Draki Sample.AppDir/usr/share/draki-det/assets/alpha.txt",
            "Draki Sample.AppDir/usr/share/draki-det/assets/nested/a.dat",
            "Draki Sample.AppDir/usr/share/draki-det/assets/nested/b.dat",
            "Draki Sample.AppDir/usr/share/draki-det/assets/zeta.txt",
            "Draki Sample.AppDir/usr/share/draki-det/extra.txt",
        ],
        "AppDir.tar.gz resources and nested directory entries must be sorted deterministically"
    );

    // 2. Repeated Windows `.zip` builds produce byte-for-byte identical files with zeroed timestamps and sorted entries.
    let win_out_1 = tmp.path().join("win-1");
    let win_out_2 = tmp.path().join("win-2");
    let win_1 = bundle_project(&BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: win_bin.clone(),
        binary_name: "draki-det".to_string(),
        out_dir: win_out_1,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        target_platform: TargetPlatform::Windows,
        formats: vec![BundleFormat::PortableZip],
        config: cfg_a,
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("first windows zip");
    let win_2 = bundle_project(&BundleOptions {
        project_dir,
        binary_path: win_bin,
        binary_name: "draki-det".to_string(),
        out_dir: win_out_2,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        target_platform: TargetPlatform::Windows,
        formats: vec![BundleFormat::PortableZip],
        config: cfg_b,
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: false,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("second windows zip");

    let zip_1 = fs::read(&win_1.artifacts[0].path).unwrap();
    let zip_2 = fs::read(&win_2.artifacts[0].path).unwrap();
    assert_eq!(
        zip_1, zip_2,
        ".zip builds must be byte-for-byte deterministic"
    );

    let mut zip_archive = zip::ZipArchive::new(std::io::Cursor::new(&zip_1)).unwrap();
    let mut zip_entries = Vec::with_capacity(zip_archive.len());
    for idx in 0..zip_archive.len() {
        let entry = zip_archive.by_index(idx).unwrap();
        let name = entry.name().unwrap().into_owned();
        assert_eq!(
            entry.last_modified(),
            Some(zip::DateTime::default()),
            "zip entry {name} must use deterministic default DOS timestamp"
        );
        zip_entries.push(name);
    }
    assert_eq!(
        zip_entries,
        vec![
            "Draki Sample/assets/alpha.txt",
            "Draki Sample/assets/nested/a.dat",
            "Draki Sample/assets/nested/b.dat",
            "Draki Sample/assets/zeta.txt",
            "Draki Sample/extra.txt",
            "Draki Sample/draki-det.exe",
        ],
        ".zip entries and nested directory files must be sorted deterministically with static resources before main executable"
    );
}

#[test]
fn deb_and_zip_single_resource_change_preserves_high_blockmap_download_plan_reuse() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let assets_dir = project_dir.join("assets");
    fs::create_dir_all(&assets_dir).unwrap();

    // Place the majority (>90%) of unchanged bytes AFTER the mutated resource (`01-locales.json`)
    // and grow that resource across a 512-byte tar block boundary so both tar and zip offsets
    // shift. Continuous gzip would cascade through the trailing 1 MiB payload and collapse reuse.
    let bin_bytes = deterministic_pseudo_binary(64 * 1024, 0xDEAD_BEEF_1234);
    let linux_bin = create_dummy_binary(&project_dir, "draki-diff", &bin_bytes);
    let win_bin = create_dummy_binary(&project_dir, "draki-diff.exe", &bin_bytes);

    fs::write(
        assets_dir.join("01-locales.json"),
        b"{\"en\":\"Hello Draki\",\"version\":1}\n",
    )
    .unwrap();
    fs::write(
        assets_dir.join("02-shaders.bin"),
        deterministic_pseudo_binary(1024 * 1024, 0x3333_4444),
    )
    .unwrap();

    let mut cfg = sample_bundle_config();
    cfg.resources = vec![PathBuf::from("assets")];

    // Build v1 Linux `.deb` + Windows `.zip` with updater manifests & `.blockmap` files.
    let deb_v1_out = tmp.path().join("deb-v1");
    let deb_v1 = bundle_project(&BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: linux_bin.clone(),
        binary_name: "draki-diff".to_string(),
        out_dir: deb_v1_out.clone(),
        target_triple: "x86_64-unknown-linux-gnu".to_string(),
        target_platform: TargetPlatform::Linux,
        formats: vec![BundleFormat::Deb],
        config: cfg.clone(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: true,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("deb v1");

    let zip_v1_out = tmp.path().join("zip-v1");
    let zip_v1 = bundle_project(&BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: win_bin.clone(),
        binary_name: "draki-diff".to_string(),
        out_dir: zip_v1_out.clone(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        target_platform: TargetPlatform::Windows,
        formats: vec![BundleFormat::PortableZip],
        config: cfg.clone(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: true,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("zip v1");

    // Mutate only 1 early resource (`01-locales.json`), growing it past a 512-byte tar block
    // boundary ahead of the 1 MiB `02-shaders.bin` payload, and bump patch version.
    let updated_locale = format!(
        "{{\"en\":\"{}\",\"version\":2}}\n",
        "Hello Draki! ".repeat(48)
    );
    fs::write(
        assets_dir.join("01-locales.json"),
        updated_locale.as_bytes(),
    )
    .unwrap();
    cfg.version = Some("1.4.3".to_string());

    let deb_v2_out = tmp.path().join("deb-v2");
    let deb_v2 = bundle_project(&BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: linux_bin,
        binary_name: "draki-diff".to_string(),
        out_dir: deb_v2_out.clone(),
        target_triple: "x86_64-unknown-linux-gnu".to_string(),
        target_platform: TargetPlatform::Linux,
        formats: vec![BundleFormat::Deb],
        config: cfg.clone(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: true,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("deb v2");

    let zip_v2_out = tmp.path().join("zip-v2");
    let zip_v2 = bundle_project(&BundleOptions {
        project_dir,
        binary_path: win_bin,
        binary_name: "draki-diff".to_string(),
        out_dir: zip_v2_out.clone(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        target_platform: TargetPlatform::Windows,
        formats: vec![BundleFormat::PortableZip],
        config: cfg,
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        signing_private_key: None,
        flat_asset_urls: None,
        emit_updater_manifest: true,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("zip v2");

    // Load v1 & v2 blockmaps directly from the emitted `update-manifest.json` metadata.
    let load_blockmap = |manifest_path: &Path, out_dir: &Path| -> BlockMap {
        let raw = fs::read_to_string(manifest_path).unwrap();
        let manifest: UpdateManifest = serde_json::from_str(&raw).unwrap();
        assert_eq!(manifest.artifacts.len(), 1);
        let entry = &manifest.artifacts[0];
        let rel = entry
            .blockmap_file
            .as_deref()
            .expect("file artifact must include blockmapFile");
        let bm_bytes = fs::read(out_dir.join(rel)).expect("read .blockmap file");
        assert_eq!(
            &bm_bytes[..2],
            &[0x1f, 0x8b],
            "{rel} must be gzip-compressed"
        );
        assert_eq!(
            entry.blockmap_sha256.as_deref(),
            Some(sha256_bytes(&bm_bytes).as_str()),
            "blockmapSha256 must match SHA-256 of .blockmap file"
        );
        let bm = BlockMap::from_bytes(&bm_bytes).expect("decode v2 .blockmap");
        assert_eq!(bm.version, "2");
        assert_eq!(bm.total_size(), entry.size);
        bm
    };

    let deb_bm_v1 = load_blockmap(deb_v1.updater_manifest.as_deref().unwrap(), &deb_v1_out);
    let deb_bm_v2 = load_blockmap(deb_v2.updater_manifest.as_deref().unwrap(), &deb_v2_out);
    let deb_plan = DownloadPlan::build(&deb_bm_v1, &deb_bm_v2, PlanOptions::default()).unwrap();
    assert!(deb_plan.download_bytes > 0, ".deb v1 and v2 must differ");
    assert!(
        deb_plan.saved_percent() > 60.0,
        ".deb differential reuse {:.2}% must exceed 60% when an early resource shifts >90% of payload (reused={}/{})",
        deb_plan.saved_percent(),
        deb_plan.reused_bytes,
        deb_plan.total_size,
    );

    let zip_bm_v1 = load_blockmap(zip_v1.updater_manifest.as_deref().unwrap(), &zip_v1_out);
    let zip_bm_v2 = load_blockmap(zip_v2.updater_manifest.as_deref().unwrap(), &zip_v2_out);
    let zip_plan = DownloadPlan::build(&zip_bm_v1, &zip_bm_v2, PlanOptions::default()).unwrap();
    assert!(zip_plan.download_bytes > 0, ".zip v1 and v2 must differ");
    assert!(
        zip_plan.saved_percent() > 60.0,
        ".zip differential reuse {:.2}% must exceed 60% when an early resource shifts >90% of payload (reused={}/{})",
        zip_plan.saved_percent(),
        zip_plan.reused_bytes,
        zip_plan.total_size,
    );
}

#[cfg(target_os = "macos")]
mod macos_native_verification {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    fn is_hdiutil_sandbox_device_unavailable(stdout: &[u8], stderr: &[u8]) -> bool {
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(stdout),
            String::from_utf8_lossy(stderr)
        )
        .to_lowercase();
        combined.contains("device not configured")
            || combined.contains("设备未配置")
            || combined.contains("enxio")
            || combined.contains("operation not permitted")
    }

    fn extract_udif_hfs_tree(
        hfs: &mut HfsPlus,
        dev: &mut MemoryBackend,
        hfs_dir: &str,
        host_dir: &Path,
    ) {
        use fstool::fs::{EntryKind, Filesystem};

        fs::create_dir_all(host_dir).expect("create extracted HFS+ dir");
        let entries = hfs.list_path(dev, hfs_dir).expect("list HFS+ directory");
        for entry in entries {
            if entry.name == "." || entry.name == ".." {
                continue;
            }
            let child_hfs = if hfs_dir == "/" {
                format!("/{}", entry.name)
            } else {
                format!("{hfs_dir}/{}", entry.name)
            };
            let child_host = host_dir.join(&entry.name);
            match entry.kind {
                EntryKind::Dir => {
                    extract_udif_hfs_tree(hfs, dev, &child_hfs, &child_host);
                    if let Ok(attrs) = Filesystem::getattr(hfs, dev, Path::new(&child_hfs)) {
                        let mode = u32::from(attrs.mode & 0o7777);
                        if mode != 0 {
                            let _ =
                                fs::set_permissions(&child_host, fs::Permissions::from_mode(mode));
                        }
                    }
                }
                EntryKind::Symlink => {
                    let target = hfs
                        .read_symlink_target_path(dev, &child_hfs)
                        .expect("read HFS+ symlink target");
                    std::os::unix::fs::symlink(target, &child_host)
                        .expect("materialize HFS+ symlink");
                }
                EntryKind::Regular => {
                    let attrs = Filesystem::getattr(hfs, dev, Path::new(&child_hfs))
                        .expect("stat HFS+ regular file");
                    let mut reader = hfs
                        .open_file_reader(dev, &child_hfs)
                        .expect("open HFS+ regular file");
                    let mut out_file =
                        fs::File::create(&child_host).expect("create extracted host file");
                    std::io::copy(&mut reader, &mut out_file).expect("stream HFS+ file");
                    let mode = u32::from(attrs.mode & 0o7777);
                    fs::set_permissions(
                        &child_host,
                        fs::Permissions::from_mode(if mode == 0 { 0o644 } else { mode }),
                    )
                    .expect("set extracted HFS+ file mode");
                }
                _ => {}
            }
        }
    }

    /// RAII mount guard ensuring `hdiutil detach` (or extracted sandbox fallback cleanup)
    /// always runs even if an assertion panics.
    struct MountedDmg {
        mount_point: PathBuf,
        extracted_fallback: bool,
        detached: bool,
    }

    impl MountedDmg {
        fn attach(dmg_path: &Path, mount_point: PathBuf) -> Self {
            fs::create_dir_all(&mount_point).expect("create mount point");
            let out = Command::new("hdiutil")
                .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
                .arg(&mount_point)
                .arg(dmg_path)
                .output()
                .expect("invoke hdiutil attach");
            if out.status.success() {
                return Self {
                    mount_point,
                    extracted_fallback: false,
                    detached: false,
                };
            }
            if is_hdiutil_sandbox_device_unavailable(&out.stdout, &out.stderr) {
                let mut archive =
                    udif::DmgArchive::open(dmg_path).expect("open DMG for sandbox mount fallback");
                let hfs_bytes = archive
                    .extract_main_partition()
                    .expect("extract main HFS+ partition from DMG");
                let mut mem_dev = MemoryBackend::from_bytes(hfs_bytes);
                let verify_report =
                    hfs_verify::verify(&mut mem_dev, &VerifyOpts::default()).expect("verify HFS+");
                assert!(
                    verify_report.is_clean(),
                    "extracted DMG HFS+ failed fsck: {verify_report:?}"
                );
                let mut hfs = HfsPlus::open(&mut mem_dev).expect("open HFS+ volume");
                extract_udif_hfs_tree(&mut hfs, &mut mem_dev, "/", &mount_point);
                return Self {
                    mount_point,
                    extracted_fallback: true,
                    detached: false,
                };
            }
            panic!(
                "hdiutil attach failed for {}: stdout={} stderr={}",
                dmg_path.display(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }

        fn path(&self) -> &Path {
            &self.mount_point
        }

        fn detach(mut self) {
            self.detach_now();
        }

        fn detach_now(&mut self) {
            if self.detached {
                return;
            }
            if self.extracted_fallback {
                let _ = fs::remove_dir_all(&self.mount_point);
                fs::create_dir_all(&self.mount_point).expect("recreate empty mount point");
                self.detached = true;
                return;
            }
            let normal = Command::new("hdiutil")
                .arg("detach")
                .arg(&self.mount_point)
                .output();
            if normal.as_ref().is_ok_and(|o| o.status.success()) {
                self.detached = true;
                return;
            }
            let forced = Command::new("hdiutil")
                .args(["detach", "-force"])
                .arg(&self.mount_point)
                .output()
                .expect("invoke hdiutil detach -force");
            assert!(
                forced.status.success(),
                "hdiutil detach -force failed for {}: {}",
                self.mount_point.display(),
                String::from_utf8_lossy(&forced.stderr)
            );
            self.detached = true;
        }
    }

    impl Drop for MountedDmg {
        fn drop(&mut self) {
            if self.detached {
                return;
            }
            if self.extracted_fallback {
                let _ = fs::remove_dir_all(&self.mount_point);
                self.detached = true;
                return;
            }
            let _ = Command::new("hdiutil")
                .args(["detach", "-force"])
                .arg(&self.mount_point)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            self.detached = true;
        }
    }

    fn compile_c_macho(out_path: &Path, extra_args: &[&str], c_source: &[u8]) {
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).expect("create Mach-O parent dir");
        }
        let mut child = Command::new("clang")
            .args(extra_args)
            .args(["-x", "c", "-", "-o"])
            .arg(out_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn clang");
        child
            .stdin
            .as_mut()
            .expect("clang stdin")
            .write_all(c_source)
            .expect("write C source");
        let output = child.wait_with_output().expect("wait clang");
        assert!(
            output.status.success(),
            "clang failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn assert_codesign_verify_strict(target: &Path) {
        let out = Command::new("codesign")
            .args(["--verify", "--deep", "--strict", "--verbose=4"])
            .arg(target)
            .output()
            .expect("invoke codesign --verify");
        assert!(
            out.status.success(),
            "codesign --verify --deep --strict failed on {}: {}",
            target.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn codesign_display_stderr(target: &Path, extra_args: &[&str]) -> String {
        let out = Command::new("codesign")
            .arg("-dvvv")
            .args(extra_args)
            .arg(target)
            .output()
            .expect("invoke codesign -dvvv");
        assert!(
            out.status.success(),
            "codesign -dvvv failed on {}: {}",
            target.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }

    fn collect_junk_files(root: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if draki_bundler::paths::is_macos_metadata_junk(&name) {
                found.push(entry.path());
            }
            if entry
                .file_type()
                .map(|ft| ft.is_dir() && !ft.is_symlink())
                .unwrap_or(false)
            {
                collect_junk_files(&entry.path(), found);
            }
        }
    }

    struct SparkFixture {
        project_dir: PathBuf,
        main_bin: PathBuf,
        config: BundleConfig,
        plugin_metadata: PluginBundleMetadata,
    }

    fn setup_real_macho_spark_project(tmp: &Path) -> SparkFixture {
        let project_dir = tmp.join("spark-project");
        fs::create_dir_all(&project_dir).unwrap();

        let main_bin = project_dir.join("draki-spark");
        compile_c_macho(
            &main_bin,
            &["-Wl,-adhoc_codesign"],
            b"int main(void) { return 0; }\n",
        );

        // Nested helper Mach-O binary (`resources/bin/rg`) deliberately stripped of `+x` (0o644)
        // and surrounded by `.DS_Store` / AppleDouble `._*` junk + Finder detritus xattr.
        let res_bin_dir = project_dir.join("resources/bin");
        let rg_src = res_bin_dir.join("rg");
        compile_c_macho(
            &rg_src,
            &["-Wl,-adhoc_codesign"],
            b"int main(void) { return 42; }\n",
        );
        let initial_rg_sig = codesign_display_stderr(&rg_src, &[]);
        assert!(
            initial_rg_sig.contains("linker-signed"),
            "clang -Wl,-adhoc_codesign Mach-O must start linker-signed: {initial_rg_sig}"
        );
        fs::set_permissions(&rg_src, fs::Permissions::from_mode(0o644)).unwrap();

        let xattr_set = Command::new("xattr")
            .args([
                "-wx",
                "com.apple.FinderInfo",
                "5445585454545854000000000000000000000000000000000000000000000000",
            ])
            .arg(&rg_src)
            .output()
            .expect("invoke xattr -wx");
        assert!(
            xattr_set.status.success(),
            "failed to attach com.apple.FinderInfo to fixture: {}",
            String::from_utf8_lossy(&xattr_set.stderr)
        );

        let helper_script = res_bin_dir.join("env.sh");
        fs::write(&helper_script, b"#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&helper_script, fs::Permissions::from_mode(0o755)).unwrap();

        fs::write(res_bin_dir.join(".DS_Store"), b"finder-junk").unwrap();
        fs::write(res_bin_dir.join("._rg"), b"apple-double-junk").unwrap();

        // Nested code bundle (`resources/plugins/Preview.bundle`) with its own Mach-O MH_BUNDLE.
        let plugin_bundle = project_dir.join("resources/plugins/Preview.bundle");
        let plugin_macho = plugin_bundle.join("Contents/MacOS/Preview");
        compile_c_macho(
            &plugin_macho,
            &["-bundle"],
            b"int draki_preview_entry(void) { return 7; }\n",
        );
        fs::write(
            plugin_bundle.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>Preview</string>
  <key>CFBundleIdentifier</key><string>dev.draki.spark.preview</string>
  <key>CFBundleName</key><string>Preview</string>
  <key>CFBundlePackageType</key><string>BNDL</string>
  <key>CFBundleShortVersionString</key><string>0.3.0</string>
  <key>CFBundleVersion</key><string>0.3.0</string>
</dict></plist>"#,
        )
        .unwrap();

        // Nested framework (`Demo.framework`) with standard Versions/Current symlink topology.
        let fw_dir = project_dir.join("Demo.framework");
        let fw_ver_a = fw_dir.join("Versions/A");
        fs::create_dir_all(fw_ver_a.join("Resources")).unwrap();
        compile_c_macho(
            &fw_ver_a.join("Demo"),
            &["-dynamiclib"],
            b"int draki_demo_fw(void) { return 9; }\n",
        );
        fs::set_permissions(fw_ver_a.join("Demo"), fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(fw_ver_a.join(".DS_Store"), b"fw-ds-store").unwrap();
        fs::write(
            fw_ver_a.join("Resources/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>Demo</string>
  <key>CFBundleIdentifier</key><string>dev.draki.spark.demo</string>
  <key>CFBundleName</key><string>Demo</string>
  <key>CFBundlePackageType</key><string>FMWK</string>
  <key>CFBundleShortVersionString</key><string>0.3.0</string>
  <key>CFBundleVersion</key><string>0.3.0</string>
</dict></plist>"#,
        )
        .unwrap();
        std::os::unix::fs::symlink("A", fw_dir.join("Versions/Current")).unwrap();
        std::os::unix::fs::symlink("Versions/Current/Demo", fw_dir.join("Demo")).unwrap();
        std::os::unix::fs::symlink("Versions/Current/Resources", fw_dir.join("Resources")).unwrap();

        let mut config = sample_bundle_config();
        config.product_name = Some("Draki Spark".to_string());
        config.identifier = Some("dev.draki.spark".to_string());
        config.version = Some("0.3.0".to_string());
        config.resources = vec![
            PathBuf::from("resources/bin"),
            PathBuf::from("resources/plugins"),
        ];
        config.macos.frameworks = vec![PathBuf::from("Demo.framework")];
        config.macos.signing_identity = Some("   ".to_string()); // blank must normalize to ad-hoc "-"
        config.updater.pub_date = Some("2026-12-31T00:00:00Z".to_string());

        let mut plugin_metadata = sample_plugin_metadata();
        plugin_metadata.entitlements = vec!["com.apple.security.network.client".to_string()];

        SparkFixture {
            project_dir,
            main_bin,
            config,
            plugin_metadata,
        }
    }

    #[test]
    fn macos_native_bundle_signs_nested_macho_inside_out_mounts_dmg_and_hashes_post_sign() {
        let tmp = TempDir::new().expect("temp dir");
        let fixture = setup_real_macho_spark_project(tmp.path());

        let signed_out = tmp.path().join("out-signed");
        let signed_options = BundleOptions {
            project_dir: fixture.project_dir.clone(),
            binary_path: fixture.main_bin.clone(),
            binary_name: "draki-spark".to_string(),
            out_dir: signed_out.clone(),
            target_triple: draki_bundler::host_target_triple().to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App, BundleFormat::Dmg],
            config: fixture.config.clone(),
            plugin_metadata: fixture.plugin_metadata.clone(),
            no_sign: false,
            signing_private_key: None,
            flat_asset_urls: None,
            emit_updater_manifest: true,
            tool_search_paths: None,
        };

        let output = bundle_project(&signed_options).expect("signed macOS app + dmg bundle");
        assert_eq!(output.artifacts.len(), 2);
        let app_artifact = &output.artifacts[0];
        let dmg_artifact = &output.artifacts[1];
        assert_eq!(app_artifact.format, BundleFormat::App);
        assert!(
            app_artifact.notes.is_empty(),
            "signed macOS .app must not emit unsigned note: {:?}",
            app_artifact.notes
        );

        let app_path = &app_artifact.path;
        assert!(
            app_path
                .join("Contents/_CodeSignature/CodeResources")
                .is_file(),
            "ad-hoc bundle seal must create Contents/_CodeSignature/CodeResources"
        );

        let mut junk = Vec::new();
        collect_junk_files(app_path, &mut junk);
        assert!(
            junk.is_empty(),
            ".DS_Store and AppleDouble ._* files must never enter .app: {junk:?}"
        );

        // Nested 0o644 Mach-O `rg` must be promoted to 0o755, stripped of FinderInfo detritus xattr,
        // executable, and properly signed (not linker-signed).
        let bundled_rg = app_path.join("Contents/Resources/bin/rg");
        assert!(
            !Command::new("xattr")
                .args(["-p", "com.apple.FinderInfo"])
                .arg(&bundled_rg)
                .output()
                .expect("check bundled rg FinderInfo xattr")
                .status
                .success(),
            "copy_file_clean must strip com.apple.FinderInfo detritus xattr from bundled files"
        );
        assert_eq!(
            fs::metadata(&bundled_rg).unwrap().permissions().mode() & 0o777,
            0o755,
            "nested MH_EXECUTE Mach-O must receive 0o755 permissions"
        );
        assert_eq!(
            Command::new(&bundled_rg)
                .status()
                .expect("run bundled rg")
                .code(),
            Some(42)
        );
        let rg_sig = codesign_display_stderr(&bundled_rg, &[]);
        assert!(
            !rg_sig.contains("linker-signed"),
            "nested Resources/bin/rg must be re-signed inside-out (not left linker-signed): {rg_sig}"
        );
        let main_sig = codesign_display_stderr(&app_path.join("Contents/MacOS/draki-spark"), &[]);
        assert!(
            !main_sig.contains("linker-signed"),
            "main executable must carry bundle seal instead of ld64 linker-signed stub: {main_sig}"
        );

        // Outer .app carries entitlements, while nested helper Mach-O does not inherit leaked outer entitlements.
        let app_ents = codesign_display_stderr(app_path, &["--entitlements", ":-"]);
        assert!(
            app_ents.contains("com.apple.security.network.client"),
            "outer .app must embed merged entitlements: {app_ents}"
        );
        let rg_ents = codesign_display_stderr(&bundled_rg, &["--entitlements", ":-"]);
        assert!(
            !rg_ents.contains("com.apple.security.network.client"),
            "nested helper binary must not receive outer app entitlements: {rg_ents}"
        );

        assert_codesign_verify_strict(app_path);

        // Verify signed `.dmg` via `codesign --verify`, `hdiutil verify`, `hdiutil imageinfo`, and real mount!
        let dmg_path = &dmg_artifact.path;
        assert_codesign_verify_strict(dmg_path);

        let verify_out = Command::new("hdiutil")
            .arg("verify")
            .arg(dmg_path)
            .output()
            .expect("hdiutil verify");
        assert!(
            verify_out.status.success(),
            "hdiutil verify failed: stdout={} stderr={}",
            String::from_utf8_lossy(&verify_out.stdout),
            String::from_utf8_lossy(&verify_out.stderr)
        );

        let info_out = Command::new("hdiutil")
            .args(["imageinfo", "-plist"])
            .arg(dmg_path)
            .output()
            .expect("hdiutil imageinfo");
        if info_out.status.success() {
            let info_plist = plist::Value::from_reader(std::io::Cursor::new(&info_out.stdout))
                .expect("parse imageinfo plist");
            assert_eq!(
                info_plist
                    .as_dictionary()
                    .and_then(|d| d.get("Format"))
                    .and_then(plist::Value::as_string),
                Some("UDZO")
            );
        } else if is_hdiutil_sandbox_device_unavailable(&info_out.stdout, &info_out.stderr) {
            let archive = udif::DmgArchive::open(dmg_path).expect("udif opens signed DMG");
            assert_eq!(archive.partitions().len(), 1);
            assert_eq!(archive.partitions()[0].name, "Apple_HFS");
        } else {
            panic!(
                "hdiutil imageinfo failed: {}",
                String::from_utf8_lossy(&info_out.stderr)
            );
        }

        let mount_point = tmp.path().join("mnt-native");
        let mounted = MountedDmg::attach(dmg_path, mount_point.clone());
        assert_eq!(
            fs::read_link(mounted.path().join("Applications")).expect("Applications symlink"),
            Path::new("/Applications")
        );
        let mounted_app = mounted.path().join("Draki Spark.app");
        assert!(mounted_app.is_dir());
        assert!(
            mounted.path().join(".VolumeIcon.icns").is_file(),
            "mounted native DMG must stage volume root .VolumeIcon.icns"
        );
        let root_ds_path = mounted.path().join(".DS_Store");
        let root_ds_bytes =
            fs::read(&root_ds_path).expect("mounted native DMG must stage volume root .DS_Store");
        assert_eq!(
            &root_ds_bytes[..8],
            b"\x00\x00\x00\x01Bud1",
            "volume root .DS_Store must be a valid Bud1 Finder window layout"
        );
        let mut mounted_junk = Vec::new();
        collect_junk_files(mounted.path(), &mut mounted_junk);
        assert_eq!(
            mounted_junk,
            vec![root_ds_path],
            "mounted native DMG must contain only the intentional root .DS_Store and zero ._* or nested .app junk: {mounted_junk:?}"
        );
        assert_codesign_verify_strict(&mounted_app);
        let mounted_rg = mounted_app.join("Contents/Resources/bin/rg");
        assert_eq!(
            Command::new(&mounted_rg)
                .status()
                .expect("execute mounted rg")
                .code(),
            Some(42)
        );
        mounted.detach();
        assert!(
            !mount_point.join("Draki Spark.app").exists(),
            "DMG volume must be cleanly detached"
        );

        // Verify update-manifest.json and .blockmap reflect POST-SIGNING .dmg and .app bytes.
        let unsigned_out = tmp.path().join("out-unsigned");
        let unsigned_output = bundle_project(&BundleOptions {
            out_dir: unsigned_out,
            no_sign: true,
            ..signed_options.clone()
        })
        .expect("unsigned comparison bundle");
        let unsigned_dmg_bytes = fs::read(&unsigned_output.artifacts[1].path).unwrap();
        let signed_dmg_bytes = fs::read(dmg_path).unwrap();
        assert_ne!(
            signed_dmg_bytes, unsigned_dmg_bytes,
            "codesigning .dmg must alter the final .dmg bytes"
        );

        let manifest_path = output.updater_manifest.expect("update-manifest.json");
        let manifest: UpdateManifest =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        let dmg_entry = manifest
            .artifacts
            .iter()
            .find(|a| a.format == BundleFormat::Dmg)
            .expect("dmg entry");
        let expected_signed_sha = sha256_bytes(&signed_dmg_bytes);
        assert_eq!(dmg_entry.sha256, expected_signed_sha);
        assert_eq!(dmg_entry.size, signed_dmg_bytes.len() as u64);
        assert_ne!(dmg_entry.sha256, sha256_bytes(&unsigned_dmg_bytes));

        let platform_entry = manifest
            .platforms
            .get(draki_bundler::host_target_triple())
            .expect("host platform release entry");
        assert_eq!(platform_entry.sha256, expected_signed_sha);
        assert_eq!(platform_entry.size, signed_dmg_bytes.len() as u64);

        let bm_path = signed_out.join(dmg_entry.blockmap_file.as_deref().unwrap());
        let bm = BlockMap::from_bytes(&fs::read(&bm_path).unwrap()).expect("decode blockmap");
        assert_eq!(bm.total_size(), signed_dmg_bytes.len() as u64);

        let app_entry = manifest
            .artifacts
            .iter()
            .find(|a| a.format == BundleFormat::App)
            .expect("app entry");
        let (post_sign_app_sha, post_sign_app_size) =
            draki_bundler::updater::sha256_directory(app_path).unwrap();
        assert_eq!(app_entry.sha256, post_sign_app_sha);
        assert_eq!(app_entry.size, post_sign_app_size);
    }

    #[test]
    fn macos_pure_rust_fallback_dmg_passes_hdiutil_verify_and_attach_without_error_192() {
        let tmp = TempDir::new().expect("temp dir");
        let fixture = setup_real_macho_spark_project(tmp.path());

        // 1. Build a signed `.app` bundle natively first.
        let app_out = tmp.path().join("out-app");
        let base_options = BundleOptions {
            project_dir: fixture.project_dir,
            binary_path: fixture.main_bin,
            binary_name: "draki-spark".to_string(),
            out_dir: app_out,
            target_triple: draki_bundler::host_target_triple().to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App],
            config: fixture.config,
            plugin_metadata: fixture.plugin_metadata,
            no_sign: false,
            signing_private_key: None,
            flat_asset_urls: None,
            emit_updater_manifest: false,
            tool_search_paths: None,
        };
        let app_res = bundle_project(&base_options).expect("build signed .app");
        let signed_app = &app_res.artifacts[0].path;

        // 2. Package the signed `.app` through `dmg::build_dmg_bundle` with `tool_search_paths: Some(vec![])`
        //    (exercising automatic pure-Rust fallback dispatch + custom volume icon HFS+ catalog flags)
        //    and verify macOS `hdiutil verify` + `hdiutil attach` succeed without `Error -192`.
        let icns_bytes = fs::read(signed_app.join("Contents/Resources/AppIcon.icns"))
            .expect("read generated AppIcon.icns");
        let fallback_options = BundleOptions {
            out_dir: tmp.path().join("out-pure-rust-dmg"),
            tool_search_paths: Some(Vec::new()),
            ..base_options
        };
        let pure_dmg = draki_bundler::macos::dmg::build_dmg_bundle(
            &fallback_options,
            signed_app,
            Some(&icns_bytes),
        )
        .expect("build_dmg_bundle must fall back to pure-Rust DMG when hdiutil is absent");

        let verify_out = Command::new("hdiutil")
            .arg("verify")
            .arg(&pure_dmg)
            .output()
            .expect("hdiutil verify pure-Rust DMG");
        assert!(
            verify_out.status.success(),
            "pure-Rust fallback DMG must pass hdiutil verify without Error -192: stdout={} stderr={}",
            String::from_utf8_lossy(&verify_out.stdout),
            String::from_utf8_lossy(&verify_out.stderr)
        );

        let mount_point = tmp.path().join("mnt-pure-rust");
        let mounted = MountedDmg::attach(&pure_dmg, mount_point.clone());
        assert_eq!(
            fs::read_link(mounted.path().join("Applications")).expect("Applications symlink"),
            Path::new("/Applications")
        );
        assert!(mounted.path().join(".DS_Store").is_file());
        assert!(mounted.path().join(".VolumeIcon.icns").is_file());
        let mounted_app = mounted.path().join("Draki Spark.app");
        assert_codesign_verify_strict(&mounted_app);
        mounted.detach();
    }

    #[test]
    fn macos_pack_app_tarball_excludes_apple_double_and_preserves_valid_codesign_seal() {
        let tmp = TempDir::new().expect("temp dir");
        let fixture = setup_real_macho_spark_project(tmp.path());

        let out_dir = tmp.path().join("out");
        let output = bundle_project(&BundleOptions {
            project_dir: fixture.project_dir,
            binary_path: fixture.main_bin,
            binary_name: "draki-spark".to_string(),
            out_dir: out_dir.clone(),
            target_triple: draki_bundler::host_target_triple().to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App],
            config: fixture.config,
            plugin_metadata: fixture.plugin_metadata,
            no_sign: false,
            signing_private_key: None,
            flat_asset_urls: None,
            emit_updater_manifest: false,
            tool_search_paths: None,
        })
        .expect("bundle signed .app");
        let app_dir = &output.artifacts[0].path;
        let (clean_sha, clean_size) = draki_bundler::updater::sha256_directory(app_dir).unwrap();

        // Simulate Finder / AppleDouble pollution dropped into the .app directory after signing.
        fs::write(app_dir.join(".DS_Store"), b"post-sign-ds-store").unwrap();
        fs::write(
            app_dir.join("Contents/._Info.plist"),
            b"post-sign-apple-double",
        )
        .unwrap();

        // sha256_directory must also ignore .DS_Store / ._* junk deterministically.
        assert_eq!(
            draki_bundler::updater::sha256_directory(app_dir).unwrap(),
            (clean_sha, clean_size)
        );

        let tar_a = tmp.path().join("DrakiSpark-a.app.tar.gz");
        let tar_b = tmp.path().join("DrakiSpark-b.app.tar.gz");
        draki_bundler::pack_app_tarball(app_dir, &tar_a).expect("pack_app_tarball a");
        draki_bundler::pack_app_tarball(app_dir, &tar_b).expect("pack_app_tarball b");

        let bytes_a = fs::read(&tar_a).unwrap();
        let bytes_b = fs::read(&tar_b).unwrap();
        assert_eq!(bytes_a, bytes_b, ".app.tar.gz must be deterministic");
        assert_eq!(&bytes_a[4..8], &[0, 0, 0, 0], "gzip MTIME must be 0");

        let mut saw_fw_symlink = false;
        let mut archive = tar::Archive::new(GzDecoder::new(std::io::Cursor::new(&bytes_a)));
        for entry in archive.entries().unwrap() {
            let entry = entry.unwrap();
            let path = entry.path().unwrap().to_string_lossy().replace('\\', "/");
            let file_name = Path::new(&path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            assert_ne!(file_name, ".DS_Store", "tarball leaked .DS_Store: {path}");
            assert!(
                !file_name.starts_with("._"),
                "tarball leaked AppleDouble sidecar: {path}"
            );
            if path.ends_with("Contents/Frameworks/Demo.framework/Versions/Current") {
                assert_eq!(entry.header().entry_type(), tar::EntryType::Symlink);
                saw_fw_symlink = true;
            }
        }
        assert!(
            saw_fw_symlink,
            "framework Versions/Current symlink must be preserved as a symlink entry"
        );

        // Extract with system `/usr/bin/tar` and prove the extracted `.app` still passes strict codesign!
        let extract_dir = tmp.path().join("extracted");
        fs::create_dir_all(&extract_dir).unwrap();
        let untar = Command::new("tar")
            .arg("-xzf")
            .arg(&tar_a)
            .arg("-C")
            .arg(&extract_dir)
            .output()
            .expect("extract .app.tar.gz");
        assert!(untar.status.success());
        assert_codesign_verify_strict(&extract_dir.join("Draki Spark.app"));
    }

    #[test]
    fn macos_developer_id_signing_passes_hardened_runtime_timestamp_and_retries_busy_hdiutil() {
        let tmp = TempDir::new().expect("temp dir");
        let fixture = setup_real_macho_spark_project(tmp.path());
        let mock_tools = tmp.path().join("mock-tools");
        fs::create_dir_all(&mock_tools).unwrap();

        let codesign_log = tmp.path().join("codesign.log");
        let hdiutil_attempts = tmp.path().join("hdiutil.attempts");

        let mock_codesign = mock_tools.join("codesign");
        fs::write(
            &mock_codesign,
            format!(
                "#!/bin/sh\nprintf '%s|' \"$@\" >> '{}'\nprintf '\\n' >> '{}'\nexit 0\n",
                codesign_log.display(),
                codesign_log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&mock_codesign, fs::Permissions::from_mode(0o755)).unwrap();

        // Mock hdiutil fails attempt 1 with transient "Resource busy", then validates staged
        // `-srcfolder` contents (exercising the non-`ditto` fallback) and succeeds on attempt 2.
        let mock_hdiutil = mock_tools.join("hdiutil");
        fs::write(
            &mock_hdiutil,
            format!(
                "#!/bin/sh\n\
                 set -eu\n\
                 count_file='{}'\n\
                 n=0\n\
                 if [ -f \"$count_file\" ]; then n=$(cat \"$count_file\"); fi\n\
                 n=$((n + 1))\n\
                 printf '%s' \"$n\" > \"$count_file\"\n\
                 if [ \"$n\" -eq 1 ]; then\n\
                   echo 'hdiutil: create failed - Resource busy' >&2\n\
                   exit 1\n\
                 fi\n\
                 srcfolder=''\n\
                 last=''\n\
                 while [ \"$#\" -gt 0 ]; do\n\
                   if [ \"$1\" = '-srcfolder' ]; then\n\
                     srcfolder=\"$2\"\n\
                     shift 2\n\
                   else\n\
                     last=\"$1\"\n\
                     shift\n\
                   fi\n\
                 done\n\
                 [ -f \"$srcfolder/Draki Spark.app/Contents/MacOS/draki-spark\" ]\n\
                 [ -L \"$srcfolder/Applications\" ]\n\
                 [ \"$(readlink \"$srcfolder/Applications\")\" = '/Applications' ]\n\
                 [ -f \"$srcfolder/.DS_Store\" ]\n\
                 [ -f \"$srcfolder/.VolumeIcon.icns\" ]\n\
                 [ -z \"$(find \"$srcfolder\" -name '._*' -print -quit)\" ]\n\
                 [ -z \"$(find \"$srcfolder/Draki Spark.app\" \\( -name '.DS_Store' -o -name '._*' \\) -print -quit)\" ]\n\
                 printf 'UDZO-MOCK-DMG' > \"$last\"\n\
                 exit 0\n",
                hdiutil_attempts.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&mock_hdiutil, fs::Permissions::from_mode(0o755)).unwrap();

        let mut dev_cfg = fixture.config.clone();
        dev_cfg.macos.signing_identity =
            Some("Developer ID Application: Example Labs (TEAM999)".to_string());

        let out_dir = tmp.path().join("out-dev-id");
        let output = bundle_project(&BundleOptions {
            project_dir: fixture.project_dir.clone(),
            binary_path: fixture.main_bin.clone(),
            binary_name: "draki-spark".to_string(),
            out_dir: out_dir.clone(),
            target_triple: draki_bundler::host_target_triple().to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App, BundleFormat::Dmg],
            config: dev_cfg.clone(),
            plugin_metadata: fixture.plugin_metadata.clone(),
            no_sign: false,
            signing_private_key: None,
            flat_asset_urls: None,
            emit_updater_manifest: false,
            tool_search_paths: Some(vec![mock_tools.clone()]),
        })
        .expect("Developer ID mock signing + hdiutil retry must succeed");
        assert_eq!(output.artifacts.len(), 2);
        assert_eq!(
            fs::read_to_string(&hdiutil_attempts).unwrap(),
            "2",
            "hdiutil must retry transient Resource busy and succeed on attempt 2"
        );

        let calls: Vec<Vec<String>> = fs::read_to_string(&codesign_log)
            .unwrap()
            .lines()
            .map(|line| {
                line.trim_end_matches('|')
                    .split('|')
                    .map(ToString::to_string)
                    .collect()
            })
            .collect();
        assert_eq!(
            calls.len(),
            7,
            "expected 5 nested items + outer .app + .dmg: {calls:?}"
        );

        let find_call = |suffix: &str| -> usize {
            calls
                .iter()
                .position(|args| args.last().is_some_and(|t| t.ends_with(suffix)))
                .unwrap_or_else(|| panic!("missing codesign call ending with {suffix}: {calls:?}"))
        };
        assert!(
            !calls.iter().any(|args| args
                .last()
                .is_some_and(|t| t.ends_with("Contents/MacOS/draki-spark"))),
            "main executable must be signed once via outer .app, not in nested pre-pass: {calls:?}"
        );
        assert!(
            find_call("Demo.framework/Versions/A/Demo")
                < find_call("Contents/Frameworks/Demo.framework")
        );
        assert!(find_call("Preview.bundle/Contents/MacOS/Preview") < find_call("Preview.bundle"));
        assert!(find_call("Contents/Resources/bin/rg") < find_call("Draki Spark.app"));
        assert!(find_call("Contents/Frameworks/Demo.framework") < find_call("Draki Spark.app"));
        assert!(find_call("Preview.bundle") < find_call("Draki Spark.app"));

        for args in &calls[..calls.len() - 1] {
            assert_eq!(
                &args[..6],
                &[
                    "--force",
                    "--sign",
                    "Developer ID Application: Example Labs (TEAM999)",
                    "--options",
                    "runtime",
                    "--timestamp",
                ],
                "all code/bundle Developer ID calls must preserve identity arg and `--options runtime --timestamp`: {args:?}"
            );
        }
        let app_call = &calls[calls.len() - 2];
        assert!(
            app_call.last().unwrap().ends_with("Draki Spark.app")
                && app_call.iter().any(|a| a == "--entitlements"),
            "outer .app must be signed after nested items with --entitlements: {app_call:?}"
        );
        for nested_call in &calls[..calls.len() - 2] {
            assert!(
                !nested_call.iter().any(|a| a == "--entitlements"),
                "nested items must not receive outer --entitlements: {nested_call:?}"
            );
        }
        let dmg_call = calls.last().unwrap();
        assert!(
            dmg_call.last().unwrap().ends_with(".dmg")
                && dmg_call.iter().any(|a| a == "--timestamp")
                && !dmg_call.iter().any(|a| a == "--options")
                && !dmg_call.iter().any(|a| a == "runtime")
                && !dmg_call.iter().any(|a| a == "--entitlements"),
            "final .dmg call must sign with --timestamp and without hardened runtime or entitlements: {dmg_call:?}"
        );

        // Permanent hdiutil error must fail immediately on attempt 1 without retrying.
        let perm_attempts = tmp.path().join("hdiutil-perm.attempts");
        fs::write(
            &mock_hdiutil,
            format!(
                "#!/bin/sh\n\
                 count_file='{}'\n\
                 n=0\n\
                 if [ -f \"$count_file\" ]; then n=$(cat \"$count_file\"); fi\n\
                 n=$((n + 1))\n\
                 printf '%s' \"$n\" > \"$count_file\"\n\
                 echo 'hdiutil: create failed - Invalid argument' >&2\n\
                 exit 1\n",
                perm_attempts.display()
            ),
        )
        .unwrap();
        let err = bundle_project(&BundleOptions {
            project_dir: fixture.project_dir,
            binary_path: fixture.main_bin,
            binary_name: "draki-spark".to_string(),
            out_dir: tmp.path().join("out-perm-fail"),
            target_triple: draki_bundler::host_target_triple().to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::Dmg],
            config: dev_cfg,
            plugin_metadata: fixture.plugin_metadata,
            no_sign: false,
            signing_private_key: None,
            flat_asset_urls: None,
            emit_updater_manifest: false,
            tool_search_paths: Some(vec![mock_tools]),
        })
        .expect_err("permanent hdiutil failure must error");
        assert!(matches!(
            err,
            BundlerError::CommandFailed { ref stderr, .. } if stderr.contains("Invalid argument")
        ));
        assert_eq!(
            fs::read_to_string(&perm_attempts).unwrap(),
            "1",
            "non-transient hdiutil errors must not retry"
        );
    }
}
