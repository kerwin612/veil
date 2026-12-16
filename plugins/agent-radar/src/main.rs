//! Official Veil Plugin: `agent-radar` (built on `veil-sdk`)
//!
//! Single-responsibility passive radar for local AI coding agents & Ollama models.
//! Supports both native host processes and (on Windows) running WSL2 Linux distros without
//! ever waking stopped WSL VMs or flashing console windows.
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
        cmd_keywords: &[
            "@anthropic-ai/claude-code",
            "claude-code",
            ".local/share/claude/versions/",
            "/share/claude/versions/",
        ],
    },
    AgentSignature {
        key: "opencode",
        title: "OpenCode",
        source: "agent-radar",
        push_sources: &["opencode"],
        tags: &["cli", "coding-agent"],
        process_names: &["opencode", "opencode.exe"],
        cmd_keywords: &["opencode-ai", "/opencode/bin/"],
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
        title: "Antigravity",
        source: "agent-radar",
        push_sources: &["antigravity", "agy"],
        tags: &["cli", "ide", "coding-agent"],
        process_names: &["antigravity", "antigravity.exe", "agy", "agy.exe"],
        cmd_keywords: &[
            "antigravity",
            "antigravity-cli",
            "antigravity-ide",
            "/.gemini/antigravity-cli/",
            "\\.gemini\\antigravity-cli\\",
        ],
    },
    AgentSignature {
        key: "mcode",
        title: "MiniMax Code",
        source: "agent-radar",
        push_sources: &["mcode", "minimax-code"],
        tags: &["cli", "coding-agent", "minimax"],
        process_names: &["mcode", "mcode.exe", "minimax-code", "minimax-code.exe"],
        cmd_keywords: &[
            "minimax-code",
            "/.minimax-code/",
            "\\.minimax-code\\",
            "/.minimax/",
            "\\.minimax\\",
        ],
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
        key: "kimi-code",
        title: "Kimi Code",
        source: "agent-radar",
        push_sources: &["kimi-code", "kimi"],
        tags: &["coding-agent", "moonshot"],
        process_names: &[
            "kimi",
            "kimi.exe",
            "kimi-code",
            "kimi-code.exe",
            "kimi-cli",
            "kimi-cli.exe",
            "kimi-code-desktop",
            "kimi-code-desktop.exe",
            "kimi code",
            "kimi code.exe",
        ],
        cmd_keywords: &[
            "@moonshot-ai/kimi-code",
            "kimi-code",
            "kimi_cli",
            "kimi-cli",
            "kimi-code-desktop",
            "/.kimi-code/",
            "\\.kimi-code\\",
        ],
    },
    AgentSignature {
        key: "zcode",
        title: "ZCode",
        source: "agent-radar",
        push_sources: &["zcode"],
        tags: &["coding-agent", "zhipu"],
        process_names: &["zcode", "zcode.exe", "zcode-cli", "zcode-cli.exe"],
        cmd_keywords: &[
            "@zhipuai/zcode",
            "zcode-cli",
            "zhipu-code",
            "/.zcode/",
            "\\.zcode\\",
        ],
    },
    AgentSignature {
        key: "workbuddy",
        title: "WorkBuddy",
        source: "agent-radar",
        push_sources: &["workbuddy", "codebuddy"],
        tags: &["coding-agent", "tencent"],
        process_names: &[
            "workbuddy",
            "workbuddy.exe",
            "workbuddy-cli",
            "workbuddy-cli.exe",
            "codebuddy",
            "codebuddy.exe",
            "codebuddy-cli",
            "codebuddy-cli.exe",
        ],
        cmd_keywords: &[
            "@tencent-ai/codebuddy",
            "codebuddy",
            "workbuddy",
            "/.codebuddy/",
            "\\.codebuddy\\",
            "/.workbuddy/",
            "\\.workbuddy\\",
        ],
    },
    AgentSignature {
        key: "qoder",
        title: "Qoder",
        source: "agent-radar",
        push_sources: &["qoder"],
        tags: &["ide", "coding-agent", "alibaba"],
        process_names: &[
            "qoder",
            "qoder.exe",
            "qodercli",
            "qodercli.exe",
            "qoder-cli",
            "qoder-cli.exe",
        ],
        cmd_keywords: &["qodercli", "@qoder/", "/.qoder/", "\\.qoder\\"],
    },
    AgentSignature {
        key: "qwen-code",
        title: "Qwen Code",
        source: "agent-radar",
        push_sources: &["qwen-code", "qwen"],
        tags: &["cli", "coding-agent", "alibaba"],
        process_names: &["qwen", "qwen.exe", "qwen-code", "qwen-code.exe"],
        cmd_keywords: &["@qwen-code/qwen-code", "qwen-code", "/.qwen/", "\\.qwen\\"],
    },
    AgentSignature {
        key: "trae",
        title: "Trae IDE",
        source: "agent-radar",
        push_sources: &["trae"],
        tags: &["ide", "coding-agent", "bytedance"],
        process_names: &["trae", "trae.exe", "trae-cn", "trae-cn.exe"],
        cmd_keywords: &["/.trae/", "/.trae-cn/", "\\.trae\\", "\\.trae-cn\\"],
    },
    AgentSignature {
        key: "lingma",
        title: "Tongyi Lingma",
        source: "agent-radar",
        push_sources: &["lingma"],
        tags: &["coding-agent", "alibaba"],
        process_names: &["lingma", "lingma.exe"],
        cmd_keywords: &["tongyi-lingma", "lingma-agent", "/.lingma/", "\\.lingma\\"],
    },
    AgentSignature {
        key: "comate",
        title: "Baidu Comate",
        source: "agent-radar",
        push_sources: &["comate"],
        tags: &["coding-agent", "baidu"],
        process_names: &["comate", "comate.exe", "comate-cli", "comate-cli.exe"],
        cmd_keywords: &["baidu-comate", "comate-zulu", "/.comate/", "\\.comate\\"],
    },
    AgentSignature {
        key: "windsurf",
        title: "Windsurf IDE",
        source: "agent-radar",
        push_sources: &["windsurf"],
        tags: &["ide", "coding-agent"],
        process_names: &["windsurf", "windsurf.exe"],
        cmd_keywords: &[],
    },
    AgentSignature {
        key: "kiro",
        title: "Kiro",
        source: "agent-radar",
        push_sources: &["kiro"],
        tags: &["ide", "coding-agent"],
        process_names: &["kiro", "kiro.exe", "kiro-cli", "kiro-cli.exe"],
        cmd_keywords: &["kiro-cli", "/.kiro/", "\\.kiro\\"],
    },
    AgentSignature {
        key: "aider",
        title: "Aider",
        source: "agent-radar",
        push_sources: &["aider"],
        tags: &["cli", "coding-agent"],
        process_names: &["aider", "aider.exe"],
        cmd_keywords: &["aider_chat", "aider-chat", "aider/__main__.py"],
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

const SCRIPT_RUNTIMES: &[&str] = &[
    "node",
    "node.exe",
    "bun",
    "bun.exe",
    "deno",
    "deno.exe",
    "npx",
    "npx.cmd",
    "pnpm",
    "pnpm.cmd",
    "yarn",
    "yarn.cmd",
    "python",
    "python3",
    "python.exe",
    "uv",
    "uv.exe",
    "env",
];

const SHELL_AND_INSPECTOR_PROCS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ash",
    "cmd",
    "cmd.exe",
    "powershell",
    "powershell.exe",
    "pwsh",
    "pwsh.exe",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "ps",
    "pgrep",
    "pkill",
    "find",
    "awk",
    "sed",
    "cat",
    "tail",
    "head",
    "less",
    "vim",
    "nvim",
    "nano",
    "wsl",
    "wsl.exe",
    "veil",
    "veil.exe",
    "veil-plugin-agent-radar",
    "veil-plugin-agent-radar.exe",
];

