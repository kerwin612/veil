#!/usr/bin/env node
/**
 * Integration test suite for Veil's unified Agent-Side Integrations (`v0.9.1+`).
 *
 * Verifies:
 * 1. All native plugin packages (`antigravity`, `claude-code`, `kimi-code`, `mcode`, `zcode`)
 *    invoke `veil hook --source <agent>` directly (zero Node.js, zero open port).
 * 2. All bundled `SKILL.md` copies stay byte-for-byte in sync and under 24,000 bytes.
 * 3. Legacy `.mjs` compatibility shims forward once to native `veil hook --source <agent>` (stdin
 *    passed through, Codex payload from argv), print `{}` for strict-JSON agents, and fail open.
 * 4. `integrations/install.mjs` wires native `veil hook` commands, migrates legacy `.mjs` entries,
 *    preserves non-Veil TOML sections (`[mcp_servers.*]`, `[ui]`, user `[[hooks]]`) during Kimi
 *    deduplication, and removes dangerous WSL2 `veil.exe` symlinks without touching native binaries.
 * 5. OpenCode in-process plugin serializes events cleanly to `veil hook --source opencode --payload`.
 */

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

function runNode(args, { stdin = "", env = process.env } = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, args, { env, stdio: ["pipe", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (d) => (stdout += d.toString()));
    child.stderr.on("data", (d) => (stderr += d.toString()));
    child.on("error", reject);
    child.on("close", (code) => resolve({ code, stdout, stderr }));
    if (stdin) child.stdin.write(stdin);
    child.stdin.end();
  });
}

