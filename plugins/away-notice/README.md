# `away-notice` — Declarative Away Notice Board Plugin

A **zero-code, pure-TOML** Veil plugin (`layout.provide` only) that turns your Lock Screen, Floating HUD, or Desktop Board into a large-print away message board for colleagues walking by — driven live through Veil's generic `custom/notice/*` Bus channel.

## What It Provides
1. **Composable Module (`away-notice:banner`)**: Toggle ON and move to the top (`↑`) of **Lock Screen**, **Floating HUD**, or **Desktop Board** in **Control Center → Surfaces → Surface Modules**.
2. **Full-Screen Notice Lock Layout (`away-notice:lock`)**: Optional giant-typography lock screen centered on your away message + live clock + active AI agent count.

## Usage (CLI or HTTP, Works Live While Locked!)

### CLI
```powershell
# Publish a main message (updates live even while locked)
veil channel publish notice message '"去楼下取快递，10分钟回来"'

# Optional: badge tag, return ETA, and contact line
veil channel publish notice tag '"外出开会"'
veil channel publish notice eta '"15:30 回来"'
veil channel publish notice contact '"急事请打我微信语音 / 电话 138-xxxx-xxxx"'

# Optional: auto-expire after 1 hour
veil channel publish notice message '"外出午餐，13:30 回来"' --ttl 3600

# Clear when you return
veil channel remove notice message
veil channel remove notice contact
veil channel remove notice eta
veil channel remove notice tag
```

### Loopback HTTP (`plugins/http-gateway`)
```bash
curl -X POST http://127.0.0.1:17420/api/v1/channels \
  -H "Content-Type: application/json" \
  -d '{"namespace":"notice","key":"message","value":"In a meeting until 15:30 — ping me on Slack if urgent"}'
```

### Tell Your AI Agent Remotely
> "Run `veil channel publish notice message '\"In a meeting, back at 15:30\"'` and `veil channel publish notice contact '\"Call me if urgent\"'` so my lock screen shows this note."
