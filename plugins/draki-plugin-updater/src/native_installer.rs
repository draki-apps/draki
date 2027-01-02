//! Streaming, symlink-hardened bridge from [`crate::UpdateInstaller`] to
//! [`updater_plus::PlatformInstaller`].

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use updater_plus::{InstallContext, PlatformInstaller, WindowsConfig};

use crate::{AvailableUpdate, UpdateInstaller, UpdaterError};

const STREAM_STAGE_CHUNK_BYTES: usize = 64 * 1024;

/// OS-native [`UpdateInstaller`] backed by [`updater_plus::PlatformInstaller`] (`0.8.1+`).
///
/// Streams verified update packages in bounded 64 KiB chunks into a `0700`-isolated staging
/// directory without buffering full installer archives in RAM, rejects symlinked target paths
/// upfront, and delegates extraction and atomic swap to `updater-plus`'s `archive_guard`-hardened
/// platform installers.
#[derive(Debug, Clone)]
pub struct NativeUpdateInstaller {
    app_name: String,
    extract_path: PathBuf,
    bundle_type: Option<String>,
    restart_after_install: bool,
    windows: Option<WindowsConfig>,
    inner: Arc<dyn updater_plus::UpdateInstaller>,
}

impl NativeUpdateInstaller {
    /// Creates an OS-native installer targeting `extract_path` (for example `/Applications/MyApp.app`
    /// on macOS, `/path/to/MyApp.AppImage` on Linux, or the application directory on Windows).
    pub fn new(app_name: impl Into<String>, extract_path: impl Into<PathBuf>) -> Self {
        Self {
            app_name: app_name.into(),
            extract_path: extract_path.into(),
            bundle_type: None,
            restart_after_install: false,
            windows: None,
            inner: Arc::new(PlatformInstaller::current()),
        }
    }

    /// Overrides the underlying [`updater_plus::UpdateInstaller`] backend.
    pub fn with_installer(mut self, installer: Arc<dyn updater_plus::UpdateInstaller>) -> Self {
        self.inner = installer;
        self
    }

    /// Sets an explicit bundle type hint (such as `"app"`, `"appimage"`, `"deb"`, `"rpm"`,
    /// `"nsis"`, or `"msi"`).
    pub fn with_bundle_type(mut self, bundle_type: impl Into<String>) -> Self {
        self.bundle_type = Some(bundle_type.into());
        self
    }

    /// Configures whether the OS installer should relaunch the application after installation.
    pub fn with_restart_after_install(mut self, restart_after_install: bool) -> Self {
        self.restart_after_install = restart_after_install;
        self
    }

    /// Configures Windows Authenticode / silent install options.
    pub fn with_windows_config(mut self, windows: WindowsConfig) -> Self {
        self.windows = Some(windows);
        self
    }

    pub fn app_name(&self) -> &str {
        &self.app_name
    }

    pub fn extract_path(&self) -> &Path {
        &self.extract_path
    }

    pub fn bundle_type(&self) -> Option<&str> {
        self.bundle_type.as_deref()
    }

    pub fn restart_after_install(&self) -> bool {
        self.restart_after_install
    }

    pub fn windows_config(&self) -> Option<&WindowsConfig> {
        self.windows.as_ref()
    }

    fn validate_target_path(&self) -> Result<(), UpdaterError> {
        if self.extract_path.as_os_str().is_empty() {
            return Err(UpdaterError::InstallFailed(
                "update extract_path must not be empty".to_string(),
            ));
        }
        if let Ok(meta) = fs::symlink_metadata(&self.extract_path)
            && meta.file_type().is_symlink()
        {
            return Err(UpdaterError::InstallFailed(format!(
                "refusing symlinked update target {}",
                self.extract_path.display()
            )));
        }
        Ok(())
    }
}

impl UpdateInstaller for NativeUpdateInstaller {
    fn install_package(
        &self,
        update: &AvailableUpdate,
        artifact_bytes: &[u8],
    ) -> Result<(), UpdaterError> {
        let mut temp_file = tempfile::tempfile().map_err(|err| {
            UpdaterError::InstallFailed(format!(
                "failed creating temporary package file for native install: {err}"
            ))
        })?;
        temp_file.write_all(artifact_bytes).map_err(|err| {
            UpdaterError::InstallFailed(format!("failed writing temporary package bytes: {err}"))
        })?;
        self.install_package_file(update, &mut temp_file)
    }

