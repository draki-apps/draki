//! Windows packager: pure-Rust portable `.zip`, NSIS `.nsi`/`makensis`, and WiX v4 `.wxs`/`wix`.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use aws_lc_rs::digest;
use draki_runtime::BundleFormat;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::error::{BundlerError, Result};
use crate::runner::{arch_from_triple, find_tool};
use crate::{BundleArtifact, BundleOptions};

/// Produces all requested Windows bundle formats (`PortableZip`, `Nsis`, `Msi`).
pub fn bundle_windows(
    options: &BundleOptions,
    formats: &[BundleFormat],
) -> Result<Vec<BundleArtifact>> {
    let mut artifacts = Vec::new();
    for &format in formats {
        match format {
            BundleFormat::PortableZip => {
                let path = build_portable_zip(options)?;
                artifacts.push(BundleArtifact {
                    format: BundleFormat::PortableZip,
                    path,
                    notes: Vec::new(),
                });
            }
            BundleFormat::Nsis => {
                let path = build_nsis_installer(options)?;
                artifacts.push(BundleArtifact {
                    format: BundleFormat::Nsis,
                    path,
                    notes: Vec::new(),
                });
            }
            BundleFormat::Msi => {
                let path = build_msi_installer(options)?;
                artifacts.push(BundleArtifact {
                    format: BundleFormat::Msi,
                    path,
                    notes: Vec::new(),
                });
            }
            _ => {}
        }
    }
    Ok(artifacts)
}

/// Builds a pure-Rust portable `.zip` archive containing `<Product>/<bin>.exe` and resources.
pub fn build_portable_zip(options: &BundleOptions) -> Result<PathBuf> {
    let product_name = options.config.resolved_product_name(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = arch_from_triple(&options.target_triple);
    let exe_name = ensure_exe_suffix(&options.binary_name);

    let zip_dir = options.out_dir.join("zip");
    fs::create_dir_all(&zip_dir).map_err(|err| BundlerError::io(&zip_dir, err))?;
    let zip_path = zip_dir.join(format!("{product_name}_{version}_{arch}.zip"));

    let file = File::create(&zip_path).map_err(|err| BundlerError::io(&zip_path, err))?;
    let mut zip = ZipWriter::new(file);
    let file_opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());

    let bin_bytes =
        fs::read(&options.binary_path).map_err(|err| BundlerError::io(&options.binary_path, err))?;
    zip.start_file(format!("{product_name}/{exe_name}"), file_opts)?;
    zip.write_all(&bin_bytes)
        .map_err(|err| BundlerError::io(&zip_path, err))?;

    let mut sorted_resources: Vec<(String, PathBuf)> =
        Vec::with_capacity(options.config.resources.len());
    for res in &options.config.resources {
        let src = if res.is_absolute() {
            res.clone()
        } else {
            options.project_dir.join(res)
        };
        let name = src.file_name().ok_or_else(|| BundlerError::InvalidConfig {
            message: format!("resource path has no file name: {}", src.display()),
        })?;
        sorted_resources.push((
            format!("{product_name}/{}", name.to_string_lossy()),
            src,
        ));
    }
    sorted_resources.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    for (entry_name, src) in sorted_resources {
        add_path_to_zip(&mut zip, &src, &entry_name, file_opts, &zip_path)?;
    }

    zip.finish()?;
    Ok(zip_path)
}

fn add_path_to_zip(
    zip: &mut ZipWriter<File>,
    src: &Path,
    entry_name: &str,
    file_opts: SimpleFileOptions,
    zip_path: &Path,
) -> Result<()> {
    let meta = fs::metadata(src).map_err(|err| BundlerError::io(src, err))?;
    if meta.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(src)
            .map_err(|err| BundlerError::io(src, err))?
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|err| BundlerError::io(src, err))?;
        entries.sort_by(|a, b| {
            a.file_name()
                .to_string_lossy()
                .cmp(&b.file_name().to_string_lossy())
                .then_with(|| a.file_name().cmp(&b.file_name()))
        });
        for entry in entries {
            let child = format!("{entry_name}/{}", entry.file_name().to_string_lossy());
            add_path_to_zip(zip, &entry.path(), &child, file_opts, zip_path)?;
        }
    } else {
        let bytes = fs::read(src).map_err(|err| BundlerError::io(src, err))?;
        zip.start_file(entry_name, file_opts)?;
        zip.write_all(&bytes)
            .map_err(|err| BundlerError::io(zip_path, err))?;
    }
    Ok(())
}

