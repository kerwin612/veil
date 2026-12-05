/**
 * Official Veil Agent-Side Plugin for OpenCode.
 * Drop into `~/.config/opencode/plugins/veil-opencode-plugin.js` (or `.opencode/plugins/`).
 * Zero dependencies, fail-open, streams live session/tool/permission events to Veil.
 */

import { execFile } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

let cachedWslVeilExe;

function findWslVeilExe() {
  if (cachedWslVeilExe !== undefined) return cachedWslVeilExe;
  if (process.env.VEIL_EXE && fs.existsSync(process.env.VEIL_EXE)) {
    cachedWslVeilExe = process.env.VEIL_EXE;
    return cachedWslVeilExe;
  }
  try {
    for (const user of fs.readdirSync("/mnt/c/Users")) {
      const marker = `/mnt/c/Users/${user}/AppData/Roaming/veil-rs/veil/config/daemon-exe.txt`;
      if (!fs.existsSync(marker)) continue;
      const winPath = fs.readFileSync(marker, "utf8").trim();
      const m = /^([A-Za-z]):[\\/](.+)$/.exec(winPath);
      if (m) {
        const wslPath = `/mnt/${m[1].toLowerCase()}/${m[2].replace(/\\/g, "/")}`;
        if (fs.existsSync(wslPath)) {
          cachedWslVeilExe = wslPath;
          return cachedWslVeilExe;
        }
      }
    }
  } catch {
    // Ignore
  }
  cachedWslVeilExe = "veil.exe";
  return cachedWslVeilExe;
}

function pushViaWslInterop(endpoint, body) {
  let args = null;
  if (endpoint === "/api/v1/agents" && body?.id && body?.title) {
    const cliStatus = body.status === "waiting_attention" ? "waiting" : (body.status || "running");
    args = ["report", "--id", String(body.id), "--title", String(body.title), "--status", String(cliStatus)];
    if (body.progress !== undefined && body.progress !== null) args.push("--progress", String(body.progress));
    if (body.step) args.push("--step", String(body.step));
    if (body.source) args.push("--source", String(body.source));
    if (Array.isArray(body.tags)) {
      for (const t of body.tags) args.push("--tag", String(t));
    }
    if (body.ttl_secs !== undefined && body.ttl_secs !== null) args.push("--ttl", String(body.ttl_secs));
    if (body.pinned) args.push("--pin");
  } else if (endpoint === "/api/v1/logs" && body?.message) {
    args = ["log", "--source", String(body.source || "agent"), "--level", String(body.level || "info"), "--", String(body.message)];
  } else if (endpoint === "/api/v1/channels" && body?.namespace && body?.key) {
    args = ["channel", "publish", String(body.namespace), String(body.key), JSON.stringify(body.value ?? "")];
    if (body.ttl_secs !== undefined && body.ttl_secs !== null) args.push("--ttl", String(body.ttl_secs));
  } else if (endpoint === "/api/v1/stage" && body?.key) {
    const { key, ttl_secs, ...rest } = body;
    args = ["channel", "publish", "stage", String(key), JSON.stringify(rest)];
    if (ttl_secs !== undefined && ttl_secs !== null) args.push("--ttl", String(ttl_secs));
  }
  if (!args) return Promise.resolve();
  return new Promise((resolve) => {
    execFile(findWslVeilExe(), args, { timeout: 1500, windowsHide: true }, () => resolve());
  });
}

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
    if (process.env.WSL_DISTRO_NAME) {
      await pushViaWslInterop(endpoint, body);
    }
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
    const tasks = [postJson("/api/v1/agents", payload)];
    if (opts.logLevel) {
      tasks.push(
        postJson("/api/v1/logs", {
          source: "opencode",
          level: opts.logLevel,
          message: `${title}: ${step}`,
        }),
      );
    }
    if (opts.terminal) {
      const seq = String(Math.floor(Date.now() / 100) % 100000).padStart(5, "0");
      tasks.push(
        postJson("/api/v1/channels", {
          namespace: "terminal",
          key: `opencode-${seq}`,
          ttl_secs: 300,
          value: {
            prefix: `opencode/${project}`,
            text: step,
            tone: status === "waiting_attention" ? "warn" : status === "failed" ? "danger" : "info",
          },
        }),
      );
    }
    if (status === "waiting_attention" || status === "failed" || status === "done") {
      tasks.push(
        postJson("/api/v1/stage", {
          key: id,
          title: `${title} · ${status === "done" ? "COMPLETE" : status === "failed" ? "ERROR" : "NEEDS INPUT"}`,
          subtitle: "opencode",
          text: step,
          badge: status === "done" ? "DONE" : status === "failed" ? "ERROR" : "ATTENTION",
          tone: status === "done" ? "success" : status === "failed" ? "danger" : "warn",
          priority: status === "done" ? 10 : 25,
          spotlight: status !== "done",
          ttl_secs: status === "done" ? 240 : 600,
        }),
      );
      if (status === "waiting_attention") {
        tasks.push(
          postJson("/api/v1/channels", {
            namespace: "notice",
            key: id,
            ttl_secs: 600,
            value: { text: `${title}: ${step}`, tag: "OPENCODE", tone: "warn" },
          }),
        );
      }
    }
    await Promise.all(tasks);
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
      await report(input?.sessionID, "running", `Running ${tool}`, { terminal: true });
    },
    "tool.execute.after": async (input) => {
      const tool = input?.tool || "tool";
      await report(input?.sessionID, "running", `Finished ${tool} · reasoning`);
    },
  };
};

export default VeilTelemetryPlugin;
