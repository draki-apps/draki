use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use draki_runtime::{PluginBundleMetadata, TargetPlatform};
use serde::Deserialize;
use thiserror::Error;

use crate::config::Engine;
use crate::runner::{canonicalize_clean, resolve_abs_dir};

/// Returns `true` if an npm package name follows Draki's prefix convention:
/// - Official packages: `@draki/<name>`
/// - Unscoped third-party packages: `draki-<name>`
/// - Scoped third-party packages: `@<scope>/draki-<name>`
pub fn is_draki_package_name(name: &str) -> bool {
    if let Some(rest) = name.strip_prefix("@draki/") {
        return !rest.is_empty() && !rest.contains('/');
    }
    if let Some(rest) = name.strip_prefix("draki-") {
        return !rest.is_empty() && !rest.contains('/');
    }
    if let Some(rest) = name.strip_prefix('@')
        && let Some((scope, pkg)) = rest.split_once('/')
    {
        return !scope.is_empty()
            && !pkg.contains('/')
            && pkg.strip_prefix("draki-").is_some_and(|s| !s.is_empty());
    }
    false
}

/// Extracts the bare package name from a package specifier (stripping `@version` suffixes).
pub fn extract_package_name(spec: &str) -> &str {
    if let Some(rest) = spec.strip_prefix('@') {
        if let Some(slash_idx) = rest.find('/') {
            let after_slash = &rest[slash_idx + 1..];
            if let Some(at_idx) = after_slash.find('@') {
                return &spec[..1 + slash_idx + 1 + at_idx];
            }
        }
        spec
    } else if let Some(at_idx) = spec.find('@') {
        &spec[..at_idx]
    } else {
        spec
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageJson {
    pub name: Option<String>,
    pub package_manager: Option<String>,
    #[serde(default)]
    pub dependencies: BTreeMap<String, String>,
    #[serde(default)]
    pub dev_dependencies: BTreeMap<String, String>,
    pub draki: Option<DrakiPackageManifest>,
}

/// Declarative `"draki"` metadata embedded inside a Draki npm package's `package.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrakiPackageManifest {
    pub engine: Option<Engine>,
    #[serde(default)]
    pub engines: Vec<Engine>,
    #[serde(default)]
    pub targets: Vec<TargetPlatform>,
    #[serde(default)]
    pub crates: BTreeMap<String, CrateRequirement>,
    #[serde(default)]
    pub engine_crates: BTreeMap<Engine, BTreeMap<String, CrateRequirement>>,
    #[serde(default)]
    pub bundle_metadata: Option<PluginBundleMetadata>,
    #[serde(default)]
    pub style_plugin: Option<serde_json::Value>,
    #[serde(default)]
    pub compiler_plugin: Option<serde_json::Value>,
}

impl DrakiPackageManifest {
    /// Checks whether this package is compatible with `project_engine`.
    pub fn check_engine_compatibility(
        &self,
        package_name: &str,
        project_engine: Engine,
    ) -> Result<(), ManifestError> {
        let mut allowed: Vec<Engine> = Vec::new();
        if let Some(engine) = self.engine {
            allowed.push(engine);
        }
        for &engine in &self.engines {
            if !allowed.contains(&engine) {
                allowed.push(engine);
            }
        }
        if allowed.is_empty() || allowed.contains(&project_engine) {
            return Ok(());
        }
        let allowed_list = allowed
            .iter()
            .map(|e| format!("`{e}`"))
            .collect::<Vec<_>>()
            .join(", ");
        Err(ManifestError::IncompatibleEngine {
            package: package_name.to_string(),
            project_engine,
            allowed: allowed_list,
        })
    }

    /// Checks whether this package supports `target` when `targets` is declared.
    pub fn check_target_compatibility(
        &self,
        package_name: &str,
        target: TargetPlatform,
    ) -> Result<(), ManifestError> {
        if self.targets.is_empty() || self.targets.contains(&target) {
            return Ok(());
        }
        let allowed_list = self
            .targets
            .iter()
            .map(|t| format!("`{t}`"))
            .collect::<Vec<_>>()
            .join(", ");
        Err(ManifestError::IncompatibleTarget {
            package: package_name.to_string(),
            target,
            allowed: allowed_list,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum CrateRequirement {
    Version(String),
    Detailed(CrateSpec),
}

impl CrateRequirement {
    pub fn into_spec(self) -> CrateSpec {
        match self {
            Self::Version(version) => CrateSpec {
                version: Some(version),
                ..CrateSpec::default()
            },
            Self::Detailed(spec) => spec,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrateSpec {
    pub version: Option<String>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(alias = "default_features")]
    pub default_features: Option<bool>,
    pub optional: Option<bool>,
    pub git: Option<String>,
    pub branch: Option<String>,
    pub tag: Option<String>,
    pub rev: Option<String>,
    pub path: Option<String>,
}

/// Representation of an existing entry under `[dependencies]` in `Cargo.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExistingCrateDep {
    pub name: String,
    pub version: Option<String>,
    pub path: Option<String>,
    pub git: Option<String>,
    pub branch: Option<String>,
    pub tag: Option<String>,
    pub rev: Option<String>,
    pub workspace: bool,
    pub features: BTreeSet<String>,
    pub default_features: Option<bool>,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrateSource {
    Registry {
        version: Option<String>,
    },
    Path(String),
    Git {
        url: String,
        branch: Option<String>,
        tag: Option<String>,
        rev: Option<String>,
    },
    Workspace,
}

/// A planned `cargo add` invocation produced by [`plan_crate_sync`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoAddAction {
    pub crate_name: String,
    pub source: CrateSource,
    pub features_to_add: Vec<String>,
    pub no_default_features: bool,
    pub optional: bool,
    pub is_update_existing: bool,
}

impl CargoAddAction {
    /// Builds the argument list passed to `cargo` (starting with `"add"`).
    pub fn to_cargo_args(&self) -> Vec<String> {
        let mut args = vec!["add".to_string()];
        match &self.source {
            CrateSource::Registry { version } => {
                if !self.is_update_existing {
                    if let Some(ver) = version {
                        args.push(format!("{}@{ver}", self.crate_name));
                    } else {
                        args.push(self.crate_name.clone());
                    }
                } else {
                    args.push(self.crate_name.clone());
                }
            }
            CrateSource::Path(path) => {
                args.push("--path".to_string());
                args.push(path.clone());
                args.push(self.crate_name.clone());
            }
            CrateSource::Git {
                url,
                branch,
                tag,
                rev,
            } => {
                args.push("--git".to_string());
                args.push(url.clone());
                if let Some(branch) = branch {
                    args.push("--branch".to_string());
                    args.push(branch.clone());
                }
                if let Some(tag) = tag {
                    args.push("--tag".to_string());
                    args.push(tag.clone());
                }
                if let Some(rev) = rev {
                    args.push("--rev".to_string());
                    args.push(rev.clone());
                }
                args.push(self.crate_name.clone());
            }
            CrateSource::Workspace => {
                args.push(self.crate_name.clone());
            }
        }

        if !self.features_to_add.is_empty() {
            args.push("--features".to_string());
            args.push(self.features_to_add.join(","));
        }
        if self.no_default_features && !self.is_update_existing {
            args.push("--no-default-features".to_string());
        }
        if self.optional && !self.is_update_existing {
            args.push("--optional".to_string());
        }
        args
    }
}

#[derive(Debug, Clone)]
pub struct PackageManifestEntry {
    pub package_name: String,
    pub manifest: DrakiPackageManifest,
}

#[derive(Debug, Clone, Default)]
pub struct DiscoveredDrakiPackages {
    pub entries: Vec<PackageManifestEntry>,
    pub inspected_packages: Vec<String>,
    pub missing_packages: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SyncPlan {
    pub actions: Vec<CargoAddAction>,
    pub inspected_packages: Vec<String>,
    pub missing_packages: Vec<String>,
}

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse JSON at {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("failed to parse Cargo.toml at {path}: {source}")]
    Toml {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error(
        "package `{package}` requires engine {allowed}, which is incompatible with project engine `{project_engine}`"
    )]
    IncompatibleEngine {
        package: String,
        project_engine: Engine,
        allowed: String,
    },

    #[error(
        "package `{package}` supports targets {allowed}, which does not include `{target}`"
    )]
    IncompatibleTarget {
        package: String,
        target: TargetPlatform,
        allowed: String,
    },
}

#[derive(Debug, Default)]
struct AggregatedCrate {
    version: Option<String>,
    path: Option<String>,
    git: Option<String>,
    branch: Option<String>,
    tag: Option<String>,
    rev: Option<String>,
    features: BTreeSet<String>,
    default_features_enabled: bool,
    saw_no_default_features: bool,
    all_optional: bool,
    initialized: bool,
}

impl AggregatedCrate {
    fn merge(&mut self, spec: CrateSpec) {
        if !self.initialized {
            self.all_optional = spec.optional.unwrap_or(false);
            self.initialized = true;
        } else {
            self.all_optional &= spec.optional.unwrap_or(false);
        }

        if self.version.is_none() {
            self.version = spec.version;
        }
        if self.path.is_none() {
            self.path = spec.path;
        }
        if self.git.is_none() {
            self.git = spec.git;
            self.branch = spec.branch;
            self.tag = spec.tag;
            self.rev = spec.rev;
        }
        for feature in spec.features {
            if !feature.is_empty() {
                self.features.insert(feature);
            }
        }
        match spec.default_features {
            Some(false) => self.saw_no_default_features = true,
            Some(true) => self.default_features_enabled = true,
            None => {}
        }
    }

    fn no_default_features(&self) -> bool {
        self.saw_no_default_features && !self.default_features_enabled
    }
}

/// Reads and parses `[dependencies]` from a `Cargo.toml` file.
pub fn read_cargo_dependencies(
    cargo_toml_path: &Path,
) -> Result<BTreeMap<String, ExistingCrateDep>, ManifestError> {
    let raw = fs::read_to_string(cargo_toml_path).map_err(|source| ManifestError::Io {
        path: cargo_toml_path.to_path_buf(),
        source,
    })?;
    parse_cargo_dependencies(&raw, cargo_toml_path)
}

/// Parses `[dependencies]` from raw `Cargo.toml` contents.
pub fn parse_cargo_dependencies(
    raw: &str,
    path: &Path,
) -> Result<BTreeMap<String, ExistingCrateDep>, ManifestError> {
    let doc: toml::Value = toml::from_str(raw).map_err(|source| ManifestError::Toml {
        path: path.to_path_buf(),
        source,
    })?;

    let mut deps = BTreeMap::new();
    let Some(table) = doc.get("dependencies").and_then(toml::Value::as_table) else {
        return Ok(deps);
    };

    for (key, value) in table {
        let dep = parse_single_dep(key, value);
        deps.insert(dep.name.clone(), dep);
    }
    Ok(deps)
}

fn parse_single_dep(key: &str, value: &toml::Value) -> ExistingCrateDep {
    match value {
        toml::Value::String(ver) => ExistingCrateDep {
            name: key.to_string(),
            version: Some(ver.clone()),
            ..ExistingCrateDep::default()
        },
        toml::Value::Table(tbl) => {
            let actual_name = tbl
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(key)
                .to_string();
            let features = tbl
                .get("features")
                .and_then(toml::Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(toml::Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();

            ExistingCrateDep {
                name: actual_name,
                version: tbl
                    .get("version")
                    .and_then(toml::Value::as_str)
                    .map(ToString::to_string),
                path: tbl
                    .get("path")
                    .and_then(toml::Value::as_str)
                    .map(ToString::to_string),
                git: tbl
                    .get("git")
                    .and_then(toml::Value::as_str)
                    .map(ToString::to_string),
                branch: tbl
                    .get("branch")
                    .and_then(toml::Value::as_str)
                    .map(ToString::to_string),
                tag: tbl
                    .get("tag")
                    .and_then(toml::Value::as_str)
                    .map(ToString::to_string),
                rev: tbl
                    .get("rev")
                    .and_then(toml::Value::as_str)
                    .map(ToString::to_string),
                workspace: tbl
                    .get("workspace")
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(false),
                features,
                default_features: tbl
                    .get("default-features")
                    .and_then(toml::Value::as_bool),
                optional: tbl
                    .get("optional")
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(false),
            }
        }
        _ => ExistingCrateDep {
            name: key.to_string(),
            ..ExistingCrateDep::default()
        },
    }
}

/// Computes the minimal set of `cargo add` actions required to satisfy all Draki package
/// manifests while preserving existing `path` and `workspace = true` dependencies.
pub fn plan_crate_sync(
    project_engine: Engine,
    packages: &[PackageManifestEntry],
    existing_deps: &BTreeMap<String, ExistingCrateDep>,
    project_dir: &Path,
) -> Result<Vec<CargoAddAction>, ManifestError> {
    let mut aggregated: BTreeMap<String, AggregatedCrate> = BTreeMap::new();

    for entry in packages {
        entry
            .manifest
            .check_engine_compatibility(&entry.package_name, project_engine)?;
        for (crate_name, requirement) in &entry.manifest.crates {
            aggregated
                .entry(crate_name.clone())
                .or_default()
                .merge(requirement.clone().into_spec());
        }
        if let Some(per_engine) = entry.manifest.engine_crates.get(&project_engine) {
            for (crate_name, requirement) in per_engine {
                aggregated
                    .entry(crate_name.clone())
                    .or_default()
                    .merge(requirement.clone().into_spec());
            }
        }
    }

    let abs_project_dir = resolve_abs_dir(project_dir);
    let mut actions = Vec::new();

    for (crate_name, req) in aggregated {
        if let Some(existing) = existing_deps.get(&crate_name) {
            if let Some(action) = plan_update_existing(&crate_name, existing, &req) {
                actions.push(action);
            }
        } else {
            actions.push(plan_add_missing(&crate_name, &req, &abs_project_dir));
        }
    }

    Ok(actions)
}

fn plan_update_existing(
    crate_name: &str,
    existing: &ExistingCrateDep,
    req: &AggregatedCrate,
) -> Option<CargoAddAction> {
    let missing_features: Vec<String> = req
        .features
        .iter()
        .filter(|f| !existing.features.contains(*f))
        .cloned()
        .collect();

    if missing_features.is_empty() {
        return None;
    }

    let source = if let Some(path) = &existing.path {
        CrateSource::Path(path.clone())
    } else if existing.workspace {
        CrateSource::Workspace
    } else if let Some(git) = &existing.git {
        CrateSource::Git {
            url: git.clone(),
            branch: existing.branch.clone(),
            tag: existing.tag.clone(),
            rev: existing.rev.clone(),
        }
    } else {
        CrateSource::Registry {
            version: existing.version.clone(),
        }
    };

    Some(CargoAddAction {
        crate_name: crate_name.to_string(),
        source,
        features_to_add: missing_features,
        no_default_features: false,
        optional: false,
        is_update_existing: true,
    })
}

fn plan_add_missing(
    crate_name: &str,
    req: &AggregatedCrate,
    abs_project_dir: &Path,
) -> CargoAddAction {
    let source = if let Some(path) = &req.path {
        CrateSource::Path(path.clone())
    } else if let Some(url) = &req.git {
        CrateSource::Git {
            url: url.clone(),
            branch: req.branch.clone(),
            tag: req.tag.clone(),
            rev: req.rev.clone(),
        }
    } else if let Some(rel_workspace_path) = find_sibling_workspace_crate(abs_project_dir, crate_name)
    {
        CrateSource::Path(rel_workspace_path)
    } else {
        CrateSource::Registry {
            version: req.version.clone(),
        }
    };

    CargoAddAction {
        crate_name: crate_name.to_string(),
        source,
        features_to_add: req.features.iter().cloned().collect(),
        no_default_features: req.no_default_features(),
        optional: req.all_optional,
        is_update_existing: false,
    }
}

fn find_sibling_workspace_crate(abs_project_dir: &Path, crate_name: &str) -> Option<String> {
    for (depth, ancestor) in abs_project_dir.ancestors().enumerate() {
        for dir_name in ["crates", "plugins"] {
            let candidate = ancestor.join(dir_name).join(crate_name).join("Cargo.toml");
            if candidate.is_file() {
                let prefix = "../".repeat(depth);
                return Some(format!("{prefix}{dir_name}/{crate_name}"));
            }
        }
    }
    None
}

fn read_project_draki_package_names(project_dir: &Path) -> Result<Vec<String>, ManifestError> {
    let pkg_json = read_package_json(&project_dir.join("package.json"))?;
    Ok(pkg_json
        .dependencies
        .keys()
        .chain(pkg_json.dev_dependencies.keys())
        .filter(|name| is_draki_package_name(name))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}

/// Scans only prefix-matched Draki dependencies from `<project_dir>/package.json`
/// and plans Cargo sync actions against `<project_dir>/Cargo.toml`.
pub fn plan_project_sync(
    project_dir: &Path,
    project_engine: Engine,
) -> Result<SyncPlan, ManifestError> {
    let draki_packages = read_project_draki_package_names(project_dir)?;
    plan_packages_sync(project_dir, project_engine, &draki_packages)
}

/// Recursively discovers installed Draki-prefixed npm packages starting from `package_names`,
/// traversing transitive Draki-prefixed `dependencies` with cycle protection.
pub fn discover_draki_packages(
    project_dir: &Path,
    package_names: &[String],
) -> Result<DiscoveredDrakiPackages, ManifestError> {
    let abs_project_dir = resolve_abs_dir(project_dir);

    let mut entries = Vec::new();
    let mut inspected_set = BTreeSet::new();
    let mut missing_set = BTreeSet::new();
    let mut queued: HashSet<(String, PathBuf)> = HashSet::new();
    let mut visited_paths: HashSet<PathBuf> = HashSet::new();
    let mut queue: VecDeque<(String, PathBuf)> = VecDeque::new();

    let initial: BTreeSet<&str> = package_names
        .iter()
        .map(|s| extract_package_name(s))
        .filter(|name| is_draki_package_name(name))
        .collect();

    for pkg_name in initial {
        let key = (pkg_name.to_string(), abs_project_dir.clone());
        if queued.insert(key.clone()) {
            queue.push_back(key);
        }
    }

    while let Some((pkg_name, search_dir)) = queue.pop_front() {
        match resolve_installed_package_json(&search_dir, &abs_project_dir, &pkg_name) {
            Some(path) => {
                let canonical_path = canonicalize_clean(&path).unwrap_or_else(|_| path.clone());
                if !visited_paths.insert(canonical_path) {
                    inspected_set.insert(pkg_name);
                    continue;
                }
                let pkg = read_package_json(&path)?;
                inspected_set.insert(pkg_name.clone());
                let pkg_dir = path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| abs_project_dir.clone());
                for dep_name in pkg.dependencies.keys() {
                    if is_draki_package_name(dep_name) {
                        let next_key = (dep_name.clone(), pkg_dir.clone());
                        if queued.insert(next_key.clone()) {
                            queue.push_back(next_key);
                        }
                    }
                }
                if let Some(manifest) = pkg.draki {
                    entries.push(PackageManifestEntry {
                        package_name: pkg_name,
                        manifest,
                    });
                }
            }
            None => {
                missing_set.insert(pkg_name);
            }
        }
    }

    missing_set.retain(|name| !inspected_set.contains(name));

    Ok(DiscoveredDrakiPackages {
        entries,
        inspected_packages: inspected_set.into_iter().collect(),
        missing_packages: missing_set.into_iter().collect(),
    })
}

/// Discovers all direct and transitive installed Draki-prefixed npm packages declared in
/// `<project_dir>/package.json` (`dependencies` and `devDependencies`).
pub fn discover_project_draki_packages(
    project_dir: &Path,
) -> Result<DiscoveredDrakiPackages, ManifestError> {
    let draki_packages = read_project_draki_package_names(project_dir)?;
    discover_draki_packages(project_dir, &draki_packages)
}

/// Plans Cargo sync actions for a specific list of npm package names (ignoring non-Draki packages),
/// recursively traversing transitive Draki-prefixed dependencies with a cycle guard.
pub fn plan_packages_sync(
    project_dir: &Path,
    project_engine: Engine,
    package_names: &[String],
) -> Result<SyncPlan, ManifestError> {
    let abs_project_dir = resolve_abs_dir(project_dir);
    let existing_deps = read_cargo_dependencies(&abs_project_dir.join("Cargo.toml"))?;
    let discovered = discover_draki_packages(&abs_project_dir, package_names)?;

    let actions = plan_crate_sync(
        project_engine,
        &discovered.entries,
        &existing_deps,
        &abs_project_dir,
    )?;
    Ok(SyncPlan {
        actions,
        inspected_packages: discovered.inspected_packages,
        missing_packages: discovered.missing_packages,
    })
}

pub fn read_package_json(path: &Path) -> Result<PackageJson, ManifestError> {
    let raw = fs::read_to_string(path).map_err(|source| ManifestError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_str(&raw).map_err(|source| ManifestError::Json {
        path: path.to_path_buf(),
        source,
    })
}

fn resolve_installed_package_json(
    search_dir: &Path,
    abs_project_dir: &Path,
    package_name: &str,
) -> Option<PathBuf> {
    if let Some(found) = find_installed_package_json(search_dir, package_name) {
        return Some(found);
    }
    if let Ok(canonical_search) = canonicalize_clean(search_dir)
        && canonical_search != search_dir
        && let Some(found) = find_installed_package_json(&canonical_search, package_name)
    {
        return Some(found);
    }
    if search_dir != abs_project_dir {
        return find_installed_package_json(abs_project_dir, package_name);
    }
    None
}

fn find_installed_package_json(abs_project_dir: &Path, package_name: &str) -> Option<PathBuf> {
    for ancestor in abs_project_dir.ancestors() {
        let mut candidate = ancestor.join("node_modules");
        for segment in package_name.split('/') {
            candidate.push(segment);
        }
        candidate.push("package.json");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn prefix_filter_matches_official_and_third_party_draki_packages() {
        assert!(is_draki_package_name("@draki/core"));
        assert!(is_draki_package_name("@draki/iced-core"));
        assert!(is_draki_package_name("@draki/gpui-core"));
        assert!(is_draki_package_name("@draki/ui"));
        assert!(is_draki_package_name("draki-webview"));
        assert!(is_draki_package_name("draki-charts"));
        assert!(is_draki_package_name("@acme/draki-webview"));
        assert!(is_draki_package_name("@org/draki-audio"));

        assert!(!is_draki_package_name("react"));
        assert!(!is_draki_package_name("tailwind-merge"));
        assert!(!is_draki_package_name("@fontsource/inter"));
        assert!(!is_draki_package_name("@foo/bar"));
        assert!(!is_draki_package_name("draki"));
        assert!(!is_draki_package_name("draki-"));
        assert!(!is_draki_package_name("@draki/"));
        assert!(!is_draki_package_name("@/draki-bad"));
        assert!(!is_draki_package_name("@acme/draki-"));
        assert!(!is_draki_package_name("@acme/not-draki-pkg"));
    }

    #[test]
    fn extracts_package_name_without_version_specifier() {
        assert_eq!(extract_package_name("@draki/iced-core@^0.1.0"), "@draki/iced-core");
        assert_eq!(extract_package_name("@draki/iced-core"), "@draki/iced-core");
        assert_eq!(extract_package_name("@acme/draki-webview@1.2.3"), "@acme/draki-webview");
        assert_eq!(extract_package_name("draki-charts@latest"), "draki-charts");
        assert_eq!(extract_package_name("draki-charts"), "draki-charts");
    }

    #[test]
    fn rejects_gpui_package_in_iced_project() {
        let dir = TempDir::new().expect("create temp dir");
        let manifest: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "engine": "gpui",
                "crates": { "gpui": "0.3" }
            }"#,
        )
        .unwrap();

        let entries = vec![PackageManifestEntry {
            package_name: "@draki/gpui-core".to_string(),
            manifest,
        }];
        let err = plan_crate_sync(Engine::Iced, &entries, &BTreeMap::new(), dir.path())
            .expect_err("gpui package must fail in iced project");

        assert!(matches!(
            err,
            ManifestError::IncompatibleEngine {
                ref package,
                project_engine: Engine::Iced,
                ..
            } if package == "@draki/gpui-core"
        ));
    }

    #[test]
    fn merges_features_deduplicates_and_plans_new_crates() {
        let dir = TempDir::new().expect("create temp dir");
        let pkg_a: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "engine": "iced",
                "crates": {
                    "iced": { "version": "0.14", "features": ["svg", "image"] },
                    "draki-ext-widgets": "0.1"
                }
            }"#,
        )
        .unwrap();
        let pkg_b: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "engines": ["iced", "gpui"],
                "crates": {
                    "iced": { "version": "0.14", "features": ["image", "canvas"] },
                    "tiny-skia": { "version": "0.11", "defaultFeatures": false }
                }
            }"#,
        )
        .unwrap();

        let entries = vec![
            PackageManifestEntry {
                package_name: "@draki/iced-core".to_string(),
                manifest: pkg_a,
            },
            PackageManifestEntry {
                package_name: "@acme/draki-charts".to_string(),
                manifest: pkg_b,
            },
        ];

        let actions = plan_crate_sync(Engine::Iced, &entries, &BTreeMap::new(), dir.path())
            .expect("sync plan should succeed");

        assert_eq!(actions.len(), 3);
        assert_eq!(
            actions[0].to_cargo_args(),
            vec!["add", "draki-ext-widgets@0.1"]
        );
        assert_eq!(
            actions[1].to_cargo_args(),
            vec!["add", "iced@0.14", "--features", "canvas,image,svg"]
        );
        assert_eq!(
            actions[2].to_cargo_args(),
            vec!["add", "tiny-skia@0.11", "--no-default-features"]
        );
    }

    #[test]
    fn preserves_existing_path_and_workspace_dependencies() {
        let dir = TempDir::new().expect("create temp dir");
        let cargo_toml = r#"
[package]
name = "demo"
version = "0.1.0"
edition = "2024"

[dependencies]
draki-contract = { path = "../../crates/draki-contract" }
draki-iced-core = { path = "../../crates/draki-iced-core", features = ["motion"] }
draki-runtime = { workspace = true }
iced = { workspace = true, features = ["svg"] }
"#;
        let existing = parse_cargo_dependencies(cargo_toml, Path::new("Cargo.toml")).unwrap();

        let manifest: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "engine": "iced",
                "crates": {
                    "draki-contract": "0.1",
                    "draki-iced-core": { "version": "0.1", "features": ["motion", "chart"] },
                    "draki-runtime": "0.1",
                    "iced": { "version": "0.14", "features": ["svg", "image"] }
                }
            }"#,
        )
        .unwrap();

        let entries = vec![PackageManifestEntry {
            package_name: "@draki/iced-core".to_string(),
            manifest,
        }];

        let actions = plan_crate_sync(Engine::Iced, &entries, &existing, dir.path()).unwrap();

        // draki-contract and draki-runtime have no missing features -> skipped completely.
        assert_eq!(actions.len(), 2);

        // draki-iced-core preserves its local path and adds only the missing `chart` feature.
        assert_eq!(
            actions[0].to_cargo_args(),
            vec![
                "add",
                "--path",
                "../../crates/draki-iced-core",
                "draki-iced-core",
                "--features",
                "chart"
            ]
        );

        // iced preserves `workspace = true` (no `@0.14`) and adds only the missing `image` feature.
        assert_eq!(
            actions[1].to_cargo_args(),
            vec!["add", "iced", "--features", "image"]
        );
    }

    #[test]
    fn preserves_existing_git_branch_when_adding_missing_features() {
        let dir = TempDir::new().expect("create temp dir");
        let cargo_toml = r#"
[package]
name = "demo"
version = "0.1.0"
edition = "2024"

[dependencies]
custom-ui = { git = "https://example.com/custom-ui.git", branch = "main", features = ["a"] }
"#;
        let existing = parse_cargo_dependencies(cargo_toml, Path::new("Cargo.toml")).unwrap();
        let manifest: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "crates": {
                    "custom-ui": { "version": "0.5", "features": ["a", "b"] }
                }
            }"#,
        )
        .unwrap();

        let entries = vec![PackageManifestEntry {
            package_name: "draki-custom".to_string(),
            manifest,
        }];
        let actions = plan_crate_sync(Engine::Iced, &entries, &existing, dir.path()).unwrap();

        assert_eq!(actions.len(), 1);
        assert_eq!(
            actions[0].to_cargo_args(),
            vec![
                "add",
                "--git",
                "https://example.com/custom-ui.git",
                "--branch",
                "main",
                "custom-ui",
                "--features",
                "b"
            ]
        );
    }

    #[test]
    fn uses_sibling_workspace_crate_when_present_in_monorepo() {
        let root = TempDir::new().expect("create temp dir");
        let sibling_crate = root.path().join("crates/draki-iced-core");
        let app_dir = root.path().join("examples/my-app");
        fs::create_dir_all(&sibling_crate).unwrap();
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(
            sibling_crate.join("Cargo.toml"),
            "[package]\nname = \"draki-iced-core\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();

        let manifest: DrakiPackageManifest = serde_json::from_str(
            r#"{ "engine": "iced", "crates": { "draki-iced-core": "0.1" } }"#,
        )
        .unwrap();

        let entries = vec![PackageManifestEntry {
            package_name: "@draki/iced-core".to_string(),
            manifest,
        }];
        let actions = plan_crate_sync(Engine::Iced, &entries, &BTreeMap::new(), &app_dir).unwrap();

        assert_eq!(actions.len(), 1);
        assert_eq!(
            actions[0].to_cargo_args(),
            vec!["add", "--path", "../../crates/draki-iced-core", "draki-iced-core"]
        );
    }

    #[test]
    fn project_sync_ignores_unrelated_node_modules_packages() {
        let root = TempDir::new().expect("create temp dir");
        fs::write(
            root.path().join("package.json"),
            r#"{
                "name": "demo-ui",
                "dependencies": {
                    "@draki/core": "0.1.0",
                    "react": "19.0.0"
                },
                "devDependencies": {
                    "@fontsource/inter": "5.0.0",
                    "@acme/draki-audio": "0.1.0"
                }
            }"#,
        )
        .unwrap();
        fs::write(
            root.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
        )
        .unwrap();

        // Write valid Draki packages AND an unrelated `react` package with a fake `draki` field
        // to prove unrelated packages are never scanned.
        let draki_core = root.path().join("node_modules/@draki/core");
        let draki_audio = root.path().join("node_modules/@acme/draki-audio");
        let react_dir = root.path().join("node_modules/react");
        fs::create_dir_all(&draki_core).unwrap();
        fs::create_dir_all(&draki_audio).unwrap();
        fs::create_dir_all(&react_dir).unwrap();

        fs::write(
            draki_core.join("package.json"),
            r#"{"name": "@draki/core", "draki": {"crates": {"draki-ext-runtime": "0.1"}}}"#,
        )
        .unwrap();
        fs::write(
            draki_audio.join("package.json"),
            r#"{"name": "@acme/draki-audio", "draki": {"engine": "iced", "crates": {"rodio": "0.20"}}}"#,
        )
        .unwrap();
        fs::write(
            react_dir.join("package.json"),
            r#"{"name": "react", "draki": {"engine": "gpui", "crates": {"should-not-appear": "1.0"}}}"#,
        )
        .unwrap();

        let plan = plan_project_sync(root.path(), Engine::Iced).expect("sync should succeed");
        assert_eq!(
            plan.inspected_packages,
            vec!["@acme/draki-audio", "@draki/core"]
        );
        assert!(plan.missing_packages.is_empty());
        assert_eq!(plan.actions.len(), 2);
        assert_eq!(plan.actions[0].crate_name, "draki-ext-runtime");
        assert_eq!(
            plan.actions[0].to_cargo_args(),
            vec!["add", "draki-ext-runtime@0.1"]
        );
        assert_eq!(plan.actions[1].crate_name, "rodio");
        assert_eq!(plan.actions[1].to_cargo_args(), vec!["add", "rodio@0.20"]);
    }

    #[test]
    fn resolves_default_features_optional_renamed_deps_and_manifest_errors() {
        let dir = TempDir::new().expect("create temp dir");
        let existing = parse_cargo_dependencies(
            r#"
[dependencies]
iced = "0.14"
rt = { package = "draki-runtime", version = "0.1" }
"#,
            Path::new("Cargo.toml"),
        )
        .unwrap();

        let pkg_a: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "crates": {
                    "iced": { "version": "0.14", "features": ["svg"], "defaultFeatures": false, "optional": true },
                    "draki-runtime": "0.1",
                    "opt-only": { "version": "0.2", "optional": true, "defaultFeatures": false },
                    "mixed-flags": { "version": "1.0", "optional": true, "defaultFeatures": false }
                }
            }"#,
        )
        .unwrap();
        let pkg_b: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "crates": {
                    "mixed-flags": { "version": "1.0", "optional": false, "defaultFeatures": true },
                    "custom-git": { "git": "https://example.com/repo.git", "tag": "v1.0" }
                }
            }"#,
        )
        .unwrap();

        let actions = plan_crate_sync(
            Engine::Iced,
            &[
                PackageManifestEntry {
                    package_name: "@draki/a".to_string(),
                    manifest: pkg_a,
                },
                PackageManifestEntry {
                    package_name: "@draki/b".to_string(),
                    manifest: pkg_b,
                },
            ],
            &existing,
            dir.path(),
        )
        .unwrap();

        // draki-runtime is already satisfied via renamed `rt` alias -> no action
        assert!(!actions.iter().any(|a| a.crate_name == "draki-runtime"));

        let iced = actions.iter().find(|a| a.crate_name == "iced").unwrap();
        assert_eq!(iced.to_cargo_args(), vec!["add", "iced", "--features", "svg"]);

        let opt_only = actions.iter().find(|a| a.crate_name == "opt-only").unwrap();
        assert_eq!(
            opt_only.to_cargo_args(),
            vec!["add", "opt-only@0.2", "--no-default-features", "--optional"]
        );

        let mixed = actions.iter().find(|a| a.crate_name == "mixed-flags").unwrap();
        assert_eq!(mixed.to_cargo_args(), vec!["add", "mixed-flags@1.0"]);

        let git = actions.iter().find(|a| a.crate_name == "custom-git").unwrap();
        assert_eq!(
            git.to_cargo_args(),
            vec!["add", "--git", "https://example.com/repo.git", "--tag", "v1.0", "custom-git"]
        );

        // Error variants: Io, Json, Toml
        assert!(matches!(
            read_package_json(&dir.path().join("missing.json")).unwrap_err(),
            ManifestError::Io { .. }
        ));
        fs::write(dir.path().join("bad.json"), "{").unwrap();
        assert!(matches!(
            read_package_json(&dir.path().join("bad.json")).unwrap_err(),
            ManifestError::Json { .. }
        ));
        assert!(matches!(
            parse_cargo_dependencies("[dependencies\n", Path::new("Cargo.toml")).unwrap_err(),
            ManifestError::Toml { .. }
        ));
    }

    #[test]
    fn uses_sibling_workspace_plugin_crate_under_plugins_directory() {
        let root = TempDir::new().expect("create temp dir");
        let plugin_crate = root.path().join("plugins/draki-plugin-screenshot");
        let app_dir = root.path().join("examples/my-app");
        fs::create_dir_all(&plugin_crate).unwrap();
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(
            plugin_crate.join("Cargo.toml"),
            "[package]\nname = \"draki-plugin-screenshot\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();

        let manifest: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "targets": ["macos", "linux", "windows"],
                "crates": { "draki-plugin-screenshot": "0.1" }
            }"#,
        )
        .unwrap();

        let entries = vec![PackageManifestEntry {
            package_name: "@draki/plugin-screenshot".to_string(),
            manifest: manifest.clone(),
        }];
        let actions = plan_crate_sync(Engine::Iced, &entries, &BTreeMap::new(), &app_dir).unwrap();

        assert_eq!(actions.len(), 1);
        assert_eq!(
            actions[0].to_cargo_args(),
            vec![
                "add",
                "--path",
                "../../plugins/draki-plugin-screenshot",
                "draki-plugin-screenshot"
            ]
        );

        assert!(
            manifest
                .check_target_compatibility("@draki/plugin-screenshot", TargetPlatform::Macos)
                .is_ok()
        );
        let err = manifest
            .check_target_compatibility("@draki/plugin-screenshot", TargetPlatform::Wasm)
            .expect_err("desktop-only plugin must fail wasm target compatibility check");
        assert!(matches!(
            err,
            ManifestError::IncompatibleTarget {
                target: TargetPlatform::Wasm,
                ..
            }
        ));
    }

    #[test]
    fn syncs_engine_scoped_crates_for_cross_engine_packages_like_motion() {
        let dir = TempDir::new().expect("create temp dir");
        let manifest: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "crates": { "draki-motion": "0.1" },
                "engineCrates": {
                    "iced": { "draki-iced-core": { "version": "0.1", "features": ["motion"] } },
                    "gpui": { "draki-gpui-core": { "version": "0.1", "features": ["motion"] } }
                }
            }"#,
        )
        .unwrap();
        let entries = vec![PackageManifestEntry {
            package_name: "@draki/motion".to_string(),
            manifest,
        }];

        let iced_actions =
            plan_crate_sync(Engine::Iced, &entries, &BTreeMap::new(), dir.path()).unwrap();
        assert_eq!(iced_actions.len(), 2);
        assert_eq!(
            iced_actions[0].to_cargo_args(),
            vec!["add", "draki-iced-core@0.1", "--features", "motion"]
        );
        assert_eq!(iced_actions[1].to_cargo_args(), vec!["add", "draki-motion@0.1"]);

        let gpui_actions =
            plan_crate_sync(Engine::Gpui, &entries, &BTreeMap::new(), dir.path()).unwrap();
        assert_eq!(gpui_actions.len(), 2);
        assert_eq!(
            gpui_actions[0].to_cargo_args(),
            vec!["add", "draki-gpui-core@0.1", "--features", "motion"]
        );
        assert_eq!(gpui_actions[1].to_cargo_args(), vec!["add", "draki-motion@0.1"]);

        // Updating an existing path-based engine crate preserves its local path and adds only `motion`.
        let existing = parse_cargo_dependencies(
            "[dependencies]\ndraki-iced-core = { path = \"../../crates/draki-iced-core\" }\n",
            Path::new("Cargo.toml"),
        )
        .unwrap();
        let update_actions =
            plan_crate_sync(Engine::Iced, &entries, &existing, dir.path()).unwrap();
        assert_eq!(update_actions.len(), 2);
        assert!(update_actions[0].is_update_existing);
        assert_eq!(
            update_actions[0].to_cargo_args(),
            vec![
                "add",
                "--path",
                "../../crates/draki-iced-core",
                "draki-iced-core",
                "--features",
                "motion"
            ]
        );
        assert_eq!(update_actions[1].to_cargo_args(), vec!["add", "draki-motion@0.1"]);
    }
    #[test]
    fn merges_compiler_plugin_base_crate_with_engine_specific_features() {
        let dir = TempDir::new().expect("create temp dir");
        // Base `crates` carries version + `core-feat` + `defaultFeatures: false`, while
        // `engineCrates` adds ONLY engine-specific features (no version), ensuring features
        // and metadata are genuinely merged rather than overwritten.
        let manifest: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "compilerPlugin": "./src/index.ts",
                "crates": {
                    "draki-plugin-ext": {
                        "version": "0.1",
                        "features": ["core-feat"],
                        "defaultFeatures": false
                    }
                },
                "engineCrates": {
                    "iced": { "draki-plugin-ext": { "features": ["iced"] } },
                    "gpui": { "draki-plugin-ext": { "features": ["gpui"] } }
                }
            }"#,
        )
        .unwrap();
        assert_eq!(
            manifest.compiler_plugin,
            Some(serde_json::Value::String("./src/index.ts".to_string()))
        );

        let entries = vec![PackageManifestEntry {
            package_name: "@acme/draki-ext".to_string(),
            manifest,
        }];
        let iced_actions =
            plan_crate_sync(Engine::Iced, &entries, &BTreeMap::new(), dir.path()).unwrap();
        assert_eq!(iced_actions.len(), 1);
        assert_eq!(
            iced_actions[0].to_cargo_args(),
            vec![
                "add",
                "draki-plugin-ext@0.1",
                "--features",
                "core-feat,iced",
                "--no-default-features"
            ]
        );

        let gpui_actions =
            plan_crate_sync(Engine::Gpui, &entries, &BTreeMap::new(), dir.path()).unwrap();
        assert_eq!(gpui_actions.len(), 1);
        assert_eq!(
            gpui_actions[0].to_cargo_args(),
            vec![
                "add",
                "draki-plugin-ext@0.1",
                "--features",
                "core-feat,gpui",
                "--no-default-features"
            ]
        );

        // Existing path dep missing only the engine feature updates in place without dropping path.
        let existing = parse_cargo_dependencies(
            "[dependencies]\ndraki-plugin-ext = { path = \"../../plugins/draki-plugin-ext\", features = [\"core-feat\"] }\n",
            Path::new("Cargo.toml"),
        )
        .unwrap();
        let update_actions =
            plan_crate_sync(Engine::Iced, &entries, &existing, dir.path()).unwrap();
        assert_eq!(update_actions.len(), 1);
        assert!(update_actions[0].is_update_existing);
        assert_eq!(
            update_actions[0].to_cargo_args(),
            vec![
                "add",
                "--path",
                "../../plugins/draki-plugin-ext",
                "draki-plugin-ext",
                "--features",
                "iced"
            ]
        );

        // Existing dep with all required features already enabled produces zero actions.
        let satisfied = parse_cargo_dependencies(
            "[dependencies]\ndraki-plugin-ext = { path = \"../../plugins/draki-plugin-ext\", features = [\"core-feat\", \"iced\"] }\n",
            Path::new("Cargo.toml"),
        )
        .unwrap();
        assert!(
            plan_crate_sync(Engine::Iced, &entries, &satisfied, dir.path())
                .unwrap()
                .is_empty()
        );

        let bool_manifest: DrakiPackageManifest =
            serde_json::from_str(r#"{ "compilerPlugin": true }"#).unwrap();
        assert_eq!(
            bool_manifest.compiler_plugin,
            Some(serde_json::Value::Bool(true))
        );
    }

    #[test]
    fn syncs_web_engine_crates_and_rejects_incompatible_desktop_packages() {
        let dir = TempDir::new().expect("create temp dir");
        let dnd_manifest: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "engines": ["iced", "gpui", "web"],
                "compilerPlugin": "./src/index.ts",
                "crates": { "draki-plugin-dnd": "0.1" },
                "engineCrates": {
                    "iced": { "draki-plugin-dnd": { "version": "0.1", "features": ["iced"] } },
                    "gpui": { "draki-plugin-dnd": { "version": "0.1", "features": ["gpui"] } },
                    "web": { "draki-plugin-dnd": { "version": "0.1", "features": ["web"] } }
                }
            }"#,
        )
        .unwrap();
        let motion_manifest: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "engines": ["iced", "gpui", "tui", "web"],
                "crates": { "draki-motion": "0.1" },
                "engineCrates": {
                    "web": { "draki-web-core": { "version": "0.1", "features": ["motion"] } }
                }
            }"#,
        )
        .unwrap();

        let actions = plan_crate_sync(
            Engine::Web,
            &[
                PackageManifestEntry {
                    package_name: "@draki/dnd".to_string(),
                    manifest: dnd_manifest,
                },
                PackageManifestEntry {
                    package_name: "@draki/motion".to_string(),
                    manifest: motion_manifest,
                },
            ],
            &BTreeMap::new(),
            dir.path(),
        )
        .expect("web engine crate sync should succeed");

        assert_eq!(actions.len(), 3);
        assert_eq!(actions[0].to_cargo_args(), vec!["add", "draki-motion@0.1"]);
        assert_eq!(
            actions[1].to_cargo_args(),
            vec!["add", "draki-plugin-dnd@0.1", "--features", "web"]
        );
        assert_eq!(
            actions[2].to_cargo_args(),
            vec!["add", "draki-web-core@0.1", "--features", "motion"]
        );

        let gpui_kit: DrakiPackageManifest = serde_json::from_str(
            r#"{
                "engine": "gpui",
                "crates": { "gpui-component": "1.1" }
            }"#,
        )
        .unwrap();
        let err = plan_crate_sync(
            Engine::Web,
            &[PackageManifestEntry {
                package_name: "@draki/gpui-kit".to_string(),
                manifest: gpui_kit,
            }],
            &BTreeMap::new(),
            dir.path(),
        )
        .expect_err("gpui-only package must be rejected in web project");
        assert!(matches!(
            err,
            ManifestError::IncompatibleEngine {
                project_engine: Engine::Web,
                ..
            }
        ));
    }

    #[test]
    fn traverses_transitive_draki_dependencies_while_ignoring_non_draki_and_transitive_dev_deps() {
        let root = TempDir::new().expect("create temp dir");
        fs::write(
            root.path().join("package.json"),
            r#"{
                "name": "demo-gpui",
                "dependencies": {
                    "@draki/gpui-kit": "0.1.0"
                }
            }"#,
        )
        .unwrap();
        fs::write(
            root.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\ndraki-gpui-core = { path = \"../../crates/draki-gpui-core\" }\n",
        )
        .unwrap();

        let gpui_kit = root.path().join("node_modules/@draki/gpui-kit");
        let motion = root.path().join("node_modules/@draki/motion");
        let nested_charts = motion.join("node_modules/draki-charts");
        let third_party = root.path().join("node_modules/@acme/draki-easing");
        let non_draki = root.path().join("node_modules/tailwind-merge");
        let dev_only_draki = root.path().join("node_modules/@draki/dev-only");

        for dir in [
            &gpui_kit,
            &motion,
            &nested_charts,
            &third_party,
            &non_draki,
            &dev_only_draki,
        ] {
            fs::create_dir_all(dir).unwrap();
        }

        fs::write(
            gpui_kit.join("package.json"),
            r#"{
                "name": "@draki/gpui-kit",
                "draki": {
                    "engine": "gpui",
                    "crates": { "gpui-component": "1.1" }
                },
                "dependencies": {
                    "@draki/motion": "0.1.0",
                    "tailwind-merge": "3.0.1"
                },
                "devDependencies": {
                    "@draki/dev-only": "0.1.0"
                }
            }"#,
        )
        .unwrap();
        fs::write(
            motion.join("package.json"),
            r#"{
                "name": "@draki/motion",
                "draki": {
                    "crates": { "draki-motion": "0.1" },
                    "engineCrates": {
                        "gpui": { "draki-gpui-core": { "version": "0.1", "features": ["motion"] } }
                    }
                },
                "dependencies": {
                    "draki-charts": "0.1.0"
                }
            }"#,
        )
        .unwrap();
        fs::write(
            nested_charts.join("package.json"),
            r#"{
                "name": "draki-charts",
                "dependencies": {
                    "@acme/draki-easing": "0.1.0"
                }
            }"#,
        )
        .unwrap();
        fs::write(
            third_party.join("package.json"),
            r#"{
                "name": "@acme/draki-easing",
                "draki": {
                    "crates": { "bezier-math": "0.3" }
                }
            }"#,
        )
        .unwrap();
        fs::write(
            non_draki.join("package.json"),
            r#"{
                "name": "tailwind-merge",
                "draki": { "crates": { "must-not-sync": "1.0" } }
            }"#,
        )
        .unwrap();
        fs::write(
            dev_only_draki.join("package.json"),
            r#"{
                "name": "@draki/dev-only",
                "draki": { "crates": { "must-not-sync-dev": "1.0" } }
            }"#,
        )
        .unwrap();

        let plan = plan_project_sync(root.path(), Engine::Gpui)
            .expect("transitive sync should succeed");
        assert_eq!(
            plan.inspected_packages,
            vec![
                "@acme/draki-easing",
                "@draki/gpui-kit",
                "@draki/motion",
                "draki-charts",
            ]
        );
        assert!(plan.missing_packages.is_empty());

        let args: Vec<Vec<String>> = plan.actions.iter().map(CargoAddAction::to_cargo_args).collect();
        assert_eq!(
            args,
            vec![
                vec!["add", "bezier-math@0.3"],
                vec![
                    "add",
                    "--path",
                    "../../crates/draki-gpui-core",
                    "draki-gpui-core",
                    "--features",
                    "motion",
                ],
                vec!["add", "draki-motion@0.1"],
                vec!["add", "gpui-component@1.1"],
            ]
        );
    }

    #[test]
    fn transitive_sync_terminates_cleanly_on_cyclic_and_self_referential_draki_dependencies() {
        let root = TempDir::new().expect("create temp dir");
        fs::write(
            root.path().join("Cargo.toml"),
            "[package]\nname = \"cycle\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
        )
        .unwrap();

        let pkg_a = root.path().join("node_modules/@draki/alpha");
        let pkg_b = root.path().join("node_modules/@draki/beta");
        fs::create_dir_all(&pkg_a).unwrap();
        fs::create_dir_all(&pkg_b).unwrap();

        fs::write(
            pkg_a.join("package.json"),
            r#"{
                "name": "@draki/alpha",
                "draki": { "crates": { "crate-a": "0.1" } },
                "dependencies": {
                    "@draki/alpha": "0.1.0",
                    "@draki/beta": "0.1.0"
                }
            }"#,
        )
        .unwrap();
        fs::write(
            pkg_b.join("package.json"),
            r#"{
                "name": "@draki/beta",
                "draki": { "crates": { "crate-b": "0.2" } },
                "dependencies": {
                    "@draki/alpha": "0.1.0",
                    "@draki/missing-leaf": "0.1.0"
                }
            }"#,
        )
        .unwrap();

        let plan = plan_packages_sync(
            root.path(),
            Engine::Iced,
            &["@draki/alpha@^0.1.0".to_string()],
        )
        .expect("cyclic draki graph must terminate cleanly");

        assert_eq!(plan.inspected_packages, vec!["@draki/alpha", "@draki/beta"]);
        assert_eq!(plan.missing_packages, vec!["@draki/missing-leaf"]);
        let args: Vec<Vec<String>> = plan.actions.iter().map(CargoAddAction::to_cargo_args).collect();
        assert_eq!(
            args,
            vec![vec!["add", "crate-a@0.1"], vec!["add", "crate-b@0.2"]]
        );
    }

    #[test]
    fn missing_dep_in_one_package_does_not_shadow_nested_dep_in_another_and_errors_propagate() {
        let root = TempDir::new().expect("create temp dir");
        fs::write(
            root.path().join("Cargo.toml"),
            "[package]\nname = \"shadow\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
        )
        .unwrap();

        // Package A (sorted first alphabetically) depends on `@draki/shared`, which is NOT hoisted
        // at root. Package B also depends on `@draki/shared`, which IS installed nested under B.
        let pkg_a = root.path().join("node_modules/@draki/aaa");
        let pkg_b = root.path().join("node_modules/@draki/bbb");
        let nested_shared = pkg_b.join("node_modules/@draki/shared");
        for dir in [&pkg_a, &pkg_b, &nested_shared] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(
            pkg_a.join("package.json"),
            r#"{"name":"@draki/aaa","dependencies":{"@draki/shared":"0.1.0"}}"#,
        )
        .unwrap();
        fs::write(
            pkg_b.join("package.json"),
            r#"{"name":"@draki/bbb","dependencies":{"@draki/shared":"0.1.0"}}"#,
        )
        .unwrap();
        fs::write(
            nested_shared.join("package.json"),
            r#"{"name":"@draki/shared","draki":{"crates":{"shared-crate":"0.4"}}}"#,
        )
        .unwrap();

        let plan = plan_packages_sync(
            root.path(),
            Engine::Iced,
            &["@draki/aaa".to_string(), "@draki/bbb".to_string()],
        )
        .expect("nested transitive package must not be shadowed");
        assert_eq!(
            plan.inspected_packages,
            vec!["@draki/aaa", "@draki/bbb", "@draki/shared"]
        );
        assert!(plan.missing_packages.is_empty());
        assert_eq!(plan.actions.len(), 1);
        assert_eq!(
            plan.actions[0].to_cargo_args(),
            vec!["add", "shared-crate@0.4"]
        );

        // Transitive IncompatibleEngine error propagates cleanly.
        let wrapper = root.path().join("node_modules/@draki/wrapper");
        let gpui_only = root.path().join("node_modules/@draki/gpui-only");
        fs::create_dir_all(&wrapper).unwrap();
        fs::create_dir_all(&gpui_only).unwrap();
        fs::write(
            wrapper.join("package.json"),
            r#"{"name":"@draki/wrapper","dependencies":{"@draki/gpui-only":"0.1.0"}}"#,
        )
        .unwrap();
        fs::write(
            gpui_only.join("package.json"),
            r#"{"name":"@draki/gpui-only","draki":{"engine":"gpui","crates":{"gpui":"0.3"}}}"#,
        )
        .unwrap();

        let compat_err = plan_packages_sync(
            root.path(),
            Engine::Iced,
            &["@draki/wrapper".to_string()],
        )
        .expect_err("transitive engine incompatibility must fail");
        assert!(matches!(
            compat_err,
            ManifestError::IncompatibleEngine {
                ref package,
                project_engine: Engine::Iced,
                ..
            } if package == "@draki/gpui-only"
        ));

        // Malformed JSON in a transitive Draki dependency propagates ManifestError::Json.
        let broken_parent = root.path().join("node_modules/@draki/broken-parent");
        let broken_child = root.path().join("node_modules/@draki/broken-child");
        fs::create_dir_all(&broken_parent).unwrap();
        fs::create_dir_all(&broken_child).unwrap();
        fs::write(
            broken_parent.join("package.json"),
            r#"{"name":"@draki/broken-parent","dependencies":{"@draki/broken-child":"0.1.0"}}"#,
        )
        .unwrap();
        fs::write(broken_child.join("package.json"), "{ invalid json").unwrap();

        let json_err = plan_packages_sync(
            root.path(),
            Engine::Iced,
            &["@draki/broken-parent".to_string()],
        )
        .expect_err("malformed transitive package.json must return ManifestError::Json");
        assert!(matches!(json_err, ManifestError::Json { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn resolves_symlinked_pnpm_virtual_store_and_project_root_fallback() {
        use std::os::unix::fs::symlink;

        let root = TempDir::new().expect("create temp dir");
        let app_dir = root.path().join("apps/demo");
        let pnpm_kit_dir = root
            .path()
            .join("store/.pnpm/@draki+kit@0.1.0/node_modules/@draki/kit");
        let pnpm_peer_motion = root
            .path()
            .join("store/.pnpm/@draki+kit@0.1.0/node_modules/@draki/motion");
        let app_hoisted_extra = app_dir.join("node_modules/@draki/extra");

        for dir in [&app_dir, &pnpm_kit_dir, &pnpm_peer_motion, &app_hoisted_extra] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(
            app_dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
        )
        .unwrap();

        // Symlink `apps/demo/node_modules/@draki/kit` -> external `.pnpm` store entry.
        fs::create_dir_all(app_dir.join("node_modules/@draki")).unwrap();
        symlink(&pnpm_kit_dir, app_dir.join("node_modules/@draki/kit"))
            .expect("create pnpm symlink");

        fs::write(
            pnpm_kit_dir.join("package.json"),
            r#"{
                "name": "@draki/kit",
                "dependencies": {
                    "@draki/motion": "0.1.0",
                    "@draki/extra": "0.1.0"
                }
            }"#,
        )
        .unwrap();
        fs::write(
            pnpm_peer_motion.join("package.json"),
            r#"{"name":"@draki/motion","draki":{"crates":{"draki-motion":"0.1"}}}"#,
        )
        .unwrap();
        fs::write(
            app_hoisted_extra.join("package.json"),
            r#"{"name":"@draki/extra","draki":{"crates":{"extra-crate":"0.2"}}}"#,
        )
        .unwrap();

        let plan = plan_packages_sync(&app_dir, Engine::Gpui, &["@draki/kit".to_string()])
            .expect("pnpm symlinked store + project root fallback must resolve");
        assert_eq!(
            plan.inspected_packages,
            vec!["@draki/extra", "@draki/kit", "@draki/motion"]
        );
        assert!(plan.missing_packages.is_empty());
        let args: Vec<Vec<String>> = plan.actions.iter().map(CargoAddAction::to_cargo_args).collect();
        assert_eq!(
            args,
            vec![
                vec!["add", "draki-motion@0.1"],
                vec!["add", "extra-crate@0.2"],
            ]
        );
    }
}