fn main() {
    let interval_secs = parse_interval_arg().unwrap_or(4).max(1);
    let Ok(client) = VeilPluginClient::connect("agent-radar") else {
        return;
    };

    let mut sys = System::new();
    let mut prev_agent_ids: HashSet<String> = HashSet::new();
    #[cfg(target_os = "windows")]
    let mut last_wsl_scan: Option<std::time::Instant> = None;
    #[cfg(target_os = "windows")]
    let mut cached_wsl_discovered: HashMap<String, AgentReport> = HashMap::new();

    loop {
        while let Some(ev) = client.try_recv_event() {
            if matches!(ev, PluginEvent::Shutdown) {
                return;
            }
        }

        // Query Bus to see which coding agents already have live push-reported telemetry.
        let (active_push_sources, active_push_pids) = active_push_agents(&client);

        sys.refresh_processes(ProcessesToUpdate::All, true);
        #[allow(unused_mut)]
        let mut discovered = scan_processes(&sys, &active_push_sources, &active_push_pids);

        #[cfg(target_os = "windows")]
        {
            // Throttle WSL interop scans (12s when push hooks are active, 8s otherwise) to avoid
            // spawning `wsl.exe` chains every 4s while preserving passive WSL agent discovery.
            let wsl_interval = if active_push_sources.is_empty() {
                Duration::from_secs(8.max(interval_secs))
            } else {
                Duration::from_secs(12.max(interval_secs))
            };
            if last_wsl_scan.is_none_or(|t| t.elapsed() >= wsl_interval) {
                cached_wsl_discovered = scan_wsl_processes(&sys, &active_push_sources);
                last_wsl_scan = Some(std::time::Instant::now());
            }
            for (id, report) in &cached_wsl_discovered {
                if !report
                    .source
                    .as_deref()
                    .is_some_and(|s| active_push_sources.contains(s))
                {
                    let mut fresh = report.clone();
                    fresh.updated_at = Utc::now();
                    discovered.insert(id.clone(), fresh);
                }
            }
        }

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

/// Collect `source` identifiers and `owner_pid`s of non-radar agents actively reporting onto
/// `std/agents` so passive PID scanning automatically yields to richer Agent-side hook integrations
/// (both by explicit PID ownership and by source slug, without needing a hardcoded vendor list).
fn active_push_agents(client: &VeilPluginClient) -> (HashSet<String>, HashSet<u32>) {
    let mut sources = HashSet::new();
    let mut pids = HashSet::new();
    let Ok(snap) = client.get_snapshot(Duration::from_millis(300)) else {
        return (sources, pids);
    };
    for agent in snap.agents {
        if agent.id.starts_with("radar:") || agent.status == AgentStatus::Stale {
            continue;
        }
        if let Some(src) = agent.source {
            sources.insert(src.to_ascii_lowercase());
        }
        if let Some(pid) = agent.owner_pid {
            pids.insert(pid);
        }
    }
    (sources, pids)
}

fn path_basename_lower(token: &str) -> String {
    let trimmed = token.trim_matches(|c| c == '"' || c == '\'');
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase()
}

fn strip_script_ext(name: &str) -> &str {
    for ext in [".mjs", ".cjs", ".js", ".cmd", ".ps1", ".sh"] {
        if let Some(stripped) = name.strip_suffix(ext) {
            return stripped;
        }
    }
    name
}

fn match_signature(
    proc_name: &str,
    argv: &[String],
    active_push_sources: &HashSet<String>,
) -> Option<&'static AgentSignature> {
    let name_lower = proc_name.to_ascii_lowercase();
    let argv0_base = argv
        .first()
        .map(|s| path_basename_lower(s))
        .unwrap_or_default();

    // Skip shells and CLI inspection tools from keyword-based matching to avoid false positives
    // (e.g. `grep claude`, `bash -c "...claude..."`, or our own `veil-plugin-agent-radar`).
    let is_shell_or_inspector = SHELL_AND_INSPECTOR_PROCS.contains(&name_lower.as_str())
        || (!argv0_base.is_empty() && SHELL_AND_INSPECTOR_PROCS.contains(&argv0_base.as_str()));

    let mut wrapped_target: Option<String> = None;
    if SCRIPT_RUNTIMES.contains(&name_lower.as_str())
        || SCRIPT_RUNTIMES.contains(&argv0_base.as_str())
    {
        for arg in argv.iter().skip(1) {
            if arg.starts_with('-') {
                continue;
            }
            let base = path_basename_lower(arg);
            if !base.is_empty() && !SCRIPT_RUNTIMES.contains(&base.as_str()) {
                wrapped_target = Some(strip_script_ext(&base).to_string());
                break;
            }
        }
    }

    let cmd_joined = argv
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ");

    for sig in SIGNATURES {
        // Auto-yield when a richer push hook is already reporting for this agent.
        if active_push_sources.contains(sig.key)
            || sig
                .push_sources
                .iter()
                .any(|&src| active_push_sources.contains(src))
        {
            continue;
        }

        let name_match = sig.process_names.iter().any(|&p| name_lower == p);
        let argv0_match =
            !argv0_base.is_empty() && sig.process_names.iter().any(|&p| argv0_base == p);
        let wrapped_match = wrapped_target.as_deref().is_some_and(|t| {
            sig.process_names
                .iter()
                .any(|&p| t == p || t == p.strip_suffix(".exe").unwrap_or(p))
        });
        let cmd_match = !is_shell_or_inspector
            && !sig.cmd_keywords.is_empty()
            && sig.cmd_keywords.iter().any(|&kw| cmd_joined.contains(kw));

        if name_match || argv0_match || wrapped_match || cmd_match {
            return Some(sig);
        }
    }
    None
}

fn scan_processes(
    sys: &System,
    active_push_sources: &HashSet<String>,
    active_push_pids: &HashSet<u32>,
) -> HashMap<String, AgentReport> {
    let mut grouped: HashMap<&'static str, (&'static AgentSignature, usize, u64, f32)> =
        HashMap::new();
    let self_pid = std::process::id();

    for (pid, proc_) in sys.processes() {
        let raw_pid = pid.as_u32();
        if raw_pid == self_pid || active_push_pids.contains(&raw_pid) {
            continue;
        }
        let name = proc_.name().to_string_lossy().to_string();
        let argv: Vec<String> = proc_
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy().to_string())
            .collect();

        if let Some(sig) = match_signature(&name, &argv, active_push_sources) {
            let entry = grouped.entry(sig.key).or_insert((sig, 0, 0, 0.0));
            entry.1 += 1;
            entry.2 += proc_.memory();
            entry.3 += proc_.cpu_usage();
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
                owner_pid: None,
                pinned: false,
                started_at: Utc::now(),
                updated_at: Utc::now(),
            },
        );
    }
    out
}

