//! Native zero-dependency canonical Agent Hook reporter (`veil hook`).
//!
//! Reads a vendor hook JSON payload from stdin, maps it to Veil's vendor-neutral
//! canonical event contract, and pushes updates over Veil's native local IPC
//! (Named Pipe / Unix Domain Socket) using a single `IpcRequest::Batch` round trip.
//! Always fails open (exits 0 if stdin is empty or Veil daemon is not running) so
//! it never blocks or breaks an AI coding agent.

use chrono::Utc;
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use veil_ipc::send_request;
use veil_protocol::{AgentReport, AgentStatus, ChannelEntry, IpcRequest, LogEntry, LogLevel};

/// Vendor-neutral canonical lifecycle event model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonicalEvent {
    SessionStarted,
    TurnStarted {
        prompt: Option<String>,
    },
    ToolStarted {
        tool: String,
        detail: String,
    },
    ToolFinished {
        tool: String,
        detail: String,
        ok: bool,
    },
    ApprovalRequested {
        tool: String,
        detail: String,
        message: Option<String>,
    },
    ApprovalResolved {
        approved: bool,
        tool: Option<String>,
    },
    TurnFinished {
        ok: bool,
        summary: Option<String>,
    },
    Compacting {
        done: bool,
    },
    Subagent {
        started: bool,
        name: Option<String>,
    },
    SessionEnded,
}

fn truncate(s: &str, max_chars: usize) -> String {
    let clean: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        clean
    } else {
        let mut out: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn str_field<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for &k in keys {
        if let Some(s) = v.get(k).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn summarize_tool(payload: &Value) -> (String, String) {
    // Support structured `tool: { name, target }` as well as vendor `tool_name` + `tool_input`.
    if let Some(tool_obj) = payload.get("tool").and_then(Value::as_object) {
        let name = tool_obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Tool")
            .to_string();
        if let Some(target) = tool_obj.get("target").and_then(Value::as_str)
            && !target.trim().is_empty()
        {
            return (name.clone(), format!("{name}: {}", truncate(target, 72)));
        }
        return (name.clone(), name);
    }

    let name = str_field(payload, &["tool_name", "toolName", "tool"])
        .unwrap_or("Tool")
        .to_string();
    let input = payload
        .get("tool_input")
        .or_else(|| payload.get("toolInput"))
        .or_else(|| payload.get("input"));

    if let Some(obj) = input.and_then(Value::as_object) {
        for key in ["command", "cmd"] {
            if let Some(s) = obj.get(key).and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                return (name.clone(), format!("{name}: {}", truncate(s, 72)));
            }
        }
        for key in ["file_path", "path", "filePath"] {
            if let Some(s) = obj.get(key).and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                let base = Path::new(s)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(s);
                return (name.clone(), format!("{name}: {}", truncate(base, 64)));
            }
        }
        for key in ["pattern", "url", "description", "query"] {
            if let Some(s) = obj.get(key).and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                return (name.clone(), format!("{name}: {}", truncate(s, 64)));
            }
        }
    }
    (name.clone(), name)
}

