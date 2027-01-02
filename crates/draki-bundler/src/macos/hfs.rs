//! Pure-Rust HFS+ volume creation and Finder metadata finalization powered by `fstool`.

use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use aws_lc_rs::digest;
use fstool::block::{BlockDevice, FileBackend};
use fstool::fs::FsSizePlan;
use fstool::fs::hfs_plus::catalog::ROOT_FOLDER_ID;
use fstool::fs::hfs_plus::finder::flags;
use fstool::fs::hfs_plus::size_plan::HfsPlusSizePlan;
use fstool::fs::hfs_plus::{FinderInfo, FormatOpts, HfsPlus, VolumeFinderInfo};

use crate::error::{BundlerError, Result};
use crate::paths::{ClassifiedPath, bundled_file_mode, classify_within, cmp_os_str_deterministic};

const BLOCK_SIZE: u64 = 4096;
const MIN_VOLUME_BYTES: u64 = 4 * 1024 * 1024;
const VOLUME_HEADROOM_BYTES: u64 = 2 * 1024 * 1024;

/// Inputs required to construct a self-contained HFS+ volume for a macOS DMG image.
pub struct HfsImageRequest<'a> {
    pub volume_name: &'a str,
    pub app_dir: &'a Path,
    pub app_entry_name: &'a str,
    pub ds_store_bytes: &'a [u8],
    pub volume_icon_icns: Option<&'a [u8]>,
    pub volume_seed: &'a str,
}

/// Builds a finalized, `fsck`-clean HFS+ filesystem image at `output_path` containing:
/// - `/<Product>.app` (recursively preserving executable bits and bundle-contained symlinks)
/// - `/Applications` symlink pointing to `/Applications`
/// - `/.DS_Store` (hidden from Finder)
/// - `/.VolumeIcon.icns` (hidden from Finder, with root `kHasCustomIcon` flag set)
/// - Volume header `finderInfo` open-on-mount word pointing to the root folder (CNID 2)
pub fn build_hfs_image(req: &HfsImageRequest<'_>, output_path: &Path) -> Result<()> {
    crate::paths::validate_macos_volume_name(req.volume_name)?;
    crate::paths::validate_bundle_component("app_entry_name", req.app_entry_name)?;

    let app_meta =
        fs::symlink_metadata(req.app_dir).map_err(|err| BundlerError::io(req.app_dir, err))?;
    if !app_meta.is_dir() || app_meta.file_type().is_symlink() {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                ".app bundle for HFS+ volume must be a directory: {}",
                req.app_dir.display()
            ),
        });
    }

    let mut opts = FormatOpts::default();
    opts.volume_name = req.volume_name.to_string();

    let root_hfs_app = format!("/{}", req.app_entry_name);
    let mut plan = HfsPlusSizePlan::new(&opts);
    plan_tree(
        &mut plan,
        req.app_dir,
        &root_hfs_app,
        req.app_dir,
        &mut Vec::new(),
    )?;
    plan.add_symlink("/Applications", "/Applications");
    plan.add_file("/.DS_Store", req.ds_store_bytes.len() as u64);
    if let Some(icon) = req.volume_icon_icns {
        plan.add_file("/.VolumeIcon.icns", icon.len() as u64);
    }
    plan.apply_to(&mut opts);

    let planned = plan.total_size().saturating_add(VOLUME_HEADROOM_BYTES);
    let volume_bytes = planned.max(MIN_VOLUME_BYTES).div_ceil(BLOCK_SIZE) * BLOCK_SIZE;

    let mut dev = FileBackend::create(output_path, volume_bytes)
        .map_err(|err| BundlerError::Hfs(err.to_string()))?;
    let mut hfs =
        HfsPlus::format(&mut dev, &opts).map_err(|err| BundlerError::Hfs(err.to_string()))?;

    copy_dir_into_hfs(
        &mut hfs,
        &mut dev,
        req.app_dir,
        &root_hfs_app,
        req.app_dir,
        &mut Vec::new(),
    )?;

    hfs.create_symlink(&mut dev, "/Applications", "/Applications", 0o777, 0, 0, 0)
        .map_err(|err| BundlerError::Hfs(err.to_string()))?;

    write_bytes_to_hfs(&mut hfs, &mut dev, "/.DS_Store", req.ds_store_bytes, 0o644)?;
    set_invisible(&mut hfs, "/.DS_Store")?;

    if let Some(icon) = req.volume_icon_icns {
        write_bytes_to_hfs(&mut hfs, &mut dev, "/.VolumeIcon.icns", icon, 0o644)?;
        set_invisible(&mut hfs, "/.VolumeIcon.icns")?;
    }

    let volume_id = derive_volume_identifier(req.volume_seed);
    finalize_volume(&mut hfs, req.volume_icon_icns.is_some(), volume_id)?;

    hfs.flush(&mut dev)
        .map_err(|err| BundlerError::Hfs(err.to_string()))?;
    dev.sync()
        .map_err(|err| BundlerError::Hfs(err.to_string()))?;

    Ok(())
}

