# `veil-sdk`

Official Rust SDK for building **Veil** microkernel plugins using Veil's unified public stdio JSON-RPC protocol (`veil-protocol`).

Official and third-party plugins run on the exact same protocol with identical capabilities and strict least-privilege enforcement (`plugin.toml`).

## Quick Example (Reactive Plugin + PixelCanvas + UI Actions)

```rust
use std::time::Duration;
use veil_sdk::{PluginEvent, VeilPluginClient};

fn main() {
    let client = VeilPluginClient::connect("my-plugin").expect("connect");

    loop {
        while let Some(ev) = client.try_recv_event() {
            match ev {
                PluginEvent::SnapshotChanged { .. } => {
                    if let Ok(snap) = client.get_snapshot(Duration::from_millis(400)) {
                        // React to any agent/widget/channel published by other plugins!
                        let running = snap.status.active_agents;
                        let _ = client.publish_channel(
                            "my-plugin",
                            "summary",
                            serde_json::json!(format!("{running} agents active")),
                            Some(30),
                        );
                    }
                }
                PluginEvent::UiAction { action, .. } => {
                    // Triggered when a user clicks an ActionButton or PixelCanvas in your layout!
                    let _ = client.publish_channel(
                        "my-plugin",
                        "last_click",
                        serde_json::json!(action),
                        Some(30),
                    );
                }
                PluginEvent::Shutdown => return,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}
```

> Writing a plugin in **Python, Node.js, or Go**? Speak the exact same line-delimited JSON-RPC over `stdin`/`stdout` defined in `veil-protocol`.
