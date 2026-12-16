#!/usr/bin/env node
/**
 * Self-contained live verification test for all Veil Agent-Side Integrations.
 * Spins up a temporary loopback HTTP server mimicking Veil's `/api/v1/*` endpoints
 * and feeds realistic event payloads into each hook script.
 */

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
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
  const kimiPluginDir = path.join(__dirname, "kimi-code");
  const kimiHook = path.join(kimiPluginDir, "hooks", "veil-agent-hook.mjs");
  const zcodeMarketDir = path.join(__dirname, "zcode");
  const zcodePluginDir = path.join(zcodeMarketDir, "veil-telemetry");
  const zcodeHook = path.join(zcodePluginDir, "hooks", "veil-agent-hook.mjs");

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

  // 6. Native Kimi Code plugin + universal hooks for other domestic agents
  await runHook([kimiHook, "--source", "kimi-code", "--title", "Kimi Code"], {
    env,
    input: JSON.stringify({
      session_id: "k1",
      cwd: "C:/work/veil",
      hook_event_name: "PreToolUse",
      tool_name: "Shell",
      tool_input: { command: "cargo test" },
    }),
  });
  await runHook([kimiHook, "--source", "kimi-code", "--title", "Kimi Code"], {
    env,
    input: JSON.stringify({
      session_id: "k1",
      cwd: "C:/work/veil",
      hook_event_name: "PermissionRequest",
      tool_name: "Bash",
      tool_input: { command: "git push origin main" },
    }),
  });
  await runHook([kimiHook, "--source", "kimi-code", "--title", "Kimi Code"], {
    env,
    input: JSON.stringify({
      session_id: "k1",
      cwd: "C:/work/veil",
      hook_event_name: "PermissionResult",
      approved: true,
    }),
  });
  await runHook([kimiHook, "--source", "kimi-code", "--title", "Kimi Code"], {
    env,
    input: JSON.stringify({
      session_id: "k1",
      cwd: "C:/work/veil",
      hook_event_name: "SubagentStart",
      subagent_name: "code-reviewer",
    }),
  });
  await runHook([kimiHook, "--source", "kimi-code", "--title", "Kimi Code"], {
    env,
    input: JSON.stringify({
      session_id: "k1",
      cwd: "C:/work/veil",
      hook_event_name: "SubagentStop",
      subagent_name: "code-reviewer",
    }),
  });
  await runHook([kimiHook, "--source", "kimi-code", "--title", "Kimi Code"], {
    env,
    input: JSON.stringify({
      session_id: "k1",
      cwd: "C:/work/veil",
      hook_event_name: "Stop",
      response_text: "All Kimi tests passed",
    }),
  });
  await runHook([kimiHook, "--source", "kimi-code", "--title", "Kimi Code"], {
    env,
    input: JSON.stringify({ session_id: "k1", cwd: "C:/work/veil", hook_event_name: "SessionEnd" }),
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
  await runHook([zcodeHook, "--source", "zcode", "--title", "ZCode"], {
    env,
    input: JSON.stringify({
      session_id: "z1",
      cwd: "C:/work/veil",
      hook_event_name: "PermissionRequest",
      tool_name: "Bash",
      tool_input: { command: "cargo test" },
    }),
  });
  await runHook([zcodeHook, "--source", "zcode", "--title", "ZCode"], {
    env,
    input: JSON.stringify({
      session_id: "z1",
      cwd: "C:/work/veil",
      hook_event_name: "PostToolUse",
      tool_name: "Bash",
      tool_input: { command: "cargo test" },
    }),
  });
  await runHook([zcodeHook, "--source", "zcode", "--title", "ZCode"], {
    env,
    input: JSON.stringify({
      session_id: "z1",
      cwd: "C:/work/veil",
      hook_event_name: "Stop",
      response_preview: "ZCode build verified",
    }),
  });

  const kimiManifest = JSON.parse(fs.readFileSync(path.join(kimiPluginDir, "kimi.plugin.json"), "utf8"));
  assert.equal(kimiManifest.name, "veil-telemetry");
  assert.equal(kimiManifest.skills, "./skills/");
  assert.ok(fs.existsSync(path.join(kimiPluginDir, "skills", "veil", "SKILL.md")));
  assert.deepEqual(
    fs.readFileSync(kimiHook, "utf8"),
    fs.readFileSync(universalHook, "utf8"),
    "Native Kimi plugin reporter must stay in sync with the shared reporter",
  );
  assert.deepEqual(
    fs.readFileSync(path.join(kimiPluginDir, "skills", "veil", "SKILL.md"), "utf8"),
    fs.readFileSync(path.join(__dirname, "skills", "veil", "SKILL.md"), "utf8"),
    "Native Kimi plugin SKILL.md must stay in sync with the canonical Veil SKILL.md",
  );
  const requiredKimiEvents = [
    "SessionStart", "UserPromptSubmit", "TurnStarted", "PreToolUse", "PostToolUse",
    "PostToolUseFailure", "PermissionRequest", "PermissionResult", "Notification", "TaskStarted",
    "SubagentStart", "SubagentStop", "Stop", "StopFailure", "Interrupt", "SessionEnd",
  ];
  assert.deepEqual(kimiManifest.hooks.map((hook) => hook.event), requiredKimiEvents);
  for (const hook of kimiManifest.hooks) {
    assert.equal(hook.timeout, 3);
    assert.ok(hook.command.includes("node ./hooks/veil-agent-hook.mjs"));
  }

  const installerHome = fs.mkdtempSync(path.join(os.tmpdir(), "veil-kimi-installer-"));
  try {
    fs.mkdirSync(path.join(installerHome, ".kimi-code"), { recursive: true });
    fs.writeFileSync(
      path.join(installerHome, ".kimi-code", "config.toml"),
      'default_model = "test"\n\n[[hooks]]\nevent = "PreToolUse"\ncommand = "existing-hook"\n',
    );
    const installerEnv = { ...env, HOME: installerHome, USERPROFILE: installerHome };
    await runHook([path.join(__dirname, "install.mjs"), "--agent", "kimi-code"], { env: installerEnv });
    await runHook([path.join(__dirname, "install.mjs"), "--agent", "kimi-code"], { env: installerEnv });
    const installedConfig = fs.readFileSync(path.join(installerHome, ".kimi-code", "config.toml"), "utf8");
    assert.ok(installedConfig.includes('command = "existing-hook"'));
    assert.equal((installedConfig.match(/\[\[hooks\]\]/g) || []).length, requiredKimiEvents.length + 1);
    const installedBlocks = installedConfig.split(/\n(?=\[\[hooks\]\])/);
    for (const event of requiredKimiEvents) {
      assert.equal(installedBlocks.filter((block) =>
        block.includes("veil-agent-hook.mjs") && new RegExp(`event\\s*=\\s*"${event}"`).test(block),
      ).length, 1);
    }
    assert.ok(fs.existsSync(path.join(installerHome, ".veil", "integrations", "kimi-code", "veil-agent-hook.mjs")));

    // Verify native plugin detection avoids duplicate TOML hook installation by default
    const nativePluginHome = fs.mkdtempSync(path.join(os.tmpdir(), "veil-kimi-native-guard-"));
    try {
      const nativeDir = path.join(nativePluginHome, ".kimi-code", "plugins", "veil-telemetry");
      fs.mkdirSync(nativeDir, { recursive: true });
      fs.writeFileSync(path.join(nativeDir, "kimi.plugin.json"), '{"name":"veil-telemetry"}\n');
      const guardEnv = { ...env, HOME: nativePluginHome, USERPROFILE: nativePluginHome };
      await runHook([path.join(__dirname, "install.mjs"), "--agent", "kimi-code"], { env: guardEnv });
      assert.equal(
        fs.existsSync(path.join(nativePluginHome, ".kimi-code", "config.toml")),
        false,
        "Installer must skip TOML hooks when native veil-telemetry plugin is already installed",
      );
    } finally {
      fs.rmSync(nativePluginHome, { recursive: true, force: true });
    }
    // Verify managed plugin detection (`plugins/managed/veil-telemetry`) also skips TOML hooks
    // and cleans up any legacy duplicate Veil [[hooks]] blocks in config.toml.
    const managedPluginHome = fs.mkdtempSync(path.join(os.tmpdir(), "veil-kimi-managed-guard-"));
    try {
      const managedDir = path.join(managedPluginHome, ".kimi-code", "plugins", "managed", "veil-telemetry");
      fs.mkdirSync(managedDir, { recursive: true });
      fs.writeFileSync(path.join(managedDir, "kimi.plugin.json"), '{"name":"veil-telemetry"}\n');
      const cfgPath = path.join(managedPluginHome, ".kimi-code", "config.toml");
      fs.writeFileSync(
        cfgPath,
        'default_model = "test"\n\n[[hooks]]\nevent = "PreToolUse"\ncommand = "user-custom-hook"\n\n# Veil live session telemetry\n[[hooks]]\nevent = "PreToolUse"\ncommand = "node \\"/tmp/veil-agent-hook.mjs\\" --source kimi-code"\ntimeout = 3\n',
      );
      const managedEnv = { ...env, HOME: managedPluginHome, USERPROFILE: managedPluginHome };
      await runHook([path.join(__dirname, "install.mjs"), "--agent", "kimi-code"], { env: managedEnv });
      const cleanedCfg = fs.readFileSync(cfgPath, "utf8");
      assert.ok(cleanedCfg.includes('command = "user-custom-hook"'), "Non-Veil Kimi hooks must be preserved");
      assert.equal(
        cleanedCfg.includes("veil-agent-hook.mjs"),
        false,
        "Installer must remove duplicate Veil TOML hooks when managed veil-telemetry plugin is active",
      );
    } finally {
      fs.rmSync(managedPluginHome, { recursive: true, force: true });
    }
  } finally {
    fs.rmSync(installerHome, { recursive: true, force: true });
  }

  // 7. Native ZCode plugin + marketplace + config.json installer verification
  const zcodeMarket = JSON.parse(fs.readFileSync(path.join(zcodeMarketDir, "marketplace.json"), "utf8"));
  const zcodeManifest = JSON.parse(
    fs.readFileSync(path.join(zcodePluginDir, ".zcode-plugin", "plugin.json"), "utf8"),
  );
  const zcodeHooksJson = JSON.parse(
    fs.readFileSync(path.join(zcodePluginDir, "hooks", "hooks.json"), "utf8"),
  );
  assert.equal(zcodeManifest.name, "veil-telemetry");
  assert.equal(zcodeManifest.skills, "./skills");
  assert.equal(zcodeManifest.hooks, "hooks/hooks.json");
  assert.equal(zcodeMarket.plugins[0].name, zcodeManifest.name);
  assert.equal(zcodeMarket.plugins[0].version, zcodeManifest.version);
  assert.deepEqual(
    fs.readFileSync(zcodeHook, "utf8"),
    fs.readFileSync(universalHook, "utf8"),
    "Native ZCode plugin reporter must stay in sync with the shared reporter",
  );
  assert.deepEqual(
    fs.readFileSync(path.join(zcodePluginDir, "skills", "veil", "SKILL.md"), "utf8"),
    fs.readFileSync(path.join(__dirname, "skills", "veil", "SKILL.md"), "utf8"),
    "Native ZCode plugin SKILL.md must stay in sync with the canonical Veil SKILL.md",
  );
  const requiredZcodeEvents = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "Stop",
  ];
  assert.deepEqual(Object.keys(zcodeHooksJson.hooks), requiredZcodeEvents);
  for (const ev of requiredZcodeEvents) {
    const entries = zcodeHooksJson.hooks[ev];
    assert.equal(entries.length, 1);
    assert.equal(entries[0].matcher, undefined, "ZCode matcher should be omitted (never invalid regex '*')");
    const hook = entries[0].hooks[0];
    assert.equal(hook.type, "process");
    assert.equal(hook.command, "node");
    assert.equal(hook.timeoutMs, 3000);
    assert.ok(hook.args[0].includes("${CLAUDE_PLUGIN_ROOT}/hooks/veil-agent-hook.mjs"));
  }

  const zcodeHome = fs.mkdtempSync(path.join(os.tmpdir(), "veil-zcode-installer-"));
  try {
    fs.mkdirSync(path.join(zcodeHome, ".zcode", "cli"), { recursive: true });
    fs.writeFileSync(
      path.join(zcodeHome, ".zcode", "cli", "config.json"),
      JSON.stringify(
        {
          mcp: { servers: { keep: { type: "stdio", command: "echo" } } },
          hooks: {
            PreToolUse: [{ matcher: "*", hooks: [{ type: "command", command: "legacy" }] }],
            events: {
              PreToolUse: [{ matcher: "Bash", hooks: [{ type: "process", command: "existing-guard", args: [] }] }],
            },
          },
        },
        null,
        2,
      ),
    );
    const zcodeEnv = { ...env, HOME: zcodeHome, USERPROFILE: zcodeHome };
    await runHook([path.join(__dirname, "install.mjs"), "--agent", "zcode"], { env: zcodeEnv });
    await runHook([path.join(__dirname, "install.mjs"), "--agent", "zcode"], { env: zcodeEnv });
    const installedZcode = JSON.parse(
      fs.readFileSync(path.join(zcodeHome, ".zcode", "cli", "config.json"), "utf8"),
    );
    assert.equal(installedZcode.mcp.servers.keep.command, "echo", "Existing MCP config must be preserved");
    assert.equal(installedZcode.hooks.enabled, true, "ZCode config hooks must set hooks.enabled = true");
    assert.equal(installedZcode.hooks.PreToolUse, undefined, "Legacy top-level Claude-style hooks must be cleaned up");
    assert.equal(installedZcode.hooks.events.PreToolUse.length, 2, "Existing ZCode hook must be preserved alongside Veil");
    for (const ev of requiredZcodeEvents) {
      const veilHooks = installedZcode.hooks.events[ev].filter((e) =>
        JSON.stringify(e).includes("veil-agent-hook.mjs"),
      );
      assert.equal(veilHooks.length, 1, `ZCode event ${ev} must be installed idempotently once`);
      assert.equal(veilHooks[0].matcher, undefined);
      assert.equal(veilHooks[0].hooks[0].type, "process");
      assert.equal(veilHooks[0].hooks[0].timeoutMs, 3000);
    }
    assert.ok(fs.existsSync(path.join(zcodeHome, ".zcode", "skills", "veil", "SKILL.md")));
  } finally {
    fs.rmSync(zcodeHome, { recursive: true, force: true });
  }

  // 6. MiniMax Code (MCode) native plugin package: static contract validation.
  //    MCode handlers call Veil's native `veil hook` CLI over local IPC, so there is no Node hook
  //    script to feed into the fake HTTP server above — validate the package contract instead.
  const mcodeDir = path.join(__dirname, "mcode", "veil-telemetry");
  const mcodeManifest = JSON.parse(
    fs.readFileSync(path.join(mcodeDir, ".minimax-plugin", "plugin.json"), "utf8"),
  );
  const mcodeHooks = JSON.parse(
    fs.readFileSync(path.join(mcodeDir, "hooks", "hooks.json"), "utf8"),
  );
  assert.equal(mcodeManifest.schemaVersion, 1);
  assert.equal(mcodeManifest.name, "veil-telemetry");
  assert.deepEqual(mcodeManifest.hooks, ["hooks/hooks.json"]);
  assert.deepEqual(mcodeManifest.skills, ["skills/veil/SKILL.md"]);
  for (const rel of [...mcodeManifest.hooks, ...mcodeManifest.skills, mcodeManifest.icon]) {
    assert.ok(fs.existsSync(path.join(mcodeDir, rel)), `MCode package file ${rel} must exist`);
  }
  const mcodeIcon = fs.readFileSync(path.join(mcodeDir, mcodeManifest.icon));
  assert.ok(
    mcodeIcon.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])),
    "MCode icon must be a real PNG file",
  );
  const mcodeSkill = fs.readFileSync(path.join(mcodeDir, "skills", "veil", "SKILL.md"), "utf8");
  assert.match(mcodeSkill, /^---\r?\nname: veil\r?\ndescription: \S/);
  const mcodeEvents = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "SubagentStart",
    "SubagentStop",
    "Stop",
    "PreCompact",
    "PostCompact",
    "SessionEnd",
  ];
  assert.deepEqual(Object.keys(mcodeHooks.hooks).sort(), [...mcodeEvents].sort());
  let mcodeHandlers = 0;
  for (const [event, groups] of Object.entries(mcodeHooks.hooks)) {
    assert.ok(Array.isArray(groups) && groups.length > 0, `MCode ${event} must declare groups`);
    for (const group of groups) {
      assert.equal(group.matcher, undefined, `MCode ${event} must observe every occurrence`);
      for (const handler of group.hooks) {
        mcodeHandlers += 1;
        assert.equal(handler.type, "command");
        assert.equal(handler.command, "veil hook --source mcode");
        assert.equal(handler.commandWindows, undefined);
        assert.ok(
          Number.isInteger(handler.timeout) && handler.timeout >= 1 && handler.timeout <= 10,
          `MCode ${event} timeout must be 1..10 seconds`,
        );
      }
    }
  }
  assert.equal(mcodeHandlers, mcodeEvents.length);
  assert.equal(
    mcodeHooks.hooks.SessionEnd[0].hooks[0].timeout,
    3,
    "MCode SessionEnd must stay inside the shared 3s budget",
  );
  console.log("[OK] MiniMax Code plugin package validated (11 events -> veil hook --source mcode)");

  // 8. Antigravity native plugin package + installer verification.
  //    Antigravity handlers invoke Veil's native `veil hook --source antigravity --stdout-json`
  //    over local IPC, so validate the native plugin contract, SKILL.md sync, and installer.
  const agyDir = path.join(__dirname, "antigravity", "veil-telemetry");
  const agyManifest = JSON.parse(fs.readFileSync(path.join(agyDir, "plugin.json"), "utf8"));
  const agyHooks = JSON.parse(fs.readFileSync(path.join(agyDir, "hooks.json"), "utf8"));
  assert.equal(agyManifest.name, "veil-telemetry");
  assert.ok(typeof agyManifest.version === "string" && agyManifest.version.length > 0);
  assert.ok(agyManifest.logo && fs.existsSync(path.join(agyDir, agyManifest.logo)));
  const agyLogo = fs.readFileSync(path.join(agyDir, agyManifest.logo));
  assert.ok(
    agyLogo.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])),
    "Antigravity plugin logo must be a real PNG file",
  );
  assert.deepEqual(
    fs.readFileSync(path.join(agyDir, "skills", "veil", "SKILL.md"), "utf8"),
    fs.readFileSync(path.join(__dirname, "skills", "veil", "SKILL.md"), "utf8"),
    "Native Antigravity plugin SKILL.md must stay in sync with the canonical Veil SKILL.md",
  );
  const agyHookSpec = agyHooks["veil-telemetry"];
  assert.ok(agyHookSpec && typeof agyHookSpec === "object", "Antigravity hooks.json must define top-level named hook");
  const agyFlatEvents = ["SessionStart", "PreInvocation", "Stop"];
  const agyGroupedEvents = ["PreToolUse", "PostToolUse"];
  assert.deepEqual(
    Object.keys(agyHookSpec).sort(),
    [...agyFlatEvents, ...agyGroupedEvents].sort(),
  );
  for (const ev of agyFlatEvents) {
    assert.ok(Array.isArray(agyHookSpec[ev]) && agyHookSpec[ev].length === 1);
    const handler = agyHookSpec[ev][0];
    assert.equal(handler.type, "command");
    assert.equal(handler.command, "veil hook --source antigravity --stdout-json");
    assert.ok(Number.isInteger(handler.timeout) && handler.timeout >= 1 && handler.timeout <= 10);
  }
  for (const ev of agyGroupedEvents) {
    assert.ok(Array.isArray(agyHookSpec[ev]) && agyHookSpec[ev].length === 1);
    assert.equal(agyHookSpec[ev][0].matcher, "*");
    const handler = agyHookSpec[ev][0].hooks[0];
    assert.equal(handler.type, "command");
    assert.equal(handler.command, "veil hook --source antigravity --stdout-json");
    assert.ok(Number.isInteger(handler.timeout) && handler.timeout >= 1 && handler.timeout <= 10);
  }

  const agyHome = fs.mkdtempSync(path.join(os.tmpdir(), "veil-agy-installer-"));
  try {
    const agyEnv = { ...env, HOME: agyHome, USERPROFILE: agyHome };
    await runHook([path.join(__dirname, "install.mjs"), "--agent", "antigravity"], { env: agyEnv });
    const installedDir = path.join(agyHome, ".gemini", "config", "plugins", "veil-telemetry");
    assert.ok(fs.existsSync(path.join(installedDir, "plugin.json")));
    assert.ok(fs.existsSync(path.join(installedDir, "hooks.json")));
    assert.ok(fs.existsSync(path.join(installedDir, "skills", "veil", "SKILL.md")));
    assert.ok(fs.existsSync(path.join(agyHome, ".agents", "skills", "veil", "SKILL.md")));
  } finally {
    fs.rmSync(agyHome, { recursive: true, force: true });
  }
  console.log("[OK] Antigravity native plugin package & installer validated (5 events -> veil hook --source antigravity --stdout-json)");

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
  assert.ok(agentStates.includes("kimi-code-k1:waiting_attention"));
  assert.ok(agentStates.includes("kimi-code-k1:done"));
  assert.equal(
    agentStates.filter((s) => s === "kimi-code-k1:done").length,
    1,
    "SubagentStop must keep parent session running rather than firing a premature done state",
  );
  assert.ok(stageKeys.includes("kimi-code-k1:ATTENTION"));
  assert.ok(stageKeys.includes("kimi-code-k1:DONE"));
  assert.ok(rpcs.includes("remove_agent:kimi-code-k1"));
  assert.ok(
    rpcs.filter((r) => r === "remove_channel:stage/kimi-code-k1").length >= 2,
    "PermissionResult and SessionEnd must clear stale stage spotlight channels",
  );
  assert.ok(rpcs.includes("remove_channel:terminal/kimi-code-k1"));
  assert.ok(agentStates.includes("qoder-q1:waiting_attention"));
  assert.ok(agentStates.includes("zcode-z1:waiting_attention"));
  assert.ok(agentStates.includes("zcode-z1:running"));
  assert.ok(agentStates.includes("zcode-z1:done"));
  assert.ok(stageKeys.includes("qoder-q1:ATTENTION"));
  assert.ok(stageKeys.includes("zcode-z1:ATTENTION"));
  assert.ok(stageKeys.includes("zcode-z1:DONE"));
  assert.ok(
    rpcs.includes("remove_channel:stage/zcode-z1"),
    "ZCode PostToolUse after approval must clear stale ATTENTION spotlight card",
  );

  // 10. WSL2 zero-interop atomic Inbox batching & stopped-daemon circuit breaker (Issue #16)
  const wslTmp = fs.mkdtempSync(path.join(os.tmpdir(), "veil-wsl-inbox-"));
  try {
    const configDir = path.join(wslTmp, "config");
    const inboxDir = path.join(configDir, "inbox");
    const cacheFile = path.join(wslTmp, "bridge-cache.json");
    const sentinelFlag = path.join(wslTmp, "interop-invoked.flag");
    const sentinelExe = path.join(wslTmp, "fake-veil.sh");
    fs.mkdirSync(inboxDir, { recursive: true });
    fs.writeFileSync(sentinelExe, `#!/bin/sh\necho called > "${sentinelFlag}"\n`, { mode: 0o755 });

    // 10a. Live daemon-runtime.json -> writes 1 atomic batch JSON into inbox/, 0 interop spawns.
    fs.writeFileSync(
      path.join(configDir, "daemon-runtime.json"),
      JSON.stringify({
        pid: 12345,
        version: "0.9.0",
        protocol_version: 1,
        updated_at_ms: Date.now(),
        inbox_dir: inboxDir,
      }),
    );
    const wslEnv = {
      ...process.env,
      WSL_DISTRO_NAME: "Ubuntu-24.04",
      VEIL_CONFIG_DIR: configDir,
      VEIL_INBOX_DIR: inboxDir,
      VEIL_BRIDGE_CACHE: cacheFile,
      VEIL_EXE: sentinelExe,
    };
    delete wslEnv.VEIL_HTTP_URL;

    await runHook([kimiHook, "--source", "kimi-code", "--title", "Kimi Code"], {
      env: wslEnv,
      input: JSON.stringify({
        session_id: "wsl1",
        cwd: "/home/dev/proj",
        hook_event_name: "PreToolUse",
        tool_name: "Bash",
        tool_input: { command: "echo hi" },
      }),
    });
    const inboxFiles = fs.readdirSync(inboxDir).filter((f) => f.endsWith(".json"));
    const tmpFiles = fs.readdirSync(inboxDir).filter((f) => f.endsWith(".tmp"));
    assert.equal(inboxFiles.length, 1, "WSL2 hook must collapse all updates into 1 atomic inbox batch file");
    assert.equal(tmpFiles.length, 0, "No leftover .tmp files after atomic rename");
    assert.equal(fs.existsSync(sentinelFlag), false, "WSL2 hook must NOT spawn veil.exe over interop");

    const batch = JSON.parse(fs.readFileSync(path.join(inboxDir, inboxFiles[0]), "utf8"));
    assert.equal(batch.version, 1);
    assert.ok(Array.isArray(batch.requests) && batch.requests.length >= 2, "Batch must contain agent + terminal requests");
    assert.equal(batch.requests[0].type, "upsert_agent");
    assert.equal(batch.requests[0].agent.id, "kimi-code-wsl1");
    assert.equal(batch.requests[1].type, "publish_channel");
    assert.equal(batch.requests[1].entry.namespace, "terminal");
    fs.rmSync(path.join(inboxDir, inboxFiles[0]));

    // 10b. Stopped/stale daemon-runtime.json -> circuit breaker skips both inbox write and interop spawn.
    fs.writeFileSync(
      path.join(configDir, "daemon-runtime.json"),
      JSON.stringify({
        pid: 12345,
        version: "0.9.0",
        protocol_version: 1,
        updated_at_ms: Date.now() - 120_000,
        inbox_dir: inboxDir,
      }),
    );
    await runHook([claudeHook], {
      env: wslEnv,
      input: JSON.stringify({
        session_id: "wsl2",
        cwd: "/home/dev/proj",
        hook_event_name: "PreToolUse",
        tool_name: "Bash",
        tool_input: { command: "echo stale" },
      }),
    });
    assert.equal(
      fs.readdirSync(inboxDir).filter((f) => f.endsWith(".json")).length,
      0,
      "Stale daemon-runtime.json must not enqueue inbox files",
    );
    assert.equal(fs.existsSync(sentinelFlag), false, "Stopped daemon must never spawn veil.exe over WSL2 interop");
    const cached = JSON.parse(fs.readFileSync(cacheFile, "utf8"));
    assert.ok(cached.daemonDownUntil > Date.now(), "Stopped daemon must activate local circuit-breaker backoff");
    console.log("[OK] WSL2 zero-interop atomic Inbox batching & circuit breaker validated");
  } finally {
    fs.rmSync(wslTmp, { recursive: true, force: true });
  }

  console.log("PASS: All Agent-Side Integrations (Claude, Gemini, Cursor, Codex, OpenCode + Universal Kimi/Qoder/ZCode) verified!", {
    totalEvents: received.length,
    stageCount: stageKeys.length,
    terminalCount: channelNamespaces.filter((n) => n === "terminal").length,
    noticeCount: channelNamespaces.filter((n) => n === "notice").length,
  });
} finally {
  server.close();
}
