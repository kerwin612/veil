# Away Notice Board (`away-notice`)

Zero-code declarative multi-source notice board plugin for **Veil**. Built purely on Veil's generic `SlotChannelFeed` layout node and declarative `[[controls]]` form schema — **zero business logic inside the Veil kernel**.

## Features
- **Human GUI Input**: Open **Plugins → Away Notice Board → Controls** (or click **`Input →`** directly on the enabled module in `Surfaces`) to type, pin, set optional auto-clear TTL, and manage live notices.
- **Multi-Source Isolation**: Your pinned notice lives on `custom/notice/owner`, while each AI Agent publishes to its own key (`custom/notice/claude`, `custom/notice/codex`, etc.) so agents **never overwrite your pinned away message**.
- **Pinned Hero + Multi-Agent Stack**: Pinned entries render first in large print; unpinned notes from multiple agents render cleanly below sorted newest-first with source badge and timestamp.

## CLI / Agent Examples

```powershell
# Post a pinned owner notice (same slot as the Veil GUI)
veil channel publish notice owner '{"text":"Out for lunch, back at 13:30","tag":"AWAY NOTICE","meta":"Call on WeChat","pinned":true,"tone":"warn"}'

# An AI Agent posts its own independent note (does NOT overwrite owner!)
veil channel publish notice claude '"PR #42 refactor ready for review"'
veil channel publish notice codex '{"text":"Nightly tests 27/27 green","tag":"CODEX","tone":"success"}'

# Clear a single source
veil channel remove notice claude
```
