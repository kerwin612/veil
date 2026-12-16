/**
 * Official Veil Agent-Side Plugin for OpenCode.
 * Drop into `~/.config/opencode/plugins/veil-opencode-plugin.js` (or `.opencode/plugins/`).
 *
 * Thin in-process adapter that serializes normalized events to Veil's native `veil hook --source opencode`
 * CLI (native local IPC on Windows/macOS/Linux; zero-interop atomic Inbox inside WSL2).
 */

import { execFile } from "node:child_process";

const VEIL_BIN = process.env.VEIL_EXE || "veil";
let chain = Promise.resolve();

function emitEvent(payload) {
  const json = JSON.stringify(payload);
  chain = chain.then(
    () =>
      new Promise((resolve) => {
        try {
          execFile(
            VEIL_BIN,
            ["hook", "--source", "opencode", "--payload", json],
            {
              timeout: 3000,
              windowsHide: true,
              shell: process.platform === "win32" && /\.(cmd|bat)$/i.test(VEIL_BIN),
            },
            () => resolve(),
          );
        } catch {
          resolve();
        }
      }),
  );
  return chain;
}

export const VeilTelemetryPlugin = async ({ directory }) => {
  const cwd = directory ? String(directory) : process.cwd();

  return {
    event: async ({ event }) => {
      const type = event?.type || "";
      const props = event?.properties || {};
      const session_id = String(props.sessionID || props.session?.id || "default");

      if (type === "session.status") {
        const st = props.status?.type || props.status;
        if (st === "busy" || st === "running") {
          emitEvent({ event: "turn.started", session_id, cwd });
        }
      } else if (type === "session.idle") {
        emitEvent({ event: "session.idle", session_id, cwd, summary: "Turn complete" });
      } else if (type === "session.error") {
        const error = String(props.error?.message || "Session error").slice(0, 100);
        emitEvent({ event: "session.error", session_id, cwd, error });
      } else if (type === "permission.updated" || type === "permission.asked") {
        const message = String(props.title || props.permission || "Tool permission required").slice(0, 84);
        emitEvent({ event: "permission.asked", session_id, cwd, message });
      } else if (type === "permission.replied") {
        const resp = typeof props.response === "string" ? props.response.toLowerCase() : "";
        const approved = resp ? resp !== "reject" && resp !== "denied" : props.approved !== false;
        emitEvent({ event: "permission.replied", session_id, cwd, approved });
      }
    },
    "tool.execute.before": async (input) => {
      emitEvent({
        event: "tool.execute.before",
        session_id: String(input?.sessionID || "default"),
        cwd,
        tool_name: String(input?.tool || "tool"),
      });
    },
    "tool.execute.after": async (input) => {
      emitEvent({
        event: "tool.execute.after",
        session_id: String(input?.sessionID || "default"),
        cwd,
        tool_name: String(input?.tool || "tool"),
        ok: !input?.error,
      });
    },
  };
};

export default VeilTelemetryPlugin;