/// Parsed Linux process row from `ps -eo pid=,rss=,pcpu=,args=`.
#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, PartialEq)]
struct LinuxProcRow {
    rss_bytes: u64,
    cpu_pct: f32,
    argv: Vec<String>,
}

#[cfg(any(target_os = "windows", test))]
fn parse_ps_output(raw: &str) -> Vec<LinuxProcRow> {
    let mut rows = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(_pid) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let Some(rss_kib) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        let Some(cpu_pct) = parts.next().and_then(|s| s.parse::<f32>().ok()) else {
            continue;
        };
        let argv: Vec<String> = parts.map(String::from).collect();
        if argv.is_empty() || argv[0].starts_with('[') {
            continue;
        }
        rows.push(LinuxProcRow {
            rss_bytes: rss_kib.saturating_mul(1024),
            cpu_pct,
            argv,
        });
    }
    rows
}

#[cfg(any(target_os = "windows", test))]
fn decode_wsl_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    // `wsl.exe --list` outputs UTF-16LE on older WSL builds even when WSL_UTF8 is unset.
    let looks_utf16le = (bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE)
        || (bytes.len() >= 4 && bytes.len() % 2 == 0 && bytes[1] == 0 && bytes[3] == 0);
    if looks_utf16le {
        let slice = if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
            &bytes[2..]
        } else {
            bytes
        };
        let u16s: Vec<u16> = slice
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[cfg(any(target_os = "windows", test))]
fn parse_wsl_distros(raw: &str) -> Vec<String> {
    raw.lines()
        .map(|l| l.trim().trim_matches('\0').trim_start_matches('\u{feff}'))
        .filter(|name| !name.is_empty())
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            lower != "docker-desktop" && lower != "docker-desktop-data"
        })
        .map(String::from)
        .collect()
}

