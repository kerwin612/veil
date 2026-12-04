//! Official Veil Template Plugin: `agent-radar`
//!
//! Notice: This crate depends ONLY on `veil-protocol` (public wire contract) and zero
//! internal Veil crates (`veil-core`, `veil-ui`, `veil-platform`). It communicates strictly
//! over stdio JSON-RPC as a standard least-privilege plugin (`permissions = ["bus.publish"]`).

use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use sysinfo::{ProcessesToUpdate, System};
use veil_protocol::{
    AgentReport, AgentStatus, ChannelEntry, HostToPluginMessage, IpcRequest, PROTOCOL_VERSION,
    PluginToHostMessage, WidgetItem, WidgetTone,
};

struct AgentSignature {
    key: &'static str,
    title: &'static str,
    source: &'static str,
    tags: &'static [&'static str],
    process_names: &'static [&'static str],
    cmd_keywords: &'static [&'static str],
}

const SIGNATURES: &[AgentSignature] = &[
    AgentSignature {
        key: "claude-code",
        title: "Claude Code",
        source: "agent-radar",
        tags: &["cli", "coding-agent"],
        process_names: &["claude", "claude.exe"],
        cmd_keywords: &["@anthropic-ai/claude-code", "claude-code"],
    },
    AgentSignature {
        key: "opencode",
        title: "OpenCode",
        source: "agent-radar",
        tags: &["cli", "coding-agent"],
        process_names: &["opencode", "opencode.exe"],
        cmd_keywords: &["opencode"],
    },
    AgentSignature {
        key: "codex",
        title: "Codex CLI",
        source: "agent-radar",
        tags: &["cli", "coding-agent"],
        process_names: &["codex", "codex.exe"],
        cmd_keywords: &["@openai/codex"],
    },
    AgentSignature {
        key: "gemini-cli",
        title: "Gemini CLI",
        source: "agent-radar",
        tags: &["cli", "coding-agent"],
        process_names: &["gemini", "gemini.exe"],
        cmd_keywords: &["@google/gemini-cli", "gemini-cli"],
    },
    AgentSignature {
        key: "antigravity",
        title: "Antigravity Agent",
        source: "agent-radar",
        tags: &["ide", "agent"],
        process_names: &["antigravity", "antigravity.exe"],
        cmd_keywords: &["antigravity"],
    },
    AgentSignature {
        key: "cursor",
        title: "Cursor IDE",
        source: "agent-radar",
        tags: &["ide", "coding-agent"],
        process_names: &["cursor", "cursor.exe"],
        cmd_keywords: &[],
    },
    AgentSignature {
        key: "cua-worker",
        title: "Computer-Use Worker",
        source: "agent-radar",
        tags: &["computer-use", "gui"],
        process_names: &[],
        cmd_keywords: &[
            "computer_use",
            "computer-use",
            "browser_use",
            "browser-use",
            "pyautogui",
            "playwright",
        ],
    },
    AgentSignature {
        key: "local-llm",
        title: "Local LLM Server",
        source: "agent-radar",
        tags: &["llm", "inference"],
        process_names: &[
            "ollama",
            "ollama.exe",
            "ollama_llama_server",
            "ollama_llama_server.exe",
            "llama-server",
            "llama-server.exe",
        ],
        cmd_keywords: &["vllm.entrypoints", "llama_cpp.server"],
    },
];

