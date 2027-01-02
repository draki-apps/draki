//! Static WebAssembly web bundle generator (`bundle/wasm/`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use draki_runtime::BundleFormat;

use crate::assets::{copy_path_recursive, encode_png_resized, load_or_generate_icon_rgba};
use crate::error::{BundlerError, Result};
use crate::runner::find_tool;
use crate::{BundleArtifact, BundleOptions};

struct RemoveDirGuard(Option<PathBuf>);

impl RemoveDirGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for RemoveDirGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = crate::paths::force_remove_dir_all(&path);
        }
    }
}

/// Builds a self-contained static web bundle under `<out_dir>/wasm/`.
///
/// Requires `wasm-bindgen` (`wasm-bindgen-cli`) on PATH (or `options.tool_search_paths`) to
/// generate JS glue bindings, optionally runs `wasm-opt` when present, writes `index.html` and
/// PWA `manifest.json`, generates app icons, and copies static assets.
pub fn bundle_wasm(options: &BundleOptions) -> Result<BundleArtifact> {
    crate::validate_bundle_identity(options)?;
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;
    if let Some(public_dir) = &options.config.wasm.public_dir {
        crate::codemap::validate_bundle_resources(
            &options.project_dir,
            std::slice::from_ref(public_dir),
        )?;
    }
    let resolved_resources = crate::assets::resolve_bundle_entries(
        &options.project_dir,
        &options.config.resources,
        "resource",
    )?;
    let resolved_public_dir = options
        .config
        .wasm
        .public_dir
        .as_deref()
        .map(|dir| {
            crate::paths::resolve_within_project(&options.project_dir, dir, "wasm.publicDir")
        })
        .transpose()?;
    if let Some(ref pub_dir) = resolved_public_dir
        && pub_dir.exists()
        && !pub_dir.is_dir()
    {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                "wasm.publicDir at {} must be a directory",
                pub_dir.display()
            ),
        });
    }

    let search_paths = options.tool_search_paths.as_deref();
    let Some(wasm_bindgen) = find_tool("wasm-bindgen", search_paths) else {
        return Err(BundlerError::MissingExternalTool {
            tool: "wasm-bindgen".to_string(),
            purpose: "generating WebAssembly JS bindings for the web bundle; install it with `cargo install wasm-bindgen-cli`".to_string(),
        });
    };

    if !options.binary_path.is_file() {
        return Err(BundlerError::MissingBinary {
            path: options.binary_path.clone(),
        });
    }

    let wasm_dir = options.out_dir.join("wasm");
    crate::paths::remove_dir_within(&options.out_dir, &wasm_dir)?;
    fs::create_dir_all(&wasm_dir).map_err(|err| BundlerError::io(&wasm_dir, err))?;
    let mut cleanup = RemoveDirGuard::new(wasm_dir.clone());

    let raw_stem = options
        .binary_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&options.binary_name);
    let module_stem = sanitize_module_stem(raw_stem);

    let mut notes = Vec::new();
    let bindgen_cmd_desc = format!(
        "wasm-bindgen --target web --out-dir {} --out-name {module_stem} {}",
        wasm_dir.display(),
        options.binary_path.display()
    );
    let output = Command::new(&wasm_bindgen)
        .args(["--target", "web", "--out-dir"])
        .arg(&wasm_dir)
        .args(["--out-name", &module_stem])
        .arg(&options.binary_path)
        .output()
        .map_err(|err| BundlerError::io(&wasm_bindgen, err))?;

    let js_out_path = wasm_dir.join(format!("{module_stem}.js"));
    let wasm_out_path = wasm_dir.join(format!("{module_stem}_bg.wasm"));

    if !output.status.success() {
        let stderr_raw = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stderr = if stderr_raw.is_empty() {
            "ensure the .wasm artifact uses wasm-bindgen and your `wasm-bindgen-cli` version matches (`cargo install wasm-bindgen-cli`)".to_string()
        } else {
            format!(
                "{stderr_raw} (ensure `wasm-bindgen-cli` is installed and matches your crate's wasm-bindgen version: `cargo install wasm-bindgen-cli`)"
            )
        };
        return Err(BundlerError::CommandFailed {
            program: bindgen_cmd_desc,
            status: output.status.to_string(),
            stderr,
        });
    }

    if !js_out_path.is_file() || !wasm_out_path.is_file() {
        return Err(BundlerError::CommandFailed {
            program: bindgen_cmd_desc,
            status: output.status.to_string(),
            stderr: format!(
                "wasm-bindgen exited successfully but did not emit expected `{module_stem}.js` and `{module_stem}_bg.wasm`; reinstall or update `wasm-bindgen-cli` (`cargo install wasm-bindgen-cli`)"
            ),
        });
    }

    if options.config.wasm.optimize_enabled()
        && let Some(wasm_opt) = find_tool("wasm-opt", search_paths)
    {
        let opt_tmp = wasm_dir.join(format!("{module_stem}_bg.opt.wasm"));
        let output = Command::new(&wasm_opt)
            .args([
                "-Oz",
                "--enable-bulk-memory",
                "--enable-sign-ext",
                "--enable-nontrapping-float-to-int",
                "--enable-reference-types",
                "-o",
            ])
            .arg(&opt_tmp)
            .arg(&wasm_out_path)
            .output()
            .map_err(|err| BundlerError::io(&wasm_opt, err))?;
        if output.status.success() && opt_tmp.is_file() {
            replace_file_atomic(&opt_tmp, &wasm_out_path)?;
        } else {
            let _ = fs::remove_file(&opt_tmp);
            notes.push(format!(
                "wasm-opt skipped ({})",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
    }

    let rgba = load_or_generate_icon_rgba(&options.project_dir, options.config.icon.as_deref())?;
    let icon_192 = encode_png_resized(&rgba, 192)?;
    let icon_512 = encode_png_resized(&rgba, 512)?;
    fs::write(wasm_dir.join("icon-192.png"), &icon_192)
        .map_err(|err| BundlerError::io(wasm_dir.join("icon-192.png"), err))?;
    fs::write(wasm_dir.join("icon-512.png"), &icon_512)
        .map_err(|err| BundlerError::io(wasm_dir.join("icon-512.png"), err))?;

    if let Some(src) = resolved_public_dir
        && src.is_dir()
    {
        copy_dir_contents(&src, &wasm_dir)?;
    }
    for (name, src) in &resolved_resources {
        copy_path_recursive(src, &wasm_dir.join(name))?;
    }

    let manifest_json = render_pwa_manifest(options)?;
    let manifest_path = wasm_dir.join("manifest.json");
    fs::write(&manifest_path, manifest_json)
        .map_err(|err| BundlerError::io(&manifest_path, err))?;

    let index_html = render_index_html(options, &module_stem);
    let index_path = wasm_dir.join("index.html");
    fs::write(&index_path, index_html).map_err(|err| BundlerError::io(&index_path, err))?;

    cleanup.disarm();
    Ok(BundleArtifact {
        format: BundleFormat::Wasm,
        path: wasm_dir,
        notes,
    })
}

fn replace_file_atomic(from: &Path, to: &Path) -> Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let backup = to.with_extension("wasm.bak");
    if to.exists() {
        fs::rename(to, &backup).map_err(|err| BundlerError::io(to, err))?;
    }
    if let Err(err) = fs::rename(from, to) {
        if backup.exists() {
            let _ = fs::rename(&backup, to);
        }
        return Err(BundlerError::io(to, err));
    }
    let _ = fs::remove_file(backup);
    Ok(())
}

fn render_pwa_manifest(options: &BundleOptions) -> Result<String> {
    let product_name = options.config.resolved_product_name(&options.binary_name);
    let description = options.config.resolved_description(&options.binary_name);
    let theme_color = options
        .config
        .wasm
        .theme_color
        .as_deref()
        .unwrap_or("#0a0a0a");
    let bg_color = options
        .config
        .wasm
        .background_color
        .as_deref()
        .unwrap_or("#0a0a0a");

    let value = serde_json::json!({
        "name": product_name,
        "short_name": product_name,
        "description": description,
        "start_url": "./",
        "display": "standalone",
        "background_color": bg_color,
        "theme_color": theme_color,
        "icons": [
            {
                "src": "./icon-192.png",
                "sizes": "192x192",
                "type": "image/png"
            },
            {
                "src": "./icon-512.png",
                "sizes": "512x512",
                "type": "image/png"
            }
        ]
    });

    Ok(format!("{}\n", serde_json::to_string_pretty(&value)?))
}

fn render_index_html(options: &BundleOptions, module_stem: &str) -> String {
    let raw_title = options
        .config
        .wasm
        .title
        .clone()
        .unwrap_or_else(|| options.config.resolved_product_name(&options.binary_name));
    let title = html_escape(&raw_title);
    let theme_color = html_escape(
        options
            .config
            .wasm
            .theme_color
            .as_deref()
            .unwrap_or("#0a0a0a"),
    );
    let bg_color = html_escape(
        options
            .config
            .wasm
            .background_color
            .as_deref()
            .unwrap_or("#0a0a0a"),
    );
    let safe_module_stem = sanitize_module_stem(module_stem);
    let boot_script = format!("import init from './{safe_module_stem}.js';\n      await init();");

    if let Some(configured_mount_id) = options.config.wasm.mount_id.as_deref() {
        let raw_mount_id = Some(configured_mount_id)
            .filter(|id| is_safe_canvas_id(id))
            .unwrap_or("draki-app");
        let mount_id = html_escape(raw_mount_id);
        return format!(
            "<!doctype html>\n\
             <html lang=\"en\">\n\
               <head>\n\
                 <meta charset=\"utf-8\" />\n\
                 <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" />\n\
                 <meta name=\"theme-color\" content=\"{theme_color}\" />\n\
                 <title>{title}</title>\n\
                 <link rel=\"manifest\" href=\"./manifest.json\" />\n\
                 <link rel=\"icon\" type=\"image/png\" href=\"./icon-192.png\" />\n\
                 <style>\n\
                   html, body {{ margin: 0; padding: 0; width: 100%; min-height: 100%; background: {bg_color}; font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif; }}\n\
                   #{mount_id} {{ width: 100%; min-height: 100vh; }}\n\
                 </style>\n\
               </head>\n\
               <body>\n\
                 <div id=\"{mount_id}\"></div>\n\
                 <script type=\"module\">\n\
                   {boot_script}\n\
                 </script>\n\
               </body>\n\
             </html>\n"
        );
    }

    let raw_canvas_id = options
        .config
        .wasm
        .canvas_id
        .as_deref()
        .filter(|id| is_safe_canvas_id(id))
        .unwrap_or("draki-canvas");
    let canvas_id = html_escape(raw_canvas_id);

    format!(
        "<!doctype html>\n\
         <html lang=\"en\">\n\
           <head>\n\
             <meta charset=\"utf-8\" />\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" />\n\
             <meta name=\"theme-color\" content=\"{theme_color}\" />\n\
             <title>{title}</title>\n\
             <link rel=\"manifest\" href=\"./manifest.json\" />\n\
             <link rel=\"icon\" type=\"image/png\" href=\"./icon-192.png\" />\n\
             <style>\n\
               html, body {{ margin: 0; padding: 0; width: 100%; height: 100%; overflow: hidden; background: {bg_color}; }}\n\
               #{canvas_id} {{ display: block; width: 100vw; height: 100vh; }}\n\
             </style>\n\
           </head>\n\
           <body>\n\
             <canvas id=\"{canvas_id}\"></canvas>\n\
             <script type=\"module\">\n\
               {boot_script}\n\
             </script>\n\
           </body>\n\
         </html>\n"
    )
}

fn sanitize_module_stem(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().all(|c| c == '_') {
        return "draki_app".to_string();
    }
    if out.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        out.insert(0, '_');
    }
    out
}

