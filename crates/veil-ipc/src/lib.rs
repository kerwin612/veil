//! Cross-platform OS-native local IPC server & client (Windows Named Pipe / Unix Domain Socket).
//!
//! External protocol bridges (such as HTTP/Webhook/MCP gateways) are implemented as
//! least-privilege plugins (e.g. `plugins/http-gateway/`).

pub mod dispatcher;
pub mod inbox;
pub mod transport;

pub use dispatcher::{dispatch_envelope, dispatch_request};
pub use inbox::{
    DaemonRuntimeMarker, HEARTBEAT_INTERVAL, INBOX_DIR_NAME, InboxBatch, RUNTIME_MARKER_FILE,
    drain_inbox_once, is_allowed_inbox_request, remove_runtime_marker, serve_inbox,
    write_runtime_marker,
};
pub use transport::{IpcError, endpoint_path, send_request, serve_ipc};
