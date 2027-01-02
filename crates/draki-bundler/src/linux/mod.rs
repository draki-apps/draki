//! Linux application packager (`.deb`, `.rpm`, `.AppImage`) working cross-platform.

pub mod appimage;
pub mod deb;
pub mod rpm_pkg;

use std::collections::BTreeSet;

use draki_runtime::BundleFormat;

use crate::assets::{encode_png_resized, load_or_generate_icon_rgba};
use crate::error::Result;
use crate::{BundleArtifact, BundleOptions};

/// Produces all requested Linux bundle formats (`.deb`, `.rpm`, `.AppImage`).
pub fn bundle_linux(
    options: &BundleOptions,
    formats: &[BundleFormat],
) -> Result<Vec<BundleArtifact>> {
    crate::validate_bundle_identity(options)?;
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;

    let icon_rgba =
        load_or_generate_icon_rgba(&options.project_dir, options.config.icon.as_deref())?;
    let icon_256 = encode_png_resized(&icon_rgba, 256)?;
    let icon_512 = encode_png_resized(&icon_rgba, 512)?;
    let desktop_entry = render_desktop_entry(options);

    let assets = LinuxPackageAssets {
        desktop_entry: &desktop_entry,
        icon_256: &icon_256,
        icon_512: &icon_512,
    };

    let mut artifacts = Vec::new();
    for &format in formats {
        match format {
            BundleFormat::Deb => {
                let path = deb::build_deb_package(options, &assets)?;
                artifacts.push(BundleArtifact {
                    format: BundleFormat::Deb,
                    path,
                    notes: Vec::new(),
                });
            }
            BundleFormat::Rpm => {
                let path = rpm_pkg::build_rpm_package(options, &assets)?;
                artifacts.push(BundleArtifact {
                    format: BundleFormat::Rpm,
                    path,
                    notes: Vec::new(),
                });
            }
            BundleFormat::AppImage => {
                artifacts.push(appimage::build_appimage(options, &assets)?);
            }
            _ => {}
        }
    }

    Ok(artifacts)
}

/// Pre-rendered shared assets embedded across Linux package formats.
pub struct LinuxPackageAssets<'a> {
    pub desktop_entry: &'a str,
    pub icon_256: &'a [u8],
    pub icon_512: &'a [u8],
}

/// Renders a freedesktop.org `.desktop` entry merging plugin MIME types,
/// URL scheme handlers, and configured file associations.
pub fn render_desktop_entry(options: &BundleOptions) -> String {
    let product_name = desktop_field(&options.config.resolved_product_name(&options.binary_name));
    let comment = desktop_field(&options.config.resolved_description(&options.binary_name));
    let categories = {
        let cleaned: Vec<String> = options
            .config
            .resolved_linux_categories()
            .into_iter()
            .map(|value| desktop_field(&value))
            .map(|value| value.trim().trim_matches(';').trim().to_string())
            .filter(|value| !value.is_empty())
            .collect();
        if cleaned.is_empty() {
            "Utility;".to_string()
        } else {
            format!("{};", cleaned.join(";"))
        }
    };

    let mime_types = collect_linux_mime_types(options);
    let bin = desktop_field(&options.binary_name);
    let exec = desktop_exec(&bin);
    let mut out = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={product_name}\n\
         Comment={comment}\n\
         Exec={exec} %U\n\
         Icon={bin}\n\
         Terminal=false\n\
         Categories={categories}\n",
    );

    if !mime_types.is_empty() {
        out.push_str("MimeType=");
        out.push_str(&mime_types.join(";"));
        out.push_str(";\n");
    }

    out
}

fn desktop_field(value: &str) -> String {
    crate::paths::strip_line_breaks(value)
}

/// Escapes an `Exec=` program token per the freedesktop.org Desktop Entry Specification:
/// wraps in double quotes, escapes `\`, `"`, `$`, and `` ` ``, and doubles `%` to `%%` so literal
/// percent characters in binary names are never misinterpreted as Desktop Entry field codes.
fn desktop_exec(bin: &str) -> String {
    let cleaned = desktop_field(bin);
    let mut out = String::with_capacity(cleaned.len() + 4);
    out.push('"');
    for ch in cleaned.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '`' => out.push_str("\\`"),
            '%' => out.push_str("%%"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub(crate) fn collect_linux_mime_types(options: &BundleOptions) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();

    let mut push = |mime: String| {
        let trimmed = desktop_field(&mime)
            .trim()
            .trim_matches(';')
            .trim()
            .to_string();
        if !trimmed.is_empty() && seen.insert(trimmed.clone()) {
            ordered.push(trimmed);
        }
    };

    for mime in &options.plugin_metadata.linux_mime_types {
        push(mime.clone());
    }
    for scheme in &options.config.url_schemes {
        let cleaned = scheme.trim().trim_end_matches("://");
        if !cleaned.is_empty() {
            push(format!("x-scheme-handler/{cleaned}"));
        }
    }
    for assoc in &options.config.file_associations {
        if let Some(mime) = &assoc.mime_type {
            push(mime.clone());
        }
    }

    ordered
}

pub(crate) fn sanitize_linux_package_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-') {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "draki-app".to_string()
    } else if !trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        format!("draki-{trimmed}")
    } else {
        trimmed
    }
}

pub(crate) fn deb_arch_from_triple(triple: &str) -> &'static str {
    let arch = triple.split('-').next().unwrap_or("");
    match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "armv7" => "armhf",
        "i686" | "i586" => "i386",
        "riscv64gc" | "riscv64" => "riscv64",
        _ => "amd64",
    }
}

pub(crate) fn rpm_arch_from_triple(triple: &str) -> &'static str {
    let arch = triple.split('-').next().unwrap_or("");
    match arch {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        "armv7" => "armv7hl",
        "i686" | "i586" => "i686",
        "riscv64gc" | "riscv64" => "riscv64",
        _ => "x86_64",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_linux_package_name_handles_empty_and_punctuation() {
        assert_eq!(sanitize_linux_package_name(""), "draki-app");
        assert_eq!(sanitize_linux_package_name("---"), "draki-app");
        assert_eq!(sanitize_linux_package_name("   "), "draki-app");
        assert_eq!(sanitize_linux_package_name(".hidden"), "draki-.hidden");
        assert_eq!(sanitize_linux_package_name("My_Cool App!"), "my-cool-app");
    }

    #[test]
    fn desktop_exec_escapes_shell_and_freedesktop_field_codes() {
        assert_eq!(desktop_exec("draki-app"), "\"draki-app\"");
        assert_eq!(desktop_exec("a\"b$c`d%f\\e"), "\"a\\\"b\\$c\\`d%%f\\\\e\"");
    }
}
