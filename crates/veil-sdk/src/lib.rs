//! Official Rust SDK for Veil microkernel plugins.
//!
//! Uses Veil's public, language-agnostic stdio JSON-RPC protocol (`veil-protocol`) with
//! zero internal kernel coupling — third-party and official plugins have 100% identical capabilities.
//!
//! # Capabilities
//! - Automatic `Hello` / `Welcome` handshake
//! - Thread-safe bidirectional JSON-RPC (`correlation_id` request/response matching)
//! - Non-blocking `PluginEvent` stream (`SnapshotChanged`, `LockRequested`, `UiAction`, `Shutdown`)
//! - Ergonomic Bus helpers (`publish_channel`, `publish_pixel_frame`, `upsert_agent`, `upsert_widget`, `push_log`, `get_snapshot`)
//! - Built-in [`PixelGrid`] sprite/canvas builder for GPU-accelerated [`PixelFrame`] animations

use chrono::Utc;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;
use veil_protocol::{
    AgentReport, ChannelEntry, DaemonStatus, DashboardSnapshot, HostToPluginMessage, IpcRequest,
    IpcResponse, LockMode, LogEntry, PROTOCOL_VERSION, PixelFrame, PluginPermission,
    PluginToHostMessage, WidgetItem,
};

/// Re-export core protocol types so plugin authors only need `veil-sdk`.
pub use veil_protocol;

/// Events pushed asynchronously from Veil's `PluginHost` to this plugin over stdin.
#[derive(Debug, Clone)]
pub enum PluginEvent {
    /// Initial handshake confirmation with granted permissions.
    Welcome {
        veil_version: String,
        protocol_version: u32,
        granted_permissions: Vec<PluginPermission>,
    },
    /// Bus state changed (requires `bus.subscribe` permission; debounced by host).
    SnapshotChanged { revision: u64 },
    /// Veil entered lock screen (requires `bus.subscribe` permission).
    LockRequested { mode: LockMode },
    /// User clicked an interactive `PixelCanvas` or `ActionButton` owned by this plugin.
    UiAction {
        action: String,
        payload: serde_json::Value,
    },
    /// Host requested graceful shutdown or stdin closed.
    Shutdown,
}

type PendingMap = Arc<Mutex<HashMap<String, mpsc::Sender<IpcResponse>>>>;

/// Bidirectional client handle communicating with Veil's `PluginHost` over stdio JSON-RPC.
pub struct VeilPluginClient {
    plugin_id: String,
    out: Arc<Mutex<Box<dyn Write + Send>>>,
    events_rx: Mutex<mpsc::Receiver<PluginEvent>>,
    pending: PendingMap,
    next_id: AtomicU64,
}

impl VeilPluginClient {
    /// Connect to Veil's `PluginHost` over standard input/output and send the `Hello` handshake.
    pub fn connect(default_plugin_id: impl Into<String>) -> io::Result<Self> {
        let plugin_id =
            std::env::var("VEIL_PLUGIN_ID").unwrap_or_else(|_| default_plugin_id.into());
        Self::from_stdio(plugin_id, Box::new(io::stdin()), Box::new(io::stdout()))
    }

    /// Connect over arbitrary `Read` / `Write` streams (useful for unit tests and embedded mocks).
    pub fn from_stdio(
        plugin_id: impl Into<String>,
        reader: Box<dyn io::Read + Send>,
        writer: Box<dyn Write + Send>,
    ) -> io::Result<Self> {
        let (events_tx, events_rx) = mpsc::channel();
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let pending_bg = Arc::clone(&pending);

        thread::Builder::new()
            .name("veil-sdk-reader".into())
            .spawn(move || {
                let mut buf_reader = BufReader::new(reader);
                let mut line = String::new();
                loop {
                    line.clear();
                    match buf_reader.read_line(&mut line) {
                        Ok(0) | Err(_) => {
                            let _ = events_tx.send(PluginEvent::Shutdown);
                            break;
                        }
                        Ok(_) => {
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            let Ok(msg) = serde_json::from_str::<HostToPluginMessage>(trimmed)
                            else {
                                continue;
                            };
                            match msg {
                                HostToPluginMessage::Welcome {
                                    veil_version,
                                    protocol_version,
                                    granted_permissions,
                                } => {
                                    let _ = events_tx.send(PluginEvent::Welcome {
                                        veil_version,
                                        protocol_version,
                                        granted_permissions,
                                    });
                                }
                                HostToPluginMessage::Response {
                                    correlation_id,
                                    response,
                                } => {
                                    if let Some(cid) = correlation_id
                                        && let Ok(mut map) = pending_bg.lock()
                                        && let Some(tx) = map.remove(&cid)
                                    {
                                        let _ = tx.send(*response);
                                    }
                                }
                                HostToPluginMessage::Event { event, payload } => match event
                                    .as_str()
                                {
                                    "snapshot_changed" => {
                                        let rev = payload
                                            .get("revision")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(0);
                                        let _ = events_tx
                                            .send(PluginEvent::SnapshotChanged { revision: rev });
                                    }
                                    "lock_requested" => {
                                        let mode = payload
                                            .get("mode")
                                            .and_then(|v| {
                                                serde_json::from_value::<LockMode>(v.clone()).ok()
                                            })
                                            .unwrap_or(LockMode::Ghost);
                                        let _ = events_tx.send(PluginEvent::LockRequested { mode });
                                    }
                                    "ui_action" => {
                                        let action = payload
                                            .get("action")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("")
                                            .to_string();
                                        let inner = payload
                                            .get("payload")
                                            .cloned()
                                            .unwrap_or(serde_json::Value::Null);
                                        let _ = events_tx.send(PluginEvent::UiAction {
                                            action,
                                            payload: inner,
                                        });
                                    }
                                    _ => {}
                                },
                                HostToPluginMessage::Shutdown => {
                                    let _ = events_tx.send(PluginEvent::Shutdown);
                                    break;
                                }
                            }
                        }
                    }
                }
            })?;

        let client = Self {
            plugin_id: plugin_id.into(),
            out: Arc::new(Mutex::new(writer)),
            events_rx: Mutex::new(events_rx),
            pending,
            next_id: AtomicU64::new(1),
        };
        client.write_message(&PluginToHostMessage::Hello {
            protocol_version: PROTOCOL_VERSION,
        })?;
        Ok(client)
    }

