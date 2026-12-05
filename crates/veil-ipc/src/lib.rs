//! Cross-platform OS-native local IPC server & client (Windows Named Pipe / Unix Domain Socket).
//!
//! External protocol bridges (such as HTTP/Webhook/MCP gateways) are implemented as
//! least-privilege plugins (e.g. `plugins/http-gateway/`).

pub mod dispatcher;
pub mod transport;

pub use dispatcher::{dispatch_envelope, dispatch_request};
pub use transport::{IpcError, endpoint_path, send_request, serve_ipc};