/// Finalizes Finder metadata on an HFS+ volume before flush:
/// - Sets `kHasCustomIcon` (`0x0400`) on the root folder catalog record when a volume icon exists.
/// - Sets `VolumeFinderInfo` word 2 (`open_folder`) to `ROOT_FOLDER_ID` (CNID 2) so Finder opens
///   the volume window on mount, along with a deterministic 64-bit volume identifier.
pub fn finalize_volume(hfs: &mut HfsPlus, has_volume_icon: bool, volume_id: u64) -> Result<()> {
    if has_volume_icon {
        let mut root_fi = hfs
            .finder_info("/")
            .map_err(|err| BundlerError::Hfs(err.to_string()))?;
        root_fi.set_finder_flags(root_fi.finder_flags() | flags::HAS_CUSTOM_ICON);
        hfs.set_finder_info("/", &root_fi)
            .map_err(|err| BundlerError::Hfs(err.to_string()))?;
    }

    let mut vfi = VolumeFinderInfo::default();
    vfi.set_open_folder(ROOT_FOLDER_ID);
    vfi.set_volume_identifier(volume_id.max(1));
    hfs.set_volume_finder_info(&vfi)
        .map_err(|err| BundlerError::Hfs(err.to_string()))?;

    Ok(())
}

fn set_invisible(hfs: &mut HfsPlus, path: &str) -> Result<()> {
    let mut fi = FinderInfo::default();
    fi.set_finder_flags(flags::IS_INVISIBLE);
    hfs.set_finder_info(path, &fi)
        .map_err(|err| BundlerError::Hfs(err.to_string()))
}

fn write_bytes_to_hfs<D: BlockDevice>(
    hfs: &mut HfsPlus,
    dev: &mut D,
    path: &str,
    data: &[u8],
    mode: u16,
) -> Result<()> {
    let mut cursor = Cursor::new(data);
    hfs.create_file(dev, path, &mut cursor, data.len() as u64, mode, 0, 0, 0)
        .map_err(|err| BundlerError::Hfs(err.to_string()))?;
    Ok(())
}

