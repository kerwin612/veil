//! Unified capability-based microkernel Plugin Host for Veil.

pub mod host;
pub mod manifest;
pub mod permissions;

pub use host::PluginHost;
pub use manifest::{
    DiscoveredPlugin, ManifestError, PluginManifest, StaticLayoutDecl, discover_plugins,
};
pub use permissions::authorize_plugin_request;
