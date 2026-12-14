#!/usr/bin/env node
/**
 * Official Veil Agent-Side Hook Reporter for Claude Code.
 * Zero dependencies (Node.js 18+), fail-open, <800ms timeout.
 *
 * Reads Claude Code's native hook JSON payload from stdin and pushes rich
 * session progress (`running`, `waiting_attention`, `done`, `failed`) to Veil.
 */

import { execFile } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const VEIL_URL = (process.env.VEIL_HTTP_URL || "http://127.0.0.1:17420").replace(/\/$/, "");
const VEIL_TOKEN = process.env.VEIL_AUTH_TOKEN || "";
let cachedVeilCli;

function findVeilCli() {
  if (cachedVeilCli !== undefined) return cachedVeilCli;
  if (process.env.VEIL_EXE && fs.existsSync(process.env.VEIL_EXE)) {
    cachedVeilCli = process.env.VEIL_EXE;
    return cachedVeilCli;
  }
  if (process.env.WSL_DISTRO_NAME) {
    try {
      for (const user of fs.readdirSync("/mnt/c/Users")) {
        const marker = `/mnt/c/Users/${user}/AppData/Roaming/veil-rs/veil/config/daemon-exe.txt`;
        if (!fs.existsSync(marker)) continue;
        const winPath = fs.readFileSync(marker, "utf8").trim();
        const m = /^([A-Za-z]):[\\/](.+)$/.exec(winPath);
        if (m) {
          const wslPath = `/mnt/${m[1].toLowerCase()}/${m[2].replace(/\\/g, "/")}`;
          if (fs.existsSync(wslPath)) {
            cachedVeilCli = wslPath;
            return cachedVeilCli;
          }
        }
      }
    } catch {
      // Ignore filesystem scan errors
    }
    cachedVeilCli = "veil.exe";
    return cachedVeilCli;
  }
  if (process.platform === "win32") {
    const appData = process.env.APPDATA || "";
    const localAppData = process.env.LOCALAPPDATA || "";
    try {
      const marker = path.join(appData, "veil-rs", "veil", "config", "daemon-exe.txt");
      if (fs.existsSync(marker)) {
        const p = fs.readFileSync(marker, "utf8").trim();
        if (p && fs.existsSync(p)) {
          cachedVeilCli = p;
          return cachedVeilCli;
        }
      }
    } catch {
      // Ignore
    }
    const defaultExe = path.join(localAppData, "Veil", "veil.exe");
    cachedVeilCli = fs.existsSync(defaultExe) ? defaultExe : "veil.exe";
    return cachedVeilCli;
  }
  const home = os.homedir();
  const candidates =
    process.platform === "darwin"
      ? [
          "/Applications/Veil.app/Contents/MacOS/veil",
          path.join(home, ".local", "bin", "veil"),
          "/usr/local/bin/veil",
        ]
      : [
          path.join(home, ".local", "bin", "veil"),
          path.join(home, ".local", "share", "veil", "veil"),
          "/usr/local/bin/veil",
        ];
  for (const c of candidates) {
    if (fs.existsSync(c)) {
      cachedVeilCli = c;
      return cachedVeilCli;
    }
  }
  cachedVeilCli = "veil";
  return cachedVeilCli;
}

function pushViaCliIpc(endpoint, body) {
  let args = null;
  if (endpoint === "/api/v1/agents" && body?.id && body?.title) {
    const cliStatus = body.status === "waiting_attention" ? "waiting" : (body.status || "running");
    args = ["report", "--id", String(body.id), "--title", String(body.title), "--status", String(cliStatus)];
    if (body.progress !== undefined && body.progress !== null) args.push("--progress", String(body.progress));
    if (body.step) args.push("--step", String(body.step));
    if (body.source) args.push("--source", String(body.source));
    if (Array.isArray(body.tags)) {
      for (const t of body.tags) args.push("--tag", String(t));
    }
    if (body.ttl_secs !== undefined && body.ttl_secs !== null) args.push("--ttl", String(body.ttl_secs));
    if (body.pinned) args.push("--pin");
  } else if (endpoint === "/api/v1/logs" && body?.message) {
    args = ["log", "--source", String(body.source || "agent"), "--level", String(body.level || "info"), "--", String(body.message)];
  } else if (endpoint === "/api/v1/channels" && body?.namespace && body?.key) {
    args = ["channel", "publish", String(body.namespace), String(body.key), JSON.stringify(body.value ?? "")];
    if (body.ttl_secs !== undefined && body.ttl_secs !== null) args.push("--ttl", String(body.ttl_secs));
  } else if (endpoint === "/api/v1/stage" && body?.key) {
    const { key, ttl_secs, ...rest } = body;
    args = ["channel", "publish", "stage", String(key), JSON.stringify(rest)];
    if (ttl_secs !== undefined && ttl_secs !== null) args.push("--ttl", String(ttl_secs));
  } else if (endpoint === "/api/v1/rpc" && body?.type === "remove_agent" && body?.id) {
    args = ["agent", "remove", String(body.id)];
  } else if (endpoint === "/api/v1/rpc" && body?.type === "remove_channel" && body?.namespace && body?.key) {
    args = ["channel", "remove", String(body.namespace), String(body.key)];
  }
  if (!args) return Promise.resolve();
  return new Promise((resolve) => {
    execFile(findVeilCli(), args, { timeout: 1500, windowsHide: true }, () => resolve());
  });
}

