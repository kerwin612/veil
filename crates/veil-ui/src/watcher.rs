//! Debounced hot-reload file watcher for `config.toml` and `theme.toml`.

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;
use tracing::{debug, warn};
use veil_core::{HubEvent, StateHub};

const WATCHER_DEBOUNCE: Duration = Duration::from_millis(250);

/// Spawn a non-blocking, debounced filesystem watcher that coalesces rapid OS save bursts
/// (e.g. Windows `ReadDirectoryChangesW` multi-modify events) into a single
/// `ConfigReloadRequested` event.
pub fn spawn_config_watcher(config_dir: PathBuf, hub: StateHub) {
    let (sig_tx, sig_rx) = mpsc::channel::<()>();

    // Trailing-edge debouncer thread: waits for 250ms of quiet after a burst of `.toml`
    // writes before emitting one `ConfigReloadRequested`.
    let hub_debounce = hub.clone();
    let _ = std::thread::Builder::new()
        .name("veil-config-debounce".into())
        .spawn(move || {
            while sig_rx.recv().is_ok() {
                while sig_rx.recv_timeout(WATCHER_DEBOUNCE).is_ok() {}
                debug!("debounced config/theme change settled, requesting hot reload");
                hub_debounce.emit(HubEvent::ConfigReloadRequested);
            }
        });

    let _ = std::thread::Builder::new()
        .name("veil-config-watcher".into())
        .spawn(move || {
            let mut watcher: RecommendedWatcher =
                match notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
                    if let Ok(event) = res {
                        let is_toml = event
                            .paths
                            .iter()
                            .any(|p| p.extension().is_some_and(|e| e == "toml"));
                        if is_toml && (event.kind.is_modify() || event.kind.is_create()) {
                            let _ = sig_tx.send(());
                        }
                    }
                }) {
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
                std::thread::sleep(Duration::from_secs(60));
            }
        });
}
