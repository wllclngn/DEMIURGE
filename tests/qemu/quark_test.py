#!/usr/bin/env python3
"""
quark's runtime, quark-wayland, on DEMIURGE in the QEMU guest. quark is a
sibling project in the monorepo, and its runtime is built as its tree stands,
with the windowing probe of its own tests: A stage of its own, so that an edit
in quark's tree fails nothing else.

    tests/qemu/quark_test.py
"""

import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from demiurge_suite import BLACK, WAYLAND, Session, window_origin  # noqa: E402
from guest import BUILD_DIR, REPO, Guest, log, wait_for  # noqa: E402

QUARK = REPO.parent / "quark"
PROBE = QUARK / "tests" / "research" / "wayland" / "probes" / "win_surface.c"
# What the probe checks of quark's own headless test compositor, which
# DEMIURGE is not: Its output's size, make and name.
HARNESS_ONLY = ("1280x720", "(make 'quark')", "'Headless-1'")
OUT = "/tmp/quark.log"


def build() -> dict[str, Path]:
    """What the guest is given, by the paths it is started by there: The probe
    has the flags quark's own tests build one with."""
    target = BUILD_DIR / "quark"
    exe = target / "win_surface.exe"
    try:
        subprocess.run(["cargo", "build", "--release", "-p", "quark-wayland"], cwd=QUARK,
                       env=dict(os.environ, CARGO_TARGET_DIR=str(target)), check=True)
        subprocess.run(["x86_64-w64-mingw32-gcc", "-O2", "-nostdlib", "-fno-stack-protector", "-e", "probe_main", "-o", str(exe), str(PROBE),
                        "-lkernel32", "-lwinmm", "-ladvapi32", "-lsynchronization", "-luser32", "-lgdi32", "-lole32",
                        "-loleaut32", "-lshlwapi", "-lopengl32", "-lshell32", "-lws2_32", "-lntdll", "-lsetupapi",
                        "-lversion", "-lhid", "-ldwmapi", "-limm32", "-ldinput8", "-ldxguid", "-lwinhttp"], check=True)
    except subprocess.CalledProcessError as e:
        guest.die(f"quark's runtime or its windowing probe did not build: {e}")
    return {"/usr/local/bin/demiurge": guest.release() / "demiurge", "/usr/local/bin/quark-wayland": target / "release" / "quark-wayland",
            "/usr/local/lib/win_surface.exe": exe}


def test_quarks_runtime_draws_and_takes_the_keyboard_and_pointer(g: Guest, s: Session) -> str | None:
    s.start()
    s.sh(f"{WAYLAND} STEAM_COMPAT_DATA_PATH=/tmp/quark-compat setsid -f quark-wayland /usr/local/lib/win_surface.exe > {OUT} 2>&1 < /dev/null")
    # Drawn: The window's frame, black, tiled under the bar.
    if not wait_for(lambda: window_origin(g.qmp.screendump(), BLACK) is not None, 20):
        return f"the window never reached the screen:\n{s.probe_log(OUT)}\n{s.log()}"
    shot = g.qmp.screendump()
    w, h, _ = shot
    ox, oy = window_origin(shot, BLACK)
    # Phase a: Every kind of input until the probe has it all; the click
    # lands on window pixel (100, 50), which the probe checks.
    deadline = time.monotonic() + 20
    while "phase b" not in s.probe_log(OUT):
        if time.monotonic() > deadline:
            return f"the window never took the keyboard and pointer:\n{s.probe_log(OUT)}\n{s.log()}"
        g.qmp.keys("a")
        g.qmp.place(ox + 100, oy + 50, w, h)
        g.qmp.click()
        time.sleep(0.5)
    # Phase b: Keys that must wake a thread asleep in GetMessage.
    deadline = time.monotonic() + 20
    while "phase c" not in s.probe_log(OUT):
        if time.monotonic() > deadline:
            return f"keys never woke the window's GetMessage:\n{s.probe_log(OUT)}"
        g.qmp.keys("b")
        time.sleep(0.3)
    # Phase c, once: Shift+A, C held past the repeat delay, a right click
    # on window pixel (200, 120) and one wheel notch down.
    g.qmp.keys("shift", "a")
    g.qmp.keys("c", hold_ms=600)
    g.qmp.place(ox + 200, oy + 120, w, h)
    g.qmp.click("right")
    g.qmp.click("wheel-down")
    if not wait_for(lambda: not s.ok("pgrep -x quark-wayland"), 30):
        return f"the probe never finished:\n{s.probe_log(OUT)}"
    # The probe's checks, logged as quark logs: `[INFO]` passed, `[ERROR]`
    # failed (probe.h beside it).
    text = s.probe_log(OUT)
    checks = [line for line in text.splitlines() if "] [INFO]" in line or "] [ERROR]" in line]
    failed = [line for line in checks if "] [ERROR]" in line]
    harness = [line for line in failed if any(name in line for name in HARNESS_ONLY)]
    if not checks or len(failed) > len(harness):
        return "the windowing probe failed under demiurge:\n" + "\n".join(line for line in failed or [text] if line not in harness)
    log("INFO", f"  windowing probe: {len(checks) - len(harness)} checks ok; {len(harness)} name quark's own headless compositor")
    return None


def ready(g: Guest) -> tuple[Guest, Session]:
    for path, local in build().items():
        g.install(local, path)
    return g, Session(g)


if __name__ == "__main__":
    sys.exit(guest.stage(globals(), build, ready))
