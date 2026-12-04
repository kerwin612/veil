//! Official Veil Plugin: `agent-radar` (built on `veil-sdk`)
//!
//! Single-responsibility passive radar for local AI coding agents & Ollama models.
//! Uses Veil's unified Bus (`get_snapshot`) to automatically yield whenever an official
//! Agent-side push integration (e.g. `claude-code`, `gemini-cli`, `cursor`, `opencode`,
//! `codex-cli`) is already reporting richer session telemetry — zero duplicate cards!

use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;
use sysinfo::{ProcessesToUpdate, System};
use veil_sdk::veil_protocol::{AgentReport, AgentStatus, WidgetItem, WidgetTone};
use veil_sdk::{PluginEvent, VeilPluginClient};

struct AgentSignature {
    key: &'static str,
    title: &'static str,
    source: &'static str,
    /// Active push-integration `source` names that supersede this passive PID signature.
    push_sources: &'static [&'static str],
    tags: &'static [&'static str],
    process_names: &'static [&'static str],
    cmd_keywords: &'static [&'static str],
}

const SIGNATURES: &[AgentSignature] = &[
    AgentSignature {
        key: "claude-code",
        title: "Claude Code",
        source: "agent-radar",
        push_sources: &["claude-code"],
        tags: &["cli", "coding-agent"],
        process_names: &["claude", "claude.exe"],
        cmd_keywords: &["@anthropic-ai/claude-code", "claude-code"],
    },
    AgentSignature {
        key: "opencode",
        title: "OpenCode",
        source: "agent-radar",
        push_sources: &["opencode"],
        tags: &["cli", "coding-agent"],
        process_names: &["opencode", "opencode.exe"],
        cmd_keywords: &["opencode"],
    },
    AgentSignature {
        key: "codex",
        title: "Codex CLI",
        source: "agent-radar",
        push_sources: &["codex-cli", "codex"],
        tags: &["cli", "coding-agent"],
        process_names: &["codex", "codex.exe"],
        cmd_keywords: &["@openai/codex"],
    },
    AgentSignature {
        key: "gemini-cli",
        title: "Gemini CLI",
        source: "agent-radar",
        push_sources: &["gemini-cli"],
        tags: &["cli", "coding-agent"],
        process_names: &["gemini", "gemini.exe"],
        cmd_keywords: &["@google/gemini-cli", "gemini-cli"],
    },
    AgentSignature {
        key: "antigravity",
        title: "Antigravity Agent",
        source: "agent-radar",
        push_sources: &["antigravity"],
        tags: &["ide", "agent"],
        process_names: &["antigravity", "antigravity.exe"],
        cmd_keywords: &["antigravity"],
    },
    AgentSignature {
        key: "cursor",
        title: "Cursor IDE",
        source: "agent-radar",
        push_sources: &["cursor"],
        tags: &["ide", "coding-agent"],
        process_names: &["cursor", "cursor.exe"],
        cmd_keywords: &[],
    },
    AgentSignature {
        key: "cua-worker",
        title: "Computer-Use Worker",
        source: "agent-radar",
        push_sources: &["computer-use"],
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
        push_sources: &[],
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
    let Ok(client) = VeilPluginClient::connect("agent-radar") else {
        return;
    };

    let mut sys = System::new();
    let mut prev_agent_ids: HashSet<String> = HashSet::new();

    loop {
        while let Some(ev) = client.try_recv_event() {
            if matches!(ev, PluginEvent::Shutdown) {
                return;
            }
        }

        // Query Bus to see which coding agents already have live push-reported telemetry.
        let active_push_sources = active_push_agent_sources(&client);

        sys.refresh_processes(ProcessesToUpdate::All, true);
        let discovered = scan_processes(&sys, &active_push_sources);
        let ollama_models = probe_ollama_models();

        let mut current_ids = HashSet::new();
        for (id, report) in discovered {
            current_ids.insert(id);
            if client.upsert_agent(report).is_err() {
                return;
            }
        }

        for stale_id in prev_agent_ids.difference(&current_ids) {
            let _ = client.remove_agent(stale_id);
        }
        prev_agent_ids = current_ids;

        if !ollama_models.is_empty() {
            let _ = client.upsert_widget(WidgetItem {
                id: "radar-ollama".into(),
                label: "OLLAMA MODELS".into(),
                value: format!("{} loaded", ollama_models.len()),
                subtext: Some(ollama_models.join(", ")),
                progress: None,
                tone: WidgetTone::Info,
                priority: 60,
                ttl_secs: Some(interval_secs * 4),
                updated_at: Utc::now(),
            });
            let _ = client.publish_channel(
                "agent-radar",
                "ollama_models",
                serde_json::json!(ollama_models.join(", ")),
                Some(interval_secs * 4),
            );
        }

        let _ = client.publish_channel(
            "agent-radar",
            "detected_agents",
            serde_json::json!(prev_agent_ids.len()),
            Some(interval_secs * 4),
        );

        for _ in 0..(interval_secs * 5) {
            if let Some(PluginEvent::Shutdown) = client.try_recv_event() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

/// Collect `source` identifiers of non-radar agents actively reporting onto `std/agents`
/// so passive PID scanning automatically yields to richer Agent-side hook integrations.
fn active_push_agent_sources(client: &VeilPluginClient) -> HashSet<String> {
    let mut sources = HashSet::new();
    let Ok(snap) = client.get_snapshot(Duration::from_millis(300)) else {
        return sources;
    };
    for agent in snap.agents {
        if agent.id.starts_with("radar:") || agent.status == AgentStatus::Stale {
            continue;
        }
        if let Some(src) = agent.source {
            sources.insert(src.to_ascii_lowercase());
        }
    }
    sources
}

fn scan_processes(
    sys: &System,
    active_push_sources: &HashSet<String>,
) -> HashMap<String, AgentReport> {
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
            // Auto-yield when a richer push hook is already reporting for this agent.
            if sig
                .push_sources
                .iter()
                .any(|&src| active_push_sources.contains(src))
            {
                continue;
            }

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

fn probe_ollama_models() -> Vec<String> {
    let addr: SocketAddr = "127.0.0.1:11434".parse().expect("valid loopback");
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(120)) else {
        return Vec::new();
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));

    let req = "GET /api/ps HTTP/1.1\r\nHost: 127.0.0.1:11434\r\nConnection: close\r\n\r\n";
    if stream.write_all(req.as_bytes()).is_err() {
        return Vec::new();
    }

    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    let Some((_, body)) = resp.split_once("\r\n\r\n") else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    val.get("models")
        .and_then(|m| m.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.get("name").and_then(|n| n.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_interval_arg() -> Option<u64> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--interval-secs" {
            return args.next()?.parse().ok();
        }
    }
    None
}
