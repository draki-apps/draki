use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::thread;

use draki_bundler::{
    BlockMap, BundleConfig, BundleOptions, BundlerError, ChunkerConfig, DownloadPlan,
    FileAssociation, LinuxBundleConfig, PlanOptions, UpdateManifest, UpdaterBundleConfig,
    WasmBundleConfig, bundle_project, pack_app_tarball, sha256_bytes, sha256_file,
};
use draki_runtime::{BundleFormat, PluginBundleMetadata, TargetPlatform};
use flate2::read::GzDecoder;
use fstool::block::MemoryBackend;
use fstool::fs::hfs_plus::HfsPlus;
use fstool::fs::hfs_plus::verify as hfs_verify;
use fstool::fs::verify::VerifyOpts;
use tempfile::TempDir;

fn pseudo_payload(len: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut state = seed;
    let mut step = 0usize;
    while out.len() < len {
        if step.is_multiple_of(4) {
            let marker = format!("DRAKI_CHUNK_ANCHOR_{step:06}_ASSET_STREAM\0");
            out.extend_from_slice(marker.as_bytes());
        } else {
            for _ in 0..96 {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                out.push((state >> 56) as u8);
            }
        }
        step += 1;
    }
    out.truncate(len);
    out
}

fn write_dummy_bin(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).expect("write dummy binary");
    path
}

#[cfg(unix)]
fn install_mock_wasm_bindgen(tools_dir: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(tools_dir).expect("create tools dir");
    let script = tools_dir.join("wasm-bindgen");
    fs::write(
        &script,
        "#!/bin/sh\n\
         out_dir=\"\"\n\
         out_name=\"\"\n\
         input=\"\"\n\
         while [ \"$#\" -gt 0 ]; do\n\
           case \"$1\" in\n\
             --target) shift 2 ;;\n\
             --out-dir) out_dir=\"$2\"; shift 2 ;;\n\
             --out-name) out_name=\"$2\"; shift 2 ;;\n\
             *) input=\"$1\"; shift ;;\n\
           esac\n\
         done\n\
         printf 'export default async function init() {}\\n' > \"$out_dir/$out_name.js\"\n\
         cp \"$input\" \"$out_dir/${out_name}_bg.wasm\"\n",
    )
    .expect("write mock wasm-bindgen");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod wasm-bindgen");
}