function truncate(str, max = 110) {
  if (!str) return "";
  const clean = String(str).replace(/\s+/g, " ").trim();
  return clean.length > max ? `${clean.slice(0, max - 1)}…` : clean;
}

function summarizeTool(toolName, toolInput) {
  const name = toolName || "Tool";
  if (!toolInput || typeof toolInput !== "object") return name;
  if (toolInput.command) return `${name}: ${truncate(toolInput.command, 72)}`;
  if (toolInput.file_path) return `${name}: ${path.basename(String(toolInput.file_path))}`;
  if (toolInput.path) return `${name}: ${path.basename(String(toolInput.path))}`;
  if (toolInput.pattern) return `${name}: ${truncate(toolInput.pattern, 60)}`;
  if (toolInput.url) return `${name}: ${truncate(toolInput.url, 60)}`;
  if (toolInput.description) return `${name}: ${truncate(toolInput.description, 72)}`;
  return name;
}

async function postJson(endpoint, body) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 800);
  try {
    const headers = { "Content-Type": "application/json" };
    if (VEIL_TOKEN) headers["Authorization"] = `Bearer ${VEIL_TOKEN}`;
    await fetch(`${VEIL_URL}${endpoint}`, {
      method: "POST",
      headers,
      body: JSON.stringify(body),
      signal: controller.signal,
    });
  } catch {
    // `http-gateway` is opt-in since v0.8.0 (and unreachable in WSL2 NAT mode);
    // fall back transparently to Veil's native local IPC CLI on all platforms.
    await pushViaCliIpc(endpoint, body);
  } finally {
    clearTimeout(timer);
  }
}

async function readStdin() {
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  return Buffer.concat(chunks).toString("utf8").trim();
}