fn is_safe_canvas_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn copy_dir_contents(src_dir: &Path, dst_dir: &Path) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(src_dir)
        .map_err(|err| BundlerError::io(src_dir, err))?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|err| BundlerError::io(src_dir, err))?;
    entries.sort_by(|a, b| crate::paths::cmp_os_str_deterministic(&a.file_name(), &b.file_name()));
    for entry in entries {
        if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
            continue;
        }
        let child_src = entry.path();
        if crate::codemap::is_forbidden_nested_entry(src_dir, &child_src) {
            continue;
        }
        copy_path_recursive(&child_src, &dst_dir.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BundleConfig, WasmBundleConfig};
    use draki_runtime::{PluginBundleMetadata, TargetPlatform};
    use tempfile::TempDir;

    fn wasm_options(
        tmp: &TempDir,
        wasm_bin: PathBuf,
        tool_search_paths: Option<Vec<PathBuf>>,
    ) -> BundleOptions {
        BundleOptions {
            project_dir: tmp.path().join("project"),
            binary_path: wasm_bin,
            binary_name: "demo-app".to_string(),
            out_dir: tmp.path().join("out"),
            target_triple: "wasm32-unknown-unknown".to_string(),
            target_platform: TargetPlatform::Wasm,
            formats: vec![BundleFormat::Wasm],
            config: BundleConfig::default(),
            plugin_metadata: PluginBundleMetadata::default(),
            no_sign: true,
            emit_updater_manifest: false,
            signing_private_key: None,
            flat_asset_urls: None,
            tool_search_paths,
        }
    }

    #[test]
    fn fails_fast_with_install_instructions_when_wasm_bindgen_is_missing() {
        let tmp = TempDir::new().expect("temp dir");
        let project_dir = tmp.path().join("project");
        fs::create_dir_all(&project_dir).unwrap();
        let wasm_bin = project_dir.join("demo_app.wasm");
        fs::write(&wasm_bin, b"\0asm\x01\x00\x00\x00").unwrap();

        let opts = wasm_options(&tmp, wasm_bin, Some(Vec::new()));
        let err = bundle_wasm(&opts).expect_err("missing wasm-bindgen must fail");
        assert!(matches!(
            err,
            BundlerError::MissingExternalTool { ref tool, ref purpose }
                if tool == "wasm-bindgen" && purpose.contains("cargo install wasm-bindgen-cli")
        ));
        assert!(
            !opts.out_dir.join("wasm").exists(),
            "failed wasm bundle must not create the wasm output directory"
        );
    }

    #[test]
    fn render_index_html_escapes_fields_sanitizes_canvas_and_imports_bindgen_module() {
        let tmp = TempDir::new().expect("temp dir");
        let mut opts = wasm_options(&tmp, tmp.path().join("demo.wasm"), Some(Vec::new()));
        opts.config.wasm = WasmBundleConfig {
            title: Some("<script>alert('x')</script> & \"App\"".to_string()),
            theme_color: Some("\"><img src=x>".to_string()),
            background_color: Some("#000</style><script>bad()</script>".to_string()),
            canvas_id: Some("bad} body{display:none".to_string()),
            mount_id: None,
            public_dir: None,
            optimize: Some(false),
        };

        let html = render_index_html(&opts, "demo_app");
        assert!(html.contains(
            "<title>&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; &amp; &quot;App&quot;</title>"
        ));
        assert!(html.contains("content=\"&quot;&gt;&lt;img src=x&gt;\""));
        assert!(html.contains("background: #000&lt;/style&gt;&lt;script&gt;bad()&lt;/script&gt;;"));
        assert!(html.contains("<canvas id=\"draki-canvas\"></canvas>"));
        assert!(html.contains("import init from './demo_app.js';"));
        assert!(html.contains("await init();"));
        assert!(!html.contains("WebAssembly.instantiate"));
    }

    #[test]
    fn sanitize_module_stem_normalizes_punctuation_digits_and_empty_inputs() {
        assert_eq!(sanitize_module_stem("draki-sample"), "draki_sample");
        assert_eq!(sanitize_module_stem("my.app v2"), "my_app_v2");
        assert_eq!(sanitize_module_stem("123-demo"), "_123_demo");
        assert_eq!(sanitize_module_stem(""), "draki_app");
        assert_eq!(sanitize_module_stem("---"), "draki_app");
        assert_eq!(sanitize_module_stem("a'b;alert(1)"), "a_b_alert_1_");
    }

    #[test]
    fn render_index_html_sanitizes_unsafe_module_stem_for_script_safety() {
        let tmp = TempDir::new().expect("temp dir");
        let opts = wasm_options(&tmp, tmp.path().join("demo.wasm"), Some(Vec::new()));
        let html = render_index_html(&opts, "evil';alert(1)</script><script>\\x");
        assert!(html.contains("import init from './evil__alert_1___script__script__x.js';"));
        assert!(!html.contains("alert(1)"));
        assert!(!html.contains("</script><script>"));
    }

    #[cfg(unix)]
    #[test]
    fn fails_fast_and_cleans_up_when_wasm_bindgen_fails_or_omits_outputs() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = TempDir::new().expect("temp dir");
        let project_dir = tmp.path().join("project");
        fs::create_dir_all(&project_dir).unwrap();
        let wasm_bin = project_dir.join("demo_app.wasm");
        fs::write(&wasm_bin, b"\0asm\x01\x00\x00\x00").unwrap();

        let write_script = |dir_name: &str, body: &str| -> PathBuf {
            let dir = tmp.path().join(dir_name);
            fs::create_dir_all(&dir).unwrap();
            let path = dir.join("wasm-bindgen");
            fs::write(&path, body).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            dir
        };

        let tools_fail = write_script(
            "tools-fail",
            "#!/bin/sh\necho 'schema version mismatch' >&2\nexit 1\n",
        );
        let fail_opts = wasm_options(&tmp, wasm_bin.clone(), Some(vec![tools_fail]));
        let fail_err = bundle_wasm(&fail_opts).expect_err("non-zero wasm-bindgen must fail");
        assert!(matches!(
            fail_err,
            BundlerError::CommandFailed { ref stderr, .. }
                if stderr.contains("schema version mismatch")
                    && stderr.contains("cargo install wasm-bindgen-cli")
        ));
        assert!(!fail_opts.out_dir.join("wasm").exists());

        let tools_empty_err = write_script(
            "tools-empty-err",
            "#!/bin/sh\n\
             out_dir=\"\"\n\
             while [ \"$#\" -gt 0 ]; do\n\
               if [ \"$1\" = \"--out-dir\" ]; then out_dir=\"$2\"; shift 2; else shift; fi\n\
             done\n\
             printf 'partial' > \"$out_dir/partial.tmp\"\n\
             exit 2\n",
        );
        let empty_err_opts = wasm_options(&tmp, wasm_bin.clone(), Some(vec![tools_empty_err]));
        let empty_err =
            bundle_wasm(&empty_err_opts).expect_err("empty-stderr failure must fail and clean up");
        assert!(matches!(
            empty_err,
            BundlerError::CommandFailed { ref stderr, .. }
                if stderr.contains("cargo install wasm-bindgen-cli")
        ));
        assert!(!empty_err_opts.out_dir.join("wasm").exists());

        let tools_js_only = write_script(
            "tools-js-only",
            "#!/bin/sh\n\
             out_dir=\"\"; out_name=\"\"\n\
             while [ \"$#\" -gt 0 ]; do\n\
               case \"$1\" in\n\
                 --out-dir) out_dir=\"$2\"; shift 2 ;;\n\
                 --out-name) out_name=\"$2\"; shift 2 ;;\n\
                 *) shift ;;\n\
               esac\n\
             done\n\
             printf 'export default async function init() {}\\n' > \"$out_dir/$out_name.js\"\n",
        );
        let js_only_opts = wasm_options(&tmp, wasm_bin.clone(), Some(vec![tools_js_only]));
        let js_only_err = bundle_wasm(&js_only_opts).expect_err("js-only output must fail");
        assert!(matches!(
            js_only_err,
            BundlerError::CommandFailed { ref stderr, .. }
                if stderr.contains("demo_app_bg.wasm")
                    && stderr.contains("cargo install wasm-bindgen-cli")
        ));
        assert!(!js_only_opts.out_dir.join("wasm").exists());

        let tools_wasm_only = write_script(
            "tools-wasm-only",
            "#!/bin/sh\n\
             out_dir=\"\"; out_name=\"\"\n\
             while [ \"$#\" -gt 0 ]; do\n\
               case \"$1\" in\n\
                 --out-dir) out_dir=\"$2\"; shift 2 ;;\n\
                 --out-name) out_name=\"$2\"; shift 2 ;;\n\
                 *) shift ;;\n\
               esac\n\
             done\n\
             printf '\\000asm\\001\\000\\000\\000' > \"$out_dir/${out_name}_bg.wasm\"\n",
        );
        let wasm_only_opts = wasm_options(&tmp, wasm_bin, Some(vec![tools_wasm_only]));
        let wasm_only_err = bundle_wasm(&wasm_only_opts).expect_err("wasm-only output must fail");
        assert!(matches!(
            wasm_only_err,
            BundlerError::CommandFailed { ref stderr, .. }
                if stderr.contains("demo_app.js")
                    && stderr.contains("cargo install wasm-bindgen-cli")
        ));
        assert!(!wasm_only_opts.out_dir.join("wasm").exists());
    }

    #[cfg(unix)]
    #[test]
    fn wasm_opt_uses_staging_file_and_preserves_original_on_failure() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = TempDir::new().expect("temp dir");
        let project_dir = tmp.path().join("project");
        let tools_dir = tmp.path().join("tools");
        fs::create_dir_all(&project_dir).unwrap();
        fs::create_dir_all(&tools_dir).unwrap();

        let original_wasm = b"\0asm\x01\x00\x00\x00original";
        let wasm_bin = project_dir.join("demo_app.wasm");
        fs::write(&wasm_bin, original_wasm).unwrap();

        let bindgen = tools_dir.join("wasm-bindgen");
        fs::write(
            &bindgen,
            "#!/bin/sh\n\
             out_dir=\"\"; out_name=\"\"; input=\"\"\n\
             while [ \"$#\" -gt 0 ]; do\n\
               case \"$1\" in\n\
                 --out-dir) out_dir=\"$2\"; shift 2 ;;\n\
                 --out-name) out_name=\"$2\"; shift 2 ;;\n\
                 --target) shift 2 ;;\n\
                 *) input=\"$1\"; shift ;;\n\
               esac\n\
             done\n\
             printf 'export default async function init() {}\\n' > \"$out_dir/$out_name.js\"\n\
             cp \"$input\" \"$out_dir/${out_name}_bg.wasm\"\n",
        )
        .unwrap();
        fs::set_permissions(&bindgen, fs::Permissions::from_mode(0o755)).unwrap();

        let wasm_opt = tools_dir.join("wasm-opt");
        fs::write(
            &wasm_opt,
            "#!/bin/sh\n\
             out=\"\"\n\
             while [ \"$#\" -gt 0 ]; do\n\
               if [ \"$1\" = \"-o\" ]; then out=\"$2\"; shift 2; else shift; fi\n\
             done\n\
             printf 'corrupt' > \"$out\"\n\
             echo 'opt failed' >&2\n\
             exit 1\n",
        )
        .unwrap();
        fs::set_permissions(&wasm_opt, fs::Permissions::from_mode(0o755)).unwrap();

        let mut opts = wasm_options(&tmp, wasm_bin, Some(vec![tools_dir.clone()]));
        opts.config.wasm.optimize = Some(true);
        let artifact = bundle_wasm(&opts).expect("failed wasm-opt should fall back with note");
        assert_eq!(
            fs::read(artifact.path.join("demo_app_bg.wasm")).unwrap(),
            original_wasm
        );
        assert!(!artifact.path.join("demo_app_bg.opt.wasm").exists());
        assert!(artifact.notes.iter().any(|n| n.contains("opt failed")));

        fs::write(
            &wasm_opt,
            "#!/bin/sh\n\
             out=\"\"\n\
             while [ \"$#\" -gt 0 ]; do\n\
               if [ \"$1\" = \"-o\" ]; then out=\"$2\"; shift 2; else shift; fi\n\
             done\n\
             printf '\\000asm\\001\\000\\000\\000opt' > \"$out\"\n",
        )
        .unwrap();
        fs::set_permissions(&wasm_opt, fs::Permissions::from_mode(0o755)).unwrap();

        let ok_artifact = bundle_wasm(&opts).expect("successful wasm-opt should succeed");
        assert_eq!(
            fs::read(ok_artifact.path.join("demo_app_bg.wasm")).unwrap(),
            b"\0asm\x01\x00\x00\x00opt"
        );
        assert!(!ok_artifact.path.join("demo_app_bg.opt.wasm").exists());
        assert!(ok_artifact.notes.is_empty());
    }
}
