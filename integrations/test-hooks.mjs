#!/usr/bin/env node
/**
 * Self-contained live verification test for all Veil Agent-Side Integrations.
 * Spins up a temporary loopback HTTP server mimicking Veil's `/api/v1/*` endpoints
 * and feeds realistic event payloads into each hook script.
 */

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

function runHook(scriptArgs, { env, input } = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, scriptArgs, {
      env,
      stdio: ["pipe", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (d) => {
      stdout += d;
    });
    child.stderr.on("data", (d) => {
      stderr += d;
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve(stdout);
      else reject(new Error(`Hook exited ${code}: ${stderr}`));
    });
    if (input !== undefined) child.stdin.write(input);
    child.stdin.end();
  });
}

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
  const universalHook = path.join(__dirname, "shared", "veil-agent-hook.mjs");

  // 1. Claude Code lifecycle: PreToolUse -> PermissionRequest -> Stop -> SessionEnd
  await runHook([claudeHook], {
    env,
    input: JSON.stringify({
      session_id: "s1",
      cwd: "C:/work/veil",
      hook_event_name: "PreToolUse",
      tool_name: "Bash",
      tool_input: { command: "cargo test --workspace" },
    }),
  });
  await runHook([claudeHook], {
    env,
    input: JSON.stringify({
      session_id: "s1",
      cwd: "C:/work/veil",
      hook_event_name: "PermissionRequest",
      tool_name: "Bash",
      tool_input: { command: "git push origin main" },
    }),
  });
  await runHook([claudeHook], {
    env,
    input: JSON.stringify({ session_id: "s1", cwd: "C:/work/veil", hook_event_name: "Stop" }),
  });
  await runHook([claudeHook], {
    env,
    input: JSON.stringify({ session_id: "s1", cwd: "C:/work/veil", hook_event_name: "SessionEnd" }),
  });

  // 2. Gemini CLI Notification (must print `{}` on stdout)
  const gemOut = (
    await runHook([geminiHook], {
      env,
      input: JSON.stringify({
        session_id: "g1",
        cwd: "C:/work/veil",
        hook_event_name: "Notification",
        message: "Approve shell command?",
      }),
    })
  ).trim();
  assert.equal(gemOut, "{}", "Gemini hook must emit valid empty JSON object");

  // 3. Cursor Agent hook (must print `{}` on stdout)
  const curOut = (
    await runHook([cursorHook], {
      env,
      input: JSON.stringify({
        conversation_id: "c1",
        workspace_roots: ["C:/work/veil"],
        hook_event_name: "beforeShellExecution",
        command: "npm test",
      }),
    })
  ).trim();
  assert.equal(curOut, "{}", "Cursor hook must emit valid empty JSON object");

  // 4. Codex CLI notify hook
  await runHook(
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

  // 6. Universal hook (Kimi Code / ZCode / WorkBuddy / Qoder / Qwen Code / Trae)
  await runHook([universalHook, "--source", "kimi-code", "--title", "Kimi Code"], {
    env,
    input: JSON.stringify({
      session_id: "k1",
      cwd: "C:/work/veil",
      hook_event_name: "PreToolUse",
      tool_name: "Shell",
      tool_input: { command: "cargo test" },
    }),
  });
  await runHook([universalHook, "--source", "qoder", "--title", "Qoder"], {
    env,
    input: JSON.stringify({
      session_id: "q1",
      cwd: "C:/work/veil",
      hook_event_name: "Notification",
      message: "Approve migration script?",
    }),
  });
  await runHook([universalHook, "--source", "zcode", "--title", "ZCode"], {
    env,
    input: JSON.stringify({
      session_id: "z1",
      cwd: "C:/work/veil",
      hook_event_name: "Stop",
    }),
  });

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
  assert.ok(agentStates.includes("kimi-code-k1:running"));
  assert.ok(agentStates.includes("qoder-q1:waiting_attention"));
  assert.ok(agentStates.includes("zcode-z1:done"));
  assert.ok(stageKeys.includes("qoder-q1:ATTENTION"));
  assert.ok(stageKeys.includes("zcode-z1:DONE"));

  console.log("PASS: All Agent-Side Integrations (Claude, Gemini, Cursor, Codex, OpenCode + Universal Kimi/Qoder/ZCode) verified!", {
    totalEvents: received.length,
    stageCount: stageKeys.length,
    terminalCount: channelNamespaces.filter((n) => n === "terminal").length,
    noticeCount: channelNamespaces.filter((n) => n === "notice").length,
  });
} finally {
  server.close();
}
