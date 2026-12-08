# `http-gateway` — Official Veil HTTP Telemetry Gateway Plugin

An isolated, least-privilege Veil plugin (built on `veil-sdk`) that exposes Veil's loopback HTTP/1.1 bridge (`127.0.0.1:17420`) for external Agent hooks, scripts, and optional Panel orchestration.

## Why a Plugin Instead of Inside the Kernel?
1. **Strict Least-Privilege & Opt-In Capability Grants**: By default `http-gateway` runs with only `bus.publish` + `display.wake`. High-capability Panel orchestration (`panel.control` and `panel.manage`) is declared under `optional_permissions` and stays **denied (`403 Forbidden`) by default** until the user explicitly grants it in **Control Center → Plugins** or via `veil plugin grant http-gateway panel.control` / `panel.manage` (activating live without restart). Privileged kernel RPCs (`unlock`, `shutdown`, `lock`, `set_plugin_grant`) are permanently forbidden.
2. **One-Click Control**: Disable `HTTP Telemetry Gateway` in **Control Center → Plugins** to close TCP port `17420` immediately without editing configs.
3. **Zero Core Bloat**: Serves as the reference template for community protocol bridges (WebSocket, MQTT, MCP servers).

## Key Endpoints (`http://127.0.0.1:17420`)
- Read & Discovery: `GET /api/v1/health`, `/api/v1/guide`, `/api/v1/status`, `/api/v1/snapshot`, `/api/v1/layouts`, `/api/v1/modules`, `/api/v1/overlays`, `/api/v1/geometry`, `/api/v1/panels`, `/api/v1/plugins`
- Telemetry & Wake: `POST /api/v1/agents`, `/api/v1/widgets`, `/api/v1/logs`, `/api/v1/channels`, `/api/v1/stage`, `/api/v1/display/wake`
- Opt-In Panel Orchestration (requires user grant): `POST /api/v1/panels` (`panel.manage`), `PATCH /api/v1/panels/:id` (`panel.control`), `DELETE /api/v1/panels/:id` (`panel.manage`)

## Configuration (Environment in `plugin.toml`)
- `VEIL_HTTP_BIND`: Loopback bind address (default `127.0.0.1:17420`).
- `VEIL_HTTP_TOKEN`: Optional Bearer token required on all endpoints except `GET /api/v1/health`.
