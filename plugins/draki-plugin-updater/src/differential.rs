use serde::{Deserialize, Serialize};
use updater_plus::{ByteRange, DownloadPlan, PlanOperation};

use crate::UpdaterError;

/// Summary of a completed update download and installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallSummary {
    pub used_differential: bool,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub reused_bytes: u64,
}

/// Converts every [`PlanOperation::Download`] in `plan` into an inclusive [`ByteRange`].
pub fn plan_download_ranges(plan: &DownloadPlan) -> Result<Vec<ByteRange>, UpdaterError> {
    let mut ranges = Vec::with_capacity(plan.range_count());
    for op in &plan.operations {
        if let PlanOperation::Download { offset, length } = *op {
            let range = ByteRange::from_offset_len(offset, length)
                .map_err(|err| UpdaterError::DifferentialFailed(err.to_string()))?;
            ranges.push(range);
        }
    }
    Ok(ranges)
}

#[cfg(not(target_arch = "wasm32"))]
mod desktop_impl {
    use std::fs::{self, File};
    use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};

    use aws_lc_rs::digest::{Context as DigestContext, SHA256};
    use semver::Version;
    use serde::{Deserialize, Serialize};
    use tempfile::NamedTempFile;
    use updater_plus::{DownloadPlan, PlanOperation};

    use crate::UpdaterError;

    const STREAM_IO_CHUNK_BYTES: usize = 64 * 1024;
    const MAX_BASELINE_META_BYTES: u64 = 64 * 1024;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct BaselineCacheMeta {
        version: String,
        platform_key: String,
        size: u64,
        sha256: String,
    }

    /// Reassembles the target artifact bytes by combining unchanged local spans from `old_bytes`
    /// with freshly fetched byte slices in `downloaded_ranges` according to `plan`.
    ///
    /// Internally delegates to streaming [`reconstruct_artifact_limited`] over temporary files.
    pub fn reconstruct_artifact(
        old_bytes: &[u8],
        plan: &DownloadPlan,
        downloaded_ranges: &[Vec<u8>],
    ) -> Result<Vec<u8>, UpdaterError> {
        let mut old_file = tempfile::tempfile().map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed to create temporary baseline file: {err}"
            ))
        })?;
        old_file.write_all(old_bytes).map_err(|err| {
            UpdaterError::DifferentialFailed(format!("failed to stage baseline bytes: {err}"))
        })?;
        old_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed to rewind temporary baseline file: {err}"
            ))
        })?;

        let mut out_file = tempfile::tempfile().map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed to create temporary output file: {err}"
            ))
        })?;
        let total_len = reconstruct_artifact_limited(
            &mut old_file,
            plan,
            downloaded_ranges,
            &mut out_file,
            crate::DEFAULT_MAX_ARTIFACT_BYTES,
        )?;

        let cap = usize::try_from(total_len).map_err(|_| {
            UpdaterError::DifferentialFailed(format!(
                "reconstructed artifact size {total_len} exceeds addressable memory"
            ))
        })?;
        let mut out = Vec::with_capacity(cap);
        out_file.read_to_end(&mut out).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed to read reconstructed artifact: {err}"
            ))
        })?;
        Ok(out)
    }

    /// Streams differential artifact reconstruction directly from `old_file` and `downloaded_ranges`
    /// into `out_file` using a bounded 64 KiB copy buffer, avoiding `2×` full-artifact RAM spikes.
    ///
    /// Rejects `plan.total_size` above `max_artifact_bytes` and validates all operation offsets and
    /// bounds before writing to `out_file`. On success, `out_file` is flushed, rewound to offset `0`,
    /// and its byte length (`plan.total_size`) is returned.
    pub fn reconstruct_artifact_limited(
        old_file: &mut File,
        plan: &DownloadPlan,
        downloaded_ranges: &[Vec<u8>],
        out_file: &mut File,
        max_artifact_bytes: u64,
    ) -> Result<u64, UpdaterError> {
        if plan.total_size > max_artifact_bytes {
            return Err(UpdaterError::DifferentialFailed(format!(
                "refusing to reconstruct artifact of {} bytes; limit is {max_artifact_bytes}",
                plan.total_size
            )));
        }
        let old_len = old_file
            .metadata()
            .map_err(|err| {
                UpdaterError::DifferentialFailed(format!(
                    "failed to query local baseline file metadata: {err}"
                ))
            })?
            .len();
        validate_reconstruction_inputs(old_len, plan, downloaded_ranges)?;

        out_file.set_len(0).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed to truncate output artifact file: {err}"
            ))
        })?;
        out_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::DifferentialFailed(format!("failed to seek output artifact file: {err}"))
        })?;

        let stream_res = (|| -> Result<(), UpdaterError> {
            let mut copy_buf = vec![0u8; STREAM_IO_CHUNK_BYTES];
            let mut range_idx = 0usize;
            for (op_idx, op) in plan.operations.iter().enumerate() {
                match *op {
                    PlanOperation::Copy {
                        old_offset, length, ..
                    } => {
                        old_file.seek(SeekFrom::Start(old_offset)).map_err(|err| {
                        UpdaterError::DifferentialFailed(format!(
                            "failed to seek baseline file to offset {old_offset} for copy operation {op_idx}: {err}"
                        ))
                    })?;
                        let mut remaining = length;
                        while remaining > 0 {
                            let to_read = (remaining.min(copy_buf.len() as u64)) as usize;
                            let read_n = old_file.read(&mut copy_buf[..to_read]).map_err(|err| {
                            UpdaterError::DifferentialFailed(format!(
                                "failed reading baseline file during copy operation {op_idx}: {err}"
                            ))
                        })?;
                            if read_n == 0 {
                                return Err(UpdaterError::DifferentialFailed(format!(
                                    "unexpected EOF reading baseline file during copy operation {op_idx} ({remaining} bytes remaining)"
                                )));
                            }
                            out_file.write_all(&copy_buf[..read_n]).map_err(|err| {
                            UpdaterError::DifferentialFailed(format!(
                                "failed writing reconstructed span during copy operation {op_idx}: {err}"
                            ))
                        })?;
                            remaining -= read_n as u64;
                        }
                    }
                    PlanOperation::Download { .. } => {
                        out_file
                        .write_all(&downloaded_ranges[range_idx])
                        .map_err(|err| {
                            UpdaterError::DifferentialFailed(format!(
                                "failed writing downloaded range {range_idx} for operation {op_idx}: {err}"
                            ))
                        })?;
                        range_idx += 1;
                    }
                }
            }

            out_file.flush().map_err(|err| {
                UpdaterError::DifferentialFailed(format!(
                    "failed flushing reconstructed artifact: {err}"
                ))
            })?;
            out_file.seek(SeekFrom::Start(0)).map_err(|err| {
                UpdaterError::DifferentialFailed(format!(
                    "failed rewinding reconstructed artifact: {err}"
                ))
            })?;
            Ok(())
        })();

        if let Err(err) = stream_res {
            let _ = out_file.set_len(0);
            let _ = out_file.seek(SeekFrom::Start(0));
            return Err(err);
        }

        Ok(plan.total_size)
    }

    /// Atomically stores a verified package file inside `cache_dir` as the local FastCDC baseline
    /// for `(version, platform_key)` using streaming 64 KiB I/O, records its SHA-256 sidecar metadata,
    /// and prunes older cached versions for the same `platform_key`.
    pub fn store_baseline_package(
        cache_dir: &Path,
        version: &Version,
        platform_key: &str,
        artifact_file: &mut File,
    ) -> Result<PathBuf, UpdaterError> {
        let safe_platform = validate_cache_platform_key(platform_key)?;
        ensure_secure_cache_dir(cache_dir)?;

        artifact_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed to rewind artifact before caching: {err}"
            ))
        })?;

        let mut staged_pkg = NamedTempFile::new_in(cache_dir).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed to create staged baseline file in {}: {err}",
                cache_dir.display()
            ))
        })?;
        restrict_temp_file_permissions(staged_pkg.as_file())?;

        let mut digest_ctx = DigestContext::new(&SHA256);
        let mut buf = vec![0u8; STREAM_IO_CHUNK_BYTES];
        let mut total_bytes = 0u64;
        loop {
            let n = artifact_file.read(&mut buf).map_err(|err| {
                UpdaterError::DifferentialFailed(format!(
                    "failed reading artifact for cache: {err}"
                ))
            })?;
            if n == 0 {
                break;
            }
            staged_pkg.write_all(&buf[..n]).map_err(|err| {
                UpdaterError::DifferentialFailed(format!(
                    "failed writing staged baseline cache: {err}"
                ))
            })?;
            digest_ctx.update(&buf[..n]);
            total_bytes = total_bytes.saturating_add(n as u64);
        }
        staged_pkg.flush().map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed flushing staged baseline cache: {err}"
            ))
        })?;

        let sha256 = crate::manifest::encode_hex_lower(digest_ctx.finish().as_ref());
        let meta = BaselineCacheMeta {
            version: version.to_string(),
            platform_key: safe_platform.to_string(),
            size: total_bytes,
            sha256,
        };
        let meta_bytes = serde_json::to_vec(&meta).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed to serialize baseline metadata: {err}"
            ))
        })?;

        let (pkg_name, meta_name) = baseline_entry_names(safe_platform, version);
        let pkg_path = cache_dir.join(&pkg_name);
        let meta_path = cache_dir.join(&meta_name);

        let mut staged_meta = NamedTempFile::new_in(cache_dir).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed to create staged baseline metadata in {}: {err}",
                cache_dir.display()
            ))
        })?;
        restrict_temp_file_permissions(staged_meta.as_file())?;
        staged_meta.write_all(&meta_bytes).map_err(|err| {
            UpdaterError::DifferentialFailed(format!("failed writing baseline metadata: {err}"))
        })?;
        staged_meta.flush().map_err(|err| {
            UpdaterError::DifferentialFailed(format!("failed flushing baseline metadata: {err}"))
        })?;

        reject_if_symlink(&pkg_path)?;
        reject_if_symlink(&meta_path)?;
        prepare_overwrite_target(&meta_path);
        prepare_overwrite_target(&pkg_path);

        // Remove any previous sidecar metadata before replacing `.pkg` so an interrupted store
        // can never leave a mismatched `(new_pkg, old_meta)` pair on disk.
        let _ = fs::remove_file(&meta_path);

        staged_pkg.persist(&pkg_path).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed persisting baseline package to {}: {err}",
                pkg_path.display()
            ))
        })?;

        if let Err(err) = staged_meta.persist(&meta_path) {
            let _ = fs::remove_file(&pkg_path);
            return Err(UpdaterError::DifferentialFailed(format!(
                "failed persisting baseline metadata to {}: {err}",
                meta_path.display()
            )));
        }

        prune_stale_baselines(cache_dir, safe_platform, &pkg_name, &meta_name);

        artifact_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed rewinding artifact after caching: {err}"
            ))
        })?;
        Ok(pkg_path)
    }

    /// Loads and verifies a cached baseline package [`File`] for `(version, platform_key)` from
    /// `cache_dir` using streaming SHA-256 verification.
    ///
    /// Returns `Ok(None)` if no cached baseline exists for `(version, platform_key)`. If a cached
    /// entry fails symlink, size, or SHA-256 checks, the corrupt cache files are removed and an error
    /// is returned.
    pub fn load_baseline_package(
        cache_dir: &Path,
        version: &Version,
        platform_key: &str,
    ) -> Result<Option<File>, UpdaterError> {
        load_baseline_package_limited(cache_dir, version, platform_key, None)
    }

    pub(crate) fn load_baseline_package_limited(
        cache_dir: &Path,
        version: &Version,
        platform_key: &str,
        max_artifact_bytes: Option<u64>,
    ) -> Result<Option<File>, UpdaterError> {
        let safe_platform = validate_cache_platform_key(platform_key)?;
        let dir_meta = match fs::symlink_metadata(cache_dir) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(UpdaterError::DifferentialFailed(format!(
                    "failed to inspect baseline cache directory {}: {err}",
                    cache_dir.display()
                )));
            }
        };
        if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
            return Err(UpdaterError::DifferentialFailed(format!(
                "refusing unsafe baseline cache directory {}",
                cache_dir.display()
            )));
        }

        let (pkg_name, meta_name) = baseline_entry_names(safe_platform, version);
        let pkg_path = cache_dir.join(&pkg_name);
        let meta_path = cache_dir.join(&meta_name);

        let pkg_fs_meta = match fs::symlink_metadata(&pkg_path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(UpdaterError::DifferentialFailed(format!(
                    "failed to inspect cached baseline {}: {err}",
                    pkg_path.display()
                )));
            }
        };
        let sidecar_fs_meta = match fs::symlink_metadata(&meta_path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(UpdaterError::DifferentialFailed(format!(
                    "failed to inspect cached baseline metadata {}: {err}",
                    meta_path.display()
                )));
            }
        };

        if pkg_fs_meta.file_type().is_symlink()
            || !pkg_fs_meta.is_file()
            || sidecar_fs_meta.file_type().is_symlink()
            || !sidecar_fs_meta.is_file()
        {
            return Err(UpdaterError::DifferentialFailed(format!(
                "refusing non-regular or symlinked baseline cache entry in {}",
                cache_dir.display()
            )));
        }

        let raw_meta =
            read_verified_regular_meta(&meta_path, &sidecar_fs_meta).inspect_err(|_| {
                evict_cache_pair(&pkg_path, &meta_path);
            })?;
        let parsed_meta: BaselineCacheMeta = serde_json::from_str(&raw_meta).map_err(|err| {
            evict_cache_pair(&pkg_path, &meta_path);
            UpdaterError::DifferentialFailed(format!("corrupt baseline metadata JSON: {err}"))
        })?;

        if parsed_meta.version != version.to_string() || parsed_meta.platform_key != safe_platform {
            evict_cache_pair(&pkg_path, &meta_path);
            return Err(UpdaterError::DifferentialFailed(
                "baseline metadata version/platform binding mismatch".to_string(),
            ));
        }

        let mut file = File::open(&pkg_path).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed opening cached baseline {}: {err}",
                pkg_path.display()
            ))
        })?;
        let opened_meta = file.metadata().map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed querying cached baseline length {}: {err}",
                pkg_path.display()
            ))
        })?;
        if !opened_meta.file_type().is_file() || !same_file_identity(&pkg_fs_meta, &opened_meta) {
            return Err(UpdaterError::DifferentialFailed(format!(
                "cached baseline {} changed during open (refusing potential symlink swap)",
                pkg_path.display()
            )));
        }
        let actual_len = opened_meta.len();
        if actual_len != parsed_meta.size {
            drop(file);
            evict_cache_pair(&pkg_path, &meta_path);
            return Err(UpdaterError::SizeMismatch {
                expected: parsed_meta.size,
                actual: actual_len,
            });
        }
        if let Some(limit) = max_artifact_bytes
            && actual_len > limit
        {
            return Err(UpdaterError::DifferentialFailed(format!(
                "cached baseline size {actual_len} exceeds max artifact bytes {limit}"
            )));
        }

        if let Err(err) = crate::manifest::verify_sha256_reader(&mut file, &parsed_meta.sha256) {
            drop(file);
            evict_cache_pair(&pkg_path, &meta_path);
            return Err(err);
        }

        file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed rewinding verified baseline file: {err}"
            ))
        })?;
        Ok(Some(file))
    }

    fn read_verified_regular_meta(
        meta_path: &Path,
        link_meta: &fs::Metadata,
    ) -> Result<String, UpdaterError> {
        if link_meta.len() > MAX_BASELINE_META_BYTES {
            return Err(UpdaterError::DifferentialFailed(format!(
                "baseline metadata {} exceeds {} bytes",
                meta_path.display(),
                MAX_BASELINE_META_BYTES
            )));
        }
        let file = File::open(meta_path).map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed reading baseline metadata {}: {err}",
                meta_path.display()
            ))
        })?;
        let opened_meta = file.metadata().map_err(|err| {
            UpdaterError::DifferentialFailed(format!(
                "failed inspecting opened baseline metadata {}: {err}",
                meta_path.display()
            ))
        })?;
        if !opened_meta.file_type().is_file() || !same_file_identity(link_meta, &opened_meta) {
            return Err(UpdaterError::DifferentialFailed(format!(
                "baseline metadata {} changed during open",
                meta_path.display()
            )));
        }
        if opened_meta.len() > MAX_BASELINE_META_BYTES {
            return Err(UpdaterError::DifferentialFailed(format!(
                "baseline metadata {} exceeds {} bytes",
                meta_path.display(),
                MAX_BASELINE_META_BYTES
            )));
        }
        let mut bytes = Vec::with_capacity(opened_meta.len() as usize);
        file.take(MAX_BASELINE_META_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|err| {
                UpdaterError::DifferentialFailed(format!(
                    "failed reading baseline metadata {}: {err}",
                    meta_path.display()
                ))
            })?;
        if bytes.len() as u64 > MAX_BASELINE_META_BYTES {
            return Err(UpdaterError::DifferentialFailed(format!(
                "baseline metadata {} exceeds {} bytes",
                meta_path.display(),
                MAX_BASELINE_META_BYTES
            )));
        }
        String::from_utf8(bytes).map_err(|err| {
            UpdaterError::DifferentialFailed(format!("invalid UTF-8 baseline metadata: {err}"))
        })
    }

    fn evict_cache_pair(pkg_path: &Path, meta_path: &Path) {
        prepare_overwrite_target(pkg_path);
        prepare_overwrite_target(meta_path);
        let _ = fs::remove_file(pkg_path);
        let _ = fs::remove_file(meta_path);
    }

    fn prepare_overwrite_target(path: &Path) {
        if let Ok(meta) = fs::symlink_metadata(path)
            && !meta.file_type().is_symlink()
            && meta.permissions().readonly()
        {
            let mut perms = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }

    #[cfg(unix)]
    fn same_file_identity(link_meta: &fs::Metadata, opened_meta: &fs::Metadata) -> bool {
        use std::os::unix::fs::MetadataExt;
        (link_meta.dev(), link_meta.ino()) == (opened_meta.dev(), opened_meta.ino())
    }

    #[cfg(not(unix))]
    fn same_file_identity(link_meta: &fs::Metadata, opened_meta: &fs::Metadata) -> bool {
        link_meta.len() == opened_meta.len()
    }

    fn baseline_entry_names(safe_platform: &str, version: &Version) -> (String, String) {
        let stem = format!("baseline-{safe_platform}-{version}");
        (format!("{stem}.pkg"), format!("{stem}.meta.json"))
    }

    fn validate_cache_platform_key(platform_key: &str) -> Result<&str, UpdaterError> {
        let trimmed = platform_key.trim();
        if trimmed.is_empty()
            || trimmed.len() > 128
            || trimmed == "."
            || trimmed == ".."
            || !trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(UpdaterError::InvalidConfig(format!(
                "invalid baseline cache platform key `{platform_key}`"
            )));
        }
        Ok(trimmed)
    }

    fn ensure_secure_cache_dir(cache_dir: &Path) -> Result<(), UpdaterError> {
        match fs::symlink_metadata(cache_dir) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(UpdaterError::DifferentialFailed(format!(
                        "refusing symlinked or non-directory baseline cache path {}",
                        cache_dir.display()
                    )));
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(cache_dir, fs::Permissions::from_mode(0o700));
                }
                Ok(())
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    let mut builder = fs::DirBuilder::new();
                    builder.recursive(true).mode(0o700);
                    builder.create(cache_dir).map_err(|create_err| {
                        UpdaterError::DifferentialFailed(format!(
                            "failed to create baseline cache directory {}: {create_err}",
                            cache_dir.display()
                        ))
                    })
                }
                #[cfg(not(unix))]
                {
                    fs::create_dir_all(cache_dir).map_err(|create_err| {
                        UpdaterError::DifferentialFailed(format!(
                            "failed to create baseline cache directory {}: {create_err}",
                            cache_dir.display()
                        ))
                    })
                }
            }
            Err(err) => Err(UpdaterError::DifferentialFailed(format!(
                "failed to inspect baseline cache directory {}: {err}",
                cache_dir.display()
            ))),
        }
    }

    fn restrict_temp_file_permissions(file: &File) -> Result<(), UpdaterError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|err| {
                    UpdaterError::DifferentialFailed(format!(
                        "failed to set 0600 permissions on staged baseline file: {err}"
                    ))
                })?;
        }
        #[cfg(not(unix))]
        let _ = file;
        Ok(())
    }

    fn reject_if_symlink(path: &Path) -> Result<(), UpdaterError> {
        if let Ok(meta) = fs::symlink_metadata(path)
            && meta.file_type().is_symlink()
        {
            return Err(UpdaterError::DifferentialFailed(format!(
                "refusing to overwrite symlinked cache entry {}",
                path.display()
            )));
        }
        Ok(())
    }

    fn prune_stale_baselines(
        cache_dir: &Path,
        safe_platform: &str,
        keep_pkg_name: &str,
        keep_meta_name: &str,
    ) {
        let prefix = format!("baseline-{safe_platform}-");
        let Ok(entries) = fs::read_dir(cache_dir) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if !name_str.starts_with(&prefix) {
                continue;
            }
            if name_str == keep_pkg_name || name_str == keep_meta_name {
                continue;
            }
            if name_str.ends_with(".pkg") || name_str.ends_with(".meta.json") {
                let path = entry.path();
                prepare_overwrite_target(&path);
                let _ = fs::remove_file(path);
            }
        }
    }

    fn validate_reconstruction_inputs(
        old_len: u64,
        plan: &DownloadPlan,
        downloaded_ranges: &[Vec<u8>],
    ) -> Result<(), UpdaterError> {
        let expected_ranges = plan.range_count();
        if downloaded_ranges.len() != expected_ranges {
            return Err(UpdaterError::DifferentialFailed(format!(
                "downloaded range count mismatch: expected {expected_ranges}, got {}",
                downloaded_ranges.len()
            )));
        }

        let mut cursor = 0u64;
        let mut range_idx = 0usize;

        for (op_idx, op) in plan.operations.iter().enumerate() {
            match *op {
                PlanOperation::Copy {
                    old_offset,
                    new_offset,
                    length,
                } => {
                    if new_offset != cursor {
                        return Err(UpdaterError::DifferentialFailed(format!(
                            "copy operation {op_idx} at new_offset {new_offset} does not match expected cursor {cursor}"
                        )));
                    }
                    let old_end = old_offset.checked_add(length).ok_or_else(|| {
                    UpdaterError::DifferentialFailed(format!(
                        "copy operation {op_idx} offset {old_offset} + length {length} overflows u64"
                    ))
                })?;
                    if old_end > old_len {
                        return Err(UpdaterError::DifferentialFailed(format!(
                            "copy operation {op_idx} span [{old_offset}..{old_end}) exceeds local baseline length {old_len}"
                        )));
                    }
                    cursor = cursor.checked_add(length).ok_or_else(|| {
                        UpdaterError::DifferentialFailed(format!(
                            "copy operation {op_idx} advances output cursor past u64::MAX"
                        ))
                    })?;
                }
                PlanOperation::Download { offset, length } => {
                    if offset != cursor {
                        return Err(UpdaterError::DifferentialFailed(format!(
                            "download operation {op_idx} at offset {offset} does not match expected cursor {cursor}"
                        )));
                    }
                    let chunk_len = downloaded_ranges[range_idx].len() as u64;
                    if chunk_len != length {
                        return Err(UpdaterError::DifferentialFailed(format!(
                            "downloaded range {range_idx} length mismatch: expected {length} bytes, got {chunk_len} bytes"
                        )));
                    }
                    range_idx += 1;
                    cursor = cursor.checked_add(length).ok_or_else(|| {
                        UpdaterError::DifferentialFailed(format!(
                            "download operation {op_idx} advances output cursor past u64::MAX"
                        ))
                    })?;
                }
            }
        }

        if cursor != plan.total_size {
            return Err(UpdaterError::DifferentialFailed(format!(
                "plan operations cover {cursor} bytes, expected total_size {}",
                plan.total_size
            )));
        }

        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::plan_download_ranges;
        use tempfile::TempDir;
        use updater_plus::ByteRange;

        #[test]
        fn plan_download_ranges_converts_downloads_and_rejects_invalid_spans() {
            let mixed_plan = DownloadPlan {
                operations: vec![
                    PlanOperation::Copy {
                        old_offset: 0,
                        new_offset: 0,
                        length: 100,
                    },
                    PlanOperation::Download {
                        offset: 100,
                        length: 50,
                    },
                    PlanOperation::Copy {
                        old_offset: 150,
                        new_offset: 150,
                        length: 150,
                    },
                    PlanOperation::Download {
                        offset: 300,
                        length: 1,
                    },
                ],
                total_size: 301,
                reused_bytes: 250,
                download_bytes: 51,
            };
            assert_eq!(
                plan_download_ranges(&mixed_plan).unwrap(),
                vec![
                    ByteRange {
                        start: 100,
                        end: 149
                    },
                    ByteRange {
                        start: 300,
                        end: 300
                    },
                ]
            );

            let empty_plan = DownloadPlan {
                operations: vec![],
                total_size: 0,
                reused_bytes: 0,
                download_bytes: 0,
            };
            assert!(plan_download_ranges(&empty_plan).unwrap().is_empty());

            let copy_only_plan = DownloadPlan {
                operations: vec![PlanOperation::Copy {
                    old_offset: 0,
                    new_offset: 0,
                    length: 16,
                }],
                total_size: 16,
                reused_bytes: 16,
                download_bytes: 0,
            };
            assert!(plan_download_ranges(&copy_only_plan).unwrap().is_empty());

            // Valid upper-bound 1-byte inclusive range at u64::MAX.
            let max_boundary_plan = DownloadPlan {
                operations: vec![PlanOperation::Download {
                    offset: u64::MAX,
                    length: 1,
                }],
                total_size: 1,
                reused_bytes: 0,
                download_bytes: 1,
            };
            assert_eq!(
                plan_download_ranges(&max_boundary_plan).unwrap(),
                vec![ByteRange {
                    start: u64::MAX,
                    end: u64::MAX,
                }]
            );

            // Zero-length Download after a valid Download must still be rejected.
            let zero_len_plan = DownloadPlan {
                operations: vec![
                    PlanOperation::Download {
                        offset: 0,
                        length: 10,
                    },
                    PlanOperation::Download {
                        offset: 10,
                        length: 0,
                    },
                ],
                total_size: 10,
                reused_bytes: 0,
                download_bytes: 10,
            };
            assert!(matches!(
                plan_download_ranges(&zero_len_plan),
                Err(UpdaterError::DifferentialFailed(ref msg)) if !msg.is_empty()
            ));

            let overflow_plan = DownloadPlan {
                operations: vec![PlanOperation::Download {
                    offset: u64::MAX,
                    length: 2,
                }],
                total_size: 2,
                reused_bytes: 0,
                download_bytes: 2,
            };
            assert!(matches!(
                plan_download_ranges(&overflow_plan),
                Err(UpdaterError::DifferentialFailed(ref msg)) if !msg.is_empty()
            ));
        }

        #[test]
        fn reconstruct_artifact_assembles_exact_bytes_and_rejects_boundary_violations() {
            let old_bytes = b"HEADER--UNCHANGED--TAIL".to_vec();
            let valid_plan = DownloadPlan {
                operations: vec![
                    PlanOperation::Copy {
                        old_offset: 0,
                        new_offset: 0,
                        length: 8,
                    },
                    PlanOperation::Download {
                        offset: 8,
                        length: 5,
                    },
                    PlanOperation::Copy {
                        old_offset: 19,
                        new_offset: 13,
                        length: 4,
                    },
                ],
                total_size: 17,
                reused_bytes: 12,
                download_bytes: 5,
            };

            let reconstructed =
                reconstruct_artifact(&old_bytes, &valid_plan, &[b"PATCH".to_vec()]).unwrap();
            assert_eq!(reconstructed, b"HEADER--PATCHTAIL");

            // Multi-range interleaved plan with duplicate and out-of-order Copy spans (FastCDC dedup).
            let multi_plan = DownloadPlan {
                operations: vec![
                    PlanOperation::Download {
                        offset: 0,
                        length: 3,
                    },
                    PlanOperation::Copy {
                        old_offset: 19,
                        new_offset: 3,
                        length: 4,
                    },
                    PlanOperation::Download {
                        offset: 7,
                        length: 2,
                    },
                    PlanOperation::Copy {
                        old_offset: 19,
                        new_offset: 9,
                        length: 4,
                    },
                ],
                total_size: 13,
                reused_bytes: 8,
                download_bytes: 5,
            };
            assert_eq!(
                reconstruct_artifact(&old_bytes, &multi_plan, &[b"ABC".to_vec(), b"DE".to_vec()])
                    .unwrap(),
                b"ABCTAILDETAIL"
            );

            // Empty artifact plan (0 operations, 0 total_size).
            let empty_plan = DownloadPlan {
                operations: vec![],
                total_size: 0,
                reused_bytes: 0,
                download_bytes: 0,
            };
            assert_eq!(
                reconstruct_artifact(&[], &empty_plan, &[]).unwrap(),
                Vec::<u8>::new()
            );

            // Range count mismatch: too few and too many ranges.
            assert!(matches!(
                reconstruct_artifact(&old_bytes, &valid_plan, &[]),
                Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("range count mismatch")
            ));
            assert!(matches!(
                reconstruct_artifact(
                    &old_bytes,
                    &valid_plan,
                    &[b"PATCH".to_vec(), b"EXTRA".to_vec()]
                ),
                Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("range count mismatch")
            ));

            // Short and oversized downloaded range chunks.
            for bad_chunk in [b"PAT".to_vec(), b"PATCH!".to_vec()] {
                assert!(matches!(
                    reconstruct_artifact(&old_bytes, &valid_plan, &[bad_chunk]),
                    Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("length mismatch")
                ));
            }

            // Out-of-bounds Copy span (past old_bytes.len()) and u64 arithmetic overflow.
            let oob_copy_plan = DownloadPlan {
                operations: vec![PlanOperation::Copy {
                    old_offset: 20,
                    new_offset: 0,
                    length: 10,
                }],
                total_size: 10,
                reused_bytes: 10,
                download_bytes: 0,
            };
            assert!(matches!(
                reconstruct_artifact(&old_bytes, &oob_copy_plan, &[]),
                Err(UpdaterError::DifferentialFailed(ref msg))
                    if msg.contains("exceeds local baseline length")
            ));

            let overflow_copy_plan = DownloadPlan {
                operations: vec![PlanOperation::Copy {
                    old_offset: u64::MAX - 2,
                    new_offset: 0,
                    length: 10,
                }],
                total_size: 10,
                reused_bytes: 10,
                download_bytes: 0,
            };
            assert!(matches!(
                reconstruct_artifact(&old_bytes, &overflow_copy_plan, &[]),
                Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("overflows u64")
            ));

            // Non-contiguous Copy new_offset and Download offset (both gap and overlap).
            let copy_gap_plan = DownloadPlan {
                operations: vec![PlanOperation::Copy {
                    old_offset: 0,
                    new_offset: 4,
                    length: 4,
                }],
                total_size: 8,
                reused_bytes: 4,
                download_bytes: 0,
            };
            assert!(matches!(
                reconstruct_artifact(&old_bytes, &copy_gap_plan, &[]),
                Err(UpdaterError::DifferentialFailed(ref msg))
                    if msg.contains("copy operation 0") && msg.contains("does not match expected cursor")
            ));

            let download_gap_plan = DownloadPlan {
                operations: vec![
                    PlanOperation::Copy {
                        old_offset: 0,
                        new_offset: 0,
                        length: 4,
                    },
                    PlanOperation::Download {
                        offset: 5,
                        length: 2,
                    },
                ],
                total_size: 7,
                reused_bytes: 4,
                download_bytes: 2,
            };
            assert!(matches!(
                reconstruct_artifact(&old_bytes, &download_gap_plan, &[b"XY".to_vec()]),
                Err(UpdaterError::DifferentialFailed(ref msg))
                    if msg.contains("download operation 1")
                        && msg.contains("does not match expected cursor")
            ));

            // Mismatched plan.total_size: both cursor < total_size and cursor > total_size.
            let under_total_plan = DownloadPlan {
                operations: vec![PlanOperation::Copy {
                    old_offset: 0,
                    new_offset: 0,
                    length: 4,
                }],
                total_size: 8,
                reused_bytes: 4,
                download_bytes: 0,
            };
            assert!(matches!(
                reconstruct_artifact(&old_bytes, &under_total_plan, &[]),
                Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("expected total_size")
            ));

            let over_total_plan = DownloadPlan {
                operations: vec![PlanOperation::Copy {
                    old_offset: 0,
                    new_offset: 0,
                    length: 8,
                }],
                total_size: 4,
                reused_bytes: 8,
                download_bytes: 0,
            };
            assert!(matches!(
                reconstruct_artifact(&old_bytes, &over_total_plan, &[]),
                Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("expected total_size")
            ));
        }

        #[test]
        fn streaming_file_to_file_reconstruction_handles_multi_chunk_spans_and_enforces_limit() {
            // 320 KiB baseline spanning > 5 × 64 KiB streaming chunks.
            let old_data: Vec<u8> = (0..(320 * 1024))
                .map(|idx| ((idx * 31 + 17) & 0xff) as u8)
                .collect();
            let mut old_file = tempfile::tempfile().unwrap();
            old_file.write_all(&old_data).unwrap();

            let patch_mid = vec![0xAAu8; 70 * 1024];
            let plan = DownloadPlan {
                operations: vec![
                    PlanOperation::Copy {
                        old_offset: 16 * 1024,
                        new_offset: 0,
                        length: 200 * 1024,
                    },
                    PlanOperation::Download {
                        offset: 200 * 1024,
                        length: patch_mid.len() as u64,
                    },
                    PlanOperation::Copy {
                        old_offset: 0,
                        new_offset: 270 * 1024,
                        length: 96 * 1024,
                    },
                ],
                total_size: (200 + 70 + 96) * 1024,
                reused_bytes: 296 * 1024,
                download_bytes: 70 * 1024,
            };

            // Pre-populate dirty bytes in out_file to verify truncation & rewind semantics.
            let mut out_file = tempfile::tempfile().unwrap();
            out_file.write_all(&[0xFFu8; 1024]).unwrap();

            // Limit rejection happens before mutating out_file past limit.
            assert!(matches!(
                reconstruct_artifact_limited(
                    &mut old_file,
                    &plan,
                    std::slice::from_ref(&patch_mid),
                    &mut out_file,
                    128 * 1024,
                ),
                Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("limit is")
            ));

            // Mid-stream failure after op 0 (`Download`) already wrote 8 KiB to `out_file` must
            // truncate partial bytes back to 0 so callers never observe half-written artifacts.
            let tmp = TempDir::new().unwrap();
            let unrd_path = tmp.path().join("write-only-baseline.bin");
            fs::write(&unrd_path, vec![0xAA_u8; 16 * 1024]).unwrap();
            let mut write_only_old = fs::OpenOptions::new().write(true).open(&unrd_path).unwrap();
            let mid_fail_plan = DownloadPlan {
                operations: vec![
                    PlanOperation::Download {
                        offset: 0,
                        length: 8 * 1024,
                    },
                    PlanOperation::Copy {
                        old_offset: 0,
                        new_offset: 8 * 1024,
                        length: 8 * 1024,
                    },
                ],
                total_size: 16 * 1024,
                reused_bytes: 8 * 1024,
                download_bytes: 8 * 1024,
            };
            assert!(matches!(
                reconstruct_artifact_limited(
                    &mut write_only_old,
                    &mid_fail_plan,
                    &[vec![0xEE_u8; 8 * 1024]],
                    &mut out_file,
                    1024 * 1024,
                ),
                Err(UpdaterError::DifferentialFailed(ref msg))
                    if msg.contains("failed reading baseline file during copy operation 1")
            ));
            assert_eq!(
                out_file.metadata().unwrap().len(),
                0,
                "mid-stream reconstruction failure must truncate partial output back to 0 bytes"
            );

            let written = reconstruct_artifact_limited(
                &mut old_file,
                &plan,
                std::slice::from_ref(&patch_mid),
                &mut out_file,
                1024 * 1024,
            )
            .unwrap();
            assert_eq!(written, plan.total_size);

            let mut actual = Vec::new();
            out_file.read_to_end(&mut actual).unwrap();

            let mut expected = Vec::with_capacity(plan.total_size as usize);
            expected.extend_from_slice(&old_data[(16 * 1024)..(216 * 1024)]);
            expected.extend_from_slice(&patch_mid);
            expected.extend_from_slice(&old_data[..(96 * 1024)]);
            assert_eq!(actual, expected);
        }

        #[test]
        fn baseline_package_cache_stores_verifies_prunes_stale_versions_and_evicts_corrupt_entries()
        {
            let tmp = TempDir::new().unwrap();
            let cache_dir = tmp.path().join("updater-cache");
            let v1 = Version::new(1, 0, 0);
            let v2 = Version::new(1, 1, 0);
            let platform = "aarch64-apple-darwin";

            // Missing cache directory / version returns Ok(None).
            assert!(
                load_baseline_package(&cache_dir, &v1, platform)
                    .unwrap()
                    .is_none()
            );

            // Reject traversal in platform_key.
            let mut dummy = tempfile::tempfile().unwrap();
            assert!(matches!(
                store_baseline_package(&cache_dir, &v1, "../evil", &mut dummy),
                Err(UpdaterError::InvalidConfig(_))
            ));

            // Store v1 (180 KiB > 64 KiB streaming buffer).
            let v1_bytes: Vec<u8> = (0..(180 * 1024)).map(|i| (i % 251) as u8).collect();
            let mut v1_file = tempfile::tempfile().unwrap();
            v1_file.write_all(&v1_bytes).unwrap();
            let v1_path = store_baseline_package(&cache_dir, &v1, platform, &mut v1_file).unwrap();
            assert!(v1_path.is_file());

            // Load v1 and verify exact contents.
            let mut loaded_v1 = load_baseline_package(&cache_dir, &v1, platform)
                .unwrap()
                .expect("v1 baseline must exist");
            let mut loaded_v1_bytes = Vec::new();
            loaded_v1.read_to_end(&mut loaded_v1_bytes).unwrap();
            assert_eq!(loaded_v1_bytes, v1_bytes);

            // Storing v2 for the same platform prunes v1 while keeping other platforms untouched.
            let linux_platform = "x86_64-unknown-linux-gnu";
            let mut linux_file = tempfile::tempfile().unwrap();
            linux_file.write_all(b"linux-v1-payload").unwrap();
            let linux_path =
                store_baseline_package(&cache_dir, &v1, linux_platform, &mut linux_file).unwrap();

            let v2_bytes = b"macos-v2-updated-payload".to_vec();
            let mut v2_file = tempfile::tempfile().unwrap();
            v2_file.write_all(&v2_bytes).unwrap();
            let v2_path = store_baseline_package(&cache_dir, &v2, platform, &mut v2_file).unwrap();

            assert!(
                !v1_path.exists(),
                "stale v1 macOS baseline should be pruned"
            );
            assert!(
                load_baseline_package(&cache_dir, &v1, platform)
                    .unwrap()
                    .is_none()
            );
            assert!(
                linux_path.is_file(),
                "other platform baseline must remain intact"
            );
            assert!(v2_path.is_file());

            // Tampering with cached v2 bytes triggers SHA-256 IntegrityMismatch and self-heals by evicting
            // BOTH .pkg and .meta.json.
            let v2_meta_path = cache_dir.join(format!("baseline-{platform}-{v2}.meta.json"));
            let mut tampered = v2_bytes.clone();
            tampered[0] ^= 0xff;
            fs::write(&v2_path, &tampered).unwrap();
            assert!(matches!(
                load_baseline_package(&cache_dir, &v2, platform),
                Err(UpdaterError::IntegrityMismatch { .. })
            ));
            assert!(
                !v2_path.exists() && !v2_meta_path.exists(),
                "corrupt baseline and sidecar metadata must both be evicted on mismatch"
            );
            assert!(
                load_baseline_package(&cache_dir, &v2, platform)
                    .unwrap()
                    .is_none()
            );

            // Re-storing over an existing (including read-only) same-version entry replaces atomically.
            store_baseline_package(&cache_dir, &v2, platform, &mut v2_file).unwrap();
            let mut ro_perms = fs::metadata(&v2_path).unwrap().permissions();
            ro_perms.set_readonly(true);
            fs::set_permissions(&v2_path, ro_perms).unwrap();
            let mut v2_replacement = tempfile::tempfile().unwrap();
            v2_replacement
                .write_all(b"macos-v2-rebuilt-payload")
                .unwrap();
            store_baseline_package(&cache_dir, &v2, platform, &mut v2_replacement).unwrap();
            let mut reloaded_v2 = Vec::new();
            load_baseline_package(&cache_dir, &v2, platform)
                .unwrap()
                .unwrap()
                .read_to_end(&mut reloaded_v2)
                .unwrap();
            assert_eq!(reloaded_v2, b"macos-v2-rebuilt-payload");

            // Size mismatch, corrupt metadata JSON, oversized metadata, and cross-version replay all evict both files.
            fs::write(&v2_path, b"short").unwrap();
            assert!(matches!(
                load_baseline_package(&cache_dir, &v2, platform),
                Err(UpdaterError::SizeMismatch { .. })
            ));
            assert!(!v2_path.exists() && !v2_meta_path.exists());

            store_baseline_package(&cache_dir, &v2, platform, &mut v2_file).unwrap();
            assert!(matches!(
                load_baseline_package_limited(&cache_dir, &v2, platform, Some(4)),
                Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("exceeds max artifact bytes")
            ));

            fs::write(&v2_meta_path, b"{corrupt").unwrap();
            assert!(matches!(
                load_baseline_package(&cache_dir, &v2, platform),
                Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("corrupt baseline metadata")
            ));
            assert!(!v2_path.exists() && !v2_meta_path.exists());

            store_baseline_package(&cache_dir, &v2, platform, &mut v2_file).unwrap();
            fs::write(
                &v2_meta_path,
                vec![b' '; (MAX_BASELINE_META_BYTES as usize) + 8],
            )
            .unwrap();
            assert!(matches!(
                load_baseline_package(&cache_dir, &v2, platform),
                Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("exceeds")
            ));
            assert!(!v2_path.exists() && !v2_meta_path.exists());

            store_baseline_package(&cache_dir, &v2, platform, &mut v2_file).unwrap();
            let spoofed_meta = fs::read_to_string(&v2_meta_path)
                .unwrap()
                .replace("\"1.1.0\"", "\"9.9.9\"");
            fs::write(&v2_meta_path, spoofed_meta).unwrap();
            assert!(matches!(
                load_baseline_package(&cache_dir, &v2, platform),
                Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("binding mismatch")
            ));
            assert!(!v2_path.exists() && !v2_meta_path.exists());

            #[cfg(unix)]
            {
                let outside = tmp.path().join("outside-target.bin");
                fs::write(&outside, b"keep-safe").unwrap();
                std::os::unix::fs::symlink(&outside, &v2_path).unwrap();
                assert!(matches!(
                    store_baseline_package(&cache_dir, &v2, platform, &mut v2_file),
                    Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("symlinked")
                ));
                assert_eq!(fs::read(&outside).unwrap(), b"keep-safe");
            }
        }

        #[test]
        fn baseline_cache_rejects_symlinked_dirs_and_entries_and_prunes_readonly_stale_files() {
            let tmp = TempDir::new().unwrap();
            let v1 = Version::new(1, 0, 0);
            let v2 = Version::new(2, 0, 0);
            let platform = "aarch64-apple-darwin";

            let mut sample_file = tempfile::tempfile().unwrap();
            sample_file.write_all(b"verified-baseline-bytes").unwrap();

            // Non-directory file path as cache_dir is rejected by both store and load.
            let file_as_dir = tmp.path().join("not-a-directory");
            fs::write(&file_as_dir, b"regular-file").unwrap();
            assert!(matches!(
                store_baseline_package(&file_as_dir, &v1, platform, &mut sample_file),
                Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("non-directory")
            ));
            assert!(matches!(
                load_baseline_package(&file_as_dir, &v1, platform),
                Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("unsafe baseline cache directory")
            ));

            // Read-only stale v1 (.pkg and .meta.json) is cleanly pruned when v2 is promoted.
            let cache_dir = tmp.path().join("readonly-prune-cache");
            let v1_pkg =
                store_baseline_package(&cache_dir, &v1, platform, &mut sample_file).unwrap();
            let v1_meta = cache_dir.join(format!("baseline-{platform}-{v1}.meta.json"));
            for p in [&v1_pkg, &v1_meta] {
                let mut perms = fs::metadata(p).unwrap().permissions();
                perms.set_readonly(true);
                fs::set_permissions(p, perms).unwrap();
            }
            let v2_pkg =
                store_baseline_package(&cache_dir, &v2, platform, &mut sample_file).unwrap();
            assert!(v2_pkg.is_file());
            assert!(!v1_pkg.exists(), "read-only stale .pkg must be pruned");
            assert!(
                !v1_meta.exists(),
                "read-only stale .meta.json must be pruned"
            );

            #[cfg(unix)]
            {
                // 1. Symlinked cache_dir is rejected on both store and load without touching target dir.
                let real_outside_dir = tmp.path().join("real-outside-dir");
                fs::create_dir_all(&real_outside_dir).unwrap();
                let symlink_cache_dir = tmp.path().join("symlink-cache-dir");
                std::os::unix::fs::symlink(&real_outside_dir, &symlink_cache_dir).unwrap();

                assert!(matches!(
                    store_baseline_package(&symlink_cache_dir, &v1, platform, &mut sample_file),
                    Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("symlinked")
                ));
                assert!(matches!(
                    load_baseline_package(&symlink_cache_dir, &v1, platform),
                    Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("unsafe baseline cache directory")
                ));
                assert!(fs::read_dir(&real_outside_dir).unwrap().next().is_none());

                // 2. Symlinked .meta.json and symlinked .pkg are rejected on load/store without harming outside file.
                let outside_meta = tmp.path().join("outside-meta.json");
                fs::write(&outside_meta, b"{\"keep\":true}").unwrap();
                let v2_meta = cache_dir.join(format!("baseline-{platform}-{v2}.meta.json"));
                fs::remove_file(&v2_meta).unwrap();
                std::os::unix::fs::symlink(&outside_meta, &v2_meta).unwrap();

                assert!(matches!(
                    load_baseline_package(&cache_dir, &v2, platform),
                    Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("symlinked")
                ));
                assert!(matches!(
                    store_baseline_package(&cache_dir, &v2, platform, &mut sample_file),
                    Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("symlinked")
                ));
                assert_eq!(fs::read(&outside_meta).unwrap(), b"{\"keep\":true}");

                // Restore valid meta, then replace .pkg with a symlink and verify load rejects without evicting target.
                fs::remove_file(&v2_meta).unwrap();
                store_baseline_package(&cache_dir, &v2, platform, &mut sample_file).unwrap();
                let outside_pkg = tmp.path().join("outside-pkg.bin");
                fs::write(&outside_pkg, b"precious-outside-binary").unwrap();
                fs::remove_file(&v2_pkg).unwrap();
                std::os::unix::fs::symlink(&outside_pkg, &v2_pkg).unwrap();

                assert!(matches!(
                    load_baseline_package(&cache_dir, &v2, platform),
                    Err(UpdaterError::DifferentialFailed(ref m)) if m.contains("symlinked")
                ));
                assert_eq!(fs::read(&outside_pkg).unwrap(), b"precious-outside-binary");
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use desktop_impl::load_baseline_package_limited;
#[cfg(not(target_arch = "wasm32"))]
pub use desktop_impl::{
    load_baseline_package, reconstruct_artifact, reconstruct_artifact_limited,
    store_baseline_package,
};
