# Official Layout Plugin Template: `minimal-hud`

A **zero-code declarative layout plugin** (`permissions = ["layout.provide"]`) demonstrating how any developer can completely replace Veil's official Lock Screen and Floating HUD layouts using native GPU primitives — while remaining 100% orthogonal to `agent-radar`, CLI reports, and other Bus publishers.

## Try It Out

```powershell
# 1. Install bundled official plugins into Veil's plugins directory
veil plugin install-official

# 2. Switch Lock Screen primary monitor to minimal-hud:lock (explicit user arbitration)
veil layout use lock minimal-hud:lock

# 3. Switch Floating Ghost HUD to minimal-hud:hud and turn it on
veil layout use hud minimal-hud:hud
veil surface hud on
```
