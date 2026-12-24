#!/usr/bin/env python3
"""
What a card's heads hold, read in the guest as root beside whatever drives
them, for tests/qemu/demiurge_suite.py and tests/qemu/install_test.py:

    crtc.py gamma CARD
        each CRTC's gamma ramps by its id, as JSON: A digest of them, or null
        where it has none set
    crtc.py heads
        each lit head with the process that made the framebuffer on it
    crtc.py end NAME SECS
        NAME ended with SIGTERM, and for SECS a line of JSON at each change:
        The seconds since, whether NAME runs, and the heads as above

The last two read debugfs and open no card: The kernel puts its own console
back as the last file on a card closes, which a file of this script's would
keep it from.
"""

import ctypes
import fcntl
import hashlib
import json
import os
import re
import signal
import struct
import sys
import time
from pathlib import Path

CRTC_OBJECT = 0xCCCCCCCC


def ioctl(card, number: int, form: str, *values: int) -> tuple:
    """DRM's ioctl `number`, its struct packed as `form`, as it comes back."""
    data = bytearray(struct.pack(form, *values))
    fcntl.ioctl(card, 3 << 30 | len(data) << 16 | ord("d") << 8 | number, data)
    return struct.unpack(form, data)


def gamma(path: str) -> dict[int, str | None]:
    ramps = {}
    with open(path, "rb+", buffering=0) as card:
        resources = "=4Q8I"
        count = ioctl(card, 0xA0, resources, *[0] * 12)[5]
        crtcs = (ctypes.c_uint32 * count)()
        ioctl(card, 0xA0, resources, 0, ctypes.addressof(crtcs), 0, 0, 0, count, *[0] * 6)
        for crtc in crtcs:
            held = "=2Q3I4x"
            n = ioctl(card, 0xB9, held, 0, 0, 0, crtc, CRTC_OBJECT)[2]
            ids, values = (ctypes.c_uint32 * n)(), (ctypes.c_uint64 * n)()
            ioctl(card, 0xB9, held, ctypes.addressof(ids), ctypes.addressof(values), n, crtc, CRTC_OBJECT)
            for id, value in zip(ids, values):
                name = ioctl(card, 0xAA, "=2Q2I32s2I", 0, 0, id, 0, b"", 0, 0)[4]
                if name.rstrip(b"\0") != b"GAMMA_LUT":
                    continue
                ramps[crtc] = None
                if value:
                    size = ioctl(card, 0xAC, "=2IQ", value, 0, 0)[1]
                    blob = (ctypes.c_uint8 * size)()
                    ioctl(card, 0xAC, "=2IQ", value, size, ctypes.addressof(blob))
                    ramps[crtc] = hashlib.sha256(bytes(blob)).hexdigest()[:16]
    return ramps


def heads() -> list[list]:
    """Each lit head with who made the framebuffer its primary plane shows,
    out of the cards' atomic state as debugfs prints it."""
    lit = []
    # A card is there under its number and under links to it.
    for state in sorted({p.resolve() for p in Path("/sys/kernel/debug/dri").glob("*/state")}):
        shown = {}
        for block in re.split(r"^(?=\w+\[\d+\]: )", state.read_text(), flags=re.M):
            crtc, by = re.search(r"^\tcrtc=(\S+)", block, re.M), re.search(r"allocated by = (.*)", block)
            if block.startswith("plane[") and crtc and by:
                shown.setdefault(crtc.group(1), by.group(1))
            elif (head := re.match(r"crtc\[\d+\]: (\S+)", block)) and "\tactive=1" in block:
                lit.append([head.group(1), shown])
    return [[crtc, shown.get(crtc)] for crtc, shown in lit]


def named(name: str) -> list[int]:
    pids = []
    for comm in Path("/proc").glob("[0-9]*/comm"):
        try:
            if comm.read_text().strip() == name and "\nState:\tZ" not in (comm.parent / "status").read_text():
                pids.append(int(comm.parent.name))
        except OSError:
            continue
    return pids


def end(name: str, seconds: float) -> None:
    pids = named(name)
    if not pids:
        sys.exit(f"no {name} to end")
    before = None
    began = time.monotonic()
    while (at := time.monotonic() - began) < seconds:
        now = {"runs": any(pid in pids for pid in named(name)), "heads": heads()}
        if now != before:
            print(json.dumps({"at": round(at, 3), "read": round(time.monotonic() - began - at, 3), **now}), flush=True)
        if before is None:
            for pid in pids:
                os.kill(pid, signal.SIGTERM)
        before = now
        time.sleep(0.01)


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["gamma", card]:
            print(json.dumps(gamma(card)))
        case ["heads"]:
            print(json.dumps(heads()))
        case ["end", name, seconds]:
            end(name, float(seconds))
        case _:
            sys.exit(__doc__)