    fn install_package_file(
        &self,
        update: &AvailableUpdate,
        artifact_file: &mut File,
    ) -> Result<(), UpdaterError> {
        self.validate_target_path()?;

        artifact_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::InstallFailed(format!("failed rewinding verified artifact file: {err}"))
        })?;

        let stage_dir = tempfile::Builder::new()
            .prefix(".draki-updater-stage-")
            .tempdir()
            .map_err(|err| {
                UpdaterError::InstallFailed(format!(
                    "failed creating isolated staging directory: {err}"
                ))
            })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(stage_dir.path(), fs::Permissions::from_mode(0o700)).map_err(
                |err| {
                    UpdaterError::InstallFailed(format!(
                        "failed setting 0700 permissions on staging directory: {err}"
                    ))
                },
            )?;
        }

        let staged_path = stage_dir
            .path()
            .join(staged_package_filename(&update.release.url));
        let mut open_opts = OpenOptions::new();
        open_opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open_opts.mode(0o600);
        }
        let mut staged_file = open_opts.open(&staged_path).map_err(|err| {
            UpdaterError::InstallFailed(format!(
                "failed creating staged package file {}: {err}",
                staged_path.display()
            ))
        })?;

        let mut buf = vec![0u8; STREAM_STAGE_CHUNK_BYTES];
        loop {
            let read_n = artifact_file.read(&mut buf).map_err(|err| {
                UpdaterError::InstallFailed(format!("failed streaming verified artifact: {err}"))
            })?;
            if read_n == 0 {
                break;
            }
            staged_file.write_all(&buf[..read_n]).map_err(|err| {
                UpdaterError::InstallFailed(format!("failed writing staged package file: {err}"))
            })?;
        }
        staged_file.flush().map_err(|err| {
            UpdaterError::InstallFailed(format!("failed flushing staged package file: {err}"))
        })?;
        drop(staged_file);

        artifact_file.seek(SeekFrom::Start(0)).map_err(|err| {
            UpdaterError::InstallFailed(format!("failed rewinding verified artifact file: {err}"))
        })?;

        let context = InstallContext {
            app_name: self.app_name.clone(),
            version: update.target_version.to_string(),
            extract_path: self.extract_path.clone(),
            bundle_type: self.bundle_type.clone(),
            restart_after_install: self.restart_after_install,
            is_downgrade: update.target_version < update.current_version,
            windows: self.windows.clone(),
        };

        self.inner
            .install(&staged_path, &context)
            .map_err(|err| UpdaterError::InstallFailed(err.to_string()))
    }
}