/// Generates a complete NSIS `.nsi` script including custom URL scheme registry keys
/// from `PluginBundleMetadata::windows_url_schemes` and configured file associations.
pub fn generate_nsis_script(options: &BundleOptions, installer_out: &Path) -> String {
    let raw_product_name = options.config.resolved_product_name(&options.binary_name);
    let product_name = nsis_escape(&raw_product_name);
    let version = nsis_escape(&options.config.resolved_version());
    let publisher = nsis_escape(&options.config.resolved_publisher());
    let identifier = nsis_escape(&options.config.resolved_identifier(&options.binary_name));
    let exe_name = nsis_escape(&ensure_exe_suffix(&options.binary_name));
    let per_machine = options
        .config
        .windows
        .install_mode
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case("perMachine"));

    let (reg_root, install_dir, exec_level) = if per_machine {
        ("HKLM", format!("$PROGRAMFILES64\\{product_name}"), "admin")
    } else {
        (
            "HKCU",
            format!("$LOCALAPPDATA\\Programs\\{product_name}"),
            "user",
        )
    };

    let url_schemes = collect_windows_url_schemes(options);
    let mut url_reg_install = String::new();
    let mut url_reg_uninstall = String::new();
    for scheme in &url_schemes {
        let esc_scheme = nsis_escape(scheme);
        url_reg_install.push_str(&format!(
            "  WriteRegStr {reg_root} \"Software\\Classes\\{esc_scheme}\" \"\" \"URL:{product_name} Protocol\"\n\
             \x20 WriteRegStr {reg_root} \"Software\\Classes\\{esc_scheme}\" \"URL Protocol\" \"\"\n\
             \x20 WriteRegStr {reg_root} \"Software\\Classes\\{esc_scheme}\\DefaultIcon\" \"\" \"$INSTDIR\\{exe_name},0\"\n\
             \x20 WriteRegStr {reg_root} \"Software\\Classes\\{esc_scheme}\\shell\\open\\command\" \"\" '\"$INSTDIR\\{exe_name}\" \"%1\"'\n"
        ));
        url_reg_uninstall.push_str(&format!(
            "  DeleteRegKey {reg_root} \"Software\\Classes\\{esc_scheme}\"\n"
        ));
    }

    let mut assoc_reg_install = String::new();
    let mut assoc_reg_uninstall = String::new();
    for (idx, assoc) in options.config.file_associations.iter().enumerate() {
        let exts: Vec<String> = assoc
            .ext
            .iter()
            .map(|e| e.trim().trim_start_matches('.'))
            .filter(|e| !e.is_empty())
            .map(|e| format!(".{e}"))
            .collect();
        if exts.is_empty() {
            continue;
        }

        let prog_id = format!("{identifier}.assoc.{idx}");
        let type_desc = nsis_escape(
            assoc
                .description
                .as_deref()
                .or(assoc.name.as_deref())
                .unwrap_or(&raw_product_name),
        );

        assoc_reg_install.push_str(&format!(
            "  WriteRegStr {reg_root} \"Software\\Classes\\{prog_id}\" \"\" \"{type_desc}\"\n\
             \x20 WriteRegStr {reg_root} \"Software\\Classes\\{prog_id}\\DefaultIcon\" \"\" \"$INSTDIR\\{exe_name},0\"\n\
             \x20 WriteRegStr {reg_root} \"Software\\Classes\\{prog_id}\\shell\\open\\command\" \"\" '\"$INSTDIR\\{exe_name}\" \"%1\"'\n"
        ));
        assoc_reg_uninstall.push_str(&format!(
            "  DeleteRegKey {reg_root} \"Software\\Classes\\{prog_id}\"\n"
        ));

        for dot_ext in exts {
            let esc_ext = nsis_escape(&dot_ext);
            assoc_reg_install.push_str(&format!(
                "  WriteRegStr {reg_root} \"Software\\Classes\\{esc_ext}\\OpenWithProgids\" \"{prog_id}\" \"\"\n"
            ));
            assoc_reg_uninstall.push_str(&format!(
                "  DeleteRegValue {reg_root} \"Software\\Classes\\{esc_ext}\\OpenWithProgids\" \"{prog_id}\"\n"
            ));
        }
    }

    let mut resource_lines = String::new();
    for res in &options.config.resources {
        let src = if res.is_absolute() {
            res.clone()
        } else {
            options.project_dir.join(res)
        };
        let esc_src = nsis_escape(&src.to_string_lossy());
        if src.is_dir() {
            resource_lines.push_str(&format!("  File /r \"{esc_src}\"\n"));
        } else {
            resource_lines.push_str(&format!("  File \"{esc_src}\"\n"));
        }
    }

    let bin_path_str = nsis_escape(&options.binary_path.to_string_lossy());
    let out_path_str = nsis_escape(&installer_out.to_string_lossy());

    format!(
        "!include \"MUI2.nsh\"\n\
         \n\
         Name \"{product_name} {version}\"\n\
         OutFile \"{out_path_str}\"\n\
         InstallDir \"{install_dir}\"\n\
         RequestExecutionLevel {exec_level}\n\
         Unicode True\n\
         SetCompressor zlib\n\
         \n\
         !insertmacro MUI_PAGE_WELCOME\n\
         !insertmacro MUI_PAGE_DIRECTORY\n\
         !insertmacro MUI_PAGE_INSTFILES\n\
         !insertmacro MUI_PAGE_FINISH\n\
         !insertmacro MUI_UNPAGE_CONFIRM\n\
         !insertmacro MUI_UNPAGE_INSTFILES\n\
         !insertmacro MUI_LANGUAGE \"English\"\n\
         \n\
         Section \"Install\"\n\
           SetOutPath \"$INSTDIR\"\n\
           File \"/oname={exe_name}\" \"{bin_path_str}\"\n\
         {resource_lines}\
           WriteUninstaller \"$INSTDIR\\Uninstall.exe\"\n\
           CreateDirectory \"$SMPROGRAMS\\{product_name}\"\n\
           CreateShortcut \"$SMPROGRAMS\\{product_name}\\{product_name}.lnk\" \"$INSTDIR\\{exe_name}\"\n\
           CreateShortcut \"$DESKTOP\\{product_name}.lnk\" \"$INSTDIR\\{exe_name}\"\n\
           WriteRegStr {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\" \"DisplayName\" \"{product_name}\"\n\
           WriteRegStr {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\" \"DisplayVersion\" \"{version}\"\n\
           WriteRegStr {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\" \"Publisher\" \"{publisher}\"\n\
           WriteRegStr {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\" \"UninstallString\" '\"$INSTDIR\\Uninstall.exe\"'\n\
         {url_reg_install}\
         {assoc_reg_install}\
         SectionEnd\n\
         \n\
         Section \"Uninstall\"\n\
           Delete \"$INSTDIR\\{exe_name}\"\n\
           Delete \"$INSTDIR\\Uninstall.exe\"\n\
           Delete \"$DESKTOP\\{product_name}.lnk\"\n\
           RMDir /r \"$SMPROGRAMS\\{product_name}\"\n\
           RMDir /r \"$INSTDIR\"\n\
           DeleteRegKey {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\"\n\
         {url_reg_uninstall}\
         {assoc_reg_uninstall}\
         SectionEnd\n"
    )
}

