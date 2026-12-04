//! Iced 0.14 GPU lock screen UI, system tray, global hotkeys, and live config watcher.

pub mod daemon;
pub mod tray;
pub mod view;
pub mod watcher;

pub use daemon::{DaemonRuntime, run_daemon};
