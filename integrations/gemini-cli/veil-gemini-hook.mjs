#!/usr/bin/env node
/**
 * Deprecated legacy JS hook stub (retired in Veil v0.9.1).
 *
 * Gemini CLI now invokes Veil's native `veil hook --source gemini-cli --stdout-json` CLI directly.
 * Re-run `node integrations/install.mjs --agent gemini-cli` to migrate existing configs.
 */
process.stderr.write(
  "[veil] Legacy JS hook retired in v0.9.1. Re-run `node integrations/install.mjs --agent gemini-cli` to switch to native `veil hook`.\n",
);
process.stdout.write("{}\n");
