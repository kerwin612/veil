# Official Layout Plugin Template: `minimal-hud`

A **zero-code declarative layout plugin** (`permissions = ["layout.provide"]`) demonstrating how any developer can replace Veil's Lock Screen and Panel layouts using native GPU primitives — while remaining 100% orthogonal to `agent-radar`, CLI reports, and other Bus publishers.

## Try It Out

```powershell
# 1. Switch Lock Screen primary monitor to minimal-hud:lock (explicit user arbitration)
veil layout use lock minimal-hud:lock

# 2. Create a Panel bound to minimal-hud:panel (Ultra-Slim Corner Pill)
veil panel add corner-pill --title "Corner Pill" --layout minimal-hud:panel --z-order topmost
```
