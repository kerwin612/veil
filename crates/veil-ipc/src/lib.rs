//! Local IPC (Named Pipe / Unix Socket) and loopback HTTP telemetry server for Veil.

pub mod dispatcher;
pub mod http;
pub mod transport;

pub use dispatcher::{dispatch_envelope, dispatch_request};
pub use http::serve_http;
pub use transport::{IpcError, endpoint_path, send_request, serve_ipc};
