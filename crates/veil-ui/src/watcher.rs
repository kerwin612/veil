//! Hot-reload file watcher for `config.toml` and `theme.toml`.

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::PathBuf;
use tracing::{debug, warn};
use veil_core::{HubEvent, StateHub};

/// Spawn a non-blocking filesystem watcher that emits `ConfigReloadRequested` on edits.
pub fn spawn_config_watcher(config_dir: PathBuf, hub: StateHub) {
    let _ = std::thread::Builder::new()
        .name("veil-config-watcher".into())
        .spawn(move || {
            let hub_cb = hub.clone();
            let mut watcher: RecommendedWatcher = match notify::recommended_watcher(
                move |res: Result<Event, notify::Error>| {
                    if let Ok(event) = res {
                        let is_toml = event
                            .paths
                            .iter()
                            .any(|p| p.extension().is_some_and(|e| e == "toml"));
                        if is_toml && (event.kind.is_modify() || event.kind.is_create()) {
                            debug!(?event.paths, "config/theme file changed, requesting hot reload");
                            hub_cb.emit(HubEvent::ConfigReloadRequested);
                        }
                    }
                },
            ) {
                Ok(w) => w,
                Err(err) => {
                    warn!(%err, "failed to start config hot-reload watcher");
                    return;
                }
            };

            if let Err(err) = watcher.watch(&config_dir, RecursiveMode::NonRecursive) {
                warn!(%err, dir = %config_dir.display(), "failed to watch config directory");
                return;
            }

            // Keep watcher alive for process lifetime.
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        });
}
