#!/usr/bin/env node
/**
 * Official Veil Agent-Side Notify Reporter for OpenAI Codex CLI.
 * Wired via `~/.codex/config.toml`:
 *   notify = ["node", "/path/to/veil-codex-notify.mjs"]
 *
 * Codex CLI passes the JSON event payload as `process.argv[2]`.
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

async function main() {
  const raw = process.argv[2] || "";
  if (!raw) return;

  let ev;
  try {
    ev = JSON.parse(raw);
  } catch {
    return;
  }

  const threadId = String(ev["thread-id"] || ev.session_id || "default").slice(0, 24);
  const agentId = `codex-${threadId}`;
  const project = ev.cwd ? path.basename(String(ev.cwd)) : "session";
  const title = `Codex CLI · ${project}`;
  const evType = String(ev.type || "");

  let status = "running";
  let progress = null;
  let pinned = false;
  let step = truncate(ev["last-assistant-message"] || ev.message || "Active", 95);
  let logLevel = null;

  if (evType === "agent-turn-complete") {
    status = "done";
    progress = 100.0;
    step = step || "Turn complete";
    logLevel = "success";
  } else if (/approv|permission|input/i.test(evType)) {
    status = "waiting_attention";
    pinned = true;
    step = step || "Waiting for approval";
    logLevel = "warn";
  } else if (/error|fail/i.test(evType)) {
    status = "failed";
    pinned = true;
    logLevel = "error";
  }

  const payload = {
    id: agentId,
    title,
    source: "codex-cli",
    status,
    step,
    tags: ["codex-cli", project].filter(Boolean),
    ttl_secs: status === "running" ? 300 : null,
    pinned,
  };
  if (progress !== null) payload.progress = progress;

  await postJson("/api/v1/agents", payload);
  if (logLevel) {
    await postJson("/api/v1/logs", {
      source: "codex-cli",
      level: logLevel,
      message: `${title}: ${step}`,
    });
  }
}

main().catch(() => {});
