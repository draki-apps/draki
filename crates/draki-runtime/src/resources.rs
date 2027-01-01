//! Cross-platform bundle resource path resolution for externalized Draki assets.

use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Optional environment variable overriding the root directory searched by [`resource_path`].
pub const DRAKI_RESOURCE_DIR_ENV: &str = "DRAKI_RESOURCE_DIR";

/// Resolves a bundled relative resource path (such as `"draki-assets/images/hero.png"`) across
/// macOS `.app`, Linux `.deb`/`.rpm`/`.AppImage`, Windows portable/installer layouts, and local
/// `draki dev` / `cargo run` workspaces.
///
/// Resolution precedence:
/// 1. `DRAKI_RESOURCE_DIR` environment variable when set and non-empty.
/// 2. Existing packaged bundle directories adjacent to `std::env::current_exe()`:
///    - macOS `.app`: `<Contents/MacOS>/../Resources/<rel_path>`
///    - Linux `/usr/bin/<bin>`: `<usr/bin>/../share/<bin>/<rel_path>`
///    - Windows `<install_dir>/<bin>.exe`: `<install_dir>/<rel_path>`
/// 3. Existing unbundled development directories relative to `current_dir()` or `current_exe()`
///    ancestors (`src/generated/<rel_path>`, `src/generated/<engine>/<rel_path>`, `<rel_path>`).
/// 4. Deterministic platform-conventional fallback path derived from `current_exe()`.
#[must_use]
pub fn resource_path(rel_path: impl AsRef<Path>) -> PathBuf {
    let env_override = std::env::var_os(DRAKI_RESOURCE_DIR_ENV)
        .filter(|val| !val.is_empty())
        .map(PathBuf::from);
    let current_exe = std::env::current_exe().ok();
    let current_dir = std::env::current_dir().ok();
    resolve_resource_path_with(
        rel_path.as_ref(),
        env_override.as_deref(),
        current_exe.as_deref(),
        current_dir.as_deref(),
    )
}

/// Pure, deterministic core behind [`resource_path`] accepting explicit environment, executable,
/// and working-directory inputs for hermetic cross-platform testing.
#[must_use]
pub fn resolve_resource_path_with(
    rel_path: &Path,
    env_resource_dir: Option<&Path>,
    current_exe: Option<&Path>,
    current_dir: Option<&Path>,
) -> PathBuf {
    let clean_rel = sanitize_relative_resource_path(rel_path);

    if let Some(env_dir) = env_resource_dir.filter(|p| !p.as_os_str().is_empty()) {
        return env_dir.join(&clean_rel);
    }

    if let Some(exe) = current_exe
        && let Some(exe_dir) = exe.parent()
    {
        for candidate in bundled_candidates(exe, exe_dir, &clean_rel) {
            if candidate.exists() {
                return candidate;
            }
        }
    }

    if let Some(cwd) = current_dir
        && let Some(found) = probe_workspace_dir(cwd, &clean_rel)
    {
        return found;
    }

    if let Some(exe) = current_exe {
        for ancestor in exe.ancestors().skip(1).take(6) {
            if let Some(found) = probe_workspace_dir(ancestor, &clean_rel) {
                return found;
            }
        }
    }

    fallback_bundled_path(current_exe, &clean_rel)
}

fn sanitize_relative_resource_path(rel_path: &Path) -> PathBuf {
    let mut cleaned = PathBuf::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => cleaned.push(seg),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            Component::ParentDir => {
                cleaned.pop();
            }
        }
    }
    cleaned
}

fn bundled_candidates(exe: &Path, exe_dir: &Path, clean_rel: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::with_capacity(3);
    if let Some(parent) = exe_dir.parent() {
        candidates.push(parent.join("Resources").join(clean_rel));
        if let Some(stem) = exe.file_stem().filter(|s| !s.is_empty()) {
            candidates.push(parent.join("share").join(stem).join(clean_rel));
        }
    }
    candidates.push(exe_dir.join(clean_rel));
    candidates
}

fn probe_workspace_dir(base: &Path, clean_rel: &Path) -> Option<PathBuf> {
    let direct_gen = base.join("src").join("generated").join(clean_rel);
    if direct_gen.exists() {
        return Some(direct_gen);
    }

    let direct = base.join(clean_rel);
    if direct.exists() {
        return Some(direct);
    }

    let gen_root = base.join("src").join("generated");
    if let Ok(entries) = fs::read_dir(&gen_root) {
        let mut subdirs: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        subdirs.sort();
        for subdir in subdirs {
            let cand = subdir.join(clean_rel);
            if cand.exists() {
                return Some(cand);
            }
        }
    }

    None
}

