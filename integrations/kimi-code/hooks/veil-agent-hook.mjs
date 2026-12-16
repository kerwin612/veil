#!/usr/bin/env node
/**
 * Universal Veil Agent-Side Hook Reporter for Claude-compatible & domestic AI coding agents
 * (Kimi Code, ZCode, WorkBuddy / CodeBuddy, Qoder, Qwen Code, Trae, etc.).
 *
 * Usage:
 *   node veil-agent-hook.mjs --source qoder --title "Qoder"
 *
 * Zero dependencies (Node.js 18+), fail-open, <800ms timeout, WSL2 Interop fallback.
 */

import { execFile } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const RUNTIME_FRESH_MS = 60_000;
const NEGATIVE_CACHE_MS = 15_000;
const DIR_CACHE_MS = 300_000;
let cachedVeilCli;

function getCacheFilePath() {
  if (process.env.VEIL_BRIDGE_CACHE) return process.env.VEIL_BRIDGE_CACHE;
  const tag = process.env.WSL_DISTRO_NAME ? "wsl" : process.platform;
  return path.join(os.tmpdir(), `veil-hook-bridge-${tag}.json`);
}

function readBridgeCache() {
  try {
    return JSON.parse(fs.readFileSync(getCacheFilePath(), "utf8"));
  } catch {
    return {};
  }
}

function writeBridgeCache(data) {
  try {
    fs.writeFileSync(getCacheFilePath(), JSON.stringify(data), "utf8");
  } catch {
    // Ignore cache write errors
  }
}

function discoverConfigDir(cache) {
  if (process.env.VEIL_CONFIG_DIR) return process.env.VEIL_CONFIG_DIR;
  if (process.env.VEIL_INBOX_DIR) return path.dirname(process.env.VEIL_INBOX_DIR);
  const now = Date.now();
  if (cache.configDir && cache.configDirAt && now - cache.configDirAt < DIR_CACHE_MS) {
    return cache.configDir;
  }
  let found = null;
  if (process.env.WSL_DISTRO_NAME) {
    try {
      for (const user of fs.readdirSync("/mnt/c/Users")) {
        const dir = `/mnt/c/Users/${user}/AppData/Roaming/veil-rs/veil/config`;
        if (
          fs.existsSync(path.join(dir, "daemon-runtime.json")) ||
          fs.existsSync(path.join(dir, "daemon-exe.txt")) ||
          fs.existsSync(path.join(dir, "config.toml"))
        ) {
          found = dir;
          break;
        }
      }
    } catch {
      // Ignore
    }
  } else if (process.platform === "win32") {
    const appData = process.env.APPDATA || "";
    if (appData) found = path.join(appData, "veil-rs", "veil", "config");
  } else if (process.platform === "darwin") {
    found = path.join(os.homedir(), "Library", "Application Support", "veil-rs", "veil", "config");
  } else {
    const xdg = process.env.XDG_CONFIG_HOME || path.join(os.homedir(), ".config");
    found = path.join(xdg, "veil-rs", "veil");
  }
  if (found) {
    cache.configDir = found;
    cache.configDirAt = now;
  }
  return found;
}

function checkRuntimeMarker(configDir) {
  if (!configDir) return { alive: false, inboxDir: null, markerFound: false };
  const explicitInbox = process.env.VEIL_INBOX_DIR || null;
  const markerPath = path.join(configDir, "daemon-runtime.json");
  try {
    if (fs.existsSync(markerPath)) {
      const m = JSON.parse(fs.readFileSync(markerPath, "utf8"));
      const updated = Number(m?.updated_at_ms || 0);
      const alive = updated > 0 && Date.now() - updated <= RUNTIME_FRESH_MS;
      const inboxDir = explicitInbox || path.join(configDir, "inbox");
      return { alive, inboxDir, markerFound: true };
    }
  } catch {
    // Ignore malformed marker
  }
  return { alive: false, inboxDir: explicitInbox, markerFound: false };
}

