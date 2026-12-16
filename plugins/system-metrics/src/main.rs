//! Official Veil Plugin: `system-metrics`
//!
//! Decoupled hardware telemetry plugin (`permissions = ["bus.publish"]`) publishing:
//! - Host CPU usage (`sys-cpu`)
//! - Host Memory usage (`sys-mem`)
//! - Per-drive Disk capacity & free space (`sys-disk-*`)
//!   plus structured entries on `custom/system-metrics` for custom Layout plugins.

use chrono::Utc;
use std::collections::{HashSet, VecDeque};
use std::io::{self, BufRead, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use sysinfo::{Disks, System};
use veil_protocol::{
    ChannelEntry, HostToPluginMessage, IpcRequest, PROTOCOL_VERSION, PluginToHostMessage,
    WidgetItem, WidgetTone,
};

fn main() {
    let interval_secs = parse_interval_arg().unwrap_or(4).max(1);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_reader = Arc::clone(&stop);

    std::thread::spawn(move || {
        let stdin = io::stdin();
        let mut reader = stdin.lock();
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => {
                    stop_reader.store(true, Ordering::SeqCst);
                    break;
                }
                Ok(_) => {
                    if let Ok(HostToPluginMessage::Shutdown) =
                        serde_json::from_str::<HostToPluginMessage>(line.trim())
                    {
                        stop_reader.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        }
    });

    let _ = emit(&PluginToHostMessage::Hello {
        protocol_version: PROTOCOL_VERSION,
    });

    let mut sys = System::new();
    let mut disks = Disks::new_with_refreshed_list();
    let mut cpu_history: VecDeque<f64> = VecDeque::with_capacity(24);
    let mut mem_history: VecDeque<f64> = VecDeque::with_capacity(24);

    // Prime CPU usage baseline.
    sys.refresh_cpu_usage();
    std::thread::sleep(Duration::from_millis(200));

    // Disk capacity changes slowly; throttle full OS volume enumeration to once every 30s to
    // minimize repeated storage / encryption / EDR minifilter I/O on Windows hosts.
    let disk_refresh_interval = Duration::from_secs(30.max(interval_secs));
    let mut last_disk_refresh: Option<Instant> = None;

    while !stop.load(Ordering::SeqCst) {
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let refresh_disks = last_disk_refresh.is_none_or(|t| t.elapsed() >= disk_refresh_interval);
        if refresh_disks {
            disks.refresh(true);
            last_disk_refresh = Some(Instant::now());
        }

        let ttl = interval_secs * 4;
        let disk_ttl = disk_refresh_interval.as_secs() * 4;

        // 1. CPU Widget
        let cpu_pct = sys.global_cpu_usage();
        let cpu_tone = if cpu_pct >= 90.0 {
            WidgetTone::Danger
        } else if cpu_pct >= 75.0 {
            WidgetTone::Warn
        } else {
            WidgetTone::Info
        };
        let _ = send_request(IpcRequest::UpsertWidget {
            widget: WidgetItem {
                id: "sys-cpu".into(),
                label: "HOST CPU".into(),
                value: format!("{cpu_pct:.0}%"),
                subtext: Some(format!("{} logical cores", sys.cpus().len())),
                progress: Some(cpu_pct),
                tone: cpu_tone,
                priority: 50,
                ttl_secs: Some(ttl),
                updated_at: Utc::now(),
            },
        });

        // 2. Memory Widget
        let used_gb = bytes_to_gb(sys.used_memory());
        let total_gb = bytes_to_gb(sys.total_memory()).max(0.1);
        let mem_pct = ((used_gb / total_gb) * 100.0) as f32;
        let free_mem_gb = (total_gb - used_gb).max(0.0);
        let mem_tone = if mem_pct >= 90.0 {
            WidgetTone::Danger
        } else if mem_pct >= 75.0 {
            WidgetTone::Warn
        } else {
            WidgetTone::Success
        };
        let _ = send_request(IpcRequest::UpsertWidget {
            widget: WidgetItem {
                id: "sys-mem".into(),
                label: "HOST MEMORY".into(),
                value: format!("{used_gb:.1} / {total_gb:.0} GB"),
                subtext: Some(format!("{free_mem_gb:.1} GB available")),
                progress: Some(mem_pct),
                tone: mem_tone,
                priority: 45,
                ttl_secs: Some(ttl),
                updated_at: Utc::now(),
            },
        });

        // 3. Per-Volume Disk Space Widgets (skip tiny/virtual mounts < 1 GB and deduplicate)
        let mut seen_mounts = HashSet::new();
        let mut disk_summaries = Vec::new();
        let mut disk_priority = 40i32;

        for disk in disks.list() {
            let total = disk.total_space();
            if total < 1024 * 1024 * 1024 {
                continue;
            }
            let mount = disk.mount_point().to_string_lossy().to_string();
            if !seen_mounts.insert(mount.clone()) {
                continue;
            }
            let avail = disk.available_space();
            let used = total.saturating_sub(avail);
            let used_gb = bytes_to_gb(used);
            let total_gb = bytes_to_gb(total).max(0.1);
            let free_gb = bytes_to_gb(avail);
            let pct = ((used_gb / total_gb) * 100.0) as f32;

            let tone = if pct >= 92.0 {
                WidgetTone::Danger
            } else if pct >= 80.0 {
                WidgetTone::Warn
            } else {
                WidgetTone::Success
            };

            let short_id = mount
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase();
            let widget_id = format!(
                "sys-disk-{}",
                if short_id.is_empty() {
                    "root"
                } else {
                    &short_id
                }
            );

            let _ = send_request(IpcRequest::UpsertWidget {
                widget: WidgetItem {
                    id: widget_id,
                    label: format!("DISK {mount}"),
                    value: format!("{free_gb:.0} GB free"),
                    subtext: Some(format!("{used_gb:.0} / {total_gb:.0} GB ({pct:.0}% used)")),
                    progress: Some(pct),
                    tone,
                    priority: disk_priority,
                    ttl_secs: Some(disk_ttl),
                    updated_at: Utc::now(),
                },
            });

            disk_summaries.push(format!("{mount} {free_gb:.0}G free"));
            disk_priority -= 1;
            if disk_summaries.len() >= 4 {
                break;
            }
        }

        // 4. Structured custom channel (`custom/system-metrics`)
        let cpu_sample = ((cpu_pct as f64) * 10.0).round() / 10.0;
        let mem_sample = ((mem_pct as f64) * 10.0).round() / 10.0;
        if cpu_history.is_empty() {
            cpu_history.push_back(cpu_sample);
        }
        if cpu_history.len() >= 24 {
            cpu_history.pop_front();
        }
        cpu_history.push_back(cpu_sample);
        if mem_history.is_empty() {
            mem_history.push_back(mem_sample);
        }
        if mem_history.len() >= 24 {
            mem_history.pop_front();
        }
        mem_history.push_back(mem_sample);

        publish_channel("host_cpu", serde_json::json!(format!("{cpu_pct:.0}%")), ttl);
        publish_channel(
            "host_memory",
            serde_json::json!(format!("{used_gb:.1} / {total_gb:.0} GB")),
            ttl,
        );
        publish_channel(
            "cpu_history",
            serde_json::json!({
                "values": cpu_history.iter().copied().collect::<Vec<f64>>(),
                "label": "CPU LOAD WAVEFORM",
                "unit": "%"
            }),
            ttl,
        );
        publish_channel(
            "mem_history",
            serde_json::json!({
                "values": mem_history.iter().copied().collect::<Vec<f64>>(),
                "label": "MEMORY PRESSURE",
                "unit": "%"
            }),
            ttl,
        );
        if !disk_summaries.is_empty() {
            publish_channel(
                "disks_summary",
                serde_json::json!(disk_summaries.join(" · ")),
                ttl,
            );
        }

        for _ in 0..(interval_secs * 5) {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

fn bytes_to_gb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0 * 1024.0)
}

fn publish_channel(key: &str, value: serde_json::Value, ttl_secs: u64) {
    let _ = send_request(IpcRequest::PublishChannel {
        entry: ChannelEntry {
            namespace: "system-metrics".into(),
            key: key.into(),
            value,
            ttl_secs: Some(ttl_secs),
            updated_at: Utc::now(),
            persist: false,
        },
    });
}

fn send_request(request: IpcRequest) -> io::Result<()> {
    emit(&PluginToHostMessage::Request {
        correlation_id: None,
        request: Box::new(request),
    })
}

fn emit(msg: &PluginToHostMessage) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    let line =
        serde_json::to_string(msg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    writeln!(stdout, "{line}")?;
    stdout.flush()
}

fn parse_interval_arg() -> Option<u64> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--interval-secs" {
            return args.next().and_then(|v| v.parse().ok());
        }
    }
    None
}