fn plan_tree(
    plan: &mut HfsPlusSizePlan,
    host_path: &Path,
    hfs_path: &str,
    root: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<()> {
    match classify_within(root, host_path, stack)? {
        ClassifiedPath::Symlink {
            link_target,
            resolved,
        } => {
            if crate::codemap::is_forbidden_symlink_within(root, &link_target, &resolved) {
                return Ok(());
            }
            plan.add_symlink(hfs_path, &link_target.to_string_lossy());
        }
        ClassifiedPath::Dir => {
            plan.add_dir(hfs_path);
            let mut entries: Vec<_> = fs::read_dir(host_path)
                .map_err(|err| BundlerError::io(host_path, err))?
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|err| BundlerError::io(host_path, err))?;
            entries.sort_by(|a, b| cmp_os_str_deterministic(&a.file_name(), &b.file_name()));
            for entry in entries {
                if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
                    continue;
                }
                let child_src = entry.path();
                if crate::codemap::is_forbidden_nested_entry(root, &child_src) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let child_hfs = format!("{hfs_path}/{name}");
                plan_tree(plan, &child_src, &child_hfs, root, stack)?;
            }
            stack.pop();
        }
        ClassifiedPath::File => {
            stack.pop();
            let meta =
                fs::symlink_metadata(host_path).map_err(|err| BundlerError::io(host_path, err))?;
            plan.add_file(hfs_path, meta.len());
        }
    }
    Ok(())
}

fn copy_dir_into_hfs<D: BlockDevice>(
    hfs: &mut HfsPlus,
    dev: &mut D,
    host_path: &Path,
    hfs_path: &str,
    root: &Path,
    stack: &mut Vec<PathBuf>,
) -> Result<()> {
    match classify_within(root, host_path, stack)? {
        ClassifiedPath::Symlink {
            link_target,
            resolved,
        } => {
            if crate::codemap::is_forbidden_symlink_within(root, &link_target, &resolved) {
                return Ok(());
            }
            hfs.create_symlink(
                dev,
                hfs_path,
                &link_target.to_string_lossy(),
                0o777,
                0,
                0,
                0,
            )
            .map_err(|err| BundlerError::Hfs(err.to_string()))?;
        }
        ClassifiedPath::Dir => {
            hfs.create_dir(dev, hfs_path, 0o755, 0, 0, 0)
                .map_err(|err| BundlerError::Hfs(err.to_string()))?;
            let mut entries: Vec<_> = fs::read_dir(host_path)
                .map_err(|err| BundlerError::io(host_path, err))?
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|err| BundlerError::io(host_path, err))?;
            entries.sort_by(|a, b| cmp_os_str_deterministic(&a.file_name(), &b.file_name()));
            for entry in entries {
                if crate::paths::is_macos_metadata_junk(&entry.file_name()) {
                    continue;
                }
                let child_src = entry.path();
                if crate::codemap::is_forbidden_nested_entry(root, &child_src) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let child_hfs = format!("{hfs_path}/{name}");
                copy_dir_into_hfs(hfs, dev, &child_src, &child_hfs, root, stack)?;
            }
            stack.pop();
        }
        ClassifiedPath::File => {
            stack.pop();
            let file = File::open(host_path).map_err(|err| BundlerError::io(host_path, err))?;
            let opened_meta = file
                .metadata()
                .map_err(|err| BundlerError::io(host_path, err))?;
            let len = opened_meta.len();
            let mode = file_mode_bits(&opened_meta, host_path, hfs_path);
            let mut limited = file.take(len);
            hfs.create_file(dev, hfs_path, &mut limited, len, mode, 0, 0, 0)
                .map_err(|err| BundlerError::Hfs(err.to_string()))?;
        }
    }
    Ok(())
}

fn file_mode_bits(meta: &fs::Metadata, host_path: &Path, hfs_path: &str) -> u16 {
    #[cfg(unix)]
    {
        let _ = (host_path, hfs_path);
        (bundled_file_mode(meta) & 0o7777) as u16
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        if hfs_path.contains("/Contents/MacOS/")
            || crate::macos::app::inspect_macho_file(host_path)
                .is_some_and(|info| info.is_executable)
        {
            0o755
        } else {
            0o644
        }
    }
}

fn derive_volume_identifier(seed: &str) -> u64 {
    let hash = digest::digest(&digest::SHA256, seed.as_bytes());
    let bytes: [u8; 8] = hash.as_ref()[..8].try_into().unwrap_or([1; 8]);
    u64::from_be_bytes(bytes).max(1)
}
