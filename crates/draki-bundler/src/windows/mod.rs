//! Windows packager: pure-Rust streaming portable `.zip`, NSIS `.nsi`/`makensis`, and WiX v4 `.wxs`/`wix`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use aws_lc_rs::digest;
use draki_runtime::BundleFormat;
use flate2::{Compression, Crc};

use crate::error::{BundlerError, Result};
use crate::rsyncable::RsyncableDeflateWriter;
use crate::runner::{arch_from_triple, find_tool};
use crate::{BundleArtifact, BundleOptions};

const ZIP_STREAM_BUF_CAPACITY: usize = 64 * 1024;

/// Produces all requested Windows bundle formats (`PortableZip`, `Nsis`, `Msi`).
pub fn bundle_windows(
    options: &BundleOptions,
    formats: &[BundleFormat],
) -> Result<Vec<BundleArtifact>> {
    crate::validate_bundle_identity(options)?;
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;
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

/// Deterministic MS-DOS date/time matching `zip::DateTime::default()` (`1980-01-01 00:00:00`).
const DETERMINISTIC_DOS_TIME: u16 = 0x0000;
const DETERMINISTIC_DOS_DATE: u16 = 0x0021;
const ZIP_VERSION_DEFLATE: u16 = 20;
const ZIP_METHOD_DEFLATE: u16 = 8;
const ZIP_FLAG_UTF8: u16 = 1 << 11;
const PKZIP32_MAX_U32: u64 = (u32::MAX - 1) as u64;
const PKZIP32_MAX_U16: usize = (u16::MAX - 1) as usize;

fn checked_pkzip32_u32(val: u64, context: &str) -> Result<u32> {
    if val > PKZIP32_MAX_U32 {
        return Err(BundlerError::InvalidConfig {
            message: format!("{context} ({val}) reaches 4 GiB PKZIP32/ZIP64 sentinel limit"),
        });
    }
    Ok(val as u32)
}

fn checked_pkzip32_u16(val: usize, context: &str) -> Result<u16> {
    if val > PKZIP32_MAX_U16 {
        return Err(BundlerError::InvalidConfig {
            message: format!("{context} ({val}) reaches 65535 PKZIP32/ZIP64 sentinel limit"),
        });
    }
    Ok(val as u16)
}

struct CountingWriter<'a, W> {
    inner: &'a mut W,
    written: u64,
}

impl<W: Write> Write for CountingWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct RsyncableZipCentralEntry {
    name_bytes: Vec<u8>,
    flags: u16,
    crc32: u32,
    compressed_size: u32,
    uncompressed_size: u32,
    local_header_offset: u32,
}

/// Deterministic streaming PKZIP writer compressing every entry with [`RsyncableDeflateWriter`]
/// and patching the 12-byte `(crc32, compressed_size, uncompressed_size)` Local File Header tuple
/// via [`Seek`] without buffering uncompressed or compressed entry payloads in heap memory.
struct RsyncableZipWriter<W: Write + Seek> {
    writer: W,
    offset: u64,
    entries: Vec<RsyncableZipCentralEntry>,
}

impl<W: Write + Seek> RsyncableZipWriter<W> {
    fn new(writer: W) -> Self {
        Self {
            writer,
            offset: 0,
            entries: Vec::new(),
        }
    }

    #[cfg(test)]
    fn write_file_entry(
        &mut self,
        entry_name: &str,
        raw_bytes: &[u8],
        zip_path: &Path,
    ) -> Result<()> {
        self.write_reader_entry(entry_name, &mut std::io::Cursor::new(raw_bytes), zip_path)
    }

    fn write_reader_entry(
        &mut self,
        entry_name: &str,
        reader: &mut dyn Read,
        zip_path: &Path,
    ) -> Result<()> {
        let normalized_name = if entry_name.contains('\\') {
            std::borrow::Cow::Owned(entry_name.replace('\\', "/"))
        } else {
            std::borrow::Cow::Borrowed(entry_name)
        };
        let name_bytes = normalized_name.as_bytes();
        let name_len = checked_pkzip32_u16(
            name_bytes.len(),
            &format!("ZIP entry path length for {normalized_name}"),
        )?;
        let local_header_offset = checked_pkzip32_u32(
            self.offset,
            &format!("ZIP archive offset at {normalized_name}"),
        )?;
        let flags = if normalized_name.is_ascii() {
            0
        } else {
            ZIP_FLAG_UTF8
        };

        let mut lfh = [0u8; 30];
        lfh[0..4].copy_from_slice(&0x0403_4b50u32.to_le_bytes());
        lfh[4..6].copy_from_slice(&ZIP_VERSION_DEFLATE.to_le_bytes());
        lfh[6..8].copy_from_slice(&flags.to_le_bytes());
        lfh[8..10].copy_from_slice(&ZIP_METHOD_DEFLATE.to_le_bytes());
        lfh[10..12].copy_from_slice(&DETERMINISTIC_DOS_TIME.to_le_bytes());
        lfh[12..14].copy_from_slice(&DETERMINISTIC_DOS_DATE.to_le_bytes());
        lfh[26..28].copy_from_slice(&name_len.to_le_bytes());
        lfh[28..30].copy_from_slice(&0u16.to_le_bytes());

        self.write_raw(&lfh, zip_path)?;
        self.write_raw(name_bytes, zip_path)?;

        let mut crc = Crc::new();
        let mut uncompressed_len = 0u64;
        let compressed_len = {
            let counting = CountingWriter {
                inner: &mut self.writer,
                written: 0,
            };
            let mut deflate = RsyncableDeflateWriter::new(counting, Compression::default());
            let mut chunk = [0u8; ZIP_STREAM_BUF_CAPACITY];
            loop {
                let n = reader
                    .read(&mut chunk)
                    .map_err(|err| BundlerError::io(zip_path, err))?;
                if n == 0 {
                    break;
                }
                uncompressed_len = uncompressed_len.saturating_add(n as u64);
                checked_pkzip32_u32(
                    uncompressed_len,
                    &format!("ZIP entry size for {normalized_name}"),
                )?;
                crc.update(&chunk[..n]);
                deflate
                    .write_all(&chunk[..n])
                    .map_err(|err| BundlerError::io(zip_path, err))?;
            }
            let finished = deflate
                .finish()
                .map_err(|err| BundlerError::io(zip_path, err))?;
            finished.written
        };

        self.offset += compressed_len;
        let uncompressed_size = checked_pkzip32_u32(
            uncompressed_len,
            &format!("ZIP entry size for {normalized_name}"),
        )?;
        let compressed_size = checked_pkzip32_u32(
            compressed_len,
            &format!("compressed ZIP entry size for {normalized_name}"),
        )?;
        let crc32 = crc.sum();

        let mut descriptor_patch = [0u8; 12];
        descriptor_patch[0..4].copy_from_slice(&crc32.to_le_bytes());
        descriptor_patch[4..8].copy_from_slice(&compressed_size.to_le_bytes());
        descriptor_patch[8..12].copy_from_slice(&uncompressed_size.to_le_bytes());

        self.writer
            .seek(SeekFrom::Start(u64::from(local_header_offset) + 14))
            .map_err(|err| BundlerError::io(zip_path, err))?;
        self.writer
            .write_all(&descriptor_patch)
            .map_err(|err| BundlerError::io(zip_path, err))?;
        self.writer
            .seek(SeekFrom::Start(self.offset))
            .map_err(|err| BundlerError::io(zip_path, err))?;

        self.entries.push(RsyncableZipCentralEntry {
            name_bytes: name_bytes.to_vec(),
            flags,
            crc32,
            compressed_size,
            uncompressed_size,
            local_header_offset,
        });
        Ok(())
    }