    /// Plugin ID assigned by Veil (`VEIL_PLUGIN_ID` or default).
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    /// Non-blocking pop of the next event pushed by Veil host.
    pub fn try_recv_event(&self) -> Option<PluginEvent> {
        self.events_rx.lock().ok()?.try_recv().ok()
    }

    /// Wait up to `timeout` for the next host event.
    pub fn recv_event_timeout(&self, timeout: Duration) -> Option<PluginEvent> {
        self.events_rx.lock().ok()?.recv_timeout(timeout).ok()
    }

    /// Send a fire-and-forget request (does not wait for host acknowledgment).
    pub fn notify(&self, request: IpcRequest) -> io::Result<()> {
        self.write_message(&PluginToHostMessage::Request {
            correlation_id: None,
            request: Box::new(request),
        })
    }

    /// Send a request and wait for the correlated [`IpcResponse`] up to `timeout`.
    pub fn call(&self, request: IpcRequest, timeout: Duration) -> Result<IpcResponse, String> {
        let cid = format!("req-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = mpsc::channel();
        {
            let mut map = self.pending.lock().map_err(|e| e.to_string())?;
            map.insert(cid.clone(), tx);
        }
        if let Err(err) = self.write_message(&PluginToHostMessage::Request {
            correlation_id: Some(cid.clone()),
            request: Box::new(request),
        }) {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&cid);
            }
            return Err(err.to_string());
        }
        match rx.recv_timeout(timeout) {
            Ok(resp) => Ok(resp),
            Err(_) => {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&cid);
                }
                Err("request timed out waiting for Veil host".into())
            }
        }
    }

    /// Fetch the current desensitized [`DashboardSnapshot`] from Veil's Bus.
    pub fn get_snapshot(&self, timeout: Duration) -> Result<DashboardSnapshot, String> {
        match self.call(IpcRequest::GetSnapshot, timeout)? {
            IpcResponse::Snapshot { snapshot } => Ok(snapshot),
            IpcResponse::Error { message, .. } => Err(message),
            other => Err(format!("unexpected response: {other:?}")),
        }
    }

    /// Fetch the current [`DaemonStatus`].
    pub fn get_status(&self, timeout: Duration) -> Result<DaemonStatus, String> {
        match self.call(IpcRequest::GetStatus, timeout)? {
            IpcResponse::Status { status } => Ok(status),
            IpcResponse::Error { message, .. } => Err(message),
            other => Err(format!("unexpected response: {other:?}")),
        }
    }

    /// Publish an arbitrary JSON value to `custom/<namespace>/<key>` (requires `bus.publish`).
    pub fn publish_channel(
        &self,
        namespace: impl Into<String>,
        key: impl Into<String>,
        value: serde_json::Value,
        ttl_secs: Option<u64>,
    ) -> io::Result<()> {
        self.notify(IpcRequest::PublishChannel {
            entry: ChannelEntry {
                namespace: namespace.into(),
                key: key.into(),
                value,
                ttl_secs,
                updated_at: Utc::now(),
                persist: false,
            },
        })
    }

    /// Publish a [`PixelFrame`] onto `custom/<namespace>/<key>` for GPU rendering via `PixelCanvas`.
    pub fn publish_pixel_frame(
        &self,
        namespace: impl Into<String>,
        key: impl Into<String>,
        frame: &PixelFrame,
        ttl_secs: Option<u64>,
    ) -> io::Result<()> {
        let value = serde_json::to_value(frame)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        self.publish_channel(namespace, key, value, ttl_secs)
    }

    /// Upsert an AI agent card into `std/agents` (requires `bus.publish`).
    pub fn upsert_agent(&self, agent: AgentReport) -> io::Result<()> {
        self.notify(IpcRequest::UpsertAgent { agent })
    }

    /// Remove an agent card from `std/agents` (requires `bus.publish`).
    pub fn remove_agent(&self, id: impl Into<String>) -> io::Result<()> {
        self.notify(IpcRequest::RemoveAgent { id: id.into() })
    }

    /// Actively wake the Screen Care blackout veil and/or OS display sleep (requires `display.wake`;
    /// rate-limited by Veil's kernel cooldown and never unlocks the session).
    pub fn wake_display(
        &self,
        duration_secs: Option<u64>,
        reason: Option<String>,
        timeout: Duration,
    ) -> Result<IpcResponse, String> {
        self.call(
            IpcRequest::WakeDisplay {
                duration_secs,
                reason,
            },
            timeout,
        )
    }

    /// Upsert a metric widget into `std/widgets` (requires `bus.publish`).
    pub fn upsert_widget(&self, widget: WidgetItem) -> io::Result<()> {
        self.notify(IpcRequest::UpsertWidget { widget })
    }

    /// Remove a widget from `std/widgets` (requires `bus.publish`).
    pub fn remove_widget(&self, id: impl Into<String>) -> io::Result<()> {
        self.notify(IpcRequest::RemoveWidget { id: id.into() })
    }

    /// Push a log entry onto `std/logs` (requires `bus.publish`).
    pub fn push_log(&self, entry: LogEntry) -> io::Result<()> {
        self.notify(IpcRequest::PushLog { entry })
    }

    fn write_message(&self, msg: &PluginToHostMessage) -> io::Result<()> {
        let line = serde_json::to_string(msg)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let mut out = self
            .out
            .lock()
            .map_err(|_| io::Error::other("stdout mutex poisoned"))?;
        writeln!(out, "{line}")?;
        out.flush()
    }
}