#[cfg(any(target_os = "windows", test))]
fn scan_linux_rows_for_distro(
    distro: &str,
    rows: &[LinuxProcRow],
    active_push_sources: &HashSet<String>,
) -> HashMap<String, AgentReport> {
    let mut grouped: HashMap<&'static str, (&'static AgentSignature, usize, u64, f32)> =
        HashMap::new();

    for row in rows {
        let proc_name = row
            .argv
            .first()
            .map(|s| path_basename_lower(s))
            .unwrap_or_default();
        if let Some(sig) = match_signature(&proc_name, &row.argv, active_push_sources) {
            let entry = grouped.entry(sig.key).or_insert((sig, 0, 0, 0.0));
            entry.1 += 1;
            entry.2 += row.rss_bytes;
            entry.3 += row.cpu_pct;
        }
    }

    let distro_slug: String = distro
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();

    let mut out = HashMap::new();
    for (key, (sig, count, mem_bytes, cpu_pct)) in grouped {
        let id = format!("radar:wsl:{distro_slug}:{key}");
        let mem_mb = mem_bytes as f64 / (1024.0 * 1024.0);
        let step = format!(
            "{count} process(es) in WSL:{distro} · RAM {mem_mb:.0} MB · CPU {cpu_pct:.1}% (auto-discovered)"
        );
        let mut tags = vec!["wsl".to_string(), distro_slug.clone()];
        tags.extend(sig.tags.iter().map(|s| (*s).to_string()));
        out.insert(
            id.clone(),
            AgentReport {
                id,
                title: format!("{} (WSL · {distro})", sig.title),
                source: Some(sig.source.into()),
                status: AgentStatus::Running,
                progress: None,
                step: Some(step),
                tags,
                ttl_secs: Some(30),
                owner_pid: None,
                pinned: false,
                started_at: Utc::now(),
                updated_at: Utc::now(),
            },
        );
    }
    out
}