async function main() {
  // 1. Canonical SKILL.md sync & 24 KB cap check across all bundled copies.
  const canonicalSkill = fs.readFileSync(path.join(__dirname, "skills", "veil", "SKILL.md"), "utf8");
  assert.ok(
    Buffer.byteLength(canonicalSkill, "utf8") < 24000,
    `Canonical SKILL.md (${Buffer.byteLength(canonicalSkill, "utf8")}B) must stay under 24,000 bytes`,
  );
  for (const rel of [
    "antigravity/veil-telemetry/skills/veil/SKILL.md",
    "kimi-code/skills/veil/SKILL.md",
    "mcode/veil-telemetry/skills/veil/SKILL.md",
    "zcode/veil-telemetry/skills/veil/SKILL.md",
  ]) {
    assert.equal(
      fs.readFileSync(path.join(__dirname, rel), "utf8"),
      canonicalSkill,
      `${rel} must stay byte-for-byte in sync with integrations/skills/veil/SKILL.md`,
    );
  }
  console.log("[OK] Canonical SKILL.md synced across all 5 locations & <24 KB");

  // 2. Legacy compatibility shims: fail-open, forward to native `veil hook`, shared/kimi/zcode identical.
  const sharedStub = fs.readFileSync(path.join(__dirname, "shared", "veil-agent-hook.mjs"), "utf8");
  assert.equal(
    fs.readFileSync(path.join(__dirname, "kimi-code", "hooks", "veil-agent-hook.mjs"), "utf8"),
    sharedStub,
  );
  assert.equal(
    fs.readFileSync(path.join(__dirname, "zcode", "veil-telemetry", "hooks", "veil-agent-hook.mjs"), "utf8"),
    sharedStub,
  );
  const shimCases = [
    { rel: "shared/veil-agent-hook.mjs", args: ["--source", "qoder", "--title", "Qoder"], json: false,
      expectArgv: ["hook", "--source", "qoder", "--title", "Qoder"], expectStdin: true },
    { rel: "claude-code/hooks/veil-claude-hook.mjs", args: [], json: false,
      expectArgv: ["hook", "--source", "claude-code"], expectStdin: true },
    { rel: "gemini-cli/veil-gemini-hook.mjs", args: [], json: true,
      expectArgv: ["hook", "--source", "gemini-cli"], expectStdin: true },
    { rel: "cursor/veil-cursor-hook.mjs", args: [], json: true,
      expectArgv: ["hook", "--source", "cursor"], expectStdin: true },
    { rel: "codex-cli/veil-codex-notify.mjs", args: ['{"type":"agent-turn-complete"}'], json: false,
      expectArgv: ["hook", "--source", "codex-cli", "--payload", '{"type":"agent-turn-complete"}'], expectStdin: false },
  ];
  const shimPayload = '{"hook_event_name":"SessionStart"}';
  // 2a. `veil` missing from PATH: must still exit 0 and keep strict-JSON stdout contract.
  for (const c of shimCases) {
    const res = await runNode([path.join(__dirname, c.rel), ...c.args], {
      stdin: shimPayload,
      env: { ...process.env, VEIL_EXE: path.join(os.tmpdir(), "definitely-missing-veil-bin") },
    });
    assert.equal(res.code, 0, `${c.rel} must fail open when veil is missing`);
    assert.equal(res.stdout.trim(), c.json ? "{}" : "", `${c.rel} stdout contract (veil missing)`);
  }
  // 2b. Forwarding contract against a fake `veil` that records argv + stdin.
  if (process.platform !== "win32") {
    const shimTmp = fs.mkdtempSync(path.join(os.tmpdir(), "veil-shim-test-"));
    try {
      const cap = path.join(shimTmp, "cap.json");
      const fake = path.join(shimTmp, "fake-veil.sh");
      fs.writeFileSync(
        fake,
        `#!/usr/bin/env bash\nnode -e 'const fs=require("fs");fs.writeFileSync(process.argv[1],JSON.stringify({argv:process.argv.slice(2),stdin:fs.readFileSync(0,"utf8")}))' "${cap}" "$@"\n`,
        { mode: 0o755 },
      );
      for (const c of shimCases) {
        fs.rmSync(cap, { force: true });
        const res = await runNode([path.join(__dirname, c.rel), ...c.args], {
          stdin: shimPayload,
          env: { ...process.env, VEIL_EXE: fake },
        });
        assert.equal(res.code, 0, `${c.rel} shim must exit 0`);
        assert.equal(res.stdout.trim(), c.json ? "{}" : "", `${c.rel} stdout contract`);
        const got = JSON.parse(fs.readFileSync(cap, "utf8"));
        assert.deepEqual(got.argv, c.expectArgv, `${c.rel} must forward to native veil hook`);
        assert.equal(got.stdin, c.expectStdin ? shimPayload : "", `${c.rel} stdin passthrough`);
      }
    } finally {
      fs.rmSync(shimTmp, { recursive: true, force: true });
    }
  }
  console.log("[OK] All 7 legacy .mjs compatibility shims verified (forward to native veil hook, fail-open)");

  // 3. Native plugin manifests: Claude Code, Kimi Code, ZCode, MiniMax Code, Antigravity.
  const claudeHooks = JSON.parse(
    fs.readFileSync(path.join(__dirname, "claude-code", "hooks", "hooks.json"), "utf8"),
  );
  assert.equal(Object.keys(claudeHooks.hooks).length, 9);
  for (const [ev, entries] of Object.entries(claudeHooks.hooks)) {
    assert.equal(
      entries[0].hooks[0].command,
      "veil hook --source claude-code",
      `Claude Code ${ev} must invoke native veil hook`,
    );
  }

  const kimiPlugin = JSON.parse(
    fs.readFileSync(path.join(__dirname, "kimi-code", "kimi.plugin.json"), "utf8"),
  );
  assert.equal(kimiPlugin.hooks.length, 16);
  for (const h of kimiPlugin.hooks) {
    assert.equal(h.command, "veil hook --source kimi-code", `Kimi ${h.event} must invoke native veil hook`);
  }

  const zcodeHooks = JSON.parse(
    fs.readFileSync(path.join(__dirname, "zcode", "veil-telemetry", "hooks", "hooks.json"), "utf8"),
  );
  assert.equal(Object.keys(zcodeHooks.hooks).length, 7);
  for (const [ev, entries] of Object.entries(zcodeHooks.hooks)) {
    const h = entries[0].hooks[0];
    assert.equal(h.command, "veil", `ZCode ${ev} must invoke native veil`);
    assert.deepEqual(h.args, ["hook", "--source", "zcode"]);
  }

  const mcodeHooks = JSON.parse(
    fs.readFileSync(path.join(__dirname, "mcode", "veil-telemetry", "hooks", "hooks.json"), "utf8"),
  );
  assert.equal(Object.keys(mcodeHooks.hooks).length, 11);
  for (const [ev, entries] of Object.entries(mcodeHooks.hooks)) {
    assert.equal(entries[0].hooks[0].command, "veil hook --source mcode", `MCode ${ev}`);
  }

  const agyDir = path.join(__dirname, "antigravity", "veil-telemetry");
  const agyManifest = JSON.parse(fs.readFileSync(path.join(agyDir, "plugin.json"), "utf8"));
  const agyHooks = JSON.parse(fs.readFileSync(path.join(agyDir, "hooks.json"), "utf8"));
  assert.equal(agyManifest.name, "veil-telemetry");
  const agyLogo = fs.readFileSync(path.join(agyDir, agyManifest.logo));
  assert.ok(agyLogo.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])));
  const agySpec = agyHooks["veil-telemetry"];
  assert.deepEqual(
    Object.keys(agySpec).sort(),
    ["PostToolUse", "PreInvocation", "PreToolUse", "SessionStart", "Stop"],
  );
  console.log("[OK] All 5 native plugin packages validated (Claude, Kimi, ZCode, MCode, Antigravity)");

  // 4. OpenCode in-process plugin serial forwarding test.
  const ocTmp = fs.mkdtempSync(path.join(os.tmpdir(), "veil-oc-test-"));
  try {
    const captureFile = path.join(ocTmp, "captured.ndjson");
    const isWin = process.platform === "win32";
    const fakeVeil = path.join(ocTmp, isWin ? "fake-veil.cmd" : "fake-veil.sh");
    if (isWin) {
      fs.writeFileSync(
        fakeVeil,
        `@echo off\r\nnode -e "const fs=require('fs');fs.appendFileSync(process.argv[1],JSON.stringify(process.argv.slice(2))+'\\n')" "${captureFile}" %*\r\n`,
      );
    } else {
      fs.writeFileSync(
        fakeVeil,
        `#!/usr/bin/env bash\nnode -e 'const fs=require("fs");fs.appendFileSync(process.argv[1],JSON.stringify(process.argv.slice(2))+"\\n")' "${captureFile}" "$@"\n`,
        { mode: 0o755 },
      );
    }
    const prevVeilExe = process.env.VEIL_EXE;
    process.env.VEIL_EXE = fakeVeil;
    try {
      const mod = await import(`${pathToFileURL(path.join(__dirname, "opencode", "veil-opencode-plugin.js")).href}?t=${Date.now()}`);
      const hooks = await mod.VeilTelemetryPlugin({ directory: "/home/dev/demo" });
      await hooks.event({ event: { type: "session.status", properties: { sessionID: "oc1", status: { type: "busy" } } } });
      await hooks["tool.execute.before"]({ sessionID: "oc1", tool: "edit" });
      await hooks["tool.execute.after"]({ sessionID: "oc1", tool: "edit" });
      await hooks.event({ event: { type: "permission.asked", properties: { sessionID: "oc1", title: "Run rm?" } } });
      await hooks.event({ event: { type: "permission.replied", properties: { sessionID: "oc1", response: "reject" } } });
      await hooks.event({ event: { type: "session.status", properties: { sessionID: "oc1", status: { type: "idle" } } } });
      await hooks.event({ event: { type: "session.idle", properties: { sessionID: "oc1" } } });
      // Wait for fire-and-forget serialized chain to finish writing all 6 events.
      const deadline = Date.now() + 3000;
      while (Date.now() < deadline) {
        if (fs.existsSync(captureFile)) {
          const cur = fs.readFileSync(captureFile, "utf8").trim().split(/\r?\n/).filter(Boolean);
          if (cur.length >= 6) break;
        }
        await new Promise((r) => setTimeout(r, 30));
      }
    } finally {
      if (prevVeilExe === undefined) delete process.env.VEIL_EXE;
      else process.env.VEIL_EXE = prevVeilExe;
    }
    const lines = fs
      .readFileSync(captureFile, "utf8")
      .trim()
      .split(/\r?\n/)
      .map((l) => JSON.parse(l));
    assert.equal(lines.length, 6, "OpenCode must forward 6 deduplicated lifecycle events serially");
    for (const argv of lines) {
      assert.equal(argv[0], "hook");
      assert.equal(argv[1], "--source");
      assert.equal(argv[2], "opencode");
      assert.equal(argv[3], "--payload");
      assert.ok(JSON.parse(argv[4]).event);
    }
    const permReply = JSON.parse(lines[4][4]);
    assert.equal(permReply.event, "permission.replied");
    assert.equal(permReply.approved, false, "OpenCode permission.replied response='reject' must map to approved=false");
  } finally {
    fs.rmSync(ocTmp, { recursive: true, force: true });
  }
  console.log("[OK] OpenCode thin adapter verified (serial veil hook --source opencode --payload)");

  // 5. `install.mjs` end-to-end verification: native commands, legacy migration, Kimi TOML safety, WSL symlink cleanup.
  const tmpHome = fs.mkdtempSync(path.join(os.tmpdir(), "veil-install-test-"));
  try {
    const baseEnv = {
      ...process.env,
      HOME: tmpHome,
      USERPROFILE: tmpHome,
      WSL_DISTRO_NAME: "",
    };

    // 5a. Pre-seed legacy `.mjs` configs for Claude, Gemini, Cursor, Codex & verify clean upgrade.
    fs.mkdirSync(path.join(tmpHome, ".claude"), { recursive: true });
    fs.writeFileSync(
      path.join(tmpHome, ".claude", "settings.json"),
      JSON.stringify({
        hooks: {
          SessionStart: [{ hooks: [{ type: "command", command: 'node "/old/veil-claude-hook.mjs"', timeout: 3 }] }],
        },
      }),
    );
    fs.mkdirSync(path.join(tmpHome, ".codex"), { recursive: true });
    fs.writeFileSync(
      path.join(tmpHome, ".codex", "config.toml"),
      'model = "o3"\nnotify = ["node", "/old/veil-codex-notify.mjs"]\n',
    );

    for (const agent of ["claude-code", "gemini-cli", "cursor", "codex-cli", "zcode", "qoder", "antigravity"]) {
      const r = await runNode([path.join(__dirname, "install.mjs"), "--agent", agent], { env: baseEnv });
      assert.equal(r.code, 0, `install.mjs --agent ${agent} failed: ${r.stderr}`);
    }

    const claudeCfg = JSON.parse(fs.readFileSync(path.join(tmpHome, ".claude", "settings.json"), "utf8"));
    assert.equal(claudeCfg.hooks.SessionStart.length, 1, "Legacy Claude hook must be replaced, not duplicated");
    assert.equal(claudeCfg.hooks.SessionStart[0].hooks[0].command, "veil hook --source claude-code");

    const geminiCfg = JSON.parse(fs.readFileSync(path.join(tmpHome, ".gemini", "settings.json"), "utf8"));
    assert.equal(geminiCfg.hooks.BeforeTool[0].hooks[0].command, "veil hook --source gemini-cli --stdout-json");

    const cursorCfg = JSON.parse(fs.readFileSync(path.join(tmpHome, ".cursor", "hooks.json"), "utf8"));
    assert.equal(cursorCfg.hooks.beforeShellExecution[0].command, "veil hook --source cursor --stdout-json");

    const codexCfg = fs.readFileSync(path.join(tmpHome, ".codex", "config.toml"), "utf8");
    assert.ok(!codexCfg.includes("veil-codex-notify.mjs"), "Legacy Codex notify must be replaced");
    assert.ok(codexCfg.includes('notify = ["veil", "hook", "--source", "codex-cli"]'));
    assert.ok(codexCfg.includes('model = "o3"'), "Non-Veil Codex config must be preserved");

    const zcodeCfg = JSON.parse(fs.readFileSync(path.join(tmpHome, ".zcode", "cli", "config.json"), "utf8"));
    assert.equal(zcodeCfg.hooks.events.PreToolUse[0].hooks[0].command, "veil");
    assert.deepEqual(zcodeCfg.hooks.events.PreToolUse[0].hooks[0].args, ["hook", "--source", "zcode"]);

    assert.ok(fs.existsSync(path.join(tmpHome, ".gemini", "config", "plugins", "veil-telemetry", "hooks.json")));

    // 5b. Kimi Code managed-plugin deduplication MUST preserve non-hook TOML tables AFTER Veil [[hooks]]!
    const kimiDir = path.join(tmpHome, ".kimi-code");
    fs.mkdirSync(path.join(kimiDir, "plugins", "managed", "veil-telemetry"), { recursive: true });
    fs.writeFileSync(path.join(kimiDir, "plugins", "managed", "veil-telemetry", "kimi.plugin.json"), '{"name":"veil-telemetry"}');
    const kimiToml = [
      'model = "kimi-k2"',
      "",
      "[[hooks]]",
      'event = "PreToolUse"',
      'command = "node /home/u/my-own-guard.sh"',
      "",
      "# Veil live session telemetry",
      "[[hooks]]",
      'event = "SessionStart"',
      'command = "node \\"/home/u/.veil/integrations/kimi-code/veil-agent-hook.mjs\\""',
      "",
      "[[hooks]]",
      'event = "Stop"',
      'command = "veil hook --source kimi-code"',
      "",
      "[mcp_servers.github]",
      'command = "github-mcp"',
      "",
      "[ui]",
      'theme = "dark"',
      "",
    ].join("\n");
    fs.writeFileSync(path.join(kimiDir, "config.toml"), kimiToml);

    const kimiRes = await runNode([path.join(__dirname, "install.mjs"), "--agent", "kimi-code"], { env: baseEnv });
    assert.equal(kimiRes.code, 0, kimiRes.stderr);
    const cleanedToml = fs.readFileSync(path.join(kimiDir, "config.toml"), "utf8");
    assert.ok(!cleanedToml.includes("veil-agent-hook.mjs"), "Legacy Veil Kimi hook must be removed");
    assert.ok(!cleanedToml.includes("veil hook --source kimi-code"), "Duplicate native Veil Kimi hook must be removed");
    assert.ok(cleanedToml.includes("my-own-guard.sh"), "User [[hooks]] must be preserved");
    assert.ok(cleanedToml.includes("[mcp_servers.github]"), "Trailing [mcp_servers.github] table must be preserved");
    assert.ok(cleanedToml.includes("[ui]"), "Trailing [ui] table must be preserved");

    // 5c. Codex config.toml with trailing [mcp_servers.foo] must receive top-level `notify` BEFORE `[mcp_servers.foo]`,
    //     and an existing custom top-level `notify` must not be duplicated.
    fs.writeFileSync(
      path.join(tmpHome, ".codex", "config.toml"),
      'model = "o3"\n\n[mcp_servers.github]\ncommand = "gh-mcp"\n',
    );
    const codexTableRes = await runNode([path.join(__dirname, "install.mjs"), "--agent", "codex-cli"], { env: baseEnv });
    assert.equal(codexTableRes.code, 0, codexTableRes.stderr);
    const codexTableCfg = fs.readFileSync(path.join(tmpHome, ".codex", "config.toml"), "utf8");
    const notifyIdx = codexTableCfg.indexOf('notify = ["veil", "hook", "--source", "codex-cli"]');
    const mcpIdx = codexTableCfg.indexOf("[mcp_servers.github]");
    assert.ok(notifyIdx >= 0 && mcpIdx > notifyIdx, "Codex notify must be inserted at top-level before [mcp_servers.*]");

    fs.writeFileSync(
      path.join(tmpHome, ".codex", "config.toml"),
      'model = "o3"\nnotify = ["my-custom-notifier"]\n',
    );
    const codexCustomRes = await runNode([path.join(__dirname, "install.mjs"), "--agent", "codex-cli"], { env: baseEnv });
    assert.equal(codexCustomRes.code, 0, codexCustomRes.stderr);
    const codexCustomCfg = fs.readFileSync(path.join(tmpHome, ".codex", "config.toml"), "utf8");
    assert.equal((codexCustomCfg.match(/^\s*notify\s*=/gm) || []).length, 1, "Must not create duplicate top-level notify key");
    assert.ok(codexCustomCfg.includes("my-custom-notifier"), "Existing custom notify must be preserved");

    // 5d. Legacy `~/.veil/integrations/<agent>/*.mjs` copies must be upgraded to *their own* agent's
    //     shim, even for agents NOT being installed in this run (no cross-agent silent breakage).
    const staleDir = path.join(tmpHome, ".veil", "integrations", "claude-code");
    fs.mkdirSync(staleDir, { recursive: true });
    const staleFile = path.join(staleDir, "veil-claude-hook.mjs");
    fs.writeFileSync(staleFile, 'execFile("veil.exe", ["report"]);\n');
    const staleGeminiDir = path.join(tmpHome, ".veil", "integrations", "gemini-cli");
    fs.mkdirSync(staleGeminiDir, { recursive: true });
    const staleGemini = path.join(staleGeminiDir, "veil-gemini-hook.mjs");
    fs.writeFileSync(staleGemini, 'execFile("veil.exe", ["report"]);\n');
    const userOwned = path.join(staleGeminiDir, "my-own-helper.mjs");
    fs.writeFileSync(userOwned, "// user file\n");
    const sweepRes = await runNode([path.join(__dirname, "install.mjs"), "--agent", "claude-code"], { env: baseEnv });
    assert.equal(sweepRes.code, 0, sweepRes.stderr);
    assert.equal(
      fs.readFileSync(staleFile, "utf8"),
      fs.readFileSync(path.join(__dirname, "claude-code", "hooks", "veil-claude-hook.mjs"), "utf8"),
      "Stale Claude copy must become the Claude shim",
    );
    assert.equal(
      fs.readFileSync(staleGemini, "utf8"),
      fs.readFileSync(path.join(__dirname, "gemini-cli", "veil-gemini-hook.mjs"), "utf8"),
      "Stale Gemini copy must become the Gemini shim (not a generic stub) during a Claude-only install",
    );
    assert.equal(fs.readFileSync(userOwned, "utf8"), "// user file\n", "Unknown .mjs files must be left untouched");

    // 5e. WSL2 audit must remove legacy symlink pointing to Windows veil.exe.
    if (process.platform !== "win32") {
      const binDir = path.join(tmpHome, ".local", "bin");
      fs.mkdirSync(binDir, { recursive: true });
      const badLink = path.join(binDir, "veil");
      fs.symlinkSync("/mnt/c/Users/dev/AppData/Local/Veil/veil.exe", badLink);
      const wslRes = await runNode([path.join(__dirname, "install.mjs"), "--agent", "antigravity"], {
        env: { ...baseEnv, WSL_DISTRO_NAME: "Ubuntu" },
      });
      assert.equal(wslRes.code, 0);
      assert.ok(!fs.existsSync(badLink), "Dangerous WSL2 symlink to Windows veil.exe must be removed");
    }
  } finally {
    fs.rmSync(tmpHome, { recursive: true, force: true });
  }
  console.log("[OK] install.mjs migration, Kimi TOML table preservation & WSL2 symlink audit verified");
  console.log("PASS: All unified native `veil hook` integrations verified!");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
