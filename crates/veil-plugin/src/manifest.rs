//! `plugin.toml` manifest schema for unified Veil plugins.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;
use veil_protocol::{
    LayoutDocument, LayoutNode, LayoutRegistration, ModuleRegistration, MonitorRole,
    PluginControlDecl, PluginPermission, SurfaceKind,
};

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("I/O error reading {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid plugin.toml in {path}: {source}")]
    ParseToml {
        path: PathBuf,
        source: Box<toml::de::Error>,
    },
    #[error("invalid layout file {path}: {message}")]
    ParseLayout { path: PathBuf, message: String },
    #[error("invalid plugin manifest: {0}")]
    Invalid(String),
}

/// Optional declarative layout file shipped inside a plugin directory (zero-process layout plugin).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticLayoutDecl {
    /// Short layout ID (automatically prefixed as `<plugin_id>:<id>` if unqualified).
    pub id: String,
    pub name: String,
    pub surface: SurfaceKind,
    #[serde(default)]
    pub monitor_role: MonitorRole,
    /// Relative path to a `.toml` or `.json` file containing a `LayoutDocument`.
    pub file: String,
}

/// Optional declarative composable module fragment shipped inside a plugin directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticModuleDecl {
    /// Short module ID (automatically prefixed as `<plugin_id>:<id>` if unqualified).
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Relative path to a `.toml` or `.json` file containing a `LayoutNode` fragment.
    pub file: String,
}

/// Standard `plugin.toml` manifest — uniform for all plugins regardless of purpose.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: Option<String>,
    /// Explicit least-privilege capabilities requested by this plugin.
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    /// Optional executable or interpreter command (omit for pure declarative layout/theme plugins).
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default = "default_true")]
    pub auto_restart: bool,
    /// Optional static declarative layout files registered automatically when `layout.provide` is granted.
    #[serde(default)]
    pub layouts: Vec<StaticLayoutDecl>,
    /// Optional composable surface modules registered automatically when `layout.provide` is granted.
    #[serde(default)]
    pub modules: Vec<StaticModuleDecl>,
    /// Optional declarative Control Center input forms bound to `custom/<namespace>/<entry_key>`.
    #[serde(default)]
    pub controls: Vec<PluginControlDecl>,
}

fn default_version() -> String {
    "0.1.0".into()
}

fn default_true() -> bool {
    true
}

/// Loaded plugin package paired with its on-disk directory.
#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
}

impl DiscoveredPlugin {
    pub fn load(dir: &Path) -> Result<Self, ManifestError> {
        let manifest_path = dir.join("plugin.toml");
        let raw = fs::read_to_string(&manifest_path).map_err(|source| ManifestError::Io {
            path: manifest_path.clone(),
            source,
        })?;
        let manifest: PluginManifest =
            toml::from_str(&raw).map_err(|source| ManifestError::ParseToml {
                path: manifest_path,
                source: Box::new(source),
            })?;

        if manifest.id.trim().is_empty() || manifest.id.eq_ignore_ascii_case("builtin") {
            return Err(ManifestError::Invalid(format!(
                "plugin id `{}` is reserved or empty",
                manifest.id
            )));
        }

        Ok(Self {
            manifest,
            dir: dir.to_path_buf(),
        })
    }

    pub fn has_permission(&self, perm: PluginPermission) -> bool {
        self.manifest.permissions.contains(&perm)
    }

    /// Resolve the executable path: checks plugin directory first, then sibling of current `veil`
    /// binary (handy for official bundled plugins), then falls back to PATH lookup.
    pub fn resolve_entry(&self) -> Option<PathBuf> {
        let entry = self.manifest.entry.as_ref()?;
        let direct = self.dir.join(entry);
        if direct.exists() {
            return Some(direct);
        }
        #[cfg(target_os = "windows")]
        {
            let with_exe = self.dir.join(format!("{entry}.exe"));
            if with_exe.exists() {
                return Some(with_exe);
            }
        }
        if let Ok(cur_exe) = std::env::current_exe()
            && let Some(bin_dir) = cur_exe.parent()
        {
            let candidates = [Some(bin_dir), bin_dir.parent()];
            for candidate_dir in candidates.into_iter().flatten() {
                let sibling = candidate_dir.join(entry);
                if sibling.exists() {
                    return Some(sibling);
                }
                #[cfg(target_os = "windows")]
                {
                    let sibling_exe = candidate_dir.join(format!("{entry}.exe"));
                    if sibling_exe.exists() {
                        return Some(sibling_exe);
                    }
                }
            }
        }
        Some(PathBuf::from(entry))
    }

    /// Load all static `LayoutDocument` files declared in `plugin.toml`.
    pub fn load_static_layouts(&self) -> Result<Vec<LayoutRegistration>, ManifestError> {
        let mut regs = Vec::new();
        for decl in &self.manifest.layouts {
            let path = self.dir.join(&decl.file);
            let raw = fs::read_to_string(&path).map_err(|source| ManifestError::Io {
                path: path.clone(),
                source,
            })?;
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let document: LayoutDocument = if ext == "json" {
                serde_json::from_str(&raw).map_err(|e| ManifestError::ParseLayout {
                    path: path.clone(),
                    message: e.to_string(),
                })?
            } else {
                toml::from_str(&raw).map_err(|e| ManifestError::ParseLayout {
                    path: path.clone(),
                    message: e.to_string(),
                })?
            };

            let qualified_id = if decl.id.contains(':') {
                decl.id.clone()
            } else {
                format!("{}:{}", self.manifest.id, decl.id)
            };

            regs.push(LayoutRegistration {
                id: qualified_id,
                name: decl.name.clone(),
                provider: self.manifest.id.clone(),
                surface: decl.surface,
                monitor_role: decl.monitor_role,
                document,
            });
        }
        Ok(regs)
    }

    /// Load all static composable `LayoutNode` module fragments declared in `plugin.toml`.
    pub fn load_static_modules(&self) -> Result<Vec<ModuleRegistration>, ManifestError> {
        let mut regs = Vec::new();
        for decl in &self.manifest.modules {
            let path = self.dir.join(&decl.file);
            let raw = fs::read_to_string(&path).map_err(|source| ManifestError::Io {
                path: path.clone(),
                source,
            })?;
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let node: LayoutNode = if ext == "json" {
                serde_json::from_str(&raw).map_err(|e| ManifestError::ParseLayout {
                    path: path.clone(),
                    message: e.to_string(),
                })?
            } else {
                toml::from_str(&raw).map_err(|e| ManifestError::ParseLayout {
                    path: path.clone(),
                    message: e.to_string(),
                })?
            };

            let qualified_id = if decl.id.starts_with(&format!("{}:", self.manifest.id)) {
                decl.id.clone()
            } else {
                format!("{}:{}", self.manifest.id, decl.id.trim_start_matches(':'))
            };

            regs.push(ModuleRegistration {
                id: qualified_id,
                name: decl.name.clone(),
                description: decl.description.clone(),
                provider: self.manifest.id.clone(),
                node,
            });
        }
        Ok(regs)
    }
}

/// Scan one or more search directories for immediate child folders containing `plugin.toml`.
pub fn discover_plugins(dirs: &[PathBuf]) -> Vec<DiscoveredPlugin> {
    let mut found = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("plugin.toml").exists() {
                match DiscoveredPlugin::load(&path) {
                    Ok(plugin) => {
                        if seen_ids.insert(plugin.manifest.id.clone()) {
                            found.push(plugin);
                        }
                    }
                    Err(err) => {
                        tracing::warn!(%err, dir = %path.display(), "skipping invalid plugin");
                    }
                }
            }
        }
    }

    found.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    found
}