#[cfg(target_os = "windows")]
fn has_active_wsl_host(sys: &System) -> bool {
    // Do NOT match `wslservice.exe`: the background WSL service remains running even when no WSL
    // distro/VM is active, which previously caused futile `wsl.exe` spawns on idle Windows hosts.
    sys.processes().values().any(|p| {
        let n = p.name().to_string_lossy().to_ascii_lowercase();
        matches!(n.as_str(), "vmmemwsl" | "vmmem" | "wslhost.exe" | "wsl.exe")
    })
}

/// RAII Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so terminating a
/// timed-out `wsl.exe` kills the entire spawned child tree (`conhost.exe`, stub children) and
/// closes inherited stdout pipes immediately, preventing stdout reader-thread leaks.
#[cfg(target_os = "windows")]
struct KillOnDropJob(*mut core::ffi::c_void);

#[cfg(target_os = "windows")]
impl KillOnDropJob {
    fn attach_child(child: &std::process::Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;

        const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
        const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

        #[repr(C)]
        #[derive(Default)]
        struct JobObjectBasicLimitInformation {
            per_process_user_time_limit: i64,
            per_job_user_time_limit: i64,
            limit_flags: u32,
            minimum_working_set_size: usize,
            maximum_working_set_size: usize,
            active_process_limit: u32,
            affinity: usize,
            priority_class: u32,
            scheduling_class: u32,
        }

        #[repr(C)]
        #[derive(Default)]
        struct IoCounters {
            read_operation_count: u64,
            write_operation_count: u64,
            other_operation_count: u64,
            read_transfer_count: u64,
            write_transfer_count: u64,
            other_transfer_count: u64,
        }

        #[repr(C)]
        #[derive(Default)]
        struct JobObjectExtendedLimitInformation {
            basic_limit_information: JobObjectBasicLimitInformation,
            io_info: IoCounters,
            process_memory_limit: usize,
            job_memory_limit: usize,
            peak_process_memory_used: usize,
            peak_job_memory_used: usize,
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateJobObjectW(
                lp_job_attributes: *mut core::ffi::c_void,
                lp_name: *const u16,
            ) -> *mut core::ffi::c_void;
            fn SetInformationJobObject(
                h_job: *mut core::ffi::c_void,
                job_object_information_class: u32,
                lp_job_object_information: *const core::ffi::c_void,
                cb_job_object_information_length: u32,
            ) -> i32;
            fn AssignProcessToJobObject(
                h_job: *mut core::ffi::c_void,
                h_process: *mut core::ffi::c_void,
            ) -> i32;
            fn CloseHandle(h_object: *mut core::ffi::c_void) -> i32;
        }

        let job = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
        if job.is_null() {
            return None;
        }

        let mut info = JobObjectExtendedLimitInformation::default();
        info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                (&raw const info).cast(),
                std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
            )
        };
        if ok == 0 {
            unsafe {
                CloseHandle(job);
            }
            return None;
        }

        let assigned = unsafe { AssignProcessToJobObject(job, child.as_raw_handle().cast()) };
        if assigned == 0 {
            unsafe {
                CloseHandle(job);
            }
            return None;
        }
        Some(Self(job))
    }

    fn terminate_and_close(self) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn TerminateJobObject(h_job: *mut core::ffi::c_void, u_exit_code: u32) -> i32;
        }
        unsafe {
            TerminateJobObject(self.0, 1);
        }
        drop(self);
    }
}