function toInboxRequest(endpoint, body) {
  if (!body || typeof body !== "object") return null;
  if (endpoint === "/api/v1/agents" && body.id && body.title) {
    return {
      type: "upsert_agent",
      agent: {
        id: String(body.id),
        title: String(body.title),
        source: body.source ? String(body.source) : null,
        status: String(body.status || "running"),
        progress: body.progress !== undefined && body.progress !== null ? Number(body.progress) : null,
        step: body.step ? String(body.step) : null,
        tags: Array.isArray(body.tags) ? body.tags.map(String) : [],
        ttl_secs: body.ttl_secs !== undefined && body.ttl_secs !== null ? Number(body.ttl_secs) : null,
        pinned: Boolean(body.pinned),
      },
    };
  }
  if (endpoint === "/api/v1/logs" && body.message) {
    return {
      type: "push_log",
      entry: {
        source: String(body.source || "agent"),
        level: String(body.level || "info"),
        message: String(body.message),
      },
    };
  }
  if (endpoint === "/api/v1/channels" && body.namespace && body.key) {
    return {
      type: "publish_channel",
      entry: {
        namespace: String(body.namespace),
        key: String(body.key),
        value: body.value ?? "",
        ttl_secs: body.ttl_secs !== undefined && body.ttl_secs !== null ? Number(body.ttl_secs) : null,
      },
    };
  }
  if (endpoint === "/api/v1/stage" && body.key) {
    const { key, ttl_secs, ...rest } = body;
    return {
      type: "publish_channel",
      entry: {
        namespace: "stage",
        key: String(key),
        value: rest,
        ttl_secs: ttl_secs !== undefined && ttl_secs !== null ? Number(ttl_secs) : null,
      },
    };
  }
  if (endpoint === "/api/v1/rpc" && body.type === "remove_agent" && body.id) {
    return { type: "remove_agent", id: String(body.id) };
  }
  if (endpoint === "/api/v1/rpc" && body.type === "remove_channel" && body.namespace && body.key) {
    return {
      type: "remove_channel",
      namespace: String(body.namespace),
      key: String(body.key),
    };
  }
  return null;
}

function writeInboxBatch(inboxDir, ops) {
  const requests = ops.map((op) => toInboxRequest(op.endpoint, op.body)).filter(Boolean);
  if (!requests.length) return true;
  const veilToken = process.env.VEIL_AUTH_TOKEN || "";
  try {
    fs.mkdirSync(inboxDir, { recursive: true });
    const payload = JSON.stringify({
      version: 1,
      auth_token: veilToken || null,
      requests,
    });
    const stamp = `${Date.now()}-${process.pid}-${Math.random().toString(36).slice(2, 8)}`;
    const tmpPath = path.join(inboxDir, `${stamp}.tmp`);
    const finalPath = path.join(inboxDir, `${stamp}.json`);
    fs.writeFileSync(tmpPath, payload, "utf8");
    fs.renameSync(tmpPath, finalPath);
    return true;
  } catch {
    return false;
  }
}

