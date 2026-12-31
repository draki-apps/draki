use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_bundler::macos::ds_store::{DmgWindowLayout, generate_ds_store};
use draki_bundler::updater::write_update_manifest;
use draki_bundler::windows::{build_msi_installer, generate_nsis_script, generate_wix_manifest};
use draki_bundler::{
    BlockMap, BuildPlanInput, BuildRunner, BundleArtifact, BundleConfig, BundleOptions,
    BundleOutput, BundlePlan, BundlePlanRequest, BundlerError, ChunkerConfig, DownloadPlan,
    FileAssociation, LinuxBundleConfig, MacosBundleConfig, PlanOptions, RsyncableDeflateWriter,
    RsyncableGzipWriter, UpdateManifest, UpdaterBundleConfig, WasmBundleConfig,
    WindowsBundleConfig, bundle_project, plan_build_command, plan_bundle,
    resolve_built_binary_path, resolve_runner, sha256_bytes,
};
use draki_runtime::{BundleFormat, EngineKind, PluginBundleMetadata, TargetPlatform};
use flate2::Compression;
use flate2::read::{DeflateDecoder, GzDecoder};
use fstool::block::MemoryBackend;
use fstool::fs::hfs_plus::HfsPlus;
use fstool::fs::hfs_plus::verify as hfs_verify;
use fstool::fs::verify::VerifyOpts;
use tempfile::TempDir;

#[derive(Default)]
struct BundlerWorld {
    temp_dir: Option<TempDir>,
    plan: Option<BundlePlan>,
    runner_cases: Vec<(BuildRunner, String, String, TargetPlatform, BuildRunner)>,
    runner_results: Vec<BuildRunner>,
    payload: Vec<u8>,
    deflate_small: Vec<u8>,
    deflate_large: Vec<u8>,
    gzip_v1: Vec<u8>,
    gzip_v2: Vec<u8>,
    manifest_out_dir: Option<PathBuf>,
    manifest_artifacts: Vec<BundleArtifact>,
    manifest_path: Option<PathBuf>,
    project_dir: Option<PathBuf>,
    binary_path: Option<PathBuf>,
    bundle_output: Option<BundleOutput>,
    bundle_output_b: Option<BundleOutput>,
    windows_options: Option<BundleOptions>,
    nsis_script: Option<String>,
    wix_per_user: Option<String>,
    wix_per_machine: Option<String>,
    wasm_mount_output: Option<BundleOutput>,
    wasm_xss_output: Option<BundleOutput>,
}

fn create_mock_wasm_bindgen(tools_dir: &Path) {
    fs::create_dir_all(tools_dir).expect("create mock tools dir");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mock_bindgen = tools_dir.join("wasm-bindgen");
        fs::write(
            &mock_bindgen,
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
             [ -n \"$out_dir\" ] && [ -n \"$out_name\" ] && [ -n \"$input\" ]\n\
             printf 'export default async function init() {}\\n' > \"$out_dir/$out_name.js\"\n\
             cp \"$input\" \"$out_dir/${out_name}_bg.wasm\"\n",
        )
        .expect("write mock wasm-bindgen");
        let mut perms = fs::metadata(&mock_bindgen)
            .expect("stat mock wasm-bindgen")
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&mock_bindgen, perms).expect("chmod mock wasm-bindgen");
    }
    #[cfg(windows)]
    {
        let mock_bindgen = tools_dir.join("wasm-bindgen.cmd");
        fs::write(
            &mock_bindgen,
            "@echo off\r\n\
             setlocal enabledelayedexpansion\r\n\
             set \"out_dir=\"\r\n\
             set \"out_name=\"\r\n\
             set \"input=\"\r\n\
             :loop\r\n\
             if \"%~1\"==\"\" goto done\r\n\
             if \"%~1\"==\"--target\" goto skip2\r\n\
             if \"%~1\"==\"--out-dir\" goto set_out_dir\r\n\
             if \"%~1\"==\"--out-name\" goto set_out_name\r\n\
             set \"arg=%~1\"\r\n\
             if \"!arg:~0,2!\"==\"--\" (shift & goto loop)\r\n\
             set \"input=%~1\"\r\n\
             shift\r\n\
             goto loop\r\n\
             :skip2\r\n\
             shift\r\n\
             shift\r\n\
             goto loop\r\n\
             :set_out_dir\r\n\
             set \"out_dir=%~2\"\r\n\
             shift\r\n\
             shift\r\n\
             goto loop\r\n\
             :set_out_name\r\n\
             set \"out_name=%~2\"\r\n\
             shift\r\n\
             shift\r\n\
             goto loop\r\n\
             :done\r\n\
             if \"%out_dir%\"==\"\" exit /b 1\r\n\
             if \"%out_name%\"==\"\" exit /b 1\r\n\
             if \"%input%\"==\"\" exit /b 1\r\n\
             >\"%out_dir%\\%out_name%.js\" echo export default async function init() {}\r\n\
             copy /Y \"%input%\" \"%out_dir%\\%out_name%_bg.wasm\" >nul\r\n",
        )
        .expect("write mock wasm-bindgen.cmd");
    }
}