#[test]
fn single_pass_blockmap_parity_and_cross_os_differential_reuse() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    // Simulate oversized externalized compile-time assets + static resources (>1.5 MiB total).
    let ext_assets = project_dir.join("generated-assets/media");
    let locales_dir = project_dir.join("locales");
    fs::create_dir_all(&ext_assets).unwrap();
    fs::create_dir_all(&locales_dir).unwrap();

    fs::write(
        ext_assets.join("hero-4k.webp"),
        pseudo_payload(1024 * 1024, 0xA11C_E101),
    )
    .unwrap();
    fs::write(
        ext_assets.join("atlas-ui.bin"),
        pseudo_payload(512 * 1024, 0xB22D_F202),
    )
    .unwrap();
    fs::write(
        locales_dir.join("en.json"),
        br#"{"title":"Draki Hardened","status":"ready"}"#,
    )
    .unwrap();

    let bin_v1 = pseudo_payload(96 * 1024, 0x1111_0001);
    let bin_v2 = pseudo_payload(104 * 1024, 0x2222_0002);
    let unix_v1 = write_dummy_bin(&project_dir, "draki-perf-v1", &bin_v1);
    let unix_v2 = write_dummy_bin(&project_dir, "draki-perf-v2", &bin_v2);
    let win_v1 = write_dummy_bin(&project_dir, "draki-perf-v1.exe", &bin_v1);
    let win_v2 = write_dummy_bin(&project_dir, "draki-perf-v2.exe", &bin_v2);

    let make_cfg = |ver: &str, reversed_with_dups: bool| -> BundleConfig {
        let resources = if reversed_with_dups {
            vec![
                PathBuf::from("locales"),
                PathBuf::from("generated-assets"),
                PathBuf::from("./locales"),
            ]
        } else {
            vec![PathBuf::from("generated-assets"), PathBuf::from("locales")]
        };
        BundleConfig {
            identifier: Some("dev.draki.perf".to_string()),
            product_name: Some("Draki Perf".to_string()),
            version: Some(ver.to_string()),
            resources,
            updater: UpdaterBundleConfig {
                enabled: Some(true),
                endpoints: vec!["https://updates.draki.dev/{{target}}/latest.json".to_string()],
                pub_date: Some("2027-01-02T00:00:00Z".to_string()),
                ..UpdaterBundleConfig::default()
            },
            ..BundleConfig::default()
        }
    };

    let verify_manifest_and_load_blockmaps = |manifest_path: &Path,
                                              out_dir: &Path|
     -> Vec<(BundleFormat, PathBuf, BlockMap)> {
        let raw = fs::read_to_string(manifest_path).expect("read update-manifest.json");
        let manifest: UpdateManifest =
            serde_json::from_str(&raw).expect("parse update-manifest.json");
        let mut out = Vec::new();
        for entry in &manifest.artifacts {
            if entry.kind == "directory" {
                assert!(entry.blockmap_file.is_none());
                assert!(entry.blockmap_sha256.is_none());
                continue;
            }
            let artifact_path = out_dir.join(&entry.relative_path);
            let (expected_sha, expected_size) =
                sha256_file(&artifact_path).expect("independent sha256_file");
            assert_eq!(entry.sha256, expected_sha);
            assert_eq!(entry.size, expected_size);

            let bm_rel = entry
                .blockmap_file
                .as_deref()
                .expect("file artifact must emit blockmapFile");
            let bm_path = out_dir.join(bm_rel);
            let bm_bytes = fs::read(&bm_path).expect("read emitted .blockmap");
            assert_eq!(
                entry.blockmap_sha256.as_deref(),
                Some(sha256_bytes(&bm_bytes).as_str())
            );

            // Single-pass Sha256TeeReader blockmap must match standalone BlockMap::generate_from_path.
            let expected_bm_bytes =
                BlockMap::generate_from_path(&artifact_path, ChunkerConfig::default())
                    .expect("standalone BlockMap::generate_from_path")
                    .blockmap
                    .to_gzip_bytes()
                    .expect("encode standalone blockmap gzip");
            assert_eq!(
                bm_bytes, expected_bm_bytes,
                "single-pass .blockmap bytes must be byte-identical to standalone generator for {:?}",
                entry.format
            );

            let parsed_bm = BlockMap::from_bytes(&bm_bytes).expect("parse v2 blockmap");
            assert_eq!(parsed_bm.total_size(), expected_size);
            out.push((entry.format, artifact_path, parsed_bm));
        }
        out
    };

    // 1. macOS (.app.tar.gz + pure-Rust .dmg): determinism with reversed/duplicated resource config + v1->v2 reuse.
    let mac_v1_a_dir = tmp.path().join("mac-v1-a");
    let mac_v1_b_dir = tmp.path().join("mac-v1-b");
    let mac_v2_dir = tmp.path().join("mac-v2");

    let run_mac = |bin: &Path, cfg: BundleConfig, out_dir: &Path| {
        bundle_project(&BundleOptions {
            project_dir: project_dir.clone(),
            binary_path: bin.to_path_buf(),
            binary_name: "draki-perf".to_string(),
            out_dir: out_dir.to_path_buf(),
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App, BundleFormat::AppTarGz, BundleFormat::Dmg],
            config: cfg,
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: true,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        })
        .expect("macOS bundle")
    };

    let mac_v1_a = run_mac(&unix_v1, make_cfg("1.4.2", false), &mac_v1_a_dir);
    let mac_v1_b = run_mac(&unix_v1, make_cfg("1.4.2", true), &mac_v1_b_dir);
    let mac_v2 = run_mac(&unix_v2, make_cfg("1.4.3", false), &mac_v2_dir);

    assert_eq!(
        fs::read(&mac_v1_a.artifacts[1].path).unwrap(),
        fs::read(&mac_v1_b.artifacts[1].path).unwrap(),
        ".app.tar.gz must be byte-identical across reversed and duplicate resource declarations"
    );
    assert_eq!(
        fs::read(&mac_v1_a.artifacts[2].path).unwrap(),
        fs::read(&mac_v1_b.artifacts[2].path).unwrap(),
        "pure-Rust .dmg must be byte-identical across reversed and duplicate resource declarations"
    );

    let mac_bms_v1 = verify_manifest_and_load_blockmaps(
        mac_v1_a.updater_manifest.as_deref().unwrap(),
        &mac_v1_a_dir,
    );
    let mac_bms_v2 = verify_manifest_and_load_blockmaps(
        mac_v2.updater_manifest.as_deref().unwrap(),
        &mac_v2_dir,
    );

    let mac_tar_bm_v1 = &mac_bms_v1
        .iter()
        .find(|(f, _, _)| *f == BundleFormat::AppTarGz)
        .unwrap()
        .2;
    let mac_tar_bm_v2 = &mac_bms_v2
        .iter()
        .find(|(f, _, _)| *f == BundleFormat::AppTarGz)
        .unwrap()
        .2;
    let mac_plan =
        DownloadPlan::build(mac_tar_bm_v1, mac_tar_bm_v2, PlanOptions::default()).unwrap();
    assert!(
        mac_plan.saved_percent() > 80.0,
        "macOS .app.tar.gz binary-only update reuse {:.2}% must exceed 80%",
        mac_plan.saved_percent()
    );

    // 2. Linux (.deb + .rpm + .AppDir.tar.gz): determinism + static-first changing-last reuse across all 3 formats!
    let lin_v1_a_dir = tmp.path().join("lin-v1-a");
    let lin_v1_b_dir = tmp.path().join("lin-v1-b");
    let lin_v2_dir = tmp.path().join("lin-v2");

    let run_linux = |bin: &Path, cfg: BundleConfig, out_dir: &Path| {
        bundle_project(&BundleOptions {
            project_dir: project_dir.clone(),
            binary_path: bin.to_path_buf(),
            binary_name: "draki-perf".to_string(),
            out_dir: out_dir.to_path_buf(),
            target_triple: "x86_64-unknown-linux-gnu".to_string(),
            target_platform: TargetPlatform::Linux,
            formats: vec![BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage],
            config: cfg,
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: true,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        })
        .expect("Linux bundle")
    };

    let lin_v1_a = run_linux(&unix_v1, make_cfg("1.4.2", false), &lin_v1_a_dir);
    let lin_v1_b = run_linux(&unix_v1, make_cfg("1.4.2", true), &lin_v1_b_dir);
    let lin_v2 = run_linux(&unix_v2, make_cfg("1.4.3", false), &lin_v2_dir);

    for idx in 0..3 {
        assert_eq!(
            fs::read(&lin_v1_a.artifacts[idx].path).unwrap(),
            fs::read(&lin_v1_b.artifacts[idx].path).unwrap(),
            "Linux format {:?} must be byte-identical across reversed/duplicate resource declarations",
            lin_v1_a.artifacts[idx].format
        );
    }

    // Verify AppDir.tar.gz places static `/usr/share/**` entries strictly ahead of `/usr/bin/draki-perf`.
    let mut appdir_tar = tar::Archive::new(GzDecoder::new(
        File::open(&lin_v1_a.artifacts[2].path).unwrap(),
    ));
    let appdir_paths: Vec<String> = appdir_tar
        .entries()
        .unwrap()
        .map(|e| {
            e.unwrap()
                .path()
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    let last_share_idx = appdir_paths
        .iter()
        .rposition(|p| p.contains("/usr/share/draki-perf/"))
        .expect("AppDir usr/share entries");
    let appdir_bin_idx = appdir_paths
        .iter()
        .position(|p| p.ends_with("/usr/bin/draki-perf"))
        .expect("AppDir usr/bin binary");
    assert!(
        last_share_idx < appdir_bin_idx,
        "AppDir.tar.gz static resources ({last_share_idx}) must precede main binary ({appdir_bin_idx}): {appdir_paths:?}"
    );

    let lin_bms_v1 = verify_manifest_and_load_blockmaps(
        lin_v1_a.updater_manifest.as_deref().unwrap(),
        &lin_v1_a_dir,
    );
    let lin_bms_v2 = verify_manifest_and_load_blockmaps(
        lin_v2.updater_manifest.as_deref().unwrap(),
        &lin_v2_dir,
    );

    for fmt in [BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage] {
        let bm1 = &lin_bms_v1.iter().find(|(f, _, _)| *f == fmt).unwrap().2;
        let bm2 = &lin_bms_v2.iter().find(|(f, _, _)| *f == fmt).unwrap().2;
        let plan = DownloadPlan::build(bm1, bm2, PlanOptions::default()).unwrap();
        assert!(
            plan.saved_percent() > 75.0,
            "Linux {fmt:?} binary-only update reuse {:.2}% must exceed 75% (reused={}/{})",
            plan.saved_percent(),
            plan.reused_bytes,
            plan.total_size
        );
    }

    // 3. Windows (.zip streaming seek-patched writer): determinism + single-pass blockmap + >80% reuse.
    let win_v1_a_dir = tmp.path().join("win-v1-a");
    let win_v1_b_dir = tmp.path().join("win-v1-b");
    let win_v2_dir = tmp.path().join("win-v2");

    let run_win = |bin: &Path, cfg: BundleConfig, out_dir: &Path| {
        bundle_project(&BundleOptions {
            project_dir: project_dir.clone(),
            binary_path: bin.to_path_buf(),
            binary_name: "draki-perf".to_string(),
            out_dir: out_dir.to_path_buf(),
            target_triple: "x86_64-pc-windows-msvc".to_string(),
            target_platform: TargetPlatform::Windows,
            formats: vec![BundleFormat::PortableZip],
            config: cfg,
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: true,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        })
        .expect("Windows zip bundle")
    };

    let win_v1_a = run_win(&win_v1, make_cfg("1.4.2", false), &win_v1_a_dir);
    let win_v1_b = run_win(&win_v1, make_cfg("1.4.2", true), &win_v1_b_dir);
    let win_v2 = run_win(&win_v2, make_cfg("1.4.3", false), &win_v2_dir);

    assert_eq!(
        fs::read(&win_v1_a.artifacts[0].path).unwrap(),
        fs::read(&win_v1_b.artifacts[0].path).unwrap(),
        "streaming Windows .zip must be byte-identical across reversed/duplicate resource declarations"
    );

    let win_bms_v1 = verify_manifest_and_load_blockmaps(
        win_v1_a.updater_manifest.as_deref().unwrap(),
        &win_v1_a_dir,
    );
    let win_bms_v2 = verify_manifest_and_load_blockmaps(
        win_v2.updater_manifest.as_deref().unwrap(),
        &win_v2_dir,
    );
    let win_plan =
        DownloadPlan::build(&win_bms_v1[0].2, &win_bms_v2[0].2, PlanOptions::default()).unwrap();
    assert!(
        win_plan.saved_percent() > 80.0,
        "Windows .zip binary-only update reuse {:.2}% must exceed 80%",
        win_plan.saved_percent()
    );
}

#[test]
fn rejects_path_traversal_symlink_escapes_and_basename_collisions_everywhere() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let outside_dir = tmp.path().join("outside");
    fs::create_dir_all(project_dir.join("dir_a")).unwrap();
    fs::create_dir_all(project_dir.join("dir_b")).unwrap();
    fs::create_dir_all(&outside_dir).unwrap();

    fs::write(outside_dir.join("secret.txt"), b"top-secret").unwrap();
    fs::write(
        outside_dir.join("outside.entitlements"),
        b"<plist><dict/></plist>",
    )
    .unwrap();
    fs::write(project_dir.join("dir_a/shared.json"), b"{\"a\":1}").unwrap();
    fs::write(project_dir.join("dir_b/shared.json"), b"{\"b\":2}").unwrap();

    let bin = write_dummy_bin(&project_dir, "draki-sec", b"\x7fELFbinary");
    let wasm_bin = write_dummy_bin(&project_dir, "draki_sec.wasm", b"\0asm\x01\x00\x00\x00");

    let base_opts = |platform: TargetPlatform, triple: &str, fmt: BundleFormat| BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: if platform == TargetPlatform::Wasm {
            wasm_bin.clone()
        } else {
            bin.clone()
        },
        binary_name: "draki-sec".to_string(),
        out_dir: tmp.path().join(format!("out-{fmt:?}")),
        target_triple: triple.to_string(),
        target_platform: platform,
        formats: vec![fmt],
        config: BundleConfig::default(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        emit_updater_manifest: false,
        signing_private_key: None,
        flat_asset_urls: None,
        tool_search_paths: Some(Vec::new()),
    };

    let dummy_png = draki_bundler::assets::encode_png_resized(
        &draki_bundler::assets::generate_default_icon_rgba(32),
        32,
    )
    .unwrap();
    let dummy_linux_assets = draki_bundler::linux::LinuxPackageAssets {
        desktop_entry: "[Desktop Entry]\nType=Application\nName=DrakiSec\n",
        icon_256: &dummy_png,
        icon_512: &dummy_png,
    };

    // 1. Traversal (`../`, `..\`), self-root (`.`), and outside-project absolute resource paths fail closed.
    for bad_resource in [
        PathBuf::from("../outside/secret.txt"),
        PathBuf::from(r"..\outside\secret.txt"),
        PathBuf::from("."),
        outside_dir.join("secret.txt"),
    ] {
        let mut mac = base_opts(
            TargetPlatform::Macos,
            "aarch64-apple-darwin",
            BundleFormat::App,
        );
        mac.config.resources = vec![bad_resource.clone()];
        assert!(
            matches!(
                draki_bundler::macos::app::build_app_bundle(&mac, &mac.out_dir),
                Err(BundlerError::InvalidConfig { .. })
            ),
            "macOS build_app_bundle must reject resource {}",
            bad_resource.display()
        );

        let mut deb = base_opts(
            TargetPlatform::Linux,
            "x86_64-unknown-linux-gnu",
            BundleFormat::Deb,
        );
        deb.config.resources = vec![bad_resource.clone()];
        assert!(
            matches!(
                draki_bundler::linux::deb::build_deb_package(&deb, &dummy_linux_assets),
                Err(BundlerError::InvalidConfig { .. })
            ),
            "Linux build_deb_package must reject resource {}",
            bad_resource.display()
        );

        let mut rpm_opts = base_opts(
            TargetPlatform::Linux,
            "x86_64-unknown-linux-gnu",
            BundleFormat::Rpm,
        );
        rpm_opts.config.resources = vec![bad_resource.clone()];
        assert!(
            matches!(
                draki_bundler::linux::rpm_pkg::build_rpm_package(&rpm_opts, &dummy_linux_assets),
                Err(BundlerError::InvalidConfig { .. })
            ),
            "Linux build_rpm_package must reject resource {}",
            bad_resource.display()
        );

        let mut appimg = base_opts(
            TargetPlatform::Linux,
            "x86_64-unknown-linux-gnu",
            BundleFormat::AppImage,
        );
        appimg.config.resources = vec![bad_resource.clone()];
        assert!(
            matches!(
                draki_bundler::linux::appimage::build_appimage(&appimg, &dummy_linux_assets),
                Err(BundlerError::InvalidConfig { .. })
            ),
            "Linux build_appimage must reject resource {}",
            bad_resource.display()
        );

        let mut zip_opts = base_opts(
            TargetPlatform::Windows,
            "x86_64-pc-windows-msvc",
            BundleFormat::PortableZip,
        );
        zip_opts.config.resources = vec![bad_resource.clone()];
        assert!(
            matches!(
                draki_bundler::windows::build_portable_zip(&zip_opts),
                Err(BundlerError::InvalidConfig { .. })
            ),
            "Windows build_portable_zip must reject resource {}",
            bad_resource.display()
        );
        assert!(
            matches!(
                draki_bundler::windows::build_nsis_installer(&zip_opts),
                Err(BundlerError::InvalidConfig { .. })
            ),
            "Windows build_nsis_installer must reject resource {}",
            bad_resource.display()
        );
        assert!(
            matches!(
                draki_bundler::windows::build_msi_installer(&zip_opts),
                Err(BundlerError::InvalidConfig { .. })
            ),
            "Windows build_msi_installer must reject resource {}",
            bad_resource.display()
        );
    }

    // 2. Traversal on `icon`, `macos.frameworks`, `macos.entitlements`, and `wasm.public_dir` fails closed.
    {
        let mut bad_icon = base_opts(
            TargetPlatform::Macos,
            "aarch64-apple-darwin",
            BundleFormat::App,
        );
        bad_icon.config.icon = Some(PathBuf::from("../outside/secret.txt"));
        assert!(matches!(
            bundle_project(&bad_icon),
            Err(BundlerError::InvalidConfig { .. })
        ));

        let mut bad_fw = base_opts(
            TargetPlatform::Macos,
            "aarch64-apple-darwin",
            BundleFormat::App,
        );
        bad_fw.config.macos.frameworks = vec![PathBuf::from("../outside")];
        assert!(matches!(
            draki_bundler::macos::app::build_app_bundle(&bad_fw, &bad_fw.out_dir),
            Err(BundlerError::InvalidConfig { .. })
        ));

        let mut bad_ent = base_opts(
            TargetPlatform::Macos,
            "aarch64-apple-darwin",
            BundleFormat::App,
        );
        bad_ent.config.macos.entitlements = Some(PathBuf::from("../outside/outside.entitlements"));
        assert!(matches!(
            draki_bundler::macos::app::build_app_bundle(&bad_ent, &bad_ent.out_dir),
            Err(BundlerError::InvalidConfig { .. })
        ));

        #[cfg(unix)]
        {
            let mock_tools = tmp.path().join("wasm-tools");
            install_mock_wasm_bindgen(&mock_tools);
            let mut bad_wasm = base_opts(
                TargetPlatform::Wasm,
                "wasm32-unknown-unknown",
                BundleFormat::Wasm,
            );
            bad_wasm.tool_search_paths = Some(vec![mock_tools]);
            bad_wasm.config.wasm.public_dir = Some(PathBuf::from("../outside"));
            assert!(matches!(
                draki_bundler::wasm::bundle_wasm(&bad_wasm),
                Err(BundlerError::InvalidConfig { .. })
            ));
        }
    }

    // 3. Distinct paths colliding on the same top-level bundle basename fail closed instead of overwriting.
    for (platform, triple, fmt) in [
        (
            TargetPlatform::Macos,
            "aarch64-apple-darwin",
            BundleFormat::App,
        ),
        (
            TargetPlatform::Linux,
            "x86_64-unknown-linux-gnu",
            BundleFormat::Deb,
        ),
        (
            TargetPlatform::Linux,
            "x86_64-unknown-linux-gnu",
            BundleFormat::Rpm,
        ),
        (
            TargetPlatform::Windows,
            "x86_64-pc-windows-msvc",
            BundleFormat::PortableZip,
        ),
    ] {
        let mut opts = base_opts(platform, triple, fmt);
        opts.config.resources = vec![
            PathBuf::from("dir_a/shared.json"),
            PathBuf::from("dir_b/shared.json"),
        ];
        let err =
            bundle_project(&opts).expect_err("colliding top-level basenames must fail closed");
        assert!(
            matches!(err, BundlerError::InvalidConfig { ref message } if message.contains("shared.json")),
            "expected basename collision error for {fmt:?}, got {err:?}"
        );
    }

    // 4. Direct builder identity & macOS volumeName injection rejection (`.`, `../`, `:`, >255 UTF-16).
    for bad_name in [
        ".",
        "..",
        "escape/app",
        r"escape\app",
        "bad\0app",
        "bad\napp",
    ] {
        let mut opts = base_opts(
            TargetPlatform::Windows,
            "x86_64-pc-windows-msvc",
            BundleFormat::PortableZip,
        );
        opts.config.product_name = Some(bad_name.to_string());
        assert!(matches!(
            draki_bundler::windows::build_portable_zip(&opts),
            Err(BundlerError::InvalidConfig { .. })
        ));
    }

    for bad_vol in [
        "Bad:Volume".to_string(),
        "Bad/Volume".to_string(),
        "..".to_string(),
        "V".repeat(256),
    ] {
        let mut opts = base_opts(
            TargetPlatform::Macos,
            "aarch64-apple-darwin",
            BundleFormat::Dmg,
        );
        opts.config.macos.volume_name = Some(bad_vol.clone());
        assert!(
            matches!(
                bundle_project(&opts),
                Err(BundlerError::InvalidConfig { .. })
            ),
            "macos.volume_name {bad_vol:?} must be rejected"
        );
    }

    // 5. Symlink escapes (both resource symlinks and symlinks injected inside an `.app` before HFS+ image creation).
    #[cfg(unix)]
    {
        let link_dir = project_dir.join("escaped_links");
        fs::create_dir_all(&link_dir).unwrap();
        std::os::unix::fs::symlink(outside_dir.join("secret.txt"), link_dir.join("leak.txt"))
            .unwrap();

        let mut opts = base_opts(
            TargetPlatform::Linux,
            "x86_64-unknown-linux-gnu",
            BundleFormat::Deb,
        );
        opts.config.resources = vec![PathBuf::from("escaped_links")];
        assert!(matches!(
            bundle_project(&opts),
            Err(BundlerError::InvalidConfig { .. })
        ));

        // Build a valid `.app`, then inject an escaping symlink inside `Contents/Resources/`
        // and verify both `pack_app_tarball` and `build_hfs_image` reject it!
        let clean_mac = base_opts(
            TargetPlatform::Macos,
            "aarch64-apple-darwin",
            BundleFormat::App,
        );
        let built = bundle_project(&clean_mac).expect("clean .app");
        let app_dir = &built.artifacts[0].path;
        std::os::unix::fs::symlink(
            "../../../../outside/secret.txt",
            app_dir.join("Contents/Resources/escape_link"),
        )
        .unwrap();

        assert!(matches!(
            pack_app_tarball(app_dir, &tmp.path().join("bad.app.tar.gz")),
            Err(BundlerError::InvalidConfig { .. })
        ));

        let ds = draki_bundler::macos::ds_store::generate_ds_store(
            &draki_bundler::macos::ds_store::DmgWindowLayout::standard(
                "draki-sec.app",
                660,
                420,
                128,
            ),
        )
        .unwrap();
        let hfs_err = draki_bundler::macos::hfs::build_hfs_image(
            &draki_bundler::macos::hfs::HfsImageRequest {
                volume_name: "Draki Sec",
                app_dir,
                app_entry_name: "draki-sec.app",
                ds_store_bytes: &ds,
                volume_icon_icns: None,
                volume_seed: "seed",
            },
            &tmp.path().join("bad.hfs"),
        )
        .expect_err("HFS+ builder must reject escaping symlinks inside .app");
        assert!(matches!(hfs_err, BundlerError::InvalidConfig { .. }));
    }
}

