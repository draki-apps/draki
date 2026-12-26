//! macOS application (`.app`) and disk image (`.dmg`) bundler orchestration.

pub mod app;
pub mod dmg;
pub mod ds_store;
pub mod hfs;
pub mod icon;

use std::fs;

use draki_runtime::BundleFormat;
use tempfile::TempDir;

use crate::error::{BundlerError, Result};
use crate::{BundleArtifact, BundleOptions};

/// Produces all requested macOS bundle formats (`.app`, `.dmg`) for `options`.
pub fn bundle_macos(options: &BundleOptions, formats: &[BundleFormat]) -> Result<Vec<BundleArtifact>> {
    let want_app = formats.contains(&BundleFormat::App);
    let want_dmg = formats.contains(&BundleFormat::Dmg);

    let mut artifacts = Vec::new();
    let mut temp_app_stage: Option<TempDir> = None;

    let (app_dir, icns_bytes) = if want_app {
        let app_parent = options.out_dir.join("macos");
        fs::create_dir_all(&app_parent).map_err(|err| BundlerError::io(&app_parent, err))?;
        let (path, icns) = app::build_app_bundle(options, &app_parent)?;
        artifacts.push(BundleArtifact {
            format: BundleFormat::App,
            path: path.clone(),
            notes: if options.no_sign || !cfg!(target_os = "macos") {
                vec!["unsigned .app bundle".to_string()]
            } else {
                Vec::new()
            },
        });
        (path, icns)
    } else if want_dmg {
        let stage = TempDir::new().map_err(|err| BundlerError::io(&options.out_dir, err))?;
        let (path, icns) = app::build_app_bundle(options, stage.path())?;
        temp_app_stage = Some(stage);
        (path, icns)
    } else {
        return Ok(artifacts);
    };

    if want_dmg {
        let dmg_path = dmg::build_dmg_bundle(options, &app_dir, Some(&icns_bytes))?;
        artifacts.push(BundleArtifact {
            format: BundleFormat::Dmg,
            path: dmg_path,
            notes: Vec::new(),
        });
    }

    drop(temp_app_stage);
    Ok(artifacts)
}
