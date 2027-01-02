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
            Component::Normal(seg) => push_sanitized_segment(&mut cleaned, seg),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            Component::ParentDir => {
                cleaned.pop();
            }
        }
    }
    cleaned
}

fn push_sanitized_segment(cleaned: &mut PathBuf, seg: &OsStr) {
    let Some(text) = seg.to_str() else {
        cleaned.push(seg);
        return;
    };
    if !text.contains('\\') && !looks_like_windows_drive_segment(text) {
        cleaned.push(text);
        return;
    }

    let mut normalized = text;
    if let Some(rest) = normalized
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| normalized.strip_prefix(r"\\?\"))
        .or_else(|| normalized.strip_prefix(r"\\.\"))
    {
        normalized = rest;
    }
    normalized = normalized.trim_start_matches(['/', '\\']);

    let mut first_non_empty = true;
    for part in normalized.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if first_non_empty {
            first_non_empty = false;
            if let Some(rest) = strip_windows_drive_prefix(part) {
                if !rest.is_empty() && rest != "." {
                    if rest == ".." {
                        cleaned.pop();
                    } else {
                        cleaned.push(rest);
                    }
                }
                continue;
            }
        }
        if part == ".." {
            cleaned.pop();
            continue;
        }
        cleaned.push(part);
    }
}

fn looks_like_windows_drive_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn strip_windows_drive_prefix(segment: &str) -> Option<&str> {
    looks_like_windows_drive_segment(segment).then(|| &segment[2..])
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

    for custom_out in configured_workspace_out_dirs(base) {
        let cand = base.join(custom_out).join(clean_rel);
        if cand.exists() {
            return Some(cand);
        }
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

fn configured_workspace_out_dirs(base: &Path) -> Vec<PathBuf> {
    let Ok(raw) = fs::read_to_string(base.join("draki.json")) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let Some(obj) = parsed.as_object() else {
        return Vec::new();
    };

    let mut dirs = Vec::new();
    let mut push_out_dir = |val: Option<&serde_json::Value>| {
        if let Some(dir_str) = val.and_then(serde_json::Value::as_str) {
            let clean = sanitize_relative_resource_path(Path::new(dir_str.trim()));
            if !clean.as_os_str().is_empty() && !dirs.contains(&clean) {
                dirs.push(clean);
            }
        }
    };

    push_out_dir(obj.get("outDir"));
    if let Some(targets) = obj.get("targets").and_then(serde_json::Value::as_object) {
        for entry in targets.values() {
            push_out_dir(entry.as_object().and_then(|t| t.get("outDir")));
        }
    }
    dirs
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
    fn env_override_takes_highest_precedence_and_sanitizes_posix_and_windows_traversals() {
        let tmp = TempDir::new().unwrap();
        let override_dir = tmp.path().join("custom-res");
        for raw in [
            "../draki-assets/images/hero.png",
            "/evil/../../draki-assets/sub/../images/./hero.png",
            r"..\..\draki-assets\images\hero.png",
            r"C:\evil\..\draki-assets\images\hero.png",
            r"C:draki-assets\sub\..\images\hero.png",
            r"\\?\D:\bundle\..\..\draki-assets\images\hero.png",
        ] {
            let resolved =
                resolve_resource_path_with(Path::new(raw), Some(&override_dir), None, None);
            assert_eq!(
                resolved,
                override_dir
                    .join("draki-assets")
                    .join("images")
                    .join("hero.png"),
                "failed sanitizing resource path `{raw}`"
            );
        }
    }

    #[test]
    fn enforces_strict_tier_precedence_and_discovers_custom_draki_json_out_dir() {
        let tmp = TempDir::new().unwrap();
        let rel = Path::new("draki-assets/images/hero.png");

        let mac_app = tmp.path().join("Spark.app/Contents");
        let mac_exe = mac_app.join("MacOS/spark");
        let bundled_asset = mac_app.join("Resources").join(rel);
        fs::create_dir_all(mac_exe.parent().unwrap()).unwrap();
        fs::create_dir_all(bundled_asset.parent().unwrap()).unwrap();
        fs::write(&mac_exe, b"bin").unwrap();
        fs::write(&bundled_asset, b"bundled").unwrap();

        let dev_ws = tmp.path().join("custom-out-workspace");
        fs::create_dir_all(&dev_ws).unwrap();
        fs::write(
            dev_ws.join("draki.json"),
            r#"{"engine":"gpui","targets":{"gpui":{"outDir":"./src/gen/gpui"}}}"#,
        )
        .unwrap();
        let custom_dev_asset = dev_ws.join("src/gen/gpui").join(rel);
        fs::create_dir_all(custom_dev_asset.parent().unwrap()).unwrap();
        fs::write(&custom_dev_asset, b"dev").unwrap();

        // Tier 1 (non-empty env) beats Tier 2 (existing bundled) and Tier 3 (existing dev workspace).
        let override_dir = tmp.path().join("env-res");
        assert_eq!(
            resolve_resource_path_with(rel, Some(&override_dir), Some(&mac_exe), Some(&dev_ws)),
            override_dir.join(rel)
        );

        // Empty DRAKI_RESOURCE_DIR ("") falls through; Tier 2 (bundled) beats Tier 3 (cwd).
        assert_eq!(
            resolve_resource_path_with(rel, Some(Path::new("")), Some(&mac_exe), Some(&dev_ws)),
            bundled_asset
        );

        // When bundled resource is absent, Tier 3 finds custom `targets.gpui.outDir` from `draki.json`.
        fs::remove_file(&bundled_asset).unwrap();
        assert_eq!(
            resolve_resource_path_with(rel, None, Some(&mac_exe), Some(&dev_ws)),
            custom_dev_asset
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
