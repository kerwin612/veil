//! Dual-process bidirectional watchdog for Veil.
//!
//! Architecture:
//! - When locked, the main process spawns a tiny child (`veil --watchdog --parent-pid <pid>`)
//!   connected via an un-spoofable anonymous OS stdin/stdout pipe and a fresh random token.
//! - Normal unlock sends `DISARM <token>\n` so the watchdog exits cleanly.
//! - If the main process crashes or is killed (`TerminateProcess` / Task Manager), the OS kernel
//!   immediately closes the pipe write end (and signals the parent process handle). The watchdog
//!   wakes up in <1ms and triggers `PlatformBackend::trigger_system_hard_lock()`.
//! - Symmetrically, a monitor thread inside the main process watches the child handle: if the
//!   watchdog itself is killed while still armed, the main process immediately triggers hard lock.

use rand::RngCore;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use thiserror::Error;
use tracing::{error, info, warn};
use veil_platform::PlatformBackend;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Error)]
pub enum WatchdogError {
    #[error("failed to resolve current executable: {0}")]
    CurrentExe(std::io::Error),
    #[error("failed to spawn watchdog child: {0}")]
    Spawn(std::io::Error),
    #[error("watchdog handshake failed: {0}")]
    Handshake(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Active armed watchdog handle owned by the main locked process.
pub struct ArmedWatchdog {
    token: String,
    stdin: Option<ChildStdin>,
    disarmed: Arc<AtomicBool>,
    monitor_thread: Option<JoinHandle<()>>,
}

impl ArmedWatchdog {
    /// Spawn and arm the watchdog child using the current binary (`--watchdog`).
    pub fn arm(
        backend: Arc<dyn PlatformBackend>,
        dry_run_marker: Option<&Path>,
    ) -> Result<Self, WatchdogError> {
        let exe = std::env::current_exe().map_err(WatchdogError::CurrentExe)?;
        Self::arm_with_exe(&exe, backend, dry_run_marker)
    }

    /// Spawn and arm the watchdog using an explicit executable path (also used by tests).
    pub fn arm_with_exe(
        exe: &Path,
        backend: Arc<dyn PlatformBackend>,
        dry_run_marker: Option<&Path>,
    ) -> Result<Self, WatchdogError> {
        let token = generate_token();
        let pid = std::process::id();

        let mut cmd = Command::new(exe);
        cmd.arg("--watchdog")
            .arg("--parent-pid")
            .arg(pid.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        if let Some(marker) = dry_run_marker {
            cmd.arg("--dry-run-marker").arg(marker);
        }

        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child: Child = cmd.spawn().map_err(WatchdogError::Spawn)?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| WatchdogError::Handshake("missing child stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| WatchdogError::Handshake("missing child stdout".into()))?;

        writeln!(stdin, "ARM {token}")?;
        stdin.flush()?;

        let mut reader = BufReader::new(stdout);
        let mut ack = String::new();
        reader.read_line(&mut ack)?;
        if ack.trim() != "ARMED" {
            let _ = child.kill();
            return Err(WatchdogError::Handshake(format!(
                "unexpected ack: {:?}",
                ack.trim()
            )));
        }

        let disarmed = Arc::new(AtomicBool::new(false));
        let disarmed_clone = Arc::clone(&disarmed);
        let marker_clone = dry_run_marker.map(Path::to_path_buf);

        // Symmetric watch: if someone kills the watchdog first while locked, main hard-locks too!
        let monitor_thread = thread::Builder::new()
            .name("veil-watchdog-monitor".into())
            .spawn(move || {
                let status = child.wait();
                if !disarmed_clone.load(Ordering::SeqCst) {
                    warn!(
                        ?status,
                        "watchdog terminated unexpectedly while locked — triggering hard lock!"
                    );
                    trigger_fallback(backend.as_ref(), marker_clone.as_deref());
                }
            })
            .map_err(WatchdogError::Io)?;

        info!("dual-process watchdog armed");
        Ok(Self {
            token,
            stdin: Some(stdin),
            disarmed,
            monitor_thread: Some(monitor_thread),
        })
    }

    /// Authorize a clean unlock and disarm the watchdog.
    pub fn disarm(mut self) {
        self.disarm_inner();
    }

    fn disarm_inner(&mut self) {
        if self.disarmed.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(mut stdin) = self.stdin.take() {
            let _ = writeln!(stdin, "DISARM {}", self.token);
            let _ = stdin.flush();
            drop(stdin);
        }
        if let Some(handle) = self.monitor_thread.take() {
            let _ = handle.join();
        }
        info!("dual-process watchdog disarmed cleanly");
    }
}

impl Drop for ArmedWatchdog {
    fn drop(&mut self) {
        // Dropping without explicit `disarm()` intentionally leaves the pipe closed without
        // sending DISARM? No — in normal Rust unwinds after unlock we want callers to call
        // `disarm()`. On crash/TerminateProcess, Drop never runs so watchdog triggers immediately.
        // If Drop DOES run without disarm(), we also disarm only if already marked disarmed.
        if !self.disarmed.load(Ordering::SeqCst) {
            // Closing stdin without DISARM triggers the watchdog fallback intentionally!
            drop(self.stdin.take());
        }
    }
}

/// Entrypoint executed inside the `--watchdog` child process.
pub fn run_watchdog_process(
    parent_pid: u32,
    dry_run_marker: Option<PathBuf>,
    backend: Arc<dyn PlatformBackend>,
) -> i32 {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut reader = BufReader::new(stdin.lock());

    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return 1;
    }

    let Some(token) = line.trim().strip_prefix("ARM ").map(str::to_owned) else {
        let _ = writeln!(stdout, "ERR expected ARM");
        let _ = stdout.flush();
        return 2;
    };

    if writeln!(stdout, "ARMED").is_err() || stdout.flush().is_err() {
        return 3;
    }

    let disarmed = Arc::new(AtomicBool::new(false));

    // Also watch parent PID directly at OS kernel level on Windows as a belt-and-suspenders check.
    #[cfg(target_os = "windows")]
    {
        let disarmed_pid = Arc::clone(&disarmed);
        let backend_pid = Arc::clone(&backend);
        let marker_pid = dry_run_marker.clone();
        let _ = thread::Builder::new()
            .name("veil-parent-wait".into())
            .spawn(move || {
                wait_for_windows_pid(parent_pid);
                if !disarmed_pid.load(Ordering::SeqCst) {
                    trigger_fallback(backend_pid.as_ref(), marker_pid.as_deref());
                    std::process::exit(0);
                }
            });
    }
    #[cfg(not(target_os = "windows"))]
    let _ = parent_pid;

    // Wait for either `DISARM <token>` or EOF (parent died / killed).
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => {
                // Pipe broken -> parent died without disarming!
                if !disarmed.load(Ordering::SeqCst) {
                    trigger_fallback(backend.as_ref(), dry_run_marker.as_deref());
                }
                return 0;
            }
            Ok(_) => {
                if let Some(provided) = line.trim().strip_prefix("DISARM ") {
                    if provided == token {
                        disarmed.store(true, Ordering::SeqCst);
                        let _ = writeln!(stdout, "DISARMED");
                        let _ = stdout.flush();
                        return 0;
                    }
                }
            }
            Err(_) => {
                if !disarmed.load(Ordering::SeqCst) {
                    trigger_fallback(backend.as_ref(), dry_run_marker.as_deref());
                }
                return 0;
            }
        }
    }
}

fn trigger_fallback(backend: &dyn PlatformBackend, dry_run_marker: Option<&Path>) {
    if let Some(marker) = dry_run_marker {
        let _ = fs::write(marker, "HARD_LOCK_TRIGGERED");
        return;
    }
    if let Err(err) = backend.trigger_system_hard_lock() {
        error!(%err, "watchdog failed to trigger OS hard lock");
    }
}

fn generate_token() -> String {
    let mut bytes = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut bytes);
    let mut out = String::with_capacity(48);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[cfg(target_os = "windows")]
fn wait_for_windows_pid(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{INFINITE, OpenProcess, WaitForSingleObject};

    const SYNCHRONIZE: u32 = 0x0010_0000;

    unsafe {
        let handle = OpenProcess(SYNCHRONIZE, 0, pid);
        if !handle.is_null() {
            WaitForSingleObject(handle, INFINITE);
            CloseHandle(handle);
        }
    }
}
