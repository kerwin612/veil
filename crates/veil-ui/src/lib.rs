//! Iced 0.14 GPU Control Center, 3-surface layout engine, system tray, and live config watcher.

pub mod daemon;
pub mod manager;
pub mod tray;
pub mod view;
pub mod watcher;

pub use daemon::{DaemonRuntime, run_daemon};
