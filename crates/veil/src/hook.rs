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
#[cfg(any(target_os = "linux", test))]
use veil_ipc::{InboxBatch, RUNTIME_MARKER_FILE, is_allowed_inbox_request};
#[cfg(any(target_os = "linux", test))]
use veil_protocol::PROTOCOL_VERSION;
use veil_protocol::{AgentReport, AgentStatus, ChannelEntry, IpcRequest, LogEntry, LogLevel};

/// Vendor-neutral canonical lifecycle event model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonicalEvent {
    SessionStarted,
    /// Lightweight mid-turn thinking update (e.g. Antigravity follow-up `PreInvocation`
    /// where `invocationNum > 0`) that refreshes the card without spamming `std/logs`.
    Thinking,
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

fn has_truthy_error(payload: &Value) -> bool {
    match payload.get("error") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Number(n)) => n.as_i64() != Some(0) && n.as_f64() != Some(0.0),
    }
}

fn first_string_elem<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for &k in keys {
        if let Some(arr) = v.get(k).and_then(Value::as_array)
            && let Some(s) = arr.first().and_then(Value::as_str)
        {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn extract_tool_parts(payload: &Value) -> (String, Option<&Value>) {
    // Antigravity sends `toolCall: { id, name, args }`.
    if let Some(tc) = payload.get("toolCall").and_then(Value::as_object) {
        let name = tc
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Tool")
            .to_string();
        let args = tc.get("args").or_else(|| tc.get("arguments"));
        return (name, args);
    }

    let name = str_field(payload, &["tool_name", "toolName", "tool"])
        .unwrap_or("Tool")
        .to_string();
    let input = payload
        .get("tool_input")
        .or_else(|| payload.get("toolInput"))
        .or_else(|| payload.get("arguments"))
        .or_else(|| payload.get("input"));
    (name, input)
}

fn extract_question_summary(input: Option<&Value>) -> Option<String> {
    let obj = input?.as_object()?;
    if let Some(q) = obj
        .get("questions")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("question"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(truncate(q, 84));
    }
    for key in ["question", "prompt", "message"] {
        if let Some(s) = obj
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(truncate(s, 84));
        }
    }
    None
}

fn summarize_tool(payload: &Value) -> (String, String) {
    // Support structured `tool: { name, target }` as well as vendor `tool_name` + `tool_input`
    // and Antigravity's `toolCall: { name, args }`.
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

    let (name, input) = extract_tool_parts(payload);

    // Cursor's `beforeShellExecution` / `afterShellExecution` places `command` at top level.
    if input.is_none()
        && let Some(cmd) = str_field(payload, &["command", "cmd"])
    {
        return ("Shell".into(), format!("Shell: {}", truncate(cmd, 72)));
    }

    if let Some(obj) = input.and_then(Value::as_object) {
        for key in ["command", "cmd", "CommandLine", "commandLine"] {
            if let Some(s) = obj.get(key).and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                return (name.clone(), format!("{name}: {}", truncate(s, 72)));
            }
        }
        for key in [
            "file_path",
            "path",
            "filePath",
            "Path",
            "TargetFile",
            "AbsolutePath",
            "DirectoryPath",
            "SearchPath",
        ] {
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
        for key in [
            "pattern",
            "Pattern",
            "url",
            "Url",
            "description",
            "Description",
            "query",
            "Query",
            "Role",
            "Prompt",
        ] {
            if let Some(s) = obj.get(key).and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                return (name.clone(), format!("{name}: {}", truncate(s, 64)));
            }
        }
    }
    (name.clone(), name)
}