/// Map any supported vendor hook payload (Claude Code, MCode, Gemini CLI, Cursor,
/// Codex CLI, OpenCode, or canonical JSON) into a [`CanonicalEvent`].
pub fn map_to_canonical(payload: &Value, explicit_event: Option<&str>) -> Option<CanonicalEvent> {
    let raw_event = explicit_event.or_else(|| {
        str_field(
            payload,
            &["event", "hook_event_name", "hookEventName", "type"],
        )
    })?;

    match raw_event {
        "session.started" | "SessionStart" => Some(CanonicalEvent::SessionStarted),
        "session.ended" | "SessionEnd" => Some(CanonicalEvent::SessionEnded),
        "turn.started" | "UserPromptSubmit" | "beforeSubmitPrompt" | "BeforeAgent" => {
            let prompt =
                str_field(payload, &["prompt", "user_prompt", "message"]).map(|s| truncate(s, 84));
            Some(CanonicalEvent::TurnStarted { prompt })
        }
        "tool.started"
        | "PreToolUse"
        | "BeforeTool"
        | "preToolUse"
        | "beforeShellExecution"
        | "beforeMCPExecution" => {
            let (tool, detail) = summarize_tool(payload);
            Some(CanonicalEvent::ToolStarted { tool, detail })
        }
        "tool.finished"
        | "PostToolUse"
        | "AfterTool"
        | "postToolUse"
        | "afterShellExecution"
        | "afterMCPExecution" => {
            let (tool, detail) = summarize_tool(payload);
            let explicit_ok = payload.get("ok").and_then(Value::as_bool);
            let has_error = payload.get("error").is_some_and(|e| !e.is_null())
                || payload
                    .get("tool_response")
                    .and_then(|r| r.get("is_error"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            let ok = explicit_ok.unwrap_or(!has_error);
            Some(CanonicalEvent::ToolFinished { tool, detail, ok })
        }
        "PostToolUseFailure" => {
            let (tool, detail) = summarize_tool(payload);
            Some(CanonicalEvent::ToolFinished {
                tool,
                detail,
                ok: false,
            })
        }
        "approval.requested" | "PermissionRequest" | "Notification" => {
            let (tool, detail) = summarize_tool(payload);
            let message = str_field(payload, &["message", "reason"]).map(|s| truncate(s, 84));
            Some(CanonicalEvent::ApprovalRequested {
                tool,
                detail,
                message,
            })
        }
        "approval.resolved" | "PermissionResult" => {
            let approved = payload
                .get("approved")
                .and_then(Value::as_bool)
                .or_else(|| {
                    str_field(payload, &["decision", "result"]).map(|d| {
                        matches!(
                            d.to_ascii_lowercase().as_str(),
                            "allow" | "approved" | "yes"
                        )
                    })
                })
                .unwrap_or(true);
            let tool = str_field(payload, &["tool_name", "toolName", "tool"]).map(str::to_string);
            Some(CanonicalEvent::ApprovalResolved { approved, tool })
        }
        "turn.finished" | "Stop" | "AfterAgent" | "stop" => {
            let ok = payload.get("ok").and_then(Value::as_bool).unwrap_or(true);
            let summary = str_field(
                payload,
                &["last_assistant_message", "summary", "message", "reason"],
            )
            .map(|s| truncate(s, 92));
            Some(CanonicalEvent::TurnFinished { ok, summary })
        }
        "StopFailure" | "Interrupt" => {
            let summary =
                str_field(payload, &["error", "reason", "message"]).map(|s| truncate(s, 92));
            Some(CanonicalEvent::TurnFinished { ok: false, summary })
        }
        "PreCompact" => Some(CanonicalEvent::Compacting { done: false }),
        "PostCompact" => Some(CanonicalEvent::Compacting { done: true }),
        "SubagentStart" => Some(CanonicalEvent::Subagent {
            started: true,
            name: str_field(payload, &["subagent_name", "agent_type", "name"]).map(str::to_string),
        }),
        "SubagentStop" => Some(CanonicalEvent::Subagent {
            started: false,
            name: str_field(payload, &["subagent_name", "agent_type", "name"]).map(str::to_string),
        }),
        _ => None,
    }
}

fn sanitize_source(raw: &str) -> String {
    let s: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if s.is_empty() { "agent".into() } else { s }
}

fn default_display_title(source: &str) -> String {
    match source {
        "claude-code" | "claude" => "Claude Code".into(),
        "mcode" | "minimax-code" => "MiniMax Code".into(),
        "gemini-cli" | "gemini" => "Gemini CLI".into(),
        "cursor" => "Cursor".into(),
        "codex-cli" | "codex" => "Codex CLI".into(),
        "opencode" => "OpenCode".into(),
        other => other.to_string(),
    }
}

fn current_parent_pid() -> Option<u32> {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn getppid() -> i32;
        }
        let ppid = unsafe { getppid() };
        if ppid > 1 { Some(ppid as u32) } else { None }
    }
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct ProcessBasicInformation {
            exit_status: i32,
            peb_base_address: *mut core::ffi::c_void,
            affinity_mask: usize,
            base_priority: i32,
            unique_process_id: usize,
            inherited_from_unique_process_id: usize,
        }
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn NtQueryInformationProcess(
                process_handle: *mut core::ffi::c_void,
                process_information_class: u32,
                process_information: *mut core::ffi::c_void,
                process_information_length: u32,
                return_length: *mut u32,
            ) -> i32;
        }
        let current_process = (-1isize) as *mut core::ffi::c_void;
        let mut pbi = ProcessBasicInformation {
            exit_status: 0,
            peb_base_address: core::ptr::null_mut(),
            affinity_mask: 0,
            base_priority: 0,
            unique_process_id: 0,
            inherited_from_unique_process_id: 0,
        };
        let mut ret_len: u32 = 0;
        let status = unsafe {
            NtQueryInformationProcess(
                current_process,
                0,
                (&raw mut pbi).cast(),
                core::mem::size_of::<ProcessBasicInformation>() as u32,
                &raw mut ret_len,
            )
        };
        if status == 0 && pbi.inherited_from_unique_process_id > 1 {
            u32::try_from(pbi.inherited_from_unique_process_id).ok()
        } else {
            None
        }
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        None
    }
}

