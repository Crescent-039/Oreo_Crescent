"""Minimal blind playtester. Needs only the owner's *guest* token and port.

python guest.py session.json [--turn n] [--choice n] [--wait n]
The connection document contains only {"port":..., "token":"..."} for a local
blind game. Omit --turn to read. Never share the owner's service credential.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import socket
import time


def rpc(port, token, method, params=None, *, timeout=20):
    q = dict(jsonrpc="2.0", id=1, method=method, params=params or {}, token=token)
    with socket.create_connection(("127.0.0.1", port), timeout=timeout) as client:
        client.sendall(json.dumps(q, ensure_ascii=False).encode() + b"\n")
        with client.makefile("rb") as stream:
            response = json.loads(stream.readline((16 << 20) + 1))
    if "error" in response:
        raise ValueError(response["error"]["message"])
    return response["result"]


def wait_screen(port, token):
    stop = time.monotonic() + 100
    while time.monotonic() < stop:
        screen = rpc(port, token, "blind.observe")
        if screen["state"] != "running":
            return screen
        time.sleep(.25)
    raise TimeoutError("Read the screen again without repeating the action")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("session", type=Path)
    parser.add_argument("--turn", type=int)
    parser.add_argument("--choice", type=int)
    parser.add_argument("--wait", type=int, default=1)
    parser.add_argument("--step-empty", action="store_true",
                        help="pause also on observations without any buttons")
    a = parser.parse_args()
    if a.turn is None and (a.choice is not None or a.wait != 1):
        parser.error("missing turn")
    final = a.session.with_name(a.session.stem + ".ended.json")
    if final.exists() and not a.session.exists():
        print(final.read_text(encoding="utf8"))
        return
    guest = json.loads(a.session.read_text(encoding="utf8"))
    if a.turn is not None:
        args = dict(turn=a.turn, wait=a.wait)
        if a.choice is not None:
            args["choice"] = a.choice
        rpc(guest["port"], guest["token"], "blind.act", args)
    screen = wait_screen(guest["port"], guest["token"])
    if a.turn is not None and not a.step_empty:
        # No buttons means there is no decision. Keep the last visible
        # information for the visitor, even if the match ends on its own.
        observed = []
        for _ in range(4):
            if screen["state"] != "decision" or screen["buttons"] or screen["limited"]:
                break
            if not observed or observed[-1]["labels"] != screen["labels"]:
                observed.append(dict(frame=screen["frame"], labels=screen["labels"]))
            rpc(guest["port"], guest["token"], "blind.act", dict(turn=screen["turn"], wait=1))
            screen = wait_screen(guest["port"], guest["token"])
        if observed:
            screen["observed"] = observed
    display = json.dumps(screen, ensure_ascii=False, indent=2)
    print(display, flush=True)
    if screen["state"] == "ended":
        # Optional acknowledgement. No session token or diagnostics are copied.
        try:
            final.write_text(display + "\n", encoding="utf8")
        except OSError:
            pass


if __name__ == "__main__":
    main()