/// Map any supported vendor hook payload (Antigravity, Claude Code, MCode, Gemini CLI,
/// Cursor, Codex CLI, OpenCode, or canonical JSON) into a [`CanonicalEvent`].
pub fn map_to_canonical(payload: &Value, explicit_event: Option<&str>) -> Option<CanonicalEvent> {
    let raw_event = explicit_event.or_else(|| {
        str_field(
            payload,
            &["event", "hook_event_name", "hookEventName", "type"],
        )
    })?;

    match raw_event {
        "session.started" | "SessionStart" | "session.created" => {
            Some(CanonicalEvent::SessionStarted)
        }
        "session.ended" | "SessionEnd" | "session.deleted" => Some(CanonicalEvent::SessionEnded),
        "turn.started" | "UserPromptSubmit" | "beforeSubmitPrompt" | "BeforeAgent"
        | "TurnStarted" | "TaskStarted" => {
            let prompt = str_field(
                payload,
                &["prompt", "user_prompt", "lastUserInput", "message"],
            )
            .map(|s| truncate(s, 84));
            Some(CanonicalEvent::TurnStarted { prompt })
        }
        "PreInvocation" => {
            let inv_num = payload
                .get("invocationNum")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if inv_num == 0 {
                let prompt = str_field(
                    payload,
                    &["lastUserInput", "prompt", "user_prompt", "message"],
                )
                .map(|s| truncate(s, 84));
                Some(CanonicalEvent::TurnStarted { prompt })
            } else {
                Some(CanonicalEvent::Thinking)
            }
        }
        "PostInvocation" => Some(CanonicalEvent::Thinking),
        "tool.started"
        | "PreToolUse"
        | "BeforeTool"
        | "preToolUse"
        | "beforeShellExecution"
        | "beforeMCPExecution"
        | "tool.execute.before" => {
            let (tool, detail) = summarize_tool(payload);
            // Interactive user-question tools pause the turn waiting for human input.
            if matches!(tool.as_str(), "ask_question" | "AskUserQuestion") {
                let (_, input) = extract_tool_parts(payload);
                let message = extract_question_summary(input)
                    .or_else(|| Some("Waiting for your answer".to_string()));
                return Some(CanonicalEvent::ApprovalRequested {
                    tool,
                    detail,
                    message,
                });
            }
            Some(CanonicalEvent::ToolStarted { tool, detail })
        }
        "tool.finished"
        | "PostToolUse"
        | "AfterTool"
        | "postToolUse"
        | "afterShellExecution"
        | "afterMCPExecution"
        | "tool.execute.after" => {
            let (tool, detail) = summarize_tool(payload);
            let explicit_ok = payload.get("ok").and_then(Value::as_bool);
            let has_error = has_truthy_error(payload)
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
        "approval.requested" | "PermissionRequest" | "Notification" | "permission.asked" => {
            let (tool, detail) = summarize_tool(payload);
            let message = str_field(payload, &["message", "reason"]).map(|s| truncate(s, 84));
            Some(CanonicalEvent::ApprovalRequested {
                tool,
                detail,
                message,
            })
        }
        "approval.resolved" | "PermissionResult" | "permission.replied" => {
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
        "turn.finished"
        | "Stop"
        | "AfterAgent"
        | "stop"
        | "agent-turn-complete"
        | "session.idle" => {
            let term_reason = str_field(payload, &["terminationReason"]);
            let reason_failed = matches!(
                term_reason,
                Some(
                    "ERROR"
                        | "USER_CANCELED"
                        | "MAX_INVOCATIONS"
                        | "MAX_FORCED_INVOCATIONS"
                        | "MAX_TOKEN_BUDGET_EXCEEDED"
                )
            );
            let ok = payload
                .get("ok")
                .and_then(Value::as_bool)
                .unwrap_or(!reason_failed && !has_truthy_error(payload));
            let summary = str_field(
                payload,
                &[
                    "last-assistant-message",
                    "last_assistant_message",
                    "response_text",
                    "summary",
                    "message",
                    "error",
                    "reason",
                ],
            )
            .map(|s| truncate(s, 92))
            .or_else(|| {
                term_reason.and_then(|r| match r {
                    "USER_CANCELED" => Some("Turn canceled by user".into()),
                    "MAX_INVOCATIONS" | "MAX_FORCED_INVOCATIONS" => {
                        Some("Hit maximum invocation limit".into())
                    }
                    "MAX_TOKEN_BUDGET_EXCEEDED" => Some("Exceeded token budget".into()),
                    "ERROR" => Some("Turn stopped with error".into()),
                    _ => None,
                })
            });
            Some(CanonicalEvent::TurnFinished { ok, summary })
        }
        "StopFailure" | "Interrupt" | "session.error" => {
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
        "antigravity" | "agy" => "Antigravity".into(),
        "claude-code" | "claude" => "Claude Code".into(),
        "mcode" | "minimax-code" => "MiniMax Code".into(),
        "gemini-cli" | "gemini" => "Gemini CLI".into(),
        "cursor" => "Cursor".into(),
        "codex-cli" | "codex" => "Codex CLI".into(),
        "opencode" => "OpenCode".into(),
        "kimi-code" | "kimi" => "Kimi Code".into(),
        "zcode" => "ZCode".into(),
        "workbuddy" | "codebuddy" => "WorkBuddy".into(),
        "qoder" => "Qoder".into(),
        "qwen-code" | "qwen" => "Qwen Code".into(),
        "trae" | "trae-cn" => "Trae".into(),
        other => other.to_string(),
    }
}

/// Maximum number of ancestor hops inspected while resolving the owning agent host process.
const MAX_OWNER_HOPS: u32 = 8;

/// Normalize a process image path or name for wrapper detection
/// (`C:\Windows\System32\cmd.exe` -> `cmd`, `/bin/sh` -> `sh`).
fn normalize_process_name(raw: &str) -> String {
    let base = raw
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .trim()
        .to_ascii_lowercase();
    base.strip_suffix(".exe").unwrap_or(&base).to_string()
}

/// Short-lived launcher processes agents spawn around a hook command
/// (`cmd /c ...`, `/bin/sh -c ...`, `powershell -Command ...`).
fn is_shell_wrapper(raw_name: &str) -> bool {
    matches!(
        normalize_process_name(raw_name).as_str(),
        "sh" | "bash"
            | "zsh"
            | "dash"
            | "ash"
            | "ksh"
            | "mksh"
            | "fish"
            | "csh"
            | "tcsh"
            | "cmd"
            | "command"
            | "powershell"
            | "pwsh"
            | "env"
            | "nohup"
            | "nice"
            | "timeout"
            | "stdbuf"
            | "setsid"
    )
}

/// Read `(parent_pid, process_image_name)` for `pid`, or `None` when the OS lookup fails.
#[cfg(target_os = "windows")]
fn process_info(pid: u32) -> Option<(u32, String)> {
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

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(
            desired_access: u32,
            inherit_handle: i32,
            process_id: u32,
        ) -> *mut core::ffi::c_void;
        fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
        fn QueryFullProcessImageNameW(
            process_handle: *mut core::ffi::c_void,
            flags: u32,
            exe_name: *mut u16,
            size: *mut u32,
        ) -> i32;
    }

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }

        let mut pbi = ProcessBasicInformation {
            exit_status: 0,
            peb_base_address: core::ptr::null_mut(),
            affinity_mask: 0,
            base_priority: 0,
            unique_process_id: 0,
            inherited_from_unique_process_id: 0,
        };
        let mut ret_len: u32 = 0;
        let status = NtQueryInformationProcess(
            handle,
            0,
            (&raw mut pbi).cast(),
            core::mem::size_of::<ProcessBasicInformation>() as u32,
            &raw mut ret_len,
        );

        let mut name_buf = vec![0u16; 1024];
        let mut name_len = name_buf.len() as u32;
        let name_ok =
            QueryFullProcessImageNameW(handle, 0, name_buf.as_mut_ptr(), &raw mut name_len);
        CloseHandle(handle);

        if status != 0 || name_ok == 0 || name_len == 0 {
            return None;
        }

        let parent = u32::try_from(pbi.inherited_from_unique_process_id).ok()?;
        let end = (name_len as usize).min(name_buf.len());
        let name = String::from_utf16_lossy(&name_buf[..end]);
        Some((parent, name))
    }
}

/// Read `(parent_pid, process_name)` from `/proc` (no subprocess spawned).
#[cfg(target_os = "linux")]
fn process_info(pid: u32) -> Option<(u32, String)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // `comm` may contain spaces and parentheses; fields after the final ')' are stable.
    let after_comm = stat.rsplit_once(')')?.1;
    let mut fields = after_comm.split_whitespace();
    let _state = fields.next()?;
    let parent: u32 = fields.next()?.parse().ok()?;
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some((parent, name.to_string()))
}

