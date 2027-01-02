//! Pure-Rust RPM package builder using `rpm` with static-first CPIO ordering and rsyncable gzip payload compression.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::read::GzDecoder;
use rpm::{
    BuildConfig, CompressionWithLevel, Dependency, FileEntry, FileOptions, Header, HeaderEntry,
    IndexData, IndexTag, Package, PackageBuilder, SignatureHeaderBuilder,
};

use crate::BundleOptions;
use crate::error::{BundlerError, Result};
use crate::linux::{LinuxPackageAssets, rpm_arch_from_triple, sanitize_linux_package_name};
use crate::rsyncable::RsyncableGzipWriter;
use crate::updater::sha256_bytes;

const CPIO_NEWC_HEADER_LEN: usize = 110;
const CPIO_STRIPPED_HEADER_LEN: usize = 14;
const CPIO_TRAILER_NAME: &str = "TRAILER!!!";

/// Builds an `.rpm` package containing static resources first and `/usr/bin/<bin>` last,
/// compressed with [`RsyncableGzipWriter`] for differential update chunk reuse.
pub fn build_rpm_package(
    options: &BundleOptions,
    assets: &LinuxPackageAssets<'_>,
) -> Result<PathBuf> {
    crate::codemap::validate_bundle_resources(&options.project_dir, &options.config.resources)?;

    let pkg_name = sanitize_linux_package_name(&options.binary_name);
    let identifier = options.config.resolved_identifier(&options.binary_name);
    let version = options.config.resolved_version();
    let arch = rpm_arch_from_triple(&options.target_triple);
    let license = options.config.linux.license.as_deref().unwrap_or("MIT");
    let summary = options.config.resolved_description(&options.binary_name);

    let binary_bytes = fs::read(&options.binary_path)
        .map_err(|err| BundlerError::io(&options.binary_path, err))?;

    let build_config = BuildConfig::v4()
        .compression(CompressionWithLevel::Gzip(1))
        .source_date(0u32);
    let mut builder = PackageBuilder::new(&pkg_name, &version, license, arch, &summary);
    builder
        .using_config(build_config)
        .release("1")
        .description(summary)
        .vendor(options.config.resolved_publisher());

    if let Some(homepage) = &options.config.homepage {
        builder.url(homepage.clone());
    }
    for dep in &options.config.linux.depends {
        builder.requires(Dependency::any(dep.clone()));
    }

    let bin = &options.binary_name;
    builder.with_file_contents(
        assets.desktop_entry.as_bytes(),
        FileOptions::new(format!("/usr/share/applications/{identifier}.desktop"))
            .permissions(0o644),
    )?;
    builder.with_file_contents(
        assets.icon_256,
        FileOptions::new(format!("/usr/share/icons/hicolor/256x256/apps/{bin}.png"))
            .permissions(0o644),
    )?;
    builder.with_file_contents(
        assets.icon_512,
        FileOptions::new(format!("/usr/share/icons/hicolor/512x512/apps/{bin}.png"))
            .permissions(0o644),
    )?;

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
        if crate::paths::is_macos_metadata_junk(name) {
            continue;
        }
        sorted_resources.push((format!("/usr/share/{bin}/{}", name.to_string_lossy()), src));
    }
    sorted_resources.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    for (dst_path, src) in sorted_resources {
        add_resource_recursive(&mut builder, &src, &dst_path)?;
    }

    builder.with_file_contents(
        binary_bytes,
        FileOptions::new(format!("/usr/bin/{bin}")).permissions(0o755),
    )?;

    let rpm_dir = options.out_dir.join("rpm");
    fs::create_dir_all(&rpm_dir).map_err(|err| BundlerError::io(&rpm_dir, err))?;
    let rpm_path = rpm_dir.join(format!("{pkg_name}-{version}-1.{arch}.rpm"));

    let mut pkg = builder.build()?;
    repack_rpm_payload_static_first(&mut pkg, bin)?;
    pkg.write_file(&rpm_path)?;

    Ok(rpm_path)
}

