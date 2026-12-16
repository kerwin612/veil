#!/usr/bin/env node
/**
 * Safe, idempotent installer for Veil's official Agent-Side Integrations.
 *
 * Usage:
 *   node integrations/install.mjs --agent antigravity [--without-hooks]
 *   node integrations/install.mjs --agent claude-code
 *   node integrations/install.mjs --agent gemini-cli
 *   node integrations/install.mjs --agent cursor
 *   node integrations/install.mjs --agent opencode
 *   node integrations/install.mjs --agent codex-cli
 *   node integrations/install.mjs --agent kimi-code [--without-hooks]
 *   node integrations/install.mjs --agent zcode
 *   node integrations/install.mjs --agent workbuddy
 *   node integrations/install.mjs --agent qoder
 *   node integrations/install.mjs --agent qwen-code
 *   node integrations/install.mjs --agent trae
 *   node integrations/install.mjs --agent all
 *
 * - Copies the zero-dependency hook script into `~/.veil/integrations/<agent>/`
 * - Safely backs up existing agent config (`*.veil.bak`) before merging
 * - Idempotent: re-running updates the script without duplicating hook entries
 * - Verifies live connectivity to Veil (`http://127.0.0.1:17420/api/v1/health`)
 */

import { execFile } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const HOME = os.homedir();
const VEIL_INT_DIR = path.join(HOME, ".veil", "integrations");

function parseArgs() {
  const args = process.argv.slice(2);
  let agent = null;
  let withHooks = true;
  let forceHooks = false;
  for (let i = 0; i < args.length; i++) {
    if ((args[i] === "--agent" || args[i] === "-a") && args[i + 1]) {
      agent = args[++i].toLowerCase();
    } else if (args[i] === "--with-hooks") {
      withHooks = true;
      forceHooks = true;
    } else if (args[i] === "--without-hooks" || args[i] === "--skill-only") {
      withHooks = false;
      forceHooks = false;
    } else if (!args[i].startsWith("-") && !agent) {
      agent = args[i].toLowerCase();
    }
  }
  return { agent: agent || "all", withHooks, forceHooks };
}

function ensureDir(dir) {
  fs.mkdirSync(dir, { recursive: true });
}

function backupFile(filePath) {
  if (fs.existsSync(filePath)) {
    const bak = `${filePath}.veil.bak`;
    if (!fs.existsSync(bak)) {
      fs.copyFileSync(filePath, bak);
    }
  }
}

function readJsonOrDefault(filePath, fallback = {}) {
  if (!fs.existsSync(filePath)) return fallback;
  const raw = fs.readFileSync(filePath, "utf8").trim();
  if (!raw) return fallback;
  return JSON.parse(raw);
}

function writeJsonPretty(filePath, data) {
  ensureDir(path.dirname(filePath));
  backupFile(filePath);
  fs.writeFileSync(filePath, `${JSON.stringify(data, null, 2)}\n`, "utf8");
}

function copyScript(relSrc, destDir, destName) {
  const src = path.join(__dirname, relSrc);
  ensureDir(destDir);
  const dst = path.join(destDir, destName);
  fs.copyFileSync(src, dst);
  try {
    fs.chmodSync(dst, 0o755);
  } catch {
    // Windows chmod is a no-op
  }
  return dst;
}

function copySkill(destDir) {
  const src = path.join(__dirname, "skills", "veil", "SKILL.md");
  if (!fs.existsSync(src)) return null;
  ensureDir(destDir);
  const dst = path.join(destDir, "SKILL.md");
  fs.copyFileSync(src, dst);
  return dst;
}

function installSharedAgentsSkill() {
  const dst = copySkill(path.join(HOME, ".agents", "skills", "veil"));
  if (dst) console.log(`[OK] Universal Agent Skill (~/.agents/skills) installed -> ${dst}`);
}

function veilHookCmd(agentSlug, { stdoutJson = false } = {}) {
  return stdoutJson
    ? `veil hook --source ${agentSlug} --stdout-json`
    : `veil hook --source ${agentSlug}`;
}

