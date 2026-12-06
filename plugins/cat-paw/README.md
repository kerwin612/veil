# Cat Paw Overlay (`cat-paw`)

A **zero-code declarative Veil plugin** demonstrating Veil's **Spatial Lock Screen Overlay (`[[overlays]]`)** and **Live Anchor Geometry (`AnchorBox`)** ecosystem.

## What It Does

When enabled on the Lock Screen (`cat-paw:cursor`), Veil renders a 60fps GPU-accelerated pixel-art cat paw above your Lock Screen cards:

- **Live Pointer Companion**: Tracks cursor movement smoothly across monitors and DPI scales while remaining **100% invisible to Remote Desktop (RDP/Parsec/RustDesk/ToDesk) and Computer-Use Agents** (`WDA_EXCLUDEFROMCAPTURE`), without hiding or modifying your OS cursor.
- **Squish & Click Ripples**: Squishes into a playful "pat!" pose on left-click with a sakura-pink ripple.
- **Fading Paw-Print Trails**: Drops tiny pink paw prints along your cursor path that gently fade away.
- **Spatial Card-Hover Glow**: Reads Veil's live `AnchorBox` geometry (`builtin:agents`, `builtin:widgets`, `builtin:logs`, `builtin:clock`, `away-notice:banner`, etc.) so hovering over any card lights up its exact border in real time.
- **Safety First**: Automatically yields to the reserved `builtin:unlock_hud` safe zone so the unlock bar is never obscured.
- **Dynamic Sprite Override**: Any script or agent can even swap the live sprite frame on the fly by publishing a `PixelFrame` JSON payload to Bus channel `cat-paw/sprite`!

## Enable

- **Control Center**: Open **Surfaces → Lock** and toggle **Cat Paw Cursor** under **SPATIAL LOCK OVERLAYS**.
- **CLI**:
  ```bash
  veil overlay enable cat-paw:cursor
  veil overlay list
  ```
- **`config.toml`**:
  ```toml
  [surfaces]
  lock_overlays = ["cat-paw:cursor"]
  ```