fn fallback_bundled_path(current_exe: Option<&Path>, clean_rel: &Path) -> PathBuf {
    let Some(exe) = current_exe else {
        return clean_rel.to_path_buf();
    };
    let Some(exe_dir) = exe.parent() else {
        return clean_rel.to_path_buf();
    };

    if exe_dir.file_name() == Some(OsStr::new("MacOS"))
        && let Some(contents_dir) = exe_dir.parent()
        && contents_dir.file_name() == Some(OsStr::new("Contents"))
    {
        return contents_dir.join("Resources").join(clean_rel);
    }

    if exe_dir.file_name() == Some(OsStr::new("bin"))
        && let Some(usr_dir) = exe_dir.parent()
        && let Some(stem) = exe.file_stem().filter(|s| !s.is_empty())
    {
        return usr_dir.join("share").join(stem).join(clean_rel);
    }

    exe_dir.join(clean_rel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Result<Self, std::io::Error> {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "draki-runtime-res-test-{}-{id}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path)?;
            Ok(Self { path })
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn env_override_takes_highest_precedence_and_sanitizes_traversal() {
        let tmp = TempDir::new().unwrap();
        let override_dir = tmp.path().join("custom-res");
        let resolved = resolve_resource_path_with(
            Path::new("../draki-assets/images/hero.png"),
            Some(&override_dir),
            None,
            None,
        );
        assert_eq!(
            resolved,
            override_dir.join("draki-assets/images/hero.png")
        );
    }

    #[test]
    fn resolves_existing_macos_linux_windows_and_dev_workspace_layouts() {
        let tmp = TempDir::new().unwrap();

        // 1. macOS `.app` bundle layout: `Contents/MacOS/<bin>` -> `Contents/Resources/<rel>`
        let mac_app = tmp.path().join("Spark.app/Contents");
        let mac_exe = mac_app.join("MacOS/spark");
        let mac_asset = mac_app.join("Resources/draki-assets/images/banner.png");
        fs::create_dir_all(mac_exe.parent().unwrap()).unwrap();
        fs::create_dir_all(mac_asset.parent().unwrap()).unwrap();
        fs::write(&mac_exe, b"bin").unwrap();
        fs::write(&mac_asset, b"png").unwrap();
        assert_eq!(
            resolve_resource_path_with(
                Path::new("draki-assets/images/banner.png"),
                None,
                Some(&mac_exe),
                None,
            ),
            mac_asset
        );

        // 2. Linux `.deb`/`.rpm`/`.AppImage` layout: `usr/bin/<bin>` -> `usr/share/<bin>/<rel>`
        let linux_usr = tmp.path().join("linux-root/usr");
        let linux_exe = linux_usr.join("bin/spark");
        let linux_asset = linux_usr.join("share/spark/draki-assets/fonts/inter.ttf");
        fs::create_dir_all(linux_exe.parent().unwrap()).unwrap();
        fs::create_dir_all(linux_asset.parent().unwrap()).unwrap();
        fs::write(&linux_exe, b"bin").unwrap();
        fs::write(&linux_asset, b"ttf").unwrap();
        assert_eq!(
            resolve_resource_path_with(
                Path::new("draki-assets/fonts/inter.ttf"),
                None,
                Some(&linux_exe),
                None,
            ),
            linux_asset
        );

        // 3. Windows portable / NSIS / MSI layout: `<Product>/<bin>.exe` -> `<Product>/<rel>`
        let win_dir = tmp.path().join("SparkWin");
        let win_exe = win_dir.join("spark.exe");
        let win_asset = win_dir.join("draki-assets/images/splash.webp");
        fs::create_dir_all(win_asset.parent().unwrap()).unwrap();
        fs::write(&win_exe, b"mz").unwrap();
        fs::write(&win_asset, b"webp").unwrap();
        assert_eq!(
            resolve_resource_path_with(
                Path::new("draki-assets/images/splash.webp"),
                None,
                Some(&win_exe),
                None,
            ),
            win_asset
        );

        // 4. Local dev workspace layout (`src/generated/gpui/draki-assets/...`)
        let dev_ws = tmp.path().join("workspace");
        let dev_exe = dev_ws.join("target/debug/spark");
        let dev_asset = dev_ws.join("src/generated/gpui/draki-assets/images/dev.png");
        fs::create_dir_all(dev_exe.parent().unwrap()).unwrap();
        fs::create_dir_all(dev_asset.parent().unwrap()).unwrap();
        fs::write(&dev_exe, b"bin").unwrap();
        fs::write(&dev_asset, b"png").unwrap();
        assert_eq!(
            resolve_resource_path_with(
                Path::new("draki-assets/images/dev.png"),
                None,
                Some(&dev_exe),
                Some(&dev_ws),
            ),
            dev_asset
        );
    }

    #[test]
    fn non_existent_fallback_uses_platform_bundle_conventions() {
        assert_eq!(
            resolve_resource_path_with(
                Path::new("draki-assets/images/missing.png"),
                None,
                Some(Path::new("/Applications/Spark.app/Contents/MacOS/spark")),
                None,
            ),
            PathBuf::from(
                "/Applications/Spark.app/Contents/Resources/draki-assets/images/missing.png"
            )
        );
        assert_eq!(
            resolve_resource_path_with(
                Path::new("draki-assets/images/missing.png"),
                None,
                Some(Path::new("/usr/bin/spark")),
                None,
            ),
            PathBuf::from("/usr/share/spark/draki-assets/images/missing.png")
        );
    }
}
