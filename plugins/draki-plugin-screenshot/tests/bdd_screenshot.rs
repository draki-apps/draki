//! Executable BDD runner for `tests/bdd/specs/plugin_screenshot.feature`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature};
use draki_plugin_screenshot::{
    CaptureBackend, CapturedImage, DEFAULT_PERMISSION_REASON, MonitorInfo, PLUGIN_NAME,
    ScreenshotError, ScreenshotPlugin, WebCanvasCaptureBackend, WebCapturedPayload,
    WindowCaptureInfo,
};
use draki_runtime::{
    ALL_TARGETS, AppCommand, AppLifecycle, CommandReceiver, DrakiPlugin, EngineKind, GUI_ENGINES,
    PluginEvent, SystemEvent, TargetPlatform,
};

struct MockCaptureBackend {
    permission_granted: bool,
    monitors: Vec<MonitorInfo>,
    monitor_images: HashMap<u32, CapturedImage>,
    windows: Vec<WindowCaptureInfo>,
    window_images: HashMap<u32, CapturedImage>,
}

impl CaptureBackend for MockCaptureBackend {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>, ScreenshotError> {
        Ok(self.monitors.clone())
    }

    fn capture_monitor(&self, monitor_id: u32) -> Result<CapturedImage, ScreenshotError> {
        self.monitor_images
            .get(&monitor_id)
            .cloned()
            .ok_or(ScreenshotError::MonitorNotFound { id: monitor_id })
    }

    fn list_windows(&self) -> Result<Vec<WindowCaptureInfo>, ScreenshotError> {
        Ok(self.windows.clone())
    }

    fn capture_window(&self, window_id: u32) -> Result<CapturedImage, ScreenshotError> {
        self.window_images
            .get(&window_id)
            .cloned()
            .ok_or(ScreenshotError::WindowNotFound { id: window_id })
    }

    fn has_screen_permission(&self) -> bool {
        self.permission_granted
    }
}

fn synthetic_image(width: u32, height: u32) -> CapturedImage {
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..height {
        for x in 0..width {
            rgba.extend_from_slice(&[
                ((x * 50) & 0xff) as u8,
                ((y * 80) & 0xff) as u8,
                ((x + y) & 0xff) as u8,
                255,
            ]);
        }
    }
    CapturedImage::new(width, height, rgba).expect("synthetic RGBA image must be valid")
}

fn unique_temp_png_path(label: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    draki_plugin_screenshot::default_output_dir().join(format!(
        "draki-bdd-screenshot-{label}-{}-{id}.png",
        std::process::id()
    ))
}

fn is_in_default_output_dir(path: &Path) -> bool {
    let output_dir = draki_plugin_screenshot::default_output_dir();
    let canonical_output_dir =
        std::fs::canonicalize(&output_dir).unwrap_or_else(|_| output_dir.clone());
    path.starts_with(&output_dir) || path.starts_with(&canonical_output_dir)
}

fn canonical_path_in_output_dir(path: &Path) -> PathBuf {
    let parent = path.parent().expect("explicit path must have parent");
    let file_name = path.file_name().expect("explicit path must have file_name");
    let canonical_parent = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    canonical_parent.join(file_name)
}

fn decode_base64_std(input: &str) -> Vec<u8> {
    assert_eq!(input.len() % 4, 0, "base64 length must be a multiple of 4");
    let val = |b: u8| -> u8 {
        match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            other => panic!("invalid base64 byte: {other:?}"),
        }
    };
    let mut out = Vec::with_capacity((input.len() / 4) * 3);
    for chunk in input.as_bytes().as_chunks::<4>().0 {
        let a = val(chunk[0]);
        let b = val(chunk[1]);
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]);
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]);
                out.push((c << 6) | d);
            }
        }
    }
    out
}

fn parse_engine(raw: &str) -> EngineKind {
    match raw {
        "Iced" => EngineKind::Iced,
        "Gpui" => EngineKind::Gpui,
        "Web" => EngineKind::Web,
        other => panic!("unknown engine `{other}`"),
    }
}