function wireClaudeStyleJsonHooks(settingsPath, agentSlug, _displayTitle, extraRootFields = {}) {
  const cmd = veilHookCmd(agentSlug);
  const settings = readJsonOrDefault(settingsPath, { ...extraRootFields });
  Object.assign(settings, extraRootFields);
  settings.hooks = settings.hooks || {};

  const eventsWithMatcher = ["PreToolUse", "PostToolUse", "PostToolUseFailure", "PermissionRequest"];
  const eventsNoMatcher = ["SessionStart", "UserPromptSubmit", "Notification", "Stop", "SessionEnd"];
  const markers = ["veil-agent-hook.mjs", `veil hook --source ${agentSlug}`];

  for (const ev of eventsWithMatcher) {
    settings.hooks[ev] = upsertHookEntry(settings.hooks[ev], markers, () => ({
      matcher: "*",
      hooks: [{ type: "command", command: cmd, timeout: 5 }],
    }));
  }
  for (const ev of eventsNoMatcher) {
    settings.hooks[ev] = upsertHookEntry(settings.hooks[ev], markers, () => ({
      hooks: [{ type: "command", command: cmd, timeout: 5 }],
    }));
  }

  writeJsonPretty(settingsPath, settings);
}

/**
 * Split a TOML file into logical sections bounded by top-level table headers (`[foo]` or `[[bar]]`),
 * preserving non-hook tables like `[mcp_servers.*]` or `[ui]` untouched when filtering `[[hooks]]`.
 */