/// Reorders CPIO payload entries so static `/usr/share/**` assets precede `/usr/bin/<bin>`,
/// recompresses the payload with [`RsyncableGzipWriter`], and refreshes RPM header + signature digests.
fn repack_rpm_payload_static_first(pkg: &mut Package, bin_name: &str) -> Result<()> {
    let mut raw_cpio = Vec::new();
    GzDecoder::new(Cursor::new(pkg.payload.as_slice()))
        .read_to_end(&mut raw_cpio)
        .map_err(|err| BundlerError::InvalidConfig {
            message: format!("failed to decompress built RPM payload: {err}"),
        })?;

    let reordered_cpio = {
        let file_entries = pkg.metadata.get_file_entries()?;
        reorder_cpio_records_static_first(&raw_cpio, &file_entries, bin_name)?
    };

    let mut gz = RsyncableGzipWriter::new(Vec::new(), Compression::default());
    gz.write_all(&reordered_cpio)
        .map_err(|err| BundlerError::InvalidConfig {
            message: format!("failed to rsyncable-compress RPM CPIO payload: {err}"),
        })?;
    let compressed_payload = gz.finish().map_err(|err| BundlerError::InvalidConfig {
        message: format!("failed to finalize rsyncable RPM gzip stream: {err}"),
    })?;

    let payload_sha256 = sha256_bytes(&compressed_payload);
    let raw_sha256 = sha256_bytes(&reordered_cpio);
    let region_tag_u32 = IndexTag::RPMTAG_HEADERIMMUTABLE as u32;
    let payload_sha256_tag = IndexTag::RPMTAG_PAYLOADSHA256 as u32;
    let payload_sha256_alt_tag = IndexTag::RPMTAG_PAYLOADSHA256ALT as u32;
    let payload_size_tag = IndexTag::RPMTAG_PAYLOADSIZE as u32;
    let payload_size_alt_tag = IndexTag::RPMTAG_PAYLOADSIZEALT as u32;
    let payload_flags_tag = IndexTag::RPMTAG_PAYLOADFLAGS as u32;
    let rsyncable_gzip_level = Compression::default().level().to_string();

    let updated_entries: Vec<HeaderEntry> = pkg
        .metadata
        .header
        .get_all_entries()?
        .into_iter()
        .filter(|(tag, _)| *tag != region_tag_u32)
        .map(|(tag, data)| {
            let new_data = if tag == payload_sha256_tag {
                replace_digest_index_data(data, payload_sha256.clone())
            } else if tag == payload_sha256_alt_tag {
                replace_digest_index_data(data, raw_sha256.clone())
            } else if tag == payload_size_tag {
                IndexData::Int64(vec![compressed_payload.len() as u64])
            } else if tag == payload_size_alt_tag {
                IndexData::Int64(vec![reordered_cpio.len() as u64])
            } else if tag == payload_flags_tag {
                IndexData::StringTag(rsyncable_gzip_level.clone())
            } else {
                data
            };
            HeaderEntry::new(tag, new_data)
        })
        .collect();

    pkg.metadata.header = Header::from_entries(updated_entries, IndexTag::RPMTAG_HEADERIMMUTABLE);
    pkg.payload = compressed_payload;

    let header_bytes = pkg.metadata.header_bytes()?;
    let content_length = header_bytes.len() as u64 + pkg.payload.len() as u64;
    pkg.metadata.signature = SignatureHeaderBuilder::from_existing(&pkg.metadata.signature)?
        .set_content_length(content_length)
        .calculate_digests(&header_bytes)
        .build()?;

    Ok(())
}

fn replace_digest_index_data(existing: IndexData, hex_digest: String) -> IndexData {
    match existing {
        IndexData::StringTag(_) => IndexData::StringTag(hex_digest),
        _ => IndexData::StringArray(vec![hex_digest]),
    }
}

fn checked_align4(len: usize) -> Result<usize> {
    len.checked_add(3)
        .map(|sum| sum & !3)
        .ok_or_else(|| BundlerError::InvalidConfig {
            message: "CPIO entry length overflows 4-byte alignment in RPM payload".to_string(),
        })
}

