# `http-gateway` — Official Veil HTTP Telemetry Gateway Plugin

An isolated, least-privilege Veil plugin (built 100% on `veil-sdk`) that exposes Veil's loopback HTTP/1.1 API (`127.0.0.1:17420`) so **Veil's security microkernel binds zero TCP ports**.

## Why a Plugin Instead of Inside the Kernel?
1. **Strict Least-Privilege Security**: `http-gateway` only declares `bus.publish`. Even if an external client sends `POST /api/v1/rpc` with `{"type":"unlock"}`, `{"type":"shutdown"}`, or `{"type":"lock"}`, Veil's `PluginHost` automatically rejects it (`403 Forbidden`).
2. **One-Click Control**: Disable `HTTP Telemetry Gateway` in **Control Center → Plugins** to close TCP port `17420` immediately without editing configs.
3. **Zero Core Bloat**: Serves as the reference template for community protocol bridges (WebSocket, MQTT, MCP servers).

## Configuration (Environment in `plugin.toml`)
- `VEIL_HTTP_BIND`: Loopback bind address (default `127.0.0.1:17420`).
- `VEIL_HTTP_TOKEN`: Optional Bearer token required on all endpoints except `GET /api/v1/health`.