function splitTomlSections(content) {
  const lines = content.split(/\r?\n/);
  const sections = [];
  let current = [];
  for (const line of lines) {
    if (/^\s*\[/.test(line) && current.length > 0) {
      sections.push(current.join("\n"));
      current = [line];
    } else {
      current.push(line);
    }
  }
  if (current.length > 0) {
    sections.push(current.join("\n"));
  }
  return sections;
}

function isVeilKimiHookSection(section) {
  return (
    /^\s*\[\[hooks\]\]/m.test(section) &&
    (section.includes("veil-agent-hook.mjs") || section.includes("veil hook --source kimi-code"))
  );
}

function stripVeilKimiTomlHooks(content) {
  const sections = splitTomlSections(content);
  const kept = sections.filter((s) => !isVeilKimiHookSection(s));
  const removed = kept.length !== sections.length;
  const cleaned = kept
    .join("\n")
    .replace(/(?:\r?\n)*# Veil live session telemetry\s*(?=\r?\n|$)/g, "")
    .replace(/\n{3,}/g, "\n\n")
    .trimEnd();
  return { removed, cleaned: cleaned ? `${cleaned}\n` : "" };
}

function installKimiCode(withHooks = true, forceHooks = false) {
  // Always install the Veil Skill to Kimi's native skill discovery paths (`~/.agents/skills/veil/SKILL.md`
  // confirmed in Issue #7, plus `~/.kimi-code/skills/veil/SKILL.md` / `~/.kimi/skills/veil/SKILL.md`),
  // and stage the hook script.
  const sharedSkill = copySkill(path.join(HOME, ".agents", "skills", "veil"));
  const kimiCodeDir = path.join(HOME, ".kimi-code");
  const kimiLegacyDir = path.join(HOME, ".kimi");
  const hasKimiCode = fs.existsSync(kimiCodeDir);
  const hasKimiLegacy = fs.existsSync(kimiLegacyDir);
  const targetDirs = [];
  if (hasKimiCode || !hasKimiLegacy) targetDirs.push(kimiCodeDir);
  if (hasKimiLegacy) targetDirs.push(kimiLegacyDir);

  if (sharedSkill) console.log(`[OK] Kimi Code universal Skill installed -> ${sharedSkill}`);
  for (const dir of targetDirs) {
    const kimiSkill = copySkill(path.join(dir, "skills", "veil"));
    if (kimiSkill) console.log(`[OK] Kimi Code Skill installed -> ${kimiSkill}`);
  }

  const nativePluginInstalled = targetDirs.some(
    (dir) =>
      fs.existsSync(path.join(dir, "plugins", "veil-telemetry", "kimi.plugin.json")) ||
      fs.existsSync(path.join(dir, "plugins", "managed", "veil-telemetry", "kimi.plugin.json")) ||
      (() => {
        const installed = readJsonOrDefault(path.join(dir, "plugins", "installed.json"), null);
        const list = Array.isArray(installed)
          ? installed
          : Array.isArray(installed?.plugins)
            ? installed.plugins
            : [];
        return list.some((entry) => entry && entry.id === "veil-telemetry");
      })(),
  );
  if (withHooks && nativePluginInstalled && !forceHooks) {
    // Safely remove only Veil [[hooks]] sections from config.toml while preserving all other
    // tables (`[mcp_servers.*]`, `[ui]`, user `[[hooks]]`, etc.).
    for (const dir of targetDirs) {
      const cfgPath = path.join(dir, "config.toml");
      if (!fs.existsSync(cfgPath)) continue;
      const content = fs.readFileSync(cfgPath, "utf8");
      const { removed, cleaned } = stripVeilKimiTomlHooks(content);
      if (removed) {
        backupFile(cfgPath);
        fs.writeFileSync(cfgPath, cleaned, "utf8");
        console.log(`[OK] Removed duplicate Veil TOML [[hooks]] from ${cfgPath} (native plugin active)`);
      }
    }
    console.log(
      `[INFO] Native Kimi Code plugin (veil-telemetry) is already installed — skipping TOML [[hooks]] to avoid duplicate telemetry (pass --with-hooks to force).`,
    );
    return;
  }

  if (withHooks) {
    const cmd = veilHookCmd("kimi-code");
    const events = [
      "SessionStart",
      "UserPromptSubmit",
      "TurnStarted",
      "PreToolUse",
      "PostToolUse",
      "PostToolUseFailure",
      "PermissionRequest",
      "PermissionResult",
      "Notification",
      "TaskStarted",
      "SubagentStart",
      "SubagentStop",
      "Stop",
      "StopFailure",
      "Interrupt",
      "SessionEnd",
    ];
    for (const dir of targetDirs) {
      const cfgPath = path.join(dir, "config.toml");
      ensureDir(path.dirname(cfgPath));
      const original = fs.existsSync(cfgPath) ? fs.readFileSync(cfgPath, "utf8") : "";
      // Strip legacy JS or previous Veil hook entries cleanly, then append unified native `veil hook`.
      const { cleaned } = stripVeilKimiTomlHooks(original);
      const additions = events
        .map((ev) => `[[hooks]]\nevent = "${ev}"\ncommand = "${cmd}"\ntimeout = 5\n`)
        .join("\n");
      const next =
        cleaned.trimEnd().length > 0
          ? `${cleaned.trimEnd()}\n\n# Veil live session telemetry\n${additions}`
          : `# Veil live session telemetry\n${additions}`;
      if (next !== original) {
        backupFile(cfgPath);
        fs.writeFileSync(cfgPath, next, "utf8");
      }
      console.log(`[OK] Kimi Code native [[hooks]] installed -> ${cfgPath}`);
    }
  } else {
    console.log(`[INFO] Kimi Code Skill + passive discovery installed; lifecycle hooks skipped by --without-hooks.`);
  }
}

function installQoder() {
  const settingsPath = path.join(HOME, ".qoder", "settings.json");
  wireClaudeStyleJsonHooks(settingsPath, "qoder", "Qoder");
  const skillDst = copySkill(path.join(HOME, ".qoder", "skills", "veil"));
  installSharedAgentsSkill();
  console.log(`[OK] Qoder hooks installed -> ${settingsPath}`);
  if (skillDst) console.log(`[OK] Qoder full Veil Skill installed -> ${skillDst}`);
}

function installQwenCode() {
  const settingsPath = path.join(HOME, ".qwen", "settings.json");
  wireClaudeStyleJsonHooks(settingsPath, "qwen-code", "Qwen Code");
  const skillDst = copySkill(path.join(HOME, ".qwen", "skills", "veil"));
  installSharedAgentsSkill();
  console.log(`[OK] Qwen Code hooks installed -> ${settingsPath}`);
  if (skillDst) console.log(`[OK] Qwen Code full Veil Skill installed -> ${skillDst}`);
}

function installTrae() {
  const hasIntl = fs.existsSync(path.join(HOME, ".trae"));
  const hasCn = fs.existsSync(path.join(HOME, ".trae-cn"));
  const targets = [];
  if (hasCn || !hasIntl) targets.push(path.join(HOME, ".trae-cn"));
  if (hasIntl) targets.push(path.join(HOME, ".trae"));
  for (const dir of targets) {
    const hooksPath = path.join(dir, "hooks.json");
    wireClaudeStyleJsonHooks(hooksPath, "trae", "Trae", { version: 1 });
    const skillDst = copySkill(path.join(dir, "skills", "veil"));
    console.log(`[OK] Trae hooks installed -> ${hooksPath}`);
    if (skillDst) console.log(`[OK] Trae full Veil Skill installed -> ${skillDst}`);
  }
  installSharedAgentsSkill();
}

function installWorkBuddy() {
  const hasWb = fs.existsSync(path.join(HOME, ".workbuddy"));
  const hasCb = fs.existsSync(path.join(HOME, ".codebuddy"));
  const targets = [];
  if (hasCb || !hasWb) targets.push(path.join(HOME, ".codebuddy"));
  if (hasWb) targets.push(path.join(HOME, ".workbuddy"));
  for (const dir of targets) {
    const settingsPath = path.join(dir, "settings.json");
    wireClaudeStyleJsonHooks(settingsPath, "workbuddy", "WorkBuddy");
    const skillDst = copySkill(path.join(dir, "skills", "veil"));
    console.log(`[OK] WorkBuddy / CodeBuddy hooks installed -> ${settingsPath}`);
    if (skillDst) console.log(`[OK] WorkBuddy / CodeBuddy Skill installed -> ${skillDst}`);
  }
  installSharedAgentsSkill();
}

function installZCode(withHooks = true, forceHooks = false) {
  const cfgPath = path.join(HOME, ".zcode", "cli", "config.json");
  const skillDst = copySkill(path.join(HOME, ".zcode", "skills", "veil"));
  installSharedAgentsSkill();
  if (skillDst) console.log(`[OK] ZCode full Veil Skill installed -> ${skillDst}`);

  const cfg = readJsonOrDefault(cfgPath, {});

  // Guard against duplicate telemetry when the native ZCode plugin (`veil-telemetry`) is enabled.
  const pluginEntries = cfg?.plugins && typeof cfg.plugins === "object" ? Object.entries(cfg.plugins) : [];
  const enabledMap =
    cfg?.plugins?.enabled && typeof cfg.plugins.enabled === "object"
      ? Object.entries(cfg.plugins.enabled)
      : [];
  const nativePluginActive = [...pluginEntries, ...enabledMap].some(
    ([k, v]) => /(?:^|\/)veil-telemetry(?:@|$)/.test(k) && v === true,
  );
  if (withHooks && nativePluginActive && !forceHooks) {
    console.log(
      `[INFO] Native ZCode plugin (veil-telemetry) is already enabled — skipping config.json hooks to avoid duplicate telemetry (pass --with-hooks to force).`,
    );
    return;
  }

  if (!withHooks) {
    console.log(`[INFO] ZCode Skill + passive discovery installed; config.json hooks skipped by --without-hooks.`);
    return;
  }

  // ZCode official config.json hook schema:
  //   hooks: { enabled: true, events: { <Event>: [ { hooks: [ { type: "process", command: "node", args: [...], timeoutMs: 3000 } ] } ] } }
  // Notes from ZCode's diagnosing-hooks spec:
  //   - Configuration hooks are disabled by default until `hooks.enabled = true`.
  //   - Exactly 7 events are supported (SessionStart, UserPromptSubmit, PreToolUse, PermissionRequest, PostToolUse, PostToolUseFailure, Stop).
  //   - `matcher` is a case-sensitive regex; omit it to match everything (never use `"*"` which is an invalid regex!).
  const zcodeEvents = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "Stop",
  ];
  cfg.hooks = cfg.hooks && typeof cfg.hooks === "object" && !Array.isArray(cfg.hooks) ? cfg.hooks : {};

  // Clean up any legacy pre-0.3.2 Claude-shaped top-level event arrays under `cfg.hooks`
  for (const legacyEv of [...zcodeEvents, "Notification", "SessionEnd"]) {
    if (Array.isArray(cfg.hooks[legacyEv])) {
      delete cfg.hooks[legacyEv];
    }
  }

  cfg.hooks.enabled = true;
  cfg.hooks.events =
    cfg.hooks.events && typeof cfg.hooks.events === "object" && !Array.isArray(cfg.hooks.events)
      ? cfg.hooks.events
      : {};

  const makeEntry = () => ({
    hooks: [
      {
        type: "process",
        command: "veil",
        args: ["hook", "--source", "zcode"],
        timeoutMs: 5000,
      },
    ],
  });

  for (const ev of zcodeEvents) {
    cfg.hooks.events[ev] = upsertHookEntry(
      cfg.hooks.events[ev],
      ["veil-agent-hook.mjs", '"--source","zcode"'],
      makeEntry,
    );
  }

  writeJsonPretty(cfgPath, cfg);
  console.log(`[OK] ZCode native hooks (hooks.enabled=true + 7 process events) installed -> ${cfgPath}`);
}

function copyDirRecursive(srcDir, destDir) {
  ensureDir(destDir);
  for (const entry of fs.readdirSync(srcDir, { withFileTypes: true })) {
    const srcPath = path.join(srcDir, entry.name);
    const dstPath = path.join(destDir, entry.name);
    if (entry.isDirectory()) {
      copyDirRecursive(srcPath, dstPath);
    } else if (entry.isFile()) {
      fs.copyFileSync(srcPath, dstPath);
    }
  }
}

function auditWslVeilBinary() {
  if (!process.env.WSL_DISTRO_NAME) return;
  const linkPath = path.join(HOME, ".local", "bin", "veil");
  try {
    const stat = fs.lstatSync(linkPath);
    if (stat.isSymbolicLink()) {
      const target = fs.readlinkSync(linkPath);
      if (/\.exe$/i.test(target) || target.startsWith("/mnt/")) {
        fs.unlinkSync(linkPath);
        console.log(
          `[WARN] Removed legacy WSL2 symlink ${linkPath} -> ${target} (spawning Windows veil.exe from WSL2 hooks is prohibited; causes Interop thread leaks).`,
        );
      }
    }
  } catch {
    // Does not exist yet
  }
  if (!fs.existsSync(linkPath)) {
    console.log(
      `[ACTION] Install the native Linux veil CLI inside WSL2 so hooks deliver via zero-interop Inbox:\n` +
        `         curl -fsSL https://raw.githubusercontent.com/kerwin612/veil/main/install.sh | bash -s -- --cli-only`,
    );
  } else {
    console.log(`[OK] Native Linux veil CLI ready inside WSL2 -> ${linkPath}`);
  }
}

function installAntigravity(withHooks = true) {
  installSharedAgentsSkill();
  if (!withHooks) {
    const cfgSkill = copySkill(path.join(HOME, ".gemini", "config", "skills", "veil"));
    const legacySkill = copySkill(path.join(HOME, ".gemini", "antigravity", "skills", "veil"));
    if (cfgSkill) console.log(`[OK] Antigravity Veil Skill installed -> ${cfgSkill}`);
    if (legacySkill) console.log(`[OK] Antigravity legacy Veil Skill installed -> ${legacySkill}`);
    console.log(`[INFO] Antigravity lifecycle hooks skipped by --without-hooks.`);
    return;
  }

  const pluginSrc = path.join(__dirname, "antigravity", "veil-telemetry");
  const pluginDst = path.join(HOME, ".gemini", "config", "plugins", "veil-telemetry");
  copyDirRecursive(pluginSrc, pluginDst);
  // Keep bundled SKILL.md synchronized with the canonical copy.
  copySkill(path.join(pluginDst, "skills", "veil"));
  console.log(`[OK] Antigravity native plugin (veil-telemetry) installed -> ${pluginDst}`);
}

function upsertHookEntry(hookList, markers, entryFactory) {
  const arr = Array.isArray(hookList) ? hookList : [];
  const markerList = Array.isArray(markers) ? markers : [markers];
  const filtered = arr.filter((item) => {
    const serialized = JSON.stringify(item);
    return !markerList.some((m) => serialized.includes(m));
  });
  filtered.push(entryFactory());
  return filtered;
}

function installClaudeCode() {
  const cmd = veilHookCmd("claude-code");
  const settingsPath = path.join(HOME, ".claude", "settings.json");
  const settings = readJsonOrDefault(settingsPath, {});
  settings.hooks = settings.hooks || {};

  const eventsWithMatcher = ["PreToolUse", "PostToolUse", "PostToolUseFailure", "PermissionRequest"];
  const eventsNoMatcher = ["SessionStart", "UserPromptSubmit", "Notification", "Stop", "SessionEnd"];
  const markers = ["veil-claude-hook.mjs", "veil hook --source claude-code"];

  for (const ev of eventsWithMatcher) {
    settings.hooks[ev] = upsertHookEntry(settings.hooks[ev], markers, () => ({
      matcher: "*",
      hooks: [{ type: "command", command: cmd, timeout: 5 }],
    }));
  }
  for (const ev of eventsNoMatcher) {
    settings.hooks[ev] = upsertHookEntry(settings.hooks[ev], markers, () => ({
      hooks: [{ type: "command", command: cmd, timeout: 5 }],
    }));
  }

  writeJsonPretty(settingsPath, settings);
  const skillDst = copySkill(path.join(HOME, ".claude", "skills", "veil"));
  console.log(`[OK] Claude Code native hooks installed -> ${settingsPath}`);
  if (skillDst) console.log(`[OK] Claude Code full Veil Skill installed -> ${skillDst}`);
}

function installGeminiCli() {
  const cmd = veilHookCmd("gemini-cli", { stdoutJson: true });
  const settingsPath = path.join(HOME, ".gemini", "settings.json");
  const settings = readJsonOrDefault(settingsPath, {});
  settings.hooks = settings.hooks || {};
  const markers = ["veil-gemini-hook.mjs", "veil hook --source gemini-cli"];

  for (const ev of ["SessionStart", "BeforeAgent", "BeforeTool", "AfterTool", "Notification", "AfterAgent", "SessionEnd"]) {
    settings.hooks[ev] = upsertHookEntry(settings.hooks[ev], markers, () => ({
      matcher: "*",
      hooks: [{ name: "veil-telemetry", type: "command", command: cmd, timeout: 5000 }],
    }));
  }

  writeJsonPretty(settingsPath, settings);
  const skillDst = copySkill(path.join(HOME, ".gemini", "skills", "veil"));
  console.log(`[OK] Gemini CLI native hooks installed -> ${settingsPath}`);
  if (skillDst) console.log(`[OK] Gemini CLI full Veil Skill installed -> ${skillDst}`);
}

function installCursor() {
  const cmd = veilHookCmd("cursor", { stdoutJson: true });
  const hooksPath = path.join(HOME, ".cursor", "hooks.json");
  const cfg = readJsonOrDefault(hooksPath, { version: 1, hooks: {} });
  cfg.version = cfg.version || 1;
  cfg.hooks = cfg.hooks || {};
  const markers = ["veil-cursor-hook.mjs", "veil hook --source cursor"];

  for (const ev of ["beforeSubmitPrompt", "preToolUse", "postToolUse", "beforeShellExecution", "stop"]) {
    cfg.hooks[ev] = upsertHookEntry(cfg.hooks[ev], markers, () => ({
      command: cmd,
    }));
  }

  writeJsonPretty(hooksPath, cfg);
  const skillDst = copySkill(path.join(HOME, ".cursor", "skills", "veil"));
  console.log(`[OK] Cursor Agent native hooks installed -> ${hooksPath}`);
  if (skillDst) console.log(`[OK] Cursor full Veil Skill installed -> ${skillDst}`);
}

function installOpenCode() {
  const pluginsDir = path.join(HOME, ".config", "opencode", "plugins");
  const dst = copyScript(
    path.join("opencode", "veil-opencode-plugin.js"),
    pluginsDir,
    "veil-opencode-plugin.js",
  );
  console.log(`[OK] OpenCode plugin installed -> ${dst}`);
  const skillDst = copySkill(path.join(HOME, ".config", "opencode", "skills", "veil"));
  if (skillDst) console.log(`[OK] OpenCode full Veil Skill installed -> ${skillDst}`);
}

function installCodexCli() {
  const cfgPath = path.join(HOME, ".codex", "config.toml");
  ensureDir(path.dirname(cfgPath));
  let content = fs.existsSync(cfgPath) ? fs.readFileSync(cfgPath, "utf8") : "";
  const line = `notify = ["veil", "hook", "--source", "codex-cli"]`;
  if (content.includes("veil-codex-notify.mjs")) {
    backupFile(cfgPath);
    content = content.replace(/^\s*notify\s*=.*veil-codex-notify\.mjs.*$/m, line);
    fs.writeFileSync(cfgPath, content, "utf8");
    console.log(`[OK] Codex CLI native notify hook migrated -> ${cfgPath}`);
  } else if (content.includes('"veil", "hook", "--source", "codex-cli"')) {
    console.log(`[OK] Codex CLI native notify hook already up to date -> ${cfgPath}`);
  } else {
    // Check top-level section (before first `[table]` header) for an existing custom `notify`.
    const firstTableIdx = content.search(/^\s*\[/m);
    const head = firstTableIdx >= 0 ? content.slice(0, firstTableIdx) : content;
    const tail = firstTableIdx >= 0 ? content.slice(firstTableIdx) : "";
    if (/^\s*notify\s*=/m.test(head)) {
      console.log(
        `[WARN] Existing custom top-level \`notify\` found in ${cfgPath}; skipping to avoid duplicate TOML key. Set manually to: ${line}`,
      );
    } else {
      backupFile(cfgPath);
      const prefix = head.trimEnd().length > 0 ? `${head.trimEnd()}\n\n` : "";
      const suffix = tail.length > 0 ? `\n${tail}` : "";
      const next = `${prefix}# Veil live session telemetry\n${line}\n${suffix}`;
      fs.writeFileSync(cfgPath, next, "utf8");
      console.log(`[OK] Codex CLI native notify hook installed -> ${cfgPath}`);
    }
  }
  const skillDst = copySkill(path.join(HOME, ".codex", "skills", "veil"));
  if (skillDst) console.log(`[OK] Codex CLI full Veil Skill installed -> ${skillDst}`);
}

/**
 * Upgrade any legacy `~/.veil/integrations/<agent>/*.mjs` copies left behind by v0.9.0 or earlier
 * to the matching v0.9.1 compatibility shim (which forwards to native `veil hook`). Each file is
 * replaced with the shim for *its own* agent, so configs that were not migrated in this run keep
 * working instead of going silent.
 */
const LEGACY_SHIM_SOURCES = {
  "veil-agent-hook.mjs": path.join("shared", "veil-agent-hook.mjs"),
  "veil-claude-hook.mjs": path.join("claude-code", "hooks", "veil-claude-hook.mjs"),
  "veil-gemini-hook.mjs": path.join("gemini-cli", "veil-gemini-hook.mjs"),
  "veil-cursor-hook.mjs": path.join("cursor", "veil-cursor-hook.mjs"),
  "veil-codex-notify.mjs": path.join("codex-cli", "veil-codex-notify.mjs"),
};

function upgradeLegacyHomeHookScripts() {
  if (!fs.existsSync(VEIL_INT_DIR)) return;
  let upgraded = 0;
  function walk(dir) {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) {
        walk(full);
        continue;
      }
      const rel = LEGACY_SHIM_SOURCES[ent.name];
      if (!ent.isFile() || !rel) continue;
      try {
        const shim = fs.readFileSync(path.join(__dirname, rel), "utf8");
        if (fs.readFileSync(full, "utf8") !== shim) {
          fs.writeFileSync(full, shim, "utf8");
          upgraded++;
        }
      } catch {
        // Ignore unreadable files
      }
    }
  }
  try {
    walk(VEIL_INT_DIR);
  } catch {
    // Ignore
  }
  if (upgraded > 0) {
    console.log(
      `[OK] Upgraded ${upgraded} legacy ~/.veil/integrations/*.mjs script(s) to native \`veil hook\` compatibility shims`,
    );
  }
}