fn parse_cpio_hex_u32(field: &[u8]) -> Result<u32> {
    let text = std::str::from_utf8(field).map_err(|err| BundlerError::InvalidConfig {
        message: format!("invalid UTF-8 in CPIO hex header field: {err}"),
    })?;
    u32::from_str_radix(text, 16).map_err(|err| BundlerError::InvalidConfig {
        message: format!("invalid hex value '{text}' in CPIO header field: {err}"),
    })
}

fn cpio_entry_rank(normalized_path: &str, app_share_prefix: &str) -> u8 {
    if normalized_path.starts_with(app_share_prefix) {
        0
    } else if normalized_path.starts_with("/usr/share/") {
        1
    } else if normalized_path.starts_with("/usr/bin/") {
        3
    } else {
        2
    }
}

fn reorder_cpio_records_static_first(
    raw_cpio: &[u8],
    file_entries: &[FileEntry<'_>],
    bin_name: &str,
) -> Result<Vec<u8>> {
    let app_share_prefix = format!("/usr/share/{bin_name}/");
    let mut records: Vec<(u8, String, &[u8])> = Vec::new();
    let mut trailer_record: Option<&[u8]> = None;
    let mut offset = 0usize;

    while offset < raw_cpio.len() {
        let rem = &raw_cpio[offset..];
        if rem.len() < 6 {
            // Trailing zero block padding after TRAILER!!! if present.
            if trailer_record.is_some() && rem.iter().all(|&b| b == 0) {
                break;
            }
            return Err(BundlerError::InvalidConfig {
                message: "truncated CPIO magic in RPM payload".to_string(),
            });
        }
        let magic = &rem[..6];
        if trailer_record.is_some() && rem.iter().all(|&b| b == 0) {
            break;
        }

        if magic == b"070701" || magic == b"070702" {
            if rem.len() < CPIO_NEWC_HEADER_LEN {
                return Err(BundlerError::InvalidConfig {
                    message: "truncated SVR4 CPIO header in RPM payload".to_string(),
                });
            }
            let file_size = usize::try_from(parse_cpio_hex_u32(&rem[54..62])?).map_err(|_| {
                BundlerError::InvalidConfig {
                    message: "CPIO entry file size exceeds addressable memory".to_string(),
                }
            })?;
            let name_len = usize::try_from(parse_cpio_hex_u32(&rem[94..102])?).map_err(|_| {
                BundlerError::InvalidConfig {
                    message: "CPIO entry name length exceeds addressable memory".to_string(),
                }
            })?;
            if name_len == 0 {
                return Err(BundlerError::InvalidConfig {
                    message: "zero-length CPIO entry name in RPM payload".to_string(),
                });
            }
            let header_plus_name = CPIO_NEWC_HEADER_LEN
                .checked_add(name_len)
                .ok_or_else(|| BundlerError::InvalidConfig {
                    message: "CPIO header + name length overflow in RPM payload".to_string(),
                })
                .and_then(checked_align4)?;
            let data_padded = checked_align4(file_size)?;
            let record_len = header_plus_name.checked_add(data_padded).ok_or_else(|| {
                BundlerError::InvalidConfig {
                    message: "CPIO record length overflow in RPM payload".to_string(),
                }
            })?;
            if rem.len() < record_len {
                return Err(BundlerError::InvalidConfig {
                    message: "truncated SVR4 CPIO entry payload in RPM archive".to_string(),
                });
            }
            let mut name_bytes = &rem[CPIO_NEWC_HEADER_LEN..CPIO_NEWC_HEADER_LEN + name_len];
            while name_bytes.last() == Some(&0) {
                name_bytes = &name_bytes[..name_bytes.len() - 1];
            }
            let raw_name = String::from_utf8_lossy(name_bytes);
            let slice = &rem[..record_len];
            offset += record_len;

            if raw_name == CPIO_TRAILER_NAME {
                trailer_record = Some(slice);
                break;
            }
            let normalized = if let Some(stripped) = raw_name.strip_prefix('.') {
                stripped.to_string()
            } else if raw_name.starts_with('/') {
                raw_name.into_owned()
            } else {
                format!("/{raw_name}")
            };
            let rank = cpio_entry_rank(&normalized, &app_share_prefix);
            records.push((rank, normalized, slice));
        } else if magic == b"07070X" {
            let header_padded = checked_align4(CPIO_STRIPPED_HEADER_LEN)?;
            if rem.len() < header_padded {
                return Err(BundlerError::InvalidConfig {
                    message: "truncated stripped 07070X CPIO header in RPM payload".to_string(),
                });
            }
            let file_index = usize::try_from(parse_cpio_hex_u32(&rem[6..14])?).map_err(|_| {
                BundlerError::InvalidConfig {
                    message: "stripped CPIO file index exceeds addressable range".to_string(),
                }
            })?;
            let entry =
                file_entries
                    .get(file_index)
                    .ok_or_else(|| BundlerError::InvalidConfig {
                        message: format!(
                            "stripped CPIO file index {file_index} out of bounds ({})",
                            file_entries.len()
                        ),
                    })?;
            let data_padded = checked_align4(entry.size())?;
            let record_len = header_padded.checked_add(data_padded).ok_or_else(|| {
                BundlerError::InvalidConfig {
                    message: "stripped CPIO record length overflow in RPM payload".to_string(),
                }
            })?;
            if rem.len() < record_len {
                return Err(BundlerError::InvalidConfig {
                    message: "truncated stripped CPIO entry data in RPM payload".to_string(),
                });
            }
            let normalized = entry.path().to_string_lossy().replace('\\', "/");
            let rank = cpio_entry_rank(&normalized, &app_share_prefix);
            records.push((rank, normalized, &rem[..record_len]));
            offset += record_len;
        } else {
            return Err(BundlerError::InvalidConfig {
                message: format!(
                    "unexpected CPIO magic {:?} in RPM payload",
                    String::from_utf8_lossy(magic)
                ),
            });
        }
    }

    let trailer = trailer_record.ok_or_else(|| BundlerError::InvalidConfig {
        message: "missing CPIO TRAILER!!! record in RPM payload".to_string(),
    })?;

    records.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut out = Vec::with_capacity(raw_cpio.len());
    for (_, _, record_bytes) in records {
        out.write_all(record_bytes)
            .expect("writing to Vec<u8> cannot fail");
    }
    out.write_all(trailer)
        .expect("writing trailer to Vec<u8> cannot fail");
    if offset < raw_cpio.len() {
        out.write_all(&raw_cpio[offset..])
            .expect("writing trailing CPIO padding cannot fail");
    }
    Ok(out)
}

fn add_resource_recursive(builder: &mut PackageBuilder, src: &Path, dst: &str) -> Result<()> {
    let root = if fs::symlink_metadata(src)
        .map(|meta| meta.is_dir() && !meta.file_type().is_symlink())
        .unwrap_or(false)
    {
        src.to_path_buf()
    } else {
        src.parent().unwrap_or(src).to_path_buf()
    };
    add_resource_recursive_inner(builder, src, dst, &root, &mut Vec::new())
}

fn add_resource_recursive_inner(
    builder: &mut PackageBuilder,
    src: &Path,
    dst: &str,
    root: &Path,
    stack: &mut Vec<std::path::PathBuf>,
) -> Result<()> {
    use crate::paths::{ClassifiedPath, bundled_file_mode, classify_within};
    match classify_within(root, src, stack)? {
        ClassifiedPath::Dir => {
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
                if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
                    continue;
                }
                let child_src = entry.path();
                if crate::codemap::is_forbidden_nested_entry(root, &child_src) {
                    continue;
                }
                let child_dst = format!("{dst}/{}", entry.file_name().to_string_lossy());
                add_resource_recursive_inner(builder, &child_src, &child_dst, root, stack)?;
            }
            stack.pop();
        }
        ClassifiedPath::File => {
            stack.pop();
            let meta = fs::symlink_metadata(src).map_err(|err| BundlerError::io(src, err))?;
            let data = fs::read(src).map_err(|err| BundlerError::io(src, err))?;
            builder.with_file_contents(
                data,
                FileOptions::new(dst).permissions(
                    u16::try_from(bundled_file_mode(&meta)).expect("file mode fits in u16"),
                ),
            )?;
        }
        ClassifiedPath::Symlink {
            link_target,
            resolved,
        } => {
            if !crate::codemap::is_forbidden_symlink_within(root, &link_target, &resolved) {
                add_resource_recursive_inner(builder, &resolved, dst, root, stack)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_newc_record(name: &str, data: &[u8]) -> Vec<u8> {
        let name_len = name.len() + 1;
        let mut out = Vec::new();
        out.extend_from_slice(b"070701");
        // 13 x 8-hex fields: ino, mode, uid, gid, nlink, mtime, filesize, devmajor, devminor,
        // rdevmajor, rdevminor, namesize, check
        for val in [
            1u32,
            0o100644,
            0,
            0,
            1,
            0,
            data.len() as u32,
            0,
            0,
            0,
            0,
            name_len as u32,
            0,
        ] {
            out.extend_from_slice(format!("{val:08x}").as_bytes());
        }
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        out
    }

    fn synth_stripped_record(file_index: u32, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"07070X");
        out.extend_from_slice(format!("{file_index:08x}").as_bytes());
        out.extend_from_slice(&[0u8; 2]); // Pad 14-byte header to 16 bytes
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        out
    }

    #[test]
    fn reorder_cpio_handles_stripped_07070x_and_rejects_malformed_or_truncated_streams() {
        let pkg = PackageBuilder::new("demo", "1.0.0", "MIT", "x86_64", "demo")
            .with_file_contents(b"BIN!", FileOptions::new("/usr/bin/demo"))
            .unwrap()
            .with_file_contents(b"RES_DATA!", FileOptions::new("/usr/share/demo/hero.bin"))
            .unwrap()
            .build()
            .unwrap();
        let entries = pkg.metadata.get_file_entries().unwrap();
        assert_eq!(entries.len(), 2);
        let bin_idx = entries
            .iter()
            .position(|e| e.path().to_string_lossy().ends_with("/usr/bin/demo"))
            .unwrap();
        let res_idx = entries
            .iter()
            .position(|e| {
                e.path()
                    .to_string_lossy()
                    .ends_with("/usr/share/demo/hero.bin")
            })
            .unwrap();

        // Put `/usr/bin/demo` FIRST in a stripped 07070X archive, then `/usr/share/demo/hero.bin`, then TRAILER!!!
        let mut stripped_stream = Vec::new();
        stripped_stream.extend_from_slice(&synth_stripped_record(bin_idx as u32, b"BIN!"));
        stripped_stream.extend_from_slice(&synth_stripped_record(res_idx as u32, b"RES_DATA!"));
        stripped_stream.extend_from_slice(&synth_newc_record(CPIO_TRAILER_NAME, b""));

        let reordered =
            reorder_cpio_records_static_first(&stripped_stream, &entries, "demo").unwrap();
        assert_eq!(
            &reordered[..14],
            format!("07070X{res_idx:08x}").as_bytes(),
            "static /usr/share/demo/** entry must move ahead of /usr/bin/demo in stripped 07070X payload"
        );
        assert_eq!(&reordered[16..25], b"RES_DATA!");
        assert_eq!(
            &reordered[28..42],
            format!("07070X{bin_idx:08x}").as_bytes()
        );
        assert_eq!(&reordered[44..48], b"BIN!");

        // Out-of-bounds stripped index rejected.
        let mut oob = synth_stripped_record(99, b"X");
        oob.extend_from_slice(&synth_newc_record(CPIO_TRAILER_NAME, b""));
        assert!(reorder_cpio_records_static_first(&oob, &entries, "demo").is_err());

        // Missing TRAILER!!! rejected.
        let no_trailer = synth_newc_record("./usr/bin/demo", b"BIN!");
        assert!(reorder_cpio_records_static_first(&no_trailer, &entries, "demo").is_err());

        // Truncated header & unknown magic rejected.
        assert!(reorder_cpio_records_static_first(b"070701short", &entries, "demo").is_err());
        assert!(reorder_cpio_records_static_first(b"BADMAG000000", &entries, "demo").is_err());
    }
}