fn parse_target(raw: &str) -> TargetPlatform {
    match raw {
        "Macos" => TargetPlatform::Macos,
        "Linux" => TargetPlatform::Linux,
        "Windows" => TargetPlatform::Windows,
        "Wasm" => TargetPlatform::Wasm,
        other => panic!("unknown target `{other}`"),
    }
}

#[derive(Default)]
struct ScreenshotWorld {
    permission_granted: bool,
    monitors: Vec<MonitorInfo>,
    monitor_images: HashMap<u32, CapturedImage>,
    windows: Vec<WindowCaptureInfo>,
    window_images: HashMap<u32, CapturedImage>,
    web_backend: Option<Arc<WebCanvasCaptureBackend>>,
    permission_reason: Option<String>,
    listed_monitors: Vec<MonitorInfo>,
    listed_windows: Vec<WindowCaptureInfo>,
    sample_image: Option<CapturedImage>,
    cropped_image: Option<CapturedImage>,
    encoded_png: Option<Vec<u8>>,
    encoded_jpegs: Vec<Vec<u8>>,
    last_capture: Option<Result<CapturedImage, ScreenshotError>>,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
    last_explicit_path: Option<PathBuf>,
    temp_files: Vec<PathBuf>,
}

impl Drop for ScreenshotWorld {
    fn drop(&mut self) {
        if let Some(rx) = &self.cmd_rx {
            while let Ok(cmd) = rx.try_recv() {
                if let AppCommand::Plugin(PluginEvent {
                    plugin,
                    kind,
                    payload,
                }) = cmd
                    && plugin == PLUGIN_NAME
                    && kind == "captured"
                    && let Ok(path) = serde_json::from_str::<PathBuf>(&payload)
                    && is_in_default_output_dir(&path)
                {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        for path in &self.temp_files {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl ScreenshotWorld {
    fn build_plugin(&self) -> ScreenshotPlugin {
        let base = if let Some(web) = &self.web_backend {
            ScreenshotPlugin::with_backend(Arc::clone(web) as Arc<dyn CaptureBackend>)
        } else {
            let backend = Arc::new(MockCaptureBackend {
                permission_granted: self.permission_granted,
                monitors: self.monitors.clone(),
                monitor_images: self.monitor_images.clone(),
                windows: self.windows.clone(),
                window_images: self.window_images.clone(),
            });
            ScreenshotPlugin::with_backend(backend)
        };
        if let Some(reason) = &self.permission_reason {
            base.with_permission_reason(reason.clone())
        } else {
            base
        }
    }

    fn exec_step(&mut self, step: &Step) {
        let text = step.text.as_str();

        match text {
            "a mock screenshot backend with permission granted" => {
                self.permission_granted = true;
                self.web_backend = None;
                return;
            }
            "a mock screenshot backend with permission denied" => {
                self.permission_granted = false;
                self.web_backend = None;
                return;
            }
            "mock monitors:" => {
                for row in step.table_maps() {
                    let id: u32 = row["id"].parse().unwrap();
                    let width: u32 = row["width"].parse().unwrap();
                    let height: u32 = row["height"].parse().unwrap();
                    let is_primary: bool = row["is_primary"].parse().unwrap();
                    self.monitors.push(MonitorInfo {
                        id,
                        name: row["name"].clone(),
                        x: 0,
                        y: 0,
                        width,
                        height,
                        scale_factor: 1.0,
                        is_primary,
                    });
                    self.monitor_images.insert(id, synthetic_image(width, height));
                }
                return;
            }
            "mock windows:" => {
                for row in step.table_maps() {
                    let id: u32 = row["id"].parse().unwrap();
                    let width: u32 = row["width"].parse().unwrap();
                    let height: u32 = row["height"].parse().unwrap();
                    self.windows.push(WindowCaptureInfo {
                        id,
                        title: row["title"].clone(),
                        app_name: row["app_name"].clone(),
                        width,
                        height,
                    });
                    self.window_images.insert(id, synthetic_image(width, height));
                }
                return;
            }
            "I list monitors and windows via ScreenshotPlugin" => {
                let plugin = self.build_plugin();
                self.listed_monitors = plugin.list_monitors().expect("list_monitors must succeed");
                self.listed_windows = plugin.list_windows().expect("list_windows must succeed");
                return;
            }
            "I capture the primary monitor" => {
                let plugin = self.build_plugin();
                self.last_capture = Some(plugin.capture_primary());
                return;
            }
            "has_screen_permission is false" => {
                let plugin = self.build_plugin();
                assert!(!plugin.has_screen_permission());
                return;
            }
            "the screenshot operation fails with NoMonitors" => {
                assert!(matches!(
                    self.last_capture.as_ref().expect("capture result"),
                    Err(ScreenshotError::NoMonitors)
                ));
                return;
            }
            "the screenshot operation fails with PermissionDenied" => {
                assert!(matches!(
                    self.last_capture.as_ref().expect("capture result"),
                    Err(ScreenshotError::PermissionDenied)
                ));
                return;
            }
            "a sample 4x3 RGBA captured image" => {
                self.sample_image = Some(synthetic_image(4, 3));
                return;
            }
            "constructing CapturedImage rejects invalid dimensions:" => {
                for row in step.table_maps() {
                    let width: u32 = row["width"].parse().unwrap();
                    let height: u32 = row["height"].parse().unwrap();
                    let byte_len: usize = row["byte_len"].parse().unwrap();
                    let err = CapturedImage::new(width, height, vec![0; byte_len])
                        .expect_err("invalid RGBA dimensions must fail");
                    assert!(matches!(err, ScreenshotError::CaptureFailed(_)));
                }
                return;
            }
            "I crop the captured image at x=1 y=1 width=2 height=2" => {
                let img = self.sample_image.as_ref().expect("sample image");
                self.cropped_image = Some(img.crop(1, 1, 2, 2).expect("valid crop"));
                return;
            }
            "the cropped image dimensions are 2x2 with exact subregion pixels" => {
                let cropped = self.cropped_image.as_ref().expect("cropped image");
                assert_eq!((cropped.width, cropped.height), (2, 2));
                assert_eq!(
                    cropped.rgba,
                    vec![
                        50, 80, 2, 255, 100, 80, 3, 255, // y = 1
                        50, 160, 3, 255, 100, 160, 4, 255, // y = 2
                    ]
                );
                return;
            }
            "cropping rejects invalid bounds with InvalidCropRegion:" => {
                let img = self.sample_image.as_ref().expect("sample image");
                for row in step.table_maps() {
                    let x: u32 = row["x"].parse().unwrap();
                    let y: u32 = row["y"].parse().unwrap();
                    let width: u32 = row["width"].parse().unwrap();
                    let height: u32 = row["height"].parse().unwrap();
                    let err = img
                        .crop(x, y, width, height)
                        .expect_err("invalid crop region must fail");
                    assert!(matches!(
                        err,
                        ScreenshotError::InvalidCropRegion {
                            x: ex,
                            y: ey,
                            width: ew,
                            height: eh,
                            image_width: 4,
                            image_height: 3,
                        } if (ex, ey, ew, eh) == (x, y, width, height)
                    ));
                }
                return;
            }
            "the encoded PNG decodes losslessly to the original 4x3 RGBA pixels" => {
                let orig = self.sample_image.as_ref().expect("sample image");
                let png = self.encoded_png.as_ref().expect("encoded png");
                let decoded = image::load_from_memory_with_format(png, image::ImageFormat::Png)
                    .expect("PNG must decode")
                    .to_rgba8();
                assert_eq!(decoded.dimensions(), (orig.width, orig.height));
                assert_eq!(decoded.into_raw(), orig.rgba);
                return;
            }
            "all encoded JPEGs decode to 4x3 images" => {
                assert_eq!(self.encoded_jpegs.len(), 3);
                for jpg in &self.encoded_jpegs {
                    let decoded =
                        image::load_from_memory_with_format(jpg, image::ImageFormat::Jpeg)
                            .expect("JPEG must decode");
                    assert_eq!((decoded.width(), decoded.height()), (4, 3));
                }
                return;
            }
            "I dispatch plugin event \"capture_primary\" with an explicit temp path" => {
                let path = unique_temp_png_path("explicit");
                self.temp_files.push(path.clone());
                self.last_explicit_path = Some(path.clone());
                let host = self.host.as_mut().expect("booted host");
                host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "capture_primary",
                    path.to_string_lossy(),
                )));
                return;
            }
            "I dispatch plugin event \"capture_primary\" with empty payload" => {
                self.last_explicit_path = None;
                let host = self.host.as_mut().expect("booted host");
                host.dispatch_event(&SystemEvent::Plugin(PluginEvent::new(
                    PLUGIN_NAME,
                    "capture_primary",
                    "",
                )));
                return;
            }
            "the emitted plugin event \"captured\" contains a valid desktop PathBuf PNG on disk" => {
                let rx = self.cmd_rx.as_ref().expect("cmd_rx");
                match rx.try_recv().expect("expected captured plugin event") {
                    AppCommand::Plugin(PluginEvent {
                        plugin,
                        kind,
                        payload,
                    }) => {
                        // Register any output file path for RAII Drop cleanup before assertions can panic.
                        let parsed_path = serde_json::from_str::<PathBuf>(&payload);
                        if let Ok(ref p) = parsed_path
                            && is_in_default_output_dir(p)
                            && !self.temp_files.contains(p)
                        {
                            self.temp_files.push(p.clone());
                        }
                        assert_eq!(plugin, PLUGIN_NAME);
                        assert_eq!(kind, "captured");
                        let emitted_path =
                            parsed_path.expect("desktop captured payload must be PathBuf JSON");
                        if let Some(expected) = &self.last_explicit_path {
                            assert_eq!(emitted_path, canonical_path_in_output_dir(expected));
                        } else {
                            assert!(
                                is_in_default_output_dir(&emitted_path),
                                "auto-generated screenshot must stay inside default_output_dir, got {}",
                                emitted_path.display()
                            );
                        }
                        let bytes =
                            std::fs::read(&emitted_path).expect("captured PNG must exist on disk");
                        let decoded =
                            image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                                .expect("saved file must be valid PNG")
                                .to_rgba8();
                        assert_eq!(decoded.dimensions(), (4, 3));
                        assert_eq!(decoded.into_raw(), synthetic_image(4, 3).rgba);
                    }
                    other => panic!("expected AppCommand::Plugin, got {other:?}"),
                }
                return;
            }
            "the emitted plugin event \"error\" matches PermissionDenied and no file was created" => {
                let rx = self.cmd_rx.as_ref().expect("cmd_rx");
                match rx.try_recv().expect("expected error plugin event") {
                    AppCommand::Plugin(PluginEvent {
                        plugin,
                        kind,
                        payload,
                    }) => {
                        assert_eq!(plugin, PLUGIN_NAME);
                        assert_eq!(kind, "error");
                        assert_eq!(payload, ScreenshotError::PermissionDenied.to_string());
                    }
                    other => panic!("expected AppCommand::Plugin error, got {other:?}"),
                }
                let path = self.last_explicit_path.as_ref().expect("explicit path");
                assert!(!path.exists(), "denied capture must not create a file");
                return;
            }
            "a WebCanvasCaptureBackend with a 4x3 synthetic surface" => {
                let surface = synthetic_image(4, 3);
                self.sample_image = Some(surface.clone());
                self.web_backend = Some(Arc::new(WebCanvasCaptureBackend::with_surface(surface)));
                return;
            }
            "the emitted plugin event \"captured\" contains a valid WebCapturedPayload matching 4x3 PNG without touching disk" => {
                let path = self.last_explicit_path.as_ref().expect("explicit path");
                assert!(
                    !path.exists(),
                    "web capture_primary must never write to the local filesystem"
                );
                let expected_png = self
                    .sample_image
                    .as_ref()
                    .expect("sample surface")
                    .to_png_bytes()
                    .unwrap();
                let rx = self.cmd_rx.as_ref().expect("cmd_rx");
                match rx.try_recv().expect("expected web captured event") {
                    AppCommand::Plugin(PluginEvent {
                        plugin,
                        kind,
                        payload,
                    }) => {
                        assert_eq!(plugin, PLUGIN_NAME);
                        assert_eq!(kind, "captured");
                        let decoded: WebCapturedPayload = serde_json::from_str(&payload)
                            .expect("web captured payload must deserialize as WebCapturedPayload");
                        assert_eq!((decoded.width, decoded.height), (4, 3));
                        assert_eq!(decoded.byte_len, expected_png.len());
                        assert_eq!(decode_base64_std(&decoded.png_base64), expected_png);
                    }
                    other => panic!("expected AppCommand::Plugin, got {other:?}"),
                }
                return;
            }
            "default ScreenshotPlugin bundle metadata uses the default permission reason" => {
                let default_plugin = ScreenshotPlugin::web();
                assert_eq!(
                    default_plugin.bundle_metadata().macos_info_plist,
                    vec![(
                        "NSScreenCaptureUsageDescription".to_string(),
                        DEFAULT_PERMISSION_REASON.to_string(),
                    )]
                );
                return;
            }
            "ScreenshotPlugin enforces GUI_ENGINES compatibility on web and NATIVE_GUI_ENGINES on native backends" => {
                let probe = ScreenshotPlugin::web();
                assert_eq!(probe.supported_targets(), ALL_TARGETS);
                assert_eq!(probe.supported_engines(), GUI_ENGINES);
                for (engine, target) in [
                    (EngineKind::Iced, TargetPlatform::Linux),
                    (EngineKind::Gpui, TargetPlatform::Macos),
                    (EngineKind::Web, TargetPlatform::Wasm),
                ] {
                    let mut host = AppLifecycle::with_target_and_capacity(
                        "GuiSnap",
                        "dev.draki.guisnap",
                        engine,
                        target,
                        8,
                    );
                    host.register_plugin(ScreenshotPlugin::web())
                        .expect("GUI engine must accept ScreenshotPlugin");
                }

                #[cfg(not(target_arch = "wasm32"))]
                {
                    use draki_runtime::{DESKTOP_TARGETS, NATIVE_GUI_ENGINES, PluginError};

                    let native_probe = ScreenshotPlugin::new();
                    assert_eq!(native_probe.supported_targets(), DESKTOP_TARGETS);
                    assert_eq!(native_probe.supported_engines(), NATIVE_GUI_ENGINES);

                    let mut wasm_host = AppLifecycle::with_target_and_capacity(
                        "WasmRejectNativeSnap",
                        "dev.draki.wasmrejectnativesnap",
                        EngineKind::Web,
                        TargetPlatform::Wasm,
                        4,
                    );
                    assert!(matches!(
                        wasm_host.register_plugin(native_probe),
                        Err(PluginError::UnsupportedPlatform {
                            plugin: PLUGIN_NAME,
                            target: TargetPlatform::Wasm,
                        })
                    ));

                    let mut web_linux_host = AppLifecycle::with_target_and_capacity(
                        "WebLinuxRejectNativeSnap",
                        "dev.draki.weblinuxrejectnativesnap",
                        EngineKind::Web,
                        TargetPlatform::Linux,
                        4,
                    );
                    assert!(matches!(
                        web_linux_host.register_plugin(ScreenshotPlugin::new()),
                        Err(PluginError::UnsupportedEngine {
                            plugin: PLUGIN_NAME,
                            engine: EngineKind::Web,
                        })
                    ));
                }
                return;
            }
            _ => {}
        }

        if let Some(rest) = text.strip_prefix("monitor listing returns ") {
            let parts: Vec<&str> = rest.split('"').collect();
            let count: usize = parts[0]
                .split_whitespace()
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let expected_ids: Vec<u32> = parts[1].split(',').map(|s| s.parse().unwrap()).collect();
            assert_eq!(self.listed_monitors.len(), count);
            let actual_ids: Vec<u32> = self.listed_monitors.iter().map(|m| m.id).collect();
            assert_eq!(actual_ids, expected_ids);
            return;
        }

        if let Some(rest) = text.strip_prefix("window listing returns 1 window with id ") {
            let parts: Vec<&str> = rest.split('"').collect();
            let expected_id: u32 = parts[0]
                .split_whitespace()
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let expected_title = parts[1];
            assert_eq!(self.listed_windows.len(), 1);
            assert_eq!(self.listed_windows[0].id, expected_id);
            assert_eq!(self.listed_windows[0].title, expected_title);
            return;
        }

        if let Some(rest) = text.strip_prefix("I capture monitor ") {
            let id: u32 = rest.parse().unwrap();
            let plugin = self.build_plugin();
            self.last_capture = Some(plugin.capture_monitor(id));
            return;
        }

        if let Some(rest) = text.strip_prefix("I capture window ") {
            let id: u32 = rest.parse().unwrap();
            let plugin = self.build_plugin();
            self.last_capture = Some(plugin.capture_window_by_id(id));
            return;
        }

        if let Some(rest) = text.strip_prefix("the captured image dimensions are ") {
            let (w, h) = rest.split_once('x').unwrap();
            let img = self
                .last_capture
                .as_ref()
                .expect("capture result")
                .as_ref()
                .expect("capture must succeed");
            assert_eq!((img.width, img.height), (w.parse().unwrap(), h.parse().unwrap()));
            return;
        }

        if let Some(rest) = text.strip_prefix("the screenshot operation fails with MonitorNotFound ") {
            let expected_id: u32 = rest.parse().unwrap();
            assert!(matches!(
                self.last_capture.as_ref().expect("capture result"),
                Err(ScreenshotError::MonitorNotFound { id }) if *id == expected_id
            ));
            return;
        }

        if let Some(rest) = text.strip_prefix("the screenshot operation fails with WindowNotFound ") {
            let expected_id: u32 = rest.parse().unwrap();
            assert!(matches!(
                self.last_capture.as_ref().expect("capture result"),
                Err(ScreenshotError::WindowNotFound { id }) if *id == expected_id
            ));
            return;
        }

        if let Some(rest) =
            text.strip_prefix("I encode the captured image to PNG and JPEG qualities \"")
            && let Some(qualities_raw) = rest.strip_suffix('"')
        {
            let img = self.sample_image.as_ref().expect("sample image");
            self.encoded_png = Some(img.to_png_bytes().expect("PNG encode must succeed"));
            self.encoded_jpegs = qualities_raw
                .split(',')
                .map(|q| {
                    img.to_jpeg_bytes(q.parse().unwrap())
                        .expect("JPEG encode with quality clamping must succeed")
                })
                .collect();
            return;
        }

        if (text.starts_with("a booted desktop lifecycle on engine \"")
            || text.starts_with("a booted web lifecycle on engine \""))
            && text.ends_with(" with ScreenshotPlugin")
        {
            let quoted: Vec<&str> = text.split('"').collect();
            let engine = parse_engine(quoted[1]);
            let target = parse_target(quoted[3]);
            let mut host =
                AppLifecycle::with_target_and_capacity("SnapBdd", "dev.draki.snap.bdd", engine, target, 16);
            let rx = host.command_receiver();
            host.register_plugin(self.build_plugin())
                .expect("register ScreenshotPlugin");
            host.boot().expect("boot lifecycle");
            self.host = Some(host);
            self.cmd_rx = Some(rx);
            return;
        }

        if let Some(rest) =
            text.strip_prefix("I configure ScreenshotPlugin with permission reason \"")
            && let Some(reason) = rest.strip_suffix('"')
        {
            self.permission_reason = Some(reason.to_string());
            return;
        }

        if let Some(rest) =
            text.strip_prefix("bundle metadata includes NSScreenCaptureUsageDescription \"")
            && let Some(expected) = rest.strip_suffix('"')
        {
            let mut host = AppLifecycle::with_target_and_capacity(
                "SnapMeta",
                "dev.draki.snap.meta",
                EngineKind::Iced,
                TargetPlatform::Macos,
                8,
            );
            host.register_plugin(self.build_plugin()).unwrap();
            let merged = host.merged_bundle_metadata();
            assert_eq!(
                merged.macos_info_plist,
                vec![(
                    "NSScreenCaptureUsageDescription".to_string(),
                    expected.to_string(),
                )]
            );
            return;
        }

        panic!("Unhandled BDD step on line {}: {}", step.line, step.text);
    }
}

#[test]
fn bdd_plugin_screenshot_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/plugin_screenshot.feature",
    );
    let feature = parse_feature_file(&path);
    let executed = run_feature::<ScreenshotWorld>(&feature, |world, step| world.exec_step(step));
    assert_eq!(executed, 9, "expected all 9 screenshot BDD scenarios to execute");
}