    fn finish(mut self, zip_path: &Path) -> Result<()> {
        let entry_count = checked_pkzip32_u16(self.entries.len(), "ZIP archive entry count")?;
        let cd_offset = checked_pkzip32_u32(self.offset, "ZIP central directory offset")?;

        let entries = std::mem::take(&mut self.entries);
        for entry in &entries {
            let name_len = entry.name_bytes.len() as u16;
            let mut cdh = [0u8; 46];
            cdh[0..4].copy_from_slice(&0x0201_4b50u32.to_le_bytes());
            cdh[4..6].copy_from_slice(&ZIP_VERSION_DEFLATE.to_le_bytes());
            cdh[6..8].copy_from_slice(&ZIP_VERSION_DEFLATE.to_le_bytes());
            cdh[8..10].copy_from_slice(&entry.flags.to_le_bytes());
            cdh[10..12].copy_from_slice(&ZIP_METHOD_DEFLATE.to_le_bytes());
            cdh[12..14].copy_from_slice(&DETERMINISTIC_DOS_TIME.to_le_bytes());
            cdh[14..16].copy_from_slice(&DETERMINISTIC_DOS_DATE.to_le_bytes());
            cdh[16..20].copy_from_slice(&entry.crc32.to_le_bytes());
            cdh[20..24].copy_from_slice(&entry.compressed_size.to_le_bytes());
            cdh[24..28].copy_from_slice(&entry.uncompressed_size.to_le_bytes());
            cdh[28..30].copy_from_slice(&name_len.to_le_bytes());
            cdh[42..46].copy_from_slice(&entry.local_header_offset.to_le_bytes());

            self.write_raw(&cdh, zip_path)?;
            self.write_raw(&entry.name_bytes, zip_path)?;
        }

        let cd_size = checked_pkzip32_u32(
            self.offset - u64::from(cd_offset),
            "ZIP central directory size",
        )?;

        let mut eocd = [0u8; 22];
        eocd[0..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
        eocd[8..10].copy_from_slice(&entry_count.to_le_bytes());
        eocd[10..12].copy_from_slice(&entry_count.to_le_bytes());
        eocd[12..16].copy_from_slice(&cd_size.to_le_bytes());
        eocd[16..20].copy_from_slice(&cd_offset.to_le_bytes());

        self.write_raw(&eocd, zip_path)?;
        self.writer
            .flush()
            .map_err(|err| BundlerError::io(zip_path, err))?;
        Ok(())
    }

    fn write_raw(&mut self, bytes: &[u8], zip_path: &Path) -> Result<()> {
        self.writer
            .write_all(bytes)
            .map_err(|err| BundlerError::io(zip_path, err))?;
        self.offset += bytes.len() as u64;
        Ok(())
    }
}

/// Builds a pure-Rust portable `.zip` archive containing external resources first and
/// `<Product>/<bin>.exe` last, streaming every entry via [`RsyncableDeflateWriter`].
pub fn build_portable_zip(options: &BundleOptions) -> Result<PathBuf> {
    crate::validate_bundle_identity(options)?;
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;
    let resolved_resources = crate::assets::resolve_bundle_entries(
        &options.project_dir,
        &options.config.resources,
        "resource",
    )?;
    if !options.binary_path.is_file() {
        return Err(BundlerError::MissingBinary {
            path: options.binary_path.clone(),
        });
    }

    let product_name = options.config.resolved_product_name(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = arch_from_triple(&options.target_triple);
    let exe_name = ensure_exe_suffix(&options.binary_name);

    let zip_dir = options.out_dir.join("zip");
    fs::create_dir_all(&zip_dir).map_err(|err| BundlerError::io(&zip_dir, err))?;
    let zip_path = zip_dir.join(format!("{product_name}_{version}_{arch}.zip"));

    let file = File::create(&zip_path).map_err(|err| BundlerError::io(&zip_path, err))?;
    let mut zip = RsyncableZipWriter::new(BufWriter::with_capacity(ZIP_STREAM_BUF_CAPACITY, file));

    for (name, src) in &resolved_resources {
        let entry_name = format!("{product_name}/{}", name.to_string_lossy());
        add_path_to_zip(&mut zip, src, &entry_name, &zip_path)?;
    }

    let mut bin_file = File::open(&options.binary_path)
        .map_err(|err| BundlerError::io(&options.binary_path, err))?;
    zip.write_reader_entry(
        &format!("{product_name}/{exe_name}"),
        &mut bin_file,
        &zip_path,
    )?;

    zip.finish(&zip_path)?;
    Ok(zip_path)
}

fn add_path_to_zip<W: Write + Seek>(
    zip: &mut RsyncableZipWriter<W>,
    src: &Path,
    entry_name: &str,
    zip_path: &Path,
) -> Result<()> {
    let root = walk_root(src);
    add_path_to_zip_inner(zip, src, entry_name, zip_path, &root, &mut Vec::new())
}

fn add_path_to_zip_inner<W: Write + Seek>(
    zip: &mut RsyncableZipWriter<W>,
    src: &Path,
    entry_name: &str,
    zip_path: &Path,
    root: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<()> {
    use crate::paths::{ClassifiedPath, classify_within, cmp_os_str_deterministic};
    match classify_within(root, src, stack)? {
        ClassifiedPath::Dir => {
            let mut entries: Vec<_> = fs::read_dir(src)
                .map_err(|err| BundlerError::io(src, err))?
                .collect::<io::Result<Vec<_>>>()
                .map_err(|err| BundlerError::io(src, err))?;
            entries.sort_by(|a, b| cmp_os_str_deterministic(&a.file_name(), &b.file_name()));
            for entry in entries {
                if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
                    continue;
                }
                let child_src = entry.path();
                if crate::codemap::is_forbidden_nested_entry(root, &child_src) {
                    continue;
                }
                let child = format!("{entry_name}/{}", entry.file_name().to_string_lossy());
                add_path_to_zip_inner(zip, &child_src, &child, zip_path, root, stack)?;
            }
            stack.pop();
        }
        ClassifiedPath::File => {
            stack.pop();
            let mut file = File::open(src).map_err(|err| BundlerError::io(src, err))?;
            zip.write_reader_entry(entry_name, &mut file, zip_path)?;
        }
        ClassifiedPath::Symlink {
            link_target,
            resolved,
        } => {
            if !crate::codemap::is_forbidden_symlink_within(root, &link_target, &resolved) {
                add_path_to_zip_inner(zip, &resolved, entry_name, zip_path, root, stack)?;
            }
        }
    }
    Ok(())
}

fn walk_root(src: &Path) -> PathBuf {
    match fs::symlink_metadata(src) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => src.to_path_buf(),
        _ => src.parent().unwrap_or(src).to_path_buf(),
    }
}

/// Generates a complete NSIS `.nsi` script including custom URL scheme registry keys
/// from `PluginBundleMetadata::windows_url_schemes` and configured file associations.
pub fn generate_nsis_script(options: &BundleOptions, installer_out: &Path) -> String {
    let staged_icon = resolve_or_stage_windows_icon_for_manifest(options, "nsis");
    generate_nsis_script_with_icon(options, installer_out, staged_icon.as_deref())
}

fn generate_nsis_script_with_icon(
    options: &BundleOptions,
    installer_out: &Path,
    staged_icon: Option<&Path>,
) -> String {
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
    let mut seen_exts = BTreeSet::new();
    for (idx, assoc) in options.config.file_associations.iter().enumerate() {
        let mut exts = Vec::new();
        for raw_ext in &assoc.ext {
            if let Some(cleaned) = sanitize_wix_extension(raw_ext)
                && seen_exts.insert(cleaned.to_ascii_lowercase())
            {
                exts.push(format!(".{cleaned}"));
            }
        }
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

    let mut sorted_nsis_resources: Vec<(String, PathBuf)> = Vec::new();
    let mut seen_nsis_sources = BTreeSet::new();
    for res in &options.config.resources {
        let candidate = if res.is_absolute() {
            res.strip_prefix(&options.project_dir).unwrap_or(res)
        } else {
            res.as_path()
        };
        if crate::codemap::is_forbidden_bundle_resource(candidate) {
            continue;
        }
        let Ok(src) = crate::paths::resolve_within_project(&options.project_dir, res, "resource")
        else {
            continue;
        };
        if src
            .file_name()
            .is_some_and(crate::paths::is_macos_metadata_junk)
        {
            continue;
        }
        if fs::read_link(&src)
            .ok()
            .is_some_and(|target| crate::codemap::is_forbidden_bundle_resource(&target))
        {
            continue;
        }
        if !seen_nsis_sources.insert(src.clone()) {
            continue;
        }
        let sort_key = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| src.to_string_lossy().into_owned());
        sorted_nsis_resources.push((sort_key, src));
    }
    sorted_nsis_resources.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut resource_lines = String::new();
    for (_, src) in sorted_nsis_resources {
        let esc_src = nsis_host_path(&src);
        if src.is_dir() {
            resource_lines.push_str(&format!(
                "  File /r /x \".draki\" /x \"*.draki-codemap.json\" /x \"*.draki-codemap.json.sha256\" \"{esc_src}\"\n"
            ));
        } else {
            resource_lines.push_str(&format!("  File \"{esc_src}\"\n"));
        }
    }

    let bin_path_str = nsis_host_path(&options.binary_path);
    let out_path_str = nsis_host_path(installer_out);
    let (mui_icon_defines, display_icon_reg) = match staged_icon {
        Some(ico_path) => {
            let esc_ico = nsis_host_path(ico_path);
            (
                format!(
                    "!define MUI_ICON \"{esc_ico}\"\n\
                         !define MUI_UNICON \"{esc_ico}\"\n"
                ),
                format!(
                    "  WriteRegStr {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\" \"DisplayIcon\" \"$INSTDIR\\{exe_name},0\"\n"
                ),
            )
        }
        None => (String::new(), String::new()),
    };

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
         {mui_icon_defines}\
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
         {resource_lines}\
           File \"/oname={exe_name}\" \"{bin_path_str}\"\n\
           WriteUninstaller \"$INSTDIR\\Uninstall.exe\"\n\
           CreateDirectory \"$SMPROGRAMS\\{product_name}\"\n\
           CreateShortcut \"$SMPROGRAMS\\{product_name}\\{product_name}.lnk\" \"$INSTDIR\\{exe_name}\"\n\
           CreateShortcut \"$DESKTOP\\{product_name}.lnk\" \"$INSTDIR\\{exe_name}\"\n\
           WriteRegStr {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\" \"DisplayName\" \"{product_name}\"\n\
           WriteRegStr {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\" \"DisplayVersion\" \"{version}\"\n\
           WriteRegStr {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\" \"Publisher\" \"{publisher}\"\n\
           WriteRegStr {reg_root} \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{identifier}\" \"UninstallString\" '\"$INSTDIR\\Uninstall.exe\"'\n\
         {display_icon_reg}\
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
    crate::validate_bundle_identity(options)?;
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;
    crate::assets::resolve_bundle_entries(
        &options.project_dir,
        &options.config.resources,
        "resource",
    )?;

    let product_name = options.config.resolved_product_name(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = arch_from_triple(&options.target_triple);

    let nsis_dir = options.out_dir.join("nsis");
    fs::create_dir_all(&nsis_dir).map_err(|err| BundlerError::io(&nsis_dir, err))?;

    let staged_icon = if let Some(icon_rel) = options.config.icon.as_deref() {
        let resolved = crate::assets::resolve_validated_icon_file(&options.project_dir, icon_rel)?;
        let ico_bytes = crate::assets::build_ico_bytes(&options.project_dir, Some(icon_rel))?;
        if resolved
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ico"))
        {
            Some(resolved)
        } else {
            let ico_path = nsis_dir.join("icon.ico");
            fs::write(&ico_path, ico_bytes).map_err(|err| BundlerError::io(&ico_path, err))?;
            Some(ico_path)
        }
    } else {
        None
    };

    let installer_path = nsis_dir.join(format!("{product_name}_{version}_{arch}-setup.exe"));
    let script_path = nsis_dir.join(format!("{product_name}.nsi"));
    let script = generate_nsis_script_with_icon(options, &installer_path, staged_icon.as_deref());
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

fn resolve_or_stage_windows_icon_for_manifest(
    options: &BundleOptions,
    subdir: &str,
) -> Option<PathBuf> {
    let icon_rel = options.config.icon.as_deref()?;
    let src = crate::assets::resolve_validated_icon_file(&options.project_dir, icon_rel).ok()?;
    let bytes = crate::assets::build_ico_bytes(&options.project_dir, Some(icon_rel)).ok()?;
    if src
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ico"))
    {
        return Some(src);
    }
    let staged_dir = options.out_dir.join(subdir);
    let staged_ico = staged_dir.join("icon.ico");
    fs::create_dir_all(&staged_dir).ok()?;
    fs::write(&staged_ico, bytes).ok()?;
    Some(staged_ico)
}

/// Generates a WiX v4 `.wxs` installer manifest for MSI packaging, including custom URL schemes,
/// configured file associations, `bundle.icon` (`ProductIcon` / `ARPPRODUCTICON`), and bundled resource files.
pub fn generate_wix_manifest(options: &BundleOptions) -> String {
    let icon_path = resolve_or_stage_windows_icon_for_manifest(options, "msi");
    generate_wix_manifest_with_icon(options, icon_path.as_deref())
}

fn generate_wix_manifest_with_icon(options: &BundleOptions, staged_icon: Option<&Path>) -> String {
    let raw_product_name = options.config.resolved_product_name(&options.binary_name);
    let product_name = xml_escape(&raw_product_name);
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
    let raw_exe_name = ensure_exe_suffix(&options.binary_name);
    let exe_name = xml_escape(&raw_exe_name);
    let bin_src = xml_escape(&options.binary_path.to_string_lossy());

    let icon_xml = match staged_icon {
        Some(ico_path) => {
            let esc_ico = xml_escape(&ico_path.to_string_lossy());
            format!(
                "    <Icon Id=\"ProductIcon\" SourceFile=\"{esc_ico}\" />\n\
                 \x20   <Property Id=\"ARPPRODUCTICON\" Value=\"ProductIcon\" />\n"
            )
        }
        None => String::new(),
    };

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

    let main_component_guid = if per_machine {
        "*".to_string()
    } else {
        deterministic_guid(&format!("draki-component:{identifier}:main"))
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

    let file_assoc_xml =
        render_wix_file_associations(options, &identifier, &raw_product_name, per_machine);

    let resource_tree =
        collect_wix_resource_tree(options, &raw_exe_name, false).unwrap_or_default();
    let mut render_state = WixResourceRenderState {
        per_machine,
        raw_identifier: identifier,
        reg_key_prefix: format!("Software\\{publisher}\\{esc_id}\\Resources"),
        next_component_idx: 0,
        next_dir_idx: 0,
        component_refs: vec!["MainExecutableComponent".to_string()],
        out: String::new(),
    };
    render_state.render_dir_contents(&resource_tree, "", 8, None);

    let mut feature_refs_xml = String::new();
    for comp_id in &render_state.component_refs {
        feature_refs_xml.push_str(&format!("      <ComponentRef Id=\"{comp_id}\" />\n"));
    }

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <Wix xmlns=\"http://wixtoolset.org/schemas/v4/wxs\">\n\
           <Package Name=\"{product_name}\" Manufacturer=\"{publisher}\" Version=\"{version}\" UpgradeCode=\"{upgrade_code}\"{scope_attr}>\n\
             <MajorUpgrade DowngradeErrorMessage=\"A newer version of [ProductName] is already installed.\" />\n\
             <MediaTemplate EmbedCab=\"yes\" />\n\
         {icon_xml}\
             <StandardDirectory Id=\"{standard_dir}\">\n\
               <Directory Id=\"INSTALLFOLDER\" Name=\"{product_name}\">\n\
                 <Component Id=\"MainExecutableComponent\" Guid=\"{main_component_guid}\">\n\
                   <File Id=\"MainExecutable\" Name=\"{exe_name}\" Source=\"{bin_src}\"{file_key_path} />\n\
         {per_user_xml}\
         {registry_xml}\
         {file_assoc_xml}\
                 </Component>\n\
         {}\
               </Directory>\n\
             </StandardDirectory>\n\
             <Feature Id=\"MainFeature\" Title=\"{product_name}\" Level=\"1\">\n\
         {feature_refs_xml}\
             </Feature>\n\
           </Package>\n\
         </Wix>\n",
        render_state.out
    )
}

#[derive(Default)]
struct WixDirNode {
    files: BTreeMap<String, (String, PathBuf)>,
    subdirs: BTreeMap<String, (String, WixDirNode)>,
}

impl WixDirNode {
    fn has_any_file(&self) -> bool {
        !self.files.is_empty() || self.subdirs.values().any(|(_, sub)| sub.has_any_file())
    }

    fn finalize(&mut self, reserved_file_lower: Option<&str>) {
        self.subdirs.retain(|_, (_, sub)| {
            sub.finalize(None);
            sub.has_any_file()
        });
        if let Some(reserved) = reserved_file_lower {
            self.files.remove(reserved);
        }
        self.files.retain(|key, _| !self.subdirs.contains_key(key));
    }
}

struct WixResourceRenderState {
    per_machine: bool,
    raw_identifier: String,
    reg_key_prefix: String,
    next_component_idx: usize,
    next_dir_idx: usize,
    component_refs: Vec<String>,
    out: String,
}

impl WixResourceRenderState {
    fn render_dir_contents(
        &mut self,
        node: &WixDirNode,
        rel_dir_lower: &str,
        indent_spaces: usize,
        remove_dir_id: Option<&str>,
    ) {
        let indent = " ".repeat(indent_spaces);
        let inner_indent = " ".repeat(indent_spaces + 2);
        let mut pending_remove_dir = if self.per_machine {
            None
        } else {
            remove_dir_id
        };

        for (file_lower, (file_name, src_path)) in &node.files {
            let idx = self.next_component_idx;
            self.next_component_idx += 1;
            let comp_id = format!("ResourceComponent_{idx}");
            let file_id = format!("ResourceFile_{idx}");
            let esc_name = xml_escape(file_name);
            let esc_src = xml_escape(&src_path.to_string_lossy());
            let rel_path_lower = join_rel_lower(rel_dir_lower, file_lower);
            let guid = if self.per_machine {
                "*".to_string()
            } else {
                deterministic_guid(&format!(
                    "draki-component:{}:file:{rel_path_lower}",
                    self.raw_identifier
                ))
            };

            self.out.push_str(&format!(
                "{indent}<Component Id=\"{comp_id}\" Guid=\"{guid}\">\n"
            ));
            if self.per_machine {
                self.out.push_str(&format!(
                    "{inner_indent}<File Id=\"{file_id}\" Name=\"{esc_name}\" Source=\"{esc_src}\" KeyPath=\"yes\" />\n"
                ));
            } else {
                self.out.push_str(&format!(
                    "{inner_indent}<File Id=\"{file_id}\" Name=\"{esc_name}\" Source=\"{esc_src}\" />\n"
                ));
                self.out.push_str(&format!(
                    "{inner_indent}<RegistryValue Root=\"HKCU\" Key=\"{}\" Name=\"{comp_id}\" Type=\"integer\" Value=\"1\" KeyPath=\"yes\" />\n",
                    self.reg_key_prefix
                ));
                if let Some(rm_id) = pending_remove_dir.take() {
                    self.out.push_str(&format!(
                        "{inner_indent}<RemoveFolder Id=\"{rm_id}\" On=\"uninstall\" />\n"
                    ));
                }
            }
            self.out.push_str(&format!("{indent}</Component>\n"));
            self.component_refs.push(comp_id);
        }

        if let Some(rm_id) = pending_remove_dir.take() {
            let idx = self.next_component_idx;
            self.next_component_idx += 1;
            let comp_id = format!("ResourceComponent_{idx}");
            let guid = deterministic_guid(&format!(
                "draki-component:{}:dir:{rel_dir_lower}",
                self.raw_identifier
            ));
            self.out.push_str(&format!(
                "{indent}<Component Id=\"{comp_id}\" Guid=\"{guid}\">\n"
            ));
            self.out.push_str(&format!(
                "{inner_indent}<RegistryValue Root=\"HKCU\" Key=\"{}\" Name=\"{comp_id}\" Type=\"integer\" Value=\"1\" KeyPath=\"yes\" />\n",
                self.reg_key_prefix
            ));
            self.out.push_str(&format!(
                "{inner_indent}<RemoveFolder Id=\"{rm_id}\" On=\"uninstall\" />\n"
            ));
            self.out.push_str(&format!("{indent}</Component>\n"));
            self.component_refs.push(comp_id);
        }

        for (dir_lower, (dir_name, subdir)) in &node.subdirs {
            let dir_idx = self.next_dir_idx;
            self.next_dir_idx += 1;
            let dir_id = format!("ResourceDir_{dir_idx}");
            let rm_id = format!("RemoveResourceDir_{dir_idx}");
            let esc_dir_name = xml_escape(dir_name);
            let child_rel_lower = join_rel_lower(rel_dir_lower, dir_lower);

            self.out.push_str(&format!(
                "{indent}<Directory Id=\"{dir_id}\" Name=\"{esc_dir_name}\">\n"
            ));
            self.render_dir_contents(subdir, &child_rel_lower, indent_spaces + 2, Some(&rm_id));
            self.out.push_str(&format!("{indent}</Directory>\n"));
        }
    }
}

fn join_rel_lower(parent: &str, child: &str) -> String {
    if parent.is_empty() {
        child.to_string()
    } else {
        format!("{parent}/{child}")
    }
}

fn collect_wix_resource_tree(
    options: &BundleOptions,
    raw_exe_name: &str,
    strict: bool,
) -> Result<WixDirNode> {
    let mut root = WixDirNode::default();

    for res in &options.config.resources {
        let candidate = if res.is_absolute() {
            res.strip_prefix(&options.project_dir).unwrap_or(res)
        } else {
            res.as_path()
        };
        if crate::codemap::is_forbidden_bundle_resource(candidate) {
            continue;
        }
        let src = match crate::paths::resolve_within_project(&options.project_dir, res, "resource")
        {
            Ok(resolved) => resolved,
            Err(err) if strict => return Err(err),
            Err(_) => continue,
        };
        let Some(name_os) = src.file_name() else {
            continue;
        };
        if crate::paths::is_macos_metadata_junk(name_os) {
            continue;
        }
        let name = name_os.to_string_lossy().into_owned();
        if name.is_empty() {
            continue;
        }
        if let Err(err) = fs::symlink_metadata(&src) {
            if strict {
                return Err(BundlerError::io(&src, err));
            }
            let key = name.to_ascii_lowercase();
            root.files.entry(key).or_insert((name, src));
            continue;
        }
        let walk_root_dir = walk_root(&src);
        let mut stack = Vec::new();
        if let Err(err) =
            collect_wix_entry_within(&walk_root_dir, &src, name, &mut root, &mut stack, strict)
            && strict
        {
            return Err(err);
        }
    }

    root.finalize(Some(&raw_exe_name.to_ascii_lowercase()));
    Ok(root)
}

fn collect_wix_entry_within(
    walk_root_dir: &Path,
    path: &Path,
    name: String,
    parent_node: &mut WixDirNode,
    stack: &mut Vec<PathBuf>,
    strict: bool,
) -> Result<()> {
    use crate::paths::{ClassifiedPath, classify_within, cmp_os_str_deterministic};

    if name.is_empty() || crate::paths::is_macos_metadata_junk(std::ffi::OsStr::new(&name)) {
        return Ok(());
    }

    let classified = match classify_within(walk_root_dir, path, stack) {
        Ok(classified) => classified,
        Err(err) => return if strict { Err(err) } else { Ok(()) },
    };

    match classified {
        ClassifiedPath::Dir => {
            let key = name.to_ascii_lowercase();
            let (_, child_node) = parent_node
                .subdirs
                .entry(key)
                .or_insert_with(|| (name, WixDirNode::default()));
            let entries_res = fs::read_dir(path)
                .map_err(|err| BundlerError::io(path, err))
                .and_then(|rd| {
                    rd.collect::<io::Result<Vec<_>>>()
                        .map_err(|err| BundlerError::io(path, err))
                });
            let mut entries = match entries_res {
                Ok(entries) => entries,
                Err(err) => {
                    stack.pop();
                    return if strict { Err(err) } else { Ok(()) };
                }
            };
            entries.sort_by(|a, b| {
                a.file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .cmp(&b.file_name().to_string_lossy().to_ascii_lowercase())
                    .then_with(|| cmp_os_str_deterministic(&a.file_name(), &b.file_name()))
            });

            for entry in entries {
                if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
                    continue;
                }
                if crate::codemap::is_forbidden_bundle_resource(Path::new(&entry.file_name())) {
                    continue;
                }
                let child_src = entry.path();
                if crate::codemap::is_forbidden_nested_entry(walk_root_dir, &child_src) {
                    continue;
                }
                let child_name = entry.file_name().to_string_lossy().into_owned();
                if let Err(err) = collect_wix_entry_within(
                    walk_root_dir,
                    &child_src,
                    child_name,
                    child_node,
                    stack,
                    strict,
                ) && strict
                {
                    stack.pop();
                    return Err(err);
                }
            }
            stack.pop();
        }
        ClassifiedPath::File => {
            stack.pop();
            let key = name.to_ascii_lowercase();
            parent_node
                .files
                .entry(key)
                .or_insert((name, path.to_path_buf()));
        }
        ClassifiedPath::Symlink {
            link_target,
            resolved,
        } => {
            if !crate::codemap::is_forbidden_symlink_within(walk_root_dir, &link_target, &resolved)
            {
                collect_wix_entry_within(
                    walk_root_dir,
                    &resolved,
                    name,
                    parent_node,
                    stack,
                    strict,
                )?;
            }
        }
    }
    Ok(())
}

fn sanitize_wix_prog_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().all(|c| matches!(c, '_' | '.')) {
        return "DrakiApp".to_string();
    }
    if !out
        .as_bytes()
        .first()
        .is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_')
    {
        out.insert(0, '_');
    }
    out
}

fn sanitize_wix_extension(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn render_wix_file_associations(
    options: &BundleOptions,
    raw_identifier: &str,
    raw_product_name: &str,
    per_machine: bool,
) -> String {
    let mut out = String::new();
    let mut seen_exts = BTreeSet::new();

    for (idx, assoc) in options.config.file_associations.iter().enumerate() {
        let mut exts = Vec::new();
        for raw_ext in &assoc.ext {
            if let Some(cleaned) = sanitize_wix_extension(raw_ext)
                && seen_exts.insert(cleaned.to_ascii_lowercase())
            {
                exts.push(cleaned);
            }
        }
        if exts.is_empty() {
            continue;
        }

        let prog_id = sanitize_wix_prog_id(&format!("{raw_identifier}.assoc.{idx}"));
        let esc_desc = xml_escape(
            assoc
                .description
                .as_deref()
                .or(assoc.name.as_deref())
                .unwrap_or(raw_product_name),
        );
        let trimmed_mime = assoc
            .mime_type
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty());

        if per_machine {
            let content_type_attr = trimmed_mime
                .map(|m| format!(" ContentType=\"{}\"", xml_escape(m)))
                .unwrap_or_default();

            out.push_str(&format!(
                "          <ProgId Id=\"{prog_id}\" Description=\"{esc_desc}\" Icon=\"MainExecutable\" IconIndex=\"0\" Advertise=\"no\">\n"
            ));
            for ext in exts {
                out.push_str(&format!(
                    "            <Extension Id=\"{ext}\"{content_type_attr}>\n\
                     \x20             <Verb Id=\"open\" Command=\"Open\" TargetFile=\"MainExecutable\" Argument=\"&quot;%1&quot;\" />\n\
                     \x20           </Extension>\n"
                ));
            }
            out.push_str("          </ProgId>\n");
        } else {
            out.push_str(&format!(
                "          <RegistryKey Root=\"HKCU\" Key=\"Software\\Classes\\{prog_id}\">\n\
                 \x20           <RegistryValue Type=\"string\" Value=\"{esc_desc}\" />\n\
                 \x20           <RegistryKey Key=\"DefaultIcon\">\n\
                 \x20             <RegistryValue Type=\"string\" Value=\"[#MainExecutable],0\" />\n\
                 \x20           </RegistryKey>\n\
                 \x20           <RegistryKey Key=\"shell\\open\\command\">\n\
                 \x20             <RegistryValue Type=\"string\" Value=\"&quot;[#MainExecutable]&quot; &quot;%1&quot;\" />\n\
                 \x20           </RegistryKey>\n\
                 \x20         </RegistryKey>\n"
            ));
            for ext in exts {
                out.push_str(&format!(
                    "          <RegistryKey Root=\"HKCU\" Key=\"Software\\Classes\\.{ext}\">\n"
                ));
                if let Some(mime) = trimmed_mime {
                    let esc_mime = xml_escape(mime);
                    out.push_str(&format!(
                        "            <RegistryValue Type=\"string\" Name=\"Content Type\" Value=\"{esc_mime}\" />\n"
                    ));
                }
                out.push_str(&format!(
                    "            <RegistryKey Key=\"OpenWithProgids\">\n\
                     \x20             <RegistryValue Type=\"string\" Name=\"{prog_id}\" Value=\"\" />\n\
                     \x20           </RegistryKey>\n\
                     \x20         </RegistryKey>\n"
                ));
            }
        }
    }

    out
}

/// Writes `<Product>.wxs`, stages `icon.ico`, validates resource containment via `classify_within`,
/// and builds `<Product>_<ver>_<arch>.msi` via WiX v4 (`wix`).
pub fn build_msi_installer(options: &BundleOptions) -> Result<PathBuf> {
    crate::validate_bundle_identity(options)?;
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;
    let raw_exe_name = ensure_exe_suffix(&options.binary_name);
    collect_wix_resource_tree(options, &raw_exe_name, true)?;

    let product_name = options.config.resolved_product_name(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = arch_from_triple(&options.target_triple);

    let msi_dir = options.out_dir.join("msi");
    fs::create_dir_all(&msi_dir).map_err(|err| BundlerError::io(&msi_dir, err))?;

    let ico_bytes =
        crate::assets::build_ico_bytes(&options.project_dir, options.config.icon.as_deref())?;
    let ico_path = msi_dir.join("icon.ico");
    fs::write(&ico_path, ico_bytes).map_err(|err| BundlerError::io(&ico_path, err))?;

    let wxs_path = msi_dir.join(format!("{product_name}.wxs"));
    let msi_path = msi_dir.join(format!("{product_name}_{version}_{arch}.msi"));
    fs::write(
        &wxs_path,
        generate_wix_manifest_with_icon(options, Some(&ico_path)),
    )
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
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or("0.1.0");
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
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

fn nsis_host_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let normalized = if cfg!(windows) || looks_like_windows_path(&raw) {
        raw.replace('/', "\\")
    } else {
        raw.into_owned()
    };
    nsis_escape(&normalized)
}

fn looks_like_windows_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || raw.starts_with("\\\\")
}

fn nsis_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '$' => out.push_str("$$"),
            '"' => out.push_str("$\\\""),
            '\'' => out.push_str("$'"),
            '`' => out.push_str("$`"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nsis_escape_quotes_dollars_newlines_and_backticks() {
        assert_eq!(nsis_escape("a$b"), "a$$b");
        assert_eq!(nsis_escape("say 'hi' `there`"), "say $'hi$' $`there$`");
        assert_eq!(nsis_escape("a\"b"), "a$\\\"b");
        let escaped = nsis_escape("line\r\n");
        assert!(!escaped.contains('\n') && !escaped.contains('\r'));
        assert!(escaped.contains("$\\r") && escaped.contains("$\\n"));
    }

    #[test]
    fn nsis_host_path_normalizes_mixed_windows_separators() {
        let mixed = Path::new("D:\\a\\spark\\spark\\dist/bundle-resources/bin");
        assert_eq!(
            nsis_host_path(mixed),
            "D:\\a\\spark\\spark\\dist\\bundle-resources\\bin"
        );
        let unc = Path::new("\\\\server\\share/sub/file.exe");
        assert_eq!(nsis_host_path(unc), "\\\\server\\share\\sub\\file.exe");
        let with_dollar = Path::new("C:\\admin\\a$b/app");
        assert_eq!(nsis_host_path(with_dollar), "C:\\admin\\a$$b\\app");
        #[cfg(not(windows))]
        assert_eq!(
            nsis_host_path(Path::new("/tmp/dist/bundle-resources/bin")),
            "/tmp/dist/bundle-resources/bin"
        );
    }

    use crate::{BundleConfig, FileAssociation, WindowsBundleConfig};
    use draki_runtime::{PluginBundleMetadata, TargetPlatform};
    use tempfile::TempDir;

    fn sample_wix_options(tmp: &TempDir) -> BundleOptions {
        let project_dir = tmp.path().join("project");
        fs::create_dir_all(&project_dir).unwrap();
        let bin_path = project_dir.join("sample.exe");
        fs::write(&bin_path, b"MZ").unwrap();

        BundleOptions {
            project_dir,
            binary_path: bin_path,
            binary_name: "sample".to_string(),
            out_dir: tmp.path().join("out"),
            target_triple: "x86_64-pc-windows-msvc".to_string(),
            target_platform: TargetPlatform::Windows,
            formats: vec![BundleFormat::Msi],
            config: BundleConfig {
                identifier: Some("dev.draki.test".to_string()),
                product_name: Some("Sample App".to_string()),
                version: Some("1.2.3".to_string()),
                publisher: Some("Draki Labs".to_string()),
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

    #[test]
    fn wix_manifest_wires_single_file_and_nested_directory_resources_for_per_user_and_per_machine()
    {
        let tmp = TempDir::new().expect("temp dir");
        let mut opts = sample_wix_options(&tmp);

        let assets_dir = opts.project_dir.join("assets");
        let nested_dir = assets_dir.join("nested");
        let container_deep = opts.project_dir.join("container/deep");
        let empty_dir = opts.project_dir.join("empty_dir");
        fs::create_dir_all(&nested_dir).unwrap();
        fs::create_dir_all(&container_deep).unwrap();
        fs::create_dir_all(&empty_dir).unwrap();
        fs::write(opts.project_dir.join("README.txt"), b"readme").unwrap();
        fs::write(assets_dir.join("config.json"), b"{}").unwrap();
        fs::write(nested_dir.join("theme.css"), b"body{}").unwrap();
        fs::write(container_deep.join("data.bin"), b"data").unwrap();

        opts.config.resources = vec![
            PathBuf::from("assets"),
            PathBuf::from("README.txt"),
            PathBuf::from("container"),
            PathBuf::from("empty_dir"),
        ];

        let per_user = generate_wix_manifest(&opts);

        assert!(
            !per_user.contains("Guid=\"*\""),
            "perUser manifest must not emit Guid=\"*\""
        );
        assert!(per_user.contains(&format!(
            "<Component Id=\"MainExecutableComponent\" Guid=\"{}\">",
            deterministic_guid("draki-component:dev.draki.test:main")
        )));
        assert!(per_user.contains(&format!(
            "<Component Id=\"ResourceComponent_0\" Guid=\"{}\">",
            deterministic_guid("draki-component:dev.draki.test:file:readme.txt")
        )));
        assert!(per_user.contains(&format!(
            "<Component Id=\"ResourceComponent_1\" Guid=\"{}\">",
            deterministic_guid("draki-component:dev.draki.test:file:assets/config.json")
        )));
        assert!(per_user.contains(&format!(
            "<Component Id=\"ResourceComponent_2\" Guid=\"{}\">",
            deterministic_guid("draki-component:dev.draki.test:file:assets/nested/theme.css")
        )));
        assert!(per_user.contains(&format!(
            "<Component Id=\"ResourceComponent_3\" Guid=\"{}\">",
            deterministic_guid("draki-component:dev.draki.test:dir:container")
        )));
        assert!(per_user.contains(&format!(
            "<Component Id=\"ResourceComponent_4\" Guid=\"{}\">",
            deterministic_guid("draki-component:dev.draki.test:file:container/deep/data.bin")
        )));

        let assets_pos = per_user
            .find("<Directory Id=\"ResourceDir_0\" Name=\"assets\">")
            .expect("assets dir");
        let config_pos = per_user
            .find("<File Id=\"ResourceFile_1\" Name=\"config.json\"")
            .expect("config.json");
        let nested_pos = per_user
            .find("<Directory Id=\"ResourceDir_1\" Name=\"nested\">")
            .expect("nested dir");
        let theme_pos = per_user
            .find("<File Id=\"ResourceFile_2\" Name=\"theme.css\"")
            .expect("theme.css");
        let container_pos = per_user
            .find("<Directory Id=\"ResourceDir_2\" Name=\"container\">")
            .expect("container dir");
        let deep_pos = per_user
            .find("<Directory Id=\"ResourceDir_3\" Name=\"deep\">")
            .expect("deep dir");
        let data_pos = per_user
            .find("<File Id=\"ResourceFile_4\" Name=\"data.bin\"")
            .expect("data.bin");
        assert!(assets_pos < config_pos && config_pos < nested_pos && nested_pos < theme_pos);
        assert!(theme_pos < container_pos && container_pos < deep_pos && deep_pos < data_pos);

        for dir_idx in 0..4 {
            assert!(per_user.contains(&format!(
                "<RemoveFolder Id=\"RemoveResourceDir_{dir_idx}\" On=\"uninstall\" />"
            )));
        }
        for comp_idx in 0..5 {
            assert!(per_user.contains(&format!(
                "<RegistryValue Root=\"HKCU\" Key=\"Software\\Draki Labs\\dev.draki.test\\Resources\" Name=\"ResourceComponent_{comp_idx}\" Type=\"integer\" Value=\"1\" KeyPath=\"yes\" />"
            )));
            assert!(per_user.contains(&format!(
                "<ComponentRef Id=\"ResourceComponent_{comp_idx}\" />"
            )));
        }
        assert!(
            !per_user.contains("empty_dir"),
            "empty resource directories without files must be omitted"
        );

        let per_user_files: Vec<&str> = per_user
            .lines()
            .filter(|l| l.contains("<File Id=\"ResourceFile_"))
            .collect();
        assert_eq!(per_user_files.len(), 4);
        for line in per_user_files {
            assert!(
                !line.contains("KeyPath=\"yes\""),
                "perUser resource <File> must not be KeyPath (ICE38): {line}"
            );
        }

        opts.config.windows = WindowsBundleConfig {
            install_mode: Some("perMachine".to_string()),
            ..WindowsBundleConfig::default()
        };
        let per_machine = generate_wix_manifest(&opts);
        assert!(per_machine.contains("<Component Id=\"MainExecutableComponent\" Guid=\"*\">"));
        let per_machine_files: Vec<&str> = per_machine
            .lines()
            .filter(|l| l.contains("<File Id=\"ResourceFile_"))
            .collect();
        assert_eq!(per_machine_files.len(), 4);
        for line in per_machine_files {
            assert!(
                line.contains("KeyPath=\"yes\" />"),
                "perMachine resource <File> must set KeyPath=\"yes\": {line}"
            );
        }
        assert!(!per_machine.contains("\\Resources\""));
        assert!(!per_machine.contains("RemoveResourceDir_"));
        for comp_idx in 0..4 {
            assert!(per_machine.contains(&format!(
                "<Component Id=\"ResourceComponent_{comp_idx}\" Guid=\"*\">"
            )));
            assert!(per_machine.contains(&format!(
                "<ComponentRef Id=\"ResourceComponent_{comp_idx}\" />"
            )));
        }
    }

    #[test]
    fn wix_manifest_wires_file_associations_for_per_user_and_per_machine_and_escapes_xml() {
        let tmp = TempDir::new().expect("temp dir");
        let mut opts = sample_wix_options(&tmp);

        let special_dir = opts.project_dir.join("R&D 'Assets'");
        fs::create_dir_all(&special_dir).unwrap();
        let special_file = special_dir.join("a&b'c.txt");
        fs::write(&special_file, b"ok").unwrap();
        let escaped_special_src = xml_escape(&special_file.to_string_lossy());

        opts.config.product_name = Some("Draki & \"Co\" <Pro>".to_string());
        opts.config.resources = vec![PathBuf::from("R&D 'Assets'")];
        opts.config.file_associations = vec![
            FileAssociation {
                ext: vec![
                    " .drk ".to_string(),
                    "md".to_string(),
                    ".MD".to_string(),
                    "".to_string(),
                    "...".to_string(),
                    "bad/ext".to_string(),
                    "has space".to_string(),
                ],
                name: Some("Draki Doc".to_string()),
                description: Some("Draki & <Markup> \"File\" '1'".to_string()),
                mime_type: Some("application/x-draki&doc".to_string()),
                role: Some("Editor".to_string()),
            },
            FileAssociation {
                ext: vec!["notes".to_string()],
                name: Some("Named Fallback".to_string()),
                description: None,
                mime_type: Some("   ".to_string()),
                role: None,
            },
            FileAssociation {
                ext: vec!["txt".to_string()],
                name: None,
                description: None,
                mime_type: None,
                role: None,
            },
            FileAssociation {
                ext: vec![".".to_string(), "invalid\\ext".to_string()],
                name: Some("Skipped".to_string()),
                description: None,
                mime_type: None,
                role: None,
            },
        ];

        let per_user = generate_wix_manifest(&opts);
        assert!(
            per_user
                .contains("<Directory Id=\"ResourceDir_0\" Name=\"R&amp;D &apos;Assets&apos;\">")
        );
        assert!(per_user.contains(&format!(
            "<File Id=\"ResourceFile_0\" Name=\"a&amp;b&apos;c.txt\" Source=\"{escaped_special_src}\" />"
        )));
        assert!(
            !per_user.contains("<ProgId"),
            "perUser manifest must use HKCU RegistryKey instead of <ProgId> (ICE57)"
        );
        assert!(per_user.contains(
            "<RegistryKey Root=\"HKCU\" Key=\"Software\\Classes\\dev.draki.test.assoc.0\">"
        ));
        assert!(per_user.contains(
            "<RegistryValue Type=\"string\" Value=\"Draki &amp; &lt;Markup&gt; &quot;File&quot; &apos;1&apos;\" />"
        ));
        assert!(per_user.contains("<RegistryKey Root=\"HKCU\" Key=\"Software\\Classes\\.drk\">"));
        assert!(per_user.contains(
            "<RegistryValue Type=\"string\" Name=\"Content Type\" Value=\"application/x-draki&amp;doc\" />"
        ));
        assert!(per_user.contains("<RegistryKey Root=\"HKCU\" Key=\"Software\\Classes\\.md\">"));
        assert_eq!(
            per_user.matches("Key=\"Software\\Classes\\.md\"").count(),
            1,
            "duplicate extensions differing only by case/dot must be deduplicated"
        );
        assert!(per_user.contains(
            "<RegistryValue Type=\"string\" Name=\"dev.draki.test.assoc.0\" Value=\"\" />"
        ));
        assert!(per_user.contains("<RegistryValue Type=\"string\" Value=\"Named Fallback\" />"));
        assert!(per_user.contains(
            "<RegistryValue Type=\"string\" Value=\"Draki &amp; &quot;Co&quot; &lt;Pro&gt;\" />"
        ));
        assert!(!per_user.contains("&amp;amp;"));
        assert!(!per_user.contains("bad/ext"));
        assert!(!per_user.contains("has space"));
        assert!(!per_user.contains("assoc.3"));

        opts.config.windows.install_mode = Some("perMachine".to_string());
        let per_machine = generate_wix_manifest(&opts);
        assert!(per_machine.contains(&format!(
            "<File Id=\"ResourceFile_0\" Name=\"a&amp;b&apos;c.txt\" Source=\"{escaped_special_src}\" KeyPath=\"yes\" />"
        )));
        assert!(per_machine.contains(
            "<ProgId Id=\"dev.draki.test.assoc.0\" Description=\"Draki &amp; &lt;Markup&gt; &quot;File&quot; &apos;1&apos;\" Icon=\"MainExecutable\" IconIndex=\"0\" Advertise=\"no\">"
        ));
        assert!(
            per_machine
                .contains("<Extension Id=\"drk\" ContentType=\"application/x-draki&amp;doc\">")
        );
        assert!(
            per_machine
                .contains("<Extension Id=\"md\" ContentType=\"application/x-draki&amp;doc\">")
        );
        assert_eq!(per_machine.matches("<Extension Id=\"md\"").count(), 1);
        assert!(per_machine.contains(
            "<Verb Id=\"open\" Command=\"Open\" TargetFile=\"MainExecutable\" Argument=\"&quot;%1&quot;\" />"
        ));
        assert!(per_machine.contains(
            "<ProgId Id=\"dev.draki.test.assoc.1\" Description=\"Named Fallback\" Icon=\"MainExecutable\" IconIndex=\"0\" Advertise=\"no\">"
        ));
        assert!(per_machine.contains("<Extension Id=\"notes\">"));
        assert!(per_machine.contains(
            "<ProgId Id=\"dev.draki.test.assoc.2\" Description=\"Draki &amp; &quot;Co&quot; &lt;Pro&gt;\" Icon=\"MainExecutable\" IconIndex=\"0\" Advertise=\"no\">"
        ));
        assert!(per_machine.contains("<Extension Id=\"txt\">"));
        assert!(!per_machine.contains("&amp;amp;"));
        assert!(!per_machine.contains("assoc.3"));

        assert_eq!(sanitize_wix_prog_id("123 bad&id!"), "_123_bad_id_");
        assert_eq!(sanitize_wix_prog_id("..."), "DrakiApp");
        assert_eq!(sanitize_wix_extension(" .C++ "), Some("C++".to_string()));
        assert_eq!(sanitize_wix_extension("bad/ext"), None);
    }

    #[test]
    fn wix_resources_handle_case_insensitive_dedup_collisions_and_symlink_cycles() {
        let tmp = TempDir::new().expect("temp dir");
        let mut opts = sample_wix_options(&tmp);

        let dir_a = opts.project_dir.join("dir_a");
        let dir_b = opts.project_dir.join("dir_b");
        let res_sub = opts.project_dir.join("data");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();
        fs::create_dir_all(&res_sub).unwrap();

        fs::write(dir_a.join("Readme.txt"), b"first").unwrap();
        fs::write(dir_b.join("readme.txt"), b"second").unwrap();
        fs::write(dir_a.join("SAMPLE.EXE"), b"collide").unwrap();
        fs::write(dir_a.join("DATA"), b"collide-dir").unwrap();
        fs::write(res_sub.join("inside.txt"), b"ok").unwrap();

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&res_sub, res_sub.join("loop_back")).unwrap();
            std::os::unix::fs::symlink(dir_a.join("Readme.txt"), res_sub.join("link.txt")).unwrap();
        }

        opts.config.resources = vec![
            PathBuf::from("dir_a/Readme.txt"),
            PathBuf::from("dir_b/readme.txt"),
            PathBuf::from("dir_a/SAMPLE.EXE"),
            PathBuf::from("dir_a/DATA"),
            PathBuf::from("data"),
        ];

        let wxs = generate_wix_manifest(&opts);
        let res_files: Vec<&str> = wxs
            .lines()
            .filter(|l| l.contains("<File Id=\"ResourceFile_"))
            .collect();
        assert_eq!(
            res_files.len(),
            2,
            "expected only Readme.txt and data/inside.txt after dedup/collision/symlink filtering: {res_files:?}"
        );
        assert!(wxs.contains("Name=\"Readme.txt\""));
        assert!(!wxs.contains("Name=\"readme.txt\""));
        assert!(!wxs.contains("SAMPLE.EXE"));
        assert!(!wxs.contains("Name=\"DATA\""));
        assert!(wxs.contains("Name=\"inside.txt\""));
        assert!(!wxs.contains("loop_back"));
        assert!(!wxs.contains("link.txt"));

        let clean_dir = opts.project_dir.join("clean_res");
        fs::create_dir_all(&clean_dir).unwrap();
        fs::write(clean_dir.join("real.txt"), b"real").unwrap();
        fs::write(clean_dir.join(".DS_Store"), b"junk").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("real.txt", clean_dir.join("in_tree_alias.txt")).unwrap();

        let png_bytes =
            crate::assets::encode_png_resized(&crate::assets::generate_default_icon_rgba(64), 64)
                .unwrap();
        fs::write(opts.project_dir.join("brand.png"), png_bytes).unwrap();
        opts.config.icon = Some(PathBuf::from("brand.png"));
        opts.config.resources = vec![PathBuf::from("clean_res")];

        let icon_wxs = generate_wix_manifest(&opts);
        assert!(icon_wxs.contains("<Icon Id=\"ProductIcon\" SourceFile=\""));
        assert!(icon_wxs.contains("<Property Id=\"ARPPRODUCTICON\" Value=\"ProductIcon\" />"));
        assert!(opts.out_dir.join("msi/icon.ico").is_file());
        assert!(!icon_wxs.contains(".DS_Store"));
        #[cfg(unix)]
        assert!(
            icon_wxs.contains("Name=\"in_tree_alias.txt\""),
            "valid relative in-tree symlink must resolve via classify_within:\n{icon_wxs}"
        );

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("../brand.png", clean_dir.join("escape.png")).unwrap();
            let err = build_msi_installer(&opts)
                .expect_err("escaping symlink in WiX resources must fail closed");
            assert!(matches!(
                err,
                BundlerError::InvalidConfig { ref message } if message.contains("escapes")
            ));
        }
    }

    #[test]
    fn rsyncable_zip_writer_handles_empty_utf8_backslash_entries_and_rejects_zip64_sentinels() {
        assert!(checked_pkzip32_u32(u64::from(u32::MAX) - 1, "size").is_ok());
        assert!(checked_pkzip32_u32(u64::from(u32::MAX), "size").is_err());
        assert!(checked_pkzip32_u16(usize::from(u16::MAX) - 1, "count").is_ok());
        assert!(checked_pkzip32_u16(usize::from(u16::MAX), "count").is_err());

        let tmp = TempDir::new().expect("temp dir");
        let zip_path = tmp.path().join("compliance.zip");
        let multi_window: Vec<u8> = (0..(96 * 1024))
            .map(|i| ((i * 19 + 7) & 0xff) as u8)
            .collect();
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = RsyncableZipWriter::new(BufWriter::new(file));
            writer
                .write_file_entry(r"Demo\assets\empty.txt", b"", &zip_path)
                .unwrap();
            writer
                .write_file_entry("Demo/assets/图标-café.svg", b"<svg/>", &zip_path)
                .unwrap();
            writer
                .write_file_entry("Demo/demo.exe", &multi_window, &zip_path)
                .unwrap();
            writer.finish(&zip_path).unwrap();
        }

        let mut archive = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        assert_eq!(archive.len(), 3);
        for (idx, expected_name, expected_bytes) in [
            (0usize, "Demo/assets/empty.txt", &b""[..]),
            (1usize, "Demo/assets/图标-café.svg", &b"<svg/>"[..]),
            (2usize, "Demo/demo.exe", multi_window.as_slice()),
        ] {
            let mut entry = archive.by_index(idx).unwrap();
            assert_eq!(entry.name().unwrap(), expected_name);
            let mut out = Vec::new();
            entry.read_to_end(&mut out).unwrap();
            assert_eq!(out, expected_bytes);
        }

        #[cfg(target_os = "macos")]
        {
            let ditto_out = tmp.path().join("ditto-extracted");
            let status = Command::new("/usr/bin/ditto")
                .args(["-x", "-k"])
                .arg(&zip_path)
                .arg(&ditto_out)
                .status()
                .expect("invoke macOS ditto -x -k");
            assert!(
                status.success(),
                "macOS ditto failed extracting RsyncableZipWriter output"
            );
            assert_eq!(
                fs::read(ditto_out.join("Demo/assets/empty.txt")).unwrap(),
                b""
            );
            assert_eq!(
                fs::read(ditto_out.join("Demo/assets/图标-café.svg")).unwrap(),
                b"<svg/>"
            );
            assert_eq!(
                fs::read(ditto_out.join("Demo/demo.exe")).unwrap(),
                multi_window
            );
        }
    }
}
