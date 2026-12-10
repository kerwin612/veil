//! `plugin.toml` manifest schema for unified Veil plugins.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;
use veil_protocol::{
    LayoutDocument, LayoutNode, LayoutRegistration, ModuleRegistration, MonitorRole,
    OverlayRegistration, OverlaySpec, PluginControlDecl, PluginPermission, SurfaceKind,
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

/// Optional declarative full-screen transparent overlay shipped inside a plugin directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticOverlayDecl {
    /// Short overlay ID (automatically prefixed as `<plugin_id>:<id>` if unqualified).
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_overlay_surface")]
    pub surface: SurfaceKind,
    /// Relative path to a `.toml` or `.json` file containing an `OverlaySpec`.
    pub file: String,
}

fn default_overlay_surface() -> SurfaceKind {
    SurfaceKind::Lock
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
    /// High-capability optional permissions supported by this plugin (inactive until explicitly
    /// user-granted via `config.toml` `[plugins.grants]` or Control Center).
    #[serde(default)]
    pub optional_permissions: Vec<PluginPermission>,
    /// Optional executable or interpreter command (omit for pure declarative layout/theme plugins).
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default = "default_true")]
    pub auto_restart: bool,
    /// Whether this plugin starts enabled by default when neither explicitly enabled nor disabled in `config.toml`.
    /// Opt-in plugins (e.g. `http-gateway`) set `default_enabled = false`.
    #[serde(default = "default_true")]
    pub default_enabled: bool,
    /// Optional static declarative layout files registered automatically when `layout.provide` is granted.
    #[serde(default)]
    pub layouts: Vec<StaticLayoutDecl>,
    /// Optional composable surface modules registered automatically when `layout.provide` is granted.
    #[serde(default)]
    pub modules: Vec<StaticModuleDecl>,
    /// Optional full-screen transparent surface overlays registered automatically when `layout.provide` is granted.
    #[serde(default)]
    pub overlays: Vec<StaticOverlayDecl>,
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

        let trimmed_id = manifest.id.trim();
        if trimmed_id.is_empty()
            || trimmed_id.eq_ignore_ascii_case("builtin")
            || trimmed_id.eq_ignore_ascii_case("veil")
            || trimmed_id.contains(':')
            || trimmed_id.contains('/')
            || trimmed_id.contains('\\')
        {
            return Err(ManifestError::Invalid(format!(
                "plugin id `{}` is reserved or contains illegal characters",
                manifest.id
            )));
        }

        Ok(Self {
            manifest,
            dir: dir.to_path_buf(),
        })
    }

    pub fn has_permission(&self, perm: PluginPermission) -> bool {
        !perm.requires_user_grant() && self.manifest.permissions.contains(&perm)
    }

    /// True if the manifest declares `perm` in either `permissions` or `optional_permissions`.
    pub fn declares_permission(&self, perm: PluginPermission) -> bool {
        self.manifest.permissions.contains(&perm)
            || self.manifest.optional_permissions.contains(&perm)
    }

    /// Compute the effective permission set combining manifest declarations and explicit user grants.
    ///
    /// High-capability permissions (`perm.requires_user_grant() == true`, such as `panel.control`
    /// and `panel.manage`) are NEVER granted solely by `plugin.toml`: they activate only when BOTH
    /// declared by the plugin AND explicitly present in `user_grants`.
    pub fn effective_permissions(&self, user_grants: &[PluginPermission]) -> Vec<PluginPermission> {
        let mut effective = Vec::new();
        for &perm in &self.manifest.permissions {
            if !perm.requires_user_grant() && !effective.contains(&perm) {
                effective.push(perm);
            }
        }
        for &grant in user_grants {
            if self.declares_permission(grant) && !effective.contains(&grant) {
                effective.push(grant);
            }
        }
        effective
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

            let qualified_id = qualify_plugin_asset_id(&self.manifest.id, &decl.id)?;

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

            let qualified_id = qualify_plugin_asset_id(&self.manifest.id, &decl.id)?;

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

    /// Load all static declarative full-screen `OverlaySpec` definitions declared in `plugin.toml`.
    pub fn load_static_overlays(&self) -> Result<Vec<OverlayRegistration>, ManifestError> {
        let mut regs = Vec::new();
        for decl in &self.manifest.overlays {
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
            let spec: OverlaySpec = if ext == "json" {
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

            let qualified_id = qualify_plugin_asset_id(&self.manifest.id, &decl.id)?;
            validate_overlay_spec(&spec, &path)?;

            regs.push(OverlayRegistration {
                id: qualified_id,
                name: decl.name.clone(),
                description: decl.description.clone(),
                provider: self.manifest.id.clone(),
                surface: decl.surface,
                spec,
            });
        }
        Ok(regs)
    }
}

/// Enforce strict namespace ownership on static `[[layouts]]`, `[[modules]]`, and `[[overlays]]` IDs:
/// plugins may use bare local names (auto-prefixed `<plugin_id>:<name>`) or their own `<plugin_id>:*`
/// namespace, and can NEVER spoof `builtin:*`, `veil:*`, or another plugin's namespace.
pub fn qualify_plugin_asset_id(plugin_id: &str, raw_id: &str) -> Result<String, ManifestError> {
    let trimmed = raw_id.trim();
    if trimmed.is_empty() {
        return Err(ManifestError::Invalid(format!(
            "plugin `{plugin_id}` declared an empty layout/module/overlay id"
        )));
    }
    if let Some((prefix, rest)) = trimmed.split_once(':') {
        if prefix.eq_ignore_ascii_case("builtin") || prefix.eq_ignore_ascii_case("veil") {
            return Err(ManifestError::Invalid(format!(
                "plugin `{plugin_id}` cannot claim reserved namespace `{trimmed}`"
            )));
        }
        if prefix != plugin_id {
            return Err(ManifestError::Invalid(format!(
                "plugin `{plugin_id}` cannot spoof foreign namespace `{trimmed}` (must omit prefix or start with `{plugin_id}:`)"
            )));
        }
        if rest.trim().is_empty() {
            return Err(ManifestError::Invalid(format!(
                "plugin `{plugin_id}` asset id `{trimmed}` has an empty local name"
            )));
        }
        Ok(trimmed.to_string())
    } else {
        Ok(format!("{plugin_id}:{trimmed}"))
    }
}

pub const MAX_OVERLAY_SPRITE_DIM: u16 = 64;
pub const MAX_ACTOR_RULES: usize = 16;

fn validate_sprite_frame(
    label: &str,
    frame: Option<&veil_protocol::PixelFrame>,
    path: &Path,
) -> Result<(), ManifestError> {
    if let Some(f) = frame
        && (f.width == 0
            || f.height == 0
            || f.width > MAX_OVERLAY_SPRITE_DIM
            || f.height > MAX_OVERLAY_SPRITE_DIM
            || f.rows.len() > MAX_OVERLAY_SPRITE_DIM as usize)
    {
        return Err(ManifestError::ParseLayout {
            path: path.to_path_buf(),
            message: format!(
                "{label} dimensions ({}x{}, {} rows) must be within 1..={MAX_OVERLAY_SPRITE_DIM}",
                f.width,
                f.height,
                f.rows.len()
            ),
        });
    }
    Ok(())
}

fn validate_overlay_spec(spec: &OverlaySpec, path: &Path) -> Result<(), ManifestError> {
    match spec {
        OverlaySpec::PointerSprite {
            idle_frame,
            pressed_frame,
            trail_frame,
            ..
        } => {
            validate_sprite_frame("idle_frame", Some(idle_frame), path)?;
            validate_sprite_frame("pressed_frame", pressed_frame.as_ref(), path)?;
            validate_sprite_frame("trail_frame", trail_frame.as_ref(), path)?;
        }
        OverlaySpec::SpatialActor {
            idle_frame,
            move_frame,
            tap_frame,
            trail_frame,
            rules,
            ..
        } => {
            validate_sprite_frame("idle_frame", Some(idle_frame), path)?;
            validate_sprite_frame("move_frame", move_frame.as_ref(), path)?;
            validate_sprite_frame("tap_frame", tap_frame.as_ref(), path)?;
            validate_sprite_frame("trail_frame", trail_frame.as_ref(), path)?;
            if rules.len() > MAX_ACTOR_RULES {
                return Err(ManifestError::ParseLayout {
                    path: path.to_path_buf(),
                    message: format!(
                        "spatial_actor has {} rules (max {MAX_ACTOR_RULES})",
                        rules.len()
                    ),
                });
            }
        }
        OverlaySpec::AnchorHalo { .. } => {}
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_asset_ids_enforce_strict_namespace_ownership() {
        assert_eq!(
            qualify_plugin_asset_id("my-plugin", "cursor").unwrap(),
            "my-plugin:cursor"
        );
        assert_eq!(
            qualify_plugin_asset_id("my-plugin", "my-plugin:cursor").unwrap(),
            "my-plugin:cursor"
        );
        assert!(qualify_plugin_asset_id("my-plugin", "builtin:agents").is_err());
        assert!(qualify_plugin_asset_id("my-plugin", "veil:geometry").is_err());
        assert!(qualify_plugin_asset_id("evil-plugin", "cat-paw:cursor").is_err());
        assert!(qualify_plugin_asset_id("my-plugin", "").is_err());
        assert!(qualify_plugin_asset_id("my-plugin", "my-plugin:").is_err());
    }

    #[test]
    fn overlay_spec_rejects_oversized_sprite_frames() {
        let oversized = OverlaySpec::PointerSprite {
            idle_frame: veil_protocol::PixelFrame {
                width: 128,
                height: 128,
                bg: None,
                palette: Default::default(),
                rows: vec![],
            },
            pressed_frame: None,
            trail_frame: None,
            dynamic_namespace: None,
            dynamic_key: None,
            scale: 2.0,
            hotspot: [0.0, 0.0],
            trail_ttl_ms: 900,
            trail_spacing_px: 50.0,
            hover_card_glow: true,
            glow_color: None,
            click_ripple: true,
        };
        assert!(validate_overlay_spec(&oversized, Path::new("bad.toml")).is_err());
    }
}