#[cfg(target_os = "windows")]
impl Drop for KillOnDropJob {
    fn drop(&mut self) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CloseHandle(h_object: *mut core::ffi::c_void) -> i32;
        }
        unsafe {
            CloseHandle(self.0);
        }
    }
}

#[cfg(target_os = "windows")]
fn run_hidden_wsl(args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut child = Command::new("wsl.exe")
        .args(args)
        .env("WSL_UTF8", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;

    let job = KillOnDropJob::attach_child(&child);

    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });

    match rx.recv_timeout(timeout) {
        Ok(buf) => {
            let _ = child.wait();
            drop(job);
            Some(buf)
        }
        Err(_) => {
            if let Some(job) = job {
                job.terminate_and_close();
            }
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    }
}

#[cfg(target_os = "windows")]
fn scan_wsl_processes(
    sys: &System,
    active_push_sources: &HashSet<String>,
) -> HashMap<String, AgentReport> {
    let mut out = HashMap::new();
    // Never invoke wsl.exe if no WSL VM/service is active (avoids overhead & cold-booting WSL).
    if !has_active_wsl_host(sys) {
        return out;
    }

    let Some(list_bytes) = run_hidden_wsl(
        &["--list", "--running", "--quiet"],
        Duration::from_millis(1200),
    ) else {
        return out;
    };
    let distros = parse_wsl_distros(&decode_wsl_output(&list_bytes));

    for distro in distros {
        let Some(ps_bytes) = run_hidden_wsl(
            &["-d", &distro, "--", "ps", "-eo", "pid=,rss=,pcpu=,args="],
            Duration::from_millis(1500),
        ) else {
            continue;
        };
        let ps_text = String::from_utf8_lossy(&ps_bytes);
        let rows = parse_ps_output(&ps_text);
        for (id, report) in scan_linux_rows_for_distro(&distro, &rows, active_push_sources) {
            out.insert(id, report);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_native_symlinked_and_wrapped_claude_code_without_false_positives() {
        let empty = HashSet::new();

        // Native Linux/WSL installer: comm is version number `2.1.283`, argv[0] is `~/.local/bin/claude`.
        let sig = match_signature(
            "2.1.283",
            &["/home/dev/.local/bin/claude".into(), "--resume".into()],
            &empty,
        );
        assert_eq!(sig.map(|s| s.key), Some("claude-code"));

        // Direct version binary path
        let sig = match_signature(
            "2.1.283",
            &["/home/u/.local/share/claude/versions/2.1.283".into()],
            &empty,
        );
        assert_eq!(sig.map(|s| s.key), Some("claude-code"));

        // npm/node wrapped binary
        let sig = match_signature(
            "node",
            &["node".into(), "/usr/local/bin/claude".into()],
            &empty,
        );
        assert_eq!(sig.map(|s| s.key), Some("claude-code"));

        // Shell or grep mentioning claude must NOT false-positive.
        assert!(
            match_signature(
                "grep",
                &["grep".into(), "-i".into(), "claude-code".into()],
                &empty
            )
            .is_none()
        );
        assert!(
            match_signature(
                "bash",
                &[
                    "bash".into(),
                    "-lc".into(),
                    "ls ~/.local/share/claude/versions/".into()
                ],
                &empty
            )
            .is_none()
        );
    }

    #[test]
    fn parses_wsl_distros_utf8_and_utf16le_skipping_docker() {
        let utf8 = b"Ubuntu\r\ndocker-desktop\r\ndocker-desktop-data\r\nDebian\n";
        assert_eq!(
            parse_wsl_distros(&decode_wsl_output(utf8)),
            vec!["Ubuntu", "Debian"]
        );

        let mut utf16 = vec![0xFFu8, 0xFE];
        for ch in "Ubuntu\r\ndocker-desktop\r\n".encode_utf16() {
            utf16.extend_from_slice(&ch.to_le_bytes());
        }
        assert_eq!(
            parse_wsl_distros(&decode_wsl_output(&utf16)),
            vec!["Ubuntu"]
        );
    }

    #[test]
    fn scans_wsl_ps_output_and_yields_to_push_hooks() {
        let ps = "\
  101  42000  0.5 /sbin/init
  205 262144  4.2 /home/dev/.local/bin/claude --dangerously-skip-permissions
  310  98304  1.1 node /usr/local/bin/codex
  400   2048  0.0 grep -i claude-code
";
        let rows = parse_ps_output(ps);
        let found = scan_linux_rows_for_distro("Ubuntu", &rows, &HashSet::new());
        assert!(found.contains_key("radar:wsl:ubuntu:claude-code"));
        assert!(found.contains_key("radar:wsl:ubuntu:codex"));
        assert_eq!(
            found["radar:wsl:ubuntu:claude-code"].title,
            "Claude Code (WSL · Ubuntu)"
        );

        // When Claude Code official push hook is active, passive WSL radar yields cleanly.
        let mut push = HashSet::new();
        push.insert("claude-code".to_string());
        let yielded = scan_linux_rows_for_distro("Ubuntu", &rows, &push);
        assert!(!yielded.contains_key("radar:wsl:ubuntu:claude-code"));
        assert!(yielded.contains_key("radar:wsl:ubuntu:codex"));
    }

    #[test]
    fn matches_kimi_zcode_workbuddy_qoder_and_domestic_agents_without_false_positives() {
        let empty = HashSet::new();

        // Kimi Code CLI (native binary, npm-wrapped, Python/uv kimi-cli, and Windows desktop client)
        assert_eq!(
            match_signature("kimi-code", &["/usr/local/bin/kimi-code".into()], &empty)
                .map(|s| s.key),
            Some("kimi-code")
        );
        assert_eq!(
            match_signature(
                "kimi",
                &["kimi".into(), "--work-dir".into(), ".".into()],
                &empty
            )
            .map(|s| s.key),
            Some("kimi-code")
        );
        assert_eq!(
            match_signature(
                "kimi-code-desktop.exe",
                &["C:\\Program Files\\Kimi Code\\kimi-code-desktop.exe".into()],
                &empty
            )
            .map(|s| s.key),
            Some("kimi-code")
        );
        assert_eq!(
            match_signature(
                "node",
                &[
                    "node".into(),
                    "/usr/lib/node_modules/@moonshot-ai/kimi-code/bin/kimi.js".into()
                ],
                &empty
            )
            .map(|s| s.key),
            Some("kimi-code")
        );

        // ZCode (Zhipu), WorkBuddy / CodeBuddy (Tencent), Qoder & Qwen Code (Alibaba), Trae, Lingma, Comate, Windsurf, Kiro, Aider
        assert_eq!(
            match_signature("ZCode.exe", &["ZCode.exe".into()], &empty).map(|s| s.key),
            Some("zcode")
        );
        assert_eq!(
            match_signature("WorkBuddy.exe", &["WorkBuddy.exe".into()], &empty).map(|s| s.key),
            Some("workbuddy")
        );
        assert_eq!(
            match_signature("codebuddy.exe", &["codebuddy.exe".into()], &empty).map(|s| s.key),
            Some("workbuddy")
        );
        assert_eq!(
            match_signature("Qoder.exe", &["Qoder.exe".into()], &empty).map(|s| s.key),
            Some("qoder")
        );
        assert_eq!(
            match_signature("qodercli", &["qodercli".into()], &empty).map(|s| s.key),
            Some("qoder")
        );
        assert_eq!(
            match_signature(
                "node",
                &["node".into(), "/opt/node/bin/qwen".into()],
                &empty
            )
            .map(|s| s.key),
            Some("qwen-code")
        );
        assert_eq!(
            match_signature("Trae.exe", &["Trae.exe".into()], &empty).map(|s| s.key),
            Some("trae")
        );
        assert_eq!(
            match_signature("Windsurf.exe", &["Windsurf.exe".into()], &empty).map(|s| s.key),
            Some("windsurf")
        );
        assert_eq!(
            match_signature("Kiro.exe", &["Kiro.exe".into()], &empty).map(|s| s.key),
            Some("kiro")
        );
        assert_eq!(
            match_signature(
                "python3",
                &["python3".into(), "-m".into(), "aider_chat".into()],
                &empty
            )
            .map(|s| s.key),
            Some("aider")
        );

        // WSL ps output with kimi-code must be discovered & yield when push hook reports `kimi-code`.
        let ps = "  512 180000 2.4 /home/dev/.local/bin/kimi-code\n  520 2048 0.0 grep kimi-code\n";
        let rows = parse_ps_output(ps);
        let found = scan_linux_rows_for_distro("Ubuntu", &rows, &empty);
        assert!(found.contains_key("radar:wsl:ubuntu:kimi-code"));
        assert_eq!(found.len(), 1);

        let mut push = HashSet::new();
        push.insert("kimi-code".to_string());
        assert!(scan_linux_rows_for_distro("Ubuntu", &rows, &push).is_empty());
    }

    #[test]
    fn matches_antigravity_cli_and_mcode_and_yields_to_push_hooks() {
        let empty = HashSet::new();

        // Antigravity CLI (`agy`), desktop/IDE (`antigravity.exe`), and WSL process
        assert_eq!(
            match_signature(
                "agy",
                &[
                    "/home/dev/.gemini/antigravity-cli/bin/agy".into(),
                    "--dangerously-skip-permissions".into()
                ],
                &empty
            )
            .map(|s| s.key),
            Some("antigravity")
        );
        assert_eq!(
            match_signature("agy.exe", &["agy.exe".into()], &empty).map(|s| s.key),
            Some("antigravity")
        );
        assert_eq!(
            match_signature("antigravity.exe", &["antigravity.exe".into()], &empty).map(|s| s.key),
            Some("antigravity")
        );

        // MiniMax Code (`mcode` / `minimax-code`)
        assert_eq!(
            match_signature("mcode.exe", &["mcode.exe".into()], &empty).map(|s| s.key),
            Some("mcode")
        );
        assert_eq!(
            match_signature(
                "minimax-code",
                &["/home/dev/.minimax-code/bin/minimax-code".into()],
                &empty
            )
            .map(|s| s.key),
            Some("mcode")
        );

        // WSL ps discovery + automatic yield when Antigravity push hook reports `antigravity`
        let ps = "  610 340000 1.3 agy --conversation abc\n  612 2048 0.0 grep agy\n";
        let rows = parse_ps_output(ps);
        let found = scan_linux_rows_for_distro("Ubuntu", &rows, &empty);
        assert!(found.contains_key("radar:wsl:ubuntu:antigravity"));
        assert_eq!(found.len(), 1);

        let mut push = HashSet::new();
        push.insert("antigravity".to_string());
        assert!(scan_linux_rows_for_distro("Ubuntu", &rows, &push).is_empty());
    }
}
