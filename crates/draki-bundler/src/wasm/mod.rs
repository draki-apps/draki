//! Static WebAssembly web bundle generator (`bundle/wasm/`).

use std::fs;
use std::path::Path;
use std::process::Command;

use draki_runtime::BundleFormat;

use crate::error::{BundlerError, Result};
use crate::macos::app::copy_path_recursive;
use crate::macos::icon::{encode_png_resized, load_or_generate_icon_rgba};
use crate::runner::find_tool;
use crate::{BundleArtifact, BundleOptions};

/// Builds a self-contained static web bundle under `<out_dir>/wasm/`.
///
/// Copies or binds the compiled `.wasm` module (invoking `wasm-bindgen` and `wasm-opt`
/// automatically when present on PATH), writes `index.html` and PWA `manifest.json`,
/// generates app icons, and copies static assets.
pub fn bundle_wasm(options: &BundleOptions) -> Result<BundleArtifact> {
    let wasm_dir = options.out_dir.join("wasm");
    if wasm_dir.exists() {
        fs::remove_dir_all(&wasm_dir).map_err(|err| BundlerError::io(&wasm_dir, err))?;
    }
    fs::create_dir_all(&wasm_dir).map_err(|err| BundlerError::io(&wasm_dir, err))?;

    let module_stem = options
        .binary_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.replace('-', "_"))
        .unwrap_or_else(|| options.binary_name.replace('-', "_"));

    let mut notes = Vec::new();
    let mut uses_bindgen_js = false;
    let wasm_out_path: std::path::PathBuf;

    let search_paths = options.tool_search_paths.as_deref();
    if let Some(wasm_bindgen) = find_tool("wasm-bindgen", search_paths) {
        let output = Command::new(&wasm_bindgen)
            .args(["--target", "web", "--out-dir"])
            .arg(&wasm_dir)
            .args(["--out-name", &module_stem])
            .arg(&options.binary_path)
            .output()
            .map_err(|err| BundlerError::io(&wasm_bindgen, err))?;

        if output.status.success() && wasm_dir.join(format!("{module_stem}.js")).is_file() {
            uses_bindgen_js = true;
            wasm_out_path = wasm_dir.join(format!("{module_stem}_bg.wasm"));
        } else {
            // Fall back to direct `.wasm` copy if the input binary is not wasm-bindgen annotated.
            wasm_out_path = wasm_dir.join(format!("{module_stem}.wasm"));
            fs::copy(&options.binary_path, &wasm_out_path)
                .map_err(|err| BundlerError::io(&options.binary_path, err))?;
            notes.push("wasm-bindgen skipped (input module is not wasm-bindgen annotated); copied raw .wasm".to_string());
        }
    } else {
        wasm_out_path = wasm_dir.join(format!("{module_stem}.wasm"));
        fs::copy(&options.binary_path, &wasm_out_path)
            .map_err(|err| BundlerError::io(&options.binary_path, err))?;
        notes.push("wasm-bindgen not found on PATH; copied raw .wasm with direct WebAssembly loader".to_string());
    }

    if options.config.wasm.optimize
        && wasm_out_path.is_file()
        && let Some(wasm_opt) = find_tool("wasm-opt", search_paths)
    {
        let output = Command::new(&wasm_opt)
            .args(["-Oz", "-o"])
            .arg(&wasm_out_path)
            .arg(&wasm_out_path)
            .output()
            .map_err(|err| BundlerError::io(&wasm_opt, err))?;
        if !output.status.success() {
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

    if let Some(public_dir) = &options.config.wasm.public_dir {
        let src = resolve_path(&options.project_dir, public_dir);
        if src.is_dir() {
            copy_dir_contents(&src, &wasm_dir)?;
        }
    }
    for res in &options.config.resources {
        let src = resolve_path(&options.project_dir, res);
        let name = src.file_name().ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("resource path has no file name: {}", src.display()),
        })?;
        copy_path_recursive(&src, &wasm_dir.join(name))?;
    }

    let manifest_json = render_pwa_manifest(options)?;
    let manifest_path = wasm_dir.join("manifest.json");
    fs::write(&manifest_path, manifest_json)
        .map_err(|err| BundlerError::io(&manifest_path, err))?;

    let index_html = render_index_html(options, &module_stem, uses_bindgen_js);
    let index_path = wasm_dir.join("index.html");
    fs::write(&index_path, index_html).map_err(|err| BundlerError::io(&index_path, err))?;

    Ok(BundleArtifact {
        format: BundleFormat::Wasm,
        path: wasm_dir,
        notes,
    })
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

fn render_index_html(options: &BundleOptions, module_stem: &str, uses_bindgen_js: bool) -> String {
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
    let boot_script = if uses_bindgen_js {
        format!("import init from './{module_stem}.js';\n      await init();")
    } else {
        format!(
            "const resp = await fetch('./{module_stem}.wasm');\n      const bytes = await resp.arrayBuffer();\n      const {{ instance }} = await WebAssembly.instantiate(bytes, {{}});\n      if (typeof instance.exports._start === 'function') {{ instance.exports._start(); }}"
        )
    };

    if let Some(raw_mount_id) = options
        .config
        .wasm
        .mount_id
        .as_deref()
        .filter(|id| is_safe_canvas_id(id))
    {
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

fn resolve_path(project_dir: &Path, path: &Path) -> std::path::PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        project_dir.join(path)
    }
}

fn copy_dir_contents(src_dir: &Path, dst_dir: &Path) -> Result<()> {
    for entry in fs::read_dir(src_dir).map_err(|err| BundlerError::io(src_dir, err))? {
        let entry = entry.map_err(|err| BundlerError::io(src_dir, err))?;
        copy_path_recursive(&entry.path(), &dst_dir.join(entry.file_name()))?;
    }
    Ok(())
}
