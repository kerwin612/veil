#!/usr/bin/env node
/**
 * Deprecated legacy JS hook stub (retired in Veil v0.9.1).
 *
 * Codex CLI now invokes Veil's native `veil hook --source codex-cli` directly via `notify`.
 * Re-run `node integrations/install.mjs --agent codex-cli` to migrate existing configs.
 */
process.stderr.write(
  "[veil] Legacy JS hook retired in v0.9.1. Re-run `node integrations/install.mjs --agent codex-cli` to switch to native `veil hook`.\n",
);
process.stdout.write("{}\n");
