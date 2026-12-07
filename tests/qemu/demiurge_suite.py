#!/usr/bin/env python3
"""
demiurge on a real screen, in the QEMU guest of tests/qemu/guest.py:
virtio-gpu with two heads drives demiurge through DRM, keys reach
it through QMP and the guest's libinput, and QMP's screendump reads back
what a head shows.

  - the protocol suite (crates/demiurge/tests/smoke.rs, policy.rs and gamma.rs)
    against demiurge
  - the bar draws over the windows, a tiled client fills the rest
  - a client's GBM buffer, handed over through linux-dmabuf, is what
    reaches the screen; a fullscreen one, told the primary plane's
    formats, goes to the screen as it is, with no copy
  - such a window described as PQ over BT.2020 is asked HDR10 for, and
    the monitor, which does not take it, stays SDR
  - a window locking the pointer for mouse-look has it locked, and the
    mouse's motion reaches it as relative motion while the pointer stays;
    one confining the pointer keeps it inside, the mouse pushing it out
  - a window's small buffer, scaled through its viewport, fills its tile
  - explicit sync: A GPU buffer is held until its acquire point is
    signalled, and released through its release point once replaced
  - a window mapping under a pointer that does not move is entered
  - the pointer enters the window under it, where the compositor draws a
    cursor, and a click focuses the window it lands on
  - a menu opens in front of its window, and a click outside closes it
  - Tux leads the bar in white; a click on him, or the system_menu bind,
    hangs his menu under him, its shadow over the window, and About
    DEMIURGE goes to the bar
  - the rows of the system menu do their work: Settings… opens the config
    in [session]'s editor, Force Quit kills the window's process,
    Restart…, Shut Down… and Log Out… ask first, Sleep locks before it
    runs [session]'s sleep, and Lock Screen starts GORDIAN KNOT
  - the lock covers the screen and takes the keyboard: A key typed there
    reaches the locker alone, the quit bind does nothing, and the unlock
    gives the keyboard back to the window
  - GORDIAN KNOT, the lock installed beside the compositor, covers the
    screen, shows its clock every second, wakes about once a second while
    nobody types, and unlocks on the password; and it leaves when its
    compositor dies
  - its holder keeps the password out of a core dump and of the user's
    other processes' reach, and draws nothing: A renderer to a monitor
    draws under seccomp and landlock, and a tick of the clock damages the
    SYSTEM panel alone
  - a monitor plugged in under the lock is covered; a held key repeats at
    the lock, and what is typed while PAM is asked is dropped
  - the session lock is the locker's alone: The lock bind, and a bind that
    spawns the locker by name, lock; a client on the session's socket,
    GORDIAN KNOT started by hand among them, is offered no lock, with the
    session locked or not
  - under the lock every key is the lock's: A menu open as the lock comes
    is dismissed, and neither its client nor an input method holding the
    keyboard is given a key of the password
  - an X11 window, through the compositor's XWayland, tiles beside a
    Wayland one and takes the keyboard; one asking for fullscreen before
    it maps fills the screen
  - an X11 game's 800x600 mode, set through RandR, is emulated by
    XWayland on its surface through a viewport, filling the screen while
    the output keeps its mode
  - the clipboard crosses from one Wayland client to another, and from
    X11 to Wayland and back
  - a monitor swapped for a smaller one is lit again at its new mode, and
    one unplugged and plugged back in is dropped and lit again, the head
    resized and unplugged through QEMU's VNC server
  - a second monitor, plugged into the second head, is lit beside the
    first under a bar of its own, takes the pointer and a window of its
    own, and is dropped when unplugged
  - quark's research runtime runs its windowing probe in demiurge:
    Its window drawn, keys, clicks and a wheel notch arriving as the
    window messages Windows sends, keys waking a thread asleep in
    GetMessage
  - Ctrl+Alt+F<n> leaves the session for a text VT, and switching back
    brings it back drawn
  - the session hands the user manager its display and starts what
    graphical-session.target wants on it; SIGTERM ends the session, the
    services with it, and takes the display back

Usage:
  tests/qemu/demiurge_suite.py [-k NAME] [--tty PATH] [--lock PATH]
                              [--montauk ARGS --montauk-out FILE]
      after `tests/qemu/guest.py provision`. --tty runs the suite against
      another demiurge build, such as one from before a fix, and
      --lock against another gordian_knot. --montauk traces the run inside
      the guest with the host's montauk, ARGS its own, and writes its
      trace to FILE.
"""

import argparse
import base64
import hashlib
import json
import os
import re
import struct
import subprocess
import sys
import time
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from guest import BUILD_DIR, CACHE, GUEST_USER, REPO, TEST_PASSWORD, Guest, log  # noqa: E402

RUNTIME = "/tmp/demiurge-run"
SOCKET = f"{RUNTIME}/wayland-1"
SESSION = f"XDG_RUNTIME_DIR={RUNTIME} LIBSEAT_BACKEND=seatd"
ENV = f"{SESSION} DEMIURGE_NO_XWAYLAND=1"
SHOT = CACHE / "head0.ppm"

BAR = (255, 0, 0)
GREEN = (0, 255, 0)
BLUE = (0, 0, 255)
MAGENTA = (255, 0, 255)
CYAN = (0, 255, 255)
BLACK = (0, 0, 0)
WHITE = (255, 255, 255)
# The tag in view lies on a rounded square of the accent, [appearance]'s
# default.
ACCENT = (0xe5, 0xa9, 0x3d)
# The bar's edge to its first cell.
TAGS_EDGE = 20
# How far below the bar a menu hangs, and its panel's edge to its first row.
MENU_DROP, MENU_EDGE = 4, 5

# quark's runtime, quark-wayland, a sibling project in the monorepo, and the
# checks its windowing probe makes of quark's own headless test compositor
# (its output's size, make and name), which demiurge is not.
QUARK = REPO.parent / "quark"
QUARK_HARNESS_ONLY = ("1280x720", "(make 'quark')", "'Headless-1'")
BAR_HEIGHT = 30
CONFIG = f"""
[general]
default_layout = "tile"
tags = ["1", "2", "3"]

[bar]
height = {BAR_HEIGHT}
bg = "#ff0000"
notification_fg = "#00ffff"

[[keybind]]
mods = ["Alt", "Shift"]
key = "F4"
action = "quit"

[[keybind]]
mods = ["Super"]
key = "r"
action = "run_prompt"

[[keybind]]
mods = ["Super"]
key = "F1"
action = "volume_up"

[[keybind]]
mods = ["Super"]
key = "m"
action = "minimize"

[[keybind]]
mods = ["Super"]
key = "s"
action = "screenshot"

[[keybind]]
mods = ["Alt"]
key = "Tab"
action = "mru_next"
"""


def wait_for(pred, timeout: float, step: float = 0.5) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if pred():
            return True
        time.sleep(step)
    return pred()


# The protocol tests (crates/demiurge/tests/<name>.rs) run against demiurge.
PROTOCOL = ("smoke", "policy", "gamma", "dsr")


def build() -> tuple[Path, Path, Path, dict[str, Path]]:
    env = dict(os.environ, CARGO_TARGET_DIR=str(BUILD_DIR))
    subprocess.run(["cargo", "build", "--release", "-p", "demiurge", "--bin", "demiurge",
                    "--example", "probe", "--example", "x11_probe"], cwd=REPO, env=env, check=True)
    subprocess.run(["cargo", "build", "--release", "-p", "cherrypie", "-p", "medusa", "-p", "gnosis",
                    "-p", "gordian_knot"], cwd=REPO, env=env, check=True)
    subprocess.run(["cargo", "build", "--release", "-p", "gnosis-core", "--example", "fake_udisks"],
                   cwd=REPO, env=env, check=True)
    targets = [arg for name in PROTOCOL for arg in ("--test", name)]
    out = subprocess.run(["cargo", "test", "--release", "-p", "demiurge", *targets, "--no-run",
                          "--message-format=json"], cwd=REPO, env=env, check=True,
                         stdout=subprocess.PIPE, text=True).stdout
    protocol = {}
    for line in out.splitlines():
        msg = json.loads(line)
        if msg.get("reason") == "compiler-artifact" and msg["target"]["name"] in PROTOCOL and msg.get("executable"):
            protocol[msg["target"]["name"]] = Path(msg["executable"])
    missing = [name for name in PROTOCOL if name not in protocol]
    if missing:
        raise RuntimeError(f"cargo built no {', '.join(missing)} test binary")
    examples = BUILD_DIR / "release" / "examples"
    return BUILD_DIR / "release" / "demiurge", examples / "probe", examples / "x11_probe", protocol


def build_quark() -> tuple[Path, Path]:
    """quark's runtime as it stands, into a target directory of the suite's
    own, and its windowing probe, win_surface.c, with the flags quark's
    tests/rust/wayland/probes.rs builds a probe with."""
    target = BUILD_DIR / "quark"
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))
    subprocess.run(["cargo", "build", "--release", "-p", "quark-wayland"], cwd=QUARK, env=env, check=True)
    exe = target / "win_surface.exe"
    subprocess.run(["x86_64-w64-mingw32-gcc", "-O2", "-nostdlib", "-fno-stack-protector", "-e", "probe_main",
                    "-o", str(exe), str(QUARK / "tests" / "research" / "wayland" / "probes" / "win_surface.c"),
                    "-lkernel32", "-lwinmm", "-ladvapi32", "-lsynchronization", "-luser32", "-lgdi32", "-lole32",
                    "-loleaut32", "-lshlwapi", "-lopengl32", "-lshell32", "-lws2_32", "-lntdll", "-lsetupapi",
                    "-lversion", "-lhid", "-ldwmapi", "-limm32", "-ldinput8", "-ldxguid", "-lwinhttp"], check=True)
    return target / "release" / "quark-wayland", exe


class Session:
    """demiurge and its clients in the guest, run as the ssh user
    with the seat from seatd."""

    def __init__(self, g: Guest):
        self.g = g

    def sh(self, cmd: str, timeout: float = 60) -> subprocess.CompletedProcess:
        try:
            return self.g.ssh(cmd, check=False, timeout=timeout, capture=True)
        except subprocess.TimeoutExpired:
            return subprocess.CompletedProcess(cmd, 124, "", "timeout")

    def start(self, xwayland: bool = False, config: str = CONFIG, env: str = "") -> bool:
        self.stop()
        self.sh(f"mkdir -p -m 0700 {RUNTIME} && mkdir -p ~/.config/demiurge"
                f" && cat > ~/.config/demiurge/config.toml << 'EOF'\n{config}\nEOF")
        self.sh(f"{SESSION if xwayland else ENV} {env} setsid -f demiurge > /tmp/demiurge.log 2>&1 < /dev/null")
        if not wait_for(lambda: self.sh(f"test -S {SOCKET}").returncode == 0, 20):
            return False
        return not xwayland or wait_for(lambda: self.x11_display() is not None, 20)

    # The compositor's XWayland, once it is ready: ":N".
    def x11_display(self) -> str | None:
        m = re.search(r"display_number=(\d+)", self.sh("cat /tmp/demiurge.log").stdout)
        return f":{m.group(1)}" if m else None

    def x11_client(self, color: str, log: str = "/tmp/x11.log", kind: str = "color") -> None:
        self.sh(f"DISPLAY={self.x11_display()} setsid -f x11-probe {kind} {color} > {log} 2>&1 < /dev/null")

    def client(self, color: str, log: str = "/tmp/probe.log", kind: str = "color") -> None:
        self.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 setsid -f probe {kind} {color} > {log} 2>&1 < /dev/null")

    def gpu_client(self, color: str, kind: str = "dmabuf") -> None:
        # The guest's GPU is virtio-gpu without 3D, whose software GBM
        # allocates only on the card node, which needs root.
        self.sh(f"sudo -n env WAYLAND_DISPLAY={SOCKET} setsid -f probe {kind} {color} /dev/dri/card0"
                " > /tmp/probe.log 2>&1 < /dev/null")

    def probe_log(self, log: str = "/tmp/probe.log") -> str:
        return self.sh(f"cat {log}").stdout

    def stop(self) -> None:
        self.sh("sudo -n pkill -x probe; pkill -x x11-probe; pkill -x quark-wayland; pkill -x xclip; "
                "pkill -x wl-copy; pkill -x medusa; pkill -x gnosis; pkill -x fake-udisks; pkill -x gordian_knot; "
                "pkill -x demiurge; "
                "for i in $(seq 50); do pgrep -x demiurge >/dev/null || break; sleep 0.1; done")

    def log(self) -> str:
        return self.sh("tail -n 20 /tmp/demiurge.log").stdout

    def running(self) -> bool:
        return self.sh("pgrep -x demiurge").returncode == 0

    def active_vt(self) -> str:
        return self.sh("cat /sys/class/tty/tty0/active").stdout.strip()


def pixel(shot: tuple[int, int, bytes], x: int, y: int) -> tuple[int, int, int]:
    w, _, data = shot
    i = (y * w + x) * 3
    return tuple(data[i:i + 3])