function findVeilCli(configDir) {
  if (cachedVeilCli !== undefined) return cachedVeilCli;
  if (process.env.VEIL_EXE && fs.existsSync(process.env.VEIL_EXE)) {
    cachedVeilCli = process.env.VEIL_EXE;
    return cachedVeilCli;
  }
  if (process.env.WSL_DISTRO_NAME) {
    try {
      const marker = configDir ? path.join(configDir, "daemon-exe.txt") : null;
      if (marker && fs.existsSync(marker)) {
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
      // Ignore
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

function parseArgs() {
  const args = process.argv.slice(2);
  let source = process.env.VEIL_AGENT_SOURCE || "agent";
  let title = process.env.VEIL_AGENT_TITLE || "AI Agent";
  for (let i = 0; i < args.length; i++) {
    if (args[i] === "--source" && args[i + 1]) source = args[++i];
    else if (args[i] === "--title" && args[i + 1]) title = args[++i];
  }
  const cleanSource = String(source).trim().toLowerCase().replace(/[^a-z0-9_-]/g, "-") || "agent";
  return { source: cleanSource, displayTitle: String(title).trim() || cleanSource };
}

function pushViaCliIpc(endpoint, body, configDir) {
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
  if (!args) return Promise.resolve(true);
  return new Promise((resolve) => {
    execFile(findVeilCli(configDir), args, { timeout: 1500, windowsHide: true }, (err) => resolve(!err));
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

function op(endpoint, body) {
  return { endpoint, body };
}

async function postHttpOne(endpoint, body) {
  const veilUrl = (process.env.VEIL_HTTP_URL || "http://127.0.0.1:17420").replace(/\/$/, "");
  const veilToken = process.env.VEIL_AUTH_TOKEN || "";
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 500);
  try {
    const headers = { "Content-Type": "application/json" };
    if (veilToken) headers["Authorization"] = `Bearer ${veilToken}`;
    const res = await fetch(`${veilUrl}${endpoint}`, {
      method: "POST",
      headers,
      body: JSON.stringify(body),
      signal: controller.signal,
    });
    return res.ok;
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
  }
}

async function dispatchOperations(ops) {
  if (!ops.length) return;
  const isWsl = Boolean(process.env.WSL_DISTRO_NAME);
  const explicitHttp = Boolean(process.env.VEIL_HTTP_URL);
  const cache = readBridgeCache();
  const now = Date.now();

  const tryHttp = explicitHttp || (!isWsl && (!cache.httpDownUntil || now >= cache.httpDownUntil));
  if (tryHttp) {
    const firstOk = await postHttpOne(ops[0].endpoint, ops[0].body);
    if (firstOk) {
      await Promise.all(ops.slice(1).map((item) => postHttpOne(item.endpoint, item.body)));
      return;
    }
    if (!explicitHttp) {
      cache.httpDownUntil = now + NEGATIVE_CACHE_MS;
      writeBridgeCache(cache);
    }
  }

  if (!process.env.VEIL_INBOX_DIR && cache.daemonDownUntil && now < cache.daemonDownUntil) {
    return;
  }

  const configDir = discoverConfigDir(cache);
  const runtime = checkRuntimeMarker(configDir);
  if (runtime.alive && runtime.inboxDir) {
    delete cache.daemonDownUntil;
    writeBridgeCache(cache);
    if (writeInboxBatch(runtime.inboxDir, ops)) {
      return;
    }
  } else {
    cache.daemonDownUntil = now + NEGATIVE_CACHE_MS;
    writeBridgeCache(cache);
    if (isWsl && process.env.VEIL_FORCE_WSL_INTEROP !== "1") {
      return;
    }
    if (runtime.markerFound) {
      return;
    }
  }

  if (isWsl && process.env.VEIL_FORCE_WSL_INTEROP !== "1") {
    return;
  }
  for (const item of ops) {
    const ok = await pushViaCliIpc(item.endpoint, item.body, configDir);
    if (!ok) {
      cache.daemonDownUntil = Date.now() + NEGATIVE_CACHE_MS;
      writeBridgeCache(cache);
      break;
    }
  }
}

async function readStdin() {
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  return Buffer.concat(chunks).toString("utf8").trim();
}

async function main() {
  const { source, displayTitle } = parseArgs();
  const raw = await readStdin();
  if (!raw) return;

  let ev;
  try {
    ev = JSON.parse(raw);
  } catch {
    return;
  }

  const sessionId = String(ev.session_id || ev.sessionId || ev.conversation_id || "default").slice(0, 24);
  const agentId = `${source}-${sessionId}`;
  const cwd = ev.cwd || ev.workspace || ev.working_directory || "";
  const project = cwd ? path.basename(String(cwd)) : "session";
  const title = `${displayTitle} · ${project}`;
  const eventName = String(ev.hook_event_name || ev.hookEventName || ev.event || "");
  const toolName = ev.tool_name || ev.toolName || "";
  const toolInput = ev.tool_input || ev.toolInput || ev.arguments || null;
  const toolSummary = summarizeTool(toolName, toolInput);

  if (eventName === "SessionEnd") {
    await dispatchOperations([
      op("/api/v1/rpc", { type: "remove_agent", id: agentId }),
      op("/api/v1/rpc", { type: "remove_channel", namespace: "stage", key: agentId }),
      op("/api/v1/rpc", { type: "remove_channel", namespace: "notice", key: agentId }),
      op("/api/v1/rpc", { type: "remove_channel", namespace: "terminal", key: agentId }),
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
    case "TurnStarted":
    case "TaskStarted":
      status = "running";
      step = ev.prompt ? `Prompt: ${truncate(ev.prompt, 84)}` : "Reasoning on user prompt...";
      break;
    case "SubagentStart": {
      status = "running";
      const subLabel = truncate(ev.subagent_name || ev.agent_type || ev.description || ev.prompt || "", 72);
      step = subLabel ? `Subagent running: ${subLabel}` : "Subagent task running...";
      break;
    }
    case "PreToolUse":
      if (toolName === "AskUserQuestion") {
        status = "waiting_attention";
        step = "Waiting for your answer";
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
      step = `Tool error (${toolName || "tool"}): ${truncate(ev.error || "failed", 72)}`;
      logLevel = "warn";
      logMessage = `${title} hit tool error in ${toolName || "tool"}`;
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
      const ntype = String(ev.notification_type || ev.type || "");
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
      } else if (/task\.completed|complete|finished|done/i.test(`${ntype} ${msg}`)) {
        status = "done";
        progress = 100.0;
      }
      step = msg;
      break;
    }
    case "SubagentStop": {
      status = "running";
      const subLabel = truncate(ev.subagent_name || ev.agent_type || "", 56);
      step = subLabel ? `Subagent finished (${subLabel}) · continuing` : "Subagent task finished · continuing";
      break;
    }
    case "Stop":
      status = "done";
      progress = 100.0;
      step = truncate(
        ev.response_text ||
          ev.last_assistant_message ||
          ev.response_preview ||
          ev.response ||
          "Turn complete · awaiting next prompt",
        110,
      );
      logLevel = "success";
      logMessage = `${title} finished turn`;
      break;
    case "Interrupt":
    case "StopFailure":
      status = "failed";
      step = eventName === "Interrupt" ? "Interrupted by user" : "Turn stopped with failure";
      logLevel = "warn";
      logMessage = `${title}: ${step}`;
      break;
    default:
      step = eventName ? `Event: ${eventName}` : "Active";
      break;
  }

  const payload = {
    id: agentId,
    title,
    source,
    status,
    step,
    tags: [source, project].filter(Boolean),
    ttl_secs: status === "running" ? 300 : null,
    pinned,
  };
  if (progress !== null) payload.progress = progress;

  const tasks = [op("/api/v1/agents", payload)];

  if (logLevel && logMessage) {
    tasks.push(
      op("/api/v1/logs", {
        source,
        level: logLevel,
        message: logMessage,
      }),
    );
  }

  if (eventName === "PreToolUse" || eventName === "PostToolUseFailure" || eventName === "PermissionRequest") {
    const tone = eventName === "PostToolUseFailure" ? "danger" : eventName === "PermissionRequest" ? "warn" : "info";
    tasks.push(
      op("/api/v1/channels", {
        namespace: "terminal",
        key: agentId,
        value: {
          prefix: source,
          text: truncate(step, 96),
          tone,
        },
        ttl_secs: 240,
      }),
    );
  }

  if (eventName === "PermissionResult" || eventName === "PostToolUse" || eventName === "UserPromptSubmit") {
    tasks.push(
      op("/api/v1/rpc", { type: "remove_channel", namespace: "stage", key: agentId }),
      op("/api/v1/rpc", { type: "remove_channel", namespace: "notice", key: agentId }),
    );
  }

  if (status === "waiting_attention" || status === "done") {
    tasks.push(
      op("/api/v1/stage", {
        key: agentId,
        title: status === "waiting_attention" ? `${displayTitle} Needs Approval` : `${displayTitle} Turn Complete`,
        subtitle: project,
        text: step,
        badge: status === "waiting_attention" ? "ATTENTION" : "DONE",
        tone: status === "waiting_attention" ? "warn" : "success",
        priority: status === "waiting_attention" ? 30 : 10,
        spotlight: status === "waiting_attention",
        ttl_secs: 240,
      }),
    );
  }

  await dispatchOperations(tasks);
}

main().catch(() => {});