function findWslVeilExe() {
  if (process.env.VEIL_EXE && fs.existsSync(process.env.VEIL_EXE)) {
    return process.env.VEIL_EXE;
  }
  try {
    for (const user of fs.readdirSync("/mnt/c/Users")) {
      const marker = `/mnt/c/Users/${user}/AppData/Roaming/veil-rs/veil/config/daemon-exe.txt`;
      if (!fs.existsSync(marker)) continue;
      const winPath = fs.readFileSync(marker, "utf8").trim();
      const m = /^([A-Za-z]):[\\/](.+)$/.exec(winPath);
      if (m) {
        const wslPath = `/mnt/${m[1].toLowerCase()}/${m[2].replace(/\\/g, "/")}`;
        if (fs.existsSync(wslPath)) return wslPath;
      }
    }
  } catch {
    // Ignore
  }
  return "veil.exe";
}

function findLocalVeilCli() {
  if (process.env.VEIL_EXE && fs.existsSync(process.env.VEIL_EXE)) return process.env.VEIL_EXE;
  if (process.env.WSL_DISTRO_NAME) return findWslVeilExe();
  if (process.platform === "win32") {
    const appData = process.env.APPDATA || "";
    const localAppData = process.env.LOCALAPPDATA || "";
    try {
      const marker = path.join(appData, "veil-rs", "veil", "config", "daemon-exe.txt");
      if (fs.existsSync(marker)) {
        const p = fs.readFileSync(marker, "utf8").trim();
        if (p && fs.existsSync(p)) return p;
      }
    } catch {
      // Ignore
    }
    const defaultExe = path.join(localAppData, "Veil", "veil.exe");
    return fs.existsSync(defaultExe) ? defaultExe : "veil.exe";
  }
  const candidates =
    process.platform === "darwin"
      ? [
          "/Applications/Veil.app/Contents/MacOS/veil",
          path.join(HOME, ".local", "bin", "veil"),
          "/usr/local/bin/veil",
        ]
      : [
          path.join(HOME, ".local", "bin", "veil"),
          path.join(HOME, ".local", "share", "veil", "veil"),
          "/usr/local/bin/veil",
        ];
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  return "veil";
}

