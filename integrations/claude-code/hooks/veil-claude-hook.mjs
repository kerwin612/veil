#!/usr/bin/env node
/**
 * Deprecated legacy JS hook stub (retired in Veil v0.9.1).
 *
 * Claude Code now invokes Veil's native `veil hook --source claude-code` CLI directly.
 * Re-run `node integrations/install.mjs --agent claude-code` to migrate existing configs.
 */
process.stderr.write(
  "[veil] Legacy JS hook retired in v0.9.1. Re-run `node integrations/install.mjs --agent claude-code` to switch to native `veil hook`.\n",
);
process.stdout.write("{}\n");