def drawn(g: Guest, client: tuple[int, int, int] = GREEN) -> str | None:
    """None if head 0 shows the bar on top and the client tiled below it,
    else what it shows instead. The center is left out: The pointer starts
    there, under its cursor."""
    shot = g.qmp.screendump(SHOT)
    w, h, _ = shot
    want = {(w // 2, 2): BAR, (w // 2, BAR_HEIGHT - 1): BAR, (w // 2, BAR_HEIGHT + 1): client,
            (w // 3, h * 2 // 3): client, (w - 2, h - 2): client}
    wrong = {p: pixel(shot, *p) for p, c in want.items() if pixel(shot, *p) != c}
    return None if not wrong else f"{w}x{h} head shows {wrong} where it wants {want}"


def test_protocol_suite(g: Guest, s: Session) -> str | None:
    s.stop()
    failed = []
    for name in PROTOCOL:
        r = s.sh(f"{ENV} DEMIURGE_TEST_BIN=/usr/local/bin/demiurge DEMIURGE_TEST_GPU=1"
                 f" /tmp/protocol-{name} --test-threads 1", timeout=600)
        summary = [l for l in r.stdout.splitlines() if l.startswith(("test ", "test result"))]
        for line in summary:
            log("INFO", f"  {name}: {line}")
        if r.returncode != 0:
            failed += [f"{name}: {l}" for l in r.stdout.splitlines() if "panicked" in l or "FAILED" in l]
    if failed:
        return "the protocol suite failed on the real screen:\n" + "\n".join(failed)
    return None


def test_the_bar_draws_over_a_tiled_client(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    return None


def test_a_gpu_buffer_reaches_the_screen(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.gpu_client("0000ff")
    if not wait_for(lambda: drawn(g, BLUE) is None, 10):
        return f"{drawn(g, BLUE)}\nprobe: {s.probe_log()}\n{s.log()}"
    return None


def test_a_fullscreen_gpu_window_goes_straight_to_the_screen(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.gpu_client("0000ff", kind="scanout")
    if not wait_for(lambda: "feedback scanout" in s.probe_log(), 10):
        return f"the fullscreen window was never told the primary plane's formats:\n{s.probe_log()}\n{s.log()}"
    # The pointer onto the game, which hides the cursor over it. Off the
    # center, where the pointer test expects the tablet's first move.
    g.qmp.point(0.75, 0.75)
    if not wait_for(lambda: "pointer enter" in s.probe_log(), 5):
        return f"the pointer never entered the window:\n{s.probe_log()}"
    if not wait_for(lambda: "presented zero-copy" in s.probe_log(), 10):
        return f"the window's buffer never went to the screen as it is:\n{s.probe_log()}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    covered = [(w // 2, 2), (w // 3, h * 2 // 3), (w - 2, h - 2)]
    shown = [pixel(g.qmp.screendump(SHOT), *p) for p in covered]
    if any(p != BLUE for p in shown):
        return f"the screen does not show the window's buffer: {shown}"
    return None


def test_an_hdr_window_on_an_sdr_monitor_stays_sdr(g: Guest, s: Session) -> str | None:
    """A fullscreen window described as PQ over BT.2020, its buffer going to
    the screen as it is, is what HDR10 is asked for. virtio-gpu's monitor
    does not take HDR10, so it stays SDR and the log says why."""
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.gpu_client("0000ff", kind="hdr")
    if not wait_for(lambda: "hdr description ready" in s.probe_log(), 10):
        return f"the HDR description was never made:\n{s.probe_log()}\n{s.log()}"
    # The pointer onto the window, which hides the cursor over it: A spot
    # of its own, as the tablet sends nothing for a move to where the last
    # test left it.
    g.qmp.point(0.6, 0.6)
    if not wait_for(lambda: "pointer enter" in s.probe_log(), 5):
        return f"the pointer never entered the window:\n{s.probe_log()}"
    if not wait_for(lambda: "presented zero-copy" in s.probe_log(), 10):
        return f"the window's buffer never went to the screen as it is:\n{s.probe_log()}\n{s.log()}"

    def demiurge_log() -> str:
        return re.sub(r"\x1b\[[0-9;]*m", "", s.sh("cat /tmp/demiurge.log").stdout)

    if "surface image description: tf=st2084_pq primaries=bt2020" not in demiurge_log():
        return f"the window's description never reached the compositor:\n{s.log()}"
    if not wait_for(lambda: "HDR10 not shown" in demiurge_log(), 5):
        return f"HDR10 was never asked for the window going straight to the screen:\n{s.log()}"
    lit = [l for l in demiurge_log().splitlines() if "monitor lit" in l]
    if not lit or "hdr10=false" not in lit[0]:
        return f"the monitor was not read as SDR: {lit}"
    if "HDR10 on" in demiurge_log():
        return f"an SDR monitor was put in HDR10:\n{s.log()}"
    log("INFO", "  " + next(l for l in demiurge_log().splitlines() if "HDR10 not shown" in l).split("INFO")[-1].strip())
    return None


def test_mouse_look_locks_the_pointer_and_hears_the_mouse(g: Guest, s: Session) -> str | None:
    """A window locking the pointer, as a game in mouse-look does, has it
    locked once the pointer enters it. The mouse's motion then reaches it
    as relative motion while the pointer itself stays where it was."""
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", kind="look")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    g.qmp.point(0.4, 0.6)
    if not wait_for(lambda: "pointer locked" in s.probe_log(), 5):
        return f"the lock never took hold:\n{s.probe_log()}\n{s.log()}"
    g.qmp.move(40, -25)
    if not wait_for(lambda: "relative " in s.probe_log(), 5):
        return f"the mouse's motion never reached the window as relative motion:\n{s.probe_log()}"
    after = s.probe_log().split("pointer locked", 1)[1].splitlines()
    rel = [tuple(map(int, l.split()[1:3])) for l in after if l.startswith("relative ")]
    dx, dy = sum(r[0] for r in rel), sum(r[1] for r in rel)
    if not (dx > 0 and dy < 0):
        return f"the relative motion went ({dx}, {dy}), not right and up"
    moved = [l for l in after if l.startswith("pointer motion")]
    if moved:
        return f"the locked pointer moved: {moved}"
    return None


def test_a_confined_pointer_stays_in_its_window(g: Guest, s: Session) -> str | None:
    """A window confining the pointer to itself has it confined once the
    pointer enters it, and the mouse cannot take it out, past the bar
    above the window."""
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", kind="confine")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    g.qmp.point(0.4, 0.6)
    if not wait_for(lambda: "pointer confined" in s.probe_log(), 5):
        return f"the confinement never took hold:\n{s.probe_log()}\n{s.log()}"
    g.qmp.move(40, 25)
    if not wait_for(lambda: "pointer motion" in s.probe_log().split("pointer confined", 1)[1], 5):
        return f"the confined pointer did not move inside the window:\n{s.probe_log()}"
    for _ in range(5):
        g.qmp.move(0, -300)
    time.sleep(1)
    after = s.probe_log().split("pointer confined", 1)[1].splitlines()
    if "pointer leave" in after:
        return f"the confined pointer left the window:\n{s.probe_log()}"
    ys = [int(l.split()[3]) for l in after if l.startswith("pointer motion")]
    if any(y < 0 for y in ys):
        return f"the confined pointer went above the window: {ys}"
    return None


def test_the_pointing_devices_take_the_configs_settings(g: Guest, s: Session) -> str | None:
    """[input.pointer] reaches the mouse and the tablet as libinput reports
    them: Left-handed, a left press arrives as the right button; with
    natural scrolling, a notch of the wheel down scrolls up; and under the
    flat profile at speed 0 the pointer travels as far as the mouse does.
    Saved away, each device is as it was by default."""
    pointer = '\n[input.pointer]\nleft_handed = true\nnatural_scroll = true\naccel_profile = "flat"\naccel_speed = 0.0\n'
    if not s.start(config=CONFIG + pointer):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", kind="confine")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)

    def lines(prefix: str) -> list[str]:
        return [line for line in s.probe_log().splitlines() if line.startswith(prefix)]

    def at() -> tuple[int, int] | None:
        moved = lines("pointer motion")
        return (int(moved[-1].split()[2]), int(moved[-1].split()[3])) if moved else None

    def travel(dx: int) -> int | None:
        """How far the pointer goes for `dx` of the mouse, from a place the
        tablet put it."""
        g.qmp.place(w // 4, h // 2 + 40, w, h)
        time.sleep(0.2)
        g.qmp.place(w // 3, h // 2, w, h)
        time.sleep(0.5)
        start, moves = at(), len(lines("pointer motion"))
        g.qmp.move(dx, 0)
        if start is None or not wait_for(lambda: len(lines("pointer motion")) > moves, 5):
            return None
        time.sleep(0.3)
        return at()[0] - start[0]

    def press() -> str:
        buttons = len(lines("pointer button"))
        g.qmp.click()
        wait_for(lambda: len(lines("pointer button")) >= buttons + 2, 5)
        return " ".join(lines("pointer button")[buttons:])

    def notch() -> str:
        turned = len(lines("pointer axis vertical"))
        g.qmp.click("wheel-down")
        wait_for(lambda: len(lines("pointer axis vertical")) > turned, 5)
        return " ".join(lines("pointer axis vertical")[turned:])

    flat = travel(100)
    if flat != 100:
        return f"under the flat profile at speed 0 the pointer went {flat} for the mouse's 100:\n{s.probe_log()[-600:]}\n{s.log()}"
    swapped, natural = press(), notch()
    if "pointer button 273 pressed" not in swapped:
        return f"a left press on a left-handed pointer arrived as {swapped!r}\n{s.log()}"
    if not natural.startswith("pointer axis vertical -"):
        return f"a notch down under natural scrolling arrived as {natural!r}\n{s.log()}"

    # Saved without the section: Each device as it is by default.
    s.sh(f"cat > ~/.config/demiurge/config.toml << 'EOF'\n{CONFIG}\nEOF")
    if not wait_for(lambda: "pointer button 272 pressed" in press(), 5):
        return f"a left press with the section saved away arrives as {press()!r}\n{s.log()}"
    plain = notch()
    if not plain.startswith("pointer axis vertical ") or plain.startswith("pointer axis vertical -"):
        return f"a notch down with the section saved away arrived as {plain!r}"
    log("INFO", f"  the pointer went {flat} for the mouse's 100 under the flat profile, and {travel(100)} under the default one")
    return None


def test_the_keyboards_lock_lights_follow_its_state(g: Guest, s: Session) -> str | None:
    """Caps Lock pressed lights the keyboard's Caps Lock LED, as the kernel
    shows it, and pressed again puts it out: The lock was held with no
    light to say so."""
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    lit = lambda: s.sh("cat /sys/class/leds/*::capslock/brightness").stdout.split()  # noqa: E731
    if not lit():
        return "the guest's keyboard has no Caps Lock LED to read"
    if "1" in lit():
        return f"Caps Lock is lit before it is pressed: {lit()}"
    g.qmp.keys("caps_lock")
    if not wait_for(lambda: "1" in lit(), 5):
        return f"Caps Lock pressed lit no LED: {lit()}\n{s.log()}"
    g.qmp.keys("caps_lock")
    if not wait_for(lambda: "1" not in lit(), 5):
        return f"Caps Lock pressed again left its LED lit: {lit()}"
    return None


def test_a_viewport_scales_a_small_buffer_to_the_window(g: Guest, s: Session) -> str | None:
    """A window drawing a 64x48 buffer through wp_viewporter at its tile's
    size fills the tile, as XWayland shows a game's emulated mode."""
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", kind="viewport")
    if not wait_for(lambda: "viewport 64x48 to" in s.probe_log(), 10):
        return f"the window never drew through its viewport:\n{s.probe_log()}\n{s.log()}"
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.probe_log()}"
    return None


def test_explicit_sync_holds_a_frame_until_its_acquire_point(g: Guest, s: Session) -> str | None:
    """A GPU buffer committed with an acquire point not yet signalled is not
    shown until the client signals it; once a second buffer replaces it,
    its release point is signalled."""
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.gpu_client("00ff00", kind="sync")
    if not wait_for(lambda: "release point signalled" in s.probe_log(), 15):
        return f"explicit sync did not hold and release the frames:\n{s.probe_log()}\n{s.log()}"
    if "held until its acquire point" not in s.probe_log():
        return f"the frame was not held for its acquire point:\n{s.probe_log()}"
    return None


def test_the_pointer_enters_the_window_under_it(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"never drawn: {drawn(g)}"
    g.qmp.point(0.5, 0.5)
    if not wait_for(lambda: "pointer enter" in s.probe_log(), 5):
        return f"the client under the pointer saw no pointer:\n{s.probe_log()}\n{s.log()}"
    shot = g.qmp.screendump(SHOT)
    w, h, _ = shot
    cx, cy = w // 2, h // 2
    # The cursor's tip sits on the hotspot, covering pixels just below it.
    tip = [pixel(shot, cx + dx, cy + dy) for dx in range(1, 3) for dy in range(4, 8)]
    if all(p == GREEN for p in tip):
        return f"no cursor drawn at ({cx}, {cy}): {tip}"
    if pixel(shot, cx + 120, cy + 120) != GREEN:
        return f"the window is not drawn around the cursor: {pixel(shot, cx + 120, cy + 120)}"
    m = re.search(r"pointer enter (\d+) (\d+)", s.probe_log())
    local = (int(m.group(1)), int(m.group(2)))
    want = (cx, cy - BAR_HEIGHT)
    if abs(local[0] - want[0]) > 2 or abs(local[1] - want[1]) > 2:
        return f"the pointer entered at {local} in the window, not {want}"
    return None


def test_a_window_mapping_under_a_still_pointer_is_entered(g: Guest, s: Session) -> str | None:
    """A window that maps under the pointer is entered without the mouse
    moving, as a game launching under the cursor must be to take its
    pointer lock."""
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    g.qmp.point(0.3, 0.7)
    time.sleep(0.5)
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    if not wait_for(lambda: "pointer enter" in s.probe_log(), 5):
        return f"the window under the still pointer was never entered:\n{s.probe_log()}"
    return None


def test_a_click_focuses_the_window_under_it(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    a, b = "/tmp/probe-a.log", "/tmp/probe-b.log"
    s.client("00ff00", a)
    if not wait_for(lambda: "keyboard enter" in s.probe_log(a), 5):
        return f"the first window never got the keyboard:\n{s.probe_log(a)}"
    s.client("0000ff", b)
    if not wait_for(lambda: "keyboard enter" in s.probe_log(b) and "keyboard leave" in s.probe_log(a), 5):
        return f"the second window never took the keyboard:\n{s.probe_log(a)}\n{s.probe_log(b)}"
    # Tiled: The first window is the master on the left.
    g.qmp.point(0.25, 0.5)
    g.qmp.click()
    if not wait_for(lambda: s.probe_log(a).count("keyboard enter") == 2, 5):
        return f"a click on the first window did not focus it:\n{s.probe_log(a)}\n{s.log()}"
    if "pointer button 272 pressed" not in s.probe_log(a):
        return f"the click never reached the window:\n{s.probe_log(a)}"
    return None


def test_a_menu_opens_in_front_and_a_click_outside_closes_it(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", kind="menu")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"never drawn: {drawn(g)}"
    g.qmp.point(0.5, 0.5)
    g.qmp.click()
    if not wait_for(lambda: "popup configured" in s.probe_log(), 5):
        return f"the menu was never configured:\n{s.probe_log()}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    inside = (w // 2 + 60, h // 2 + 45)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), *inside) == MAGENTA, 5):
        return f"the menu is not drawn at {inside}: {pixel(g.qmp.screendump(SHOT), *inside)}\n{s.probe_log()}"
    # A press outside the client, on the bar, dismisses the grabbed menu.
    g.qmp.point(0.5, 0.005)
    g.qmp.click()
    if not wait_for(lambda: "popup done" in s.probe_log(), 5):
        return f"a click outside never dismissed the menu:\n{s.probe_log()}"
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), *inside) == GREEN, 5):
        return f"the dismissed menu is still drawn: {pixel(g.qmp.screendump(SHOT), *inside)}"
    return None


def test_the_lock_takes_the_keyboard_and_keybinds_stop(g: Guest, s: Session) -> str | None:
    # The probe locks from the session's socket, which only a compositor
    # told to offer the lock to any client lets it do.
    if not s.start(env="DEMIURGE_ANY_LOCKER=1"):
        return "demiurge never opened its socket:\n" + s.log()
    window, lock = "/tmp/probe-a.log", "/tmp/lock.log"
    s.client("00ff00", window)
    if not wait_for(lambda: "keyboard enter" in s.probe_log(window), 5):
        return f"the window never got the keyboard:\n{s.probe_log(window)}"
    s.client("0000ff", lock, kind="lock")
    if not wait_for(lambda: "lock configured" in s.probe_log(lock), 5):
        return f"the lock never came up:\n{s.probe_log(lock)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    covered = [(w // 2, 2), (w // 3, h * 2 // 3), (w - 2, h - 2)]
    if not wait_for(lambda: all(pixel(g.qmp.screendump(SHOT), *p) == BLUE for p in covered), 5):
        return f"the lock does not cover the screen: {[pixel(g.qmp.screendump(SHOT), *p) for p in covered]}"

    g.qmp.keys("a")
    if not wait_for(lambda: "key 30 pressed" in s.probe_log(lock), 5):
        return f"a key typed at the lock never reached the locker:\n{s.probe_log(lock)}"
    if "key 30" in s.probe_log(window):
        return f"a key typed at the lock reached the window behind it:\n{s.probe_log(window)}"
    if "keyboard leave" not in s.probe_log(window):
        return f"the window behind the lock kept the keyboard:\n{s.probe_log(window)}"

    g.qmp.keys("alt", "shift", "f4")
    time.sleep(1)
    if not s.running():
        return "the quit bind ended the session from under the lock"

    g.qmp.keys("ret")
    if not wait_for(lambda: "unlocked" in s.probe_log(lock), 5):
        return f"Enter never unlocked:\n{s.probe_log(lock)}"
    if not wait_for(lambda: s.probe_log(window).count("keyboard enter") == 2, 5):
        return f"the keyboard did not come back to the window after the unlock:\n{s.probe_log(window)}"
    if not wait_for(lambda: drawn(g) is None, 5):
        return f"the desktop did not come back after the unlock: {drawn(g)}"
    return None


def typed(g: Guest, text: str) -> None:
    names = {" ": "spc", "/": "slash", "-": "minus", ".": "dot"}
    for c in text:
        g.qmp.keys(names.get(c, c))


# GORDIAN KNOT's background blue, to tell its screen from the desktop's, and
# the lock on the key the shipped config gives it.
LOCK_CONFIG = CONFIG + ('\n[gordian_knot]\nbg = "#0000ff"\n'
                        '\n[[keybind]]\nmods = ["Super"]\nkey = "Escape"\naction = "lock"\n')


def lock_covers(g: Guest) -> bool:
    """Whether GORDIAN KNOT's background covers head 0 to its corners."""
    shot = g.qmp.screendump(SHOT)
    w, h, _ = shot
    return all(pixel(shot, *p) == BLUE for p in [(2, 2), (w - 3, 2), (2, h - 3), (w - 3, h - 3)])


def lock_up(g: Guest, s: Session) -> str | None:
    """GORDIAN KNOT started by the session's lock bind, as the compositor
    alone can start a locker: None once its background covers head 0, else
    what the session said."""
    g.qmp.keys("meta_l", "esc")
    if not wait_for(lambda: lock_covers(g), 10):
        return f"the lock never covered the screen:\n{s.log()}"
    return None


def unlock(g: Guest, s: Session) -> str | None:
    """The password typed at GORDIAN KNOT: None once it has gone and the
    desktop is back."""
    typed(g, TEST_PASSWORD)
    g.qmp.keys("ret")
    if not wait_for(lambda: s.sh("pgrep -x gordian_knot").returncode != 0, 10):
        return f"the password never unlocked:\n{s.log()}"
    if not wait_for(lambda: drawn(g) is None, 5):
        return f"the desktop did not come back after the unlock: {drawn(g)}"
    return None


# The session lock is the locker's alone, on the connection the compositor
# makes for it. A client on the session's socket is offered no lock, with
# the session locked or not, and GORDIAN KNOT started by hand is such a
# client; the lock bind and a bind that spawns the locker by name both lock.
def test_the_session_lock_is_the_compositors_lockers_alone(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    config = LOCK_CONFIG + '\n[[keybind]]\nmods = ["Super"]\nkey = "g"\naction = "spawn"\nargs = "gordian_knot"\n'
    if not s.start(config=config):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"the client never showed: {drawn(g)}"
    refusal, thief = "offers no ext_session_lock_manager_v1", "/tmp/thief.log"

    s.client("ff00ff", thief, kind="lock")
    if not wait_for(lambda: refusal in s.probe_log(thief), 5):
        return f"a client on the session's socket was offered the lock:\n{s.probe_log(thief)}\n{s.log()}"
    by_hand = s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 timeout 5 gordian_knot < /dev/null", timeout=20)
    if by_hand.returncode == 0 or lock_covers(g):
        return f"GORDIAN KNOT started by hand locked the session (exit {by_hand.returncode}):\n{by_hand.stderr}"
    if drawn(g) is not None:
        return f"the desktop is not as it was after the locks refused: {drawn(g)}"

    g.qmp.keys("meta_l", "g")
    if not wait_for(lambda: lock_covers(g), 10):
        return f"a bind that spawns the locker by name did not lock:\n{s.log()}"
    s.sh(f"rm -f {thief}")
    s.client("ff00ff", thief, kind="lock")
    if not wait_for(lambda: refusal in s.probe_log(thief), 5):
        return f"a client on the session's socket was offered the lock under the lock:\n{s.probe_log(thief)}"
    time.sleep(1)
    if not lock_covers(g):
        return "the session did not stay locked"
    return unlock(g, s) or lock_up(g, s) or unlock(g, s)


def lock_ticks(s: Session) -> int:
    """The CPU time the lock has used, its holder and its renderers, user
    and system, in clock ticks."""
    out = s.sh("for p in $(pgrep -x gordian_knot); do cut -d' ' -f14,15 /proc/$p/stat; done").stdout
    return sum(int(f) for f in out.split())


# A menu open as the lock comes is dismissed and gives up the keyboard: The
# password typed at the lock unlocks it, and no key of it reaches the menu's
# client, which kept the keyboard by its grab and was typed the password.
def test_a_menu_open_as_the_lock_comes_is_given_no_key(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    if not s.start(config=LOCK_CONFIG):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", kind="menu")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"never drawn: {drawn(g)}"
    g.qmp.point(0.5, 0.5)
    g.qmp.click()
    if not wait_for(lambda: "popup configured" in s.probe_log(), 5):
        return f"the menu was never configured:\n{s.probe_log()}\n{s.log()}"
    err = lock_up(g, s)
    if err:
        return err
    if not wait_for(lambda: "popup done" in s.probe_log(), 5):
        return f"the menu open as the lock came was not dismissed:\n{s.probe_log()}"
    typed_before = s.probe_log().count(" pressed")
    err = unlock(g, s)
    if err:
        return err
    if s.probe_log().count(" pressed") != typed_before:
        return f"keys typed at the lock reached the client whose menu was open:\n{s.probe_log()}"
    return None


# An input method holding the keyboard reads what is typed while the session
# is unlocked, and no key under the lock: The password unlocks, and the
# input method's hold was given none of it.
def test_an_input_method_reads_no_key_under_the_lock(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    if not s.start(config=LOCK_CONFIG):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"never drawn: {drawn(g)}"
    ime = "/tmp/ime.log"
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 setsid -f probe ime > {ime} 2>&1 < /dev/null")
    if not wait_for(lambda: "ime grabbed" in s.probe_log(ime), 5):
        return f"the input method never held the keyboard:\n{s.probe_log(ime)}\n{s.log()}"
    g.qmp.keys("a")
    if not wait_for(lambda: "ime key 30 pressed" in s.probe_log(ime), 5):
        return f"the input method's hold reads no key of an unlocked session:\n{s.probe_log(ime)}"
    err = lock_up(g, s)
    if err:
        return err
    read_before = s.probe_log(ime).count(" pressed")
    err = unlock(g, s)
    if err:
        return err
    if s.probe_log(ime).count(" pressed") != read_before:
        return f"an input method read keys typed at the lock:\n{s.probe_log(ime)}"
    return None


# GORDIAN KNOT itself, the lock installed beside the compositor: It
# covers the screen, its clock shows every second, it wakes about once a
# second while nobody types, where a 50 ms poll woke it twenty times, and
# the password unlocks it.
def test_gordian_knot_locks_ticks_idles_and_unlocks(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    if not s.start(config=LOCK_CONFIG):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"the client never showed: {drawn(g)}"
    err = lock_up(g, s)
    if err:
        return err

    # The SYSTEM panel sits centered above the middle: Its TIME row changes.
    w, h, _ = g.qmp.screendump(SHOT)
    last, changes = None, 0
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        _, _, rgb = g.qmp.screendump(SHOT)
        rows = b"".join(rgb[(y * w + w // 2 - 280) * 3:(y * w + w // 2 + 280) * 3]
                        for y in range(h // 2 - 260, h // 2 + 20))
        digest = hashlib.blake2b(rows, digest_size=8).digest()
        changes += last is not None and digest != last
        last = digest
    if changes < 4:
        return f"the lock's clock changed {changes} times in 6 s"

    def wakeups() -> int:
        out = s.sh("for p in $(pgrep -x gordian_knot); do grep -h '^voluntary_ctxt_switches:' /proc/$p/task/*/status; done").stdout
        return sum(int(line.split()[1]) for line in out.splitlines())

    before, cpu = wakeups(), lock_ticks(s)
    time.sleep(5)
    woke, cpu = wakeups() - before, lock_ticks(s) - cpu
    log("INFO", f"  the idle lock woke {woke} times and used {cpu} CPU ticks in 5 s on a {w}x{h} head")
    if woke > 12:
        return f"the idle lock woke {woke} times in 5 s"

    return unlock(g, s)


# The lock's holder and its renderers. The holder keeps the password: No
# core dump, and nothing of it for the user's other processes to read. It
# draws nothing; a renderer to a monitor draws the panels under seccomp and
# landlock, with no new privileges, and is refused no system call. A tick of
# the clock damages the SYSTEM panel alone, where the whole screen was drawn
# into a fresh buffer each second, and an idle lock costs next to no CPU.
def test_gordian_knots_renderer_is_sandboxed_and_ticks_one_panel(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    # The locker's requests to the compositor go to the session's log.
    config = LOCK_CONFIG + '\n[session]\nlocker = "env WAYLAND_DEBUG=1 gordian_knot"\n'
    if not s.start(config=config):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"the client never showed: {drawn(g)}"
    err = lock_up(g, s)
    if err:
        return err
    w, h, _ = g.qmp.screendump(SHOT)

    renderers = s.sh("pgrep -f -- --ui-shm").stdout.split()
    holders = [p for p in s.sh("pgrep -x gordian_knot").stdout.split() if p not in renderers]
    if len(renderers) != 1 or len(holders) != 1:
        return f"the lock is not one holder and one renderer to the monitor: {holders} and {renderers}\n{s.log()}"
    status = s.sh(f"grep -E '^(Seccomp|NoNewPrivs):' /proc/{renderers[0]}/status").stdout.split()
    if status != ["NoNewPrivs:", "1", "Seccomp:", "2"]:
        return f"the renderer does not draw under seccomp with no new privileges: {status}"
    # What a process keeps to itself in /proc is root's once it cannot be
    # dumped, and closed to the user's other processes.
    owner = s.sh(f"stat -c %u /proc/{holders[0]}/fd").stdout.strip()
    if owner != "0":
        return f"the holder can be dumped: What it keeps in /proc is user {owner}'s"
    if s.sh(f"cat /proc/{holders[0]}/environ").returncode == 0:
        return "the holder can be read by the user's other processes"

    def damage() -> list[tuple[int, ...]]:
        log = s.sh("cat /tmp/demiurge.log").stdout
        return [tuple(int(v) for v in m) for m in re.findall(r"damage_buffer\((-?\d+), (-?\d+), (\d+), (\d+)\)", log)]

    first = damage()
    if (0, 0, w, h) not in first:
        return f"the lock's first frame did not damage the whole {w}x{h} screen: {first}"
    cpu = lock_ticks(s)
    time.sleep(10)
    cpu = lock_ticks(s) - cpu
    ticks = damage()[len(first):]
    log("INFO", f"  the idle lock used {cpu} CPU ticks in 10 s and damaged {sorted(set(ticks))} {len(ticks)} times")
    if len(ticks) < 8 or len(set(ticks)) != 1:
        return f"ten idle seconds did not damage one panel about once a second: {ticks}"
    _, _, tw, th = ticks[0]
    if tw * th * 4 > w * h:
        return f"a tick of the clock damaged {tw}x{th} of a {w}x{h} screen"
    if cpu > 3:
        return f"the idle lock used {cpu} CPU ticks in 10 s"
    if "seccomp: denied" in s.sh("cat /tmp/demiurge.log").stdout:
        return f"the renderer was refused a system call:\n{s.sh('grep seccomp /tmp/demiurge.log').stdout}"
    return unlock(g, s)


# A monitor plugged in under the lock is covered by it, where it came up
# black, and unplugged again leaves the lock holding the first.
def test_a_monitor_plugged_in_under_the_lock_is_covered(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    if not s.start(config=LOCK_CONFIG):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"the client never showed: {drawn(g)}"
    err = lock_up(g, s)
    if err:
        return err

    def demiurge_log() -> str:
        return re.sub(r"\x1b\[[0-9;]*m", "", s.sh("cat /tmp/demiurge.log").stdout)

    g.vnc1.head(1024, 768)
    if not wait_for(lambda: len([line for line in demiurge_log().splitlines() if "monitor lit" in line]) == 2, 10):
        return f"the second monitor was never lit:\n{s.log()}"
    corners = [(2, 2), (1021, 2), (2, 765), (1021, 765)]
    covered = lambda: all(pixel(g.qmp.screendump(SHOT, head=1), *p) == BLUE for p in corners)
    if not wait_for(covered, 10):
        shot = g.qmp.screendump(SHOT, head=1)
        return f"the monitor plugged in under the lock shows {[pixel(shot, *p) for p in corners]}:\n{s.log()}"
    g.vnc1.head(0, 0)
    if not wait_for(lambda: "monitor dropped" in demiurge_log(), 10):
        return f"the unplugged monitor was never dropped:\n{s.log()}"
    time.sleep(1)
    if not lock_covers(g):
        return f"the lock did not hold the first monitor once the second went:\n{s.log()}"
    return unlock(g, s)


# A key held at the lock repeats: Ten characters typed are gone under a held
# BackSpace, and the password alone unlocks. What is typed while PAM is
# asked was typed blind and is dropped: The password typed over a wrong
# one's check does not unlock, and typed again once the check is over it
# does.
def test_the_lock_repeats_a_held_key_and_drops_what_is_typed_while_it_verifies(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    if not s.start(config=LOCK_CONFIG):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"the client never showed: {drawn(g)}"
    err = lock_up(g, s)
    if err:
        return err
    typed(g, "xxxxxxxxxx")
    # QEMU hands the typed keys over one after another, and a key held is
    # handed over at once: It waits for them.
    time.sleep(1)
    g.qmp.hold("backspace", True)
    time.sleep(2)
    g.qmp.hold("backspace", False)
    err = unlock(g, s)
    if err:
        return f"a held BackSpace did not repeat at the lock: {err}"

    err = lock_up(g, s)
    if err:
        return err
    typed(g, "wrong")
    g.qmp.keys("ret")
    typed(g, TEST_PASSWORD)
    g.qmp.keys("ret")
    time.sleep(4)
    if not lock_covers(g) or s.sh("pgrep -x gordian_knot").returncode != 0:
        return "the password typed while a wrong one was checked unlocked the session"
    return unlock(g, s)


# The idle timer locks the session with GORDIAN KNOT, and the password typed
# at it unlocks.
def test_an_idle_session_is_locked_and_the_password_unlocks_it(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    if not s.start(config=LOCK_CONFIG + "\n[input.idle]\nlock_seconds = 5\n"):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: lock_covers(g), 20):
        return f"the idle session was never locked:\n{s.log()}"
    return unlock(g, s)


# An X11 window that held the keyboard reads no key under the lock: The
# password typed at the lock unlocks, and the window, which read a key
# typed before the lock, was given none of it. XWayland is handed only
# what the compositor gives its windows, so no X client sees the password.
def test_an_x11_window_reads_no_key_under_the_lock(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    if not s.start(xwayland=True, config=LOCK_CONFIG):
        return "demiurge or its XWayland never came up:\n" + s.log()
    x11 = "/tmp/x11.log"
    s.x11_client("00ff00", x11)
    if not wait_for(lambda: "focus in" in s.probe_log(x11), 10):
        return f"the X11 window never got the keyboard:\n{s.probe_log(x11)}\n{s.log()}"
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"the X11 window never showed: {drawn(g)}"
    g.qmp.keys("a")
    if not wait_for(lambda: "key 38" in s.probe_log(x11), 5):
        return f"a key typed never reached the X11 window:\n{s.probe_log(x11)}"
    err = lock_up(g, s)
    if err:
        return err
    read_before = s.probe_log(x11).count("key ")
    err = unlock(g, s)
    if err:
        return err
    if s.probe_log(x11).count("key ") != read_before:
        return f"an X11 window read keys typed at the lock:\n{s.probe_log(x11)}"
    return None


# The VT lock's holder is root, and reads its config as the user who asked
# for the lock: A $HOME whose config is a link to a file only root may read
# is refused as that user is refused it, where the holder read the file as
# root and printed the line its parse failed on.
def test_the_vt_lock_reads_its_config_as_the_user(g: Guest, s: Session) -> str | None:
    setuid, home = "/usr/local/bin/gk-setuid", "/tmp/gk-home"
    s.sh(f"sudo -n install -m 4755 -o root -g root /usr/local/bin/gordian_knot {setuid}"
         f" && mkdir -p {home}/.config/demiurge && ln -sf /etc/shadow {home}/.config/demiurge/config.toml")
    try:
        r = s.sh(f"HOME={home} timeout 10 {setuid} --vt < /dev/null", timeout=30)
        said = r.stdout + r.stderr
        if r.returncode == 0:
            return f"the VT lock ran on a config its user cannot read:\n{said}"
        if re.search(r"root:|\$[0-9a-z]+\$", said):
            return "the VT lock's holder read /etc/shadow as root and printed a line of it"
        if "denied" not in said:
            return f"the holder was not refused the file as its user is:\n{said}"
        return None
    finally:
        s.sh(f"sudo -n rm -f {setuid}; rm -rf {home}")


# `gordian_knot --check-config` says what the lock relies on to check a
# password: The scheme the system hashes passwords with as they are set,
# yescrypt on Arch, and a warning under one older, whether login.defs names
# it or pam_unix's own `password` line, which counts over login.defs.
def test_gordian_knot_says_what_passwords_are_hashed_with(g: Guest, s: Session) -> str | None:
    check = "gordian_knot --check-config"
    said = s.sh(check).stdout
    if "config ok" not in said or "passwords are hashed with yescrypt as they are set" not in said:
        return f"--check-config under the system's own login.defs said:\n{said}"
    s.sh("sudo -n cp /etc/login.defs /tmp/login.defs.kept"
         " && sudo -n sed -i 's/^ENCRYPT_METHOD.*/ENCRYPT_METHOD SHA512/' /etc/login.defs")
    try:
        said = s.sh(check).stdout
        if "warning: passwords are hashed with SHA512, older than yescrypt" not in said or "login.defs" not in said:
            return f"--check-config under a login.defs of sha512crypt said:\n{said}"
    finally:
        s.sh("sudo -n cp /tmp/login.defs.kept /etc/login.defs; sudo -n rm -f /tmp/login.defs.kept")
    s.sh("echo 'password required pam_unix.so sha256 shadow' | sudo -n tee /etc/pam.d/zz-gordian-test > /dev/null")
    try:
        said = s.sh(check).stdout
        if "warning: passwords are hashed with SHA256" not in said or "/etc/pam.d/zz-gordian-test" not in said:
            return f"--check-config under a pam_unix line of sha256crypt said:\n{said}"
        return None
    finally:
        s.sh("sudo -n rm -f /etc/pam.d/zz-gordian-test")


# A lock whose compositor dies leaves with it. It stayed, its socket closed
# and never looked at, and spun a core until something killed it.
def test_gordian_knot_leaves_when_its_compositor_dies(g: Guest, s: Session) -> str | None:
    if not s.start(config=LOCK_CONFIG):
        return "demiurge never opened its socket:\n" + s.log()
    err = lock_up(g, s)
    if err:
        return err
    s.sh("pkill -KILL -x demiurge")
    if not wait_for(lambda: s.sh("pgrep -x gordian_knot").returncode != 0, 3, step=0.2):
        before = lock_ticks(s)
        time.sleep(2)
        return f"the lock outlived its compositor, using {lock_ticks(s) - before} CPU ticks in 2 s"
    return None


def bar_left(g: Guest) -> list[tuple[int, int, int]]:
    """The left half of the bar's middle rows: The tag strip and whatever
    is drawn after it, away from the clock."""
    shot = g.qmp.screendump(SHOT)
    return [pixel(shot, x, y) for y in range(8, BAR_HEIGHT - 8) for x in range(shot[0] // 2)]


def test_super_r_runs_what_is_typed_into_the_bar(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    window, mark = "/tmp/probe-a.log", "/tmp/prompt-ran"
    s.client("00ff00", window)
    if not wait_for(lambda: "keyboard enter" in s.probe_log(window), 5):
        return f"the window never got the keyboard:\n{s.probe_log(window)}"
    s.sh(f"rm -f {mark}")
    before = bar_left(g)
    g.qmp.keys("meta_l", "r")
    if not wait_for(lambda: bar_left(g) != before, 5):
        return f"Super+R drew no prompt in the bar:\n{s.log()}"
    typed(g, f"touch {mark}")
    g.qmp.keys("ret")
    if not wait_for(lambda: s.sh(f"test -e {mark}").returncode == 0, 5):
        return f"the command typed into the prompt never ran:\n{s.log()}"
    if "key 30 pressed" in s.probe_log(window):
        return f"a key typed into the prompt reached the window:\n{s.probe_log(window)}"
    if not wait_for(lambda: bar_left(g) == before, 5):
        return "the prompt stayed in the bar after Return"
    return None


def bar_title_area(g: Guest) -> list[tuple[int, int, int]]:
    """The bar's middle rows from its midpoint to the clock's room, where the
    title and notifications are drawn."""
    shot = g.qmp.screendump(SHOT)
    w = shot[0]
    return [pixel(shot, x, y) for y in range(6, BAR_HEIGHT - 6) for x in range(w // 2, w - 400)]


def cyan(p: tuple[int, int, int]) -> bool:
    return p[0] < 100 and p[1] > 150 and p[2] > 150


def test_the_bar_shows_the_title_and_a_notification_over_it(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    window = "/tmp/probe-a.log"
    s.client("00ff00", window)
    if not wait_for(lambda: "keyboard enter" in s.probe_log(window), 5):
        return f"the window never got the keyboard:\n{s.probe_log(window)}"
    if not wait_for(lambda: any(p != BAR for p in bar_title_area(g)), 5):
        return f"the focused window's title never reached the bar:\n{s.log()}"
    g.qmp.keys("meta_l", "f1")
    if not wait_for(lambda: any(cyan(p) for p in bar_title_area(g)), 5, step=0.2):
        return f"the volume bind's notification never reached the bar:\n{s.log()}"
    title_back = lambda: (area := bar_title_area(g)) and not any(cyan(p) for p in area) and any(p != BAR for p in area)
    if not wait_for(title_back, 5):
        return "the notification never gave the bar back to the title"
    return None


def test_super_drag_moves_a_window_out_of_its_tile(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    shot = g.qmp.screendump(SHOT)
    w, h, _ = shot
    if window_origin(shot, GREEN) != (0, BAR_HEIGHT):
        return f"the window is not tiled at the work area's corner: {window_origin(shot, GREEN)}"
    # Super held, the left button drags the window by (100, 60).
    g.qmp.place(w // 3, h * 2 // 3, w, h)
    g.qmp.hold("meta_l", True)
    # The keyboard and the mouse are separate devices: Super is pressed
    # before the button only if it has arrived first.
    time.sleep(0.2)
    g.qmp.button("left", True)
    g.qmp.place(w // 3 + 100, h * 2 // 3 + 60, w, h)
    g.qmp.button("left", False)
    g.qmp.hold("meta_l", False)
    want = (100, BAR_HEIGHT + 60)
    if not wait_for(lambda: window_origin(g.qmp.screendump(SHOT), GREEN) == want, 5):
        return f"Super+drag left the window's corner at {window_origin(g.qmp.screendump(SHOT), GREEN)}, not {want}:\n{s.log()}"
    return None


def cursor_shown(g: Guest, at: tuple[int, int]) -> bool:
    """Whether the cursor is drawn at `at` over the green window: Anything
    but green in the box right of and below its hotspot."""
    shot = g.qmp.screendump(SHOT)
    x, y = at
    return any(pixel(shot, x + dx, y + dy) != GREEN for dx in range(1, 10) for dy in range(1, 16))


def test_the_cursor_hides_while_the_pointer_is_still(g: Guest, s: Session) -> str | None:
    if not s.start(config=CONFIG + "\n[cursor]\nauto_hide = true\nauto_hide_seconds = 1\n"):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    at = (w // 3, h * 2 // 3)
    g.qmp.place(*at, w, h)
    if not wait_for(lambda: cursor_shown(g, at), 2, step=0.1):
        return "no cursor was drawn where the pointer moved"
    if not wait_for(lambda: not cursor_shown(g, at), 4):
        return "the cursor never hid with the pointer still"
    at = (at[0] + 40, at[1] + 20)
    g.qmp.place(*at, w, h)
    if not wait_for(lambda: cursor_shown(g, at), 2, step=0.1):
        return "the cursor did not come back as the pointer moved"
    return None


def tag_in_view(g: Guest) -> tuple[int, int]:
    """The cell of the tag in view on head 0's bar, left and right edge: Its
    square of the accent where the bar's middle row crosses it, and the two
    pixels the square stands in from its cell on either side. (0, 0) with
    none."""
    shot = g.qmp.screendump(SHOT)
    xs = [x for x in range(shot[0] // 2) if pixel(shot, x, BAR_HEIGHT // 2) == ACCENT]
    return (xs[0] - 2, xs[-1] + 3) if xs else (0, 0)


def panel(p: tuple[int, int, int]) -> bool:
    """A menu's panel over the bar's red: The bar's color a shade lighter."""
    return p[0] >= 250 and 8 <= p[1] <= 24 and 8 <= p[2] <= 24


def menu_open(g: Guest, left: int) -> bool:
    """Whether a menu hangs from the bar with its panel's left side at
    `left`: The panel's color above its first row."""
    return panel(pixel(g.qmp.screendump(SHOT), left + 8, BAR_HEIGHT + MENU_DROP + 2))


def test_a_minimized_window_comes_back_from_the_tag_menu(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    g.qmp.keys("meta_l", "m")
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w // 3, h * 2 // 3) != GREEN, 5):
        return f"Super+M left the window on the screen:\n{s.log()}"
    # The tag in view, clicked on the bar, hangs its menu under it, a shade
    # lighter than the bar's red; a click on the window's row brings it back.
    left, right = tag_in_view(g)
    if right <= left:
        return "no tag is drawn in view on the bar"
    g.qmp.place((left + right) // 2, BAR_HEIGHT // 2, w, h)
    g.qmp.click()
    if not wait_for(lambda: menu_open(g, left), 5):
        at = (left + 8, BAR_HEIGHT + MENU_DROP + 2)
        return f"a click on the tag in view hung no menu under it: {pixel(g.qmp.screendump(SHOT), *at)} at {at}"
    g.qmp.place(left + 110, BAR_HEIGHT + MENU_DROP + MENU_EDGE + 8, w, h)
    g.qmp.click()
    if not wait_for(lambda: drawn(g) is None, 5):
        return f"picking the window from the menu did not bring it back: {drawn(g)}"
    return None


def test_the_tag_menu_shows_a_windows_icon(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", kind="icon")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    left, right = tag_in_view(g)
    if right <= left:
        return "no tag is drawn in view on the bar"
    g.qmp.place((left + right) // 2, BAR_HEIGHT // 2, w, h)
    g.qmp.click()

    # The probe's icon is solid magenta, drawn in the first row.
    def icon_shown() -> bool:
        shot = g.qmp.screendump(SHOT)
        return any(pixel(shot, x, y) == MAGENTA for x in range(left, left + 240) for y in range(BAR_HEIGHT, BAR_HEIGHT + 40))

    if not wait_for(icon_shown, 5):
        return f"the tag menu shows no icon for the window:\n{s.probe_log()}\n{s.log()}"
    g.qmp.keys("esc")
    return None


# What the system menu would have the session do to the guest, written down
# in its place: [session]'s sleep, restart and shut_down each a line in a
# file, and its terminal and editor two words the session's log will show.
POWER_LOG = "/tmp/session-asked"
# The system menu from its key, as the shipped config binds it.
TUX_CONFIG = LOCK_CONFIG + f'''
[[keybind]]
mods = ["Super"]
key = "grave"
action = "system_menu"

[session]
sleep = "echo suspend >> {POWER_LOG}"
restart = "echo reboot >> {POWER_LOG}"
shut_down = "echo poweroff >> {POWER_LOG}"
terminal = "echo"
editor = "the-editor"
'''


# A window that asks for the focus without the keyboard is not given it:
# Its tag is urgent on the bar, its label in the accent where an occupied
# tag's is grey, until the window is focused.
def test_a_window_asking_for_attention_marks_its_tag_on_the_bar(g: Guest, s: Session) -> str | None:
    return asking_for_attention(g, s, x11=False)


# An X11 window out of view that asks to come forward (_NET_ACTIVE_WINDOW)
# is treated the same: Its tag is urgent until the window is focused.
def test_an_x11_window_asking_to_come_forward_marks_its_tag_on_the_bar(g: Guest, s: Session) -> str | None:
    return asking_for_attention(g, s, x11=True)


# A window is told the monitor that shows it, and that it has left it once
# its tag goes out of view, and told again as the tag comes back.
def test_a_window_is_told_the_monitor_that_shows_it(g: Guest, s: Session) -> str | None:
    tags = "".join(f'\n[[keybind]]\nmods = ["Super"]\nkey = "{n}"\naction = "view_tag"\nargs = "{n}"\n' for n in (1, 2))
    if not s.start(config=CONFIG + tags):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    told = lambda: [line for line in s.probe_log().splitlines() if line.startswith("output ") and "mode" not in line]  # noqa: E731
    if not wait_for(lambda: told() == ["output entered"], 5):
        return f"a window in view was told {told()} of its monitor\n{s.probe_log()}"
    g.qmp.keys("meta_l", "2")
    if not wait_for(lambda: told() == ["output entered", "output left"], 5):
        return f"a window whose tag went out of view was told {told()}"
    g.qmp.keys("meta_l", "1")
    if not wait_for(lambda: told() == ["output entered", "output left", "output entered"], 5):
        return f"a window whose tag came back was told {told()}"
    return None


def asking_for_attention(g: Guest, s: Session, x11: bool) -> str | None:
    tags = "".join(f'\n[[keybind]]\nmods = ["Super"]\nkey = "{n}"\naction = "view_tag"\nargs = "{n}"\n' for n in (1, 2))
    if not s.start(xwayland=x11, config=CONFIG + tags):
        return "demiurge never came up:\n" + s.log()
    if x11:
        s.x11_client("00ff00", log="/tmp/probe.log", kind="attention")
    else:
        s.client("00ff00", kind="attention")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    first = tag_in_view(g)
    if first[1] <= first[0]:
        return f"no tag is in view on the bar: {first}"

    def tint() -> int:
        """How far the first tag's cell leans to the accent: Green over blue,
        summed. The accent's ink has much more green than blue; grey ink has
        them even, but for the fringes of its edges, which cancel."""
        shot = g.qmp.screendump(SHOT)
        return sum(gr - b for _, gr, b in (pixel(shot, x, y) for y in range(BAR_HEIGHT) for x in range(first[0], first[1])))

    g.qmp.keys("meta_l", "2")
    if not wait_for(lambda: "attention asked" in s.probe_log(), 5):
        return f"the window hidden with its tag never asked for attention:\n{s.probe_log()}"
    if not wait_for(lambda: tag_in_view(g) != first and tint() > 400, 5):
        return (f"the tag of a window asking for attention is not urgent on the bar: Its cell's tint is {tint()}"
                f"\n{s.probe_log()}\n{s.log()}")
    urgent = tint()
    if drawn(g) is None:
        return "the window asking for attention was brought into view"
    g.qmp.keys("meta_l", "1")
    if not wait_for(lambda: drawn(g) is None, 5):
        return f"the tag's key did not bring the window back: {drawn(g)}"
    g.qmp.keys("meta_l", "2")
    if not wait_for(lambda: tag_in_view(g) != first and tint() < urgent // 3, 5):
        return f"the tag stayed urgent once its window had been focused: Its cell's tint is {tint()}, and was {urgent} urgent"
    log("INFO", f"  the first tag's tint was {urgent} urgent and is {tint()} once its window was focused")
    return None


# A click on the bar's clock hangs this month's calendar under it, against
# the bar's right end, over the window; a day of the month is drawn in it,
# today's on the accent; Right steps it a month, Escape closes it, and a
# second click on the clock closes it too.
def test_a_click_on_the_clock_hangs_the_calendar_under_it(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    top = BAR_HEIGHT + MENU_DROP
    # The panel's right edge, above its first row, and well down its side.
    edge = [(w - 12, top + 2), (w - 3, top + 80)]
    hangs = lambda: all(panel(pixel(g.qmp.screendump(SHOT), *p)) for p in edge)  # noqa: E731
    gone = lambda: all(pixel(g.qmp.screendump(SHOT), *p) == GREEN for p in edge)  # noqa: E731

    def on_the_clock() -> None:
        g.qmp.place(w - 30, BAR_HEIGHT // 2, w, h)
        g.qmp.click()

    def accented(shot) -> int:
        """How many of the panel's pixels are the accent, today's square."""
        return sum(pixel(shot, x, y) == ACCENT for y in range(top, top + 260, 2) for x in range(w - 260, w, 2))

    on_the_clock()
    if not wait_for(hangs, 5):
        return f"a click on the clock hung no calendar under it: {[pixel(g.qmp.screendump(SHOT), *p) for p in edge]}\n{s.log()}"
    today = accented(g.qmp.screendump(SHOT))
    if today < 20:
        return f"this month's calendar marks no day as today: {today} pixels of the accent in it"
    g.qmp.keys("right")
    if not wait_for(lambda: accented(g.qmp.screendump(SHOT)) == 0, 5):
        return "Right did not step the calendar to a month with no today in it"
    if not hangs():
        return "the calendar closed on a step"
    g.qmp.keys("esc")
    if not wait_for(gone, 5):
        return "Escape left the calendar open"
    on_the_clock()
    if not wait_for(hangs, 5):
        return "the clock's click opened no calendar a second time"
    on_the_clock()
    if not wait_for(gone, 5):
        return "a click on the clock left the calendar open"
    return None


def tux_cell(g: Guest) -> tuple[int, int]:
    """Tux's cell on head 0's bar while its first tag is in view: From the
    bar's edge pad to that tag. (0, 0) with no tag in view."""
    left, _ = tag_in_view(g)
    return (TAGS_EDGE, left) if left > TAGS_EDGE else (0, 0)


# Tux leads the bar in white, his cell spaced from the first tag. A click on
# him hangs his menu under him, his cell lit and the menu's shadow over the
# window; the pointer over a row chooses it, and a click on About DEMIURGE
# puts the version in the bar. The system_menu bind opens the menu with its
# first row chosen, and Escape or a click off it closes it.
def test_tux_leads_the_bar_and_his_menu_hangs_under_him(g: Guest, s: Session) -> str | None:
    if not s.start(config=TUX_CONFIG):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    shot = g.qmp.screendump(SHOT)
    w, h, _ = shot
    tux = tux_cell(g)
    if tux[1] - tux[0] < 12:
        return f"no cell before the first tag for Tux: {tux}"
    white = sum(pixel(shot, x, y) == WHITE for x in range(*tux) for y in range(BAR_HEIGHT))
    if white < 20:
        return f"Tux is not drawn in white in the bar's first cell {tux}: {white} white pixels"
    if any(pixel(shot, x, y) != BAR for x in (tux[0], tux[1] - 1) for y in range(BAR_HEIGHT)):
        return f"Tux fills his cell {tux} to its edges"
    # The tag in view lies on a square that stands clear of the bar's top
    # and bottom, its corners rounded.
    left, right = tag_in_view(g)
    if any(pixel(shot, x, y) != BAR for x in range(left, right) for y in (1, BAR_HEIGHT - 2)):
        return "the tag in view is lit to the bar's top or bottom"
    edge = min(y for y in range(BAR_HEIGHT) if pixel(shot, (left + right) // 2, y) == ACCENT)
    if pixel(shot, left + 2, edge) == ACCENT or pixel(shot, right - 3, edge) == ACCENT:
        return "the square the tag in view lies on has square corners"

    first_row = BAR_HEIGHT + MENU_DROP + MENU_EDGE + 8
    g.qmp.place((tux[0] + tux[1]) // 2, BAR_HEIGHT // 2, w, h)
    g.qmp.click()
    if not wait_for(lambda: menu_open(g, tux[0]), 5):
        return f"a click on Tux hung no menu under him:\n{s.log()}"
    shot = g.qmp.screendump(SHOT)
    if pixel(shot, tux[0] + 3, BAR_HEIGHT // 2) == BAR:
        return "Tux's cell is not lit with his menu open"
    if pixel(shot, tux[0] + 8, first_row) == ACCENT:
        return "a click opened the menu with its first row chosen"
    # The menu's shadow falls on the window beside its panel: The window's
    # green, darkened.
    beside = pixel(shot, tux[0] - 4, BAR_HEIGHT + MENU_DROP + 40)
    if not (beside[0] == 0 and beside[2] == 0 and 80 < beside[1] < 250):
        return f"no shadow beside the menu's panel: {beside}"

    g.qmp.place(tux[0] + 60, first_row, w, h)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), tux[0] + 8, first_row) == ACCENT, 5, step=0.2):
        return f"the pointer over the first row did not choose it: {pixel(g.qmp.screendump(SHOT), tux[0] + 8, first_row)}"
    g.qmp.click()
    if not wait_for(lambda: any(cyan(p) for p in bar_title_area(g)), 5, step=0.2):
        return f"About DEMIURGE put nothing in the bar:\n{s.log()}"
    if menu_open(g, tux[0]):
        return "picking a row left the menu open"
    time.sleep(3)
    if not any(cyan(p) for p in bar_title_area(g)):
        return "About DEMIURGE left the bar within three seconds"

    g.qmp.keys("meta_l", "grave_accent")
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), tux[0] + 8, first_row) == ACCENT, 5, step=0.2):
        return f"the system_menu bind did not open the menu with its first row chosen:\n{s.log()}"
    g.qmp.keys("esc")
    if not wait_for(lambda: not menu_open(g, tux[0]), 5, step=0.2):
        return "Escape left the menu open"

    g.qmp.keys("meta_l", "grave_accent")
    if not wait_for(lambda: menu_open(g, tux[0]), 5, step=0.2):
        return "the menu did not open a second time"
    g.qmp.place(w * 2 // 3, h * 2 // 3, w, h)
    g.qmp.click()
    if not wait_for(lambda: not menu_open(g, tux[0]), 5, step=0.2):
        return "a click off the menu left it open"
    return None


# Each row of the system menu does its work, picked by the keys: Settings…
# opens the config in [session]'s editor, in its terminal; Restart… and Shut
# Down… ask first, Cancel running nothing; Sleep locks, then runs
# [session]'s sleep; Lock Screen starts GORDIAN KNOT; Force Quit kills the
# window's process; and Log Out… ends the session once it is confirmed.
def test_the_rows_of_tuxs_menu_do_their_work(g: Guest, s: Session) -> str | None:
    if s.sh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd").returncode != 0:
        return "the guest user's password could not be set"
    s.sh(f"rm -f {POWER_LOG}")
    return rows_of_tuxs_menu(g, s)


def rows_of_tuxs_menu(g: Guest, s: Session) -> str | None:
    if not s.start(config=TUX_CONFIG):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    tux = tux_cell(g)

    def asked() -> list[str]:
        return s.sh(f"cat {POWER_LOG} 2>/dev/null").stdout.split()

    def locked() -> bool:
        return lock_covers(g)

    # The menu from its key, Down to a row, then the keys given.
    def pick(downs: int, *then: str) -> str | None:
        g.qmp.keys("meta_l", "grave_accent")
        if not wait_for(lambda: menu_open(g, tux[0]), 5, step=0.2):
            return f"the system_menu bind opened no menu:\n{s.log()}"
        for key in ("down",) * downs + then:
            g.qmp.keys(key)
        if not wait_for(lambda: not menu_open(g, tux[0]), 5, step=0.2):
            return f"the menu stayed open after {downs} Down and {then}"
        return None

    # The rows to choose, with a window focused: About DEMIURGE, Settings…,
    # Force Quit, Sleep, Restart…, Shut Down…, Lock Screen, Log Out….
    err = pick(1, "ret")
    if err:
        return err
    ran = "the-editor /home/"
    if not wait_for(lambda: ran in s.sh("cat /tmp/demiurge.log").stdout, 5):
        return f"Settings… did not open the config in the editor:\n{s.log()}"
    if "/.config/demiurge/config.toml" not in s.sh(f"grep -F '{ran}' /tmp/demiurge.log").stdout:
        return f"Settings… opened something other than the config:\n{s.log()}"

    err = pick(4, "ret", "down", "ret")
    if err:
        return err
    time.sleep(1)
    if asked():
        return f"Restart… cancelled still ran {asked()}"
    err = pick(4, "ret", "ret") or pick(5, "ret", "ret")
    if err:
        return err
    if not wait_for(lambda: asked() == ["reboot", "poweroff"], 5):
        return f"Restart… and Shut Down… confirmed ran {asked()}"

    err = pick(3, "ret")
    if err:
        return err
    if not wait_for(lambda: len(asked()) == 3, 10, step=0.2):
        return f"Sleep never asked for the sleep: {asked()}\n{s.log()}"
    if asked()[2] != "suspend":
        return f"Sleep ran {asked()[2]}"
    if not wait_for(locked, 5):
        return f"Sleep asked for the sleep with no lock on the screen:\n{s.log()}"
    err = unlock(g, s)
    if err:
        return err

    err = pick(6, "ret")
    if err:
        return err
    if not wait_for(locked, 10):
        return f"Lock Screen did not lock:\n{s.log()}"
    time.sleep(1)
    if len(asked()) != 3:
        return f"Lock Screen ran {asked()[3:]}"
    err = unlock(g, s)
    if err:
        return err

    err = pick(7, "ret", "down", "ret")
    if err:
        return err
    time.sleep(1)
    if not s.running():
        return "Log Out… cancelled ended the session"

    err = pick(2, "ret")
    if err:
        return err
    if not wait_for(lambda: s.sh("pgrep -x probe").returncode != 0, 5):
        return f"Force Quit left the window's process running:\n{s.log()}"
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w // 3, h * 2 // 3) != GREEN, 5):
        return "the window killed is still on the screen"

    # With no window Force Quit cannot be chosen, and Log Out… is a row up.
    err = pick(6, "ret", "ret")
    if err and s.running():
        return err
    if not wait_for(lambda: not s.running(), 10):
        return f"Log Out… confirmed left the session running:\n{s.log()}"
    if asked() != ["reboot", "poweroff", "suspend"]:
        return f"the session's commands ran as {asked()}"
    return None


def png_of(w: int, h: int, rgb: tuple[int, int, int]) -> bytes:
    """An 8-bit truecolor PNG all of one colour."""
    def chunk(kind: bytes, body: bytes) -> bytes:
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    rows = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def png_rows(data: bytes) -> tuple[int, int, int, list[bytes]]:
    """An 8-bit truecolor PNG, as Cairo writes one: Its width, height,
    bytes a pixel and rows."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")
    pos, idat, w, h, bpp = 8, b"", 0, 0, 0
    while pos < len(data):
        (n,) = struct.unpack(">I", data[pos:pos + 4])
        kind, body = data[pos + 4:pos + 8], data[pos + 8:pos + 8 + n]
        pos += 12 + n
        if kind == b"IHDR":
            w, h, _, color = struct.unpack(">IIBB", body[:10])
            bpp = {2: 3, 6: 4}[color]
        elif kind == b"IDAT":
            idat += body
    raw = zlib.decompress(idat)
    stride, rows, prev, i = w * bpp, [], bytearray(w * bpp), 0
    for _ in range(h):
        kind, row = raw[i], bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a = row[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if kind == 1:
                row[x] = (row[x] + a) & 255
            elif kind == 2:
                row[x] = (row[x] + b) & 255
            elif kind == 3:
                row[x] = (row[x] + (a + b) // 2) & 255
            elif kind == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                row[x] = (row[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(row))
        prev = row
    return w, h, bpp, rows


def test_the_screenshot_bind_writes_the_screen(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    # No ~/Pictures: The action makes the directory it writes into.
    s.sh("rm -rf ~/Pictures")
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    g.qmp.keys("meta_l", "s")
    if not wait_for(lambda: s.sh("ls ~/Pictures/screenshot-*.png").returncode == 0, 5):
        return f"the screenshot bind wrote no file:\n{s.log()}"
    name = s.sh("ls ~/Pictures/screenshot-*.png").stdout.split()[0]
    pw, ph, bpp, rows = png_rows(base64.b64decode(s.sh(f"base64 -w0 {name}").stdout))
    if (pw, ph) != (w, h):
        return f"the screenshot is {pw}x{ph}, the screen {w}x{h}"
    want = {(w // 2, 2): BAR, (w // 3, h * 2 // 3): GREEN, (w - 2, h - 2): GREEN}
    got = {p: tuple(rows[p[1]][p[0] * bpp:p[0] * bpp + 3]) for p in want}
    if got != want:
        return f"the screenshot shows {got} where the screen shows {want}"

    # And into the directory [session] names, where the config names one.
    s.stop()
    s.sh("rm -rf /tmp/shots/deep")
    if not s.start(config=CONFIG + '\n[session]\nscreenshots = "/tmp/shots/deep"\n'):
        return "demiurge never opened its socket on a config naming its screenshots:\n" + s.log()
    g.qmp.keys("meta_l", "s")
    if not wait_for(lambda: s.sh("ls /tmp/shots/deep/screenshot-*.png").returncode == 0, 5):
        return f"the screenshot bind wrote nothing into the directory the config names:\n{s.log()}"
    return None


def test_a_display_entry_sets_the_monitors_mode(g: Guest, s: Session) -> str | None:
    if not s.start(config=CONFIG + '\n[[display]]\nmatch = "virtual"\nmode = "1024x768"\n'):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if (w, h) != (1024, 768):
        return f"the head runs at {w}x{h}, not the [[display]] entry's 1024x768:\n{s.log()}"
    return None


def test_a_floating_window_wears_its_title_bar(g: Guest, s: Session) -> str | None:
    floating = CONFIG.replace('default_layout = "tile"', 'default_layout = "floating"\ntitle_bars = true')
    if not s.start(config=floating):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", kind="titled")
    w, h, _ = g.qmp.screendump(SHOT)
    # The probe's 400 by 300, its 30-pixel bar above it, centered below the bar.
    x, y = (w - 400) // 2, BAR_HEIGHT + (h - BAR_HEIGHT - 330) // 2

    def worn() -> bool:
        shot = g.qmp.screendump(SHOT)
        r, gr, b = pixel(shot, x + 18, y + 15)
        return r > 200 and gr < 140 and b < 140 and pixel(shot, x + 200, y + 40) == GREEN and pixel(shot, x + 200, y + 10) != GREEN

    if not wait_for(worn, 10):
        shot = g.qmp.screendump(SHOT)
        return (f"no title bar over the window: close light {pixel(shot, x + 18, y + 15)}, bar {pixel(shot, x + 200, y + 10)},"
                f" client {pixel(shot, x + 200, y + 40)}\n{s.log()}")
    g.qmp.place(x + 18, y + 15, w, h)
    g.qmp.click()
    if not wait_for(lambda: s.sh("pgrep -x probe").returncode != 0, 5):
        return "the close light did not close the window"
    return None


# A menu of a window under a title bar opens at the pointer that asked for
# it, as one of a bare window does: The bar lowers the window, and its
# popups with it. They sat a bar's height above their anchor.
def test_a_menu_under_a_title_bar_opens_at_the_pointer(g: Guest, s: Session) -> str | None:
    floating = CONFIG.replace('default_layout = "tile"', 'default_layout = "floating"\ntitle_bars = true')
    if not s.start(config=floating):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", kind="titled-menu")
    w, h, _ = g.qmp.screendump(SHOT)
    # The probe's 400 by 300 under its 30-pixel bar, centered below the bar.
    x, y = (w - 400) // 2, BAR_HEIGHT + (h - BAR_HEIGHT - 330) // 2
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), x + 200, y + 40) == GREEN
                    and pixel(g.qmp.screendump(SHOT), x + 200, y + 10) != GREEN, 10):
        shot = g.qmp.screendump(SHOT)
        return f"no window under a title bar: bar {pixel(shot, x + 200, y + 10)}, client {pixel(shot, x + 200, y + 40)}\n{s.log()}"
    # A press 100 right of and 100 below the window's own corner, come to
    # from another place so the tablet has a motion to report.
    at = (x + 100, y + 30 + 100)
    g.qmp.place(at[0] + 60, at[1] + 60, w, h)
    time.sleep(0.3)
    g.qmp.place(*at, w, h)
    g.qmp.click()
    if not wait_for(lambda: "popup configured" in s.probe_log(), 5):
        return f"the menu was never configured:\n{s.probe_log()}\n{s.log()}"
    # The menu's 160 by 90 hangs from the pointer: Its last rows are 85
    # below it, and the window shows through just above it.
    low, above = (at[0] + 80, at[1] + 85), (at[0] + 80, at[1] - 10)

    def hung() -> bool:
        shot = g.qmp.screendump(SHOT)
        return pixel(shot, *low) == MAGENTA and pixel(shot, *above) == GREEN

    if not wait_for(hung, 5):
        shot = g.qmp.screendump(SHOT)
        return (f"the menu does not hang from the pointer at {at}: {pixel(shot, *low)} 85 below it, {pixel(shot, *above)} above it"
                f"\n{s.probe_log()}")
    return None


# With title bars on, XWayland's floating windows stand under one as the X11
# stack frames them: The bar is drawn over the window with its lights, its
# close light closes the window, and a window asking for no decorations
# through _MOTIF_WM_HINTS has no bar.
def test_a_floating_x11_window_wears_a_title_bar(g: Guest, s: Session) -> str | None:
    floating = CONFIG.replace('default_layout = "tile"', 'default_layout = "floating"\ntitle_bars = true')
    if not s.start(xwayland=True, config=floating):
        return "demiurge or its XWayland never came up:\n" + s.log()
    s.x11_client("0000ff")
    w, h, _ = g.qmp.screendump(SHOT)
    # The probe's 400 by 300, its 30-pixel bar above it, centered below the bar.
    x, y = (w - 400) // 2, BAR_HEIGHT + (h - BAR_HEIGHT - 330) // 2
    red = lambda p: p[0] > 200 and p[1] < 140 and p[2] < 140  # noqa: E731

    def worn() -> bool:
        shot = g.qmp.screendump(SHOT)
        return red(pixel(shot, x + 18, y + 15)) and pixel(shot, x + 200, y + 40) == BLUE and pixel(shot, x + 200, y + 10) != BLUE

    if not wait_for(worn, 10):
        shot = g.qmp.screendump(SHOT)
        return (f"no title bar over the X11 window: close light {pixel(shot, x + 18, y + 15)}, bar {pixel(shot, x + 200, y + 10)},"
                f" client {pixel(shot, x + 200, y + 40)}\n{s.log()}")
    # Onto the close light from another place: The tablet says nothing of a
    # place it is already at, and the test before this one left it there.
    g.qmp.place(x + 200, y + 150, w, h)
    time.sleep(0.3)
    g.qmp.place(x + 18, y + 15, w, h)
    g.qmp.click()
    if not wait_for(lambda: s.sh("pgrep -x x11-probe").returncode != 0, 5):
        return f"the close light did not close the X11 window:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"

    # One that asks for no decorations: Its own 300 rows centered, no bar.
    s.x11_client("0000ff", kind="bare")
    y = BAR_HEIGHT + (h - BAR_HEIGHT - 300) // 2

    def bare() -> bool:
        shot = g.qmp.screendump(SHOT)
        return (pixel(shot, x + 200, y + 2) == BLUE and pixel(shot, x + 200, y + 297) == BLUE
                and not red(pixel(shot, x + 18, y - 15)) and pixel(shot, x + 200, y - 10) == pixel(shot, x - 20, y - 10))

    if not wait_for(bare, 10):
        shot = g.qmp.screendump(SHOT)
        return (f"a window asking for no decorations: Its top row {pixel(shot, x + 200, y + 2)}, its last {pixel(shot, x + 200, y + 297)},"
                f" above it {pixel(shot, x + 200, y - 10)} and {pixel(shot, x + 18, y - 15)}\n{s.log()}")

    # A client that takes no request to close is cut off by the close
    # light: Its window destroyed under it, it would run on with none.
    s.sh("pkill -x x11-probe; for i in $(seq 50); do pgrep -x x11-probe >/dev/null || break; sleep 0.1; done")
    s.x11_client("0000ff", kind="deaf")
    y = BAR_HEIGHT + (h - BAR_HEIGHT - 330) // 2
    # The pointer was left on the first window's close light: Off it, so the
    # light shows.
    g.qmp.place(x + 200, y + 150, w, h)
    if not wait_for(lambda: red(pixel(g.qmp.screendump(SHOT), x + 18, y + 15)), 10):
        return f"no title bar over the window that takes no close request\n{s.log()}"
    g.qmp.place(x + 18, y + 15, w, h)
    g.qmp.click()
    if not wait_for(lambda: s.sh("pgrep -x x11-probe").returncode != 0, 5):
        return f"the close light left a client that takes no close request running:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    return None


# The config saved is applied to the session it runs. A bind it adds acts,
# and the bar takes its new height with the tile under it; one that does
# not load changes nothing and is said so; a config renamed into place, as
# an editor saves, is applied as one written in place is; and title bars
# come to a floating window that asked for the compositor's, and go again.
def test_a_config_saved_is_applied_to_the_running_session(g: Guest, s: Session) -> str | None:
    config = "~/.config/demiurge/config.toml"

    def save(text: str, renamed: bool = False) -> None:
        if renamed:
            s.sh(f"cat > {config}.new << 'EOF'\n{text}\nEOF\nmv {config}.new {config}")
        else:
            s.sh(f"cat > {config} << 'EOF'\n{text}\nEOF")

    said = lambda line: int(s.sh(f"grep -c '{line}' /tmp/demiurge.log").stdout.strip() or 0)  # noqa: E731
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    # The window's under a bar of 30 pixels, the bar's under one of 60.
    below = (w // 3, BAR_HEIGHT + 15)
    at = lambda: pixel(g.qmp.screendump(SHOT), *below)  # noqa: E731

    s.sh("rm -f /tmp/reload-bind")
    g.qmp.keys("meta_l", "f9")
    time.sleep(0.5)
    if s.sh("test -e /tmp/reload-bind").returncode == 0:
        return "a bind the config does not hold yet acted"
    taller = (CONFIG.replace(f"height = {BAR_HEIGHT}", "height = 60")
              + '\n[[keybind]]\nmods = ["Super"]\nkey = "F9"\naction = "spawn"\nargs = "touch /tmp/reload-bind"\n')
    save(taller)
    if not wait_for(lambda: at() == BAR, 5):
        return f"the bar did not take the height a save gave it: {at()} under it\n{s.log()}"
    if pixel(g.qmp.screendump(SHOT), w // 3, 60 + 15) != GREEN:
        return "the tile did not go under the taller bar"
    g.qmp.keys("meta_l", "f9")
    if not wait_for(lambda: s.sh("test -e /tmp/reload-bind").returncode == 0, 5):
        return f"a bind the saved config adds does not act:\n{s.log()}"

    save("[general]\ntags = []")
    if not wait_for(lambda: said("config not reloaded") == 1, 5):
        return f"a config that does not load was not said to be left out:\n{s.log()}"
    if at() != BAR:
        return "a config that does not load changed the bar"

    save(CONFIG, renamed=True)
    if not wait_for(lambda: at() == GREEN, 5):
        return f"a config renamed into place was not applied: {at()} under the bar\n{s.log()}"

    # A floating window that asks for the compositor's title bar, 400 by
    # 300 and centered below the bar: It wears the bar from the save on.
    floating = CONFIG.replace('default_layout = "tile"', 'default_layout = "floating"')
    if not s.start(config=floating):
        return "demiurge never opened its socket on a floating config:\n" + s.log()
    s.client("00ff00", kind="titled")
    x, y = (w - 400) // 2, BAR_HEIGHT + (h - BAR_HEIGHT - 300) // 2
    bare = lambda shot: pixel(shot, x + 200, y + 10) == GREEN and pixel(shot, x + 18, y + 15) == GREEN  # noqa: E731
    if not wait_for(lambda: bare(g.qmp.screendump(SHOT)), 10):
        return f"the floating window never showed bare:\n{s.log()}"

    def worn() -> bool:
        shot = g.qmp.screendump(SHOT)
        r, gr, b = pixel(shot, x + 18, y + 15)
        return r > 200 and gr < 140 and b < 140 and pixel(shot, x + 200, y + 40) == GREEN and pixel(shot, x + 200, y + 10) != GREEN

    save(floating.replace('default_layout = "floating"', 'default_layout = "floating"\ntitle_bars = true'))
    if not wait_for(worn, 5):
        shot = g.qmp.screendump(SHOT)
        return (f"title bars did not come with the save: close light {pixel(shot, x + 18, y + 15)}, bar"
                f" {pixel(shot, x + 200, y + 10)}, client {pixel(shot, x + 200, y + 40)}\n{s.log()}")
    save(floating)
    if not wait_for(lambda: bare(g.qmp.screendump(SHOT)), 5):
        return f"title bars did not go with the save:\n{s.log()}"
    return None


def test_alt_tab_shows_the_windows_while_held(g: Guest, s: Session) -> str | None:
    def two_windows(config: str) -> tuple[int, int] | str:
        if not s.start(config=config):
            return "demiurge never opened its socket:\n" + s.log()
        s.client("00ff00", "/tmp/probe-a.log")
        s.client("0000ff", "/tmp/probe-b.log")
        w, h, _ = g.qmp.screendump(SHOT)
        tiled = lambda: {pixel(g.qmp.screendump(SHOT), x, h * 2 // 3) for x in (w // 4, w * 3 // 4)} == {GREEN, BLUE}
        if not wait_for(tiled, 10):
            return f"the two windows never tiled:\n{s.log()}"
        return w, h

    got = two_windows(CONFIG)
    if isinstance(got, str):
        return got
    w, h = got
    # Two tiles of 240 by 150, a 26-pixel title under each and 16 around.
    pw, ph = 2 * (240 + 16) + 16, 150 + 26 + 16 + 16
    px, py = (w - pw) // 2, (h - ph) // 2
    corner = (px + 6, py + 6)
    centers = [(px + 16 + 120, py + 16 + 75), (px + 16 + 256 + 120, py + 16 + 75)]
    g.qmp.hold("alt", True)
    g.qmp.keys("tab")
    shown = wait_for(lambda: pixel(g.qmp.screendump(SHOT), *corner) == BAR, 5)
    shot = g.qmp.screendump(SHOT)
    thumbs = {pixel(shot, *c) for c in centers}
    g.qmp.hold("alt", False)
    if not shown:
        return f"no overlay while Alt was held: {pixel(shot, *corner)}\n{s.log()}"
    if thumbs != {GREEN, BLUE}:
        return f"the overlay's tiles show {thumbs}, not the two windows"
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), *corner) != BAR, 5):
        return "the overlay stayed after Alt was let go"

    got = two_windows(CONFIG.replace('default_layout = "tile"', 'default_layout = "tile"\nalt_tab_preview = false'))
    if isinstance(got, str):
        return got
    g.qmp.hold("alt", True)
    g.qmp.keys("tab")
    time.sleep(1)
    drawn_off = pixel(g.qmp.screendump(SHOT), *corner) == BAR
    g.qmp.hold("alt", False)
    if drawn_off:
        return "an overlay was drawn with alt_tab_preview off"
    return None


def test_an_idle_session_blanks_powers_off_and_wakes(g: Guest, s: Session) -> str | None:
    if not s.start(config=CONFIG + "\n[input.idle]\nscreensaver_seconds = 2\ndpms_off_seconds = 4\n"):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    w, h, _ = g.qmp.screendump(SHOT)
    black = lambda: all(pixel(g.qmp.screendump(SHOT), *p) == BLACK for p in ((w // 2, 2), (w // 3, h * 2 // 3)))
    if not wait_for(black, 6):
        return f"the idle session never blanked:\n{s.log()}"
    if not wait_for(lambda: "idle; outputs off" in s.log(), 6):
        return f"the idle session never powered its monitor off:\n{s.log()}"
    g.qmp.place(w // 2, h // 2, w, h)
    if not wait_for(lambda: drawn(g) is None, 2, step=0.2):
        return f"a pointer motion did not bring the monitor back: {drawn(g)}"
    return None


def test_the_bar_clock_shows_every_second(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    w, _, _ = g.qmp.screendump(SHOT)
    last, changes, samples = None, [], []
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        w, _, rgb = g.qmp.screendump(SHOT)
        at = time.monotonic()
        samples.append(at)
        region = b"".join(rgb[(y * w + w - 400) * 3:(y * w + w) * 3] for y in range(BAR_HEIGHT))
        digest = hashlib.blake2b(region, digest_size=8).digest()
        if last is not None and digest != last:
            changes.append(at)
        last = digest
    gaps = [round(b - a, 3) for a, b in zip(changes, changes[1:])]
    if len(changes) < 6 or any(gap > 1.5 for gap in gaps):
        # The screen is read only as often as a screendump returns: A
        # second it went unread is no evidence against the clock.
        pause = max(b - a for a, b in zip(samples, samples[1:]))
        return f"the clock changed {len(changes)} times in 8 s, {gaps} apart; the screen went {pause:.3f} s unread at most"
    # The region the clock's own repaint uploads holds the clock and the bar
    # behind it: Its rows above and below the text are the bar's red.
    edges = [y for y in range(BAR_HEIGHT) if y < 4 or y >= BAR_HEIGHT - 4]
    stray = {bytes(rgb[(y * w + x) * 3:(y * w + x) * 3 + 3]) for y in edges for x in range(w - 400, w)}
    stray = [tuple(c) for c in stray if tuple(c) != BAR]
    if stray:
        return f"the clock's region is garbled: {stray[:8]}"
    return None


# What each X11 window's surface holds is let go with it: smithay 0.7.0 kept
# every XWayland surface paired by serial, about one window-sized texture
# per X11 window ever mapped.
def test_closed_x11_windows_give_their_memory_back(g: Guest, s: Session) -> str | None:
    if not s.start(xwayland=True):
        return "demiurge or its XWayland never came up:\n" + s.log()

    def rss() -> int:
        out = s.sh("grep '^VmRSS:' /proc/$(pgrep -x demiurge)/status").stdout.split()
        return int(out[1])

    def churn(n: int) -> None:
        for i in range(n):
            s.x11_client("0000ff", f"/tmp/churn{i}.log")
            time.sleep(0.4)
            s.sh("pkill -x x11-probe")
            time.sleep(0.2)

    churn(15)
    before = rss()
    churn(30)
    grown = rss() - before
    if grown > 20_000:
        return f"30 X11 windows mapped and closed grew the compositor by {grown} KiB"
    return None


# The idle session's whole cost: Every thread of the compositor, a client
# showing, its voluntary wakeups over five seconds.
def test_an_idle_session_stays_under_its_wakeup_budget(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"the client never showed: {drawn(g)}"

    def wakeups() -> int:
        out = s.sh("grep -h '^voluntary_ctxt_switches:' /proc/$(pgrep -x demiurge)/task/*/status").stdout
        return sum(int(line.split()[1]) for line in out.splitlines())

    time.sleep(2)
    before = wakeups()
    time.sleep(5)
    woke = wakeups() - before
    if woke > 150:
        return f"the idle compositor woke {woke} times in 5 s"
    return None


# cherrypie places demiurge's windows with nothing of X11 anywhere:
# XWayland is off, the Wayland cherrypie serves its API on the compositor's
# own socket name, and its rule sends probe's window to tag 2, out of
# sight. demiurge had reached cherrypie only through XWayland's display.
def test_the_wayland_cherrypie_places_a_window_with_no_xwayland(g: Guest, s: Session) -> str | None:
    s.sh("cat > /tmp/cherrypie.toml << 'EOF'\n[[rule]]\nclass = \"probe\"\nworkspace = 2\nEOF")
    config = CONFIG.replace(f"height = {BAR_HEIGHT}\n", f"height = {BAR_HEIGHT}\nclock_format = \"%H:%M\"\n"
                            "tag_empty_fg = \"#0000ff\"\ntag_occupied_fg = \"#00ff00\"\n")
    config += '\n[startup]\ncommands = ["cherrypie --config /tmp/cherrypie.toml"]\n'
    if not s.start(config=config):
        return "demiurge never opened its socket:\n" + s.log()
    if not wait_for(lambda: s.sh(f"test -S {RUNTIME}/cherrypie-wayland_1.sock").returncode == 0, 10):
        return "cherrypie never served its API on the compositor's socket name:\n" + s.log()
    if s.sh("pgrep -x Xwayland").returncode == 0:
        return "XWayland ran"
    s.client("00ff00")

    def occupied_drawn() -> bool:
        return any(gr > r and gr > b for r, gr, b in bar_left(g))

    if not wait_for(occupied_drawn, 10, step=0.2):
        return f"cherrypie's rule never put the window on tag 2:\n{s.log()}"
    if drawn(g) is None:
        return "the window showed on tag 1, where cherrypie's rule did not put it"
    return None


# A tag's look follows its windows at once, with nothing else behind it:
# The clock shows minutes, no window shows to put a title in the bar, and a
# window maps onto tag 2, out of sight, three seconds in. Only tag 2's
# occupied mark changes.
def test_a_window_mapped_on_a_hidden_tag_marks_it_at_once(g: Guest, s: Session) -> str | None:
    config = CONFIG.replace(f"height = {BAR_HEIGHT}\n", f"height = {BAR_HEIGHT}\nclock_format = \"%H:%M\"\n"
                            "tag_empty_fg = \"#0000ff\"\ntag_occupied_fg = \"#00ff00\"\n")
    config += ('\n[[startup.spawn]]\ncmd = "sh -c \'sleep 3; exec probe color 00ff00\'"\n'
               'class = "probe"\ntag = "2"\n')
    if not s.start(config=config):
        return "demiurge never opened its socket:\n" + s.log()

    # A tag's text in the occupied color: Green over the red bar, its small
    # glyphs' edges blended with it.
    def occupied_drawn() -> bool:
        return any(gr > r and gr > b for r, gr, b in bar_left(g))

    time.sleep(1)
    if occupied_drawn():
        return "a tag was drawn occupied before any window mapped"
    if not wait_for(occupied_drawn, 8, step=0.1):
        return f"tag 2 was not drawn occupied once its window mapped:\n{s.log()}"
    return None


def test_an_x11_window_tiles_and_takes_the_keyboard(g: Guest, s: Session) -> str | None:
    if not s.start(xwayland=True):
        return "demiurge or its XWayland never came up:\n" + s.log()
    wayland, x11 = "/tmp/probe-a.log", "/tmp/x11.log"
    s.client("00ff00", wayland)
    if not wait_for(lambda: "keyboard enter" in s.probe_log(wayland), 5):
        return f"the Wayland window never got the keyboard:\n{s.probe_log(wayland)}"
    s.x11_client("0000ff", x11)
    if not wait_for(lambda: "focus in" in s.probe_log(x11), 10):
        return f"the X11 window never got the keyboard:\n{s.probe_log(x11)}\n{s.log()}"
    if not wait_for(lambda: "keyboard leave" in s.probe_log(wayland), 5):
        return f"the Wayland window kept the keyboard:\n{s.probe_log(wayland)}"
    # Tiled: The Wayland window the master on the left, the X11 one the
    # stack on the right, each its own color.
    w, h, _ = g.qmp.screendump(SHOT)
    sides = {(w // 8, h // 2): GREEN, (w * 7 // 8, h // 2): BLUE}
    if not wait_for(lambda: all(pixel(g.qmp.screendump(SHOT), *p) == c for p, c in sides.items()), 10):
        return f"not tiled side by side: {[pixel(g.qmp.screendump(SHOT), *p) for p in sides]}\n{s.probe_log(x11)}"
    g.qmp.keys("a")
    if not wait_for(lambda: "key 38" in s.probe_log(x11), 5):
        return f"a key typed never reached the focused X11 window:\n{s.probe_log(x11)}"
    if "key 30" in s.probe_log(wayland):
        return f"a key meant for the X11 window reached the Wayland one:\n{s.probe_log(wayland)}"
    return None


# An X11 window drawing its own borders resizes itself from its top left,
# asking through _NET_WM_MOVERESIZE with the button held on it: Its top and
# left edges follow the pointer while its bottom right corner holds.
def test_an_x11_windows_own_resize_from_the_top_left_keeps_its_bottom_right_corner(g: Guest, s: Session) -> str | None:
    floating = CONFIG.replace('default_layout = "tile"', 'default_layout = "floating"')
    if not s.start(xwayland=True, config=floating):
        return "demiurge or its XWayland never came up:\n" + s.log()
    x11 = "/tmp/x11.log"
    s.x11_client("ff00ff", x11, kind="corner")
    w, h, _ = g.qmp.screendump(SHOT)
    # It opens at its own size, centered in the work area below the bar.
    x, y = (w - 400) // 2, BAR_HEIGHT + (h - BAR_HEIGHT - 300) // 2
    if not wait_for(lambda: f"configure {x} {y} 400 300" in s.probe_log(x11), 10):
        return f"the X11 window did not open centered below the bar:\n{s.probe_log(x11)}\n{s.log()}"
    g.qmp.place(x + 20, y + 20, w, h)
    time.sleep(0.3)
    g.qmp.button("left", True)
    if not wait_for(lambda: "moveresize asked" in s.probe_log(x11), 5):
        g.qmp.button("left", False)
        return f"the press never reached the X11 window:\n{s.probe_log(x11)}"
    time.sleep(0.3)
    for step in range(1, 9):
        g.qmp.place(x + 20 - 60 * step // 8, y + 20 - 50 * step // 8, w, h)
        time.sleep(0.08)
    time.sleep(0.3)
    g.qmp.button("left", False)

    def resized() -> tuple[int, ...] | None:
        found = re.findall(r"configure (-?\d+) (-?\d+) (\d+) (\d+)", s.probe_log(x11))
        return tuple(int(v) for v in found[-1]) if found else None

    def held() -> bool:
        got = resized()
        return (got is not None and (got[0] + got[2], got[1] + got[3]) == (x + 400, y + 300)
                and abs(got[2] - 460) <= 2 and abs(got[3] - 350) <= 2)

    if not wait_for(held, 5):
        return (f"the window resized from its top left is at {resized()}, where its corner held at"
                f" {(x + 400, y + 300)} and about 460x350 is wanted:\n{s.probe_log(x11)}\n{s.log()}")
    return None


# An X11 window withdrawn gives its tile back, and its tag shown again
# shows no sign of it; mapped again, it tiles again.
def test_an_x11_window_withdrawn_gives_its_tile_back_and_mapped_again_takes_one(g: Guest, s: Session) -> str | None:
    views = "".join(f'\n[[keybind]]\nmods = ["Super"]\nkey = "{n}"\naction = "view_tag"\nargs = "{n}"\n' for n in (1, 2))
    if not s.start(xwayland=True, config=CONFIG + views):
        return "demiurge or its XWayland never came up:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"the Wayland window never showed: {drawn(g)}"
    x11 = "/tmp/x11.log"
    s.x11_client("ff00ff", x11, kind="withdraw")
    if not wait_for(lambda: "focus in" in s.probe_log(x11), 10):
        return f"the X11 window never got the keyboard:\n{s.probe_log(x11)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    sides = {(w // 8, h // 2): GREEN, (w * 7 // 8, h // 2): MAGENTA}

    def tiled() -> bool:
        shot = g.qmp.screendump(SHOT)
        return all(pixel(shot, *p) == c for p, c in sides.items())

    if not wait_for(tiled, 10):
        return f"not tiled side by side: {[pixel(g.qmp.screendump(SHOT), *p) for p in sides]}\n{s.log()}"
    g.qmp.keys("a")
    if not wait_for(lambda: "withdrawn" in s.probe_log(x11), 5):
        return f"the X11 window never withdrew:\n{s.probe_log(x11)}"
    if not wait_for(lambda: drawn(g) is None, 5):
        return f"the withdrawn window's tile was not given back: {drawn(g)}\n{s.log()}"
    g.qmp.keys("meta_l", "2")
    time.sleep(0.5)
    g.qmp.keys("meta_l", "1")
    time.sleep(1)
    if drawn(g) is not None:
        return f"the withdrawn window came back with its tag: {drawn(g)}"
    s.sh("pkill -USR1 -x x11-probe")
    if not wait_for(lambda: "mapped again" in s.probe_log(x11), 5):
        return f"the X11 window never mapped again:\n{s.probe_log(x11)}"
    if not wait_for(tiled, 10):
        return f"the window mapped again did not tile: {[pixel(g.qmp.screendump(SHOT), *p) for p in sides]}\n{s.log()}"
    return None


def test_an_x11_game_asking_fullscreen_fills_the_screen(g: Guest, s: Session) -> str | None:
    if not s.start(xwayland=True):
        return "demiurge or its XWayland never came up:\n" + s.log()
    s.x11_client("ff00ff", kind="fullscreen")
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: f"configure 0 0 {w} {h}" in s.probe_log("/tmp/x11.log"), 10):
        return f"the window was never configured to the whole {w}x{h} screen:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    covered = [(w // 2, 2), (w // 3, h * 2 // 3), (w - 2, h - 2)]
    if not wait_for(lambda: all(pixel(g.qmp.screendump(SHOT), *p) == MAGENTA for p in covered), 10):
        return f"the fullscreen window does not cover the screen and the bar: {[pixel(g.qmp.screendump(SHOT), *p) for p in covered]}"
    return None


# An X11 window that grows to its monitor's size is fullscreen on it, though
# it never asks for the state, as a game does that opens small and resizes
# itself: Halls of Torment grew from where it was centered and ran off the
# screen. Asking for another size, it is a window again, under the bar.
def test_an_x11_window_grown_to_its_monitors_size_covers_the_monitor(g: Guest, s: Session) -> str | None:
    floating = CONFIG.replace('default_layout = "tile"', 'default_layout = "floating"')
    if not s.start(xwayland=True, config=floating):
        return "demiurge or its XWayland never came up:\n" + s.log()
    s.x11_client("ff00ff", kind="grow")
    w, h, _ = g.qmp.screendump(SHOT)
    # It opens at its own size, centered in the work area below the bar.
    opened = f"configure {(w - 400) // 2} {BAR_HEIGHT + (h - BAR_HEIGHT - 300) // 2} 400 300"
    if not wait_for(lambda: opened in s.probe_log("/tmp/x11.log"), 10):
        return f"the floating X11 window did not open centered below the bar ({opened}):\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    if not wait_for(lambda: f"configure 0 0 {w} {h}" in s.probe_log("/tmp/x11.log"), 10):
        return f"the window grown to {w}x{h} was never put at the monitor's corner:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    covered = [(w // 2, 2), (2, h // 2), (w - 3, h - 3)]
    if not wait_for(lambda: all(pixel(g.qmp.screendump(SHOT), *p) == MAGENTA for p in covered), 10):
        return f"the grown window does not cover the monitor and its bar: {[pixel(g.qmp.screendump(SHOT), *p) for p in covered]}"
    g.qmp.keys("a")
    if not wait_for(lambda: re.search(r"configure -?\d+ -?\d+ 640 480", s.probe_log("/tmp/x11.log")) is not None, 10):
        return f"asking for another size did not take the window out of fullscreen:\n{s.probe_log('/tmp/x11.log')}"
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w - 3, 2) == BAR, 5):
        return f"the bar did not come back over a window out of fullscreen: {pixel(g.qmp.screendump(SHOT), w - 3, 2)}"
    return None


def test_an_x11_games_mode_change_is_emulated_on_its_surface(g: Guest, s: Session) -> str | None:
    """An X11 game setting 800x600 through RandR has XWayland emulate the
    mode: Its 800x600 window, at the output's origin, is scaled through a
    viewport to fill the 1280x800 screen, and the output keeps its mode."""
    if not s.start(xwayland=True):
        return "demiurge or its XWayland never came up:\n" + s.log()
    w, h, _ = g.qmp.screendump(SHOT)
    s.x11_client("ff00ff", kind="mode")
    if not wait_for(lambda: "mode 800x600 set" in s.probe_log("/tmp/x11.log"), 10):
        return f"the mode was never set:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    covered = [(2, 2), (w // 2, h // 2 + 40), (w - 2, h - 2)]
    if not wait_for(lambda: all(pixel(g.qmp.screendump(SHOT), *p) == MAGENTA for p in covered), 10):
        return f"the 800x600 window does not fill the screen: {[pixel(g.qmp.screendump(SHOT), *p) for p in covered]}"
    sw, sh, _ = g.qmp.screendump(SHOT)
    if (sw, sh) != (w, h):
        return f"the output changed from {w}x{h} to {sw}x{sh}"
    return None


def medusa_png(s: Session, d: str) -> tuple[int, int, int, list[bytes]] | str:
    """The one screenshot MEDUSA wrote into `d`, or what is wrong."""
    names = s.sh(f"ls {d}/medusa-*.png").stdout.split()
    if len(names) != 1:
        return f"MEDUSA wrote {names} into {d}:\n{s.sh(f'cat {d}.log').stdout}"
    return png_rows(base64.b64decode(s.sh(f"base64 -w0 {names[0]}").stdout))


def test_medusa_freezes_saves_copies_pins_and_writes_the_screen(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    wayland = f"{ENV} WAYLAND_DISPLAY=wayland-1"

    def medusa(d: str, *args: str) -> None:
        s.sh(f"rm -rf {d} && mkdir -p {d} && {wayland} setsid -f medusa {' '.join(args)} -p {d}"
             f" > {d}.log 2>&1 < /dev/null")

    def at(x: int, y: int) -> tuple[int, int, int]:
        return pixel(g.qmp.screendump(SHOT), x, y)

    def dimmed(p: tuple[int, int, int]) -> bool:
        return p[0] < 20 and 110 <= p[1] <= 140 and p[2] < 20

    # A drag selecting (x1, y1)-(x2, y2), done once the overlay shows the
    # region's middle at full brightness: The keyboard is another device,
    # whose keys could otherwise reach MEDUSA before the drag does. Each step
    # waits a moment, or QEMU's tablet hands libinput the press with the
    # motions after it in one frame, a drag of nothing.
    def drag(x1: int, y1: int, x2: int, y2: int) -> bool:
        for step in (lambda: g.qmp.place(x1, y1, w, h), lambda: g.qmp.button("left", True),
                     lambda: g.qmp.place((x1 + x2) // 2, (y1 + y2) // 2, w, h),
                     lambda: g.qmp.place(x2, y2, w, h), lambda: g.qmp.button("left", False)):
            step()
            time.sleep(0.1)
        return wait_for(lambda: at((x1 + x2) // 2, (y1 + y2) // 2) == GREEN, 5)

    # The overlay shows the screen frozen and dimmed: A window mapped under
    # it does not show through.
    medusa("/tmp/medusa-save", "--no-copy")
    corner = (w - 2, h - 2)
    if not wait_for(lambda: dimmed(at(*corner)), 10):
        return f"the overlay never showed the screen dimmed: {at(*corner)}\n{s.sh('cat /tmp/medusa-save.log').stdout}"
    s.client("0000ff", "/tmp/probe-b.log")
    time.sleep(1.5)
    if not dimmed(at(*corner)):
        return f"a window mapped under the overlay showed through it ({at(*corner)}): the screen is not frozen"
    region = (100, 200, 300, 300)
    if not drag(*region):
        return f"the drag selected nothing:\n{s.sh('cat /tmp/medusa-save.log').stdout}\n{s.log()}"
    g.qmp.keys("ctrl", "s")
    if not wait_for(lambda: s.sh("pgrep -x medusa").returncode != 0, 10):
        return "Ctrl+S did not close MEDUSA"
    if not wait_for(lambda: at(*corner) == BLUE, 5):
        return f"the window mapped under the overlay is not where it was looked for: {at(*corner)}"
    shot = medusa_png(s, "/tmp/medusa-save")
    if isinstance(shot, str):
        return shot
    pw, ph, bpp, rows = shot
    if (pw, ph) != (200, 100):
        return (f"the region saved is {pw}x{ph}, not the 200x100 dragged:\n"
                f"{s.sh('cat /tmp/medusa-save.log').stdout}\n{s.log()}")
    wrong = {(x, y): tuple(rows[y][x * bpp:x * bpp + 3]) for x in (0, 99, 199) for y in (0, 49, 99)}
    wrong = {p: c for p, c in wrong.items() if c != GREEN}
    if wrong:
        return f"the region saved is not the window's pixels: {wrong}"

    # Enter saves the region and puts the same PNG on the clipboard.
    left = (w // 4, h * 2 // 3)
    medusa("/tmp/medusa-copy")
    if not wait_for(lambda: dimmed(at(*left)), 10):
        return f"the overlay never came up again: {at(*left)}\n{s.sh('cat /tmp/medusa-copy.log').stdout}"
    if not drag(*region):
        return f"the drag selected nothing:\n{s.sh('cat /tmp/medusa-copy.log').stdout}"
    g.qmp.keys("ret")
    if not wait_for(lambda: s.sh("ls /tmp/medusa-copy/medusa-*.png").returncode == 0, 10):
        return f"Enter saved nothing:\n{s.sh('cat /tmp/medusa-copy.log').stdout}"
    saved = s.sh("sha256sum /tmp/medusa-copy/medusa-*.png").stdout.split()[0]
    pasted = lambda: s.sh(f"{wayland} timeout 5 wl-paste -t image/png | sha256sum").stdout.split()[0]  # noqa: E731
    if not wait_for(lambda: pasted() == saved, 10):
        return f"the clipboard does not hold the PNG saved:\n{s.sh('cat /tmp/medusa-copy.log').stdout}"

    # Ctrl+P pins the region in place, a white border around it, until a key.
    medusa("/tmp/medusa-pin", "--no-copy")
    if not wait_for(lambda: dimmed(at(*left)), 10):
        return f"the overlay never came up for the pin: {at(*left)}"
    if not drag(*region):
        return f"the drag selected nothing:\n{s.sh('cat /tmp/medusa-pin.log').stdout}"
    g.qmp.keys("ctrl", "p")
    border = (region[0] - 1, region[1] - 1)
    if not wait_for(lambda: at(*border) == (255, 255, 255) and at(region[0] + 10, region[1] + 10) == GREEN, 10):
        return f"no pin at the region: {at(*border)} on its border\n{s.sh('cat /tmp/medusa-pin.log').stdout}\n{s.log()}"
    g.qmp.keys("a")
    if not wait_for(lambda: at(*border) == GREEN, 5):
        return f"a key did not dismiss the pin: {at(*border)}"

    # `medusa full` writes the whole screen as it shows.
    s.sh(f"rm -rf /tmp/medusa-full && mkdir -p /tmp/medusa-full && {wayland} timeout 20 medusa full --no-copy"
         " -p /tmp/medusa-full > /tmp/medusa-full.log 2>&1")
    shot = medusa_png(s, "/tmp/medusa-full")
    if isinstance(shot, str):
        return shot
    pw, ph, bpp, rows = shot
    if (pw, ph) != (w, h):
        return f"medusa full wrote {pw}x{ph}, the screen is {w}x{h}"
    screen = g.qmp.screendump(SHOT)
    points = [(w // 2, 2), left, corner, (w * 3 // 4, h // 3)]
    wrong = {p: (tuple(rows[p[1]][p[0] * bpp:p[0] * bpp + 3]), pixel(screen, *p)) for p in points}
    wrong = {p: c for p, c in wrong.items() if c[0] != c[1]}
    if wrong:
        return f"medusa full differs from the screen (written, shown): {wrong}"
    return None


# GNOSIS on the real compositor: Its
# window shows; Explorer's keys move its cursor and open what it is on, a
# folder gone into and come back from; what is typed in its search is what
# it lists; a press on a row selects it and a second opens it; a letter
# goes to the name it begins; with Ctrl the cursor moves alone and Space
# puts its row in; a band dragged over rows selects them; a path typed in
# the address takes the place of the one there; and a crumb of the
# address, pressed, is the folder gone to. What it opens it gives to the
# config's opener, which here links the file into a folder of the test's.
def test_gnosis_answers_explorers_keys_and_the_mouse(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home, opened = "/tmp/gnosis-new", "/tmp/gnosis-new-opened"
    s.sh(f"rm -rf {home} {opened} && mkdir -p {home}/.config/demiurge {home}/box {opened}"
         f" && echo one > {home}/a.txt && echo two > {home}/b.txt && echo in > {home}/box/inner.txt"
         f" && printf '[bar]\\nbg = \"#00ffff\"\\n[gnosis]\\nopener = \"ln -s -t {opened}\"\\n'"
         f" > {home}/.config/demiurge/config.toml")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    # Its list, below its rows, is the config's ground.
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731

    def press(*keys: str) -> None:
        for key in keys:
            g.qmp.keys(key)
            time.sleep(0.15)

    # What the opener was given since it was last asked, and nothing else.
    def given(name: str) -> bool:
        ok = wait_for(lambda: s.sh(f"test -L {opened}/{name}").returncode == 0, 5)
        alone = s.sh(f"ls {opened}").stdout.split() == [name]
        s.sh(f"rm -f {opened}/*")
        return ok and alone

    # The listing: box, a.txt, b.txt. Down twice is a.txt, End b.txt.
    press("down", "down", "ret")
    if not given("a.txt"):
        return f"Down, Down and Enter did not open the second row:\n{said()}"
    press("end", "ret")
    if not given("b.txt"):
        return f"End and Enter did not open the last row:\n{said()}"
    # Home and Enter go into the folder, whose one file is its first row;
    # Backspace comes back.
    press("home", "ret")
    time.sleep(0.5)
    press("down", "ret")
    if not given("inner.txt"):
        return f"Home and Enter did not go into the folder:\n{said()}"
    press("backspace")
    time.sleep(0.5)

    # Ctrl+F: What is typed is what is listed, and Down goes into it.
    g.qmp.keys("ctrl", "f")
    typed(g, "b.t")
    time.sleep(0.3)
    press("down", "ret")
    if not given("b.txt"):
        return f"the search did not leave the one file it names:\n{said()}"
    press("esc", "esc")
    time.sleep(0.3)

    # Its rows begin under its strip and its column headers; the second
    # row's middle is 114 down, give or take a pixel of the font's. Two
    # presses there open a.txt.
    g.qmp.place(w // 2, BAR_HEIGHT + 114, w, h)
    time.sleep(0.1)
    g.qmp.click()
    g.qmp.click()
    if not given("a.txt"):
        return f"two presses on the second row did not open it:\n{said()}"

    # A letter is how a name begins: From a.txt, b goes on to b.txt, and
    # after a pause a comes around the end to a.txt.
    press("b", "ret")
    if not given("b.txt"):
        return f"b did not go to the name it begins:\n{said()}"
    time.sleep(1.2)
    press("a", "ret")
    if not given("a.txt"):
        return f"a did not come around to the name it begins:\n{said()}"

    # A selected row lies on a bar of the accent, which begins left of its
    # name; its rows are 27 apart, the first's middle 87 down.
    def on_bar(n: int) -> bool:
        shot = g.qmp.screendump(SHOT)
        return any(pixel(shot, x, BAR_HEIGHT + 87 + 27 * n) == ACCENT for x in range(199, 204))

    def bars(*selected: bool) -> bool:
        return wait_for(lambda: tuple(on_bar(n) for n in range(3)) == selected, 5)

    # a.txt is selected alone. With Ctrl the cursor goes down and selects
    # nothing; Space with Ctrl puts its row in, and Enter opens that row.
    if not bars(False, True, False):
        return f"the row the letter went to is not the one selected: {[on_bar(n) for n in range(3)]}"
    g.qmp.keys("ctrl", "down")
    time.sleep(0.3)
    if not bars(False, True, False):
        return f"Ctrl+Down changed what is selected: {[on_bar(n) for n in range(3)]}"
    g.qmp.keys("ctrl", "spc")
    if not bars(False, True, True):
        return f"Ctrl+Space did not put the cursor's row in: {[on_bar(n) for n in range(3)]}"
    press("ret")
    if not given("b.txt"):
        return f"Ctrl+Down did not move the cursor to the third row:\n{said()}"

    # A band from below the last row, dragged up over the first: A press
    # there lets the selection go, and the band selects every row it
    # covers, the cursor on the row it ends on.
    g.qmp.place(w // 2, BAR_HEIGHT + 300, w, h)
    time.sleep(0.1)
    g.qmp.button("left", True)
    if not bars(False, False, False):
        g.qmp.button("left", False)
        return f"a press below the last row did not let the selection go: {[on_bar(n) for n in range(3)]}"
    for y in (260, 200, 141, 114, 87):
        g.qmp.place(w // 2 + 80, BAR_HEIGHT + y, w, h)
        time.sleep(0.1)
    ok = bars(True, True, True)
    g.qmp.button("left", False)
    if not ok:
        return f"a band dragged over the rows did not select them: {[on_bar(n) for n in range(3)]}\n{said()}"
    # Down from the first row, where the band ended, is the second.
    press("down", "ret")
    if not given("a.txt"):
        return f"the cursor is not on the row the band ended on:\n{said()}"

    # Ctrl+L: The path is selected whole, so what is typed takes its place.
    g.qmp.keys("ctrl", "l")
    typed(g, f"{home}/box")
    press("ret")
    time.sleep(0.5)
    press("down", "ret")
    if not given("inner.txt"):
        return f"a path typed in the address did not take the place of the one there:\n{said()}"

    # The address is the folder's crumbs, from the place it is under: Home,
    # then box. The first begins a little into the address, which follows
    # the three buttons; pressed, it is the folder gone to.
    g.qmp.place(125, BAR_HEIGHT + 23, w, h)
    time.sleep(0.1)
    g.qmp.click()
    time.sleep(0.5)
    press("down", "down", "ret")
    if not given("a.txt"):
        return f"a press on the first crumb did not go to the folder it names:\n{said()}"
    return None


# GNOSIS at work on files, on the real compositor: What it copies
# and cuts goes on the system's clipboard as files, a paste brings its own
# and another program's, a name taken and a removal for good are asked on
# a sheet, and Delete moves to the trash. Told by what is then on the disk.
def test_gnosis_works_on_files(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home, far = "/tmp/gnosis-jobs", "/tmp/gnosis-jobs-far"
    trash = f"{home}/.local/share/Trash"
    s.sh(f"rm -rf {home} {far} && mkdir -p {home}/.config/demiurge {home}/box {far}"
         f" && echo one > {home}/one.txt && echo kept > {home}/kept.txt && echo gone > {home}/gone.txt"
         f" && echo boxed > {home}/box/one.txt && echo far > {far}/far.txt"
         f" && printf '[bar]\\nbg = \"#00ffff\"\\n' > {home}/.config/demiurge/config.toml")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    wayland = f"{ENV} WAYLAND_DISPLAY=wayland-1"
    s.sh(f"{wayland} HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" XDG_DATA_HOME={home}/.local/share setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731
    paste = lambda mime: s.sh(f"{wayland} timeout 5 wl-paste -n -t {mime}").stdout  # noqa: E731
    text = lambda path: s.sh(f"cat '{path}' 2>/dev/null").stdout.strip()  # noqa: E731
    there = lambda path: s.sh(f"test -e '{path}'").returncode == 0  # noqa: E731
    listed = lambda path: s.sh(f"ls -A '{path}' 2>/dev/null").stdout.split("\n")  # noqa: E731

    def press(*keys: str) -> None:
        for key in keys:
            g.qmp.keys(key)
            time.sleep(0.15)

    # A question's sheet hangs from under the window's strip, in its
    # middle; its answers are set from its right, 122 down, and the one
    # chosen, its last, lies on the accent. Left of its answers the sheet
    # is its own ground, where a selected row's bar would be the accent.
    def asked() -> bool:
        def chosen() -> bool:
            shot = g.qmp.screendump(SHOT)
            on_sheet = pixel(shot, w // 2 - 200, BAR_HEIGHT + 122) != ACCENT
            return on_sheet and any(pixel(shot, x, BAR_HEIGHT + 122) == ACCENT for x in range(w // 2 + 190, w // 2 + 208))
        return wait_for(chosen, 5)

    # The listing: box, gone.txt, kept.txt, one.txt. The last, copied.
    press("end")
    g.qmp.keys("ctrl", "c")
    if not wait_for(lambda: paste("text/uri-list").strip() == f"file://{home}/one.txt", 10):
        return f"a copy did not reach the clipboard as its file: {paste('text/uri-list')!r}\n{said()}"
    if paste("x-special/gnome-copied-files") != f"copy\nfile://{home}/one.txt":
        return f"the clipboard does not say the file was copied: {paste('x-special/gnome-copied-files')!r}"

    # Pasted into the folder, where its name is taken: Asked, and nothing
    # done until it is answered. Return keeps both.
    press("home", "ret")
    time.sleep(0.5)
    g.qmp.keys("ctrl", "v")
    if not asked():
        return f"a paste onto a name taken was not asked about:\n{said()}"
    if listed(f"{home}/box") != ["one.txt", ""] or text(f"{home}/box/one.txt") != "boxed":
        return f"a paste did something before it was answered: {listed(f'{home}/box')}"
    press("ret")
    if not wait_for(lambda: text(f"{home}/box/one copy.txt") == "one", 5) or text(f"{home}/box/one.txt") != "boxed":
        return f"Return did not keep both: {listed(f'{home}/box')}\n{said()}"
    # Asked again, the answer beside it, to its left, replaces.
    g.qmp.keys("ctrl", "v")
    if not asked():
        return f"a second paste onto the name was not asked about:\n{said()}"
    press("left", "ret")
    if not wait_for(lambda: text(f"{home}/box/one.txt") == "one", 5):
        return f"Left and Return did not replace what was there: {text(f'{home}/box/one.txt')!r}\n{said()}"

    # The folder's first row, cut, and pasted where the folder is: Moved,
    # and the clipboard's no longer.
    time.sleep(0.5)
    press("home")
    g.qmp.keys("ctrl", "x")
    cut = f"cut\nfile://{home}/box/one%20copy.txt"
    if not wait_for(lambda: paste("x-special/gnome-copied-files") == cut, 10):
        return f"the clipboard does not say the file was cut: {paste('x-special/gnome-copied-files')!r}\n{said()}"
    press("backspace")
    time.sleep(0.5)
    g.qmp.keys("ctrl", "v")
    if not wait_for(lambda: text(f"{home}/one copy.txt") == "one" and not there(f"{home}/box/one copy.txt"), 5):
        return f"what was cut was not moved: {listed(home)} {listed(f'{home}/box')}\n{said()}"
    if not wait_for(lambda: paste("text/uri-list").strip() == "", 5):
        return f"what was cut and pasted is still the clipboard's: {paste('text/uri-list')!r}"

    # Another program's file: A paste brings a copy of it here.
    s.sh(f"printf 'file://{far}/far.txt\\r\\n' | {wayland} setsid -f wl-copy -t text/uri-list > /dev/null 2>&1")
    if not wait_for(lambda: paste("text/uri-list").strip() == f"file://{far}/far.txt", 10):
        return f"wl-copy's file never reached the clipboard: {paste('text/uri-list')!r}"
    time.sleep(0.5)
    g.qmp.keys("ctrl", "v")
    if not wait_for(lambda: s.sh(f"cmp -s {far}/far.txt {home}/far.txt").returncode == 0, 5):
        return f"a paste did not bring the file another program copied: {listed(home)}\n{said()}"

    # f is how far.txt begins, and Delete moves it to the trash, with the
    # record of where it was.
    time.sleep(0.5)
    press("f", "delete")
    if not wait_for(lambda: text(f"{trash}/files/far.txt") == "far" and not there(f"{home}/far.txt"), 5):
        return f"Delete did not move the file to the trash: {listed(home)} {listed(f'{trash}/files')}\n{said()}"
    if f"Path={home}/far.txt" not in text(f"{trash}/info/far.txt.trashinfo"):
        return f"the trash has no record of where the file was: {text(f'{trash}/info/far.txt.trashinfo')!r}"

    # g is how gone.txt begins. Shift+Delete asks first: A press on the
    # answer left of the one chosen lets it go, and the file stays.
    time.sleep(1.2)
    press("g")
    g.qmp.keys("shift", "delete")
    if not asked():
        return f"a removal for good was not asked about:\n{said()}"
    g.qmp.place(w // 2 + 86, BAR_HEIGHT + 122, w, h)
    time.sleep(0.1)
    g.qmp.click()
    time.sleep(0.5)
    if not there(f"{home}/gone.txt"):
        return "a press on Cancel removed the file"
    # Asked again and answered with Return, it is gone, and not to the
    # trash.
    g.qmp.keys("shift", "delete")
    if not asked():
        return f"the question let go was not asked again:\n{said()}"
    press("ret")
    if not wait_for(lambda: not there(f"{home}/gone.txt"), 5):
        return f"Return did not remove the file: {listed(home)}\n{said()}"
    if there(f"{trash}/files/gone.txt") or text(f"{home}/kept.txt") != "kept":
        return f"what was removed for good went to the trash, or more went than was selected: {listed(home)}"

    # k is how kept.txt begins. F2 types over its name where it is drawn,
    # what is before its dot selected: What is typed takes that part's
    # place, and Return gives the name.
    time.sleep(1.2)
    press("k", "f2")
    time.sleep(0.3)
    typed(g, "held")
    press("ret")
    if not wait_for(lambda: text(f"{home}/held.txt") == "kept" and not there(f"{home}/kept.txt"), 5):
        return f"F2 did not give the file the name typed over its own: {listed(home)}\n{said()}"

    # Ctrl+Shift+N makes a folder by Explorer's name for one, and types
    # over that name once the folder is here.
    time.sleep(0.5)
    g.qmp.keys("ctrl", "shift", "n")
    if not wait_for(lambda: s.sh(f"test -d '{home}/New folder'").returncode == 0, 5):
        return f"Ctrl+Shift+N made no folder: {listed(home)}\n{said()}"
    time.sleep(0.7)
    typed(g, "made")
    press("ret")
    if not wait_for(lambda: s.sh(f"test -d {home}/made").returncode == 0 and not there(f"{home}/New folder"), 5):
        return f"the folder made was not named where it is drawn: {listed(home)}\n{said()}"
    return None


# GNOSIS's clipboard beyond a paste that goes through: What was cut
# is drawn faint and stays the clipboard's while its paste is unanswered or
# let go, and is the clipboard's no longer once it is moved; and a field's
# text is copied to the clipboard and pasted from it.
def test_gnosis_keeps_what_was_cut_and_carries_a_fields_text(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home = "/tmp/gnosis-clip"
    s.sh(f"rm -rf {home} && mkdir -p {home}/.config/demiurge {home}/box"
         f" && echo one > {home}/one.txt && echo boxed > {home}/box/one.txt"
         f" && printf '[bar]\\nbg = \"#00ffff\"\\n' > {home}/.config/demiurge/config.toml")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    wayland = f"{ENV} WAYLAND_DISPLAY=wayland-1"
    s.sh(f"{wayland} HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" XDG_DATA_HOME={home}/.local/share setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731
    paste = lambda mime: s.sh(f"{wayland} timeout 5 wl-paste -n -t {mime}").stdout  # noqa: E731
    text = lambda path: s.sh(f"cat '{path}' 2>/dev/null").stdout.strip()  # noqa: E731
    there = lambda path: s.sh(f"test -e '{path}'").returncode == 0  # noqa: E731

    def press(*keys: str) -> None:
        for key in keys:
            g.qmp.keys(key)
            time.sleep(0.15)

    # The sheet of a question, as the test of the file keys tells it.
    def asked() -> bool:
        def chosen() -> bool:
            shot = g.qmp.screendump(SHOT)
            on_sheet = pixel(shot, w // 2 - 200, BAR_HEIGHT + 122) != ACCENT
            return on_sheet and any(pixel(shot, x, BAR_HEIGHT + 122) == ACCENT for x in range(w // 2 + 190, w // 2 + 208))
        return wait_for(chosen, 5)

    # How bright the letters of the second row's name are: The listing is
    # box and one.txt, rows 27 apart, the first's middle 87 down.
    def ink() -> int:
        shot = g.qmp.screendump(SHOT)
        return max(pixel(shot, x, y)[0] for x in range(204, 252) for y in range(BAR_HEIGHT + 106, BAR_HEIGHT + 123))

    # one.txt, cut, and the cursor taken off it: Its name is drawn faint.
    time.sleep(0.5)
    whole = ink()
    press("end")
    g.qmp.keys("ctrl", "x")
    cut = f"cut\nfile://{home}/one.txt"
    if not wait_for(lambda: paste("x-special/gnome-copied-files") == cut, 10):
        return f"the clipboard does not say the file was cut: {paste('x-special/gnome-copied-files')!r}\n{said()}"
    press("home")
    if not wait_for(lambda: ink() < whole - 0x30, 5):
        return f"a file that was cut is drawn as any other: {ink():#x} beside {whole:#x}"

    # Pasted where its name is taken, it is asked about; the question let
    # go, the file is where it was and is the clipboard's still.
    press("ret")
    time.sleep(0.5)
    g.qmp.keys("ctrl", "v")
    if not asked():
        return f"a paste of what was cut onto a name taken was not asked about:\n{said()}"
    time.sleep(0.5)
    if paste("x-special/gnome-copied-files") != cut:
        return f"what was cut left the clipboard before its paste was answered: {paste('x-special/gnome-copied-files')!r}"
    press("esc")
    time.sleep(1.0)
    if text(f"{home}/one.txt") != "one" or text(f"{home}/box/one.txt") != "boxed":
        return f"a paste let go did something: {text(f'{home}/one.txt')!r} {text(f'{home}/box/one.txt')!r}"
    if paste("x-special/gnome-copied-files") != cut:
        return f"a paste let go took what was cut off the clipboard: {paste('x-special/gnome-copied-files')!r}\n{said()}"

    # Pasted again and answered, it is moved, and the clipboard's no
    # longer.
    g.qmp.keys("ctrl", "v")
    if not asked():
        return f"what was cut could not be pasted again:\n{said()}"
    press("left", "ret")
    if not wait_for(lambda: text(f"{home}/box/one.txt") == "one" and not there(f"{home}/one.txt"), 5):
        return f"what was cut was not moved over the name it took: {text(f'{home}/box/one.txt')!r}\n{said()}"
    if not wait_for(lambda: paste("text/uri-list").strip() == "", 5):
        return f"what was cut and moved is still the clipboard's: {paste('text/uri-list')!r}"

    # Ctrl+L types in the address with the folder's path selected, which
    # Ctrl+C puts on the clipboard as text.
    time.sleep(0.5)
    g.qmp.keys("ctrl", "l")
    time.sleep(0.3)
    g.qmp.keys("ctrl", "c")
    if not wait_for(lambda: paste("text/plain") == f"{home}/box", 10):
        return f"the address was not copied as text: {paste('text/plain')!r}\n{said()}"
    # Another program's text, pasted over it and gone to with Return: A
    # folder made then is made there.
    s.sh(f"printf '%s' '{home}' | {wayland} setsid -f wl-copy > /dev/null 2>&1")
    if not wait_for(lambda: paste("text/plain") == home, 10):
        return f"wl-copy's text never reached the clipboard: {paste('text/plain')!r}"
    time.sleep(0.5)
    g.qmp.keys("ctrl", "a")
    time.sleep(0.15)
    g.qmp.keys("ctrl", "v")
    time.sleep(0.5)
    press("ret")
    time.sleep(0.7)
    g.qmp.keys("ctrl", "shift", "n")
    if not wait_for(lambda: s.sh(f"test -d '{home}/New folder'").returncode == 0, 5):
        made = s.sh(f"ls -A {home} {home}/box").stdout
        return f"the text pasted into the address was not the folder gone to:\n{made}\n{said()}"
    return None


# GNOSIS takes its config as it is saved, written in place or
# renamed over: The places leave and come back, the accent is another, and
# a config that does not load leaves the window as it was.
def test_gnosis_takes_its_config_as_it_is_saved(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home = "/tmp/gnosis-config"
    config = f"{home}/.config/demiurge/config.toml"
    s.sh(f"rm -rf {home} && mkdir -p {home}/.config/demiurge && echo one > {home}/one.txt"
         f" && printf '[bar]\\nbg = \"#00ffff\"\\n' > {config}")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" XDG_DATA_HOME={home}/.local/share setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731

    # The one row, selected, lies on a bar of the accent, its middle 87
    # down: Over the list, right of the places, and not over them.
    row = BAR_HEIGHT + 87
    on_bar = lambda x: pixel(g.qmp.screendump(SHOT), x, row)  # noqa: E731
    time.sleep(0.5)
    g.qmp.keys("home")
    if not wait_for(lambda: on_bar(300) == ACCENT, 5):
        return f"the row selected is not drawn on the accent: {on_bar(300)}\n{said()}"
    if on_bar(100) == ACCENT:
        return "the selected row's bar lies over the places"

    # Written in place with no places: The list, and the bar, are the
    # window's width.
    s.sh(f"printf '[bar]\\nbg = \"#00ffff\"\\n[gnosis]\\nplaces = false\\n' > {config}")
    if not wait_for(lambda: on_bar(100) == ACCENT, 5):
        return f"a config saved with no places left them there: {on_bar(100)}\n{said()}"

    # Another renamed over it, the places back and the accent another.
    s.sh(f"printf '[bar]\\nbg = \"#00ffff\"\\n[appearance]\\naccent = \"#ff00ff\"\\n' > {config}.new"
         f" && mv {config}.new {config}")
    if not wait_for(lambda: on_bar(300) == MAGENTA and on_bar(100) != MAGENTA, 5):
        return f"a config renamed over the one read was not taken: {on_bar(300)} {on_bar(100)}\n{said()}"

    # One that does not load: The window stays as it was, and says why
    # where it was started from.
    s.sh(f"printf '[appearance]\\naccent = \"#00ff00\"\\n[gnosis]\\ncolumns = [\"owner\"]\\n' > {config}")
    if not wait_for(lambda: "gnosis.columns" in said(), 5):
        return f"a config that does not load was not told of:\n{said()}"
    time.sleep(0.5)
    if on_bar(300) != MAGENTA:
        return f"a config that does not load was taken: {on_bar(300)}"
    return None


# The drives under GNOSIS's places, udisks a fake on a bus of the
# test's: A press on one that is not mounted mounts it, and the folder it
# is mounted at is shown; a press on the mark at its row's end unmounts it,
# the home shown in place of the folder that was on it; and one mounted
# already is asked no mount.
def test_gnosis_mounts_and_unmounts_a_drive(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home, media, opened = "/tmp/gnosis-drives", "/tmp/gnosis-drives-media", "/tmp/gnosis-drives-opened"
    s.sh(f"rm -rf {home} {media} {opened} && mkdir -p {home}/.config/demiurge {media} {opened}"
         f" && echo here > {home}/at-home.txt && echo carried > {media}/carried.txt"
         f" && printf '[bar]\\nbg = \"#00ffff\"\\n[gnosis]\\nopener = \"ln -s -t {opened}\"\\n'"
         f" > {home}/.config/demiurge/config.toml")
    s.sh(f"setsid -f fake-udisks {media} > /tmp/udisks.log 2>&1 < /dev/null")
    if not wait_for(lambda: s.sh("head -n 1 /tmp/udisks.log").stdout.startswith("unix:"), 10):
        return f"the fake udisks2 never came up:\n{s.sh('cat /tmp/udisks.log').stdout}"
    bus = s.sh("head -n 1 /tmp/udisks.log").stdout.strip()
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" DBUS_SYSTEM_BUS_ADDRESS='{bus}' setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731
    calls = lambda: s.sh("cat /tmp/udisks.log").stdout.splitlines()[1:]  # noqa: E731

    def press(*keys: str) -> None:
        for key in keys:
            g.qmp.keys(key)
            time.sleep(0.15)

    def click(x: int, y: int) -> None:
        g.qmp.place(x, y, w, h)
        time.sleep(0.15)
        g.qmp.click()

    # What the opener was given since it was last asked, and nothing else.
    def given(name: str) -> bool:
        ok = wait_for(lambda: s.sh(f"test -L {opened}/{name}").returncode == 0, 5)
        alone = s.sh(f"ls {opened}").stdout.split() == [name]
        s.sh(f"rm -f {opened}/*")
        return ok and alone

    # Something is written across a row of the places' side where its
    # name begins.
    def written(y: int) -> bool:
        shot = g.qmp.screendump(SHOT)
        return len({pixel(shot, x, y) for x in range(16, 60)}) > 1

    # The places are Home and Computer, their rows 27 apart in Noto Sans,
    # the default font, and Home's middle 94 down; the drives are under a
    # label of their own, USB STICK's middle 183 down and data's 210, the
    # mark that unmounts one 174 across.
    stick_y, data_y, name_x, mark_x = BAR_HEIGHT + 183, BAR_HEIGHT + 210, 60, 174
    if not wait_for(lambda: written(stick_y) and written(data_y), 10):
        return f"the drives are not under the places:\n{said()}"

    # The stick is not mounted: A press on it mounts it, and the folder it
    # is mounted at is the one listed, its one file the first row.
    stick = "Mount /org/freedesktop/UDisks2/block_devices/sdb1 true"
    click(name_x, stick_y)
    if not wait_for(lambda: calls() == [stick], 5):
        return f"a press on a drive that is not mounted asked for no mount: {calls()}\n{said()}"
    time.sleep(0.6)
    press("down", "ret")
    if not given("carried.txt"):
        return f"the drive mounted was not the folder shown:\n{said()}"

    # Mounted, its row ends in the mark that unmounts it. The folder
    # shown is on it, so the home is shown in its place.
    unstick = "Unmount /org/freedesktop/UDisks2/block_devices/sdb1 true"
    click(mark_x, stick_y)
    if not wait_for(lambda: calls() == [stick, unstick], 5):
        return f"a press on a mounted drive's mark asked for no unmount: {calls()}\n{said()}"
    time.sleep(0.6)
    press("down", "ret")
    if not given("at-home.txt"):
        return f"the home was not shown in place of a folder on the drive unmounted:\n{said()}"

    # The data is mounted already: A press on it asks for no mount.
    click(name_x, data_y)
    time.sleep(0.6)
    if calls() != [stick, unstick]:
        return f"a mounted drive was mounted again, or a call asked the user nothing: {calls()}"
    if s.sh("pgrep -x gnosis").returncode != 0:
        return f"GNOSIS did not outlast its drives:\n{said()}"
    return None


# GNOSIS under its own bar, floating: Its surface reaches a margin
# past the window on every side, with nothing drawn there, and a press in
# the margin resizes the window by the edge it is beside. The right edge
# dragged takes the window's right with it and leaves its left; the corner
# below it takes both its sides.
def test_gnosis_is_resized_from_the_margin_beside_its_edges(g: Guest, s: Session) -> str | None:
    floating = CONFIG.replace('default_layout = "tile"', 'default_layout = "floating"\ntitle_bars = true')
    if not s.start(config=floating):
        return "demiurge never opened its socket on a floating config:\n" + s.log()
    home = "/tmp/gnosis-edges"
    s.sh(f"rm -rf {home} && mkdir -p {home}/.config/demiurge && echo one > {home}/a.txt"
         f" && printf '[bar]\\nbg = \"#00ffff\"\\n' > {home}/.config/demiurge/config.toml")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731

    # The list's ground, the config's, along a row and a column through the
    # middle of the screen: Where it begins and ends is where the list
    # does, and the list ends at the window's right and above its status
    # bar. The pointer is kept off both lines.
    def list_ends() -> tuple[int, int, int] | None:
        shot = g.qmp.screendump(SHOT)
        across = [x for x in range(w) if pixel(shot, x, h // 2) == CYAN]
        down = [y for y in range(h) if pixel(shot, w // 2, y) == CYAN]
        return (across[0], across[-1], down[-1]) if across and down else None

    g.qmp.place(w // 2 + 40, h // 2 + 40, w, h)
    if not wait_for(lambda: list_ends() is not None, 5):
        return f"GNOSIS's window does not show:\n{said()}"
    time.sleep(0.5)
    left, right, bottom = list_ends()
    if right > w - 150 or left < 150:
        return f"the window does not float with room beside it: its list is from {left} to {right} of {w}"

    # The button pressed at one point, the pointer taken to another in
    # steps, and the button let go there.
    def drag(x1: int, y1: int, x2: int, y2: int) -> None:
        g.qmp.place(x1, y1, w, h)
        time.sleep(0.3)
        g.qmp.button("left", True)
        time.sleep(0.3)
        for step in range(1, 9):
            g.qmp.place(x1 + (x2 - x1) * step // 8, y1 + (y2 - y1) * step // 8, w, h)
            time.sleep(0.08)
        time.sleep(0.3)
        g.qmp.button("left", False)
        time.sleep(0.2)
        g.qmp.place(w // 2 + 40, h // 2 + 40, w, h)

    near = lambda got, want: got is not None and all(abs(a - b) <= 2 for a, b in zip(got, want))  # noqa: E731

    # Three pixels past the window's right is in its margin: Dragged 80 to
    # the right, the window is 80 wider and begins where it did.
    drag(right + 3, h // 2 + 80, right + 83, h // 2 + 80)
    if not wait_for(lambda: near(list_ends(), (left, right + 80, bottom)), 5):
        return (f"a drag of the margin beside the right edge did not widen the window: its list was {(left, right, bottom)}"
                f" and is {list_ends()}\n{said()}\n{s.log()}")
    right += 80

    # The status bar is under the list, and the window's bottom under
    # that: A press past the window's right, level with the status bar, is
    # by its corner. Dragged 40 right and 30 down, both sides go with it.
    drag(right + 3, bottom + 10, right + 43, bottom + 40)
    if not wait_for(lambda: near(list_ends(), (left, right + 40, bottom + 30)), 5):
        return (f"a drag of the margin by the corner did not take both sides: its list was {(left, right, bottom)}"
                f" and is {list_ends()}\n{said()}\n{s.log()}")

    # A press a pixel inside the window is the window's own, and resizes
    # nothing.
    right, bottom = right + 40, bottom + 30
    drag(right - 2, h // 2 + 80, right + 60, h // 2 + 80)
    time.sleep(0.5)
    if not near(list_ends(), (left, right, bottom)):
        return f"a press inside the window resized it: its list was {(left, right, bottom)} and is {list_ends()}"
    return None


# What is selected in GNOSIS is dragged by its name, the drag
# carried by the compositor: Dropped on a folder's row it is moved into the
# folder, and from there, dropped on a place, to the place.
def test_gnosis_drags_what_is_selected(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home = "/tmp/gnosis-drag"
    s.sh(f"rm -rf {home} && mkdir -p {home}/.config/demiurge {home}/box"
         f" && echo one > {home}/a.txt && echo two > {home}/b.txt"
         f" && printf '[bar]\\nbg = \"#00ffff\"\\n' > {home}/.config/demiurge/config.toml")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" XDG_DATA_HOME={home}/.local/share setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731
    text = lambda path: s.sh(f"cat '{path}' 2>/dev/null").stdout.strip()  # noqa: E731
    there = lambda path: s.sh(f"test -e '{path}'").returncode == 0  # noqa: E731
    listed = lambda path: s.sh(f"ls -A '{path}' 2>/dev/null").stdout.split()  # noqa: E731

    # The button pressed at one point, the pointer taken to another in
    # steps, and the button let go there. The press selects the row, which
    # the window draws before the pointer moves.
    def drag(x1: int, y1: int, x2: int, y2: int) -> None:
        g.qmp.place(x1, y1, w, h)
        time.sleep(0.2)
        g.qmp.button("left", True)
        time.sleep(0.4)
        for step in range(1, 9):
            g.qmp.place(x1 + (x2 - x1) * step // 8, y1 + (y2 - y1) * step // 8, w, h)
            time.sleep(0.08)
        time.sleep(0.3)
        g.qmp.button("left", False)

    # The listing: box, a.txt, b.txt, their rows 27 apart and the first's
    # middle 87 down; a name begins a little into its column. a.txt, held
    # by its name, is dropped on box's row.
    drag(215, BAR_HEIGHT + 114, 400, BAR_HEIGHT + 87)
    if not wait_for(lambda: text(f"{home}/box/a.txt") == "one" and not there(f"{home}/a.txt"), 5):
        return f"a file dropped on a folder's row was not moved into it: {listed(home)} {listed(f'{home}/box')}\n{said()}\n{s.log()}"
    if text(f"{home}/b.txt") != "two":
        return f"more went than was dragged: {listed(home)}"

    # Into the folder, whose one file is its first row. Dropped on the
    # first of the places, the home, it is moved back there.
    time.sleep(0.5)
    g.qmp.keys("home")
    time.sleep(0.15)
    g.qmp.keys("ret")
    time.sleep(0.6)
    drag(215, BAR_HEIGHT + 87, 95, BAR_HEIGHT + 95)
    if not wait_for(lambda: text(f"{home}/a.txt") == "one" and not there(f"{home}/box/a.txt"), 5):
        return f"a file dropped on a place was not moved to it: {listed(home)} {listed(f'{home}/box')}\n{said()}\n{s.log()}"
    return None


# GNOSIS wears the icons of the theme its config names, drawn
# through the system's librsvg: A folder's and a text file's in the list,
# and Home's in the places. The theme and the MIME database are the test's,
# under the data directory GNOSIS is given, each icon a square of a colour
# nothing else on the screen is.
def test_gnosis_wears_the_icons_of_the_theme_named(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home = "/tmp/gnosis-icons"
    theme = f"{home}/.local/share/icons/probe"
    folder, text, place = (200, 0, 100), (0, 120, 200), (120, 200, 0)
    files = {
        f"{theme}/index.theme": "[Icon Theme]\nName=probe\nDirectories=places/16,mimetypes/16\n\n"
                                "[places/16]\nSize=16\nContext=Places\nType=Fixed\n\n"
                                "[mimetypes/16]\nSize=16\nContext=MimeTypes\nType=Fixed\n",
        f"{home}/.local/share/mime/globs2": "50:text/plain:*.txt\n",
        f"{home}/.config/demiurge/config.toml": '[appearance]\nicon_theme = "probe"\n[bar]\nbg = "#00ffff"\n',
    }
    for name, (r, gr, b) in [("places/16/folder", folder), ("mimetypes/16/text-plain", text), ("places/16/user-home", place)]:
        files[f"{theme}/{name}.svg"] = (f'<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">'
                                        f'<rect width="64" height="64" fill="rgb({r},{gr},{b})"/></svg>')
    written = " && ".join(f"mkdir -p {os.path.dirname(path)} && echo {base64.b64encode(data.encode()).decode()} | base64 -d > {path}"
                          for path, data in files.items())
    s.sh(f"rm -rf {home} && mkdir -p {home}/box && echo one > {home}/a.txt && {written}")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" XDG_DATA_HOME={home}/.local/share setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"

    # How many pixels of each colour lie in the places, left of the list,
    # and in the list's first rows.
    def counted() -> dict[str, int]:
        shot = g.qmp.screendump(SHOT)
        found = {"folder": 0, "text": 0, "place": 0}
        for y in range(BAR_HEIGHT + 60, BAR_HEIGHT + 200):
            for x in range(0, 300):
                p = pixel(shot, x, y)
                for key, colour in (("folder", folder), ("text", text), ("place", place)):
                    found[key] += p == colour and (x >= 190) == (key != "place")
        return found

    # Each icon is a square 16 across: 256 pixels of its colour.
    if not wait_for(lambda: all(200 <= n <= 300 for n in counted().values()), 5):
        return (f"the theme's icons are not drawn, one each: {counted()} pixels of the folder's, the text file's and Home's"
                f"\n{s.sh('cat /tmp/gnosis.log').stdout}")
    return None


# What is dragged out of GNOSIS goes under the pointer as a
# picture of it: A plate of the accent, on a surface the drag is begun
# with, which the compositor draws beside the pointer wherever that goes
# and takes off the screen when the drag is over.
def test_a_drag_out_of_gnosis_carries_its_picture(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home = "/tmp/gnosis-carried"
    s.sh(f"rm -rf {home} && mkdir -p {home}/.config/demiurge && echo one > {home}/a.txt"
         f" && printf '[appearance]\\naccent = \"#ff00ff\"\\n[bar]\\nbg = \"#00ffff\"\\n' > {home}/.config/demiurge/config.toml")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" XDG_DATA_HOME={home}/.local/share setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731

    # How much of the accent is where the picture lies when the pointer is
    # at a point: A box from 10 right of it and 16 below, 40 by 20.
    def carried(x: int, y: int) -> int:
        shot = g.qmp.screendump(SHOT)
        accent = lambda p: p[0] > 200 and p[1] < 70 and p[2] > 200  # noqa: E731
        return sum(accent(pixel(shot, px, py)) for px in range(x + 10, x + 50) for py in range(y + 16, y + 36))

    # Two points of the list's ground, far under its one row and apart.
    first, second = (w // 2, h // 2 + 60), (w // 2 + 200, h // 2 + 140)
    if carried(*first) or carried(*second):
        return "the list's ground is not clear where the picture is looked for"

    # The one file, held by its name: Its row is selected by the press and
    # drawn so before the pointer moves.
    x, y = 215, BAR_HEIGHT + 87
    g.qmp.place(x, y, w, h)
    time.sleep(0.2)
    g.qmp.button("left", True)
    time.sleep(0.4)
    for step in range(1, 9):
        g.qmp.place(x + (first[0] - x) * step // 8, y + (first[1] - y) * step // 8, w, h)
        time.sleep(0.08)
    if not wait_for(lambda: carried(*first) >= 300, 5):
        got = carried(*first)
        g.qmp.button("left", False)
        return f"no picture of what is dragged beside the pointer: {got} of 800 pixels are the accent\n{said()}\n{s.log()}"

    # It goes where the pointer goes.
    g.qmp.place(*second, w, h)
    if not wait_for(lambda: carried(*second) >= 300 and carried(*first) == 0, 5):
        got = carried(*first), carried(*second)
        g.qmp.button("left", False)
        return f"the picture did not follow the pointer: {got[0]} pixels where it was and {got[1]} where the pointer is"

    # Let go over the folder the file is in, nothing is moved, and the
    # picture is gone.
    g.qmp.button("left", False)
    if not wait_for(lambda: carried(*second) == 0, 5):
        return f"the picture stayed after the drag was over: {carried(*second)} pixels of it\n{s.log()}"
    if s.sh(f"cat {home}/a.txt").stdout.strip() != "one":
        return f"the file dragged did not stay where it was: {s.sh(f'ls -A {home}').stdout.split()}"
    return None


# An image in GNOSIS wears its thumbnail where its row's icon would
# be: Made into the freedesktop cache the session's applications share,
# and drawn into the icon's square as the text file's icon beside it is.
def test_gnosis_draws_an_images_thumbnail_in_its_icons_place(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home = "/tmp/gnosis-thumbs"
    theme = f"{home}/.local/share/icons/probe"
    photo, text = (200, 60, 160), (0, 120, 200)
    files = {path: data.encode() for path, data in {
        f"{theme}/index.theme": "[Icon Theme]\nName=probe\nDirectories=mimetypes/16\n\n"
                                "[mimetypes/16]\nSize=16\nContext=MimeTypes\nType=Fixed\n",
        f"{theme}/mimetypes/16/text-plain.svg": ('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">'
                                                 f'<rect width="64" height="64" fill="rgb({text[0]},{text[1]},{text[2]})"/></svg>'),
        f"{home}/.local/share/mime/globs2": "50:text/plain:*.txt\n",
        f"{home}/.config/demiurge/config.toml": '[appearance]\nicon_theme = "probe"\n[bar]\nbg = "#00ffff"\n',
    }.items()}
    files[f"{home}/photo.png"] = png_of(64, 64, photo)
    written = " && ".join(f"mkdir -p {os.path.dirname(path)} && echo {base64.b64encode(data).decode()} | base64 -d > {path}"
                          for path, data in files.items())
    s.sh(f"rm -rf {home} && mkdir -p {home} && echo one > {home}/notes.txt && {written}")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" XDG_DATA_HOME={home}/.local/share setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"

    # How many pixels of the photo's colour and of the text file's icon lie
    # in the list's first rows.
    def counted() -> tuple[int, int]:
        shot = g.qmp.screendump(SHOT)
        seen = [pixel(shot, x, y) for y in range(BAR_HEIGHT + 60, BAR_HEIGHT + 200) for x in range(190, 300)]
        return seen.count(photo), seen.count(text)

    # The thumbnail fills the icon's square, 16 across: 256 pixels, as the
    # text file's icon has.
    if not wait_for(lambda: all(200 <= n <= 300 for n in counted()), 10):
        return (f"the photo's thumbnail is not drawn where its icon would be: {counted()} pixels of it and of the"
                f" text file's icon\n{s.sh('cat /tmp/gnosis.log').stdout}")
    made = s.sh(f"ls {home}/.cache/thumbnails/normal").stdout.split()
    if len(made) != 1:
        return f"the photo's thumbnail is not in the freedesktop cache, alone: {made}"
    return None


# GNOSIS reads no file's size or date off the disk for a list that
# shows neither, and reads them once a config saved shows one: The bytes of
# what is selected are then told in the status bar under the list.
def test_gnosis_reads_sizes_only_for_a_list_that_shows_them(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home = "/tmp/gnosis-details"
    config = f"{home}/.config/demiurge/config.toml"
    s.sh(f"rm -rf {home} && mkdir -p {home}/.config/demiurge && head -c 2048 /dev/zero > {home}/one.txt"
         f" && printf '[bar]\\nbg = \"#00ffff\"\\n[gnosis]\\nplaces = false\\ncolumns = [\"type\"]\\n' > {config}")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" XDG_DATA_HOME={home}/.local/share setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731

    # The ink of the status bar's left half, where it counts what is listed
    # and selected: Under the last of the list's ground, against its own.
    def told() -> int:
        shot = g.qmp.screendump(SHOT)
        down = [y for y in range(h) if pixel(shot, w // 2, y) == CYAN]
        if not down:
            return 0
        ground = pixel(shot, w // 2 + 40, down[-1] + 14)
        return sum(pixel(shot, x, y) != ground for y in range(down[-1] + 3, down[-1] + 25) for x in range(w // 2))

    # one.txt selected, in a list of names and types: One item selected,
    # and no bytes.
    time.sleep(0.5)
    g.qmp.keys("home")
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), 300, BAR_HEIGHT + 87) == ACCENT, 5):
        return f"the row was not selected:\n{said()}"
    time.sleep(0.5)
    plain = told()

    # Saved with a column of sizes, the folder is read for them: The bytes
    # of what is selected are told beside it.
    s.sh(f"printf '[bar]\\nbg = \"#00ffff\"\\n[gnosis]\\nplaces = false\\ncolumns = [\"size\", \"type\"]\\n' > {config}")
    if not wait_for(lambda: told() > plain + 40, 5):
        return f"the bytes of what is selected were not told once a column showed sizes: {told()} beside {plain}\n{said()}"
    return None


# GNOSIS's menus, each on a popup surface of its own that the
# compositor places beside the window, drawn as the bar's are: A row's
# hangs from where the right button pressed it, and a press on its first
# row opens the row; the list's, chosen from by its keys, makes a folder;
# Shift+F10 hangs the menu of the row selected from under that row, and
# Escape closes it; and a press on the window beside a menu closes the
# menu and does nothing else.
def test_gnosis_hangs_its_menus_on_surfaces_of_their_own(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    home, opened = "/tmp/gnosis-menus", "/tmp/gnosis-menus-opened"
    s.sh(f"rm -rf {home} {opened} && mkdir -p {home}/.config/demiurge {opened}"
         f" && echo one > {home}/a.txt && echo two > {home}/b.txt"
         f" && printf '[bar]\\nbg = \"#00ffff\"\\n[gnosis]\\nopener = \"ln -s -t {opened}\"\\n'"
         f" > {home}/.config/demiurge/config.toml")
    mapped = lambda: s.sh("grep -c 'toplevel mapped' /tmp/demiurge.log").stdout.strip()  # noqa: E731
    before = mapped()
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 HOME={home} XDG_CONFIG_HOME={home}/.config XDG_CACHE_HOME={home}/.cache"
         f" XDG_DATA_HOME={home}/.local/share setsid -f gnosis {home} > /tmp/gnosis.log 2>&1 < /dev/null")
    if not wait_for(lambda: mapped() != before, 10):
        return f"GNOSIS never mapped:\n{s.sh('cat /tmp/gnosis.log').stdout}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if not wait_for(lambda: pixel(g.qmp.screendump(SHOT), w * 2 // 3, h * 2 // 3) == CYAN, 5):
        return f"GNOSIS's window does not show:\n{s.sh('cat /tmp/gnosis.log').stdout}"
    said = lambda: s.sh("cat /tmp/gnosis.log").stdout  # noqa: E731

    # A menu's panel is the bar's ground lifted a shade toward white, and
    # holds nothing else above its first row: Looked for 3 below the top
    # of a panel whose corner is at (x, y), clear of the corner's rounding.
    def panel_at(x: int, y: int) -> bool:
        p = pixel(g.qmp.screendump(SHOT), x + 40, y + 3)
        return abs(p[0] - 15) <= 3 and p[1] > 250 and p[2] > 250

    def hung(x: int, y: int) -> bool:
        return wait_for(lambda: panel_at(x, y), 5)

    def gone(x: int, y: int) -> bool:
        return wait_for(lambda: not panel_at(x, y), 5)

    def press(*keys: str) -> None:
        for key in keys:
            g.qmp.keys(key)
            time.sleep(0.15)

    # The listing is a.txt and b.txt, the first row's middle 87 below the
    # bar and each next 27 under it. The right button on the first hangs
    # its menu from just under the pointer, and a press on the menu's first
    # row opens the row.
    x, y = 300, BAR_HEIGHT + 87
    g.qmp.place(x, y, w, h)
    time.sleep(0.2)
    g.qmp.click("right")
    if not hung(x, y + 1):
        return f"the right button hung no menu from the pointer:\n{said()}\n{s.log()}"
    g.qmp.place(x + 40, y + 12, w, h)
    time.sleep(0.2)
    g.qmp.click()
    if not wait_for(lambda: s.sh(f"test -L {opened}/a.txt").returncode == 0, 5):
        return f"a press on the menu's first row did not open the row it hung from:\n{said()}"
    if not gone(x, y + 1):
        return "the menu stayed after a row of it was picked"

    # Below the rows the list's own menu hangs. Up chooses its last row,
    # New Folder, and Return picks it: The folder is made, and its name
    # typed over, which Escape leaves as it is.
    x, y = 400, BAR_HEIGHT + 220
    g.qmp.place(x, y, w, h)
    time.sleep(0.2)
    g.qmp.click("right")
    if not hung(x, y + 1):
        return f"the right button below the rows hung no menu:\n{said()}"
    press("up", "ret")
    if not wait_for(lambda: s.sh(f"test -d '{home}/New folder'").returncode == 0, 5):
        return f"Up and Return on the list's menu made no folder: {s.sh(f'ls -A {home}').stdout.split()}\n{said()}"
    if not gone(x, y + 1):
        return "the list's menu stayed after a row of it was picked by its keys"
    press("esc")

    # The new folder is the first row. Selected, Shift+F10 hangs its menu
    # from under the row, where its name begins after the places; Escape
    # closes it.
    press("home")
    time.sleep(0.3)
    g.qmp.keys("shift", "f10")
    if not hung(206, BAR_HEIGHT + 100):
        return f"Shift+F10 hung no menu under the row selected:\n{said()}"
    press("esc")
    if not gone(206, BAR_HEIGHT + 100):
        return "Escape did not close the menu"

    # The right button on b.txt, the third row, selects it and hangs its
    # menu. A press on the window beside the menu closes it and does
    # nothing else: Below the rows it would let the selection go.
    x, y = 300, BAR_HEIGHT + 87 + 27 * 2
    g.qmp.place(x, y, w, h)
    time.sleep(0.2)
    g.qmp.click("right")
    if not hung(x, y + 1):
        return f"the right button on the third row hung no menu:\n{said()}"
    g.qmp.place(w - 100, h - 100, w, h)
    time.sleep(0.2)
    g.qmp.click()
    if not gone(x, y + 1):
        return "a press on the window beside the menu did not close it"
    time.sleep(0.5)
    shot = g.qmp.screendump(SHOT)
    if not any(pixel(shot, px, y) == ACCENT for px in range(199, 204)):
        return f"the press that closed the menu did more: b.txt is selected no longer\n{said()}"
    return None


def test_a_wayland_client_pastes_what_another_copied(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    wayland = f"{ENV} WAYLAND_DISPLAY=wayland-1"
    s.sh(f"printf copied | {wayland} setsid -f wl-copy > /dev/null 2>&1")
    paste = lambda: s.sh(f"{wayland} timeout 5 wl-paste -n").stdout  # noqa: E731
    if not wait_for(lambda: paste() == "copied", 10):
        return f"wl-paste got {paste()!r}, not what wl-copy copied\n{s.log()}"
    return None


def test_the_clipboard_crosses_between_x11_and_wayland(g: Guest, s: Session) -> str | None:
    if not s.start(xwayland=True):
        return "demiurge or its XWayland never came up:\n" + s.log()
    x11 = "/tmp/x11.log"
    s.x11_client("0000ff", x11)
    if not wait_for(lambda: "focus in" in s.probe_log(x11), 10):
        return f"the X11 window never got the keyboard:\n{s.probe_log(x11)}\n{s.log()}"
    display = s.x11_display()
    wayland = f"{SESSION} WAYLAND_DISPLAY=wayland-1"
    paste_wayland = lambda: s.sh(f"{wayland} timeout 5 wl-paste -n").stdout  # noqa: E731
    paste_x11 = lambda: s.sh(f"DISPLAY={display} timeout 5 xclip -o -selection clipboard").stdout  # noqa: E731
    # Copied in X11 while its window has the keyboard, pasted in Wayland.
    s.sh(f"printf from-x11 | DISPLAY={display} setsid -f xclip -selection clipboard > /dev/null 2>&1")
    if not wait_for(lambda: paste_wayland() == "from-x11", 10):
        return f"a Wayland client pasted {paste_wayland()!r}, not what X11 copied\n{s.log()}"
    # Copied in Wayland, pasted in X11 once its window has the keyboard back.
    s.sh(f"printf from-wayland | {wayland} setsid -f wl-copy > /dev/null 2>&1")
    if not wait_for(lambda: paste_x11() == "from-wayland", 10):
        return f"an X11 client pasted {paste_x11()!r}, not what Wayland copied\n{s.probe_log(x11)}\n{s.log()}"
    return None


def test_what_is_selected_is_pasted_by_the_next_window_and_across_x11(g: Guest, s: Session) -> str | None:
    """The PRIMARY selection, which the middle button pastes: What a
    Wayland window selects is offered to the next window to take the
    keyboard, and read by an X11 client once its window has it; and what an
    X11 client selects is offered to a Wayland window."""
    if not s.start(xwayland=True):
        return "demiurge or its XWayland never came up:\n" + s.log()
    a, b, c, x11 = "/tmp/a.log", "/tmp/b.log", "/tmp/c.log", "/tmp/x11.log"
    s.client("from-wayland", log=a, kind="select")
    if not wait_for(lambda: "primary offered" in s.probe_log(a), 10):
        return f"the window never offered what it selected:\n{s.probe_log(a)}\n{s.log()}"
    s.client("00ff00", log=b, kind="selected")
    if not wait_for(lambda: "primary holds from-wayland" in s.probe_log(b), 10):
        return f"the next window was not offered what the first selected:\n{s.probe_log(b)}\n{s.log()}"

    # An X11 window with the keyboard: Its client reads the selection, then
    # makes one of its own.
    s.x11_client("0000ff", x11)
    if not wait_for(lambda: "focus in" in s.probe_log(x11), 10):
        return f"the X11 window never got the keyboard:\n{s.probe_log(x11)}\n{s.log()}"
    display = s.x11_display()
    paste_x11 = lambda: s.sh(f"DISPLAY={display} timeout 5 xclip -o -selection primary").stdout  # noqa: E731
    if not wait_for(lambda: paste_x11() == "from-wayland", 10):
        return f"an X11 client pasted {paste_x11()!r}, not what a Wayland window selected\n{s.probe_log(a)}\n{s.log()}"
    s.sh(f"printf from-x11 | DISPLAY={display} setsid -f xclip -selection primary > /dev/null 2>&1")
    time.sleep(1)
    s.client("ff00ff", log=c, kind="selected")
    if not wait_for(lambda: "primary holds from-x11" in s.probe_log(c), 10):
        return f"a Wayland window was not offered what X11 selected:\n{s.probe_log(c)}\n{s.log()}"
    # The clipboard is another selection, and holds none of this.
    wayland = f"{SESSION} WAYLAND_DISPLAY=wayland-1"
    copied = s.sh(f"{wayland} timeout 5 wl-paste -n").stdout
    if copied in ("from-wayland", "from-x11"):
        return f"what was selected went to the clipboard too: {copied!r}"
    # What wl-clipboard makes of the selection, which data-control does not
    # carry: Said, and not judged.
    s.sh(f"printf by-tool | {wayland} timeout 5 setsid -f wl-copy --primary > /dev/null 2>&1")
    time.sleep(1)
    tool = s.sh(f"{wayland} timeout 5 wl-paste --primary -n 2>&1")
    log("INFO", f"  wl-paste --primary after wl-copy --primary by-tool: {tool.stdout!r} (exit {tool.returncode})")
    return None


def test_a_monitor_resized_unplugged_and_plugged_back_is_followed(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"never drawn: {drawn(g)}"
    size = lambda: g.qmp.screendump(SHOT)[:2]  # noqa: E731
    # The monitor swapped for a smaller one: Lit again at the mode it now
    # prefers, the bar and the window laid out across it.
    g.vnc.head(1024, 768)
    if not wait_for(lambda: "output mode 1024 768" in s.probe_log(), 10):
        return f"the client never saw the monitor at 1024x768:\n{s.probe_log()}\n{s.log()}"
    if not wait_for(lambda: size() == (1024, 768) and drawn(g) is None, 10):
        return f"the head is not lit and drawn at 1024x768: {size()} {drawn(g)}\n{s.log()}"
    # Unplugged: Its output goes away, the one before it having gone with
    # the swap.
    g.vnc.head(0, 0)
    if not wait_for(lambda: s.probe_log().count("output removed") == 2, 10):
        return f"the unplugged monitor's output stayed:\n{s.probe_log()}\n{s.log()}"
    # Plugged back in: Lit and drawn again.
    g.vnc.head(1280, 800)
    if not wait_for(lambda: s.probe_log().count("output mode 1280 800") == 2, 10):
        return f"the client never saw the monitor plugged back in:\n{s.probe_log()}\n{s.log()}"
    if not wait_for(lambda: size() == (1280, 800) and drawn(g) is None, 10):
        return f"the monitor plugged back in is not lit and drawn: {size()} {drawn(g)}\n{s.log()}"
    return None


# A monitor its [[display]] entry pins to a mode keeps the mode when the
# modes it offers change, as when it is swapped for one preferring another:
# Never dropped and lit again, its window drawn throughout. The second
# monitor, with no entry, follows its own change to the mode it then
# prefers, which says the changes were seen.
def test_a_pinned_mode_holds_through_a_change_of_the_mode_list(g: Guest, s: Session) -> str | None:
    # Both heads as they were however the test ends, for the tests after it.
    try:
        return pinned_mode_holds(g, s)
    finally:
        g.vnc1.head(0, 0)
        g.vnc.head(1280, 800)


def pinned_mode_holds(g: Guest, s: Session) -> str | None:
    if not s.start(config=CONFIG + '\n[[display]]\nmatch = "virtual-1"\nmode = "1024x768"\n'):
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    size = lambda: g.qmp.screendump(SHOT)[:2]  # noqa: E731
    if size() != (1024, 768):
        return f"the pinned head runs at {size()}, not 1024x768:\n{s.log()}"

    def said(output: str, what: str) -> int:
        lines = re.sub(r"\x1b\[[0-9;]*m", "", s.sh("cat /tmp/demiurge.log").stdout).splitlines()
        return len([line for line in lines if what in line and f"output={output}" in line])

    g.vnc1.head(1024, 768)
    if not wait_for(lambda: said("Virtual-2", "monitor lit") == 1, 10):
        return f"the second monitor was never lit:\n{s.log()}"
    g.vnc.head(1152, 864)
    time.sleep(2)
    g.vnc1.head(800, 600)
    if not wait_for(lambda: said("Virtual-2", "monitor dropped") == 1 and said("Virtual-2", "monitor lit") == 2, 10):
        return f"the second monitor did not follow its change to 800x600:\n{s.log()}"
    if said("Virtual-1", "monitor dropped") or said("Virtual-1", "monitor lit") != 1:
        return f"the pinned monitor was dropped and lit again:\n{s.log()}"
    if size() != (1024, 768) or drawn(g) is not None:
        return f"the pinned head is at {size()}, its window {drawn(g)}:\n{s.log()}"
    return None


def window_origin(shot: tuple[int, int, bytes], color: tuple[int, int, int]) -> tuple[int, int] | None:
    """The top-left corner of the window of `color` under (w/3, 2h/3),
    clear of the cursor at the center, if one is there."""
    w, h, _ = shot
    x, y = w // 3, h * 2 // 3
    if pixel(shot, x, y) != color:
        return None
    top, left = y, x
    while top > 0 and pixel(shot, x, top - 1) == color:
        top -= 1
    while left > 0 and pixel(shot, left - 1, y) == color:
        left -= 1
    return left, top


def test_each_monitor_supersamples_as_its_display_entry_asks(g: Guest, s: Session) -> str | None:
    # The second head is unplugged however the test ends: Left lit, it would
    # take the windows of every test after this one.
    try:
        return each_monitor_supersamples(g, s)
    finally:
        g.vnc1.head(0, 0)


def each_monitor_supersamples(g: Guest, s: Session) -> str | None:
    """With a [[display]] entry a head, each monitor has a pass of its own:
    The first renders at twice its size and takes one rendered pixel for
    each of its own, the second, plugged in later, at one and a half times
    its size through Lanczos-3. A window is told its monitor's scale, three
    tiled windows fill the first monitor as they do with no pass, X11
    applications read from XSETTINGS the DPI of the first monitor whose
    entry names one, and a config saved without the first monitor's entry
    tells its windows to render at 1."""
    first = '\n[[display]]\nmatch = "Virtual-1"\ndsr_multiplier = 2.0\nfilter = "nearest"\ndpi = 138\n'
    second = '\n[[display]]\nmatch = "Virtual-2"\ndsr_multiplier = 1.5\n'
    if not s.start(xwayland=True, config=CONFIG + first + second):
        return "demiurge never opened its socket:\n" + s.log()

    def demiurge_log() -> str:
        return re.sub(r"\x1b\[[0-9;]*m", "", s.sh("cat /tmp/demiurge.log").stdout)

    def told(log: str) -> list[str]:
        return [line for line in s.probe_log(log).splitlines() if "scale" in line]

    def dpi() -> str:
        return s.sh(f"DISPLAY={s.x11_display()} x11-probe dpi").stdout.strip()

    s.client("00ff00", log="/tmp/a.log")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"
    if not wait_for(lambda: {"buffer scale 2", "scale 240/120"} <= set(told("/tmp/a.log")), 5):
        return f"a window on a monitor rendered at twice its size was told {told('/tmp/a.log')}\n{s.log()}"
    w, h, _ = g.qmp.screendump(SHOT)
    if f"allocated offscreen {2 * w}x{2 * h} (multiplier 2)" not in demiurge_log():
        return f"the first monitor's pass was never made at {2 * w}x{2 * h}:\n{demiurge_log()[-2000:]}"

    # Three tiles: One the left half, two sharing the right. The pass shows
    # the whole of what it rendered, each tile where it lies.
    s.client("ff00ff", log="/tmp/c.log")
    s.client("ffff00", log="/tmp/d.log")
    colors = {(0, 255, 0), (255, 0, 255), (255, 255, 0)}
    below = h - BAR_HEIGHT
    tiles = [(w // 4, BAR_HEIGHT + below // 4), (w * 3 // 4, BAR_HEIGHT + below // 4), (w * 3 // 4, BAR_HEIGHT + below * 3 // 4),
             (w // 4, h - 2), (w - 2, h - 2), (w - 2, BAR_HEIGHT + 2), (2, BAR_HEIGHT + 2)]

    def shown() -> list[tuple[int, int, int]]:
        shot = g.qmp.screendump(SHOT)
        return [pixel(shot, *p) for p in tiles]

    def tiled() -> bool:
        left, top, bottom, low_left, low_right, high_right, high_left = shown()
        return {left, top, bottom} == colors and (low_left, high_left, low_right, high_right) == (left, left, bottom, top)

    if not wait_for(tiled, 10):
        return f"three tiles under the pass show {shown()} at {tiles}\n{s.log()}"
    if pixel(g.qmp.screendump(SHOT), w // 2, 2) != BAR:
        return "the bar is not drawn over a monitor with a pass"
    if dpi() != "xft dpi 138":
        return f"an X11 application reads {dpi()!r} for the first monitor's DPI of 138\n{s.log()}"

    # The second monitor, with an entry of its own.
    g.vnc1.head(1024, 768)
    if not wait_for(lambda: len([line for line in demiurge_log().splitlines() if "monitor lit" in line]) == 2, 10):
        return f"the second monitor was never lit:\n{s.log()}"
    # Onto it from the first monitor's right edge. The tablet says nothing
    # of a place it is already at, so it is sent to another one first.
    g.qmp.point(0.9, 0.4)
    time.sleep(0.3)
    g.qmp.point(0.99, 0.5)
    time.sleep(0.3)
    g.qmp.move(300, 0)
    time.sleep(0.3)
    s.client("0000ff", log="/tmp/b.log")
    want = {(512, 2): BAR, (1024 // 3, 768 * 2 // 3): BLUE, (1022, 766): BLUE}
    if not wait_for(lambda: all(pixel(g.qmp.screendump(SHOT, head=1), *p) == c for p, c in want.items()), 10):
        shot = g.qmp.screendump(SHOT, head=1)
        return f"the second monitor shows {[pixel(shot, *p) for p in want]} where it wants {list(want.values())}\n{s.log()}"
    if not wait_for(lambda: {"buffer scale 2", "scale 180/120"} <= set(told("/tmp/b.log")), 5):
        return f"a window on a monitor rendered at one and a half times its size was told {told('/tmp/b.log')}\n{s.log()}"
    if "allocated offscreen 1536x1152 (multiplier 1.5)" not in demiurge_log():
        return f"the second monitor's pass was never made at 1536x1152:\n{demiurge_log()[-2000:]}"
    if "scale 180/120" in told("/tmp/a.log") or not tiled():
        return f"the first monitor's windows took the second's pass: {told('/tmp/a.log')} {shown()}"

    # Saved without the first monitor's entry: Its windows render at 1, the
    # second's as they did, and the DPI is the second's once it names one.
    config = "~/.config/demiurge/config.toml"
    s.sh(f"cat > {config} << 'EOF'\n{CONFIG + second}\nEOF")
    if not wait_for(lambda: told("/tmp/a.log")[-2:] == ["buffer scale 1", "scale 120/120"], 5):
        return f"a window whose monitor's pass a save took away was told {told('/tmp/a.log')}\n{s.log()}"
    if not wait_for(tiled, 5):
        return f"three tiles with their pass gone show {shown()} at {tiles}\n{s.log()}"
    if "scale 120/120" in told("/tmp/b.log"):
        return f"the second monitor's window lost its pass with the first's: {told('/tmp/b.log')}"
    if not wait_for(lambda: dpi() == "no xft dpi", 5):
        return f"an X11 application reads {dpi()!r} with no entry naming a DPI"
    s.sh(f"cat > {config} << 'EOF'\n{CONFIG + second}dpi = 110\nEOF")
    if not wait_for(lambda: dpi() == "xft dpi 110", 5):
        return f"an X11 application reads {dpi()!r} for the second monitor's DPI of 110\n{s.log()}"

    g.vnc1.head(0, 0)
    if not wait_for(lambda: "monitor dropped" in demiurge_log(), 10):
        return f"the unplugged monitor was never dropped:\n{s.log()}"
    if not wait_for(lambda: dpi() == "no xft dpi", 5):
        return f"an X11 application reads {dpi()!r} once the monitor naming a DPI is gone"
    log("INFO", f"  the first monitor's window was told {told('/tmp/a.log')}, the second's {told('/tmp/b.log')}")
    return None


def test_a_second_monitor_gets_a_tag_and_bar_of_its_own(g: Guest, s: Session) -> str | None:
    """A monitor plugged into the second head is lit to the right of the
    first, under a bar of its own; the mouse carries the pointer across
    onto it, and a window opened there tiles on it. Unplugged, it is
    dropped, and the first monitor's window is untouched."""
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00", log="/tmp/a.log")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"{drawn(g)}\n{s.log()}"

    def demiurge_log() -> str:
        return re.sub(r"\x1b\[[0-9;]*m", "", s.sh("cat /tmp/demiurge.log").stdout)

    g.vnc1.head(1024, 768)
    if not wait_for(lambda: len([l for l in demiurge_log().splitlines() if "monitor lit" in l]) == 2, 10):
        return f"the second monitor was never lit:\n{s.log()}"
    g.qmp.point(0.99, 0.5)
    time.sleep(0.3)
    g.qmp.move(300, 0)
    time.sleep(0.3)
    s.client("0000ff", log="/tmp/b.log")
    want = {(512, 2): BAR, (1024 // 3, 768 * 2 // 3): BLUE}
    if not wait_for(lambda: all(pixel(g.qmp.screendump(SHOT, head=1), *p) == c for p, c in want.items()), 10):
        shot = g.qmp.screendump(SHOT, head=1)
        return f"the second monitor shows {[pixel(shot, *p) for p in want]} where it wants {list(want.values())}\n{s.log()}"
    if drawn(g) is not None:
        return f"the first monitor lost its window: {drawn(g)}"
    g.vnc1.head(0, 0)
    if not wait_for(lambda: "monitor dropped" in demiurge_log(), 10):
        return f"the unplugged monitor was never dropped:\n{s.log()}"
    if not wait_for(lambda: drawn(g) is None, 5):
        return f"the first monitor lost its window when the second went: {drawn(g)}"
    return None


def test_quarks_runtime_draws_and_takes_the_keyboard_and_pointer(g: Guest, s: Session) -> str | None:
    try:
        runtime, exe = build_quark()
    except subprocess.CalledProcessError as e:
        return f"quark's runtime or its windowing probe did not build: {e}"
    g.push(runtime, "/tmp/quark-wayland")
    g.push(exe, "/tmp/win_surface.exe")
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    out = "/tmp/quark.log"
    s.sh(f"{ENV} WAYLAND_DISPLAY=wayland-1 STEAM_COMPAT_DATA_PATH=/tmp/quark-compat"
         f" setsid -f /tmp/quark-wayland /tmp/win_surface.exe > {out} 2>&1 < /dev/null")
    # Drawn: The window's frame, black, tiled under the bar.
    if not wait_for(lambda: window_origin(g.qmp.screendump(SHOT), BLACK) is not None, 20):
        return f"the window never reached the screen:\n{s.probe_log(out)}\n{s.log()}"
    shot = g.qmp.screendump(SHOT)
    w, h, _ = shot
    ox, oy = window_origin(shot, BLACK)
    # Phase a: Every kind of input until the probe has it all; the click
    # lands on window pixel (100, 50), which the probe checks.
    deadline = time.monotonic() + 20
    while "phase b" not in s.probe_log(out):
        if time.monotonic() > deadline:
            return f"the window never took the keyboard and pointer:\n{s.probe_log(out)}\n{s.log()}"
        g.qmp.keys("a")
        g.qmp.place(ox + 100, oy + 50, w, h)
        g.qmp.click()
        time.sleep(0.5)
    # Phase b: Keys that must wake a thread asleep in GetMessage.
    deadline = time.monotonic() + 20
    while "phase c" not in s.probe_log(out):
        if time.monotonic() > deadline:
            return f"keys never woke the window's GetMessage:\n{s.probe_log(out)}"
        g.qmp.keys("b")
        time.sleep(0.3)
    # Phase c, once: Shift+A, C held past the repeat delay, a right click
    # on window pixel (200, 120) and one wheel notch down.
    g.qmp.keys("shift", "a")
    g.qmp.keys("c", hold_ms=600)
    g.qmp.place(ox + 200, oy + 120, w, h)
    g.qmp.click("right")
    g.qmp.click("wheel-down")
    if not wait_for(lambda: s.sh("pgrep -x quark-wayland").returncode != 0, 30):
        return f"the probe never finished:\n{s.probe_log(out)}"
    text = s.probe_log(out)
    # The probe's checks, logged as quark logs: `[INFO]` passed, `[ERROR]`
    # failed (quark's tests/research/wayland/probe.h).
    checks = [l for l in text.splitlines() if "] [INFO]" in l or "] [ERROR]" in l]
    failed = [l for l in checks if "] [ERROR]" in l and not any(k in l for k in QUARK_HARNESS_ONLY)]
    if not checks or failed:
        return f"the windowing probe failed under demiurge:\n" + "\n".join(failed or [text])
    harness = [l for l in checks if "] [ERROR]" in l]
    log("INFO", f"  windowing probe: {len(checks) - len(harness)} checks ok; {len(harness)} name quark's own"
                " headless compositor:")
    for line in harness:
        log("INFO", f"    {line}")
    return None


def test_a_vt_switch_leaves_and_comes_back_drawn(g: Guest, s: Session) -> str | None:
    if not s.start():
        return "demiurge never opened its socket:\n" + s.log()
    s.client("00ff00")
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"never drawn before the switch: {drawn(g)}"
    home = s.active_vt()
    away = "tty3" if home != "tty3" else "tty4"
    log("INFO", f"  session on {home}; switching to {away}")
    g.qmp.keys("ctrl", "alt", f"f{away[3:]}")
    if not wait_for(lambda: s.active_vt() == away, 10):
        return f"Ctrl+Alt+F{away[3:]} left the VT at {s.active_vt()}\n{s.log()}"
    if drawn(g) is None:
        return f"{away} still shows the session"
    g.qmp.keys("ctrl", "alt", f"f{home[3:]}")
    if not wait_for(lambda: s.active_vt() == home, 10):
        return f"Ctrl+Alt+F{home[3:]} left the VT at {s.active_vt()}"
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"back on {home} but not drawn: {drawn(g)}\n{s.log()}"
    return None


# The session's target as its installer installs it, and a service standing
# in for ABRAXAS, wanted by graphical-session.target as ABRAXAS is.
SESSION_TARGET = REPO / "contrib" / "systemd" / "demiurge.target"
STAND_IN = """[Unit]
PartOf=graphical-session.target
After=graphical-session.target

[Service]
ExecStart=/usr/bin/sleep infinity

[Install]
WantedBy=graphical-session.target
"""


def test_the_session_starts_its_services_on_its_display_and_stops_them_with_it(g: Guest, s: Session) -> str | None:
    s.stop()
    units = "~/.config/systemd/user"
    g.push(SESSION_TARGET, "/tmp/demiurge.target")
    # Lingering keeps the user manager, and the runtime directory the
    # compositor's socket is in, past each ssh command's login.
    s.sh(f"sudo -n loginctl enable-linger $USER && mkdir -p {units} ~/.config/demiurge"
         f" && mv /tmp/demiurge.target {units}/"
         f" && cat > {units}/stand-in.service << 'EOF'\n{STAND_IN}EOF\n"
         f"cat > ~/.config/demiurge/config.toml << 'EOF'\n{CONFIG}\nEOF\n"
         "systemctl --user daemon-reload && systemctl --user enable stand-in.service")

    def environment() -> dict[str, str]:
        out = s.sh("systemctl --user show-environment").stdout
        return dict(line.split("=", 1) for line in out.splitlines() if "=" in line)

    def active(unit: str) -> bool:
        return s.sh(f"systemctl --user is-active --quiet {unit}").returncode == 0

    try:
        # The ssh login's own runtime directory, the user manager's.
        s.sh("LIBSEAT_BACKEND=seatd DEMIURGE_NO_XWAYLAND=1 setsid -f demiurge > /tmp/demiurge.log 2>&1 < /dev/null")
        if not wait_for(lambda: "WAYLAND_DISPLAY" in environment(), 20):
            return "the session never handed the user manager its display:\n" + s.log()
        display = environment()["WAYLAND_DISPLAY"]
        if s.sh(f'test -S "$XDG_RUNTIME_DIR/{display}"').returncode != 0:
            return f"the user manager was handed {display}, which is not the compositor's socket"
        if not wait_for(lambda: active("stand-in.service"), 10):
            return ("graphical-session.target never started the service it wants:\n"
                    + s.sh("systemctl --user status demiurge.target graphical-session.target"
                           " stand-in.service").stdout)
        pid = s.sh("systemctl --user show -p MainPID --value stand-in.service").stdout.strip()
        started = s.sh(f"cat /proc/{pid}/environ").stdout.split("\0")
        if f"WAYLAND_DISPLAY={display}" not in started:
            return f"the service started without the session's display: {[e for e in started if 'DISPLAY' in e]}"
        s.sh("pkill -TERM -x demiurge")
        if not wait_for(lambda: not s.running(), 10):
            return "SIGTERM did not end the session:\n" + s.log()
        if not wait_for(lambda: not active("stand-in.service"), 10):
            return "the service outlived the session"
        if active("graphical-session.target"):
            return "graphical-session.target outlived the session"
        if "WAYLAND_DISPLAY" in environment():
            return f"the session left its display in the user manager: {environment()['WAYLAND_DISPLAY']}"
        return None
    finally:
        s.sh(f"systemctl --user disable --now stand-in.service; rm -f {units}/stand-in.service"
             f" {units}/demiurge.target; systemctl --user daemon-reload;"
             " systemctl --user unset-environment WAYLAND_DISPLAY; sudo -n loginctl disable-linger $USER")


TESTS = [test_protocol_suite, test_the_bar_draws_over_a_tiled_client, test_a_gpu_buffer_reaches_the_screen,
         test_a_fullscreen_gpu_window_goes_straight_to_the_screen, test_an_hdr_window_on_an_sdr_monitor_stays_sdr,
         test_mouse_look_locks_the_pointer_and_hears_the_mouse, test_a_confined_pointer_stays_in_its_window, test_the_pointing_devices_take_the_configs_settings,
         test_the_keyboards_lock_lights_follow_its_state,
         test_a_viewport_scales_a_small_buffer_to_the_window,
         test_explicit_sync_holds_a_frame_until_its_acquire_point, test_the_pointer_enters_the_window_under_it,
         test_a_window_mapping_under_a_still_pointer_is_entered, test_a_click_focuses_the_window_under_it,
         test_a_menu_opens_in_front_and_a_click_outside_closes_it, test_the_lock_takes_the_keyboard_and_keybinds_stop,
         test_gordian_knot_locks_ticks_idles_and_unlocks, test_the_session_lock_is_the_compositors_lockers_alone,
         test_a_menu_open_as_the_lock_comes_is_given_no_key, test_an_input_method_reads_no_key_under_the_lock,
         test_gordian_knots_renderer_is_sandboxed_and_ticks_one_panel,
         test_a_monitor_plugged_in_under_the_lock_is_covered,
         test_the_lock_repeats_a_held_key_and_drops_what_is_typed_while_it_verifies,
         test_an_idle_session_is_locked_and_the_password_unlocks_it, test_an_x11_window_reads_no_key_under_the_lock,
         test_the_vt_lock_reads_its_config_as_the_user, test_gordian_knot_says_what_passwords_are_hashed_with,
         test_super_r_runs_what_is_typed_into_the_bar, test_the_bar_shows_the_title_and_a_notification_over_it,
         test_super_drag_moves_a_window_out_of_its_tile, test_the_cursor_hides_while_the_pointer_is_still,
         test_a_minimized_window_comes_back_from_the_tag_menu, test_the_tag_menu_shows_a_windows_icon,
         test_tux_leads_the_bar_and_his_menu_hangs_under_him, test_the_rows_of_tuxs_menu_do_their_work,
         test_the_screenshot_bind_writes_the_screen, test_a_display_entry_sets_the_monitors_mode,
         test_a_floating_window_wears_its_title_bar, test_a_menu_under_a_title_bar_opens_at_the_pointer,
         test_a_floating_x11_window_wears_a_title_bar, test_alt_tab_shows_the_windows_while_held,
         test_an_idle_session_blanks_powers_off_and_wakes, test_the_bar_clock_shows_every_second,
         test_closed_x11_windows_give_their_memory_back, test_an_idle_session_stays_under_its_wakeup_budget,
         test_a_window_mapped_on_a_hidden_tag_marks_it_at_once,
         test_the_wayland_cherrypie_places_a_window_with_no_xwayland,
         test_an_x11_window_tiles_and_takes_the_keyboard, test_an_x11_game_asking_fullscreen_fills_the_screen,
         test_an_x11_windows_own_resize_from_the_top_left_keeps_its_bottom_right_corner,
         test_an_x11_window_withdrawn_gives_its_tile_back_and_mapped_again_takes_one,
         test_an_x11_window_grown_to_its_monitors_size_covers_the_monitor,
         test_a_config_saved_is_applied_to_the_running_session,
         test_a_click_on_the_clock_hangs_the_calendar_under_it,
         test_a_window_is_told_the_monitor_that_shows_it, test_a_window_asking_for_attention_marks_its_tag_on_the_bar,
         test_an_x11_window_asking_to_come_forward_marks_its_tag_on_the_bar,
         test_an_x11_games_mode_change_is_emulated_on_its_surface,
         test_medusa_freezes_saves_copies_pins_and_writes_the_screen,
         test_gnosis_answers_explorers_keys_and_the_mouse,
         test_gnosis_works_on_files,
         test_gnosis_keeps_what_was_cut_and_carries_a_fields_text,
         test_gnosis_takes_its_config_as_it_is_saved,
         test_gnosis_mounts_and_unmounts_a_drive,
         test_gnosis_is_resized_from_the_margin_beside_its_edges,
         test_gnosis_drags_what_is_selected,
         test_a_drag_out_of_gnosis_carries_its_picture,
         test_gnosis_wears_the_icons_of_the_theme_named,
         test_gnosis_hangs_its_menus_on_surfaces_of_their_own,
         test_gnosis_draws_an_images_thumbnail_in_its_icons_place,
         test_gnosis_reads_sizes_only_for_a_list_that_shows_them,
         test_a_wayland_client_pastes_what_another_copied, test_the_clipboard_crosses_between_x11_and_wayland,
         test_what_is_selected_is_pasted_by_the_next_window_and_across_x11,
         test_a_monitor_resized_unplugged_and_plugged_back_is_followed,
         test_a_pinned_mode_holds_through_a_change_of_the_mode_list,
         test_a_second_monitor_gets_a_tag_and_bar_of_its_own, test_each_monitor_supersamples_as_its_display_entry_asks,
         test_quarks_runtime_draws_and_takes_the_keyboard_and_pointer,
         test_a_vt_switch_leaves_and_comes_back_drawn,
         test_the_session_starts_its_services_on_its_display_and_stops_them_with_it,
         test_gordian_knot_leaves_when_its_compositor_dies]


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("-k", metavar="NAME", help="run only tests whose name contains NAME")
    p.add_argument("--tty", type=Path, help="another demiurge build to run against")
    p.add_argument("--lock", type=Path, help="another gordian_knot build to run against")
    guest.add_montauk_arguments(p)
    a = p.parse_args()
    if not guest.PROVISIONED.exists():
        guest.die("no provisioned image; run: tests/qemu/guest.py provision")
    tty, probe, x11_probe, protocol = build()
    tty = a.tty or tty
    guest.overlay(guest.RUN, guest.PROVISIONED)
    failures = []
    # The tree, read-only at its own path: The protocol tests read their
    # crate's sources.
    with Guest(guest.RUN, gpu="virtio", qmp=True, shares=(REPO,)) as g:
        g.push(tty, "/tmp/demiurge")
        g.push(probe, "/tmp/probe")
        g.push(x11_probe, "/tmp/x11-probe")
        g.push(BUILD_DIR / "release" / "cherrypie", "/tmp/cherrypie")
        g.push(BUILD_DIR / "release" / "medusa", "/tmp/medusa")
        g.push(BUILD_DIR / "release" / "gnosis", "/tmp/gnosis")
        g.push(a.lock or BUILD_DIR / "release" / "gordian_knot", "/tmp/gordian_knot")
        g.push(BUILD_DIR / "release" / "examples" / "fake_udisks", "/tmp/fake-udisks")
        for name, binary in protocol.items():
            g.push(binary, f"/tmp/protocol-{name}")
        g.ssh("sudo install -m 0755 /tmp/demiurge /usr/local/bin/demiurge"
              " && sudo install -m 0755 /tmp/probe /usr/local/bin/probe"
              " && sudo install -m 0755 /tmp/x11-probe /usr/local/bin/x11-probe"
              " && sudo install -m 0755 /tmp/cherrypie /usr/local/bin/cherrypie"
              " && sudo install -m 0755 /tmp/medusa /usr/local/bin/medusa"
              " && sudo install -m 0755 /tmp/gnosis /usr/local/bin/gnosis"
              # The lock under its installed name, beside the compositor.
              " && sudo install -m 0755 /tmp/gordian_knot /usr/local/bin/gordian_knot"
              " && sudo install -m 0755 /tmp/fake-udisks /usr/local/bin/fake-udisks"
              f" && chmod 0755 {' '.join(f'/tmp/protocol-{name}' for name in protocol)}")
        s = Session(g)
        with guest.montauk(g, a.montauk, a.montauk_out):
            for test in TESTS:
                if a.k and a.k not in test.__name__:
                    continue
                log("INFO", f"{test.__name__}")
                try:
                    err = test(g, s)
                except Exception as e:  # a broken harness step fails the test, not the run
                    err = f"{type(e).__name__}: {e}"
                if err and SHOT.exists():
                    kept = CACHE / f"{test.__name__}.ppm"
                    SHOT.replace(kept)
                    err += f"\nlast screendump: {kept}"
                s.stop()
                if err:
                    log("ERROR", f"{test.__name__}: {err}")
                    failures.append(test.__name__)
                else:
                    log("INFO", f"{test.__name__}: ok")
    total = sum(1 for t in TESTS if not a.k or a.k in t.__name__)
    log("INFO" if not failures else "ERROR", f"{total - len(failures)}/{total} passed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