async function checkVeilHealth() {
  const url = (process.env.VEIL_HTTP_URL || "http://127.0.0.1:17420").replace(/\/$/, "");
  try {
    const res = await fetch(`${url}/api/v1/health`, { signal: AbortSignal.timeout(1000) });
    if (res.ok) {
      console.log(`[OK] Connected to live Veil daemon at ${url}`);
      return;
    }
  } catch {
    // `http-gateway` is opt-in since v0.8.0; fall back to local IPC (`veil status --json`).
  }
  if (process.env.WSL_DISTRO_NAME) {
    // Check Windows daemon liveness via `daemon-runtime.json` without spawning `veil.exe`.
    try {
      const candidateMarkers = [];
      if (process.env.VEIL_CONFIG_DIR) {
        candidateMarkers.push(path.join(process.env.VEIL_CONFIG_DIR, "daemon-runtime.json"));
      }
      if (fs.existsSync("/mnt/c/Users")) {
        for (const user of fs.readdirSync("/mnt/c/Users")) {
          candidateMarkers.push(
            `/mnt/c/Users/${user}/AppData/Roaming/veil-rs/veil/config/daemon-runtime.json`,
          );
        }
      }
      for (const marker of candidateMarkers) {
        if (!fs.existsSync(marker)) continue;
        const parsed = JSON.parse(fs.readFileSync(marker, "utf8"));
        const updated = Number(parsed?.updated_at_ms || 0);
        if (updated > 0 && Date.now() - updated <= 60_000) {
          console.log(`[OK] Connected to live Windows Veil daemon via atomic Inbox (${path.dirname(marker)}/inbox)`);
          return;
        }
      }
    } catch {
      // Ignore
    }
    console.log(`[INFO] Windows Veil daemon is not currently running — launch Veil on Windows and telemetry will flow via Inbox automatically.`);
    return;
  }
  const exe = findLocalVeilCli();
  const ok = await new Promise((resolve) => {
    execFile(exe, ["status", "--json"], { timeout: 1500, windowsHide: true }, (err) => resolve(!err));
  });
  if (ok) {
    console.log(`[OK] Connected to live Veil daemon via local IPC (${exe})`);
    return;
  }
  console.log(`[INFO] Veil daemon is not currently reachable via local IPC (${exe}) or ${url} — launch Veil and telemetry will stream automatically.`);
}

