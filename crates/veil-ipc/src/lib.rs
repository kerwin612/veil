//! Cross-platform OS-native local IPC server & client (Windows Named Pipe / Unix Domain Socket).
//!
//! Veil's microkernel binds **zero TCP ports**: external HTTP/Webhook/MCP gateways are
//! implemented as least-privilege user-space plugins (e.g. `plugins/http-gateway/`).

pub mod dispatcher;
pub mod transport;

pub use dispatcher::{dispatch_envelope, dispatch_request};
pub use transport::{IpcError, endpoint_path, send_request, serve_ipc};