fn main() {
    let interval_secs = parse_interval_arg().unwrap_or(4).max(1);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_reader = Arc::clone(&stop);

    // Background stdin reader: exits cleanly on EOF or HostToPluginMessage::Shutdown.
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

    // Send standard Veil plugin Hello handshake.
    let _ = emit(&PluginToHostMessage::Hello {
        protocol_version: PROTOCOL_VERSION,
    });

    let mut sys = System::new_all();
    let mut prev_agent_ids: HashSet<String> = HashSet::new();

    while !stop.load(Ordering::SeqCst) {
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        sys.refresh_processes(ProcessesToUpdate::All, true);

        let discovered = scan_processes(&sys);
        let ollama_models = probe_ollama_models();

        let mut current_ids = HashSet::new();
        for (id, report) in discovered {
            current_ids.insert(id);
            let _ = send_request(IpcRequest::UpsertAgent { agent: report });
        }

        // Clean up agents that have exited since the previous scan.
        for stale_id in prev_agent_ids.difference(&current_ids) {
            let _ = send_request(IpcRequest::RemoveAgent {
                id: stale_id.clone(),
            });
        }
        prev_agent_ids = current_ids;

        // Publish host CPU / RAM telemetry to `std/widgets`.
        let cpu_pct = sys.global_cpu_usage();
        let used_gb = sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
        let total_gb = (sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0)).max(0.1);
        let mem_pct = ((used_gb / total_gb) * 100.0) as f32;

        let _ = send_request(IpcRequest::UpsertWidget {
            widget: WidgetItem {
                id: "radar-cpu".into(),
                label: "HOST CPU".into(),
                value: format!("{cpu_pct:.0}%"),
                subtext: Some(format!("{} detected agent(s)", prev_agent_ids.len())),
                progress: Some(cpu_pct),
                tone: if cpu_pct > 85.0 {
                    WidgetTone::Warn
                } else {
                    WidgetTone::Info
                },
                priority: 50,
                ttl_secs: Some(interval_secs * 4),
                updated_at: Utc::now(),
            },
        });

        let _ = send_request(IpcRequest::UpsertWidget {
            widget: WidgetItem {
                id: "radar-mem".into(),
                label: "HOST MEMORY".into(),
                value: format!("{used_gb:.1} / {total_gb:.0} GB"),
                subtext: if ollama_models.is_empty() {
                    None
                } else {
                    Some(format!("Ollama: {}", ollama_models.join(", ")))
                },
                progress: Some(mem_pct),
                tone: if mem_pct > 90.0 {
                    WidgetTone::Danger
                } else if mem_pct > 75.0 {
                    WidgetTone::Warn
                } else {
                    WidgetTone::Success
                },
                priority: 45,
                ttl_secs: Some(interval_secs * 4),
                updated_at: Utc::now(),
            },
        });

        // Also publish structured custom channel entries (`custom/agent-radar/*`)
        // so custom Layout plugins can bind directly via `{{channel.agent-radar.*}}` or `SlotChannelView`.
        publish_channel(
            "detected_agents",
            serde_json::json!(prev_agent_ids.len()),
            interval_secs * 4,
        );
        publish_channel(
            "host_cpu",
            serde_json::json!(format!("{cpu_pct:.0}%")),
            interval_secs * 4,
        );
        publish_channel(
            "host_memory",
            serde_json::json!(format!("{used_gb:.1} / {total_gb:.0} GB")),
            interval_secs * 4,
        );
        if !ollama_models.is_empty() {
            publish_channel(
                "ollama_models",
                serde_json::json!(ollama_models.join(", ")),
                interval_secs * 4,
            );
        }

        // Sleep in short slices so shutdown exits promptly.
        for _ in 0..(interval_secs * 5) {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

fn scan_processes(sys: &System) -> HashMap<String, AgentReport> {
    let mut grouped: HashMap<&'static str, (&'static AgentSignature, usize, u64, f32)> =
        HashMap::new();
    let self_pid = std::process::id();

    for (pid, proc_) in sys.processes() {
        if pid.as_u32() == self_pid {
            continue;
        }
        let name = proc_.name().to_string_lossy().to_ascii_lowercase();
        let cmd_joined = proc_
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(" ");

        for sig in SIGNATURES {
            let name_match = sig.process_names.iter().any(|&p| name == p);
            let cmd_match = !sig.cmd_keywords.is_empty()
                && sig.cmd_keywords.iter().any(|&kw| cmd_joined.contains(kw));
            if name_match || cmd_match {
                let entry = grouped.entry(sig.key).or_insert((sig, 0, 0, 0.0));
                entry.1 += 1;
                entry.2 += proc_.memory();
                entry.3 += proc_.cpu_usage();
                break;
            }
        }
    }

    let mut out = HashMap::new();
    for (key, (sig, count, mem_bytes, cpu_pct)) in grouped {
        let id = format!("radar:{key}");
        let mem_mb = mem_bytes as f64 / (1024.0 * 1024.0);
        let step = format!(
            "{count} process(es) active · RAM {mem_mb:.0} MB · CPU {cpu_pct:.1}% (auto-discovered)"
        );
        out.insert(
            id.clone(),
            AgentReport {
                id,
                title: sig.title.into(),
                source: Some(sig.source.into()),
                status: AgentStatus::Running,
                progress: None,
                step: Some(step),
                tags: sig.tags.iter().map(|s| (*s).to_string()).collect(),
                ttl_secs: Some(30),
                pinned: false,
                started_at: Utc::now(),
                updated_at: Utc::now(),
            },
        );
    }
    out
}

/// Best-effort probe of local Ollama (`127.0.0.1:11434/api/ps`) with a tight 150ms timeout.
fn probe_ollama_models() -> Vec<String> {
    let addr: SocketAddr = "127.0.0.1:11434".parse().expect("valid loopback");
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(120)) else {
        return Vec::new();
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(150)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(150)));
    let req = "GET /api/ps HTTP/1.1\r\nHost: 127.0.0.1:11434\r\nConnection: close\r\n\r\n";
    if stream.write_all(req.as_bytes()).is_err() {
        return Vec::new();
    }
    let mut raw = String::new();
    let _ = io::Read::read_to_string(&mut stream, &mut raw);
    let Some((_, body)) = raw.split_once("\r\n\r\n") else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    json.get("models")
        .and_then(|m| m.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("name")
                        .and_then(|n| n.as_str())
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn publish_channel(key: &str, value: serde_json::Value, ttl_secs: u64) {
    let _ = send_request(IpcRequest::PublishChannel {
        entry: ChannelEntry {
            namespace: "agent-radar".into(),
            key: key.into(),
            value,
            ttl_secs: Some(ttl_secs),
            updated_at: Utc::now(),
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
