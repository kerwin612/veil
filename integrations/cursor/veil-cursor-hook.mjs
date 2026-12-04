#!/usr/bin/env node
/**
 * Official Veil Agent-Side Hook Reporter for Cursor Agent Hooks (`~/.cursor/hooks.json`).
 * Zero dependencies (Node.js 18+), fail-open, always prints `{}` to stdout.
 */

import path from "node:path";

const VEIL_URL = (process.env.VEIL_HTTP_URL || "http://127.0.0.1:17420").replace(/\/$/, "");
const VEIL_TOKEN = process.env.VEIL_AUTH_TOKEN || "";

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
    // Fail-open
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

  const convId = String(ev.conversation_id || ev.generation_id || "default").slice(0, 24);
  const agentId = `cursor-${convId}`;
  const root = Array.isArray(ev.workspace_roots) && ev.workspace_roots[0] ? ev.workspace_roots[0] : ev.cwd;
  const project = root ? path.basename(String(root)) : "workspace";
  const title = `Cursor Agent · ${project}`;
  const eventName = String(ev.hook_event_name || "");

  let status = "running";
  let step = "Working...";
  let progress = null;
  let logLevel = null;
  let logMessage = null;

  switch (eventName) {
    case "beforeSubmitPrompt":
      step = ev.prompt ? `Prompt: ${truncate(ev.prompt, 84)}` : "Starting agent turn...";
      break;
    case "beforeShellExecution":
      step = `Shell: ${truncate(ev.command || "command", 80)}`;
      break;
    case "preToolUse":
      step = `Running ${ev.tool_name || "tool"}`;
      break;
    case "postToolUse":
      step = `Finished ${ev.tool_name || "tool"}`;
      break;
    case "stop":
      status = ev.status === "error" ? "failed" : "done";
      progress = status === "done" ? 100.0 : null;
      step = status === "failed" ? "Agent stopped with error" : "Agent turn completed";
      logLevel = status === "failed" ? "error" : "success";
      logMessage = `${title}: ${step}`;
      break;
    default:
      step = eventName ? `Event: ${eventName}` : "Active";
      break;
  }

  const payload = {
    id: agentId,
    title,
    source: "cursor",
    status,
    step,
    tags: ["cursor", project].filter(Boolean),
    ttl_secs: status === "running" ? 300 : null,
    pinned: status === "failed",
  };
  if (progress !== null) payload.progress = progress;

  await postJson("/api/v1/agents", payload);
  if (logLevel && logMessage) {
    await postJson("/api/v1/logs", {
      source: "cursor",
      level: logLevel,
      message: logMessage,
    });
  }

  process.stdout.write("{}\n");
}

main().catch(() => {
  process.stdout.write("{}\n");
});
