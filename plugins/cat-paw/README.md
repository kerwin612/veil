# Cat Paw Overlay (`cat-paw`)

A **zero-code declarative Veil plugin** serving as the official reference template for Veil's **Spatial Lock Screen Overlay (`[[overlays]]`)** and **Live Anchor Geometry (`AnchorBox`)** ecosystem.

> **Authoring your own mascot (puppy, bird, ant, drone, ghost)?**
> `cat-paw` has zero special privileges in Veil Core. Copy this folder into `veil plugin dir` as `plugins/my-mascot/`, change `id`, draw your own `16×16`..`64×64` pixel frames, and pick `kind = "pointer_sprite"` and/or `kind = "spatial_actor"`!

## Included Overlays

### 1. `cat-paw:cursor` (`kind = "pointer_sprite"`)
Mouse / Remote Desktop / CUA companion cursor rendered at 60fps inside Veil's `WDA_EXCLUDEFROMCAPTURE` Lock Screen:
- Follows cursor smoothly across monitors & DPI scales while remaining **100% invisible to Remote Desktop and Computer-Use Agents** (never hides the OS cursor).
- Squishes on click with expanding sakura-pink ripples, leaves fading pink paw prints, and highlights the exact hovered card's `AnchorBox` border.

### 2. `cat-paw:roamer` (`kind = "spatial_actor"`)
**Zero-mouse, event-driven full-screen spatial companion** (works live on Lock Screen, Safe Preview, and zero-input `veil capture lock` demos!):
- **Declarative Event Rules (`[[rules]]`)**:
  - `agent_failed` / `agent_attention` / `agent_done` → darts to `builtin:agents` and taps it with a glowing border & micro-bubble (`FAILED!`, `NEEDS YOU!`, `TASK DONE!`).
  - `channel:notice/owner` / `channel:notice` → runs over to `away-notice:banner` (falling back to `builtin:stage` / `builtin:clock`) and taps it with `NEW NOTICE`.
- **Autonomous Idle Patrol (`idle_wander = true`)**: gently strolls between live anchored cards every 7s, leaving fading pink paw prints along its path.
- **Live Bus Director Control (`custom/cat-paw/actor`)**: any script, process plugin, or AI Agent can steer the companion directly to ANY card or `(x, y)` coordinate with a single Bus message:
  ```bash
  veil channel publish cat-paw actor '{"target_anchor":"builtin:widgets","align":"top_right","pose":"tap","bubble":"GPU HOT!"}' --ttl 20
  ```
- **Safety First**: strictly yields to the reserved `builtin:unlock_hud` zone so the unlock bar is never obscured.

## Enable

- **Control Center**: Open **Surfaces → Lock → SPATIAL LOCK OVERLAYS** and toggle **Cat Paw Cursor** and/or **Cat Paw Roamer**.
- **CLI**:
  ```bash
  veil overlay enable cat-paw:roamer
  veil overlay enable cat-paw:cursor
  veil overlay list
  ```