async function main() {
  const raw = await readStdin();
  if (!raw) return;

  let ev;
  try {
    ev = JSON.parse(raw);
  } catch {
    return;
  }

  const sessionId = String(ev.session_id || "default").slice(0, 24);
  const agentId = `claude-${sessionId}`;
  const project = ev.cwd ? path.basename(String(ev.cwd)) : "session";
  const title = `Claude Code · ${project}`;
  const eventName = String(ev.hook_event_name || "");
  const toolSummary = summarizeTool(ev.tool_name, ev.tool_input);

  if (eventName === "SessionEnd") {
    await Promise.all([
      postJson("/api/v1/rpc", { type: "remove_agent", id: agentId }),
      postJson("/api/v1/rpc", { type: "remove_channel", namespace: "stage", key: agentId }),
      postJson("/api/v1/rpc", { type: "remove_channel", namespace: "notice", key: agentId }),
    ]);
    return;
  }

  let status = "running";
  let step = "Working...";
  let progress = null;
  let pinned = false;
  let logLevel = null;
  let logMessage = null;

  switch (eventName) {
    case "SessionStart":
      status = "running";
      step = "Session initialized · ready";
      break;
    case "UserPromptSubmit":
      status = "running";
      step = ev.prompt ? `Prompt: ${truncate(ev.prompt, 84)}` : "Reasoning on user prompt...";
      break;
    case "PreToolUse":
      if (ev.tool_name === "AskUserQuestion") {
        status = "waiting_attention";
        step = "Waiting for your answer (AskUserQuestion)";
        pinned = true;
        logLevel = "warn";
        logMessage = `${title} is waiting for your input`;
      } else {
        status = "running";
        step = `Running ${toolSummary}`;
      }
      break;
    case "PostToolUse":
      status = "running";
      step = `Finished ${toolSummary} · analyzing`;
      break;
    case "PostToolUseFailure":
      status = "running";
      step = `Tool error (${ev.tool_name || "tool"}): ${truncate(ev.error || "failed", 72)}`;
      logLevel = "warn";
      logMessage = `${title} hit tool error in ${ev.tool_name || "tool"}`;
      break;
    case "PermissionRequest":
      status = "waiting_attention";
      step = `Awaiting approval: ${toolSummary}`;
      pinned = true;
      logLevel = "warn";
      logMessage = `${title} needs approval for ${toolSummary}`;
      break;
    case "PermissionResult": {
      status = "running";
      const denied =
        ev.approved === false ||
        /deny|denied|reject|cancel/i.test(String(ev.decision || ev.result || ""));
      step = denied ? "Permission denied · adjusting plan" : "Permission approved · continuing";
      break;
    }
    case "Notification": {
      const ntype = String(ev.notification_type || "");
      const msg = truncate(ev.message || ev.title || "Needs your attention", 90);
      if (
        ntype === "permission_prompt" ||
        ntype === "idle_prompt" ||
        ntype === "elicitation_dialog" ||
        /permission|approv|waiting|input/i.test(msg)
      ) {
        status = "waiting_attention";
        pinned = true;
        logLevel = "warn";
        logMessage = `${title}: ${msg}`;
      }
      step = msg;
      break;
    }
    case "SubagentStop":
      status = "running";
      step = "Subagent task finished · continuing";
      break;
    case "Stop":
      status = "done";
      progress = 100.0;
      step = truncate(ev.response_text || "Turn complete · awaiting next prompt", 110);
      logLevel = "success";
      logMessage = `${title} finished turn`;
      break;
    default:
      step = eventName ? `Event: ${eventName}` : "Active";
      break;
  }

  const payload = {
    id: agentId,
    title,
    source: "claude-code",
    status,
    step,
    tags: ["claude-code", project].filter(Boolean),
    ttl_secs: status === "running" ? 300 : null,
    pinned,
  };
  if (progress !== null) payload.progress = progress;

  const tasks = [postJson("/api/v1/agents", payload)];

  if (logLevel && logMessage) {
    tasks.push(
      postJson("/api/v1/logs", {
        source: "claude-code",
        level: logLevel,
        message: logMessage,
      }),
    );
  }

  // Live Agent Console stream (`custom/terminal/*`) on active tool execution & errors
  if (eventName === "PreToolUse" || eventName === "PostToolUseFailure" || eventName === "PermissionRequest") {
    const seq = String(Math.floor(Date.now() / 100) % 100000).padStart(5, "0");
    tasks.push(
      postJson("/api/v1/channels", {
        namespace: "terminal",
        key: `claude-${seq}`,
        ttl_secs: 300,
        value: {
          prefix: `claude/${project}`,
          text: step,
          tone: status === "waiting_attention" ? "warn" : eventName === "PostToolUseFailure" ? "danger" : "info",
        },
      }),
    );
  }

  if (eventName === "PermissionResult") {
    tasks.push(
      postJson("/api/v1/rpc", { type: "remove_channel", namespace: "stage", key: agentId }),
      postJson("/api/v1/rpc", { type: "remove_channel", namespace: "notice", key: agentId }),
    );
  }

  // Live Stage Spotlight & multi-source Notice on WaitingAttention or Turn Complete
  if (status === "waiting_attention") {
    tasks.push(
      postJson("/api/v1/stage", {
        key: agentId,
        title: `${title} · NEEDS INPUT`,
        subtitle: "claude-code · waiting for approval",
        text: step,
        badge: "ATTENTION",
        tone: "warn",
        priority: 25,
        spotlight: true,
        ttl_secs: 600,
      }),
      postJson("/api/v1/channels", {
        namespace: "notice",
        key: agentId,
        ttl_secs: 600,
        value: { text: `${title}: ${step}`, tag: "CLAUDE CODE", tone: "warn" },
      }),
    );
  } else if (status === "done") {
    tasks.push(
      postJson("/api/v1/stage", {
        key: agentId,
        title: `${title} · COMPLETE`,
        subtitle: "claude-code · turn finished",
        text: step,
        badge: "DONE",
        tone: "success",
        priority: 10,
        ttl_secs: 240,
      }),
    );
  }

  await Promise.all(tasks);
}

main().catch(() => {});
