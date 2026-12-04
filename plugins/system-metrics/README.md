# Official Plugin: `system-metrics`

A clean, single-responsibility hardware telemetry plugin (`permissions = ["bus.publish"]`) separated from `agent-radar`.

Publishes:
- `std/widgets`: `HOST CPU`, `HOST MEMORY`, and per-volume `DISK <mount>` (free space + used/total progress bar with automatic warning/danger thresholds).
- `custom/system-metrics`: `host_cpu`, `host_memory`, `disks_summary` for custom Layout plugins.

Users who already run another system monitor can independently disable `system-metrics` in **Veil Control Center → Plugins** without affecting `agent-radar`.
