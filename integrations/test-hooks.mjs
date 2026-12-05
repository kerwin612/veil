#!/usr/bin/env node
/**
 * Self-contained live verification test for all Veil Agent-Side Integrations.
 * Spins up a temporary loopback HTTP server mimicking Veil's `/api/v1/*` endpoints
 * and feeds realistic event payloads into each hook script.
 */

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const received = [];

const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (chunk) => {
    body += chunk;
  });
  req.on("end", () => {
    received.push({ url: req.url, body: body ? JSON.parse(body) : null });
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ ok: true }));
  });
});

await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address();
const env = { ...process.env, VEIL_HTTP_URL: `http://127.0.0.1:${port}` };

try {
  const claudeHook = path.join(__dirname, "claude-code", "hooks", "veil-claude-hook.mjs");
  const geminiHook = path.join(__dirname, "gemini-cli", "veil-gemini-hook.mjs");
  const cursorHook = path.join(__dirname, "cursor", "veil-cursor-hook.mjs");
  const codexHook = path.join(__dirname, "codex-cli", "veil-codex-notify.mjs");

  // 1. Claude Code lifecycle: PreToolUse -> PermissionRequest -> Stop -> SessionEnd
  execFileSync("node", [claudeHook], {
    env,
    input: JSON.stringify({
      session_id: "s1",
      cwd: "C:/work/veil",
      hook_event_name: "PreToolUse",
      tool_name: "Bash",
      tool_input: { command: "cargo test --workspace" },
    }),
  });
  execFileSync("node", [claudeHook], {
    env,
    input: JSON.stringify({
      session_id: "s1",
      cwd: "C:/work/veil",
      hook_event_name: "PermissionRequest",
      tool_name: "Bash",
      tool_input: { command: "git push origin main" },
    }),
  });
  execFileSync("node", [claudeHook], {
    env,
    input: JSON.stringify({ session_id: "s1", cwd: "C:/work/veil", hook_event_name: "Stop" }),
  });
  execFileSync("node", [claudeHook], {
    env,
    input: JSON.stringify({ session_id: "s1", cwd: "C:/work/veil", hook_event_name: "SessionEnd" }),
  });

  // 2. Gemini CLI Notification (must print `{}` on stdout)
  const gemOut = execFileSync("node", [geminiHook], {
    env,
    input: JSON.stringify({
      session_id: "g1",
      cwd: "C:/work/veil",
      hook_event_name: "Notification",
      message: "Approve shell command?",
    }),
  })
    .toString()
    .trim();
  assert.equal(gemOut, "{}", "Gemini hook must emit valid empty JSON object");

  // 3. Cursor Agent hook (must print `{}` on stdout)
  const curOut = execFileSync("node", [cursorHook], {
    env,
    input: JSON.stringify({
      conversation_id: "c1",
      workspace_roots: ["C:/work/veil"],
      hook_event_name: "beforeShellExecution",
      command: "npm test",
    }),
  })
    .toString()
    .trim();
  assert.equal(curOut, "{}", "Cursor hook must emit valid empty JSON object");

  // 4. Codex CLI notify hook
  execFileSync(
    "node",
    [
      codexHook,
      JSON.stringify({
        "thread-id": "x1",
        cwd: "C:/work/veil",
        type: "agent-turn-complete",
        "last-assistant-message": "All tests pass!",
      }),
    ],
    { env },
  );

  // 5. OpenCode plugin module import & event dispatch
  process.env.VEIL_HTTP_URL = env.VEIL_HTTP_URL;
  const { VeilTelemetryPlugin } = await import("./opencode/veil-opencode-plugin.js");
  const oc = await VeilTelemetryPlugin({ directory: "C:/work/veil" });
  await oc["tool.execute.before"]({ sessionID: "oc1", tool: "edit" });
  await oc.event({
    event: {
      type: "permission.asked",
      properties: { sessionID: "oc1", title: "Allow bash?" },
    },
  });
  await oc.event({ event: { type: "session.idle", properties: { sessionID: "oc1" } } });

  const agentStates = received
    .filter((r) => r.url === "/api/v1/agents")
    .map((r) => `${r.body.id}:${r.body.status}`);
  const rpcs = received
    .filter((r) => r.url === "/api/v1/rpc")
    .map((r) => `${r.body.type}:${r.body.id || `${r.body.namespace}/${r.body.key}`}`);
  const stageKeys = received
    .filter((r) => r.url === "/api/v1/stage")
    .map((r) => `${r.body.key}:${r.body.badge}`);
  const channelNamespaces = received
    .filter((r) => r.url === "/api/v1/channels")
    .map((r) => r.body.namespace);

  assert.ok(agentStates.includes("claude-s1:running"));
  assert.ok(agentStates.includes("claude-s1:waiting_attention"));
  assert.ok(agentStates.includes("claude-s1:done"));
  assert.ok(rpcs.includes("remove_agent:claude-s1"));
  assert.ok(rpcs.includes("remove_channel:stage/claude-s1"));
  assert.ok(stageKeys.includes("claude-s1:ATTENTION"));
  assert.ok(stageKeys.includes("claude-s1:DONE"));
  assert.ok(stageKeys.includes("gemini-g1:ATTENTION"));
  assert.ok(stageKeys.includes("codex-x1:DONE"));
  assert.ok(stageKeys.includes("opencode-oc1:ATTENTION"));
  assert.ok(channelNamespaces.includes("terminal"));
  assert.ok(channelNamespaces.includes("notice"));
  assert.ok(agentStates.includes("gemini-g1:waiting_attention"));
  assert.ok(agentStates.includes("cursor-c1:running"));
  assert.ok(agentStates.includes("codex-x1:done"));
  assert.ok(agentStates.includes("opencode-oc1:running"));
  assert.ok(agentStates.includes("opencode-oc1:waiting_attention"));
  assert.ok(agentStates.includes("opencode-oc1:done"));

  console.log("PASS: All 5 Agent-Side Integrations (agents + live stage + terminal + notice) verified!", {
    totalEvents: received.length,
    stageCount: stageKeys.length,
    terminalCount: channelNamespaces.filter((n) => n === "terminal").length,
    noticeCount: channelNamespaces.filter((n) => n === "notice").length,
  });
} finally {
  server.close();
}
