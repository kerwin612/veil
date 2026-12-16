#!/usr/bin/env node
/**
 * Legacy JS hook compatibility shim (Veil >= 0.9.1).
 *
 * Older agent configs may still point at this script. It no longer talks to Veil itself:
 * it forwards the event once to the native `veil hook --source <agent>` CLI (single spawn,
 * stdin passed through, no kill-on-timeout) and always exits 0 (fail-open).
 *
 * Inside WSL2, `veil` must be the native Linux CLI (`install.sh --cli-only`); a legacy
 * symlink to Windows `veil.exe` is refused by veil.exe itself, so it cannot trigger #16.
 *
 * Re-run `node integrations/install.mjs --agent <agent>` to call `veil hook` directly
 * and drop the Node.js hop entirely.
 */
import { spawn } from "node:child_process";

const DEFAULT_SOURCE = "claude-code";
const STDOUT_JSON = false;
const PAYLOAD_FROM_ARGV = false;

const argv = process.argv.slice(2);
let source = DEFAULT_SOURCE;
let title = null;
const positional = [];
for (let i = 0; i < argv.length; i++) {
  if (argv[i] === "--source" && argv[i + 1]) source = argv[++i];
  else if (argv[i] === "--title" && argv[i + 1]) title = argv[++i];
  else if (!argv[i].startsWith("--")) positional.push(argv[i]);
}

const args = ["hook", "--source", source];
if (title) args.push("--title", title);
const payload = PAYLOAD_FROM_ARGV ? positional[positional.length - 1] : undefined;
if (payload) args.push("--payload", payload);

let finished = false;
function finish() {
  if (finished) return;
  finished = true;
  if (STDOUT_JSON) process.stdout.write("{}\n");
  process.exit(0);
}

try {
  const child = spawn(process.env.VEIL_EXE || "veil", args, {
    stdio: [payload ? "ignore" : "inherit", "ignore", "ignore"],
    windowsHide: true,
  });
  child.on("error", () => {
    process.stderr.write(
      "[veil] native `veil` CLI not found on PATH; re-run integrations/install.mjs (WSL2: install.sh --cli-only).\n",
    );
    finish();
  });
  child.on("exit", finish);
} catch {
  finish();
}