/// Build the single-round-trip `IpcRequest::Batch` for a canonical hook event.
pub fn build_batch_requests(
    source: &str,
    display_title: &str,
    payload: &Value,
    event: &CanonicalEvent,
    owner_pid: Option<u32>,
) -> Vec<IpcRequest> {
    let clean_source = sanitize_source(source);
    let session_raw =
        str_field(payload, &["session_id", "sessionId", "conversation_id"]).unwrap_or("default");
    let short_session: String = session_raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(12)
        .collect();
    let short_session = if short_session.is_empty() {
        "default".to_string()
    } else {
        short_session
    };
    let agent_id = format!("{clean_source}-{short_session}");
    let attn_stage_key = format!("{agent_id}-attention");

    let cwd_base = str_field(payload, &["cwd", "workspace"]).and_then(|p| {
        Path::new(p)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    });
    let title = match &cwd_base {
        Some(project) => format!("{display_title} · {project}"),
        None => display_title.to_string(),
    };

    let mut tags = vec![clean_source.clone()];
    if let Some(project) = &cwd_base {
        tags.push(format!("project:{project}"));
    }
    if let Some(model) = str_field(payload, &["model"]) {
        tags.push(format!("model:{}", truncate(model, 32)));
    }

    let now = Utc::now();
    let make_agent =
        |status: AgentStatus, step: String, pinned: bool, ttl_secs: u64| IpcRequest::UpsertAgent {
            agent: AgentReport {
                id: agent_id.clone(),
                title: title.clone(),
                source: Some(clean_source.clone()),
                status,
                progress: if status == AgentStatus::Done {
                    Some(100.0)
                } else {
                    None
                },
                step: Some(step),
                tags: tags.clone(),
                ttl_secs: Some(ttl_secs),
                owner_pid,
                pinned,
                started_at: now,
                updated_at: now,
            },
        };

    let clear_attention = IpcRequest::RemoveChannel {
        namespace: "stage".into(),
        key: attn_stage_key.clone(),
    };

    match event {
        CanonicalEvent::SessionStarted => vec![
            make_agent(AgentStatus::Running, "Session started".into(), false, 300),
            clear_attention,
        ],
        CanonicalEvent::TurnStarted { prompt } => {
            let step = prompt
                .as_deref()
                .map(|p| format!("Prompt: {p}"))
                .unwrap_or_else(|| "Thinking…".into());
            vec![
                make_agent(AgentStatus::Running, step.clone(), false, 300),
                clear_attention,
                IpcRequest::PushLog {
                    entry: LogEntry {
                        timestamp: now,
                        source: clean_source,
                        level: LogLevel::Info,
                        message: step,
                    },
                },
            ]
        }
        CanonicalEvent::ToolStarted { detail, .. } => {
            let step = format!("Running {detail}");
            vec![
                make_agent(AgentStatus::Running, step.clone(), false, 300),
                clear_attention,
                IpcRequest::PublishChannel {
                    entry: ChannelEntry {
                        namespace: "terminal".into(),
                        key: agent_id.clone(),
                        value: json!({ "prefix": clean_source.to_uppercase(), "line": step, "tone": "accent" }),
                        ttl_secs: Some(300),
                        updated_at: now,
                        persist: false,
                    },
                },
            ]
        }
        CanonicalEvent::ToolFinished { detail, ok, .. } => {
            let step = if *ok {
                format!("Finished {detail}")
            } else {
                format!("Tool error: {detail}")
            };
            vec![
                make_agent(
                    if *ok {
                        AgentStatus::Running
                    } else {
                        AgentStatus::Failed
                    },
                    step.clone(),
                    false,
                    300,
                ),
                clear_attention,
                IpcRequest::PublishChannel {
                    entry: ChannelEntry {
                        namespace: "terminal".into(),
                        key: agent_id.clone(),
                        value: json!({
                            "prefix": clean_source.to_uppercase(),
                            "line": step,
                            "tone": if *ok { "success" } else { "danger" },
                        }),
                        ttl_secs: Some(300),
                        updated_at: now,
                        persist: false,
                    },
                },
            ]
        }
        CanonicalEvent::ApprovalRequested {
            detail, message, ..
        } => {
            let step = message
                .as_deref()
                .map(|m| format!("Awaiting approval: {m}"))
                .unwrap_or_else(|| format!("Awaiting approval: {detail}"));
            vec![
                make_agent(AgentStatus::WaitingAttention, step.clone(), true, 600),
                IpcRequest::PublishChannel {
                    entry: ChannelEntry {
                        namespace: "stage".into(),
                        key: attn_stage_key,
                        value: json!({
                            "title": title,
                            "badge": "ATTENTION",
                            "tone": "warn",
                            "priority": 100,
                            "headline": step,
                        }),
                        ttl_secs: Some(600),
                        updated_at: now,
                        persist: false,
                    },
                },
                IpcRequest::PushLog {
                    entry: LogEntry {
                        timestamp: now,
                        source: clean_source,
                        level: LogLevel::Warn,
                        message: step,
                    },
                },
            ]
        }
        CanonicalEvent::ApprovalResolved { approved, tool } => {
            let step = match (approved, tool.as_deref()) {
                (true, Some(t)) => format!("Approved: {t}"),
                (true, None) => "Approval granted".into(),
                (false, Some(t)) => format!("Denied: {t}"),
                (false, None) => "Approval denied".into(),
            };
            vec![
                make_agent(AgentStatus::Running, step, false, 300),
                clear_attention,
            ]
        }
        CanonicalEvent::TurnFinished { ok, summary } => {
            let step = summary.clone().unwrap_or_else(|| {
                if *ok {
                    "Turn completed".into()
                } else {
                    "Turn failed / interrupted".into()
                }
            });
            vec![
                make_agent(
                    if *ok {
                        AgentStatus::Done
                    } else {
                        AgentStatus::Failed
                    },
                    step.clone(),
                    false,
                    180,
                ),
                clear_attention,
                IpcRequest::PushLog {
                    entry: LogEntry {
                        timestamp: now,
                        source: clean_source,
                        level: if *ok { LogLevel::Info } else { LogLevel::Warn },
                        message: step,
                    },
                },
            ]
        }
        CanonicalEvent::Compacting { done } => vec![make_agent(
            AgentStatus::Running,
            if *done {
                "Context compacted".into()
            } else {
                "Compacting context…".into()
            },
            false,
            300,
        )],
        CanonicalEvent::Subagent { started, name } => {
            let label = name.as_deref().unwrap_or("subagent");
            vec![make_agent(
                AgentStatus::Running,
                if *started {
                    format!("Subagent started: {label}")
                } else {
                    format!("Subagent finished: {label}")
                },
                false,
                300,
            )]
        }
        CanonicalEvent::SessionEnded => vec![
            IpcRequest::RemoveAgent {
                id: agent_id.clone(),
            },
            IpcRequest::RemoveChannel {
                namespace: "stage".into(),
                key: agent_id.clone(),
            },
            clear_attention,
            IpcRequest::RemoveChannel {
                namespace: "terminal".into(),
                key: agent_id.clone(),
            },
            IpcRequest::RemoveChannel {
                namespace: "ticker".into(),
                key: agent_id,
            },
        ],
    }
}

