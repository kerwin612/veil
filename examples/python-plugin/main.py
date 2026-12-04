#!/usr/bin/env python3
"""Zero-dependency Python 3 Veil plugin example.

Demonstrates:
1. Stdio JSON-RPC Hello handshake
2. Publishing to `custom/python-hello/summary` (`bus.publish`)
3. Subscribing to `snapshot_changed` (`bus.subscribe`)
4. Handling interactive `ui_action` button clicks (`ActionButton`)
"""

import json
import sys
import threading
import time
from datetime import datetime, timezone

NS = "python-hello"
stdout_lock = threading.Lock()
state = {"clicks": 0, "revisions": 0}


def send(msg: dict) -> None:
    line = json.dumps(msg, separators=(",", ":"))
    with stdout_lock:
        sys.stdout.write(line + "\n")
        sys.stdout.flush()


def publish_summary() -> None:
    now = datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")
    summary = f"clicks={state['clicks']} · bus_rev={state['revisions']}"
    send(
        {
            "kind": "request",
            "request": {
                "type": "publish_channel",
                "entry": {
                    "namespace": NS,
                    "key": "summary",
                    "value": summary,
                    "ttl_secs": 60,
                    "updated_at": now,
                },
            },
        }
    )


def reader_loop() -> None:
    for raw in sys.stdin:
        raw = raw.strip()
        if not raw:
            continue
        try:
            msg = json.loads(raw)
        except json.JSONDecodeError:
            continue

        kind = msg.get("kind")
        if kind == "event":
            ev = msg.get("event")
            payload = msg.get("payload") or {}
            if ev == "snapshot_changed":
                state["revisions"] = payload.get("revision", state["revisions"])
            elif ev == "ui_action" and payload.get("action") == "increment":
                state["clicks"] += 1
                publish_summary()
        elif kind == "shutdown":
            return


def main() -> None:
    send({"kind": "hello", "protocol_version": 1})
    threading.Thread(target=reader_loop, daemon=True).start()
    while True:
        publish_summary()
        time.sleep(5)


if __name__ == "__main__":
    main()