#[test]
fn special_unicode_metadata_and_prerelease_versions_across_all_formats() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let res_dir = project_dir.join("资源 Café");
    fs::create_dir_all(&res_dir).unwrap();
    fs::write(res_dir.join("说明 & notes.txt"), "星火 Unicode payload\n").unwrap();

    let bin = write_dummy_bin(&project_dir, "spark-bin", b"\x7fELFspark");
    let win_bin = write_dummy_bin(&project_dir, "spark-bin.exe", b"MZspark");

    let special_name = "星火 Café & 'Spark' $100% `Pro`";
    let semver_full = "1.4.2-rc.1+build.7";

    let base_cfg = BundleConfig {
        identifier: Some("dev.draki.spark-unicode".to_string()),
        product_name: Some(special_name.to_string()),
        version: Some(semver_full.to_string()),
        description: Some("Line 1\r\nLine 2 <tag> & \"quote\" $VAR".to_string()),
        publisher: Some("星火 Labs & Co.".to_string()),
        resources: vec![PathBuf::from("资源 Café")],
        url_schemes: vec!["draki+spark.v2".to_string()],
        file_associations: vec![FileAssociation {
            ext: vec![
                ".drk".to_string(),
                "DRK".to_string(),
                "bad\"ext;DeleteRegKey".to_string(),
                "../evil".to_string(),
            ],
            name: Some("星火 Document & <File>".to_string()),
            description: Some("Spark $100% \"Doc\"".to_string()),
            mime_type: Some("application/x-draki+spark".to_string()),
            role: Some("Editor".to_string()),
        }],
        linux: LinuxBundleConfig {
            desktop_categories: vec!["Development;Utility;".to_string(), "  ; ; ".to_string()],
            ..LinuxBundleConfig::default()
        },
        updater: UpdaterBundleConfig {
            enabled: Some(true),
            endpoints: vec!["https://updates.draki.dev/{{target}}/latest.json".to_string()],
            pub_date: Some("2027-01-02T00:00:00Z".to_string()),
            ..UpdaterBundleConfig::default()
        },
        ..BundleConfig::default()
    };

    // 1. macOS (.app + .app.tar.gz + pure-Rust .dmg) with Unicode + special chars + SemVer build metadata.
    let mac_out = tmp.path().join("mac-unicode");
    let mac_res = bundle_project(&BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: bin.clone(),
        binary_name: "spark-bin".to_string(),
        out_dir: mac_out.clone(),
        target_triple: "aarch64-apple-darwin".to_string(),
        target_platform: TargetPlatform::Macos,
        formats: vec![BundleFormat::App, BundleFormat::AppTarGz, BundleFormat::Dmg],
        config: base_cfg.clone(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        emit_updater_manifest: true,
        signing_private_key: None,
        flat_asset_urls: None,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("macOS Unicode bundle");

    let plist_val = plist::Value::from_file(mac_res.artifacts[0].path.join("Contents/Info.plist"))
        .expect("valid XML Info.plist");
    let dict = plist_val.as_dictionary().unwrap();
    assert_eq!(
        dict.get("CFBundleDisplayName")
            .and_then(plist::Value::as_string),
        Some(special_name)
    );
    assert_eq!(
        dict.get("CFBundleShortVersionString")
            .and_then(plist::Value::as_string),
        Some(semver_full)
    );

    let mut dmg = udif::DmgArchive::open(&mac_res.artifacts[2].path).expect("open Unicode DMG");
    let hfs_bytes = dmg.extract_main_partition().expect("extract HFS+");
    let mut mem_dev = MemoryBackend::from_bytes(hfs_bytes);
    let fsck = hfs_verify::verify(&mut mem_dev, &VerifyOpts::default()).expect("HFS+ fsck");
    assert!(fsck.is_clean(), "Unicode HFS+ volume failed fsck: {fsck:?}");
    let hfs = HfsPlus::open(&mut mem_dev).expect("open Unicode HFS+");
    assert_eq!(
        hfs.volume_name(),
        "星火 Cafe\u{301} & 'Spark' $100% `Pro`",
        "HFS+ TN1150 NFD volume name must preserve CJK, accents, and shell/XML punctuation"
    );

    let mac_manifest: UpdateManifest =
        serde_json::from_str(&fs::read_to_string(mac_res.updater_manifest.unwrap()).unwrap())
            .unwrap();
    let mac_url = &mac_manifest.platforms["aarch64-apple-darwin"].url;
    assert!(
        !mac_url.contains(' ') && !mac_url.contains('`') && mac_url.contains("%25"),
        "updater platform URL must percent-encode spaces, `%`, and special chars: {mac_url}"
    );

    // 2. Linux (.deb + .rpm + .AppDir.tar.gz) with SemVer pre-release/build (`1.4.2-rc.1+build.7`) & special binary/product name.
    let lin_out = tmp.path().join("lin-unicode");
    let lin_res = bundle_project(&BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: bin,
        binary_name: "spark$bin%1".to_string(),
        out_dir: lin_out,
        target_triple: "x86_64-unknown-linux-gnu".to_string(),
        target_platform: TargetPlatform::Linux,
        formats: vec![BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage],
        config: base_cfg.clone(),
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        emit_updater_manifest: false,
        signing_private_key: None,
        flat_asset_urls: None,
        tool_search_paths: Some(Vec::new()),
    })
    .expect("Linux Unicode + SemVer pre-release bundle");

    // Verify RPM version normalization (`1.4.2~rc.1^build.7`) and digest integrity.
    let parsed_rpm = rpm::Package::open(&lin_res.artifacts[1].path).expect("open RPM");
    assert_eq!(
        parsed_rpm.metadata.get_version().unwrap(),
        "1.4.2~rc.1^build.7"
    );
    parsed_rpm
        .check_digests()
        .expect("check RPM digests")
        .result()
        .expect("RPM digests valid");

    // Verify `.desktop` Exec escaping (`$`, `%` -> `%%`) and `Categories=Development;Utility;` normalization.
    let deb_bytes = fs::read(&lin_res.artifacts[0].path).unwrap();
    let mut ar_arch = ar::Archive::new(Cursor::new(&deb_bytes));
    let mut desktop_contents = String::new();
    while let Some(entry_res) = ar_arch.next_entry() {
        let mut entry = entry_res.unwrap();
        if entry.header().identifier() == b"data.tar.gz" {
            let mut gz = Vec::new();
            entry.read_to_end(&mut gz).unwrap();
            let mut tar_arch = tar::Archive::new(GzDecoder::new(Cursor::new(gz)));
            for t in tar_arch.entries().unwrap() {
                let mut t = t.unwrap();
                if t.path().unwrap().to_string_lossy().ends_with(".desktop") {
                    t.read_to_string(&mut desktop_contents).unwrap();
                }
            }
        }
    }
    assert!(
        desktop_contents.contains("Exec=\"spark\\$bin%%1\" %U\n"),
        "unexpected .desktop Exec line:\n{desktop_contents}"
    );
    assert!(
        desktop_contents.contains("Categories=Development;Utility;\n"),
        "Categories must normalize duplicate/blank semicolons:\n{desktop_contents}"
    );

    // 3. Windows (.zip + NSIS + WiX) with Windows-safe Unicode name (`星火 Café & 'Spark' $100%`) and `v1.4.2-rc.1+build.7`.
    let win_out = tmp.path().join("win-unicode");
    let mut win_cfg = base_cfg.clone();
    win_cfg.product_name = Some("星火 Café & 'Spark' $100% `Pro`".to_string());
    win_cfg.version = Some("v1.4.2-rc.1+build.7".to_string());
    let win_opts = BundleOptions {
        project_dir: project_dir.clone(),
        binary_path: win_bin,
        binary_name: "spark-bin".to_string(),
        out_dir: win_out.clone(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        target_platform: TargetPlatform::Windows,
        formats: vec![BundleFormat::PortableZip],
        config: win_cfg,
        plugin_metadata: PluginBundleMetadata::default(),
        no_sign: true,
        emit_updater_manifest: false,
        signing_private_key: None,
        flat_asset_urls: None,
        tool_search_paths: Some(Vec::new()),
    };
    let win_res = bundle_project(&win_opts).expect("Windows Unicode zip");
    let mut zip_arch =
        zip::ZipArchive::new(File::open(&win_res.artifacts[0].path).unwrap()).unwrap();
    let mut found_unicode_res = false;
    for idx in 0..zip_arch.len() {
        let mut entry = zip_arch.by_index(idx).unwrap();
        if entry
            .name()
            .unwrap()
            .ends_with("资源 Café/说明 & notes.txt")
        {
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            assert_eq!(text, "星火 Unicode payload\n");
            found_unicode_res = true;
        }
    }
    assert!(
        found_unicode_res,
        "Unicode resource path must round-trip in .zip"
    );

    let nsi = draki_bundler::windows::generate_nsis_script(&win_opts, &win_out.join("setup.exe"));
    assert!(
        !nsi.contains("DeleteRegKey\" \"\"") && !nsi.contains("../evil"),
        "NSIS must filter out malicious/invalid file association extensions:\n{nsi}"
    );
    assert_eq!(
        nsi.matches(r#"WriteRegStr HKCU "Software\Classes\.drk\OpenWithProgids""#)
            .count(),
        1,
        "NSIS must deduplicate case-insensitive extensions (.drk / DRK)"
    );
    assert!(!nsi.contains(r#"Software\Classes\.DRK"#));

    let wxs = draki_bundler::windows::generate_wix_manifest(&win_opts);
    assert!(
        wxs.contains("Version=\"1.4.2\""),
        "WiX MSI version must strip leading `v` and pre-release/build suffixes:\n{wxs}"
    );

    // 4. WASM bundle with Unicode product name & public_dir deterministic copy.
    #[cfg(unix)]
    {
        let mock_tools = tmp.path().join("tools");
        install_mock_wasm_bindgen(&mock_tools);
        let wasm_bin = write_dummy_bin(&project_dir, "spark_web.wasm", b"\0asm\x01\x00\x00\x00");
        let mut wasm_cfg = base_cfg;
        wasm_cfg.wasm = WasmBundleConfig {
            title: Some(special_name.to_string()),
            public_dir: Some(PathBuf::from("资源 Café")),
            optimize: Some(false),
            ..WasmBundleConfig::default()
        };
        let wasm_res = bundle_project(&BundleOptions {
            project_dir,
            binary_path: wasm_bin,
            binary_name: "spark-web".to_string(),
            out_dir: tmp.path().join("wasm-unicode"),
            target_triple: "wasm32-unknown-unknown".to_string(),
            target_platform: TargetPlatform::Wasm,
            formats: vec![BundleFormat::Wasm],
            config: wasm_cfg,
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(vec![mock_tools]),
        })
        .expect("WASM Unicode bundle");
        let wasm_dir = &wasm_res.artifacts[0].path;
        assert!(wasm_dir.join("说明 & notes.txt").is_file());
        let pwa: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(wasm_dir.join("manifest.json")).unwrap())
                .unwrap();
        assert_eq!(pwa["name"], special_name);
    }
}

#[test]
fn long_paths_and_readonly_assets_package_and_rebundle_cleanly() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    // Build a >165-character nested relative path exceeding 100-byte classic USTAR tar field limits.
    let deep_rel = PathBuf::from("assets")
        .join("segment_alpha_0123456789_component_registry")
        .join("segment_beta_0123456789_shader_pipeline_cache")
        .join("segment_gamma_0123456789_internationalization_packs")
        .join("deep_manifest_configuration_payload_v2.json");
    assert!(deep_rel.to_string_lossy().len() > 160);

    let deep_full = project_dir.join(&deep_rel);
    fs::create_dir_all(deep_full.parent().unwrap()).unwrap();
    fs::write(&deep_full, br#"{"deep":true,"schema":2}"#).unwrap();

    let bin = write_dummy_bin(&project_dir, "draki-ro", b"#!/bin/sh\nexit 0\n");
    let win_bin = write_dummy_bin(&project_dir, "draki-ro.exe", b"MZreadonly");

    #[cfg(unix)]
    let set_mode = |p: &Path, mode: u32| {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
    };

    // Make source file, intermediate resource directory, and source binaries read-only (`0o444` / `0o555`).
    #[cfg(unix)]
    {
        set_mode(&deep_full, 0o444);
        set_mode(deep_full.parent().unwrap(), 0o555);
        set_mode(&bin, 0o444);
        set_mode(&win_bin, 0o444);
    }

    let cfg = BundleConfig {
        identifier: Some("dev.draki.readonly".to_string()),
        product_name: Some("Draki ReadOnly".to_string()),
        version: Some("1.0.0".to_string()),
        resources: vec![PathBuf::from("assets")],
        ..BundleConfig::default()
    };

    let shared_mac_out = tmp.path().join("out-mac");
    let shared_lin_out = tmp.path().join("out-lin");
    let shared_win_out = tmp.path().join("out-win");

    // Run twice into the SAME output directories — and between run 1 and run 2, lock staged directories
    // to `0o555` / `0o444` to prove re-bundling cleans up read-only previous outputs without failing!
    for pass in 0..2 {
        let mac_res = bundle_project(&BundleOptions {
            project_dir: project_dir.clone(),
            binary_path: bin.clone(),
            binary_name: "draki-ro".to_string(),
            out_dir: shared_mac_out.clone(),
            target_triple: "aarch64-apple-darwin".to_string(),
            target_platform: TargetPlatform::Macos,
            formats: vec![BundleFormat::App, BundleFormat::AppTarGz, BundleFormat::Dmg],
            config: cfg.clone(),
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        })
        .unwrap_or_else(|e| panic!("macOS long-path + read-only pass {pass} failed: {e}"));

        // Verify `.app.tar.gz` preserves the >160-char path and normalizes modes to 0o755 / 0o644 (never 0o444/0o555!).
        let mut tar_arch = tar::Archive::new(GzDecoder::new(
            File::open(&mac_res.artifacts[1].path).unwrap(),
        ));
        let mut saw_deep_mac = false;
        let mut saw_exec_mac = false;
        for entry in tar_arch.entries().unwrap() {
            let entry = entry.unwrap();
            let path = entry.path().unwrap().to_string_lossy().replace('\\', "/");
            let mode = entry.header().mode().unwrap() & 0o777;
            if entry.header().entry_type().is_dir() {
                assert_eq!(mode, 0o755, "tar dir {path} must be normalized to 0o755");
            }
            if path.ends_with("deep_manifest_configuration_payload_v2.json") {
                assert_eq!(
                    mode, 0o644,
                    "read-only 0o444 source asset must normalize to 0o644"
                );
                saw_deep_mac = true;
            } else if path.ends_with("Contents/MacOS/draki-ro") {
                assert_eq!(
                    mode, 0o755,
                    "read-only 0o444 main binary must normalize to 0o755"
                );
                saw_exec_mac = true;
            }
        }
        assert!(saw_deep_mac && saw_exec_mac);

        let lin_res = bundle_project(&BundleOptions {
            project_dir: project_dir.clone(),
            binary_path: bin.clone(),
            binary_name: "draki-ro".to_string(),
            out_dir: shared_lin_out.clone(),
            target_triple: "x86_64-unknown-linux-gnu".to_string(),
            target_platform: TargetPlatform::Linux,
            formats: vec![BundleFormat::Deb, BundleFormat::Rpm, BundleFormat::AppImage],
            config: cfg.clone(),
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        })
        .unwrap_or_else(|e| panic!("Linux long-path + read-only pass {pass} failed: {e}"));

        // Verify `.deb` data.tar.gz contains the >160-char path with normalized 0o644 mode and 0o755 binary.
        let deb_bytes = fs::read(&lin_res.artifacts[0].path).unwrap();
        let mut ar_arch = ar::Archive::new(Cursor::new(&deb_bytes));
        let mut saw_deep_deb = false;
        while let Some(entry_res) = ar_arch.next_entry() {
            let mut entry = entry_res.unwrap();
            if entry.header().identifier() == b"data.tar.gz" {
                let mut gz = Vec::new();
                entry.read_to_end(&mut gz).unwrap();
                let mut data_tar = tar::Archive::new(GzDecoder::new(Cursor::new(gz)));
                for t in data_tar.entries().unwrap() {
                    let t = t.unwrap();
                    let p = t.path().unwrap().to_string_lossy().replace('\\', "/");
                    if p.ends_with("deep_manifest_configuration_payload_v2.json") {
                        assert_eq!(t.header().mode().unwrap() & 0o777, 0o644);
                        saw_deep_deb = true;
                    } else if p.ends_with("usr/bin/draki-ro") {
                        assert_eq!(t.header().mode().unwrap() & 0o777, 0o755);
                    }
                }
            }
        }
        assert!(
            saw_deep_deb,
            ".deb must preserve >160-char nested resource path"
        );

        let win_res = bundle_project(&BundleOptions {
            project_dir: project_dir.clone(),
            binary_path: win_bin.clone(),
            binary_name: "draki-ro".to_string(),
            out_dir: shared_win_out.clone(),
            target_triple: "x86_64-pc-windows-msvc".to_string(),
            target_platform: TargetPlatform::Windows,
            formats: vec![BundleFormat::PortableZip],
            config: cfg.clone(),
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths: Some(Vec::new()),
        })
        .unwrap_or_else(|e| panic!("Windows long-path + read-only pass {pass} failed: {e}"));

        let mut zip_arch =
            zip::ZipArchive::new(File::open(&win_res.artifacts[0].path).unwrap()).unwrap();
        let expected_zip_entry = format!(
            "Draki ReadOnly/{}",
            deep_rel.to_string_lossy().replace('\\', "/")
        );
        let mut z_entry = zip_arch
            .by_name(&expected_zip_entry)
            .expect("long path inside .zip");
        let mut z_body = Vec::new();
        z_entry.read_to_end(&mut z_body).unwrap();
        assert_eq!(z_body, br#"{"deep":true,"schema":2}"#);

        #[cfg(unix)]
        if pass == 0 {
            // Lock staged `.app` and `.AppDir` trees read-only before pass 1 re-bundles over them!
            let staged_app = &mac_res.artifacts[0].path;
            set_mode(&staged_app.join("Contents/MacOS/draki-ro"), 0o444);
            set_mode(&staged_app.join("Contents/MacOS"), 0o555);
            set_mode(staged_app, 0o555);

            let staged_appdir = shared_lin_out.join("appimage/Draki ReadOnly.AppDir");
            set_mode(&staged_appdir.join("usr/bin/draki-ro"), 0o444);
            set_mode(&staged_appdir.join("usr/bin"), 0o555);
            set_mode(&staged_appdir, 0o555);
        }
    }

    // Restore write permissions on source fixture so TempDir drops cleanly.
    #[cfg(unix)]
    {
        set_mode(deep_full.parent().unwrap(), 0o755);
        set_mode(&deep_full, 0o644);
        set_mode(&bin, 0o755);
        set_mode(&win_bin, 0o755);
    }
}

#[test]
fn icon_validation_rejects_missing_corrupt_and_oversized_icons_and_caches_defaults_thread_safely() {
    let tmp = TempDir::new().expect("temp dir");
    let project_dir = tmp.path().join("project");
    let icons_dir = project_dir.join("icons");
    fs::create_dir_all(icons_dir.join("dir_as_icon.png")).unwrap();

    // 1. Corrupt PNG
    fs::write(icons_dir.join("corrupt.png"), b"\x89PNG\r\n\x1a\ntruncated").unwrap();

    // 2. Corrupt ICOs: truncated header, zero entries, and out-of-bounds ICONDIRENTRY offset+size.
    fs::write(icons_dir.join("short.ico"), [0u8, 0, 1]).unwrap();
    fs::write(icons_dir.join("zero_count.ico"), [0u8, 0, 1, 0, 0, 0]).unwrap();
    let mut oob_ico = vec![0u8; 22];
    oob_ico[2..4].copy_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    oob_ico[4..6].copy_from_slice(&1u16.to_le_bytes()); // count = 1
    oob_ico[6] = 32; // width
    oob_ico[7] = 32; // height
    oob_ico[14..18].copy_from_slice(&4096u32.to_le_bytes()); // bytes_in_res = 4096 (exceeds 22-byte file!)
    oob_ico[18..22].copy_from_slice(&22u32.to_le_bytes()); // image_offset = 22
    fs::write(icons_dir.join("oob.ico"), &oob_ico).unwrap();

    // 3. Corrupt ICNS: bad magic, declared-length mismatch, and empty family (`icns` + 8 bytes).
    fs::write(icons_dir.join("bad_magic.icns"), b"NOPE\x00\x00\x00\x08").unwrap();
    fs::write(icons_dir.join("bad_len.icns"), b"icns\x00\x00\x01\x00extra").unwrap();
    fs::write(icons_dir.join("empty_family.icns"), b"icns\x00\x00\x00\x08").unwrap();

    // 4. Oversized >32 MiB sparse icon file (instant metadata length check without reading 33 MiB).
    let huge_icon = icons_dir.join("huge.png");
    {
        let f = File::create(&huge_icon).unwrap();
        f.set_len(33 * 1024 * 1024).unwrap();
    }

    // 5. Oversized pixel dimensions (>4096px) PNG header (`5000 x 1` RGBA IHDR).
    let mut wide_png = Vec::new();
    wide_png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    wide_png.extend_from_slice(&13u32.to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(b"IHDR");
    ihdr.extend_from_slice(&5000u32.to_be_bytes()); // width = 5000 (> 4096 limit)
    ihdr.extend_from_slice(&1u32.to_be_bytes()); // height = 1
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut crc = flate2::Crc::new();
    crc.update(&ihdr);
    wide_png.extend_from_slice(&ihdr);
    wide_png.extend_from_slice(&crc.sum().to_be_bytes());
    wide_png.extend_from_slice(&0u32.to_be_bytes());
    wide_png.extend_from_slice(b"IEND\xae\x42\x60\x82");
    fs::write(icons_dir.join("too_wide.png"), &wide_png).unwrap();

    // Missing icon -> BundlerError::Io consistently across RGBA, ICO, and ICNS resolvers.
    assert!(matches!(
        draki_bundler::assets::load_or_generate_icon_rgba(
            &project_dir,
            Some(Path::new("icons/missing.png"))
        ),
        Err(BundlerError::Io { .. })
    ));
    assert!(matches!(
        draki_bundler::assets::build_ico_bytes(&project_dir, Some(Path::new("icons/missing.ico"))),
        Err(BundlerError::Io { .. })
    ));
    assert!(matches!(
        draki_bundler::macos::icon::build_icns_bytes(
            &project_dir,
            Some(Path::new("icons/missing.icns"))
        ),
        Err(BundlerError::Io { .. })
    ));

    // Directory-as-icon, oversized >32 MiB file, >4096px dimensions, and corrupt containers all fail closed.
    for bad in [
        "icons/dir_as_icon.png",
        "icons/corrupt.png",
        "icons/huge.png",
        "icons/too_wide.png",
    ] {
        assert!(
            draki_bundler::assets::load_or_generate_icon_rgba(&project_dir, Some(Path::new(bad)))
                .is_err(),
            "load_or_generate_icon_rgba must reject {bad}"
        );
    }
    for bad_ico in [
        "icons/dir_as_icon.png",
        "icons/short.ico",
        "icons/zero_count.ico",
        "icons/oob.ico",
        "icons/huge.png",
    ] {
        assert!(
            draki_bundler::assets::build_ico_bytes(&project_dir, Some(Path::new(bad_ico))).is_err(),
            "build_ico_bytes must reject {bad_ico}"
        );
    }
    for bad_icns in [
        "icons/dir_as_icon.png",
        "icons/bad_magic.icns",
        "icons/bad_len.icns",
        "icons/empty_family.icns",
        "icons/huge.png",
    ] {
        assert!(
            draki_bundler::macos::icon::build_icns_bytes(&project_dir, Some(Path::new(bad_icns)))
                .is_err(),
            "build_icns_bytes must reject {bad_icns}"
        );
    }

    // Multi-threaded poison-free OnceLock default icon caching returns byte-identical outputs concurrently.
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let p = project_dir.clone();
            thread::spawn(move || {
                let rgba = draki_bundler::assets::load_or_generate_icon_rgba(&p, None)
                    .expect("default rgba")
                    .into_raw();
                let ico = draki_bundler::assets::build_ico_bytes(&p, None).expect("default ico");
                let icns =
                    draki_bundler::macos::icon::build_icns_bytes(&p, None).expect("default icns");
                (rgba, ico, icns)
            })
        })
        .collect();

    let mut results = handles.into_iter().map(|h| h.join().unwrap());
    let first = results.next().unwrap();
    for next in results {
        assert_eq!(first.0, next.0);
        assert_eq!(first.1, next.1);
        assert_eq!(first.2, next.2);
    }
}
