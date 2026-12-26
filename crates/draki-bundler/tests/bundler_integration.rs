use std::fs;
use std::io::Read;
use std::path::Path;

use aws_lc_rs::digest;
use draki_bundler::macos::ds_store::{DmgWindowLayout, generate_ds_store};
use draki_bundler::windows::{generate_nsis_script, generate_wix_manifest};
use draki_bundler::{
    BuildRunner, BundleConfig, BundleOptions, BundlePlanRequest, BundlerError, FileAssociation,
    LinuxBundleConfig, MacosBundleConfig, UpdateManifest, UpdaterBundleConfig, WasmBundleConfig,
    WindowsBundleConfig, bundle_project, plan_build_command, plan_bundle, resolve_runner,
    resolve_target_triple, sha256_bytes,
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
        resources: Vec::new(),
        url_schemes: vec!["drakisample".to_string()],
        file_associations: vec![FileAssociation {
            ext: vec!["drk".to_string(), ".md".to_string()],
            name: Some("Draki Document".to_string()),
            description: Some("Draki project document".to_string()),
            mime_type: Some("application/x-draki-doc".to_string()),
            role: Some("Editor".to_string()),
        }],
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
            public_dir: None,
            optimize: false,
        },
        updater: UpdaterBundleConfig {
            enabled: false,
            endpoints: vec!["https://updates.draki.dev/{{target}}/latest.json".to_string()],
            channel: Some("stable".to_string()),
            pubkey: None,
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
    let xwin_spec = plan_build_command(
        Path::new("/work/target"),
        "my-app",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
        TargetPlatform::Windows,
        BuildRunner::Auto,
        true,
    );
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

    let wasm_spec = plan_build_command(
        Path::new("/work/target"),
        "my-app",
        "aarch64-apple-darwin",
        "wasm32-unknown-unknown",
        TargetPlatform::Wasm,
        BuildRunner::Auto,
        true,
    );
    assert_eq!(wasm_spec.program, "cargo");
    assert_eq!(
        wasm_spec.args,
        vec!["build", "--release", "--target", "wasm32-unknown-unknown"]
    );
    assert_eq!(
        wasm_spec.expected_binary_path,
        Path::new("/work/target/wasm32-unknown-unknown/release/my_app.wasm")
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

    let options = BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: bin_path,
        binary_name: "draki-sample".to_string(),
        out_dir: out_dir.clone(),
        target_triple: "aarch64-apple-darwin".to_string(),
        target_platform: TargetPlatform::Macos,
        formats: vec![BundleFormat::App, BundleFormat::Dmg],
        config: sample_bundle_config(),
        plugin_metadata: sample_plugin_metadata(),
        no_sign: true,
        emit_updater_manifest: true,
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
        assert_eq!(mode & 0o777, 0o755, "executable must have 0o755 permissions");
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

    let plist_val = plist::Value::from_file(app_path.join("Contents/Info.plist"))
        .expect("parse Info.plist");
    let dict = plist_val.as_dictionary().expect("Info.plist root dict");
    assert_eq!(
        dict.get("CFBundleIdentifier").and_then(plist::Value::as_string),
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

    // 3. Verify `update-manifest.json` SHA-256 digest via `aws-lc-rs`.
    let manifest_path = output
        .updater_manifest
        .as_ref()
        .expect("updater manifest should be emitted");
    let manifest: UpdateManifest =
        serde_json::from_str(&fs::read_to_string(manifest_path).unwrap())
            .expect("parse update-manifest.json");
    assert_eq!(manifest.version, "1.4.2");
    assert_eq!(manifest.artifacts.len(), 2);

    let dmg_entry = manifest
        .artifacts
        .iter()
        .find(|a| a.format == BundleFormat::Dmg)
        .expect("dmg entry in update-manifest.json");
    assert_eq!(dmg_entry.size, dmg_bytes.len() as u64);
    let expected_sha = sha256_bytes(&dmg_bytes);
    assert_eq!(dmg_entry.sha256, expected_sha);
    assert_eq!(dmg_entry.sha256.len(), 64);

    // Cross-check directly against raw `aws_lc_rs::digest::SHA256`.
    let direct = digest::digest(&digest::SHA256, &dmg_bytes);
    let direct_hex: String = direct
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(dmg_entry.sha256, direct_hex);
}

#[test]
fn ds_store_encodes_buddy_header_dsdb_toc_and_five_sorted_records() {
    let layout = DmgWindowLayout::standard("Example.app", 640, 420, 128);
    let bytes = generate_ds_store(&layout).expect("generate .DS_Store");

    assert_eq!(bytes.len(), 4 + 0x2000);
    assert_eq!(&bytes[0..4], &1u32.to_be_bytes());
    assert_eq!(&bytes[4..8], b"Bud1");

    // DSDB superblock at allocator offset 0x0020 (file offset 0x0024).
    let dsdb = &bytes[4 + 0x0020..4 + 0x0034];
    let root_node_id = u32::from_be_bytes(dsdb[0..4].try_into().unwrap());
    let record_count = u32::from_be_bytes(dsdb[8..12].try_into().unwrap());
    let page_size = u32::from_be_bytes(dsdb[16..20].try_into().unwrap());
    assert_eq!(root_node_id, 2);
    assert_eq!(record_count, 5);
    assert_eq!(page_size, 0x1000);

    // B-tree leaf node at allocator offset 0x1000 (file offset 0x1004).
    let leaf = &bytes[4 + 0x1000..];
    let p_flag = u32::from_be_bytes(leaf[0..4].try_into().unwrap());
    let leaf_records = u32::from_be_bytes(leaf[4..8].try_into().unwrap());
    assert_eq!(p_flag, 0);
    assert_eq!(leaf_records, 5);
}

#[test]
fn linux_deb_rpm_and_appimage_packages_have_valid_binary_structures() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&project_dir).unwrap();

    let bin_path = create_dummy_binary(&project_dir, "draki-sample", b"\x7fELFdummy-linux-bin");

    let options = BundleOptions {
        project_dir,
        binary_path: bin_path,
        binary_name: "draki-sample".to_string(),
        out_dir: out_dir.clone(),
        target_triple: "x86_64-unknown-linux-gnu".to_string(),
        target_platform: TargetPlatform::Linux,
        formats: vec![BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage],
        config: sample_bundle_config(),
        plugin_metadata: sample_plugin_metadata(),
        no_sign: true,
        emit_updater_manifest: false,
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

    let mut control_tar = tar::Archive::new(GzDecoder::new(std::io::Cursor::new(control_tar_bytes)));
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
    let mut desktop_text = String::new();
    for entry in data_tar.entries().unwrap() {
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
        }
    }
    assert!(found_bin, "binary must exist under usr/bin/");
    assert!(found_icon, "256x256 PNG icon must exist in data.tar.gz");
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

    // 3. Verify `.AppDir` layout and AppImage artifact.
    let app_dir = out_dir.join("appimage/Draki Sample.AppDir");
    assert!(app_dir.join("AppRun").is_file());
    assert!(app_dir.join("usr/bin/draki-sample").is_file());
    assert!(app_dir.join("draki-sample.desktop").is_file());
    assert!(app_dir.join("draki-sample.png").is_file());
    assert!(app_dir.join(".DirIcon").is_file());
    assert!(output.artifacts[2].path.is_file());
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
    cfg.resources.push(std::path::PathBuf::from("assets/readme.txt"));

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
        emit_updater_manifest: false,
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

    // Verify NSIS `.nsi` script includes plugin + config URL scheme registry keys & uninstall cleanup.
    let nsi = generate_nsis_script(&options, &out_dir.join("nsis/setup.exe"));
    assert!(nsi.contains(r#"Software\Classes\draki-plugin"#));
    assert!(nsi.contains(r#"Software\Classes\drakisample"#));
    assert!(nsi.contains(r#""URL Protocol" """#));
    assert!(nsi.contains(r#"DeleteRegKey HKCU "Software\Classes\draki-plugin""#));
    assert!(nsi.contains(r#"Software\Classes\.drk"#));

    // Verify WiX `.wxs` manifest includes package attributes and URL protocol keys.
    let wxs = generate_wix_manifest(&options);
    assert!(wxs.contains("<Package Name=\"Draki Sample\""));
    assert!(wxs.contains("Version=\"1.4.2\""));
    assert!(wxs.contains(r#"Key="Software\Classes\draki-plugin""#));
}

#[test]
fn wasm_bundle_emits_html_pwa_manifest_icons_wasm_and_static_assets() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let public_dir = project_dir.join("public");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&public_dir).unwrap();
    fs::write(public_dir.join("robots.txt"), b"User-agent: *\nAllow: /\n").unwrap();

    // Minimal valid WebAssembly module header (`\0asm` version 1).
    let wasm_payload = b"\0asm\x01\x00\x00\x00";
    let wasm_bin = create_dummy_binary(&project_dir, "draki_sample.wasm", wasm_payload);

    let mut cfg = sample_bundle_config();
    cfg.wasm.public_dir = Some(std::path::PathBuf::from("public"));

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
        emit_updater_manifest: true,
    };

    let output = bundle_project(&options).expect("WASM bundle should succeed");
    assert_eq!(output.artifacts.len(), 1);
    let wasm_out = &output.artifacts[0].path;
    assert!(wasm_out.join("draki_sample.wasm").is_file());
    assert_eq!(
        fs::read(wasm_out.join("draki_sample.wasm")).unwrap(),
        wasm_payload
    );
    assert!(wasm_out.join("robots.txt").is_file());
    assert_eq!(&fs::read(wasm_out.join("icon-192.png")).unwrap()[..4], b"\x89PNG");
    assert_eq!(&fs::read(wasm_out.join("icon-512.png")).unwrap()[..4], b"\x89PNG");

    let index_html = fs::read_to_string(wasm_out.join("index.html")).unwrap();
    assert!(index_html.contains("<canvas id=\"sample-canvas\"></canvas>"));
    assert!(index_html.contains("<title>Draki Sample Web</title>"));
    assert!(index_html.contains("./manifest.json"));
    assert!(index_html.contains("draki_sample.wasm"));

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
        release: true,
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
        emit_updater_manifest: false,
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
        emit_updater_manifest: false,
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