fn staged_package_filename(raw_url: &str) -> String {
    let without_query = raw_url.split(['?', '#']).next().unwrap_or(raw_url);
    let last_segment = without_query
        .rsplit('/')
        .find(|seg| !seg.is_empty())
        .unwrap_or("update.pkg");
    let sanitized: String = last_segment
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = sanitized.trim_matches(['.', '_']);
    if trimmed.is_empty() || trimmed.len() > 128 {
        "update.pkg".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlatformRelease;
    use semver::Version;
    use tempfile::TempDir;

    fn sample_update(url: &str, bytes: &[u8]) -> AvailableUpdate {
        AvailableUpdate {
            current_version: Version::new(1, 0, 0),
            target_version: Version::new(2, 0, 0),
            notes: String::new(),
            pub_date: None,
            platform_key: "aarch64-apple-darwin".to_string(),
            release: PlatformRelease {
                url: url.to_string(),
                sha256: crate::compute_sha256_hex(bytes),
                size: bytes.len() as u64,
                blockmap_url: None,
                blockmap_sha256: None,
                signature: None,
                manifest_signature: None,
            },
        }
    }

    #[test]
    fn staged_package_filename_preserves_compound_extensions_and_sanitizes_paths() {
        assert_eq!(
            staged_package_filename("macos/Draki%20Sample_2.0.0_aarch64.app.tar.gz?sig=1#dl"),
            "Draki_20Sample_2.0.0_aarch64.app.tar.gz"
        );
        assert_eq!(staged_package_filename("///...///"), "update.pkg");
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_extract_path_before_invoking_platform_installer() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[derive(Debug)]
        struct CountingBackend(AtomicUsize);

        impl updater_plus::UpdateInstaller for CountingBackend {
            fn install(
                &self,
                _package_path: &Path,
                _context: &InstallContext,
            ) -> updater_plus::Result<()> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        }

        let tmp = TempDir::new().unwrap();
        let real_app = tmp.path().join("Real.app");
        fs::create_dir_all(&real_app).unwrap();
        fs::write(real_app.join("sentinel.txt"), b"untouched").unwrap();

        let symlink_app = tmp.path().join("Symlink.app");
        std::os::unix::fs::symlink(&real_app, &symlink_app).unwrap();

        let backend = Arc::new(CountingBackend(AtomicUsize::new(0)));
        let installer = NativeUpdateInstaller::new("DrakiApp", &symlink_app)
            .with_installer(Arc::clone(&backend) as Arc<dyn updater_plus::UpdateInstaller>);

        let payload = b"dummy-archive";
        let update = sample_update("macos/app.tar.gz", payload);
        let err = installer
            .install_package(&update, payload)
            .expect_err("symlinked extract_path must fail closed");
        assert!(
            matches!(err, UpdaterError::InstallFailed(ref msg) if msg.contains("symlinked update target")),
            "unexpected error: {err:?}"
        );
        assert_eq!(
            backend.0.load(Ordering::SeqCst),
            0,
            "inner platform installer must never run when extract_path is a symlink"
        );
        assert_eq!(
            fs::read(real_app.join("sentinel.txt")).unwrap(),
            b"untouched"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_native_installer_enforces_0_8_1_archive_guard_and_swaps_differential_app_tar_gz() {
        use std::io::Cursor;
        use std::os::unix::fs::PermissionsExt;

        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
        use draki_bundler::pack_app_tarball;
        use flate2::Compression;
        use flate2::write::GzEncoder;
        use zip::ZipWriter;
        use zip::write::SimpleFileOptions;

        use crate::{
            BlockMap, ChunkerConfig, DummyUpdateListener, UpdateProgress, UpdateTransport,
            UpdaterConfig, UpdaterEngine, canonical_manifest_signing_payload,
        };

        let tmp = TempDir::new().unwrap();

        // 1. Non-.app directory target is rejected by updater-plus 0.8.1 without touching files.
        let non_app_dir = tmp.path().join("plain-bin-dir");
        fs::create_dir_all(&non_app_dir).unwrap();
        fs::write(non_app_dir.join("keep.txt"), b"keep-me").unwrap();
        let non_app_installer = NativeUpdateInstaller::new("Sample", &non_app_dir);
        let dummy_bytes = b"PK\x03\x04";
        assert!(
            non_app_installer
                .install_package(&sample_update("macos/Sample.zip", dummy_bytes), dummy_bytes)
                .is_err()
        );
        assert_eq!(fs::read(non_app_dir.join("keep.txt")).unwrap(), b"keep-me");

        // Prepare an existing unsigned target `Sample.app` (v1) on disk.
        let target_app = tmp.path().join("installed/Sample.app");
        fs::create_dir_all(target_app.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(target_app.join("Contents/Resources")).unwrap();
        fs::write(
            target_app.join("Contents/Info.plist"),
            b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>dev.draki.sample</string><key>CFBundleShortVersionString</key><string>1.0.0</string></dict></plist>",
        )
        .unwrap();
        fs::write(target_app.join("Contents/MacOS/Sample"), b"v1-binary").unwrap();
        fs::set_permissions(
            target_app.join("Contents/MacOS/Sample"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let static_asset: Vec<u8> = {
            let mut state = 0xD4A1_0801_5EED_0001_u64;
            (0..(512 * 1024))
                .map(|_| {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    (state >> 56) as u8
                })
                .collect()
        };
        fs::write(
            target_app.join("Contents/Resources/assets.bin"),
            &static_asset,
        )
        .unwrap();

        let native_installer = Arc::new(NativeUpdateInstaller::new("Sample", &target_app));

        // 2. Malicious `.app.tar.gz` with escaping symlink (`../../../outside`) is blocked by archive_guard.
        let mut escape_tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let mut sym_hdr = tar::Header::new_gnu();
        sym_hdr.set_entry_type(tar::EntryType::Symlink);
        sym_hdr.set_mode(0o777);
        sym_hdr.set_size(0);
        escape_tar
            .append_link(
                &mut sym_hdr,
                "Sample.app/Contents/Resources/escape",
                "../../../outside",
            )
            .unwrap();
        let escape_tgz = escape_tar.into_inner().unwrap().finish().unwrap();
        let escape_err = native_installer
            .install_package(
                &sample_update("macos/Sample.app.tar.gz", &escape_tgz),
                &escape_tgz,
            )
            .expect_err("escaping symlink in .app.tar.gz must be rejected");
        assert!(
            matches!(escape_err, UpdaterError::InstallFailed(ref msg) if msg.contains("escapes bundle boundary")),
            "unexpected error: {escape_err:?}"
        );
        assert_eq!(
            fs::read(target_app.join("Contents/MacOS/Sample")).unwrap(),
            b"v1-binary",
            "existing Sample.app must remain untouched when archive_guard rejects tar"
        );

        // 3. Malicious macOS `.zip` with APFS case-insensitive symlink-hop (`Contents/A/B` + `Contents/a/b/C`)
        //    is blocked before `ditto` runs.
        let mut ci_zip_buf = Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut ci_zip_buf);
            zw.add_symlink(
                "Sample.app/Contents/A/B",
                "..",
                SimpleFileOptions::default(),
            )
            .unwrap();
            zw.add_symlink(
                "Sample.app/Contents/a/b/C",
                "../..",
                SimpleFileOptions::default(),
            )
            .unwrap();
            zw.finish().unwrap();
        }
        let ci_zip_bytes = ci_zip_buf.into_inner();
        let ci_err = native_installer
            .install_package(
                &sample_update("macos/Sample.zip", &ci_zip_bytes),
                &ci_zip_bytes,
            )
            .expect_err("APFS case-insensitive symlink-hop zip must be rejected");
        assert!(
            matches!(ci_err, UpdaterError::InstallFailed(ref msg) if msg.contains("symlink")),
            "unexpected error: {ci_err:?}"
        );
        assert_eq!(
            fs::read(target_app.join("Contents/MacOS/Sample")).unwrap(),
            b"v1-binary"
        );

        // 4. End-to-end streaming FastCDC differential update from v1 `.app.tar.gz` -> v2 `.app.tar.gz`
        //    into `NativeUpdateInstaller`, verifying atomic `.app` swap and setuid bit stripping.
        let v1_tgz_path = tmp.path().join("Sample_1.0.0.app.tar.gz");
        pack_app_tarball(&target_app, &v1_tgz_path).unwrap();
        let v1_tgz = fs::read(&v1_tgz_path).unwrap();

        let staged_v2_app = tmp.path().join("build-v2/Sample.app");
        fs::create_dir_all(staged_v2_app.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(staged_v2_app.join("Contents/Resources")).unwrap();
        fs::write(
            staged_v2_app.join("Contents/Info.plist"),
            b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>dev.draki.sample</string><key>CFBundleShortVersionString</key><string>2.0.0</string></dict></plist>",
        )
        .unwrap();
        fs::write(
            staged_v2_app.join("Contents/MacOS/Sample"),
            b"v2-upgraded-binary",
        )
        .unwrap();
        // Set 0o4755 on staged v2 binary to verify `unpack_app_tar_bounded` strips setuid bit (0o755).
        fs::set_permissions(
            staged_v2_app.join("Contents/MacOS/Sample"),
            fs::Permissions::from_mode(0o4755),
        )
        .unwrap();
        fs::write(
            staged_v2_app.join("Contents/Resources/assets.bin"),
            &static_asset,
        )
        .unwrap();

        let v2_tgz_path = tmp.path().join("Sample_2.0.0.app.tar.gz");
        pack_app_tarball(&staged_v2_app, &v2_tgz_path).unwrap();
        let v2_tgz = fs::read(&v2_tgz_path).unwrap();
        let v2_bm = BlockMap::generate(Cursor::new(&v2_tgz), "file", ChunkerConfig::default())
            .unwrap()
            .blockmap
            .to_gzip_bytes()
            .unwrap();

        let kp = Ed25519KeyPair::from_seed_unchecked(&[0x5Au8; 32]).unwrap();
        let vk: [u8; 32] = kp.public_key().as_ref().try_into().unwrap();
        let v2_sha = crate::compute_sha256_hex(&v2_tgz);
        let bm_sha = crate::compute_sha256_hex(&v2_bm);
        let artifact_url = "macos/Sample_2.0.0.app.tar.gz";
        let blockmap_url = "macos/Sample_2.0.0.app.tar.gz.blockmap";
        let manifest_sig = crate::tests::encode_base64_std(
            kp.sign(&canonical_manifest_signing_payload(
                "2.0.0",
                "aarch64-apple-darwin",
                artifact_url,
                &v2_sha,
                v2_tgz.len() as u64,
                Some(blockmap_url),
                Some(&bm_sha),
                None,
            ))
            .as_ref(),
        );
        let update = AvailableUpdate {
            current_version: Version::new(1, 0, 0),
            target_version: Version::new(2, 0, 0),
            notes: "Hardened 0.8.1 update".to_string(),
            pub_date: None,
            platform_key: "aarch64-apple-darwin".to_string(),
            release: PlatformRelease {
                url: artifact_url.to_string(),
                sha256: v2_sha,
                size: v2_tgz.len() as u64,
                blockmap_url: Some(blockmap_url.to_string()),
                blockmap_sha256: Some(bm_sha),
                signature: Some(crate::tests::encode_base64_std(kp.sign(&v2_tgz).as_ref())),
                manifest_signature: Some(manifest_sig),
            },
        };

        struct RangeTransport {
            bm: Vec<u8>,
            v2: Vec<u8>,
        }
        impl UpdateTransport for RangeTransport {
            fn fetch_manifest(&self, _endpoint: &url::Url) -> Result<String, UpdaterError> {
                unreachable!()
            }
            fn download_artifact(
                &self,
                _url: &url::Url,
                _on_progress: &dyn Fn(UpdateProgress),
            ) -> Result<Vec<u8>, UpdaterError> {
                panic!("differential update should not fall back to full download");
            }
            fn download_blockmap(&self, _url: &url::Url) -> Result<Vec<u8>, UpdaterError> {
                Ok(self.bm.clone())
            }
            fn download_ranges(
                &self,
                _url: &url::Url,
                ranges: &[crate::ByteRange],
            ) -> Result<Vec<Vec<u8>>, UpdaterError> {
                Ok(ranges
                    .iter()
                    .map(|r| self.v2[r.start as usize..=r.end as usize].to_vec())
                    .collect())
            }
        }

        let cache_dir = tmp.path().join("baseline-cache");
        let engine = UpdaterEngine::new(
            UpdaterConfig::new("1.0.0", "https://releases.draki.dev/latest.json")
                .unwrap()
                .with_platform_key("aarch64-apple-darwin")
                .with_verifying_key(vk)
                .with_baseline_cache_dir(&cache_dir),
            Arc::new(RangeTransport {
                bm: v2_bm,
                v2: v2_tgz.clone(),
            }),
            native_installer as Arc<dyn UpdateInstaller>,
            Arc::new(DummyUpdateListener),
        );

        let summary = engine
            .download_and_install_differential(&update, Some(&v1_tgz))
            .expect("differential update + NativeUpdateInstaller must succeed");
        assert!(summary.used_differential);
        assert!(summary.reused_bytes > 0);
        assert_eq!(
            fs::read(target_app.join("Contents/MacOS/Sample")).unwrap(),
            b"v2-upgraded-binary"
        );
        let installed_mode = fs::metadata(target_app.join("Contents/MacOS/Sample"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            installed_mode & 0o7777,
            0o755,
            "setuid bit must be stripped"
        );
        assert!(
            crate::load_baseline_package(
                &cache_dir,
                &Version::new(2, 0, 0),
                "aarch64-apple-darwin"
            )
            .unwrap()
            .is_some(),
            "artifact_file must remain rewound so baseline cache promotion succeeds after native install"
        );
    }
}