/// Lightweight 2D pixel-grid drawing buffer that compiles directly into a [`PixelFrame`].
#[derive(Debug, Clone)]
pub struct PixelGrid {
    width: usize,
    height: usize,
    cells: Vec<char>,
}

impl PixelGrid {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            cells: vec!['.'; width * height],
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Set a single pixel if `(x, y)` is inside bounds.
    pub fn set(&mut self, x: i32, y: i32, ch: char) {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
            self.cells[(y as usize) * self.width + (x as usize)] = ch;
        }
    }

    /// Fill an axis-aligned rectangle `[x, x + w) × [y, y + h)`.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, ch: char) {
        for dy in 0..h {
            for dx in 0..w {
                self.set(x + dx, y + dy, ch);
            }
        }
    }

    /// Draw a horizontal line segment.
    pub fn hline(&mut self, x: i32, y: i32, len: i32, ch: char) {
        for dx in 0..len {
            self.set(x + dx, y, ch);
        }
    }

    /// Blit a multi-line ASCII sprite onto `(x, y)` where `.` and space are transparent.
    pub fn draw_sprite(&mut self, x: i32, y: i32, sprite: &[&str], flip_x: bool) {
        for (row_idx, row) in sprite.iter().enumerate() {
            let chars: Vec<char> = row.chars().collect();
            let row_w = chars.len();
            for (col_idx, ch) in chars.into_iter().enumerate() {
                if ch == '.' || ch == ' ' {
                    continue;
                }
                let px = if flip_x {
                    x + (row_w.saturating_sub(1) - col_idx) as i32
                } else {
                    x + col_idx as i32
                };
                self.set(px, y + row_idx as i32, ch);
            }
        }
    }

    /// Convert this pixel grid into a serializable [`PixelFrame`].
    pub fn into_frame(
        self,
        bg: Option<impl Into<String>>,
        palette: BTreeMap<String, String>,
    ) -> PixelFrame {
        let mut rows = Vec::with_capacity(self.height);
        for y in 0..self.height {
            let start = y * self.width;
            let row: String = self.cells[start..start + self.width].iter().collect();
            rows.push(row);
        }
        PixelFrame {
            width: self.width as u16,
            height: self.height as u16,
            bg: bg.map(Into::into),
            palette,
            rows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_grid_blits_sprites_and_flips_cleanly() {
        let mut g = PixelGrid::new(6, 3);
        g.draw_sprite(1, 1, &["ab.", "..c"], false);
        let mut pal = BTreeMap::new();
        pal.insert("a".into(), "#FFFFFF".into());
        let frame = g.clone().into_frame(Some("#000000"), pal.clone());
        assert_eq!(frame.rows, vec!["......", ".ab...", "...c.."]);

        let mut g2 = PixelGrid::new(6, 3);
        g2.draw_sprite(1, 1, &["ab.", "..c"], true);
        let frame2 = g2.into_frame(None::<String>, pal);
        assert_eq!(frame2.rows, vec!["......", "..ba..", ".c...."]);
    }
}