/// Writes `<Product>.nsi` and compiles it via `makensis` (returns `MissingExternalTool` if absent).
pub fn build_nsis_installer(options: &BundleOptions) -> Result<PathBuf> {
    let product_name = options.config.resolved_product_name(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = arch_from_triple(&options.target_triple);

    let nsis_dir = options.out_dir.join("nsis");
    fs::create_dir_all(&nsis_dir).map_err(|err| BundlerError::io(&nsis_dir, err))?;

    let installer_path = nsis_dir.join(format!("{product_name}_{version}_{arch}-setup.exe"));
    let script_path = nsis_dir.join(format!("{product_name}.nsi"));
    let script = generate_nsis_script(options, &installer_path);
    fs::write(&script_path, script).map_err(|err| BundlerError::io(&script_path, err))?;

    let Some(makensis) = find_tool("makensis", options.tool_search_paths.as_deref()) else {
        return Err(BundlerError::MissingExternalTool {
            tool: "makensis".to_string(),
            purpose: format!(
                "compiling NSIS installer script generated at {}",
                script_path.display()
            ),
        });
    };

    let output = Command::new(&makensis)
        .args(["-NOCD"])
        .arg(&script_path)
        .output()
        .map_err(|err| BundlerError::io(&makensis, err))?;

    if !output.status.success() {
        return Err(BundlerError::CommandFailed {
            program: format!("makensis -NOCD {}", script_path.display()),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    Ok(installer_path)
}

/// Generates a WiX v4 `.wxs` installer manifest for MSI packaging.
pub fn generate_wix_manifest(options: &BundleOptions) -> String {
    let product_name = xml_escape(&options.config.resolved_product_name(&options.binary_name));
    let version = xml_escape(&normalize_msi_version(&options.config.resolved_version()));
    let publisher = xml_escape(&options.config.resolved_publisher());
    let identifier = options.config.resolved_identifier(&options.binary_name);
    let esc_id = xml_escape(&identifier);
    let upgrade_code = xml_escape(
        &options
            .config
            .windows
            .upgrade_code
            .clone()
            .unwrap_or_else(|| deterministic_guid(&format!("draki-upgrade:{identifier}"))),
    );
    let exe_name = xml_escape(&ensure_exe_suffix(&options.binary_name));
    let bin_src = xml_escape(&options.binary_path.to_string_lossy());

    let per_machine = options
        .config
        .windows
        .install_mode
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case("perMachine"));

    let (scope_attr, standard_dir, reg_root) = if per_machine {
        (" Scope=\"perMachine\"", "ProgramFiles64Folder", "HKLM")
    } else {
        (" Scope=\"perUser\"", "LocalAppDataFolder", "HKCU")
    };

    let (file_key_path, per_user_xml) = if per_machine {
        (" KeyPath=\"yes\"", String::new())
    } else {
        (
            "",
            format!(
                "          <RegistryValue Root=\"HKCU\" Key=\"Software\\{publisher}\\{esc_id}\" Name=\"Installed\" Type=\"integer\" Value=\"1\" KeyPath=\"yes\" />\n\
                 \x20         <RemoveFolder Id=\"RemoveInstallFolder\" On=\"uninstall\" />\n"
            ),
        )
    };

    let mut registry_xml = String::new();
    for scheme in collect_windows_url_schemes(options) {
        let esc = xml_escape(&scheme);
        registry_xml.push_str(&format!(
            "          <RegistryKey Root=\"{reg_root}\" Key=\"Software\\Classes\\{esc}\">\n\
             \x20           <RegistryValue Type=\"string\" Value=\"URL:{product_name} Protocol\" />\n\
             \x20           <RegistryValue Type=\"string\" Name=\"URL Protocol\" Value=\"\" />\n\
             \x20           <RegistryKey Key=\"shell\\open\\command\">\n\
             \x20             <RegistryValue Type=\"string\" Value=\"&quot;[#MainExecutable]&quot; &quot;%1&quot;\" />\n\
             \x20           </RegistryKey>\n\
             \x20         </RegistryKey>\n"
        ));
    }

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <Wix xmlns=\"http://wixtoolset.org/schemas/v4/wxs\">\n\
           <Package Name=\"{product_name}\" Manufacturer=\"{publisher}\" Version=\"{version}\" UpgradeCode=\"{upgrade_code}\"{scope_attr}>\n\
             <MajorUpgrade DowngradeErrorMessage=\"A newer version of [ProductName] is already installed.\" />\n\
             <MediaTemplate EmbedCab=\"yes\" />\n\
             <StandardDirectory Id=\"{standard_dir}\">\n\
               <Directory Id=\"INSTALLFOLDER\" Name=\"{product_name}\">\n\
                 <Component Id=\"MainExecutableComponent\" Guid=\"*\">\n\
                   <File Id=\"MainExecutable\" Name=\"{exe_name}\" Source=\"{bin_src}\"{file_key_path} />\n\
         {per_user_xml}\
         {registry_xml}\
                 </Component>\n\
               </Directory>\n\
             </StandardDirectory>\n\
             <Feature Id=\"MainFeature\" Title=\"{product_name}\" Level=\"1\">\n\
               <ComponentRef Id=\"MainExecutableComponent\" />\n\
             </Feature>\n\
           </Package>\n\
         </Wix>\n"
    )
}

/// Writes `<Product>.wxs` and builds `<Product>_<ver>_<arch>.msi` via WiX v4 (`wix`).
pub fn build_msi_installer(options: &BundleOptions) -> Result<PathBuf> {
    let product_name = options.config.resolved_product_name(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = arch_from_triple(&options.target_triple);

    let msi_dir = options.out_dir.join("msi");
    fs::create_dir_all(&msi_dir).map_err(|err| BundlerError::io(&msi_dir, err))?;

    let wxs_path = msi_dir.join(format!("{product_name}.wxs"));
    let msi_path = msi_dir.join(format!("{product_name}_{version}_{arch}.msi"));
    fs::write(&wxs_path, generate_wix_manifest(options))
        .map_err(|err| BundlerError::io(&wxs_path, err))?;

    let Some(wix) = find_tool("wix", options.tool_search_paths.as_deref()) else {
        return Err(BundlerError::MissingExternalTool {
            tool: "wix".to_string(),
            purpose: format!(
                "compiling WiX v4 MSI manifest generated at {}",
                wxs_path.display()
            ),
        });
    };

    let output = Command::new(&wix)
        .args(["build", "-o"])
        .arg(&msi_path)
        .arg(&wxs_path)
        .output()
        .map_err(|err| BundlerError::io(&wix, err))?;
    if !output.status.success() {
        return Err(BundlerError::CommandFailed {
            program: format!("wix build {}", wxs_path.display()),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(msi_path)
}

fn collect_windows_url_schemes(options: &BundleOptions) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for scheme in options
        .plugin_metadata
        .windows_url_schemes
        .iter()
        .chain(options.config.url_schemes.iter())
    {
        let cleaned = scheme.trim().trim_end_matches("://").to_string();
        if !cleaned.is_empty() && seen.insert(cleaned.clone()) {
            out.push(cleaned);
        }
    }
    out
}

fn ensure_exe_suffix(bin_name: &str) -> String {
    if bin_name.to_ascii_lowercase().ends_with(".exe") {
        bin_name.to_string()
    } else {
        format!("{bin_name}.exe")
    }
}

fn normalize_msi_version(version: &str) -> String {
    let core = version.split(['-', '+']).next().unwrap_or("0.1.0");
    let parts: Vec<u32> = core
        .split('.')
        .take(3)
        .map(|part| part.parse::<u32>().unwrap_or(0))
        .collect();
    let major = parts.first().copied().unwrap_or(0).min(255);
    let minor = parts.get(1).copied().unwrap_or(1).min(255);
    let patch = parts.get(2).copied().unwrap_or(0).min(65_535);
    format!("{major}.{minor}.{patch}")
}

fn deterministic_guid(seed: &str) -> String {
    let hash = digest::digest(&digest::SHA256, seed.as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&hash.as_ref()[..16]);
    b[6] = (b[6] & 0x0F) | 0x50; // version 5 style
    b[8] = (b[8] & 0x3F) | 0x80; // RFC 4122 variant
    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15]
    )
}

fn nsis_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '$' => out.push_str("$$"),
            '"' => out.push_str("$\\\""),
            '\r' => out.push_str("$\\r"),
            '\n' => out.push_str("$\\n"),
            '\t' => out.push_str("$\\t"),
            _ => out.push(ch),
        }
    }
    out
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