async function main() {
  const { agent, withHooks, forceHooks } = parseArgs();
  const installers = {
    "claude-code": installClaudeCode,
    claude: installClaudeCode,
    "gemini-cli": installGeminiCli,
    gemini: installGeminiCli,
    cursor: installCursor,
    opencode: installOpenCode,
    "codex-cli": installCodexCli,
    codex: installCodexCli,
    "kimi-code": () => installKimiCode(withHooks, forceHooks),
    kimi: () => installKimiCode(withHooks, forceHooks),
    zcode: () => installZCode(withHooks, forceHooks),
    workbuddy: installWorkBuddy,
    codebuddy: installWorkBuddy,
    qoder: installQoder,
    "qwen-code": installQwenCode,
    qwen: installQwenCode,
    trae: installTrae,
    "trae-cn": installTrae,
    antigravity: () => installAntigravity(withHooks),
    agy: () => installAntigravity(withHooks),
  };

  if (agent === "all") {
    let installed = 0;
    if (fs.existsSync(path.join(HOME, ".claude"))) {
      installClaudeCode();
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".gemini"))) {
      installGeminiCli();
      installed++;
    }
    if (
      fs.existsSync(path.join(HOME, ".gemini", "antigravity-cli")) ||
      fs.existsSync(path.join(HOME, ".gemini", "antigravity")) ||
      fs.existsSync(path.join(HOME, ".gemini", "antigravity-ide")) ||
      fs.existsSync(path.join(HOME, ".gemini", "config"))
    ) {
      installAntigravity(withHooks);
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".cursor"))) {
      installCursor();
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".config", "opencode"))) {
      installOpenCode();
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".codex"))) {
      installCodexCli();
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".kimi-code")) || fs.existsSync(path.join(HOME, ".kimi"))) {
      installKimiCode(withHooks, forceHooks);
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".zcode"))) {
      installZCode(withHooks, forceHooks);
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".workbuddy")) || fs.existsSync(path.join(HOME, ".codebuddy"))) {
      installWorkBuddy();
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".qoder"))) {
      installQoder();
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".qwen"))) {
      installQwenCode();
      installed++;
    }
    if (fs.existsSync(path.join(HOME, ".trae")) || fs.existsSync(path.join(HOME, ".trae-cn"))) {
      installTrae();
      installed++;
    }
    installSharedAgentsSkill();
    if (installed === 0) {
      console.log("No specific agent config directories detected yet (installed universal ~/.agents/skills/veil/SKILL.md).");
      console.log("To wire a specific agent explicitly, run e.g.:");
      console.log("  node integrations/install.mjs --agent claude-code | kimi-code | zcode | workbuddy | qoder | qwen-code | trae");
    }
  } else if (installers[agent]) {
    installers[agent]();
  } else {
    console.error(
      `Unknown agent "${agent}". Supported: antigravity (agy), claude-code, gemini-cli, cursor, opencode, codex-cli, kimi-code, zcode, workbuddy, qoder, qwen-code, trae, all`,
    );
    process.exit(1);
  }

  upgradeLegacyHomeHookScripts();
  auditWslVeilBinary();
  await checkVeilHealth();
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
