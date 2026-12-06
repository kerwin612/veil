//! Iced 0.14 GPU Control Center, custom design system, 3-surface layout engine,
//! system tray, and live config watcher.

pub mod daemon;
pub mod design;
pub mod manager;
pub mod overlay;
pub mod share;
pub mod tray;
pub mod view;
pub mod watcher;

pub use daemon::{DaemonRuntime, run_daemon};
