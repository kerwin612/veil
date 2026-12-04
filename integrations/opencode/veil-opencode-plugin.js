/**
 * Official Veil Agent-Side Plugin for OpenCode.
 * Drop into `~/.config/opencode/plugins/veil-opencode-plugin.js` (or `.opencode/plugins/`).
 * Zero dependencies, fail-open, streams live session/tool/permission events to Veil.
 */

import path from "node:path";

async function postJson(endpoint, body) {
  const veilUrl = (process.env.VEIL_HTTP_URL || "http://127.0.0.1:17420").replace(/\/$/, "");
  const veilToken = process.env.VEIL_AUTH_TOKEN || "";
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 800);
  try {
    const headers = { "Content-Type": "application/json" };
    if (veilToken) headers["Authorization"] = `Bearer ${veilToken}`;
    await fetch(`${veilUrl}${endpoint}`, {
      method: "POST",
      headers,
      body: JSON.stringify(body),
      signal: controller.signal,
    });
  } catch {
    // Fail-open if Veil is not running.
  } finally {
    clearTimeout(timer);
  }
}

export const VeilTelemetryPlugin = async ({ directory }) => {
  const project = directory ? path.basename(String(directory)) : "workspace";
  const title = `OpenCode · ${project}`;
  const defaultId = `opencode-${project.toLowerCase().replace(/[^a-z0-9_-]/g, "").slice(0, 18) || "session"}`;

  const report = async (sessionId, status, step, opts = {}) => {
    const id = sessionId ? `opencode-${String(sessionId).slice(0, 22)}` : defaultId;
    const payload = {
      id,
      title,
      source: "opencode",
      status,
      step,
      tags: ["opencode", project].filter(Boolean),
      ttl_secs: status === "running" ? 300 : null,
      pinned: Boolean(opts.pinned),
    };
    if (opts.progress !== undefined) payload.progress = opts.progress;
    await postJson("/api/v1/agents", payload);
    if (opts.logLevel) {
      await postJson("/api/v1/logs", {
        source: "opencode",
        level: opts.logLevel,
        message: `${title}: ${step}`,
      });
    }
  };

  return {
    event: async ({ event }) => {
      const type = event?.type || "";
      const props = event?.properties || {};
      const sid = props.sessionID || props.session?.id;

      if (type === "session.status") {
        const st = props.status?.type || props.status;
        if (st === "busy" || st === "running") {
          await report(sid, "running", "Agent working...");
        } else if (st === "idle") {
          await report(sid, "done", "Turn complete · idle", { progress: 100.0 });
        }
      } else if (type === "session.idle") {
        await report(sid, "done", "Turn complete", { progress: 100.0, logLevel: "success" });
      } else if (type === "session.error") {
        const msg = props.error?.message || "Session error";
        await report(sid, "failed", String(msg).slice(0, 100), { pinned: true, logLevel: "error" });
      } else if (type === "permission.updated" || type === "permission.asked") {
        const desc = props.title || props.permission || "Tool permission required";
        await report(sid, "waiting_attention", `Approval needed: ${String(desc).slice(0, 80)}`, {
          pinned: true,
          logLevel: "warn",
        });
      }
    },
    "tool.execute.before": async (input) => {
      const tool = input?.tool || "tool";
      await report(input?.sessionID, "running", `Running ${tool}`);
    },
    "tool.execute.after": async (input) => {
      const tool = input?.tool || "tool";
      await report(input?.sessionID, "running", `Finished ${tool} · reasoning`);
    },
  };
};

export default VeilTelemetryPlugin;