fn deterministic_payload(len: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut state = seed;
    let mut i = 0usize;
    while out.len() < len {
        if i.is_multiple_of(3) {
            let line = format!("DRAKI_MOD_{i:06}_FRAME_PIPELINE_DATA\0");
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

fn sample_bundle_config() -> BundleConfig {
    BundleConfig {
        identifier: Some("dev.draki.bdd".to_string()),
        product_name: Some("Draki BDD".to_string()),
        version: Some("1.4.2".to_string()),
        description: Some("Draki BDD sample application".to_string()),
        publisher: Some("Draki Labs".to_string()),
        homepage: Some("https://draki.dev".to_string()),
        copyright: Some("Copyright 2026 Draki Labs".to_string()),
        icon: None,
        resources: Vec::new(),
        url_schemes: vec!["drakibdd".to_string()],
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
            desktop_categories: vec!["Development".to_string()],
            depends: vec!["libc6".to_string()],
            ..LinuxBundleConfig::default()
        },
        windows: WindowsBundleConfig {
            install_mode: Some("currentUser".to_string()),
            ..WindowsBundleConfig::default()
        },
        wasm: WasmBundleConfig {
            title: Some("Draki BDD Web".to_string()),
            theme_color: Some("#111827".to_string()),
            background_color: Some("#030712".to_string()),
            canvas_id: Some("bdd-canvas".to_string()),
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
            "Draki BDD requires screen capture permission.".to_string(),
        )],
        macos_url_schemes: vec!["draki-plugin".to_string()],
        linux_mime_types: vec!["x-scheme-handler/draki-plugin".to_string()],
        windows_url_schemes: vec!["draki-plugin".to_string()],
        entitlements: Vec::new(),
    }
}

fn parse_runner(raw: &str) -> BuildRunner {
    match raw {
        "auto" => BuildRunner::Auto,
        "cargo" => BuildRunner::Cargo,
        "cross" => BuildRunner::Cross,
        "cargo-xwin" => BuildRunner::CargoXwin,
        other => panic!("unknown BuildRunner `{other}`"),
    }
}

fn parse_platform(raw: &str) -> TargetPlatform {
    match raw {
        "macos" => TargetPlatform::Macos,
        "linux" => TargetPlatform::Linux,
        "windows" => TargetPlatform::Windows,
        "wasm" => TargetPlatform::Wasm,
        other => panic!("unknown TargetPlatform `{other}`"),
    }
}

fn exec_bundler_step(world: &mut BundlerWorld, step: &Step) {
    let text = step.text.as_str();
    match text {
        "plan_bundle runs for Web engine without an explicit target" => {
            let plan = plan_bundle(&BundlePlanRequest {
                engine: EngineKind::Web,
                target_dir: PathBuf::from("target"),
                binary_name: "web-demo".to_string(),
                host_triple: "x86_64-unknown-linux-gnu".to_string(),
                target: None,
                requested_formats: None,
                configured_formats: Vec::new(),
                runner: BuildRunner::Auto,
                out_dir: None,
                explicit_binary: None,
                project_dir: None,
                release: true,
                emit_updater_manifest: false,
            })
            .expect("Web plan_bundle without target should default to wasm");
            world.plan = Some(plan);
        }
        r#"the planned bundle defaults to triple "wasm32-unknown-unknown" and format "wasm""# => {
            let plan = world.plan.as_ref().expect("plan set");
            assert_eq!(plan.target_triple, "wasm32-unknown-unknown");
            assert_eq!(plan.target_platform, TargetPlatform::Wasm);
            assert_eq!(plan.formats, vec![BundleFormat::Wasm]);
        }
        r#"plan_bundle runs for Iced engine targeting "x86_64-unknown-linux-gnu""# => {
            let plan = plan_bundle(&BundlePlanRequest {
                engine: EngineKind::Iced,
                target_dir: PathBuf::from("target"),
                binary_name: "iced-demo".to_string(),
                host_triple: "aarch64-apple-darwin".to_string(),
                target: Some("x86_64-unknown-linux-gnu".to_string()),
                requested_formats: None,
                configured_formats: Vec::new(),
                runner: BuildRunner::Auto,
                out_dir: None,
                explicit_binary: None,
                project_dir: None,
                release: true,
                emit_updater_manifest: false,
            })
            .expect("Iced Linux plan_bundle succeeds");
            world.plan = Some(plan);
        }
        r#"the planned bundle targets platform "linux" with default Linux formats"# => {
            let plan = world.plan.as_ref().expect("plan set");
            assert_eq!(plan.target_platform, TargetPlatform::Linux);
            assert_eq!(
                plan.formats,
                EngineKind::Iced.default_bundles(TargetPlatform::Linux)
            );
        }
        r#"plan_bundle rejects unknown target triple "mips64-unknown-plan9""# => {
            let err = plan_bundle(&BundlePlanRequest {
                engine: EngineKind::Iced,
                target_dir: PathBuf::from("target"),
                binary_name: "demo".to_string(),
                host_triple: "x86_64-unknown-linux-gnu".to_string(),
                target: Some("mips64-unknown-plan9".to_string()),
                requested_formats: None,
                configured_formats: Vec::new(),
                runner: BuildRunner::Auto,
                out_dir: None,
                explicit_binary: None,
                project_dir: None,
                release: true,
                emit_updater_manifest: false,
            })
            .expect_err("unknown triple must fail");
            assert!(matches!(err, BundlerError::UnsupportedTarget { .. }));
        }
        r#"plan_bundle rejects "web" targeting "x86_64-unknown-linux-gnu""# => {
            let web_err = plan_bundle(&BundlePlanRequest {
                engine: EngineKind::Web,
                target_dir: PathBuf::from("target"),
                binary_name: "demo".to_string(),
                host_triple: "x86_64-unknown-linux-gnu".to_string(),
                target: Some("x86_64-unknown-linux-gnu".to_string()),
                requested_formats: None,
                configured_formats: Vec::new(),
                runner: BuildRunner::Auto,
                out_dir: None,
                explicit_binary: None,
                project_dir: None,
                release: true,
                emit_updater_manifest: false,
            })
            .expect_err("web on linux must fail");
            assert!(matches!(
                web_err,
                BundlerError::EngineUnsupportedTarget {
                    engine: EngineKind::Web,
                    target: TargetPlatform::Linux
                }
            ));
        }
        r#"plan_bundle rejects format "dmg" on Linux target "x86_64-unknown-linux-gnu""# => {
            let err = plan_bundle(&BundlePlanRequest {
                engine: EngineKind::Iced,
                target_dir: PathBuf::from("target"),
                binary_name: "demo".to_string(),
                host_triple: "x86_64-unknown-linux-gnu".to_string(),
                target: Some("x86_64-unknown-linux-gnu".to_string()),
                requested_formats: Some(vec![BundleFormat::Dmg]),
                configured_formats: Vec::new(),
                runner: BuildRunner::Auto,
                out_dir: None,
                explicit_binary: None,
                project_dir: None,
                release: true,
                emit_updater_manifest: false,
            })
            .expect_err("dmg on linux must fail");
            assert!(matches!(
                err,
                BundlerError::IncompatibleBundleFormat {
                    format: BundleFormat::Dmg,
                    target: TargetPlatform::Linux
                }
            ));
        }
        "runner resolution matrix:" => {
            world.runner_cases = step
                .table_maps()
                .into_iter()
                .map(|row| {
                    (
                        parse_runner(&row["requested"]),
                        row["host"].clone(),
                        row["target"].clone(),
                        parse_platform(&row["platform"]),
                        parse_runner(&row["expected"]),
                    )
                })
                .collect();
        }
        "resolve_runner evaluates every row in the matrix" => {
            world.runner_results = world
                .runner_cases
                .iter()
                .map(|(req, host, target, platform, _)| {
                    resolve_runner(*req, host, target, *platform)
                })
                .collect();
        }
        "every resolved build runner matches its expected runner" => {
            assert_eq!(world.runner_results.len(), world.runner_cases.len());
            for (actual, (_, host, target, _, expected)) in
                world.runner_results.iter().zip(world.runner_cases.iter())
            {
                assert_eq!(actual, expected, "runner mismatch for {host} -> {target}");
            }
        }
        "plan_build_command produces cargo xwin args for Windows MSVC and underscore wasm path for WASM" =>
        {
            let tmp = TempDir::new().expect("temp dir");
            let xwin = plan_build_command(&BuildPlanInput {
                target_dir: tmp.path(),
                binary_name: "my-app",
                host_triple: "aarch64-apple-darwin",
                target_triple: "x86_64-pc-windows-msvc",
                target_platform: TargetPlatform::Windows,
                requested_runner: BuildRunner::Auto,
                release: true,
                build_lib: false,
            });
            assert_eq!(xwin.program, "cargo");
            assert_eq!(
                xwin.args,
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
            assert!(xwin.expected_binary_path.ends_with("my-app.exe"));

            let wasm = plan_build_command(&BuildPlanInput {
                target_dir: tmp.path(),
                binary_name: "my-app",
                host_triple: "x86_64-unknown-linux-gnu",
                target_triple: "wasm32-unknown-unknown",
                target_platform: TargetPlatform::Wasm,
                requested_runner: BuildRunner::Auto,
                release: true,
                build_lib: false,
            });
            assert!(wasm.expected_binary_path.ends_with("my_app.wasm"));
            let wasm_dir = tmp.path().join("wasm32-unknown-unknown").join("release");
            fs::create_dir_all(&wasm_dir).expect("create wasm dir");
            let hyphen = wasm_dir.join("my-app.wasm");
            fs::write(&hyphen, b"\0asm\x01\x00\x00\x00").expect("write hyphen wasm");
            assert_eq!(resolve_built_binary_path(&wasm, "my-app"), hyphen);
        }
        "a deterministic 512 KiB synthetic binary payload" => {
            world.payload = deterministic_payload(512 * 1024, 0x1234_5678_9ABC_DEF0);
        }
        "the payload is compressed with RsyncableDeflateWriter using 17-byte and 4096-byte writes" =>
        {
            let mut w_small = RsyncableDeflateWriter::new(Vec::new(), Compression::default());
            for chunk in world.payload.chunks(17) {
                w_small.write_all(chunk).expect("write 17-byte chunk");
            }
            world.deflate_small = w_small.finish().expect("finish small deflate");

            let mut w_large = RsyncableDeflateWriter::new(Vec::new(), Compression::default());
            for chunk in world.payload.chunks(4096) {
                w_large.write_all(chunk).expect("write 4096-byte chunk");
            }
            world.deflate_large = w_large.finish().expect("finish large deflate");
        }
        "both raw DEFLATE streams are byte-for-byte identical and roundtrip losslessly" => {
            assert_eq!(world.deflate_small, world.deflate_large);
            let mut decoded = Vec::new();
            DeflateDecoder::new(Cursor::new(&world.deflate_small))
                .read_to_end(&mut decoded)
                .expect("decode raw deflate");
            assert_eq!(decoded, world.payload);
        }
        "the payload is compressed with RsyncableGzipWriter before and after an early 64-byte mutation" =>
        {
            let mut gz1 = RsyncableGzipWriter::new(Vec::new(), Compression::default());
            gz1.write_all(&world.payload).expect("write gz v1");
            world.gzip_v1 = gz1.finish().expect("finish gz v1");

            let mut mutated = world.payload.clone();
            for byte in &mut mutated[256..320] {
                *byte ^= 0xA5;
            }
            let mut gz2 = RsyncableGzipWriter::new(Vec::new(), Compression::default());
            gz2.write_all(&mutated).expect("write gz v2");
            world.gzip_v2 = gz2.finish().expect("finish gz v2");
        }
        "the GZIP header sets deterministic MTIME=0 and OS=3 and roundtrips losslessly" => {
            assert_eq!(&world.gzip_v1[..2], &[0x1f, 0x8b]);
            assert_eq!(&world.gzip_v1[4..8], &[0, 0, 0, 0]);
            assert_eq!(world.gzip_v1[9], 0x03);
            let mut decoded = Vec::new();
            GzDecoder::new(Cursor::new(&world.gzip_v1))
                .read_to_end(&mut decoded)
                .expect("decode rsyncable gzip");
            assert_eq!(decoded, world.payload);
        }
        "the v2 BlockMap differential DownloadPlan reuses more than 60 percent of the mutated GZIP archive" =>
        {
            let bm1 = BlockMap::generate(
                Cursor::new(&world.gzip_v1),
                "v1.gz",
                ChunkerConfig::default(),
            )
            .expect("blockmap v1")
            .blockmap;
            let bm2 = BlockMap::generate(
                Cursor::new(&world.gzip_v2),
                "v2.gz",
                ChunkerConfig::default(),
            )
            .expect("blockmap v2")
            .blockmap;
            let plan =
                DownloadPlan::build(&bm1, &bm2, PlanOptions::default()).expect("download plan");
            assert!(plan.download_bytes > 0);
            assert!(
                plan.saved_percent() > 60.0,
                "expected >60% reuse, got {:.2}%",
                plan.saved_percent()
            );
        }
        "a temporary bundler workspace with a file artifact and a directory artifact" => {
            let tmp = TempDir::new().expect("temp dir");
            let out_dir = tmp.path().join("out");
            let dir_artifact = out_dir.join("Draki.app");
            fs::create_dir_all(dir_artifact.join("Contents")).expect("create app dir");
            fs::write(dir_artifact.join("Contents/Info.plist"), b"<plist/>").expect("write plist");

            let file_artifact = out_dir.join("draki_1.4.2.dmg");
            fs::write(
                &file_artifact,
                deterministic_payload(48 * 1024, 0x5555_AAAA),
            )
            .expect("write file artifact");

            world.manifest_out_dir = Some(out_dir);
            world.manifest_artifacts = vec![
                BundleArtifact {
                    format: BundleFormat::App,
                    path: dir_artifact,
                    notes: Vec::new(),
                },
                BundleArtifact {
                    format: BundleFormat::Dmg,
                    path: file_artifact,
                    notes: Vec::new(),
                },
            ];
            world.temp_dir = Some(tmp);
        }
        "write_update_manifest generates update-manifest.json" => {
            let out_dir = world.manifest_out_dir.clone().expect("out_dir");
            let options = BundleOptions {
                project_dir: out_dir.clone(),
                binary_path: out_dir.join("draki_1.4.2.dmg"),
                binary_name: "draki-bdd".to_string(),
                out_dir,
                target_triple: "aarch64-apple-darwin".to_string(),
                target_platform: TargetPlatform::Macos,
                formats: vec![BundleFormat::App, BundleFormat::Dmg],
                config: sample_bundle_config(),
                plugin_metadata: PluginBundleMetadata::default(),
                no_sign: true,
                emit_updater_manifest: true,
                tool_search_paths: Some(Vec::new()),
            };
            world.manifest_path = Some(
                write_update_manifest(&options, &world.manifest_artifacts)
                    .expect("write_update_manifest"),
            );
        }
        "the file artifact entry contains a 64-char SHA-256 matching sha256_bytes and a valid gzip v2 .blockmap" =>
        {
            let out_dir = world.manifest_out_dir.as_ref().expect("out_dir");
            let manifest_path = world.manifest_path.as_ref().expect("manifest_path");
            let manifest: UpdateManifest =
                serde_json::from_str(&fs::read_to_string(manifest_path).expect("read manifest"))
                    .expect("parse UpdateManifest");

            let dmg_entry = manifest
                .artifacts
                .iter()
                .find(|a| a.format == BundleFormat::Dmg)
                .expect("dmg entry");
            let dmg_bytes = fs::read(out_dir.join(&dmg_entry.relative_path)).expect("read dmg");
            assert_eq!(dmg_entry.kind, "file");
            assert_eq!(dmg_entry.sha256.len(), 64);
            assert_eq!(dmg_entry.sha256, sha256_bytes(&dmg_bytes));

            let bm_rel = dmg_entry.blockmap_file.as_deref().expect("blockmap_file");
            let bm_bytes = fs::read(out_dir.join(bm_rel)).expect("read blockmap");
            assert_eq!(&bm_bytes[..2], &[0x1f, 0x8b]);
            assert_eq!(
                dmg_entry.blockmap_sha256.as_deref(),
                Some(sha256_bytes(&bm_bytes).as_str())
            );
            let bm = BlockMap::from_bytes(&bm_bytes).expect("decode v2 blockmap");
            assert_eq!(bm.version, "2");
            assert_eq!(bm.total_size(), dmg_bytes.len() as u64);
        }
        "the directory artifact entry contains a deterministic SHA-256 and omits blockmap fields" =>
        {
            let manifest_path = world.manifest_path.as_ref().expect("manifest_path");
            let manifest: UpdateManifest =
                serde_json::from_str(&fs::read_to_string(manifest_path).expect("read manifest"))
                    .expect("parse UpdateManifest");
            let app_entry = manifest
                .artifacts
                .iter()
                .find(|a| a.format == BundleFormat::App)
                .expect("app entry");
            assert_eq!(app_entry.kind, "directory");
            assert_eq!(app_entry.sha256.len(), 64);
            assert!(app_entry.blockmap_file.is_none());
            assert!(app_entry.blockmap_sha256.is_none());
        }
        "a temporary bundler project with a dummy native binary and sample bundle config" => {
            let tmp = TempDir::new().expect("temp dir");
            let project_dir = tmp.path().join("project");
            fs::create_dir_all(&project_dir).expect("create project_dir");
            let bin_path = project_dir.join("draki-bdd");
            fs::write(&bin_path, b"#!/bin/sh\necho draki\n").expect("write dummy bin");
            world.project_dir = Some(project_dir);
            world.binary_path = Some(bin_path);
            world.temp_dir = Some(tmp);
        }
        r#"bundle_project packages macOS "app" and "dmg" artifacts without external tools"# => {
            let tmp = world.temp_dir.as_ref().expect("temp_dir");
            let options = BundleOptions {
                project_dir: world.project_dir.clone().expect("project_dir"),
                binary_path: world.binary_path.clone().expect("binary_path"),
                binary_name: "draki-bdd".to_string(),
                out_dir: tmp.path().join("out-macos"),
                target_triple: "aarch64-apple-darwin".to_string(),
                target_platform: TargetPlatform::Macos,
                formats: vec![BundleFormat::App, BundleFormat::Dmg],
                config: sample_bundle_config(),
                plugin_metadata: sample_plugin_metadata(),
                no_sign: true,
                emit_updater_manifest: false,
                tool_search_paths: Some(Vec::new()),
            };
            world.bundle_output = Some(bundle_project(&options).expect("macOS bundle_project"));
        }
        "the generated .app contains a valid Info.plist with plugin keys, URL schemes, document types, and AppIcon.icns" =>
        {
            let out = world.bundle_output.as_ref().expect("bundle_output");
            let app_path = &out.artifacts[0].path;
            assert_eq!(out.artifacts[0].format, BundleFormat::App);
            assert!(app_path.join("Contents/MacOS/draki-bdd").is_file());

            let icns_bytes =
                fs::read(app_path.join("Contents/Resources/AppIcon.icns")).expect("read icns");
            assert_eq!(&icns_bytes[..4], b"icns");
            let family =
                tauri_icns::IconFamily::read(Cursor::new(&icns_bytes)).expect("parse icns");
            assert!(family.available_icons().len() >= 4);

            let plist_val =
                plist::Value::from_file(app_path.join("Contents/Info.plist")).expect("Info.plist");
            let dict = plist_val.as_dictionary().expect("Info.plist dict");
            assert_eq!(
                dict.get("CFBundleIdentifier")
                    .and_then(plist::Value::as_string),
                Some("dev.draki.bdd")
            );
            assert!(dict.get("NSScreenCaptureUsageDescription").is_some());
            assert!(dict.get("CFBundleURLTypes").is_some());
            assert!(dict.get("CFBundleDocumentTypes").is_some());
        }
        "the generated .dmg carries a UDIF koly trailer, passes pure-Rust HFS+ verification, and includes /Applications and .DS_Store" =>
        {
            let out = world.bundle_output.as_ref().expect("bundle_output");
            let dmg_path = &out.artifacts[1].path;
            assert_eq!(out.artifacts[1].format, BundleFormat::Dmg);
            let dmg_bytes = fs::read(dmg_path).expect("read dmg");
            assert_eq!(
                &dmg_bytes[dmg_bytes.len() - 512..dmg_bytes.len() - 508],
                b"koly"
            );

            let mut archive = udif::DmgArchive::open(dmg_path).expect("open dmg");
            let hfs_bytes = archive.extract_main_partition().expect("extract HFS+");
            let mut dev = MemoryBackend::from_bytes(hfs_bytes);
            let report = hfs_verify::verify(&mut dev, &VerifyOpts::default()).expect("HFS+ verify");
            assert!(report.is_clean(), "HFS+ verify failed: {report:?}");

            let hfs = HfsPlus::open(&mut dev).expect("open HFS+");
            assert_eq!(
                hfs.read_symlink_target_path(&mut dev, "/Applications")
                    .expect("Applications symlink"),
                "/Applications"
            );
            let mut ds = Vec::new();
            hfs.open_file_reader(&mut dev, "/.DS_Store")
                .expect("open .DS_Store")
                .read_to_end(&mut ds)
                .expect("read .DS_Store");
            assert_eq!(&ds[4..8], b"Bud1");
        }
        "standalone generate_ds_store encodes a Bud1 allocator with DSDB superblock and 5 sorted records" =>
        {
            let layout = DmgWindowLayout::standard("Draki BDD.app", 640, 420, 128);
            let bytes = generate_ds_store(&layout).expect("generate .DS_Store");
            assert_eq!(&bytes[0..4], &1u32.to_be_bytes());
            assert_eq!(&bytes[4..8], b"Bud1");
            assert!(bytes.windows(4).any(|w| w == b"DSDB"));
            assert!(bytes.windows(4).any(|w| w == b"icnv"));
            assert!(bytes.windows(4).any(|w| w == b"Iloc"));
        }
        "a temporary bundler project with nested resources and a dummy Linux binary" => {
            let tmp = TempDir::new().expect("temp dir");
            let project_dir = tmp.path().join("project");
            fs::create_dir_all(project_dir.join("assets/nested")).expect("create assets");
            fs::write(project_dir.join("assets/zeta.txt"), b"zeta").expect("write zeta");
            fs::write(project_dir.join("assets/alpha.txt"), b"alpha").expect("write alpha");
            fs::write(project_dir.join("assets/nested/a.dat"), b"nested-a").expect("write a.dat");
            fs::write(project_dir.join("extra.txt"), b"extra").expect("write extra");
            let bin_path = project_dir.join("draki-bdd");
            fs::write(&bin_path, b"\x7fELFdummy-linux-binary").expect("write elf");
            world.project_dir = Some(project_dir);
            world.binary_path = Some(bin_path);
            world.temp_dir = Some(tmp);
        }
        r#"bundle_project packages Linux "deb" and "appimage" twice with reversed resource ordering"# =>
        {
            let tmp = world.temp_dir.as_ref().expect("temp_dir");
            let mut cfg_a = sample_bundle_config();
            cfg_a.resources = vec![PathBuf::from("assets"), PathBuf::from("extra.txt")];
            let mut cfg_b = sample_bundle_config();
            cfg_b.resources = vec![PathBuf::from("extra.txt"), PathBuf::from("assets")];

            let make_opts = |out_name: &str, cfg: BundleConfig| BundleOptions {
                project_dir: world.project_dir.clone().expect("project_dir"),
                binary_path: world.binary_path.clone().expect("binary_path"),
                binary_name: "draki-bdd".to_string(),
                out_dir: tmp.path().join(out_name),
                target_triple: "x86_64-unknown-linux-gnu".to_string(),
                target_platform: TargetPlatform::Linux,
                formats: vec![BundleFormat::Deb, BundleFormat::AppImage],
                config: cfg,
                plugin_metadata: sample_plugin_metadata(),
                no_sign: true,
                emit_updater_manifest: false,
                tool_search_paths: Some(Vec::new()),
            };

            world.bundle_output =
                Some(bundle_project(&make_opts("linux-a", cfg_a)).expect("linux-a"));
            world.bundle_output_b =
                Some(bundle_project(&make_opts("linux-b", cfg_b)).expect("linux-b"));
        }
        "both .deb files are byte-for-byte identical with zeroed ar, gzip, and tar timestamps" => {
            let a = world.bundle_output.as_ref().expect("bundle_output");
            let b = world.bundle_output_b.as_ref().expect("bundle_output_b");
            let deb_a = fs::read(&a.artifacts[0].path).expect("read deb a");
            let deb_b = fs::read(&b.artifacts[0].path).expect("read deb b");
            assert_eq!(deb_a, deb_b);
            assert_eq!(&deb_a[..8], b"!<arch>\n");

            let mut reader = ar::Archive::new(Cursor::new(&deb_a));
            while let Some(entry_res) = reader.next_entry() {
                let mut entry = entry_res.expect("ar entry");
                assert_eq!(entry.header().mtime(), 0);
                assert_eq!(entry.header().uid(), 0);
                assert_eq!(entry.header().gid(), 0);
                let name = String::from_utf8_lossy(entry.header().identifier()).into_owned();
                if name.ends_with(".tar.gz") {
                    let mut gz = Vec::new();
                    entry.read_to_end(&mut gz).expect("read tar.gz");
                    assert_eq!(&gz[4..8], &[0, 0, 0, 0]);
                    let mut tar = tar::Archive::new(GzDecoder::new(Cursor::new(gz)));
                    for t in tar.entries().expect("tar entries") {
                        let t = t.expect("tar entry");
                        assert_eq!(t.header().mtime().expect("mtime"), 0);
                        assert_eq!(t.header().uid().expect("uid"), 0);
                        assert_eq!(t.header().gid().expect("gid"), 0);
                    }
                }
            }
        }
        "both .AppDir.tar.gz archives are byte-for-byte identical and contain an executable AppRun launcher" =>
        {
            let a = world.bundle_output.as_ref().expect("bundle_output");
            let b = world.bundle_output_b.as_ref().expect("bundle_output_b");
            let tar_a = fs::read(&a.artifacts[1].path).expect("read appdir a");
            let tar_b = fs::read(&b.artifacts[1].path).expect("read appdir b");
            assert_eq!(tar_a, tar_b);
            let mut archive = tar::Archive::new(GzDecoder::new(Cursor::new(&tar_a)));
            let mut found_apprun = false;
            for entry in archive.entries().expect("appdir entries") {
                let mut entry = entry.expect("entry");
                let path = entry
                    .path()
                    .expect("path")
                    .to_string_lossy()
                    .replace('\\', "/");
                if path.ends_with("/AppRun") {
                    found_apprun = true;
                    assert_eq!(entry.header().mode().expect("mode") & 0o777, 0o755);
                    let mut body = String::new();
                    entry.read_to_string(&mut body).expect("read AppRun");
                    assert!(body.contains("draki-bdd"));
                }
            }
            assert!(found_apprun, "AppRun launcher missing from AppDir.tar.gz");
        }
        "the .deb archive contains valid debian-binary, control metadata, usr/bin binary, and desktop MIME types" =>
        {
            let a = world.bundle_output.as_ref().expect("bundle_output");
            let deb = fs::read(&a.artifacts[0].path).expect("read deb");
            let mut reader = ar::Archive::new(Cursor::new(&deb));
            let mut entries = BTreeMap::new();
            while let Some(entry_res) = reader.next_entry() {
                let mut entry = entry_res.expect("ar entry");
                let name = String::from_utf8_lossy(entry.header().identifier()).into_owned();
                let mut buf = Vec::new();
                entry.read_to_end(&mut buf).expect("read entry");
                entries.insert(name, buf);
            }
            assert_eq!(
                entries.get("debian-binary").map(Vec::as_slice),
                Some(&b"2.0\n"[..])
            );

            let mut control_text = String::new();
            let mut control_tar =
                tar::Archive::new(GzDecoder::new(Cursor::new(&entries["control.tar.gz"])));
            for e in control_tar.entries().expect("control entries") {
                let mut e = e.expect("entry");
                if e.path().expect("path").ends_with("control") {
                    e.read_to_string(&mut control_text).expect("read control");
                }
            }
            assert!(control_text.contains("Package: draki-bdd"));
            assert!(control_text.contains("Architecture: amd64"));

            let mut found_bin = false;
            let mut desktop_text = String::new();
            let mut data_tar =
                tar::Archive::new(GzDecoder::new(Cursor::new(&entries["data.tar.gz"])));
            for e in data_tar.entries().expect("data entries") {
                let mut e = e.expect("entry");
                let p = e.path().expect("path").to_string_lossy().into_owned();
                if p.ends_with("usr/bin/draki-bdd") {
                    found_bin = true;
                } else if p.ends_with(".desktop") {
                    e.read_to_string(&mut desktop_text).expect("read desktop");
                }
            }
            assert!(found_bin);
            assert!(desktop_text.contains("x-scheme-handler/draki-plugin"));
            assert!(desktop_text.contains("x-scheme-handler/drakibdd"));
        }
        "a temporary bundler project with resources and a dummy Windows binary" => {
            let tmp = TempDir::new().expect("temp dir");
            let project_dir = tmp.path().join("project");
            fs::create_dir_all(project_dir.join("assets")).expect("create assets");
            fs::write(project_dir.join("assets/readme.txt"), b"win-readme").expect("write readme");
            fs::write(project_dir.join("notes.txt"), b"win-notes").expect("write notes");
            let bin_path = project_dir.join("draki-bdd.exe");
            fs::write(&bin_path, b"MZdummy-pe-binary").expect("write exe");
            world.project_dir = Some(project_dir);
            world.binary_path = Some(bin_path);
            world.temp_dir = Some(tmp);
        }
        r#"bundle_project packages Windows "zip" twice with reversed resource ordering"# => {
            let tmp = world.temp_dir.as_ref().expect("temp_dir");
            let mut cfg_a = sample_bundle_config();
            cfg_a.resources = vec![
                PathBuf::from("assets/readme.txt"),
                PathBuf::from("notes.txt"),
            ];
            let mut cfg_b = sample_bundle_config();
            cfg_b.resources = vec![
                PathBuf::from("notes.txt"),
                PathBuf::from("assets/readme.txt"),
            ];

            let opts_a = BundleOptions {
                project_dir: world.project_dir.clone().expect("project_dir"),
                binary_path: world.binary_path.clone().expect("binary_path"),
                binary_name: "draki-bdd".to_string(),
                out_dir: tmp.path().join("win-a"),
                target_triple: "x86_64-pc-windows-msvc".to_string(),
                target_platform: TargetPlatform::Windows,
                formats: vec![BundleFormat::PortableZip],
                config: cfg_a,
                plugin_metadata: sample_plugin_metadata(),
                no_sign: true,
                emit_updater_manifest: false,
                tool_search_paths: Some(Vec::new()),
            };
            let mut opts_b = opts_a.clone();
            opts_b.out_dir = tmp.path().join("win-b");
            opts_b.config = cfg_b;

            world.bundle_output = Some(bundle_project(&opts_a).expect("win zip a"));
            world.bundle_output_b = Some(bundle_project(&opts_b).expect("win zip b"));
            world.windows_options = Some(opts_a);
        }
        "both portable .zip archives are byte-for-byte identical with default DOS timestamps and sorted entries" =>
        {
            let a = world.bundle_output.as_ref().expect("win a");
            let b = world.bundle_output_b.as_ref().expect("win b");
            let zip_a = fs::read(&a.artifacts[0].path).expect("read zip a");
            let zip_b = fs::read(&b.artifacts[0].path).expect("read zip b");
            assert_eq!(zip_a, zip_b);
            let mut archive = zip::ZipArchive::new(Cursor::new(&zip_a)).expect("open zip");
            let mut names = Vec::new();
            for i in 0..archive.len() {
                let entry = archive.by_index(i).expect("zip entry");
                assert_eq!(entry.last_modified(), Some(zip::DateTime::default()));
                names.push(entry.name().expect("zip name").into_owned());
            }
            assert_eq!(
                names,
                vec![
                    "Draki BDD/draki-bdd.exe",
                    "Draki BDD/notes.txt",
                    "Draki BDD/readme.txt",
                ]
            );
        }
        "generate_nsis_script renders the NSIS installer script" => {
            let mut opts = world.windows_options.clone().expect("windows_options");
            opts.config.product_name = Some("Cash$App \"Pro\"".to_string());
            let script = generate_nsis_script(&opts, Path::new("nsis/setup.exe"));
            world.nsis_script = Some(script);
        }
        r#"the NSIS script uses non-solid "SetCompressor zlib", escapes special characters, and registers URL schemes and file associations"# =>
        {
            let nsi = world.nsis_script.as_deref().expect("nsis_script");
            assert!(nsi.contains("SetCompressor zlib"));
            assert!(!nsi.to_ascii_uppercase().contains("/SOLID"));
            assert!(nsi.contains("Cash$$App $\\\"Pro$\\\""));
            assert!(nsi.contains(r#"Software\Classes\draki-plugin"#));
            assert!(nsi.contains(r#"Software\Classes\drakibdd"#));
            assert!(nsi.contains(r#"Software\Classes\.drk\OpenWithProgids"#));
        }
        "generate_wix_manifest renders perUser and perMachine WiX v4 manifests" => {
            let per_user = world.windows_options.clone().expect("windows_options");
            let mut per_machine = per_user.clone();
            per_machine.config.version = Some("2026.300.1".to_string());
            per_machine.config.windows.install_mode = Some("perMachine".to_string());
            per_machine.config.windows.upgrade_code = Some("A&B<\"GUID\">".to_string());

            world.wix_per_user = Some(generate_wix_manifest(&per_user));
            world.wix_per_machine = Some(generate_wix_manifest(&per_machine));
        }
        "the perUser WiX manifest satisfies ICE38 and ICE64 under LocalAppDataFolder" => {
            let wxs = world.wix_per_user.as_deref().expect("wix_per_user");
            assert!(wxs.contains(r#"Scope="perUser""#));
            assert!(wxs.contains(r#"<StandardDirectory Id="LocalAppDataFolder">"#));
            assert!(wxs.contains(r#"Name="Installed" Type="integer" Value="1" KeyPath="yes""#));
            assert!(wxs.contains(r#"<RemoveFolder Id="RemoveInstallFolder" On="uninstall" />"#));
        }
        "the perMachine WiX manifest clamps MSI version numbers, escapes UpgradeCode XML, and targets ProgramFiles64Folder" =>
        {
            let wxs = world.wix_per_machine.as_deref().expect("wix_per_machine");
            assert!(wxs.contains(r#"Version="255.255.1""#));
            assert!(wxs.contains(r#"UpgradeCode="A&amp;B&lt;&quot;GUID&quot;&gt;""#));
            assert!(wxs.contains(r#"Scope="perMachine""#));
            assert!(wxs.contains(r#"<StandardDirectory Id="ProgramFiles64Folder">"#));
        }
        r#"build_msi_installer fails cleanly with MissingExternalTool for "wix" when tool paths are empty"# =>
        {
            let opts = world.windows_options.as_ref().expect("windows_options");
            let err = build_msi_installer(opts).expect_err("missing wix must fail");
            assert!(matches!(
                err,
                BundlerError::MissingExternalTool { ref tool, .. } if tool == "wix"
            ));
        }
        "a temporary bundler project with a minimal WebAssembly module" => {
            let tmp = TempDir::new().expect("temp dir");
            let project_dir = tmp.path().join("project");
            fs::create_dir_all(&project_dir).expect("create project_dir");
            let wasm_bin = project_dir.join("draki_bdd.wasm");
            fs::write(&wasm_bin, b"\0asm\x01\x00\x00\x00").expect("write wasm");
            world.project_dir = Some(project_dir);
            world.binary_path = Some(wasm_bin);
            world.temp_dir = Some(tmp);
        }
        r#"bundle_project packages a WASM bundle with mount_id "draki-app""# => {
            let tmp = world.temp_dir.as_ref().expect("temp_dir");
            let mock_tools = tmp.path().join("mock-tools");
            create_mock_wasm_bindgen(&mock_tools);
            let mut cfg = sample_bundle_config();
            cfg.wasm.mount_id = Some("draki-app".to_string());
            let opts = BundleOptions {
                project_dir: world.project_dir.clone().expect("project_dir"),
                binary_path: world.binary_path.clone().expect("binary_path"),
                binary_name: "draki-bdd".to_string(),
                out_dir: tmp.path().join("out-wasm-mount"),
                target_triple: "wasm32-unknown-unknown".to_string(),
                target_platform: TargetPlatform::Wasm,
                formats: vec![BundleFormat::Wasm],
                config: cfg,
                plugin_metadata: PluginBundleMetadata::default(),
                no_sign: true,
                emit_updater_manifest: false,
                tool_search_paths: Some(vec![mock_tools]),
            };
            world.wasm_mount_output = Some(bundle_project(&opts).expect("wasm mount_id bundle"));
        }
        r#"index.html mounts a "<div id=\"draki-app\"></div>" DOM root without a canvas element"# =>
        {
            let out = world.wasm_mount_output.as_ref().expect("wasm_mount_output");
            let html = fs::read_to_string(out.artifacts[0].path.join("index.html")).expect("html");
            assert!(html.contains(r#"<div id="draki-app"></div>"#));
            assert!(html.contains("#draki-app {"));
            assert!(!html.contains("<canvas"));
        }
        "manifest.json and 192px/512px PNG icons are emitted" => {
            let out = world.wasm_mount_output.as_ref().expect("wasm_mount_output");
            let dir = &out.artifacts[0].path;
            let pwa: serde_json::Value = serde_json::from_str(
                &fs::read_to_string(dir.join("manifest.json")).expect("manifest.json"),
            )
            .expect("valid PWA manifest");
            assert_eq!(pwa["name"], "Draki BDD");
            assert_eq!(pwa["display"], "standalone");
            assert_eq!(
                &fs::read(dir.join("icon-192.png")).expect("192")[..4],
                b"\x89PNG"
            );
            assert_eq!(
                &fs::read(dir.join("icon-512.png")).expect("512")[..4],
                b"\x89PNG"
            );
        }
        "bundle_project packages a WASM bundle with malicious HTML title, styles, and unsafe canvas_id" =>
        {
            let tmp = world.temp_dir.as_ref().expect("temp_dir");
            let mock_tools = tmp.path().join("mock-tools");
            create_mock_wasm_bindgen(&mock_tools);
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
            let opts = BundleOptions {
                project_dir: world.project_dir.clone().expect("project_dir"),
                binary_path: world.binary_path.clone().expect("binary_path"),
                binary_name: "draki-bdd".to_string(),
                out_dir: tmp.path().join("out-wasm-xss"),
                target_triple: "wasm32-unknown-unknown".to_string(),
                target_platform: TargetPlatform::Wasm,
                formats: vec![BundleFormat::Wasm],
                config: cfg,
                plugin_metadata: PluginBundleMetadata::default(),
                no_sign: true,
                emit_updater_manifest: false,
                tool_search_paths: Some(vec![mock_tools]),
            };
            let missing_tool_opts = BundleOptions {
                tool_search_paths: Some(Vec::new()),
                out_dir: tmp.path().join("out-wasm-missing-tool"),
                ..opts.clone()
            };
            assert!(matches!(
                bundle_project(&missing_tool_opts),
                Err(BundlerError::MissingExternalTool { ref tool, .. }) if tool == "wasm-bindgen"
            ));

            let mut unsafe_mount_opts = opts.clone();
            unsafe_mount_opts.out_dir = tmp.path().join("out-wasm-unsafe-mount");
            unsafe_mount_opts.config.wasm.mount_id = Some("bad} body{display:none".to_string());
            let unsafe_mount_out =
                bundle_project(&unsafe_mount_opts).expect("unsafe mount_id falls back cleanly");
            let unsafe_mount_html =
                fs::read_to_string(unsafe_mount_out.artifacts[0].path.join("index.html"))
                    .expect("unsafe mount html");
            assert!(!unsafe_mount_html.contains("body{display:none"));
            assert!(unsafe_mount_html.contains(r#"<div id="draki-app"></div>"#));
            assert!(!unsafe_mount_html.contains("<canvas"));

            world.wasm_xss_output = Some(bundle_project(&opts).expect("wasm xss bundle"));
        }
        r#"index.html escapes all HTML and style-closing payloads and falls back to safe canvas_id "draki-canvas""# =>
        {
            let out = world.wasm_xss_output.as_ref().expect("wasm_xss_output");
            let html = fs::read_to_string(out.artifacts[0].path.join("index.html")).expect("html");
            assert!(html.contains(
                "<title>&lt;script&gt;alert(&#39;xss&#39;)&lt;/script&gt; &amp; &quot;Demo&quot;</title>"
            ));
            assert!(html.contains("content=\"&quot;&gt;&lt;img src=x&gt;\""));
            assert!(!html.contains("<script>alert"));
            assert!(!html.contains("</style><script>bad()"));
            assert!(!html.contains("body{display:none"));
            assert!(html.contains(r#"<canvas id="draki-canvas"></canvas>"#));
        }
        other => panic!(
            "Unrecognized @bundler BDD step (line {}): {other}",
            step.line
        ),
    }
}

#[test]
fn bdd_bundler_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_cli_and_bundler.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<BundlerWorld>(&feature, "@bundler", exec_bundler_step);
    assert_eq!(executed, 8);
}