pub async fn run_hook(
    pipe: &str,
    token: Option<String>,
    source: String,
    title: Option<String>,
    explicit_event: Option<String>,
    owner_pid: Option<u32>,
) {
    let mut raw = String::new();
    if std::io::stdin().read_to_string(&mut raw).is_err() {
        return;
    }
    let payload: Value = if raw.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(_) => return,
        }
    };

    let Some(event) = map_to_canonical(&payload, explicit_event.as_deref()) else {
        return;
    };

    let clean_source = sanitize_source(&source);
    let display_title = title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| default_display_title(&clean_source));
    let effective_pid = owner_pid.or_else(current_parent_pid);

    let requests = build_batch_requests(
        &clean_source,
        &display_title,
        &payload,
        &event,
        effective_pid,
    );
    if requests.is_empty() {
        return;
    }

    // Fail-open with a tight 800ms ceiling so hooks never stall the agent.
    let _ = tokio::time::timeout(
        std::time::Duration::from_millis(800),
        send_request(pipe, IpcRequest::Batch { requests }, token),
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_mcode_and_canonical_events_and_clears_attention() {
        let req_payload = json!({
            "hook_event_name": "PermissionRequest",
            "session_id": "sess_abc123",
            "cwd": "/workspace/veil",
            "tool_name": "bash",
            "tool_input": { "command": "cargo test" }
        });
        let ev = map_to_canonical(&req_payload, None).expect("mapped");
        assert!(matches!(ev, CanonicalEvent::ApprovalRequested { .. }));
        let batch = build_batch_requests("mcode", "MiniMax Code", &req_payload, &ev, Some(4242));
        assert_eq!(batch.len(), 3);
        assert!(matches!(
            &batch[0],
            IpcRequest::UpsertAgent { agent }
                if agent.status == AgentStatus::WaitingAttention && agent.owner_pid == Some(4242)
        ));

        let resolved = map_to_canonical(
            &json!({ "event": "approval.resolved", "approved": false }),
            None,
        )
        .expect("resolved");
        let batch2 =
            build_batch_requests("mcode", "MiniMax Code", &req_payload, &resolved, Some(4242));
        assert!(batch2.iter().any(|r| matches!(
            r,
            IpcRequest::RemoveChannel { namespace, key }
                if namespace == "stage" && key.ends_with("-attention")
        )));

        let ended =
            map_to_canonical(&json!({ "hook_event_name": "SessionEnd" }), None).expect("end");
        let teardown = build_batch_requests("mcode", "MiniMax Code", &req_payload, &ended, None);
        assert_eq!(teardown.len(), 5);
        assert!(matches!(&teardown[0], IpcRequest::RemoveAgent { .. }));
    }

    #[test]
    fn detects_parent_pid_on_current_os() {
        assert!(current_parent_pid().is_some());
    }
}