/// Read `(parent_pid, process_name)` via `ps` (macOS / BSD have no `/proc`).
#[cfg(all(unix, not(target_os = "linux")))]
fn process_info(pid: u32) -> Option<(u32, String)> {
    let out = std::process::Command::new("ps")
        .args(["-o", "ppid=,comm=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().find(|line| !line.trim().is_empty())?;
    let mut parts = line.trim().splitn(2, char::is_whitespace);
    let parent: u32 = parts.next()?.trim().parse().ok()?;
    let name = parts.next()?.trim();
    if name.is_empty() {
        return None;
    }
    Some((parent, name.to_string()))
}

#[cfg(not(any(unix, target_os = "windows")))]
fn process_info(_pid: u32) -> Option<(u32, String)> {
    None
}

/// WSL2 interop bridge processes on Windows (`wslrelay.exe`, `wslhost.exe`, `wsl.exe`).
/// When a Linux agent inside WSL2 invokes `veil.exe hook`, the Windows daemon cannot observe the
/// Linux PID inside the VM, and `wslrelay.exe` exits immediately once the hook finishes — so we
/// stop walking and fall back to TTL-only card lifetime (`None`).
fn is_wsl_interop_bridge(raw_name: &str) -> bool {
    matches!(
        normalize_process_name(raw_name).as_str(),
        "wslrelay" | "wslhost" | "wsl"
    )
}

/// Resolve the owning agent host PID for a hook process.
///
/// Agents normally launch hook commands through a short-lived shell wrapper, so tying the card
/// to the immediate parent would let `StateHub::sweep_expired()` prune it as soon as the hook
/// returns. Walk up past known wrappers to the first non-wrapper ancestor instead.
///
/// Returns `None` (TTL-only card lifetime) whenever the chain cannot be classified or crosses a
/// WSL2 interop boundary, so a failed lookup or ephemeral relay can never prune a live card.
fn resolve_owner_pid_with<F>(start_pid: u32, info_of: F) -> Option<u32>
where
    F: Fn(u32) -> Option<(u32, String)>,
{
    // `info_of(pid)` yields `(parent_pid, name_of_pid)`, so the hook process itself is never
    // classified: start from its parent and walk up until an ancestor is not a wrapper.
    let (parent, _own_name) = info_of(start_pid)?;
    let mut pid = parent;
    for _ in 0..MAX_OWNER_HOPS {
        if pid <= 1 {
            return None;
        }
        let (next_parent, name) = info_of(pid)?;
        if is_wsl_interop_bridge(&name) {
            return None;
        }
        if !is_shell_wrapper(&name) {
            return Some(pid);
        }
        pid = next_parent;
    }
    None
}

fn resolve_owner_pid() -> Option<u32> {
    // When Windows `veil.exe` is invoked from WSL2 via interop, avoid unnecessary `OpenProcess` /
    // `NtQueryInformationProcess` ancestor walks that always terminate at `wslrelay`/`wslhost`.
    #[cfg(target_os = "windows")]
    if std::env::var_os("WSL_DISTRO_NAME").is_some() || std::env::var_os("WSL_INTEROP").is_some() {
        return None;
    }
    resolve_owner_pid_with(std::process::id(), process_info)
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
    let session_raw = str_field(
        payload,
        &[
            "session_id",
            "sessionId",
            "conversationId",
            "conversation_id",
            "thread-id",
            "generation_id",
        ],
    )
    .unwrap_or("default");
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

    let cwd_base = str_field(payload, &["cwd", "workspace"])
        .or_else(|| first_string_elem(payload, &["workspacePaths", "workspace_roots"]))
        .and_then(|p| {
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
    if let Some(model) = str_field(payload, &["model", "modelName"]) {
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
        CanonicalEvent::Thinking => vec![
            make_agent(AgentStatus::Running, "Thinking…".into(), false, 300),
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
                        value: json!({ "prefix": clean_source.to_uppercase(), "text": step, "tone": "accent" }),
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
                            "text": step,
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
            let mut stage_val = json!({
                "title": title,
                "badge": "ATTENTION",
                "tone": "warn",
                "priority": 100,
                "text": step,
                "spotlight": true,
                "pinned": true,
            });
            if let Some(project) = &cwd_base
                && let Some(obj) = stage_val.as_object_mut()
            {
                obj.insert("subtitle".into(), json!(project));
            }
            vec![
                make_agent(AgentStatus::WaitingAttention, step.clone(), true, 600),
                IpcRequest::PublishChannel {
                    entry: ChannelEntry {
                        namespace: "stage".into(),
                        key: attn_stage_key,
                        value: stage_val,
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

fn effective_owner_pid(owner_pid: Option<u32>) -> Option<u32> {
    match owner_pid {
        Some(0) => None,
        Some(pid) => Some(pid),
        None => resolve_owner_pid(),
    }
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub const WSL_FORWARDED_ENV: &str = "VEIL_WSL_FORWARDED";

#[cfg(any(target_os = "windows", test))]
fn is_wsl_unc_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    let lower = s.to_ascii_lowercase();
    lower.starts_with(r"\\wsl$\") || lower.starts_with(r"\\wsl.localhost\")
}

#[cfg(any(target_os = "windows", test))]
fn is_invoked_from_wsl_with<F>(
    start_pid: u32,
    env_wsl: bool,
    cwd_is_wsl: bool,
    forwarded: bool,
    allow_forwarded: bool,
    info_of: F,
) -> bool
where
    F: Fn(u32) -> Option<(u32, String)>,
{
    if allow_forwarded && forwarded {
        return false;
    }
    if env_wsl || cwd_is_wsl {
        return true;
    }
    let Some((mut pid, _)) = info_of(start_pid) else {
        return false;
    };
    let mut visited = Vec::with_capacity(4);
    for _ in 0..4 {
        if pid <= 1 || visited.contains(&pid) {
            return false;
        }
        visited.push(pid);
        let Some((next_parent, name)) = info_of(pid) else {
            return false;
        };
        if is_wsl_interop_bridge(&name) {
            return true;
        }
        pid = next_parent;
    }
    false
}

#[cfg(target_os = "windows")]
pub fn is_invoked_from_wsl(allow_forwarded: bool) -> bool {
    let env_wsl =
        std::env::var_os("WSL_DISTRO_NAME").is_some() || std::env::var_os("WSL_INTEROP").is_some();
    let cwd_is_wsl = std::env::current_dir()
        .map(|p| is_wsl_unc_path(&p))
        .unwrap_or(false);
    let forwarded = std::env::var(WSL_FORWARDED_ENV)
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    is_invoked_from_wsl_with(
        std::process::id(),
        env_wsl,
        cwd_is_wsl,
        forwarded,
        allow_forwarded,
        process_info,
    )
}

/// Returns `true` when running inside a Linux WSL2 distribution.
#[cfg(target_os = "linux")]
pub fn is_running_in_wsl() -> bool {
    if std::env::var_os("WSL_DISTRO_NAME").is_some() || std::env::var_os("WSL_INTEROP").is_some() {
        return true;
    }
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| {
            let lower = s.to_ascii_lowercase();
            lower.contains("microsoft") || lower.contains("wsl")
        })
        .unwrap_or(false)
}

#[cfg(any(target_os = "linux", test))]
const WSL_RUNTIME_FRESH_MS: u64 = 60_000;
#[cfg(any(target_os = "linux", test))]
const WSL_NEGATIVE_CACHE_MS: u64 = 15_000;
#[cfg(any(target_os = "linux", test))]
const WSL_DIR_CACHE_MS: u64 = 300_000;

#[cfg(any(target_os = "linux", test))]
fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
fn wsl_bridge_cache_path() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("VEIL_BRIDGE_CACHE") {
        return std::path::PathBuf::from(p);
    }
    std::env::temp_dir().join("veil-hook-bridge-wsl.json")
}

#[cfg(any(target_os = "linux", test))]
fn read_wsl_bridge_cache(cache_path: &Path) -> serde_json::Map<String, Value> {
    std::fs::read_to_string(cache_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

#[cfg(any(target_os = "linux", test))]
fn write_wsl_bridge_cache(cache_path: &Path, map: &serde_json::Map<String, Value>) {
    if let Ok(raw) = serde_json::to_vec(map) {
        let _ = std::fs::write(cache_path, raw);
    }
}

#[cfg(any(target_os = "linux", test))]
fn discover_wsl_windows_config_dir(
    cache: &mut serde_json::Map<String, Value>,
    now_ms: u64,
) -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("VEIL_CONFIG_DIR") {
        return Some(std::path::PathBuf::from(dir));
    }
    if let Some(inbox) = std::env::var_os("VEIL_INBOX_DIR") {
        return std::path::PathBuf::from(inbox)
            .parent()
            .map(Path::to_path_buf);
    }
    if let (Some(dir), Some(at)) = (
        cache.get("configDir").and_then(Value::as_str),
        cache.get("configDirAt").and_then(Value::as_u64),
    ) && now_ms.saturating_sub(at) < WSL_DIR_CACHE_MS
    {
        return Some(std::path::PathBuf::from(dir));
    }
    let users_dir = Path::new("/mnt/c/Users");
    let entries = std::fs::read_dir(users_dir).ok()?;
    for entry in entries.flatten() {
        let dir = entry
            .path()
            .join("AppData")
            .join("Roaming")
            .join("veil-rs")
            .join("veil")
            .join("config");
        if dir.join(RUNTIME_MARKER_FILE).is_file()
            || dir.join("daemon-exe.txt").is_file()
            || dir.join("config.toml").is_file()
        {
            cache.insert("configDir".into(), json!(dir.to_string_lossy()));
            cache.insert("configDirAt".into(), json!(now_ms));
            return Some(dir);
        }
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn deliver_wsl_inbox_batch_with(
    requests: Vec<IpcRequest>,
    token: Option<String>,
    config_dir_override: Option<&Path>,
    cache_path: &Path,
) -> bool {
    let filtered: Vec<IpcRequest> = requests
        .into_iter()
        .filter(is_allowed_inbox_request)
        .map(|mut req| {
            // Linux PIDs inside WSL2 live in a separate PID namespace from the Windows host;
            // sending them to Windows `veil-gui` causes `StateHub::sweep_expired()` to prune the
            // card within 1 second (or bind it to an unrelated Windows PID).
            if let IpcRequest::UpsertAgent { ref mut agent } = req {
                agent.owner_pid = None;
            }
            req
        })
        .collect();
    if filtered.is_empty() {
        return true;
    }

    let now_ms = now_epoch_ms();
    let explicit_inbox = std::env::var_os("VEIL_INBOX_DIR").map(std::path::PathBuf::from);
    let mut cache = read_wsl_bridge_cache(cache_path);

    if explicit_inbox.is_none()
        && config_dir_override.is_none()
        && let Some(down_until) = cache.get("daemonDownUntil").and_then(Value::as_u64)
        && now_ms < down_until
    {
        return false;
    }

    let config_dir = config_dir_override
        .map(Path::to_path_buf)
        .or_else(|| discover_wsl_windows_config_dir(&mut cache, now_ms));

    let Some(config_dir) = config_dir else {
        cache.insert(
            "daemonDownUntil".into(),
            json!(now_ms + WSL_NEGATIVE_CACHE_MS),
        );
        write_wsl_bridge_cache(cache_path, &cache);
        return false;
    };

    let marker_path = config_dir.join(RUNTIME_MARKER_FILE);
    let alive = std::fs::read_to_string(&marker_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("updated_at_ms").and_then(Value::as_u64))
        .is_some_and(|updated| {
            updated > 0 && now_ms.saturating_sub(updated) <= WSL_RUNTIME_FRESH_MS
        });

    if !alive {
        cache.insert(
            "daemonDownUntil".into(),
            json!(now_ms + WSL_NEGATIVE_CACHE_MS),
        );
        write_wsl_bridge_cache(cache_path, &cache);
        return false;
    }

    cache.remove("daemonDownUntil");
    write_wsl_bridge_cache(cache_path, &cache);

    let effective_token = token
        .filter(|t| !t.is_empty())
        .or_else(|| read_windows_config_auth_token(&config_dir));

    let inbox_dir = explicit_inbox.unwrap_or_else(|| config_dir.join(veil_ipc::INBOX_DIR_NAME));
    if std::fs::create_dir_all(&inbox_dir).is_err() {
        return false;
    }

    let batch = InboxBatch {
        version: PROTOCOL_VERSION,
        auth_token: effective_token,
        requests: filtered,
    };
    let Ok(bytes) = serde_json::to_vec(&batch) else {
        return false;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let stamp = format!("{now_ms}-{}-{nanos:09}", std::process::id());
    let tmp_path = inbox_dir.join(format!("{stamp}.tmp"));
    let final_path = inbox_dir.join(format!("{stamp}.json"));
    if std::fs::write(&tmp_path, bytes).is_err() {
        return false;
    }
    if std::fs::rename(&tmp_path, &final_path).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
        return false;
    }
    true
}

/// Read `[ipc].auth_token` from the Windows daemon's `config.toml` when no explicit token was passed.
#[cfg(any(target_os = "linux", test))]
fn read_windows_config_auth_token(config_dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(config_dir.join("config.toml")).ok()?;
    let val: toml::Value = toml::from_str(&raw).ok()?;
    val.get("ipc")?
        .get("auth_token")?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Convert a Windows path (`C:\Users\...`) to its WSL `/mnt/c/Users/...` equivalent.
#[cfg(any(target_os = "linux", test))]
fn win_path_to_wsl(win_path: &str) -> Option<std::path::PathBuf> {
    let trimmed = win_path.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = trimmed[3..].replace('\\', "/");
        return Some(std::path::PathBuf::from(format!("/mnt/{drive}/{rest}")));
    }
    None
}

#[cfg(target_os = "linux")]
fn wslpath_to_windows(s: &str) -> Option<String> {
    if !(s.starts_with('/') || s.starts_with("./") || s.starts_with("../")) {
        return None;
    }
    let res = std::process::Command::new("wslpath")
        .args(["-w", s])
        .output()
        .ok()?;
    if !res.status.success() {
        return None;
    }
    let converted = String::from_utf8_lossy(&res.stdout).trim().to_string();
    (!converted.is_empty()).then_some(converted)
}

#[cfg(target_os = "linux")]
fn translate_wsl_forward_args(raw_args: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    const PATH_FLAGS: [&str; 3] = ["--out", "-o", "--file"];
    let mut out = Vec::with_capacity(raw_args.len());
    let mut expect_path = false;
    for arg in raw_args {
        let Some(s) = arg.to_str() else {
            expect_path = false;
            out.push(arg);
            continue;
        };
        if expect_path {
            expect_path = false;
            out.push(wslpath_to_windows(s).map_or(arg.clone(), Into::into));
            continue;
        }
        if PATH_FLAGS.contains(&s) {
            expect_path = true;
            out.push(arg);
            continue;
        }
        // `--out=/tmp/x.png` / `--file=./card.json`
        if let Some((flag, value)) = s.split_once('=')
            && PATH_FLAGS.contains(&flag)
            && let Some(converted) = wslpath_to_windows(value)
        {
            out.push(format!("{flag}={converted}").into());
            continue;
        }
        out.push(arg);
    }
    out
}

/// Forward low-frequency interactive CLI commands (e.g. `veil status`, `veil panel push`,
/// `veil capture`) from native Linux `veil` inside WSL2 to the Windows `veil.exe` daemon CLI,
/// waiting synchronously without kill-on-timeout. Never used for `veil hook`.
#[cfg(target_os = "linux")]
pub fn try_forward_wsl_cli_command() -> Option<i32> {
    let mut cache = read_wsl_bridge_cache(&wsl_bridge_cache_path());
    let config_dir = discover_wsl_windows_config_dir(&mut cache, now_epoch_ms())?;

    let cli_win = std::fs::read_to_string(config_dir.join(RUNTIME_MARKER_FILE))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("cli_exe").and_then(Value::as_str).map(str::to_string))
        .or_else(|| {
            std::fs::read_to_string(config_dir.join("daemon-exe.txt"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })?;

    let wsl_exe = win_path_to_wsl(&cli_win)?;
    if !wsl_exe.is_file() {
        return None;
    }
    let args = translate_wsl_forward_args(std::env::args_os().skip(1).collect());
    let mut wslenv = std::env::var("WSLENV").unwrap_or_default();
    if !wslenv.split(':').any(|part| part == WSL_FORWARDED_ENV) {
        if !wslenv.is_empty() {
            wslenv.push(':');
        }
        wslenv.push_str(WSL_FORWARDED_ENV);
    }
    let status = std::process::Command::new(&wsl_exe)
        .args(args)
        .env(WSL_FORWARDED_ENV, "1")
        .env("WSLENV", wslenv)
        .status()
        .ok()?;
    Some(status.code().unwrap_or(1))
}

#[allow(clippy::too_many_arguments)]
pub async fn run_hook(
    pipe: &str,
    token: Option<String>,
    source: String,
    title: Option<String>,
    explicit_event: Option<String>,
    owner_pid: Option<u32>,
    stdout_json: bool,
    payload_arg: Option<String>,
) {
    // Defense-in-depth: `main()` already blocks WSL2 Interop before Tokio starts,
    // and we keep this check here too in case `run_hook` is called directly.
    #[cfg(target_os = "windows")]
    if is_invoked_from_wsl(false) {
        eprintln!(
            "[veil] Blocked: Windows veil.exe hook cannot be run from WSL2 (causes WSL2 Interop thread leaks). Install native Linux veil in WSL2 (`curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash -s -- --cli-only`) so hooks write directly to the Windows daemon Inbox."
        );
        if stdout_json {
            println!("{{}}");
        }
        return;
    }

    run_hook_inner(
        pipe,
        token,
        source,
        title,
        explicit_event,
        owner_pid,
        payload_arg,
    )
    .await;
    if stdout_json {
        println!("{{}}");
    }
}

async fn run_hook_inner(
    pipe: &str,
    token: Option<String>,
    source: String,
    title: Option<String>,
    explicit_event: Option<String>,
    owner_pid: Option<u32>,
    payload_arg: Option<String>,
) {
    let raw = match payload_arg {
        Some(arg) => arg,
        None => {
            let mut buf = String::new();
            if std::io::stdin().read_to_string(&mut buf).is_err() {
                return;
            }
            buf
        }
    };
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

    #[cfg(target_os = "linux")]
    let use_wsl_inbox = is_running_in_wsl() && !Path::new(&veil_ipc::endpoint_path(pipe)).exists();
    #[cfg(not(target_os = "linux"))]
    let use_wsl_inbox = false;

    // Never attach a Linux `/proc` PID when targeting the Windows daemon over WSL2 Inbox — the
    // Windows host cannot observe Linux VM PIDs and would prune the card on the very next 1s tick.
    let effective_pid = if use_wsl_inbox {
        None
    } else {
        effective_owner_pid(owner_pid)
    };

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

    // Inside WSL2, native Linux `veil hook` drops a single atomic JSON batch into the Windows
    // daemon's `inbox/` directory with a stopped-daemon circuit breaker (zero interop spawns).
    // If a local Linux daemon is running inside WSL (`install.sh --full` under WSLg), prefer its
    // socket instead, matching the CLI forwarding rule in `main()`.
    #[cfg(target_os = "linux")]
    if use_wsl_inbox {
        let _ = deliver_wsl_inbox_batch_with(requests, token, None, &wsl_bridge_cache_path());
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
    fn normalizes_and_detects_shell_wrappers() {
        assert_eq!(
            normalize_process_name(r"C:\Windows\System32\cmd.exe"),
            "cmd"
        );
        assert_eq!(normalize_process_name("/bin/sh"), "sh");
        assert_eq!(normalize_process_name("PowerShell.EXE"), "powershell");
        assert!(is_shell_wrapper("cmd.exe"));
        assert!(is_shell_wrapper("/bin/bash"));
        assert!(is_shell_wrapper("pwsh"));
        assert!(is_shell_wrapper("env"));
        assert!(!is_shell_wrapper("node"));
        assert!(!is_shell_wrapper("MiniMax Code.exe"));
        assert!(!is_shell_wrapper("claude"));
    }

    #[test]
    fn resolves_owner_pid_past_shell_wrappers() {
        // `info_of(pid)` = (parent_pid, name_of_pid):
        // hook veil(100) -> cmd(200) -> powershell(300) -> agent host node(400)
        let chain = |pid: u32| -> Option<(u32, String)> {
            match pid {
                100 => Some((200, "veil.exe".to_string())),
                200 => Some((300, r"C:\Windows\System32\cmd.exe".to_string())),
                300 => Some((400, "powershell.exe".to_string())),
                400 => Some((500, "node.exe".to_string())),
                _ => None,
            }
        };
        assert_eq!(resolve_owner_pid_with(100, chain), Some(400));

        // A non-wrapper immediate parent is returned as-is.
        let direct = |pid: u32| -> Option<(u32, String)> {
            match pid {
                100 => Some((200, "veil.exe".to_string())),
                200 => Some((300, "node.exe".to_string())),
                _ => None,
            }
        };
        assert_eq!(resolve_owner_pid_with(100, direct), Some(200));
    }

    #[test]
    fn owner_pid_falls_back_to_none_when_chain_is_unreadable() {
        // Immediate parent is a shell whose own parent cannot be inspected.
        let unreadable = |pid: u32| -> Option<(u32, String)> {
            match pid {
                100 => Some((200, "veil.exe".to_string())),
                200 => Some((300, "sh".to_string())),
                _ => None,
            }
        };
        assert_eq!(resolve_owner_pid_with(100, unreadable), None);

        // Chain that never leaves wrappers within the hop budget.
        let endless_shells =
            |pid: u32| -> Option<(u32, String)> { Some((pid + 1, "sh".to_string())) };
        assert_eq!(resolve_owner_pid_with(100, endless_shells), None);

        // Chain that reaches init / root.
        let to_init = |pid: u32| -> Option<(u32, String)> {
            match pid {
                100 => Some((200, "veil.exe".to_string())),
                _ => Some((1, "sh".to_string())),
            }
        };
        assert_eq!(resolve_owner_pid_with(100, to_init), None);

        // Unreadable hook process / immediate parent.
        let no_parent = |_pid: u32| -> Option<(u32, String)> { None };
        assert_eq!(resolve_owner_pid_with(100, no_parent), None);
    }

    #[test]
    fn resolves_owner_pid_on_current_os_without_panicking() {
        // Smoke test for the OS-specific lookup; `None` (TTL-only lifetime) is a valid outcome.
        let _ = resolve_owner_pid();
    }

    #[test]
    fn owner_pid_stops_at_wsl_interop_bridge_and_respects_zero_opt_out() {
        // Windows veil.exe launched via WSL2 interop: veil(100) -> wslrelay(200) -> wslhost(300)
        let wsl_chain = |pid: u32| -> Option<(u32, String)> {
            match pid {
                100 => Some((200, "veil.exe".to_string())),
                200 => Some((300, r"C:\Windows\System32\wslrelay.exe".to_string())),
                300 => Some((400, "wslhost.exe".to_string())),
                _ => None,
            }
        };
        assert_eq!(resolve_owner_pid_with(100, wsl_chain), None);
        assert_eq!(effective_owner_pid(Some(0)), None);
        assert_eq!(effective_owner_pid(Some(1234)), Some(1234));
    }

    #[test]
    fn maps_antigravity_lifecycle_and_emits_valid_terminal_and_stage_schemas() {
        let base_meta = json!({
            "conversationId": "ec33ebf9-0cba-4100-8142-c61503f6c587",
            "workspacePaths": ["/home/dev/veil"],
            "modelName": "gemini-3.1-pro",
            "cwd": "/home/dev/veil"
        });

        // 1. PreInvocation invocationNum=0 -> TurnStarted with lastUserInput + PushLog
        let mut pre0 = base_meta.clone();
        pre0["hookEventName"] = json!("PreInvocation");
        pre0["invocationNum"] = json!(0);
        pre0["lastUserInput"] = json!("Fix the failing unit test");
        let ev0 = map_to_canonical(&pre0, None).expect("pre0");
        assert_eq!(
            ev0,
            CanonicalEvent::TurnStarted {
                prompt: Some("Fix the failing unit test".into())
            }
        );
        let b0 = build_batch_requests("antigravity", "Antigravity", &pre0, &ev0, None);
        assert_eq!(b0.len(), 3);
        assert!(matches!(
            &b0[0],
            IpcRequest::UpsertAgent { agent }
                if agent.id == "antigravity-ec33ebf9-0cb"
                    && agent.title == "Antigravity · veil"
                    && agent.tags.contains(&"model:gemini-3.1-pro".to_string())
        ));

        // 2. PreInvocation invocationNum=2 -> quiet Thinking (no PushLog spam)
        let mut pre2 = base_meta.clone();
        pre2["hookEventName"] = json!("PreInvocation");
        pre2["invocationNum"] = json!(2);
        let ev2 = map_to_canonical(&pre2, None).expect("pre2");
        assert_eq!(ev2, CanonicalEvent::Thinking);
        let b2 = build_batch_requests("antigravity", "Antigravity", &pre2, &ev2, None);
        assert_eq!(b2.len(), 2);

        // 3. PreToolUse with Antigravity `toolCall` + PascalCase `CommandLine` -> terminal uses `text`
        let mut tool_start = base_meta.clone();
        tool_start["hookEventName"] = json!("PreToolUse");
        tool_start["toolCall"] = json!({
            "id": "toolu_01",
            "name": "run_command",
            "args": { "CommandLine": "cargo test --workspace" }
        });
        let ev_ts = map_to_canonical(&tool_start, None).expect("tool_start");
        assert_eq!(
            ev_ts,
            CanonicalEvent::ToolStarted {
                tool: "run_command".into(),
                detail: "run_command: cargo test --workspace".into(),
            }
        );
        let b_ts = build_batch_requests("antigravity", "Antigravity", &tool_start, &ev_ts, None);
        assert!(b_ts.iter().any(|r| matches!(
            r,
            IpcRequest::PublishChannel { entry }
                if entry.namespace == "terminal"
                    && entry.value.get("text").and_then(Value::as_str)
                        == Some("Running run_command: cargo test --workspace")
        )));

        // 4. PreToolUse `ask_question` -> ApprovalRequested with pinned stage spotlight + `text`
        let mut ask = base_meta.clone();
        ask["hookEventName"] = json!("PreToolUse");
        ask["toolCall"] = json!({
            "id": "toolu_02",
            "name": "ask_question",
            "args": {
                "questions": [{ "question": "Proceed with deployment?", "options": ["Yes", "No"] }]
            }
        });
        let ev_ask = map_to_canonical(&ask, None).expect("ask");
        assert!(matches!(
            &ev_ask,
            CanonicalEvent::ApprovalRequested { message: Some(m), .. }
                if m == "Proceed with deployment?"
        ));
        let b_ask = build_batch_requests("antigravity", "Antigravity", &ask, &ev_ask, None);
        assert!(b_ask.iter().any(|r| matches!(
            r,
            IpcRequest::PublishChannel { entry }
                if entry.namespace == "stage"
                    && entry.value.get("text").and_then(Value::as_str)
                        == Some("Awaiting approval: Proceed with deployment?")
                    && entry.value.get("spotlight").and_then(Value::as_bool) == Some(true)
                    && entry.value.get("pinned").and_then(Value::as_bool) == Some(true)
        )));

        // 5. PostToolUse with empty `"error": ""` is OK; non-empty error is failed
        let mut post_ok = base_meta.clone();
        post_ok["hookEventName"] = json!("PostToolUse");
        post_ok["toolCall"] = json!({ "id": "toolu_01", "name": "read_file", "args": { "Path": "/home/dev/veil/Cargo.toml" } });
        post_ok["error"] = json!("");
        let ev_po = map_to_canonical(&post_ok, None).expect("post_ok");
        assert_eq!(
            ev_po,
            CanonicalEvent::ToolFinished {
                tool: "read_file".into(),
                detail: "read_file: Cargo.toml".into(),
                ok: true,
            }
        );

        let mut post_err = post_ok.clone();
        post_err["error"] = json!("exit status 1");
        let ev_pe = map_to_canonical(&post_err, None).expect("post_err");
        assert!(matches!(
            ev_pe,
            CanonicalEvent::ToolFinished { ok: false, .. }
        ));

        // 6. Stop with NO_TOOL_CALL + empty error -> ok: true; USER_CANCELED / ERROR -> ok: false
        let mut stop_ok = base_meta.clone();
        stop_ok["hookEventName"] = json!("Stop");
        stop_ok["terminationReason"] = json!("NO_TOOL_CALL");
        stop_ok["error"] = json!("");
        assert_eq!(
            map_to_canonical(&stop_ok, None),
            Some(CanonicalEvent::TurnFinished {
                ok: true,
                summary: None,
            })
        );

        let mut stop_cancel = base_meta.clone();
        stop_cancel["hookEventName"] = json!("Stop");
        stop_cancel["terminationReason"] = json!("USER_CANCELED");
        stop_cancel["error"] = json!("");
        assert_eq!(
            map_to_canonical(&stop_cancel, None),
            Some(CanonicalEvent::TurnFinished {
                ok: false,
                summary: Some("Turn canceled by user".into()),
            })
        );

        let mut stop_err = base_meta;
        stop_err["hookEventName"] = json!("Stop");
        stop_err["terminationReason"] = json!("ERROR");
        stop_err["error"] = json!("model quota exceeded");
        assert_eq!(
            map_to_canonical(&stop_err, None),
            Some(CanonicalEvent::TurnFinished {
                ok: false,
                summary: Some("model quota exceeded".into()),
            })
        );
    }

    #[test]
    fn maps_codex_cursor_opencode_and_kimi_events() {
        let codex = json!({
            "type": "agent-turn-complete",
            "thread-id": "thr-999",
            "cwd": "/home/dev/app",
            "last-assistant-message": "All 12 tests green"
        });
        let ev = map_to_canonical(&codex, None).expect("codex");
        assert_eq!(
            ev,
            CanonicalEvent::TurnFinished {
                ok: true,
                summary: Some("All 12 tests green".into()),
            }
        );
        let batch = build_batch_requests("codex-cli", "Codex CLI", &codex, &ev, None);
        assert!(matches!(
            &batch[0],
            IpcRequest::UpsertAgent { agent } if agent.id == "codex-cli-thr-999"
        ));

        let cursor_shell = json!({
            "hook_event_name": "beforeShellExecution",
            "conversation_id": "cur-1",
            "command": "cargo check --workspace"
        });
        assert_eq!(
            map_to_canonical(&cursor_shell, None),
            Some(CanonicalEvent::ToolStarted {
                tool: "Shell".into(),
                detail: "Shell: cargo check --workspace".into(),
            })
        );

        let oc = json!({ "event": "session.idle", "session_id": "oc-1" });
        assert_eq!(
            map_to_canonical(&oc, None),
            Some(CanonicalEvent::TurnFinished {
                ok: true,
                summary: None
            })
        );

        let kimi = json!({ "hook_event_name": "TurnStarted", "prompt": "Refactor API" });
        assert_eq!(
            map_to_canonical(&kimi, None),
            Some(CanonicalEvent::TurnStarted {
                prompt: Some("Refactor API".into())
            })
        );
    }

    #[test]
    fn windows_hook_guard_detects_wsl_interop_ancestors_and_env() {
        let wsl_chain = |pid: u32| -> Option<(u32, String)> {
            match pid {
                100 => Some((200, "veil.exe".into())),
                200 => Some((300, r"C:\Windows\System32\wslrelay.exe".into())),
                300 => Some((400, "wslhost.exe".into())),
                _ => None,
            }
        };
        assert!(is_invoked_from_wsl_with(
            100, false, false, false, true, wsl_chain
        ));
        assert!(is_invoked_from_wsl_with(
            100,
            true,
            false,
            false,
            true,
            |_| None
        ));
        assert!(is_invoked_from_wsl_with(
            100,
            false,
            true,
            false,
            true,
            |_| None
        ));
        // Forwarded low-frequency CLI commands are allowed when allow_forwarded=true...
        assert!(!is_invoked_from_wsl_with(
            100, false, false, true, true, wsl_chain
        ));
        // ...but `veil.exe hook` (allow_forwarded=false) is ALWAYS blocked from WSL2.
        assert!(is_invoked_from_wsl_with(
            100, false, false, true, false, wsl_chain
        ));
        assert!(is_wsl_unc_path(Path::new(r"\\wsl$\Ubuntu\home\dev")));
        assert!(is_wsl_unc_path(Path::new(
            r"\\wsl.localhost\Ubuntu\home\dev"
        )));
        assert!(!is_wsl_unc_path(Path::new(r"C:\Users\dev")));

        let native_chain = |pid: u32| -> Option<(u32, String)> {
            match pid {
                100 => Some((200, "veil.exe".into())),
                200 => Some((300, "cmd.exe".into())),
                300 => Some((400, "claude.exe".into())),
                _ => None,
            }
        };
        assert!(!is_invoked_from_wsl_with(
            100,
            false,
            false,
            false,
            true,
            native_chain
        ));
    }

    #[test]
    fn wsl_inbox_delivery_writes_atomic_batch_and_trips_circuit_breaker_when_stopped() {
        let dir = std::env::temp_dir().join(format!(
            "veil-hook-wsl-test-{}-{}",
            std::process::id(),
            now_epoch_ms()
        ));
        let cache_file = dir.join("bridge-cache.json");
        let cfg_dir = dir.join("cfg");
        let inbox_dir = cfg_dir.join("inbox");
        std::fs::create_dir_all(&inbox_dir).unwrap();

        let payload = json!({ "hook_event_name": "SessionStart", "session_id": "s1" });
        let ev = map_to_canonical(&payload, None).unwrap();
        let reqs = build_batch_requests("claude-code", "Claude Code", &payload, &ev, Some(80_149));

        // 1. No daemon-runtime.json -> returns false, writes 0 inbox files, records backoff.
        assert!(!deliver_wsl_inbox_batch_with(
            reqs.clone(),
            None,
            Some(&cfg_dir),
            &cache_file
        ));
        assert_eq!(std::fs::read_dir(&inbox_dir).unwrap().count(), 0);
        let cache = read_wsl_bridge_cache(&cache_file);
        assert!(
            cache
                .get("daemonDownUntil")
                .and_then(Value::as_u64)
                .is_some()
        );

        // 2. Fresh daemon-runtime.json + Windows config.toml auth_token -> writes 1 atomic .json
        // file (0 .tmp) carrying the Windows auth_token, and clears backoff.
        std::fs::write(
            cfg_dir.join("config.toml"),
            "[ipc]\nauth_token = \"win-secret-token\"\n",
        )
        .unwrap();
        veil_ipc::write_runtime_marker(&cfg_dir, "0.9.1", None).unwrap();
        assert!(deliver_wsl_inbox_batch_with(
            reqs,
            None,
            Some(&cfg_dir),
            &cache_file
        ));
        let files: Vec<_> = std::fs::read_dir(&inbox_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].extension().and_then(|s| s.to_str()), Some("json"));
        let written: InboxBatch =
            serde_json::from_slice(&std::fs::read(&files[0]).unwrap()).unwrap();
        assert_eq!(written.auth_token.as_deref(), Some("win-secret-token"));
        assert!(
            written.requests.iter().any(|r| matches!(
                r,
                IpcRequest::UpsertAgent { agent } if agent.owner_pid.is_none()
            )),
            "WSL2 inbox delivery must strip Linux owner_pid so Windows never prunes live cards"
        );
        assert_eq!(
            win_path_to_wsl(r"C:\Users\dev\veil.exe"),
            Some(std::path::PathBuf::from("/mnt/c/Users/dev/veil.exe"))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
