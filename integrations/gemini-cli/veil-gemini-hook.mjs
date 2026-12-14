#!/usr/bin/env node
/**
 * Official Veil Agent-Side Hook Reporter for Gemini CLI.
 * Zero dependencies (Node.js 18+), fail-open, always prints `{}` to stdout as required by Gemini CLI.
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

function truncate(str, max = 100) {
  if (!str) return "";
  const clean = String(str).replace(/\s+/g, " ").trim();
  return clean.length > max ? `${clean.slice(0, max - 1)}…` : clean;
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
  if (!raw) {
    process.stdout.write("{}\n");
    return;
  }

  let ev;
  try {
    ev = JSON.parse(raw);
  } catch {
    process.stdout.write("{}\n");
    return;
  }

  const sessionId = String(ev.session_id || "default").slice(0, 24);
  const agentId = `gemini-${sessionId}`;
  const project = ev.cwd ? path.basename(String(ev.cwd)) : "session";
  const title = `Gemini CLI · ${project}`;
  const eventName = String(ev.hook_event_name || "");

  if (eventName === "SessionEnd") {
    await Promise.all([
      postJson("/api/v1/rpc", { type: "remove_agent", id: agentId }),
      postJson("/api/v1/rpc", { type: "remove_channel", namespace: "stage", key: agentId }),
      postJson("/api/v1/rpc", { type: "remove_channel", namespace: "notice", key: agentId }),
    ]);
    process.stdout.write("{}\n");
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
      step = "Session ready";
      break;
    case "BeforeAgent":
      step = ev.prompt ? `Prompt: ${truncate(ev.prompt, 84)}` : "Thinking on prompt...";
      break;
    case "BeforeTool":
      step = `Running ${ev.tool_name || "tool"}`;
      break;
    case "AfterTool":
      step = `Completed ${ev.tool_name || "tool"} · continuing`;
      break;
    case "Notification":
      status = "waiting_attention";
      pinned = true;
      step = truncate(ev.message || "Awaiting user approval", 90);
      logLevel = "warn";
      logMessage = `${title}: ${step}`;
      break;
    case "AfterAgent":
      status = "done";
      progress = 100.0;
      step = "Turn complete";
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
    source: "gemini-cli",
    status,
    step,
    tags: ["gemini-cli", project].filter(Boolean),
    ttl_secs: status === "running" ? 300 : null,
    pinned,
  };
  if (progress !== null) payload.progress = progress;

  const tasks = [postJson("/api/v1/agents", payload)];
  if (logLevel && logMessage) {
    tasks.push(
      postJson("/api/v1/logs", {
        source: "gemini-cli",
        level: logLevel,
        message: logMessage,
      }),
    );
  }
  if (eventName === "BeforeTool" || eventName === "Notification") {
    const seq = String(Math.floor(Date.now() / 100) % 100000).padStart(5, "0");
    tasks.push(
      postJson("/api/v1/channels", {
        namespace: "terminal",
        key: `gemini-${seq}`,
        ttl_secs: 300,
        value: {
          prefix: `gemini/${project}`,
          text: step,
          tone: status === "waiting_attention" ? "warn" : "info",
        },
      }),
    );
  }
  if (status === "waiting_attention") {
    tasks.push(
      postJson("/api/v1/stage", {
        key: agentId,
        title: `${title} · NEEDS INPUT`,
        subtitle: "gemini-cli · approval required",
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
        value: { text: `${title}: ${step}`, tag: "GEMINI CLI", tone: "warn" },
      }),
    );
  } else if (status === "done") {
    tasks.push(
      postJson("/api/v1/stage", {
        key: agentId,
        title: `${title} · COMPLETE`,
        subtitle: "gemini-cli · turn finished",
        text: step,
        badge: "DONE",
        tone: "success",
        priority: 10,
        ttl_secs: 240,
      }),
    );
  }
  await Promise.all(tasks);

  // Gemini CLI requires valid JSON on stdout.
  process.stdout.write("{}\n");
}

main().catch(() => {
  process.stdout.write("{}\n");
});
