#!/usr/bin/env node
/**
 * Deprecated legacy JS hook stub (retired in Veil v0.9.1).
 *
 * All coding agents now invoke Veil's native `veil hook --source <agent>` CLI directly
 * (zero Node.js, zero open port, and zero-interop atomic Inbox inside WSL2).
 * Re-run `node integrations/install.mjs --agent <agent>` to migrate existing configs.
 */
process.stderr.write(
  "[veil] Legacy JS hook retired in v0.9.1. Re-run `node integrations/install.mjs --agent <agent>` to switch to native `veil hook`.\n",
);
process.stdout.write("{}\n");
