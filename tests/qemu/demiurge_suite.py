#!/usr/bin/env python3
"""
demiurge on the QEMU guest's own screen, virtio-gpu through KMS: QMP brings
its keys, its pointer and what its heads show, and its clients are the probe
(crates/demiurge/examples/probe.rs), x11_probe beside it, two windows of
GTK's and DEMIURGE's own programs. What each test holds it to is said there.

    tests/qemu/demiurge_suite.py [-k NAME] [--montauk ARGS --montauk-out FILE]
"""

import base64
import functools
import hashlib
import json
import os
import re
import shlex
import struct
import subprocess
import sys
import time
import zlib
from collections import Counter
from collections.abc import Callable
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import guest  # noqa: E402
from guest import BINARIES, BUILD_DIR, GUEST_USER, REPO, TEST_PASSWORD, Fail, Guest, log, wait_for  # noqa: E402

RUNTIME = "/tmp/demiurge-run"
SOCKET = f"{RUNTIME}/wayland-1"
SESSION = f"XDG_RUNTIME_DIR={RUNTIME} LIBSEAT_BACKEND=seatd"
ENV = f"{SESSION} DEMIURGE_NO_XWAYLAND=1"
# A client's.
WAYLAND = f"{ENV} WAYLAND_DISPLAY=wayland-1"
# Windows of GTK's own, in the tree the guest is given.
GTK_WINDOW = shlex.quote(str(HERE / "gtk_window.py"))
GTK_SETTINGS = shlex.quote(str(HERE / "gtk_settings.py"))
CRTC = shlex.quote(str(HERE / "crtc.py"))

BAR = (255, 0, 0)
GREEN = (0, 255, 0)
BLUE = (0, 0, 255)
MAGENTA = (255, 0, 255)
CYAN = (0, 255, 255)
BLACK = (0, 0, 0)
# The tag in view lies on a rounded square of the accent, [appearance]'s
# default.
ACCENT = (0xe5, 0xa9, 0x3d)
# The bar's edge to its first cell.
TAGS_EDGE = 20
# How far below the bar a menu hangs, and its panel's edge to its first row.
MENU_DROP, MENU_EDGE = 4, 5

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

# Its windows at their own size, centered below the bar, and there under
# title bars, Super+B bound to hide one.
FLOATING = CONFIG.replace('default_layout = "tile"', 'default_layout = "floating"')
TITLED = FLOATING.replace('default_layout = "floating"', 'default_layout = "floating"\ntitle_bars = true') + """
[[keybind]]
mods = ["Super"]
key = "b"
action = "toggle_title_bar"
"""
# A bar whose tags change by their windows alone: No seconds on its clock, an
# empty tag's number blue and an occupied one's green.
TAGS = CONFIG.replace(f"height = {BAR_HEIGHT}\n", f"""height = {BAR_HEIGHT}
clock_format = "%H:%M"
tag_empty_fg = "#0000ff"
tag_occupied_fg = "#00ff00"
""")
# Super and a tag's number, which bring the tag into view.
VIEW_TAGS = "".join(f'\n[[keybind]]\nmods = ["Super"]\nkey = "{n}"\naction = "view_tag"\nargs = "{n}"\n' for n in (1, 2))

# The protocol tests (crates/demiurge/tests/<name>.rs) run against demiurge.
PROTOCOL = ("smoke", "policy", "gamma", "dsr")
# DEMIURGE Settings' process, by as much of its name as the kernel keeps.
SETTINGS = "demiurge-settings"[:15]


def build() -> dict[str, Path]:
    """What the guest is given, by the names it is started by there."""
    out = subprocess.run(["cargo", "test", "--release", "-p", "demiurge", *(arg for name in PROTOCOL for arg in ("--test", name)),
                          "--no-run", "--message-format=json"], cwd=REPO, env=dict(os.environ, CARGO_TARGET_DIR=str(BUILD_DIR)),
                         check=True, stdout=subprocess.PIPE, text=True).stdout
    targets = [msg for line in out.splitlines() if (msg := json.loads(line)).get("reason") == "compiler-artifact"]
    protocol = {f"protocol-{name}": Path(msg["executable"]) for msg in targets
                if (name := msg["target"]["name"]) in PROTOCOL and msg["executable"]}
    if len(protocol) != len(PROTOCOL):
        raise RuntimeError(f"of the protocol tests cargo built only {', '.join(protocol)}")
    probes = guest.probes()
    # Last, as cargo puts the programs its tests start under the same names.
    release = guest.release()
    return {**{name: release / name for name in BINARIES}, **protocol, "probe": probes / "probe",
            "x11-probe": probes / "x11_probe", "fake-udisks": probes / "fake_udisks"}


class Session:
    """demiurge and its clients in the guest, run as the ssh user
    with the seat from seatd."""

    def __init__(self, g: Guest):
        self.g = g
        self.sh, self.ok = g.sh, g.ok

    def start(self, xwayland: bool = False, config: str = CONFIG, env: str = "", args: str = "") -> None:
        self.stop()
        self.configure(config)
        # A new directory, as the socket a killed session leaves is no word of
        # this one's.
        self.sh(f"rm -rf {RUNTIME}; mkdir -m 0700 {RUNTIME}; {SESSION if xwayland else ENV} {env} setsid -f demiurge {args}"
                " > /tmp/demiurge.log 2>&1 < /dev/null")
        if not wait_for(lambda: self.ok(f"test -S {SOCKET}"), 20):
            raise Fail(f"demiurge never opened its socket:\n{self.log()}")
        if xwayland and not wait_for(lambda: self.logged("display_number="), 20):
            raise Fail(f"demiurge's XWayland never came up:\n{self.log()}")

    def save(self, path: str, config: str, renamed: bool = False) -> None:
        """`config` saved at `path`, written in place, or as an editor saves:
        Beside it, and renamed over it."""
        to = f"{path}.new" if renamed else path
        self.sh(f"mkdir -p {os.path.dirname(path)} && cat > {to} << 'EOF'\n{config}\nEOF\n" + (f"mv {to} {path}" if renamed else ""))

    def configure(self, config: str, renamed: bool = False) -> None:
        """`config` saved as the user's settings.toml."""
        self.save("~/.config/demiurge/settings.toml", config, renamed)

    def x11_display(self) -> str:
        """The compositor's XWayland: ":N"."""
        return ":" + re.search(r"display_number=(\d+)", self.logged("display_number=")[0]).group(1)

    def x11_client(self, color: str, log: str = "/tmp/x11.log", kind: str = "color") -> None:
        self.sh(f"DISPLAY={self.x11_display()} setsid -f x11-probe {kind} {color} > {log} 2>&1 < /dev/null")

    def client(self, color: str, log: str = "/tmp/probe.log", kind: str = "color") -> None:
        self.sh(f"{WAYLAND} setsid -f probe {kind} {color} > {log} 2>&1 < /dev/null")

    def tile(self, log: str = "/tmp/probe.log", kind: str = "color") -> None:
        """A green client, the one window, once it is drawn under the bar."""
        self.client("00ff00", log, kind)
        if not wait_for(lambda: drawn(self.g) is None, 10):
            raise Fail(f"the window never showed: {drawn(self.g)}\n{self.probe_log(log)}\n{self.log()}")

    def gpu_client(self, color: str, kind: str = "dmabuf", node: str = "/dev/dri/card0") -> None:
        # The guest's GPU is virtio-gpu without 3D, whose software GBM
        # allocates only on the card node, which needs root.
        self.sh(f"sudo -n env WAYLAND_DISPLAY={SOCKET} setsid -f probe {kind} {color} {node}"
                " > /tmp/probe.log 2>&1 < /dev/null")

    def probe_log(self, log: str = "/tmp/probe.log") -> str:
        return self.sh(f"cat {log}").stdout

    def stop(self) -> None:
        self.sh("sudo -n pkill -x probe; pkill -x x11-probe; pkill -f '[g]tk_window.py'; pkill -x xclip; "
                "pkill -x wl-copy; pkill -x medusa; pkill -x gnosis; pkill -x fake-udisks; pkill -x gordian_knot; "
                f"pkill -x abraxas; pkill -x {SETTINGS}; pkill -x demiurge; "
                "for i in $(seq 50); do pgrep -x demiurge >/dev/null || break; sleep 0.1; done")

    def log(self) -> str:
        return self.sh("tail -n 20 /tmp/demiurge.log").stdout

    def logged(self, text: str) -> list[str]:
        """The lines of the session's log with `text` in them."""
        return [line for line in self.sh("cat /tmp/demiurge.log").stdout.splitlines() if text in line]

    def mapped(self) -> int:
        """How many windows the session has shown so far."""
        return len(self.logged("toplevel mapped"))

    def running(self) -> bool:
        return self.ok("pgrep -x demiurge")

    def active_vt(self) -> str:
        return self.sh("cat /sys/class/tty/tty0/active").stdout.strip()

    def lock_up(self) -> None:
        """GORDIAN KNOT started by the session's lock bind, as the compositor
        alone can start a locker, and its background over head 0."""
        self.g.qmp.keys("meta_l", "esc")
        if not wait_for(lambda: lock_covers(self.g), 10):
            raise Fail(f"the lock never covered the screen:\n{self.log()}")

    def unlock(self) -> None:
        """The password typed at GORDIAN KNOT, which goes, and the desktop as
        it was behind it."""
        self.g.qmp.typed(TEST_PASSWORD, enter=True)
        if not wait_for(lambda: not self.ok("pgrep -x gordian_knot"), 10):
            raise Fail(f"the password never unlocked:\n{self.log()}")
        if not wait_for(lambda: drawn(self.g) is None, 5):
            raise Fail(f"the desktop did not come back after the unlock: {drawn(self.g)}")


def pixel(shot: tuple[int, int, bytes], x: int, y: int) -> tuple[int, int, int]:
    w, _, data = shot
    i = (y * w + x) * 3
    return tuple(data[i:i + 3])


def heads_back(test: Callable) -> Callable:
    """`test`, and both heads as the guest starts with them after it, however
    it ends: One left dark, or lit, would fail every test that follows."""
    @functools.wraps(test)
    def run(g: Guest, s: Session) -> str | None:
        try:
            return test(g, s)
        finally:
            g.vnc1.head(0, 0)
            g.vnc.head(1280, 800)
    return run


def drawn(g: Guest, client: tuple[int, int, int] = GREEN) -> str | None:
    """None if head 0 shows the bar on top and the client tiled below it,
    else what it shows instead. The center is left out: The pointer starts
    there, under its cursor."""
    shot = g.qmp.screendump()
    w, h, _ = shot
    want = {(w // 2, 2): BAR, (w // 2, BAR_HEIGHT - 1): BAR, (w // 2, BAR_HEIGHT + 1): client,
            (w // 3, h * 2 // 3): client, (w - 2, h - 2): client}
    wrong = {p: pixel(shot, *p) for p, c in want.items() if pixel(shot, *p) != c}
    return None if not wrong else f"{w}x{h} head shows {wrong} where it wants {want}"


def protocol(s: Session, name: str, *has: str) -> str | None:
    """What one of the protocols' test binaries finds wrong on the guest's
    screen, told what the screen's card has: A GPU, a GAMMA table."""
    card = " ".join(f"DEMIURGE_TEST_{what}=1" for what in has)
    # The shell outlives a binary that crashes, and says how it ended.
    r = s.sh(f"{ENV} DEMIURGE_TEST_BIN=/usr/local/bin/demiurge {card} protocol-{name} --test-threads 1; exit $?", timeout=600)
    for line in r.stdout.splitlines():
        if line.startswith("test "):
            log("INFO", f"  {name}: {line}")
    if r.returncode == 0 and re.search(r"\ntest result: ok\. [1-9]", r.stdout):
        return None
    # A test that failed shows its compositor's log, which can push what it
    # said of itself out of the end that is kept here.
    said = "".join(re.findall(r"^thread '.*panicked at .*\n.*\n", r.stdout, re.MULTILINE))
    return f"{name} exited {r.returncode}:\n{said}{r.stdout[-4000:]}{r.stderr[-2000:]}"


def test_protocol_suite(g: Guest, s: Session, *has: str) -> str | None:
    s.stop()
    failed = [why for name in PROTOCOL if (why := protocol(s, name, "GPU", *has))]
    return "the protocol suite failed on the real screen:\n" + "\n".join(failed) if failed else None


def test_the_bar_draws_over_a_tiled_client(g: Guest, s: Session) -> str | None:
    s.start()
    s.tile()
    return None


def test_a_gpu_buffer_reaches_the_screen(g: Guest, s: Session) -> str | None:
    s.start()
    s.gpu_client("0000ff")
    if not wait_for(lambda: drawn(g, BLUE) is None, 10):
        return f"{drawn(g, BLUE)}\nprobe: {s.probe_log()}\n{s.log()}"
    return None


def straight_to_the_screen(g: Guest, s: Session) -> None:
    """The pointer onto the fullscreen window, which hides the cursor over
    it: The window's buffer goes to the screen as it is, with no copy."""
    g.qmp.point(0.75, 0.75)
    if not wait_for(lambda: "pointer enter" in s.probe_log(), 5):
        raise Fail(f"the pointer never entered the window:\n{s.probe_log()}")
    if not wait_for(lambda: "presented zero-copy" in s.probe_log(), 10):
        raise Fail(f"the window's buffer never went to the screen as it is:\n{s.probe_log()}\n{s.log()}")


def scans_out(g: Guest, s: Session, node: str) -> None:
    """A fullscreen window of the GPU at `node`, told the primary plane's
    formats, straight to the screen."""
    s.start()
    s.gpu_client("0000ff", kind="scanout", node=node)
    if not wait_for(lambda: "feedback scanout" in s.probe_log(), 10):
        raise Fail(f"the fullscreen window was never told the primary plane's formats:\n{s.probe_log()}\n{s.log()}")
    straight_to_the_screen(g, s)


def test_a_fullscreen_gpu_window_goes_straight_to_the_screen(g: Guest, s: Session) -> str | None:
    scans_out(g, s, "/dev/dri/card0")
    shot = g.qmp.screendump()
    w, h, _ = shot
    shown = [pixel(shot, *p) for p in ((w // 2, 2), (w // 3, h * 2 // 3), (w - 2, h - 2))]
    if any(p != BLUE for p in shown):
        return f"the screen does not show the window's buffer: {shown}"
    return None


def test_an_hdr_window_on_an_sdr_monitor_stays_sdr(g: Guest, s: Session) -> str | None:
    """A fullscreen window described as PQ over BT.2020, its buffer going to
    the screen as it is, is what HDR10 is asked for. virtio-gpu's monitor
    does not take HDR10, so it stays SDR and the log says why."""
    s.start()
    s.gpu_client("0000ff", kind="hdr")
    if not wait_for(lambda: "hdr description ready" in s.probe_log(), 10):
        return f"the HDR description was never made:\n{s.probe_log()}\n{s.log()}"
    straight_to_the_screen(g, s)
    if not s.logged("surface image description: tf=st2084_pq primaries=bt2020"):
        return f"the window's description never reached the compositor:\n{s.log()}"
    if not wait_for(lambda: s.logged("HDR10 not shown"), 5):
        return f"HDR10 was never asked for the window going straight to the screen:\n{s.log()}"
    lit = s.logged("monitor lit")
    if not lit or "hdr10=false" not in lit[0]:
        return f"the monitor was not read as SDR: {lit}"
    if s.logged("HDR10 on"):
        return f"an SDR monitor was put in HDR10:\n{s.log()}"
    log("INFO", "  " + s.logged("HDR10 not shown")[0].split("INFO")[-1].strip())
    return None


def test_mouse_look_locks_the_pointer_and_hears_the_mouse(g: Guest, s: Session) -> str | None:
    """A window locking the pointer, as a game in mouse-look does, has it
    locked once the pointer enters it. The mouse's motion then reaches it
    as relative motion while the pointer itself stays where it was."""
    s.start()
    s.tile(kind="look")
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
    s.start()
    s.tile(kind="confine")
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
    s.start(config=CONFIG + pointer)
    s.tile(kind="confine")
    w, h, _ = g.qmp.screendump()

    def lines(prefix: str) -> list[str]:
        return [line for line in s.probe_log().splitlines() if line.startswith(prefix)]

    def at() -> tuple[int, int] | None:
        moved = lines("pointer motion")
        return (int(moved[-1].split()[2]), int(moved[-1].split()[3])) if moved else None

    def travel(dx: int) -> int | None:
        """How far the pointer goes for `dx` of the mouse, from a place the
        tablet put it."""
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
    s.configure(CONFIG)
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
    s.start()
    s.tile()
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
    s.start()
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
    s.start()
    s.gpu_client("00ff00", kind="sync")
    if not wait_for(lambda: "release point signalled" in s.probe_log(), 15):
        return f"explicit sync did not hold and release the frames:\n{s.probe_log()}\n{s.log()}"
    if "held until its acquire point" not in s.probe_log():
        return f"the frame was not held for its acquire point:\n{s.probe_log()}"
    return None


def test_the_pointer_enters_the_window_under_it(g: Guest, s: Session) -> str | None:
    s.start()
    s.tile()
    g.qmp.point(0.5, 0.5)
    if not wait_for(lambda: "pointer enter" in s.probe_log(), 5):
        return f"the client under the pointer saw no pointer:\n{s.probe_log()}\n{s.log()}"
    shot = g.qmp.screendump()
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
    s.start()
    g.qmp.point(0.3, 0.7)
    time.sleep(0.5)
    s.tile()
    if not wait_for(lambda: "pointer enter" in s.probe_log(), 5):
        return f"the window under the still pointer was never entered:\n{s.probe_log()}"
    return None


def test_a_click_focuses_the_window_under_it(g: Guest, s: Session) -> str | None:
    s.start()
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
    s.start()
    s.tile(kind="menu")
    g.qmp.point(0.5, 0.5)
    g.qmp.click()
    if not wait_for(lambda: "popup configured" in s.probe_log(), 5):
        return f"the menu was never configured:\n{s.probe_log()}\n{s.log()}"
    w, h, _ = g.qmp.screendump()
    inside = (w // 2 + 60, h // 2 + 45)
    if not wait_for(lambda: pixel(g.qmp.screendump(), *inside) == MAGENTA, 5):
        return f"the menu is not drawn at {inside}: {pixel(g.qmp.screendump(), *inside)}\n{s.probe_log()}"
    # A press outside the client, on the bar, dismisses the grabbed menu.
    g.qmp.point(0.5, 0.005)
    g.qmp.click()
    if not wait_for(lambda: "popup done" in s.probe_log(), 5):
        return f"a click outside never dismissed the menu:\n{s.probe_log()}"
    if not wait_for(lambda: pixel(g.qmp.screendump(), *inside) == GREEN, 5):
        return f"the dismissed menu is still drawn: {pixel(g.qmp.screendump(), *inside)}"
    return None


def test_the_lock_takes_the_keyboard_and_keybinds_stop(g: Guest, s: Session) -> str | None:
    # The probe locks from the session's socket, which only a compositor
    # told to offer the lock to any client lets it do.
    s.start(env="DEMIURGE_ANY_LOCKER=1")
    window, lock = "/tmp/probe-a.log", "/tmp/lock.log"
    s.client("00ff00", window)
    if not wait_for(lambda: "keyboard enter" in s.probe_log(window), 5):
        return f"the window never got the keyboard:\n{s.probe_log(window)}"
    s.client("0000ff", lock, kind="lock")
    if not wait_for(lambda: "lock configured" in s.probe_log(lock), 5):
        return f"the lock never came up:\n{s.probe_log(lock)}\n{s.log()}"
    w, h, _ = g.qmp.screendump()
    covered = [(w // 2, 2), (w // 3, h * 2 // 3), (w - 2, h - 2)]
    if not wait_for(lambda: all(pixel(g.qmp.screendump(), *p) == BLUE for p in covered), 5):
        return f"the lock does not cover the screen: {[pixel(g.qmp.screendump(), *p) for p in covered]}"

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


# GORDIAN KNOT's background blue, to tell its screen from the desktop's, and
# the lock on the key the shipped config gives it.
LOCK_CONFIG = CONFIG + ('\n[gordian_knot]\nbg = "#0000ff"\n'
                        '\n[[keybind]]\nmods = ["Super"]\nkey = "Escape"\naction = "lock"\n')


def lock_covers(g: Guest) -> bool:
    """Whether GORDIAN KNOT's background covers head 0 to its corners."""
    shot = g.qmp.screendump()
    w, h, _ = shot
    return all(pixel(shot, *p) == BLUE for p in [(2, 2), (w - 3, 2), (2, h - 3), (w - 3, h - 3)])


# The session lock is the locker's alone, on the connection the compositor
# makes for it. A client on the session's socket is offered no lock, with
# the session locked or not, and GORDIAN KNOT started by hand is such a
# client; the lock bind and a bind that spawns the locker by name both lock.
def test_the_session_lock_is_the_compositors_lockers_alone(g: Guest, s: Session) -> str | None:
    config = LOCK_CONFIG + '\n[[keybind]]\nmods = ["Super"]\nkey = "g"\naction = "spawn"\nargs = "gordian_knot"\n'
    s.start(config=config)
    s.tile()
    refusal, thief = "offers no ext_session_lock_manager_v1", "/tmp/thief.log"

    s.client("ff00ff", thief, kind="lock")
    if not wait_for(lambda: refusal in s.probe_log(thief), 5):
        return f"a client on the session's socket was offered the lock:\n{s.probe_log(thief)}\n{s.log()}"
    by_hand = s.sh(f"{WAYLAND} timeout 5 gordian_knot < /dev/null", timeout=20)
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
    s.unlock()
    s.lock_up()
    s.unlock()
    return None


def lock_ticks(s: Session) -> int:
    """The CPU time the lock has used, its holder and its renderers, user
    and system, in clock ticks."""
    out = s.sh("for p in $(pgrep -x gordian_knot); do cut -d' ' -f14,15 /proc/$p/stat; done").stdout
    return sum(int(f) for f in out.split())


# A menu open as the lock comes is dismissed and gives up the keyboard: The
# password typed at the lock unlocks it, and no key of it reaches the menu's
# client, which kept the keyboard by its grab and was typed the password.
def test_a_menu_open_as_the_lock_comes_is_given_no_key(g: Guest, s: Session) -> str | None:
    s.start(config=LOCK_CONFIG)
    s.tile(kind="menu")
    g.qmp.point(0.5, 0.5)
    g.qmp.click()
    if not wait_for(lambda: "popup configured" in s.probe_log(), 5):
        return f"the menu was never configured:\n{s.probe_log()}\n{s.log()}"
    s.lock_up()
    if not wait_for(lambda: "popup done" in s.probe_log(), 5):
        return f"the menu open as the lock came was not dismissed:\n{s.probe_log()}"
    typed_before = s.probe_log().count(" pressed")
    s.unlock()
    if s.probe_log().count(" pressed") != typed_before:
        return f"keys typed at the lock reached the client whose menu was open:\n{s.probe_log()}"
    return None


# An input method holding the keyboard reads what is typed while the session
# is unlocked, and no key under the lock: The password unlocks, and the
# input method's hold was given none of it.
def test_an_input_method_reads_no_key_under_the_lock(g: Guest, s: Session) -> str | None:
    s.start(config=LOCK_CONFIG)
    s.tile()
    ime = "/tmp/ime.log"
    s.sh(f"{WAYLAND} setsid -f probe ime > {ime} 2>&1 < /dev/null")
    if not wait_for(lambda: "ime grabbed" in s.probe_log(ime), 5):
        return f"the input method never held the keyboard:\n{s.probe_log(ime)}\n{s.log()}"
    g.qmp.keys("a")
    if not wait_for(lambda: "ime key 30 pressed" in s.probe_log(ime), 5):
        return f"the input method's hold reads no key of an unlocked session:\n{s.probe_log(ime)}"
    s.lock_up()
    read_before = s.probe_log(ime).count(" pressed")
    s.unlock()
    if s.probe_log(ime).count(" pressed") != read_before:
        return f"an input method read keys typed at the lock:\n{s.probe_log(ime)}"
    return None


# GORDIAN KNOT itself, the lock installed beside the compositor, its holder
# and its renderers. The holder keeps the password: No core dump, and nothing
# of it for the user's other processes to read. It draws nothing; a renderer
# to a monitor draws the panels under seccomp and landlock, with no new
# privileges, and is refused no system call. The clock shows every second,
# each tick damaging the SYSTEM panel alone, where the whole screen was drawn
# into a fresh buffer; nobody typing, the lock wakes about once a second,
# where a 50 ms poll woke it twenty times, and costs next to no CPU; and the
# password unlocks it.
def test_gordian_knot_draws_sandboxed_ticks_one_panel_and_idles(g: Guest, s: Session) -> str | None:
    # The locker's requests to the compositor go to the session's log.
    s.start(config=LOCK_CONFIG + '\n[session]\nlocker = "env WAYLAND_DEBUG=1 gordian_knot"\n')
    s.tile()
    s.lock_up()
    w, h, _ = g.qmp.screendump()

    renderers = s.sh("pgrep -f -- --ui-shm").stdout.split()
    holders = [p for p in s.sh("pgrep -x gordian_knot").stdout.split() if p not in renderers]
    if len(renderers) != 1 or len(holders) != 1:
        return f"the lock is not one holder and one renderer to the monitor: {holders} and {renderers}\n{s.log()}"
    status = s.sh(f"grep -E '^(Seccomp|NoNewPrivs):' /proc/{renderers[0]}/status").stdout.split()
    if status != ["NoNewPrivs:", "1", "Seccomp:", "2"]:
        return f"the renderer does not draw under seccomp with no new privileges: {status}"
    if without := s.logged("; continuing"):
        return f"the renderer draws without what should hold it: {without}"
    # What a process keeps to itself in /proc is root's once it cannot be
    # dumped, and closed to the user's other processes.
    owner = s.sh(f"stat -c %u /proc/{holders[0]}/fd").stdout.strip()
    if owner != "0":
        return f"the holder can be dumped: What it keeps in /proc is user {owner}'s"
    if s.ok(f"cat /proc/{holders[0]}/environ"):
        return "the holder can be read by the user's other processes"

    # The SYSTEM panel sits centered above the middle: Its TIME row changes.
    last, changes = None, 0
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        _, _, rgb = g.qmp.screendump()
        rows = b"".join(rgb[(y * w + w // 2 - 280) * 3:(y * w + w // 2 + 280) * 3]
                        for y in range(h // 2 - 260, h // 2 + 20))
        digest = hashlib.blake2b(rows, digest_size=8).digest()
        changes += last is not None and digest != last
        last = digest
    if changes < 4:
        return f"the lock's clock changed {changes} times in 6 s"

    def damage() -> list[tuple[int, ...]]:
        requests = "\n".join(s.logged("damage_buffer("))
        return [tuple(int(v) for v in m) for m in re.findall(r"damage_buffer\((-?\d+), (-?\d+), (\d+), (\d+)\)", requests)]

    def wakeups() -> int:
        out = s.sh("for p in $(pgrep -x gordian_knot); do grep -h '^voluntary_ctxt_switches:' /proc/$p/task/*/status; done").stdout
        return sum(int(line.split()[1]) for line in out.splitlines())

    first = damage()
    if (0, 0, w, h) not in first:
        return f"the lock's first frame did not damage the whole {w}x{h} screen: {first}"
    woke, cpu = wakeups(), lock_ticks(s)
    time.sleep(10)
    woke, cpu = wakeups() - woke, lock_ticks(s) - cpu
    ticks = damage()[len(first):]
    log("INFO", f"  in 10 s the idle lock woke {woke} times, used {cpu} CPU ticks and damaged {sorted(set(ticks))} {len(ticks)} times")
    if not 8 <= woke <= 24:
        return f"the idle lock woke {woke} times in 10 s, and its clock alone wakes it once a second"
    if len(ticks) < 8 or len(set(ticks)) != 1:
        return f"ten idle seconds did not damage one panel about once a second: {ticks}"
    _, _, tw, th = ticks[0]
    if tw * th * 4 > w * h:
        return f"a tick of the clock damaged {tw}x{th} of a {w}x{h} screen"
    if cpu > 3:
        return f"the idle lock used {cpu} CPU ticks in 10 s"
    if denied := s.logged("seccomp: denied"):
        return f"the renderer was refused a system call: {denied}"
    s.unlock()
    return None


# A monitor plugged in under the lock is covered by it, where it came up
# black, and unplugged again leaves the lock holding the first. So is the
# first itself, unplugged and back, and what is typed still unlocks; and with
# none there at all the session locks all the same.
@heads_back
def test_a_monitor_plugged_in_under_the_lock_is_covered(g: Guest, s: Session) -> str | None:
    s.start(config=LOCK_CONFIG)
    s.tile()
    s.lock_up()
    g.vnc1.head(1024, 768)
    if not wait_for(lambda: len(s.logged("monitor lit")) == 2, 10):
        return f"the second monitor was never lit:\n{s.log()}"
    corners = [(2, 2), (1021, 2), (2, 765), (1021, 765)]
    if not wait_for(lambda: all(pixel(g.qmp.screendump(head=1), *p) == BLUE for p in corners), 10):
        shot = g.qmp.screendump(head=1)
        return f"the monitor plugged in under the lock shows {[pixel(shot, *p) for p in corners]}:\n{s.log()}"
    g.vnc1.head(0, 0)
    if not wait_for(lambda: s.logged("monitor dropped"), 10):
        return f"the unplugged monitor was never dropped:\n{s.log()}"
    time.sleep(1)
    if not lock_covers(g):
        return f"the lock did not hold the first monitor once the second went:\n{s.log()}"

    def unplugged() -> bool:
        dropped = len(s.logged("monitor dropped"))
        g.vnc.head(0, 0)
        return wait_for(lambda: len(s.logged("monitor dropped")) == dropped + 1, 10)

    def covered_again() -> bool:
        g.vnc.head(1280, 800)
        return wait_for(lambda: lock_covers(g), 10)

    if not unplugged():
        return f"the first monitor was never dropped:\n{s.log()}"
    if not covered_again():
        return f"the lock does not cover the first monitor plugged in again:\n{s.log()}"
    s.unlock()

    if not unplugged():
        return f"the first monitor was never dropped a second time:\n{s.log()}"
    g.qmp.keys("meta_l", "esc")
    if not wait_for(lambda: len(s.logged("session lock confirmed")) == 2, 10):
        return f"the session was not locked with no monitor there:\n{s.log()}"
    if not covered_again():
        return f"the lock that came with no monitor there does not cover the one plugged in:\n{s.log()}"
    s.unlock()
    return None


# A key held at the lock repeats: Ten characters typed are gone under a held
# BackSpace, and the password alone unlocks. What is typed while PAM is
# asked was typed blind and is dropped: The password typed over a wrong
# one's check does not unlock, and typed again once the check is over it
# does.
def test_the_lock_repeats_a_held_key_and_drops_what_is_typed_while_it_verifies(g: Guest, s: Session) -> str | None:
    s.start(config=LOCK_CONFIG)
    s.tile()
    s.lock_up()
    g.qmp.typed("xxxxxxxxxx")
    g.qmp.hold("backspace", True)
    time.sleep(2)
    g.qmp.hold("backspace", False)
    try:
        s.unlock()
    except Fail as e:
        return f"a held BackSpace did not repeat at the lock: {e}"

    s.lock_up()
    g.qmp.typed("wrong", enter=True)
    g.qmp.typed(TEST_PASSWORD, enter=True)
    time.sleep(4)
    if not lock_covers(g) or not s.ok("pgrep -x gordian_knot"):
        return "the password typed while a wrong one was checked unlocked the session"
    s.unlock()
    return None


# The idle timer locks the session with GORDIAN KNOT, and the password typed
# at it unlocks. A program holding idleness off through logind, as
# systemd-inhibit does for the command it runs, holds the idle lock off for as
# long as it does: The session idles past lock_seconds unlocked, and is locked
# once the program has ended.
def test_an_idle_session_is_locked_unless_a_program_holds_idleness_off(g: Guest, s: Session) -> str | None:
    s.start(config=LOCK_CONFIG + "\n[input.idle]\nlock_seconds = 4\n")
    s.client("00ff00")
    if not wait_for(lambda: lock_covers(g), 15):
        return f"the idle session was never locked:\n{s.log()}"
    s.unlock()
    s.sh("setsid -f systemd-inhibit --what=idle --who=suite --why='holds idleness off' sleep 12"
         " > /dev/null 2>&1 < /dev/null")
    time.sleep(8)
    if lock_covers(g):
        return f"the session was locked while a program held idleness off:\n{s.log()}"
    if not wait_for(lambda: lock_covers(g), 12):
        return f"the idle session was never locked once the program had ended:\n{s.log()}"
    s.unlock()
    return None


# An X11 window that held the keyboard reads no key under the lock: The
# password typed at the lock unlocks, and the window, which read a key
# typed before the lock, was given none of it. XWayland is handed only
# what the compositor gives its windows, so no X client sees the password.
def test_an_x11_window_reads_no_key_under_the_lock(g: Guest, s: Session) -> str | None:
    s.start(xwayland=True, config=LOCK_CONFIG)
    x11 = "/tmp/x11.log"
    s.x11_client("00ff00", x11)
    if not wait_for(lambda: "focus in" in s.probe_log(x11), 10):
        return f"the X11 window never got the keyboard:\n{s.probe_log(x11)}\n{s.log()}"
    if not wait_for(lambda: drawn(g) is None, 10):
        return f"the X11 window never showed: {drawn(g)}"
    g.qmp.keys("a")
    if not wait_for(lambda: "key 38" in s.probe_log(x11), 5):
        return f"a key typed never reached the X11 window:\n{s.probe_log(x11)}"
    s.lock_up()
    read_before = s.probe_log(x11).count("key ")
    s.unlock()
    if s.probe_log(x11).count("key ") != read_before:
        return f"an X11 window read keys typed at the lock:\n{s.probe_log(x11)}"
    return None


# The VT lock's holder is root, and reads its config as the user who asked
# for the lock: A $HOME whose config is a link to a file only root may read
# is refused as that user is refused it, where the holder read the file as
# root and printed the line its parse failed on.
def test_the_vt_lock_reads_its_config_as_the_user(g: Guest, s: Session) -> str | None:
    s.stop()
    setuid, home = "/usr/local/bin/gk-setuid", "/tmp/gk-home"
    s.sh(f"sudo -n install -m 4755 -o root -g root /usr/local/bin/gordian_knot {setuid}")
    try:
        # Under either name the config is read by: settings.toml, and
        # v0.10.0's config.toml where that is the one there.
        for name in ("settings.toml", "config.toml"):
            s.sh(f"rm -rf {home} && mkdir -p {home}/.config/demiurge"
                 f" && ln -sf /etc/shadow {home}/.config/demiurge/{name}")
            r = s.sh(f"HOME={home} timeout 10 {setuid} --vt < /dev/null", timeout=30)
            said = r.stdout + r.stderr
            if r.returncode == 0:
                return f"the VT lock ran on a {name} its user cannot read:\n{said}"
            if re.search(r"root:|\$[0-9a-z]+\$", said):
                return f"the VT lock's holder read /etc/shadow as root through {name} and printed a line of it"
            if "denied" not in said:
                return f"the holder was not refused {name} as its user is:\n{said}"
        return None
    finally:
        s.sh(f"sudo -n rm -f {setuid}; rm -rf {home}")


# `gordian_knot --check-config` says what the lock relies on to check a
# password: The scheme the system hashes passwords with as they are set,
# yescrypt on Arch, and a warning under one older, whether login.defs names
# it or pam_unix's own `password` line, which counts over login.defs.
def test_gordian_knot_says_what_passwords_are_hashed_with(g: Guest, s: Session) -> str | None:
    s.stop()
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
    s.start(config=LOCK_CONFIG)
    s.lock_up()
    s.sh("pkill -KILL -x demiurge")
    if not wait_for(lambda: not s.ok("pgrep -x gordian_knot"), 3, step=0.2):
        before = lock_ticks(s)
        time.sleep(2)
        return f"the lock outlived its compositor, using {lock_ticks(s) - before} CPU ticks in 2 s"
    return None


def bar_left(g: Guest) -> list[tuple[int, int, int]]:
    """The left half of the bar's middle rows: The tag strip and whatever
    is drawn after it, away from the clock."""
    shot = g.qmp.screendump()
    return [pixel(shot, x, y) for y in range(8, BAR_HEIGHT - 8) for x in range(shot[0] // 2)]


def occupied_drawn(g: Guest) -> bool:
    """Whether a tag's number is in the occupied green of TAGS: Green over the
    red bar, its small glyphs' edges blended with it."""
    return any(gr > r and gr > b for r, gr, b in bar_left(g))


def test_super_r_runs_what_is_typed_into_the_bar(g: Guest, s: Session) -> str | None:
    s.start()
    window, mark = "/tmp/probe-a.log", "/tmp/prompt-ran"
    s.client("00ff00", window)
    if not wait_for(lambda: "keyboard enter" in s.probe_log(window), 5):
        return f"the window never got the keyboard:\n{s.probe_log(window)}"
    s.sh(f"rm -f {mark}")
    before = bar_left(g)
    g.qmp.keys("meta_l", "r")
    if not wait_for(lambda: bar_left(g) != before, 5):
        return f"Super+R drew no prompt in the bar:\n{s.log()}"
    g.qmp.typed(f"touch {mark}", enter=True)
    if not wait_for(lambda: s.ok(f"test -e {mark}"), 5):
        return f"the command typed into the prompt never ran:\n{s.log()}"
    if "key 30 pressed" in s.probe_log(window):
        return f"a key typed into the prompt reached the window:\n{s.probe_log(window)}"
    if not wait_for(lambda: bar_left(g) == before, 5):
        return "the prompt stayed in the bar after Return"
    return None


# [input.keyboard]'s repeat slow enough to count: A second before a held
# key's first repeat, then ten a second.
REPEAT_CONFIG = CONFIG + "\n[input.keyboard]\nrepeat_delay = 1000\nrepeat_rate = 10\n"
WPCTL_CALLS = "/tmp/wpctl-calls"
# wpctl's stand-in: It writes down what it is asked, and takes 0.3 s over a
# change of the volume.
WPCTL = f"""#!/usr/bin/env python3
import sys
import time
with open("{WPCTL_CALLS}", "a") as f:
    f.write(sys.argv[1] + "\\n")
if sys.argv[1] == "set-volume":
    time.sleep(0.3)
print("Volume: 0.50")
"""


def test_a_held_key_repeats_in_the_prompt_and_on_a_bind_that_steps(g: Guest, s: Session) -> str | None:
    s.sh(f"rm -rf /tmp/held-* {WPCTL_CALLS} && mkdir -p /tmp/held-bin"
         f" && cat > /tmp/held-bin/wpctl << 'EOF'\n{WPCTL}EOF\nchmod 0755 /tmp/held-bin/wpctl")
    s.start(config=REPEAT_CONFIG, env="PATH=/tmp/held-bin:$PATH")
    window = "/tmp/probe-a.log"
    s.client("00ff00", window)
    if not wait_for(lambda: "keyboard enter" in s.probe_log(window), 5):
        return f"the window never got the keyboard:\n{s.probe_log(window)}"

    before = bar_left(g)
    g.qmp.keys("meta_l", "r")
    if not wait_for(lambda: bar_left(g) != before, 5):
        return f"Super+R drew no prompt in the bar:\n{s.log()}"
    g.qmp.typed("touch /tmp/held-")
    g.qmp.hold("x", True)
    time.sleep(2.5)
    g.qmp.hold("x", False)
    time.sleep(0.5)
    g.qmp.keys("ret")
    made = lambda: s.sh("ls -d /tmp/held-x*").stdout.split()
    if not wait_for(lambda: len(made()) == 1, 5):
        return f"the prompt ran no touch of one file: {made()}\n{s.log()}"
    # One at the press, none for a second, then ten a second for a second
    # and a half. Without its repeat it is 1, and at the default delay and
    # rate 58.
    count = len(made()[0]) - len("/tmp/held-")
    if not 12 <= count <= 20:
        return f"x held 2.5 s at a 1 s delay and 10 a second was typed {count} times, not about 16"
    if "key 45 pressed" in s.probe_log(window):
        return f"the x held in the prompt reached the window:\n{s.probe_log(window)}"

    # Super+F1 is volume_up. Its key held 3 s at the same repeat would step
    # 21 times; each step waits for the wpctl before it, which takes 0.3 s.
    steps = lambda: s.sh(f"cat {WPCTL_CALLS}").stdout.split().count("set-volume")
    g.qmp.hold("meta_l", True)
    g.qmp.hold("f1", True)
    time.sleep(3)
    g.qmp.hold("f1", False)
    g.qmp.hold("meta_l", False)
    time.sleep(1.5)
    held = steps()
    if not 3 <= held <= 8:
        return f"volume_up held 3 s stepped {held} times, not the 5 or 6 its wpctl has time for:\n{s.log()}"
    time.sleep(1.5)
    if steps() != held:
        return f"volume_up stepped {steps() - held} times more after its key was let go"
    log("INFO", f"  x held 2.5 s was typed {count} times, and volume_up held 3 s stepped {held} times")
    return None


def bar_title_area(g: Guest) -> list[tuple[int, int, int]]:
    """The bar's middle rows from its midpoint to the clock's room, where the
    title and notifications are drawn."""
    shot = g.qmp.screendump()
    w = shot[0]
    return [pixel(shot, x, y) for y in range(6, BAR_HEIGHT - 6) for x in range(w // 2, w - 400)]


def cyan(p: tuple[int, int, int]) -> bool:
    return p[0] < 100 and p[1] > 150 and p[2] > 150


def test_the_bar_shows_the_title_and_a_notification_over_it(g: Guest, s: Session) -> str | None:
    s.start()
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
    s.start()
    s.tile()
    shot = g.qmp.screendump()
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
    if not wait_for(lambda: window_origin(g.qmp.screendump(), GREEN) == want, 5):
        return f"Super+drag left the window's corner at {window_origin(g.qmp.screendump(), GREEN)}, not {want}:\n{s.log()}"
    return None


def cursor_shown(g: Guest, at: tuple[int, int]) -> bool:
    """Whether the cursor is drawn at `at` over the green window: Anything
    but green in the box right of and below its hotspot."""
    shot = g.qmp.screendump()
    x, y = at
    return any(pixel(shot, x + dx, y + dy) != GREEN for dx in range(1, 10) for dy in range(1, 16))


def test_the_cursor_hides_while_the_pointer_is_still(g: Guest, s: Session) -> str | None:
    s.start(config=CONFIG + "\n[cursor]\nauto_hide = true\nauto_hide_seconds = 1\n")
    s.tile()
    w, h, _ = g.qmp.screendump()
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
    shot = g.qmp.screendump()
    xs = [x for x in range(shot[0] // 2) if pixel(shot, x, BAR_HEIGHT // 2) == ACCENT]
    return (xs[0] - 2, xs[-1] + 3) if xs else (0, 0)


def panel(p: tuple[int, int, int]) -> bool:
    """A menu's panel over the bar's red: The bar's color a shade lighter."""
    return p[0] >= 250 and 8 <= p[1] <= 24 and 8 <= p[2] <= 24


def menu_open(g: Guest, left: int) -> bool:
    """Whether a menu hangs from the bar with its panel's left side at
    `left`: The panel's color above its first row."""
    return panel(pixel(g.qmp.screendump(), left + 8, BAR_HEIGHT + MENU_DROP + 2))


def test_a_minimized_window_comes_back_from_the_tag_menu(g: Guest, s: Session) -> str | None:
    s.start()
    s.tile()
    w, h, _ = g.qmp.screendump()
    g.qmp.keys("meta_l", "m")
    if not wait_for(lambda: pixel(g.qmp.screendump(), w // 3, h * 2 // 3) != GREEN, 5):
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
        return f"a click on the tag in view hung no menu under it: {pixel(g.qmp.screendump(), *at)} at {at}"
    g.qmp.place(left + 110, BAR_HEIGHT + MENU_DROP + MENU_EDGE + 8, w, h)
    g.qmp.click()
    if not wait_for(lambda: drawn(g) is None, 5):
        return f"picking the window from the menu did not bring it back: {drawn(g)}"
    return None


def test_the_tag_menu_shows_a_windows_icon(g: Guest, s: Session) -> str | None:
    s.start()
    s.tile(kind="icon")
    w, h, _ = g.qmp.screendump()
    left, right = tag_in_view(g)
    if right <= left:
        return "no tag is drawn in view on the bar"
    g.qmp.place((left + right) // 2, BAR_HEIGHT // 2, w, h)
    g.qmp.click()

    # The probe's icon is solid magenta, drawn in the first row.
    def icon_shown() -> bool:
        shot = g.qmp.screendump()
        return any(pixel(shot, x, y) == MAGENTA for x in range(left, left + 240) for y in range(BAR_HEIGHT, BAR_HEIGHT + 40))

    if not wait_for(icon_shown, 5):
        return f"the tag menu shows no icon for the window:\n{s.probe_log()}\n{s.log()}"
    g.qmp.keys("esc")
    return None


# What the system menu would have the session do to the guest, written down
# in its place: [session]'s sleep, restart and shut_down each a line in a
# file.
POWER_LOG = "/tmp/session-asked"
# The system menu from its key, as the shipped config binds it: Super alone.
TUX_CONFIG = LOCK_CONFIG + f'''
[[keybind]]
key = "Super"
action = "system_menu"

[session]
sleep = "echo suspend >> {POWER_LOG}"
restart = "echo reboot >> {POWER_LOG}"
shut_down = "echo poweroff >> {POWER_LOG}"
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
    s.start(config=CONFIG + VIEW_TAGS)
    s.tile()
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
    s.start(xwayland=x11, config=CONFIG + VIEW_TAGS)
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
        shot = g.qmp.screendump()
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
    s.start()
    s.tile()
    w, h, _ = g.qmp.screendump()
    top = BAR_HEIGHT + MENU_DROP
    # The panel's right edge, above its first row, and well down its side.
    edge = [(w - 12, top + 2), (w - 3, top + 80)]
    hangs = lambda: all(panel(pixel(g.qmp.screendump(), *p)) for p in edge)  # noqa: E731
    gone = lambda: all(pixel(g.qmp.screendump(), *p) == GREEN for p in edge)  # noqa: E731

    def on_the_clock() -> None:
        g.qmp.place(w - 30, BAR_HEIGHT // 2, w, h)
        g.qmp.click()

    def accented(shot) -> int:
        """How many of the panel's pixels are the accent, today's square."""
        return sum(pixel(shot, x, y) == ACCENT for y in range(top, top + 260, 2) for x in range(w - 260, w, 2))

    on_the_clock()
    if not wait_for(hangs, 5):
        return f"a click on the clock hung no calendar under it: {[pixel(g.qmp.screendump(), *p) for p in edge]}\n{s.log()}"
    today = accented(g.qmp.screendump())
    if today < 20:
        return f"this month's calendar marks no day as today: {today} pixels of the accent in it"
    g.qmp.keys("right")
    if not wait_for(lambda: accented(g.qmp.screendump()) == 0, 5):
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


# Tux leads the bar, ahead of the first tag. A click on him hangs his menu
# under him, his cell lit and the menu's shadow over the window; the pointer
# over a row chooses it, and a click on About DEMIURGE puts the version in the
# bar. The system_menu bind opens the menu with its first row chosen, and
# Escape or a click off it closes it.
def test_tux_leads_the_bar_and_his_menu_hangs_under_him(g: Guest, s: Session) -> str | None:
    s.start(config=TUX_CONFIG)
    s.tile()
    shot = g.qmp.screendump()
    w, h, _ = shot
    tux = tux_cell(g)
    if tux[1] - tux[0] < 12:
        return f"no cell before the first tag for Tux: {tux}"
    if all(pixel(shot, x, y) == BAR for x in range(*tux) for y in range(BAR_HEIGHT)):
        return f"nothing is drawn in Tux's cell {tux}"

    first_row = BAR_HEIGHT + MENU_DROP + MENU_EDGE + 8
    g.qmp.place((tux[0] + tux[1]) // 2, BAR_HEIGHT // 2, w, h)
    g.qmp.click()
    if not wait_for(lambda: menu_open(g, tux[0]), 5):
        return f"a click on Tux hung no menu under him:\n{s.log()}"
    shot = g.qmp.screendump()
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
    if not wait_for(lambda: pixel(g.qmp.screendump(), tux[0] + 8, first_row) == ACCENT, 5, step=0.2):
        return f"the pointer over the first row did not choose it: {pixel(g.qmp.screendump(), tux[0] + 8, first_row)}"
    g.qmp.click()
    if not wait_for(lambda: any(cyan(p) for p in bar_title_area(g)), 5, step=0.2):
        return f"About DEMIURGE put nothing in the bar:\n{s.log()}"
    if menu_open(g, tux[0]):
        return "picking a row left the menu open"
    time.sleep(3)
    if not any(cyan(p) for p in bar_title_area(g)):
        return "About DEMIURGE left the bar within three seconds"

    # Super pressed and let go by itself opens the menu, its first row
    # chosen, and the window is told of Super as of any modifier.
    g.qmp.keys("meta_l")
    if not wait_for(lambda: pixel(g.qmp.screendump(), tux[0] + 8, first_row) == ACCENT, 5, step=0.2):
        return f"Super alone did not open the menu with its first row chosen:\n{s.log()}"
    if "key 125 pressed" not in s.probe_log():
        return f"Super's press never reached the window:\n{s.probe_log()}"
    g.qmp.keys("esc")
    if not wait_for(lambda: not menu_open(g, tux[0]), 5, step=0.2):
        return "Escape left the menu open"

    g.qmp.keys("meta_l")
    if not wait_for(lambda: menu_open(g, tux[0]), 5, step=0.2):
        return "the menu did not open a second time"
    g.qmp.place(w * 2 // 3, h * 2 // 3, w, h)
    g.qmp.click()
    if not wait_for(lambda: not menu_open(g, tux[0]), 5, step=0.2):
        return "a click off the menu left it open"

    # Super again closes the menu it opened.
    g.qmp.keys("meta_l")
    if not wait_for(lambda: menu_open(g, tux[0]), 5, step=0.2):
        return "the menu did not open a third time"
    g.qmp.keys("meta_l")
    if not wait_for(lambda: not menu_open(g, tux[0]), 5, step=0.2):
        return "Super again left the menu open"

    # Super held over the wheel, a button or another key is not let go by
    # itself, and opens nothing: The bar's middle takes the click.
    g.qmp.place(w // 2, BAR_HEIGHT // 2, w, h)

    def another_key() -> None:
        g.qmp.hold("x", True)
        g.qmp.hold("x", False)

    for between, what in ((lambda: g.qmp.click("wheel-down"), "the wheel"), (g.qmp.click, "a click"), (another_key, "another key")):
        g.qmp.hold("meta_l", True)
        time.sleep(0.2)
        between()
        time.sleep(0.2)
        g.qmp.hold("meta_l", False)
        time.sleep(0.8)
        if menu_open(g, tux[0]):
            return f"Super let go after {what} opened the menu"
    return None


def settings_open(s: Session) -> bool:
    return s.ok(f"pgrep -x {SETTINGS}")


# Each row of the system menu does its work, picked by the keys: Settings…
# opens DEMIURGE Settings, and picked again brings the one there forward;
# Restart… and Shut Down… ask first, Cancel running nothing; Sleep locks,
# then runs [session]'s sleep; Lock Screen starts GORDIAN KNOT; Force Quit
# kills the window's process; and Log Out… ends the session once it is
# confirmed.
def test_the_rows_of_tuxs_menu_do_their_work(g: Guest, s: Session) -> str | None:
    s.sh(f"rm -f {POWER_LOG}")
    s.start(config=TUX_CONFIG)
    s.tile()
    w, h, _ = g.qmp.screendump()
    tux = tux_cell(g)

    def asked() -> list[str]:
        return s.sh(f"cat {POWER_LOG} 2>/dev/null").stdout.split()

    def locked() -> bool:
        return lock_covers(g)

    # The menu from its key, Down to a row, then the keys given. A session
    # that ends leaves its last frame on the screen, with the menu in it.
    def pick(downs: int, *then: str) -> None:
        g.qmp.keys("meta_l")
        if not wait_for(lambda: menu_open(g, tux[0]), 5, step=0.2):
            raise Fail(f"the system_menu bind opened no menu:\n{s.log()}")
        for key in ("down",) * downs + then:
            g.qmp.keys(key)
        if not wait_for(lambda: not menu_open(g, tux[0]) or not s.running(), 5, step=0.2):
            raise Fail(f"the menu stayed open after {downs} Down and {then}")

    # The rows to choose, with a window focused: About DEMIURGE, Settings…,
    # Force Quit, Sleep, Restart…, Shut Down…, Lock Screen, Log Out….
    before = s.mapped()
    pick(1, "ret")
    if not wait_for(lambda: s.mapped() == before + 1, 10) or not settings_open(s):
        return f"Settings… did not open DEMIURGE Settings:\n{s.log()}"
    pick(1, "ret")
    time.sleep(1)
    if s.mapped() != before + 1:
        return f"Settings… picked with the window there opened another:\n{s.log()}"
    g.qmp.keys("ctrl", "w")
    if not wait_for(lambda: not settings_open(s), 5):
        return "Ctrl+W left DEMIURGE Settings open"
    if not wait_for(lambda: drawn(g) is None, 5):
        return f"the window did not take its tile back as DEMIURGE Settings closed: {drawn(g)}"

    pick(4, "ret", "down", "ret")
    time.sleep(1)
    if asked():
        return f"Restart… cancelled still ran {asked()}"
    pick(4, "ret", "ret")
    pick(5, "ret", "ret")
    if not wait_for(lambda: asked() == ["reboot", "poweroff"], 5):
        return f"Restart… and Shut Down… confirmed ran {asked()}"

    pick(3, "ret")
    if not wait_for(lambda: len(asked()) == 3, 10, step=0.2):
        return f"Sleep never asked for the sleep: {asked()}\n{s.log()}"
    if asked()[2] != "suspend":
        return f"Sleep ran {asked()[2]}"
    if not wait_for(locked, 5):
        return f"Sleep asked for the sleep with no lock on the screen:\n{s.log()}"
    s.unlock()

    pick(6, "ret")
    if not wait_for(locked, 10):
        return f"Lock Screen did not lock:\n{s.log()}"
    time.sleep(1)
    if len(asked()) != 3:
        return f"Lock Screen ran {asked()[3:]}"
    s.unlock()

    pick(7, "ret", "down", "ret")
    time.sleep(1)
    if not s.running():
        return "Log Out… cancelled ended the session"

    pick(2, "ret")
    if not wait_for(lambda: not s.ok("pgrep -x probe"), 5):
        return f"Force Quit left the window's process running:\n{s.log()}"
    if not wait_for(lambda: pixel(g.qmp.screendump(), w // 3, h * 2 // 3) != GREEN, 5):
        return "the window killed is still on the screen"

    # With no window Force Quit cannot be chosen, and Log Out… is a row up.
    pick(6, "ret", "ret")
    if not wait_for(lambda: not s.running(), 10):
        return f"Log Out… confirmed left the session running:\n{s.log()}"
    if asked() != ["reboot", "poweroff", "suspend"]:
        return f"the session's commands ran as {asked()}"
    return None


# A config of its own the compositor is given by path, one a shell would
# take apart, with DEMIURGE Settings and the close of a window on two keys.
OWN_CONFIG = "/tmp/the session's own.toml"
SETTINGS_CONFIG = f"# What the suite's session goes by.{CONFIG}" + """
[[keybind]]
mods = ["Super"]
key = "p"
action = "settings"

# The one the window is closed by.
[[keybind]]
mods = ["Super"]
key = "c"
action = "close_window"
"""


# DEMIURGE Settings changes the config the session was given, by the keys,
# in a menu it hangs and by the mouse: Each change is in the file at once,
# its other lines as they were, and the session goes by it, the bar higher
# and the window in the accent it was given. The user's own settings.toml is
# not touched, and cherrypie's config, still where v0.10.0 kept it, stays
# there. Closed by the compositor with a bind that has no key yet, it
# asks before it lets that go. The window is tiled under the bar and in Noto
# Sans, the default font, so its first row's middle is 87 down, as GNOSIS's
# is, and each other's 27 under the one before.
def test_settings_changes_the_config_and_the_session_goes_by_it(g: Guest, s: Session) -> str | None:
    own, old = shlex.quote(OWN_CONFIG), "~/.config/cherrypie"
    s.sh(f"cat > {own} << 'EOF'\n{SETTINGS_CONFIG}EOF")
    s.sh(f"rm -f ~/.config/demiurge/cherrypie.toml; mkdir -p {old} && echo '# As v0.10.0 left it.' > {old}/config.toml")
    s.start(args=f"-c {own}")
    saved = lambda: s.sh(f"cat {own}").stdout  # noqa: E731
    at = lambda x, y: pixel(g.qmp.screendump(), x, y)  # noqa: E731
    row = lambda nth, bar: bar + 87 + 27 * nth  # noqa: E731
    w, h, _ = g.qmp.screendump()
    want = saved()

    # The keys given one after another.
    def keys(*names: str) -> None:
        for name in names:
            g.qmp.keys(name)

    # The config with that one change in it, waited for.
    def becomes(what: str, old: str, new: str) -> None:
        nonlocal want
        if want.count(old) != 1:
            raise Fail(f"{what}: The config holds {old!r} {want.count(old)} times")
        want = want.replace(old, new)
        if not wait_for(lambda: saved() == want, 5, step=0.2):
            g.qmp.screendump()
            raise Fail(f"{what}: The config is\n{saved()}\nand not\n{want}\n{s.log()}")

    g.qmp.keys("meta_l", "p")
    if not wait_for(lambda: at(300, row(0, BAR_HEIGHT)) == ACCENT, 10):
        return f"DEMIURGE Settings does not show, its first row on the accent: {at(300, row(0, BAR_HEIGHT))}\n{s.log()}"

    # The side's second table, the bar's, opened there and the keys taken
    # back to the list: Its height typed over.
    keys("tab", "down", "ret", "tab", "ret")
    g.qmp.typed("50", enter=True)
    becomes("the bar's height typed", f"height = {BAR_HEIGHT}\n", "height = 50\n")
    if not wait_for(lambda: at(w // 2, 46) == BAR, 5):
        return f"the bar is not 50 high once that is saved: {at(w // 2, 46)}\n{s.log()}"

    # Another of its keys gone to by its name, Shift pressed for the
    # underscore in it.
    g.qmp.typed("tag_e", enter=True)
    g.qmp.typed("0000ff", enter=True)
    becomes("a key gone to by its name", 'notification_fg = "#00ffff"\n', 'notification_fg = "#00ffff"\ntag_empty_fg = "#0000ff"\n')

    # Back in the first table a layout, from the menu its row hangs, which
    # opens on the one there is.
    keys("backspace", "down", "ret")
    time.sleep(0.5)
    keys("up", "ret")
    becomes("a layout picked", 'default_layout = "tile"', 'default_layout = "floating"')

    # The fourth row's toggle, pressed where its value is.
    column = round(190 + min(max((w - 190) * 0.4, 170), 380))
    g.qmp.place(column + 18, row(3, 50), w, h)
    g.qmp.click()
    becomes("title_bars pressed", 'tags = ["1", "2", "3"]\n', 'tags = ["1", "2", "3"]\ntitle_bars = true\n')

    # The accent, which the config has no table for: The window's own.
    keys("tab", "home", "down", "down", "ret", "tab", "ret")
    g.qmp.typed("00ff00", enter=True)
    becomes("an accent typed", want, want + '\n[appearance]\naccent = "#00ff00"\n')
    if not wait_for(lambda: at(300, row(0, 50)) == GREEN, 5):
        return f"the window is not in the accent it was given: {at(300, row(0, 50))}"

    # A bind put in, its page open on the key it needs: Not saved, and asked
    # about as the compositor closes the window.
    keys("tab", "home", *["down"] * 11, "ret", "tab", "end", "ret")
    if not wait_for(lambda: at(300, row(1, 50)) == GREEN, 5):
        return f"a new bind did not open on its key: {at(300, row(1, 50))}"
    for answer, stays in (("esc", True), ("ret", False)):
        g.qmp.keys("meta_l", "c")
        if not wait_for(lambda: at(300, row(1, 50)) != GREEN, 5) or not settings_open(s):
            return "closed with a bind that is not finished, it did not ask"
        g.qmp.keys(answer)
        if not wait_for(lambda: settings_open(s) == stays and (not stays or at(300, row(1, 50)) == GREEN), 5):
            return f"asked, and answered with {answer}, it is {'gone' if stays else 'still there'}"
    if saved() != want:
        return f"a bind that is not finished was saved:\n{saved()}"
    if s.sh("cat ~/.config/demiurge/settings.toml").stdout.strip() != CONFIG.strip():
        return "the user's settings.toml was changed in place of the config the session was given"
    if s.sh(f"cat {old}/config.toml && rm -r {old}").stdout != "# As v0.10.0 left it.\n":
        return "cherrypie's config was moved, which cherrypie alone does"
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
    s.start()
    # No ~/Pictures: The action makes the directory it writes into.
    s.sh("rm -rf ~/Pictures")
    s.tile()
    w, h, _ = g.qmp.screendump()
    g.qmp.keys("meta_l", "s")
    if not wait_for(lambda: s.ok("ls ~/Pictures/screenshot-*.png"), 5):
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
    s.start(config=CONFIG + '\n[session]\nscreenshots = "/tmp/shots/deep"\n')
    g.qmp.keys("meta_l", "s")
    if not wait_for(lambda: s.ok("ls /tmp/shots/deep/screenshot-*.png"), 5):
        return f"the screenshot bind wrote nothing into the directory the config names:\n{s.log()}"
    return None


def test_a_display_entry_sets_the_monitors_mode(g: Guest, s: Session) -> str | None:
    s.start(config=CONFIG + '\n[[display]]\nmatch = "virtual"\nmode = "1024x768"\n')
    s.tile()
    w, h, _ = g.qmp.screendump()
    if (w, h) != (1024, 768):
        return f"the head runs at {w}x{h}, not the [[display]] entry's 1024x768:\n{s.log()}"
    return None


class Frame:
    """Where a floating probe of `color` stands: Its 400 by 300 centered below
    the bar, under the 30 rows of its title bar where it is `titled`. The
    pointer is put on its middle, off the title bar's lights, which change
    under it."""

    def __init__(self, g: Guest, color: tuple[int, int, int] = GREEN, titled: bool = True):
        self.g, self.color = g, color
        self.w, self.h, _ = g.qmp.screendump()
        self.x, self.y = (self.w - 400) // 2, BAR_HEIGHT + (self.h - BAR_HEIGHT - (330 if titled else 300)) // 2
        g.qmp.place(self.x + 200, self.y + 150, self.w, self.h)

    def look(self) -> list[tuple[int, int, int]]:
        """What is where a title bar has its close light and its middle, under
        them, and past the last row of a window with no title bar."""
        shot = self.g.qmp.screendump()
        return [pixel(shot, self.x + dx, self.y + dy) for dx, dy in ((18, 15), (200, 10), (200, 40), (200, 315))]

    def worn(self, whole: bool = True) -> bool:
        """Its title bar over it, and under that the window: All its 300 rows
        where it is `whole`."""
        light, bar, under, foot = self.look()
        return red(light) and bar != self.color and under == self.color and (foot == self.color or not whole)

    def bare(self) -> bool:
        light, bar, under, foot = self.look()
        return light == bar == under == self.color != foot

    def press_close(self) -> None:
        self.g.qmp.place(self.x + 18, self.y + 15, self.w, self.h)
        self.g.qmp.click()


def red(p: tuple[int, int, int]) -> bool:
    """A close light's color."""
    return p[0] > 200 and p[1] < 140 and p[2] < 140


def test_a_floating_window_wears_its_title_bar(g: Guest, s: Session) -> str | None:
    s.start(config=TITLED)
    s.client("00ff00", kind="titled")
    frame = Frame(g)
    if not wait_for(frame.worn, 10):
        return f"no title bar over the window: its close light, its middle, the window and its last rows are {frame.look()}\n{s.log()}"
    frame.press_close()
    if not wait_for(lambda: not s.ok("pgrep -x probe"), 5):
        return "the close light did not close the window"
    return None


# A menu of a window under a title bar opens at the pointer that asked for
# it, as one of a bare window does: The bar lowers the window, and its
# popups with it. They sat a bar's height above their anchor.
def test_a_menu_under_a_title_bar_opens_at_the_pointer(g: Guest, s: Session) -> str | None:
    s.start(config=TITLED)
    s.client("00ff00", kind="titled-menu")
    frame = Frame(g)
    if not wait_for(frame.worn, 10):
        return f"no window under a title bar: Its close light, its middle, the window and its last rows are {frame.look()}\n{s.log()}"
    # A press 100 right of and 100 below the window's own corner.
    at = (frame.x + 100, frame.y + 30 + 100)
    g.qmp.place(*at, frame.w, frame.h)
    g.qmp.click()
    if not wait_for(lambda: "popup configured" in s.probe_log(), 5):
        return f"the menu was never configured:\n{s.probe_log()}\n{s.log()}"
    # The menu's 160 by 90 hangs from the pointer: Its last rows are 85
    # below it, and the window shows through just above it.
    low, above = (at[0] + 80, at[1] + 85), (at[0] + 80, at[1] - 10)

    def hung() -> bool:
        shot = g.qmp.screendump()
        return pixel(shot, *low) == MAGENTA and pixel(shot, *above) == GREEN

    if not wait_for(hung, 5):
        shot = g.qmp.screendump()
        return (f"the menu does not hang from the pointer at {at}: {pixel(shot, *low)} 85 below it, {pixel(shot, *above)} above it"
                f"\n{s.probe_log()}")
    return None


# With title bars on, XWayland's floating windows stand under one as the X11
# stack frames them: The bar is drawn over the window with its lights, its
# close light closes the window, and a window asking for no decorations
# through _MOTIF_WM_HINTS has no bar.
def test_a_floating_x11_window_wears_a_title_bar(g: Guest, s: Session) -> str | None:
    s.start(xwayland=True, config=TITLED)
    s.x11_client("0000ff")
    frame = Frame(g, BLUE)
    if not wait_for(frame.worn, 10):
        return f"no title bar over the X11 window: its close light, its middle, the window and its last rows are {frame.look()}\n{s.log()}"
    frame.press_close()
    if not wait_for(lambda: not s.ok("pgrep -x x11-probe"), 5):
        return f"the close light did not close the X11 window:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"

    # One that asks for no decorations: Its own 300 rows centered, no bar.
    s.x11_client("0000ff", kind="bare")
    x, y = frame.x, Frame(g, BLUE, titled=False).y

    def bare() -> bool:
        shot = g.qmp.screendump()
        return (pixel(shot, x + 200, y + 2) == BLUE and pixel(shot, x + 200, y + 297) == BLUE
                and not red(pixel(shot, x + 18, y - 15)) and pixel(shot, x + 200, y - 10) == pixel(shot, x - 20, y - 10))

    if not wait_for(bare, 10):
        shot = g.qmp.screendump()
        return (f"a window asking for no decorations: Its top row {pixel(shot, x + 200, y + 2)}, its last {pixel(shot, x + 200, y + 297)},"
                f" above it {pixel(shot, x + 200, y - 10)} and {pixel(shot, x + 18, y - 15)}\n{s.log()}")

    # A client that takes no request to close is cut off by the close
    # light: Its window destroyed under it, it would run on with none.
    s.sh("pkill -x x11-probe; for i in $(seq 50); do pgrep -x x11-probe >/dev/null || break; sleep 0.1; done")
    s.x11_client("0000ff", kind="deaf")
    if not wait_for(frame.worn, 10):
        return f"no title bar over the window that takes no close request\n{s.log()}"
    frame.press_close()
    if not wait_for(lambda: not s.ok("pgrep -x x11-probe"), 5):
        return f"the close light left a client that takes no close request running:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    return None


# The green window of 400 by 300 that floats under a title bar loses the bar
# to Super+B and takes it again: The window keeps its corner, and what is
# under the bar its size.
def hidden_and_back(g: Guest, s: Session) -> str | None:
    frame = Frame(g)
    for looks, wanting in ((frame.worn, "no title bar over the window"), (frame.bare, "Super+B left the title bar"),
                           (frame.worn, "Super+B again brought no title bar back")):
        # A GTK window is a while in coming.
        if not wait_for(looks, 15):
            return f"{wanting}: its close light, its middle, the window and its last rows are {frame.look()}\n{s.log()}"
        g.qmp.keys("meta_l", "b")
    return None


# Super+B hides the focused window's title bar and brings it back.
def test_super_b_hides_a_title_bar_and_brings_it_back(g: Guest, s: Session) -> str | None:
    s.start(config=TITLED)
    s.client("00ff00", kind="titled")
    return hidden_and_back(g, s)


# A GTK window with no header bar leaves its title bar to the compositor,
# told over KDE's server-decoration, the one GTK reads, that the compositor
# decorates: With title bars off it has none, where it drew its own, and
# with them on it floats under DEMIURGE's, which Super+B hides and brings
# back.
def test_a_gtk_window_leaves_its_title_bar_to_the_compositor(g: Guest, s: Session) -> str | None:
    gtk = f"{WAYLAND} GDK_BACKEND=wayland NO_AT_BRIDGE=1 setsid -f python3 {GTK_WINDOW} 00ff00 > /tmp/gtk.log 2>&1 < /dev/null"
    s.start()
    s.sh(gtk)
    w, h, _ = g.qmp.screendump()
    # Its tile is the screen below the bar, and a bar of GTK's own would lie
    # along the tile's top: Its title in the middle, its buttons at an end.
    top = [(w // 2, BAR_HEIGHT + 4), (w // 2, BAR_HEIGHT + 18), (30, BAR_HEIGHT + 18), (w - 30, BAR_HEIGHT + 18)]

    def plain() -> bool:
        shot = g.qmp.screendump()
        return all(pixel(shot, *at) == GREEN for at in top) and pixel(shot, w // 2, h - 10) == GREEN

    if not wait_for(plain, 20):
        shot = g.qmp.screendump()
        return (f"a GTK window with no header bar drew a bar of its own, or never mapped: Along its tile's top"
                f" {[pixel(shot, *at) for at in top]}, at its foot {pixel(shot, w // 2, h - 10)}"
                f"\n{s.probe_log('/tmp/gtk.log')}\n{s.log()}")

    s.start(config=TITLED)
    s.sh(gtk)
    return hidden_and_back(g, s)


# The config saved is applied to the session it runs. A bind it adds acts,
# and the bar takes its new height with the tile under it; one that does
# not load changes nothing and is said so; a config renamed into place, as
# an editor saves, is applied as one written in place is; and title bars
# come to a floating window that asked for the compositor's, and go again.
def test_a_config_saved_is_applied_to_the_running_session(g: Guest, s: Session) -> str | None:
    s.start()
    s.tile()
    w, h, _ = g.qmp.screendump()
    # The window's under a bar of 30 pixels, the bar's under one of 60.
    below = (w // 3, BAR_HEIGHT + 15)
    at = lambda: pixel(g.qmp.screendump(), *below)  # noqa: E731

    s.sh("rm -f /tmp/reload-bind")
    g.qmp.keys("meta_l", "f9")
    time.sleep(0.5)
    if s.ok("test -e /tmp/reload-bind"):
        return "a bind the config does not hold yet acted"
    taller = (CONFIG.replace(f"height = {BAR_HEIGHT}", "height = 60")
              + '\n[[keybind]]\nmods = ["Super"]\nkey = "F9"\naction = "spawn"\nargs = "touch /tmp/reload-bind"\n')
    s.configure(taller)
    if not wait_for(lambda: at() == BAR, 5):
        return f"the bar did not take the height a save gave it: {at()} under it\n{s.log()}"
    if pixel(g.qmp.screendump(), w // 3, 60 + 15) != GREEN:
        return "the tile did not go under the taller bar"
    g.qmp.keys("meta_l", "f9")
    if not wait_for(lambda: s.ok("test -e /tmp/reload-bind"), 5):
        return f"a bind the saved config adds does not act:\n{s.log()}"

    s.configure("[general]\ntags = []")
    if not wait_for(lambda: len(s.logged("config not reloaded")) == 1, 5):
        return f"a config that does not load was not said to be left out:\n{s.log()}"
    if at() != BAR:
        return "a config that does not load changed the bar"

    s.configure(CONFIG, renamed=True)
    if not wait_for(lambda: at() == GREEN, 5):
        return f"a config renamed into place was not applied: {at()} under the bar\n{s.log()}"

    # A floating window that asks for the compositor's title bar wears one
    # from the save on, which takes its rows from the window's 300.
    s.start(config=FLOATING)
    s.client("00ff00", kind="titled")
    frame = Frame(g, titled=False)
    for looks, wanting, then in ((frame.bare, "the floating window never showed bare", TITLED),
                                 (lambda: frame.worn(whole=False), "title bars did not come with the save", FLOATING),
                                 (frame.bare, "title bars did not go with the save", CONFIG)):
        if not wait_for(looks, 10):
            return f"{wanting}: its close light, its middle, the window and its last rows are {frame.look()}\n{s.log()}"
        s.configure(then)
    return None


def test_alt_tab_shows_the_windows_while_held(g: Guest, s: Session) -> str | None:
    def two_windows(config: str) -> tuple[int, int] | str:
        s.start(config=config)
        s.client("00ff00", "/tmp/probe-a.log")
        s.client("0000ff", "/tmp/probe-b.log")
        w, h, _ = g.qmp.screendump()
        tiled = lambda: {pixel(g.qmp.screendump(), x, h * 2 // 3) for x in (w // 4, w * 3 // 4)} == {GREEN, BLUE}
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
    shown = wait_for(lambda: pixel(g.qmp.screendump(), *corner) == BAR, 5)
    shot = g.qmp.screendump()
    thumbs = {pixel(shot, *c) for c in centers}
    g.qmp.hold("alt", False)
    if not shown:
        return f"no overlay while Alt was held: {pixel(shot, *corner)}\n{s.log()}"
    if thumbs != {GREEN, BLUE}:
        return f"the overlay's tiles show {thumbs}, not the two windows"

    # Each window's outline lies against its thumbnail and not around its
    # tile: Two pixels of the accent on the chosen one, the second, and one
    # pixel that is neither the accent nor the panel on the other.
    def beside(tile: int) -> list[tuple[int, int, int]]:
        cx, cy = centers[tile]
        edge = min(x for x in range(cx - 120, cx + 1) if pixel(shot, x, cy) == pixel(shot, cx, cy))
        return [pixel(shot, edge - out, cy) for out in (1, 2, 3)]

    if beside(1) != [ACCENT, ACCENT, BAR]:
        return f"the chosen window's outline is not two pixels of the accent against its thumbnail: {beside(1)}"
    if beside(0)[0] in (ACCENT, BAR) or beside(0)[1:] != [BAR, BAR]:
        return f"the other window's outline is not one pixel against its thumbnail: {beside(0)}"
    if not wait_for(lambda: pixel(g.qmp.screendump(), *corner) != BAR, 5):
        return "the overlay stayed after Alt was let go"

    # A minimized window is in the overlay too, after the one left on the
    # screen and dim, 0.4 of itself over black. Alt let go with the cycle on
    # it brings it back.
    sides = lambda: {pixel(g.qmp.screendump(), x, h * 2 // 3) for x in (w // 4, w * 3 // 4)}  # noqa: E731
    g.qmp.keys("meta_l", "m")
    if not wait_for(lambda: sides() in ({GREEN}, {BLUE}), 5):
        return f"Super+M left the screen showing {sides()}:\n{s.log()}"
    left = sides().pop()
    gone = BLUE if left == GREEN else GREEN
    dim = tuple(round(c * 0.4) for c in gone)
    g.qmp.hold("alt", True)
    g.qmp.keys("tab")
    shown = wait_for(lambda: pixel(g.qmp.screendump(), *corner) == BAR, 5)
    shot = g.qmp.screendump()
    thumbs = [pixel(shot, *c) for c in centers]
    g.qmp.hold("alt", False)
    if not shown:
        return f"no overlay over a minimized window while Alt was held:\n{s.log()}"
    if thumbs[0] != left or any(abs(a - b) > 8 for a, b in zip(thumbs[1], dim)):
        return f"the overlay's tiles show {thumbs}, not {left} and then {gone} dim, {dim}"
    if not wait_for(lambda: sides() == {GREEN, BLUE}, 5):
        return f"the minimized window Alt+Tab ended on did not come back: {sides()}\n{s.log()}"

    got = two_windows(CONFIG.replace('default_layout = "tile"', 'default_layout = "tile"\nalt_tab_preview = false'))
    if isinstance(got, str):
        return got
    g.qmp.hold("alt", True)
    g.qmp.keys("tab")
    time.sleep(1)
    drawn_off = pixel(g.qmp.screendump(), *corner) == BAR
    g.qmp.hold("alt", False)
    if drawn_off:
        return "an overlay was drawn with alt_tab_preview off"
    return None


# A device unplugged is nobody's input, and leaves it dark. A VT come back to
# brings every device back, and the session that went dark behind another one is
# drawn with no key pressed.
def test_an_idle_session_blanks_powers_off_and_wakes(g: Guest, s: Session) -> str | None:
    spare = "grep -q 'QEMU USB Keyboard' /proc/bus/input/devices"
    g.qmp.call("device_add", driver="usb-kbd", bus="xhci.0", id="spare")
    if not wait_for(lambda: s.ok(spare), 10) or not s.ok("udevadm settle"):
        return "the guest never had the keyboard plugged in"
    s.start(config=CONFIG + "\n[input.idle]\nscreensaver_seconds = 2\ndpms_off_seconds = 4\n")
    s.client("00ff00")
    w, h, _ = g.qmp.screendump()
    # The pointer beside the middle before the session idles, wherever the
    # test before left it, so the one placement that wakes the monitor is a
    # motion: The guest's kernel drops a placement at the coordinates it
    # holds. Two placements sent together would not do. The guest suspends
    # an idle USB tablet (udev's hwdb marks QEMU's for autosuspend), and
    # QEMU keeps only the last of the placements that wait on its resume.
    g.qmp.place(w // 2 - 40, h // 2, w, h)
    black = lambda: all(pixel(g.qmp.screendump(), *p) == BLACK for p in ((w // 2, 2), (w // 3, h * 2 // 3)))
    if not wait_for(black, 6):
        return f"the idle session never blanked:\n{s.log()}"
    if not wait_for(lambda: "idle; outputs off" in s.log(), 6):
        return f"the idle session never powered its monitor off:\n{s.log()}"

    g.qmp.call("device_del", id="spare")
    if not wait_for(lambda: not s.ok(spare), 10):
        return "the guest has the keyboard still"
    # Lit, it would have blanked again by the end of this.
    time.sleep(3)
    if len(s.logged("idle; blanking")) != 1:
        return f"a keyboard unplugged lit the idle session's monitor:\n{s.log()}"

    g.qmp.place(w // 2, h // 2, w, h)
    if not wait_for(lambda: drawn(g) is None, 2, step=0.2):
        return f"a pointer motion did not bring the monitor back: {drawn(g)}\n{s.log()}"

    home = s.active_vt()
    away = "tty3" if home != "tty3" else "tty4"
    g.qmp.keys("ctrl", "alt", f"f{away[3:]}")
    if not wait_for(lambda: s.active_vt() == away and len(s.logged("idle; blanking")) == 2, 10):
        return f"the session did not idle with {s.active_vt()} in front of it:\n{s.log()}"
    g.qmp.keys("ctrl", "alt", f"f{home[3:]}")
    if not wait_for(lambda: s.active_vt() == home, 10):
        return f"Ctrl+Alt+F{home[3:]} left the VT at {s.active_vt()}"
    if not wait_for(lambda: drawn(g) is None, 2, step=0.2):
        return f"the session blanked behind {away} is not drawn with its VT back: {drawn(g)}\n{s.log()}"
    return None


def test_the_bar_clock_shows_every_second(g: Guest, s: Session) -> str | None:
    s.start()
    w, _, _ = g.qmp.screendump()
    last, changes, samples = None, [], []
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        w, _, rgb = g.qmp.screendump()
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
    s.start(xwayland=True)

    def rss() -> int:
        out = s.sh("grep '^VmRSS:' /proc/$(pgrep -x demiurge)/status").stdout.split()
        return int(out[1])

    # Each shown for a moment, once the session has said it mapped it.
    def churn(n: int) -> None:
        shown = s.mapped()
        s.sh(f"for k in $(seq {shown + 1} {shown + n}); do DISPLAY={s.x11_display()} x11-probe color 0000ff > /dev/null 2>&1 &"
             " for i in $(seq 50); do [ $(grep -c 'toplevel mapped' /tmp/demiurge.log) -ge $k ] && break; sleep 0.1; done;"
             " sleep 0.3; kill $!; wait $!; done; sleep 0.5", timeout=300)
        if s.mapped() != shown + n:
            raise Fail(f"of {n} X11 windows {s.mapped() - shown} were mapped:\n{s.log()}")

    churn(15)
    before = rss()
    churn(30)
    grown = rss() - before
    log("INFO", f"  30 X11 windows mapped and closed grew the compositor by {grown} KiB")
    if grown > 20_000:
        return f"30 X11 windows mapped and closed grew the compositor by {grown} KiB"
    return None


# The idle session's whole cost: Every thread of the compositor, a client
# showing, its voluntary wakeups over five seconds.
def test_an_idle_session_stays_under_its_wakeup_budget(g: Guest, s: Session) -> str | None:
    s.start()
    s.tile()

    def wakeups() -> int:
        out = s.sh("grep -h '^voluntary_ctxt_switches:' /proc/$(pgrep -x demiurge)/task/*/status").stdout
        return sum(int(line.split()[1]) for line in out.splitlines())

    time.sleep(2)
    before = wakeups()
    time.sleep(5)
    woke = wakeups() - before
    log("INFO", f"  the idle compositor woke {woke} times in 5 s")
    # Its clock alone wakes it five times, and it was read at 86.
    if not 5 <= woke <= 120:
        return f"the idle compositor woke {woke} times in 5 s"
    return None


# cherrypie places demiurge's windows with nothing of X11 anywhere:
# XWayland is off, the Wayland cherrypie serves its API on the compositor's
# own socket name, and its rule sends probe's window to tag 2, out of
# sight. demiurge had reached cherrypie only through XWayland's display.
def test_the_wayland_cherrypie_places_a_window_with_no_xwayland(g: Guest, s: Session) -> str | None:
    s.sh("cat > /tmp/cherrypie.toml << 'EOF'\n[[rule]]\nclass = \"probe\"\nworkspace = 2\nEOF")
    s.start(config=TAGS + '\n[startup]\ncommands = ["cherrypie --config /tmp/cherrypie.toml"]\n')
    if not wait_for(lambda: s.ok(f"test -S {RUNTIME}/cherrypie-wayland_1.sock"), 10):
        return "cherrypie never served its API on the compositor's socket name:\n" + s.log()
    if s.ok("pgrep -x Xwayland"):
        return "XWayland ran"
    s.client("00ff00")
    if not wait_for(lambda: occupied_drawn(g), 10, step=0.2):
        return f"cherrypie's rule never put the window on tag 2:\n{s.log()}"
    if drawn(g) is None:
        return "the window showed on tag 1, where cherrypie's rule did not put it"
    return None


# A tag's look follows its windows at once, with nothing else behind it:
# The clock shows minutes, no window shows to put a title in the bar, and a
# window maps onto tag 2, out of sight, three seconds in. Only tag 2's
# occupied mark changes.
def test_a_window_mapped_on_a_hidden_tag_marks_it_at_once(g: Guest, s: Session) -> str | None:
    s.start(config=TAGS + """
[[startup.spawn]]
cmd = "sh -c 'sleep 3; exec probe color 00ff00'"
class = "probe"
tag = "2"
""")
    time.sleep(1)
    if occupied_drawn(g):
        return "a tag was drawn occupied before any window mapped"
    if not wait_for(lambda: occupied_drawn(g), 8, step=0.1):
        return f"tag 2 was not drawn occupied once its window mapped:\n{s.log()}"
    return None


def test_an_x11_window_tiles_and_takes_the_keyboard(g: Guest, s: Session) -> str | None:
    s.start(xwayland=True)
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
    w, h, _ = g.qmp.screendump()
    sides = {(w // 8, h // 2): GREEN, (w * 7 // 8, h // 2): BLUE}
    if not wait_for(lambda: all(pixel(g.qmp.screendump(), *p) == c for p, c in sides.items()), 10):
        return f"not tiled side by side: {[pixel(g.qmp.screendump(), *p) for p in sides]}\n{s.probe_log(x11)}"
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
    s.start(xwayland=True, config=FLOATING)
    x11 = "/tmp/x11.log"
    s.x11_client("ff00ff", x11, kind="corner")
    w, h, _ = g.qmp.screendump()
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
    s.start(xwayland=True, config=CONFIG + VIEW_TAGS)
    s.tile()
    x11 = "/tmp/x11.log"
    s.x11_client("ff00ff", x11, kind="withdraw")
    if not wait_for(lambda: "focus in" in s.probe_log(x11), 10):
        return f"the X11 window never got the keyboard:\n{s.probe_log(x11)}\n{s.log()}"
    w, h, _ = g.qmp.screendump()
    sides = {(w // 8, h // 2): GREEN, (w * 7 // 8, h // 2): MAGENTA}

    def tiled() -> bool:
        shot = g.qmp.screendump()
        return all(pixel(shot, *p) == c for p, c in sides.items())

    if not wait_for(tiled, 10):
        return f"not tiled side by side: {[pixel(g.qmp.screendump(), *p) for p in sides]}\n{s.log()}"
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
        return f"the window mapped again did not tile: {[pixel(g.qmp.screendump(), *p) for p in sides]}\n{s.log()}"
    return None


def test_an_x11_game_asking_fullscreen_fills_the_screen(g: Guest, s: Session) -> str | None:
    s.start(xwayland=True)
    s.x11_client("ff00ff", kind="fullscreen")
    w, h, _ = g.qmp.screendump()
    if not wait_for(lambda: f"configure 0 0 {w} {h}" in s.probe_log("/tmp/x11.log"), 10):
        return f"the window was never configured to the whole {w}x{h} screen:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    covered = [(w // 2, 2), (w // 3, h * 2 // 3), (w - 2, h - 2)]
    if not wait_for(lambda: all(pixel(g.qmp.screendump(), *p) == MAGENTA for p in covered), 10):
        return f"the fullscreen window does not cover the screen and the bar: {[pixel(g.qmp.screendump(), *p) for p in covered]}"
    return None


# An X11 window that grows to its monitor's size is fullscreen on it, though
# it never asks for the state, as a game does that opens small and resizes
# itself: Halls of Torment grew from where it was centered and ran off the
# screen. Asking for another size, it is a window again, under the bar.
def test_an_x11_window_grown_to_its_monitors_size_covers_the_monitor(g: Guest, s: Session) -> str | None:
    s.start(xwayland=True, config=FLOATING)
    s.x11_client("ff00ff", kind="grow")
    w, h, _ = g.qmp.screendump()
    # It opens at its own size, centered in the work area below the bar.
    opened = f"configure {(w - 400) // 2} {BAR_HEIGHT + (h - BAR_HEIGHT - 300) // 2} 400 300"
    if not wait_for(lambda: opened in s.probe_log("/tmp/x11.log"), 10):
        return f"the floating X11 window did not open centered below the bar ({opened}):\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    if not wait_for(lambda: f"configure 0 0 {w} {h}" in s.probe_log("/tmp/x11.log"), 10):
        return f"the window grown to {w}x{h} was never put at the monitor's corner:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    covered = [(w // 2, 2), (2, h // 2), (w - 3, h - 3)]
    if not wait_for(lambda: all(pixel(g.qmp.screendump(), *p) == MAGENTA for p in covered), 10):
        return f"the grown window does not cover the monitor and its bar: {[pixel(g.qmp.screendump(), *p) for p in covered]}"
    g.qmp.keys("a")
    if not wait_for(lambda: re.search(r"configure -?\d+ -?\d+ 640 480", s.probe_log("/tmp/x11.log")) is not None, 10):
        return f"asking for another size did not take the window out of fullscreen:\n{s.probe_log('/tmp/x11.log')}"
    if not wait_for(lambda: pixel(g.qmp.screendump(), w - 3, 2) == BAR, 5):
        return f"the bar did not come back over a window out of fullscreen: {pixel(g.qmp.screendump(), w - 3, 2)}"
    return None


def gtk_reads(s: Session) -> dict[str, str]:
    """The desktop's settings as a GTK 3 application on X11 reads them from
    XSETTINGS: The names and values tests/qemu/gtk_settings.py prints, none
    where GTK opened no display (what it said is in /tmp/gtk_settings.err)."""
    out = s.sh(f"DISPLAY={s.x11_display()} GDK_BACKEND=x11 NO_AT_BRIDGE=1 python3 {GTK_SETTINGS} 2> /tmp/gtk_settings.err").stdout
    return dict(line.split("=", 1) for line in out.splitlines() if "=" in line)


# What DEMIURGE hands X11 applications is read by one of them, GTK 3's own
# XSETTINGS client, which honors the byte order the manager names: A look
# for a name's bytes in the property passed over a manager that named the
# wrong one, whose settings no toolkit read.
def test_gtk_on_x11_reads_the_desktops_settings(g: Guest, s: Session) -> str | None:
    """GTK 3 on X11 reads the font, the cursor's theme and size, the GTK and
    icon themes and the font DPI the config names, and draws its text at
    that DPI. Saved with another font and cursor and with no theme and no
    DPI, it reads the new ones, its own theme and icon theme where the
    config named one, and no DPI."""
    named = ('\n[font]\ndefault = "DejaVu Sans 13"\n\n[cursor]\ntheme = "Adwaita"\nsize = 32\n'
             '\n[appearance]\ngtk_theme = "HighContrast"\nicon_theme = "hicolor"\n'
             '\n[[display]]\nmatch = "Virtual-1"\ndpi = 138\n')
    plain = '\n[font]\ndefault = "DejaVu Sans 11"\n\n[cursor]\ntheme = "default"\nsize = 24\n'
    s.start(xwayland=True, config=CONFIG + named)

    def said() -> str:
        return f"{s.sh('cat /tmp/gtk_settings.err').stdout}\n{s.log()}"

    want = {"gtk-font-name": "DejaVu Sans 13", "gtk-cursor-theme-name": "Adwaita", "gtk-cursor-theme-size": "32",
            "gtk-theme-name": "HighContrast", "gtk-icon-theme-name": "hicolor", "gtk-xft-dpi": str(138 * 1024),
            "resolution": "138.0"}
    if not wait_for(lambda: gtk_reads(s) == want, 10):
        return f"GTK on X11 reads {gtk_reads(s)} where the config names {want}\n{said()}"

    # Neither theme named now, nor a DPI: Each goes back to GTK's own, the
    # theme and the icon theme by name and the DPI as -1, GTK's word for
    # none, at which it draws text at a resolution of its own.
    s.configure(CONFIG + plain)
    want = {"gtk-font-name": "DejaVu Sans 11", "gtk-cursor-theme-name": "default", "gtk-cursor-theme-size": "24",
            "gtk-theme-name": "Adwaita", "gtk-icon-theme-name": "Adwaita", "gtk-xft-dpi": "-1"}

    def handed_back() -> bool:
        reads = gtk_reads(s)
        resolution = reads.pop("resolution", "")
        return reads == want and resolution.startswith("-")

    if not wait_for(handed_back, 10):
        return f"GTK on X11 reads {gtk_reads(s)} where the config saved names {want} and no resolution\n{said()}"
    return None


def test_an_x11_games_mode_change_is_emulated_on_its_surface(g: Guest, s: Session) -> str | None:
    """An X11 game setting 800x600 through RandR has XWayland emulate the
    mode: Its 800x600 window, at the output's origin, is scaled through a
    viewport to fill the 1280x800 screen, and the output keeps its mode."""
    s.start(xwayland=True)
    w, h, _ = g.qmp.screendump()
    s.x11_client("ff00ff", kind="mode")
    if not wait_for(lambda: "mode 800x600 set" in s.probe_log("/tmp/x11.log"), 10):
        return f"the mode was never set:\n{s.probe_log('/tmp/x11.log')}\n{s.log()}"
    covered = [(2, 2), (w // 2, h // 2 + 40), (w - 2, h - 2)]
    if not wait_for(lambda: all(pixel(g.qmp.screendump(), *p) == MAGENTA for p in covered), 10):
        return f"the 800x600 window does not fill the screen: {[pixel(g.qmp.screendump(), *p) for p in covered]}"
    sw, sh, _ = g.qmp.screendump()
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
    s.start()
    s.tile()
    w, h, _ = g.qmp.screendump()
    wayland = f"{ENV} WAYLAND_DISPLAY=wayland-1"

    def medusa(d: str, *args: str) -> None:
        s.sh(f"rm -rf {d} && mkdir -p {d} && {wayland} setsid -f medusa {' '.join(args)} -p {d}"
             f" > {d}.log 2>&1 < /dev/null")

    def at(x: int, y: int) -> tuple[int, int, int]:
        return pixel(g.qmp.screendump(), x, y)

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
    if not wait_for(lambda: not s.ok("pgrep -x medusa"), 10):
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
    if not wait_for(lambda: s.ok("ls /tmp/medusa-copy/medusa-*.png"), 10):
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
    screen = g.qmp.screendump()
    points = [(w // 2, 2), left, corner, (w * 3 // 4, h // 3)]
    wrong = {p: (tuple(rows[p[1]][p[0] * bpp:p[0] * bpp + 3]), pixel(screen, *p)) for p in points}
    wrong = {p: c for p, c in wrong.items() if c[0] != c[1]}
    if wrong:
        return f"medusa full differs from the screen (written, shown): {wrong}"
    return None


class Gnosis:
    """GNOSIS in a session of its own, tiled under the bar and in Noto Sans,
    the default font: Its rows are 27 apart, the first's middle 87 down. Its
    home is what `made`, a line of shell run there, puts in it; its config
    has the list's ground cyan and an opener that links what it is given into
    a folder of the test's, and `config` goes on from the [gnosis] table."""

    HOME, OPENED, LOG = "/tmp/gnosis-home", "/tmp/gnosis-opened", "/tmp/gnosis.log"

    def __init__(self, g: Guest, s: Session, made: str, config: str = "", opens: str = HOME, env: str = "", session: str = CONFIG):
        self.g, self.s = g, s
        s.start(config=session)
        s.sh(f"rm -rf {self.HOME} {self.OPENED}; mkdir -p {self.HOME} {self.OPENED} && cd {self.HOME} && {made}")
        self.configure(config)
        s.sh(f"cd {self.HOME} && {WAYLAND} HOME={self.HOME} {env} setsid -f gnosis {opens} > {self.LOG} 2>&1 < /dev/null")
        if not wait_for(s.mapped, 10):
            raise Fail(f"GNOSIS never mapped:\n{self.said()}\n{s.log()}")
        self.w, self.h, _ = g.qmp.screendump()
        if not wait_for(lambda: self.at(self.w * 2 // 3, self.h * 2 // 3) == CYAN, 5):
            raise Fail(f"GNOSIS's window does not show:\n{self.said()}\n{s.log()}")
        time.sleep(0.5)

    def configure(self, config: str, renamed: bool = False) -> None:
        self.s.save(f"{self.HOME}/.config/demiurge/settings.toml",
                    f'[bar]\nbg = "#00ffff"\n\n[gnosis]\nopener = "ln -s -t {self.OPENED}"\n{config}', renamed)

    def said(self) -> str:
        return self.s.probe_log(self.LOG)

    def at(self, x: int, y: int) -> tuple[int, int, int]:
        return pixel(self.g.qmp.screendump(), x, y)

    def row(self, n: int) -> int:
        """The middle of the list's row `n`, down the screen."""
        return BAR_HEIGHT + 87 + 27 * n

    def selected(self, n: int) -> bool:
        """Whether row `n` lies on a bar of the accent, which begins left of
        its name."""
        shot = self.g.qmp.screendump()
        return any(pixel(shot, x, self.row(n)) == ACCENT for x in range(199, 204))

    def press(self, *keys: str) -> None:
        """The keys one after another."""
        for key in keys:
            self.g.qmp.keys(key)
            time.sleep(0.15)

    def click(self, x: int, y: int, button: str = "left") -> None:
        self.g.qmp.place(x, y, self.w, self.h)
        time.sleep(0.2)
        self.g.qmp.click(button)

    def drag(self, x1: int, y1: int, x2: int, y2: int) -> None:
        """The button pressed at one point and the pointer taken to another in
        steps, the button held there: The press selects the row under it,
        which the window draws before the pointer moves."""
        self.g.qmp.place(x1, y1, self.w, self.h)
        time.sleep(0.3)
        self.g.qmp.button("left", True)
        time.sleep(0.4)
        for step in range(1, 9):
            self.g.qmp.place(x1 + (x2 - x1) * step // 8, y1 + (y2 - y1) * step // 8, self.w, self.h)
            time.sleep(0.08)
        time.sleep(0.3)

    def drop(self) -> None:
        self.g.qmp.button("left", False)

    def given(self, name: str) -> bool:
        """Whether the opener was given `name` since it was last asked, and
        nothing else."""
        ok = wait_for(lambda: self.s.ok(f"test -L {self.OPENED}/{name}"), 5)
        alone = self.s.sh(f"ls {self.OPENED}").stdout.split() == [name]
        self.s.sh(f"rm -f {self.OPENED}/*")
        return ok and alone

    def asked(self) -> bool:
        """Whether a question's sheet comes: It hangs from under the window's
        strip, in its middle, its answers set from its right, 122 down, and
        the one chosen, its last, on the accent. Left of its answers the sheet
        is its own ground, where a selected row's bar would be the accent."""
        def chosen() -> bool:
            shot = self.g.qmp.screendump()
            on_sheet = pixel(shot, self.w // 2 - 200, BAR_HEIGHT + 122) != ACCENT
            return on_sheet and any(pixel(shot, x, BAR_HEIGHT + 122) == ACCENT for x in range(self.w // 2 + 190, self.w // 2 + 208))
        return wait_for(chosen, 5)

    def told(self, right: bool = False) -> int:
        """The ink of the status bar, under the last of the list's ground: Of
        its left half, where it counts what is listed and selected, or of its
        right, where it says what was done or could not be."""
        shot = self.g.qmp.screendump()
        down = [y for y in range(self.h) if pixel(shot, self.w // 2, y) == CYAN]
        across = range(self.w // 2, self.w) if right else range(self.w // 2)
        seen = Counter(pixel(shot, x, y) for y in range(down[-1] + 3, down[-1] + 25) for x in across) if down else Counter()
        return seen.total() - max(seen.values(), default=0)

    # The files of its home, by their paths there.
    def text(self, path: str) -> str:
        return self.s.sh(f"cat '{self.HOME}/{path}' 2>/dev/null").stdout.strip()

    def there(self, path: str) -> bool:
        return self.s.ok(f"test -e '{self.HOME}/{path}'")

    def folder(self, path: str) -> bool:
        return self.s.ok(f"test -d '{self.HOME}/{path}'")

    def listed(self, path: str = "") -> list[str]:
        return self.s.sh(f"ls -A '{self.HOME}/{path}' 2>/dev/null").stdout.splitlines()

    def paste(self, mime: str) -> str:
        """What the clipboard holds, as another program is given it."""
        return self.s.sh(f"{WAYLAND} timeout 5 wl-paste -n -t {mime}").stdout


# GNOSIS answers Explorer's keys, which move its cursor and open what it is
# on, a folder gone into and come back from; what is typed in its search is
# what it lists; a press on a row selects it and a second opens it; a letter
# goes to the name it begins; with Ctrl the cursor moves alone and Space puts
# its row in; a band dragged over rows selects them; a path typed in the
# address takes the place of the one there; and a crumb of the address,
# pressed, is the folder gone to.
def test_gnosis_answers_explorers_keys_and_the_mouse(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, "mkdir box && echo one > a.txt && echo two > b.txt && echo in > box/inner.txt && touch box/two_a.txt box/two_b.txt")

    # The listing: box, a.txt, b.txt. Down twice is a.txt, End b.txt.
    d.press("down", "down", "ret")
    if not d.given("a.txt"):
        return f"Down, Down and Enter did not open the second row:\n{d.said()}"
    d.press("end", "ret")
    if not d.given("b.txt"):
        return f"End and Enter did not open the last row:\n{d.said()}"
    # Home and Enter go into the folder, to its first row; what is typed
    # there goes to the name it begins, Shift pressed for its underscore and
    # all; Backspace comes back.
    d.press("home", "ret")
    time.sleep(0.5)
    d.press("down", "ret")
    if not d.given("inner.txt"):
        return f"Home and Enter did not go into the folder:\n{d.said()}"
    g.qmp.typed("two_b")
    d.press("ret")
    if not d.given("two_b.txt"):
        return f"two_b did not go to the name it begins:\n{d.said()}"
    d.press("backspace")
    time.sleep(0.5)

    # Ctrl+F: What is typed is what is listed, and Down goes into it.
    g.qmp.keys("ctrl", "f")
    g.qmp.typed("b.t")
    time.sleep(0.3)
    d.press("down", "ret")
    if not d.given("b.txt"):
        return f"the search did not leave the one file it names:\n{d.said()}"
    d.press("esc", "esc")
    time.sleep(0.3)

    # Two presses on the second row open a.txt.
    d.click(d.w // 2, d.row(1))
    g.qmp.click()
    if not d.given("a.txt"):
        return f"two presses on the second row did not open it:\n{d.said()}"

    # A letter is how a name begins: From a.txt, b goes on to b.txt, and
    # after a pause a comes around the end to a.txt.
    d.press("b", "ret")
    if not d.given("b.txt"):
        return f"b did not go to the name it begins:\n{d.said()}"
    time.sleep(1.2)
    d.press("a", "ret")
    if not d.given("a.txt"):
        return f"a did not come around to the name it begins:\n{d.said()}"

    def bars(*selected: bool) -> bool:
        return wait_for(lambda: tuple(d.selected(n) for n in range(3)) == selected, 5)

    # a.txt is selected alone. With Ctrl the cursor goes down and selects
    # nothing; Space with Ctrl puts its row in, and Enter opens that row.
    if not bars(False, True, False):
        return f"the row the letter went to is not the one selected: {[d.selected(n) for n in range(3)]}"
    g.qmp.keys("ctrl", "down")
    time.sleep(0.3)
    if not bars(False, True, False):
        return f"Ctrl+Down changed what is selected: {[d.selected(n) for n in range(3)]}"
    g.qmp.keys("ctrl", "spc")
    if not bars(False, True, True):
        return f"Ctrl+Space did not put the cursor's row in: {[d.selected(n) for n in range(3)]}"
    d.press("ret")
    if not d.given("b.txt"):
        return f"Ctrl+Down did not move the cursor to the third row:\n{d.said()}"

    # A band from below the last row, dragged up over the first: A press
    # there lets the selection go, and the band selects every row it
    # covers, the cursor on the row it ends on.
    g.qmp.place(d.w // 2, BAR_HEIGHT + 300, d.w, d.h)
    time.sleep(0.1)
    g.qmp.button("left", True)
    if not bars(False, False, False):
        d.drop()
        return f"a press below the last row did not let the selection go: {[d.selected(n) for n in range(3)]}"
    for y in (260, 200, 141, 114, 87):
        g.qmp.place(d.w // 2 + 80, BAR_HEIGHT + y, d.w, d.h)
        time.sleep(0.1)
    ok = bars(True, True, True)
    d.drop()
    if not ok:
        return f"a band dragged over the rows did not select them: {[d.selected(n) for n in range(3)]}\n{d.said()}"
    # Down from the first row, where the band ended, is the second.
    d.press("down", "ret")
    if not d.given("a.txt"):
        return f"the cursor is not on the row the band ended on:\n{d.said()}"

    # Ctrl+L: The path is selected whole, so what is typed takes its place.
    g.qmp.keys("ctrl", "l")
    g.qmp.typed(f"{d.HOME}/box")
    d.press("ret")
    time.sleep(0.5)
    d.press("down", "ret")
    if not d.given("inner.txt"):
        return f"a path typed in the address did not take the place of the one there:\n{d.said()}"

    # The address is the folder's crumbs, from the place it is under: Home,
    # then box. The first begins a little into the address, which follows
    # the three buttons; pressed, it is the folder gone to.
    d.click(125, BAR_HEIGHT + 23)
    time.sleep(0.5)
    d.press("down", "down", "ret")
    if not d.given("a.txt"):
        return f"a press on the first crumb did not go to the folder it names:\n{d.said()}"
    return None


# GNOSIS at work on files: What it copies and cuts goes on the system's
# clipboard as files, a paste brings its own and another program's, a name
# taken and a removal for good are asked on a sheet, and Delete moves to the
# trash. Told by what is then on the disk.
def test_gnosis_works_on_files(g: Guest, s: Session) -> str | None:
    far, trash = "/tmp/gnosis-far", ".local/share/Trash"
    d = Gnosis(g, s, f"rm -rf {far} && mkdir box {far} && echo one > one.txt && echo kept > kept.txt && echo gone > gone.txt"
                     f" && echo boxed > box/one.txt && echo far > {far}/far.txt")
    copied_files = "x-special/gnome-copied-files"

    # The listing: box, gone.txt, kept.txt, one.txt. The last, copied.
    d.press("end")
    g.qmp.keys("ctrl", "c")
    if not wait_for(lambda: d.paste("text/uri-list").strip() == f"file://{d.HOME}/one.txt", 10):
        return f"a copy did not reach the clipboard as its file: {d.paste('text/uri-list')!r}\n{d.said()}"
    if d.paste(copied_files) != f"copy\nfile://{d.HOME}/one.txt":
        return f"the clipboard does not say the file was copied: {d.paste(copied_files)!r}"

    # Pasted into the folder, where its name is taken: Asked, and nothing
    # done until it is answered. Return keeps both.
    d.press("home", "ret")
    time.sleep(0.5)
    g.qmp.keys("ctrl", "v")
    if not d.asked():
        return f"a paste onto a name taken was not asked about:\n{d.said()}"
    if d.listed("box") != ["one.txt"] or d.text("box/one.txt") != "boxed":
        return f"a paste did something before it was answered: {d.listed('box')}"
    d.press("ret")
    if not wait_for(lambda: d.text("box/one copy.txt") == "one", 5) or d.text("box/one.txt") != "boxed":
        return f"Return did not keep both: {d.listed('box')}\n{d.said()}"
    # Asked again, the answer beside it, to its left, replaces.
    g.qmp.keys("ctrl", "v")
    if not d.asked():
        return f"a second paste onto the name was not asked about:\n{d.said()}"
    d.press("left", "ret")
    if not wait_for(lambda: d.text("box/one.txt") == "one", 5):
        return f"Left and Return did not replace what was there: {d.text('box/one.txt')!r}\n{d.said()}"

    # The folder's first row, cut, and pasted where the folder is: Moved,
    # and the clipboard's no longer.
    time.sleep(0.5)
    d.press("home")
    g.qmp.keys("ctrl", "x")
    if not wait_for(lambda: d.paste(copied_files) == f"cut\nfile://{d.HOME}/box/one%20copy.txt", 10):
        return f"the clipboard does not say the file was cut: {d.paste(copied_files)!r}\n{d.said()}"
    d.press("backspace")
    time.sleep(0.5)
    g.qmp.keys("ctrl", "v")
    if not wait_for(lambda: d.text("one copy.txt") == "one" and not d.there("box/one copy.txt"), 5):
        return f"what was cut was not moved: {d.listed()} {d.listed('box')}\n{d.said()}"
    if not wait_for(lambda: d.paste("text/uri-list").strip() == "", 5):
        return f"what was cut and pasted is still the clipboard's: {d.paste('text/uri-list')!r}"

    # Another program's file: A paste brings a copy of it here.
    s.sh(f"printf 'file://{far}/far.txt\\r\\n' | {WAYLAND} setsid -f wl-copy -t text/uri-list > /dev/null 2>&1")
    if not wait_for(lambda: d.paste("text/uri-list").strip() == f"file://{far}/far.txt", 10):
        return f"wl-copy's file never reached the clipboard: {d.paste('text/uri-list')!r}"
    time.sleep(0.5)
    g.qmp.keys("ctrl", "v")
    if not wait_for(lambda: s.ok(f"cmp -s {far}/far.txt {d.HOME}/far.txt"), 5):
        return f"a paste did not bring the file another program copied: {d.listed()}\n{d.said()}"

    # f is how far.txt begins, and Delete moves it to the trash, with the
    # record of where it was.
    time.sleep(0.5)
    d.press("f", "delete")
    if not wait_for(lambda: d.text(f"{trash}/files/far.txt") == "far" and not d.there("far.txt"), 5):
        return f"Delete did not move the file to the trash: {d.listed()} {d.listed(f'{trash}/files')}\n{d.said()}"
    if f"Path={d.HOME}/far.txt" not in d.text(f"{trash}/info/far.txt.trashinfo"):
        return f"the trash has no record of where the file was: {d.text(f'{trash}/info/far.txt.trashinfo')!r}"

    # g is how gone.txt begins. Shift+Delete asks first: A press on the
    # answer left of the one chosen lets it go, and the file stays.
    time.sleep(1.2)
    d.press("g")
    g.qmp.keys("shift", "delete")
    if not d.asked():
        return f"a removal for good was not asked about:\n{d.said()}"
    d.click(d.w // 2 + 86, BAR_HEIGHT + 122)
    time.sleep(0.5)
    if not d.there("gone.txt"):
        return "a press on Cancel removed the file"
    # Asked again and answered with Return, it is gone, and not to the
    # trash.
    g.qmp.keys("shift", "delete")
    if not d.asked():
        return f"the question let go was not asked again:\n{d.said()}"
    d.press("ret")
    if not wait_for(lambda: not d.there("gone.txt"), 5):
        return f"Return did not remove the file: {d.listed()}\n{d.said()}"
    if d.there(f"{trash}/files/gone.txt") or d.text("kept.txt") != "kept":
        return f"what was removed for good went to the trash, or more went than was selected: {d.listed()}"

    # k is how kept.txt begins. F2 types over its name where it is drawn,
    # what is before its dot selected: What is typed takes that part's
    # place, and Return gives the name.
    time.sleep(1.2)
    d.press("k", "f2")
    time.sleep(0.3)
    g.qmp.typed("held")
    d.press("ret")
    if not wait_for(lambda: d.text("held.txt") == "kept" and not d.there("kept.txt"), 5):
        return f"F2 did not give the file the name typed over its own: {d.listed()}\n{d.said()}"

    # Ctrl+Shift+N makes a folder by Explorer's name for one, and types
    # over that name once the folder is here.
    time.sleep(0.5)
    g.qmp.keys("ctrl", "shift", "n")
    if not wait_for(lambda: d.folder("New folder"), 5):
        return f"Ctrl+Shift+N made no folder: {d.listed()}\n{d.said()}"
    time.sleep(0.7)
    g.qmp.typed("made")
    d.press("ret")
    if not wait_for(lambda: d.folder("made") and not d.there("New folder"), 5):
        return f"the folder made was not named where it is drawn: {d.listed()}\n{d.said()}"
    return None


# GNOSIS opened on an archive, as another program opens one: Its folder is
# shown with the archive selected, so that Return extracts it, into a folder
# beside it that is there whole. Extract in its menu does the same again,
# under a copy's name, and an archive with a name that climbs out of its
# folder leaves nothing anywhere, which GNOSIS says.
def test_gnosis_extracts_an_archive(g: Guest, s: Session) -> str | None:
    climbs = ("import io, tarfile\n"
              "t = tarfile.open('climbs.tar', 'w')\n"
              "for name in ('in.txt', '../../climbed.txt'):\n"
              "    t.addfile(tarfile.TarInfo(name), io.BytesIO())\n"
              "t.close()\n")
    d = Gnosis(g, s, "mkdir -p here from/deep && echo one > from/one.txt && echo two > from/deep/two.txt"
                     f" && bsdtar -acf here/pack.tar.zst -C from one.txt deep && cd here && python3 -c \"{climbs}\"",
               opens="here/pack.tar.zst")
    time.sleep(0.5)

    g.qmp.keys("ret")
    if not wait_for(lambda: d.text("here/pack/deep/two.txt") == "two", 5) or d.text("here/pack/one.txt") != "one":
        return f"Return on the archive GNOSIS was opened on did not extract it: {d.listed('here')}\n{d.said()}"
    if d.listed("here") != ["climbs.tar", "pack", "pack.tar.zst"]:
        return f"the extraction left more than its folder: {d.listed('here')}"

    # The menu of the cursor's row opens with Open chosen, and Extract is
    # the row below.
    time.sleep(0.7)
    g.qmp.keys("shift", "f10")
    time.sleep(0.5)
    d.press("down", "ret")
    if not wait_for(lambda: d.text("here/pack copy/deep/two.txt") == "two", 5):
        return f"Extract in the menu did not extract the archive again: {d.listed('here')}\n{d.said()}"

    # c is how climbs.tar begins. What GNOSIS says of it, the archive's name,
    # the entry's and why it was refused, is three times as long as what it
    # said of the one before.
    time.sleep(1.2)
    done = d.told(right=True)
    d.press("c", "ret")
    if not done or not wait_for(lambda: d.told(right=True) > 2 * done, 5):
        return f"GNOSIS says nothing of an archive it is to refuse: {d.told(right=True)} beside {done}\n{d.said()}"
    if d.there("climbed.txt"):
        return "an entry named out of its folder landed outside it"
    if d.listed("here") != ["climbs.tar", "pack", "pack copy", "pack.tar.zst"]:
        return f"an archive that was refused left something: {d.listed('here')}"
    if not s.ok("pgrep -x gnosis"):
        return f"GNOSIS did not live through a bad archive:\n{d.said()}"
    return None


# GNOSIS's clipboard beyond a paste that goes through: What was cut is drawn
# faint and stays the clipboard's while its paste is unanswered or let go, and
# is the clipboard's no longer once it is moved; and a field's text is copied
# to the clipboard and pasted from it.
def test_gnosis_keeps_what_was_cut_and_carries_a_fields_text(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, "mkdir box && echo one > one.txt && echo boxed > box/one.txt")
    copied_files, cut = "x-special/gnome-copied-files", f"cut\nfile://{Gnosis.HOME}/one.txt"

    # How bright the letters of the second row's name are: The listing is
    # box and one.txt.
    def ink() -> int:
        shot = g.qmp.screendump()
        return max(pixel(shot, x, y)[0] for x in range(204, 252) for y in range(d.row(1) - 8, d.row(1) + 9))

    # one.txt, cut, and the cursor taken off it: Its name is drawn faint.
    whole = ink()
    d.press("end")
    g.qmp.keys("ctrl", "x")
    if not wait_for(lambda: d.paste(copied_files) == cut, 10):
        return f"the clipboard does not say the file was cut: {d.paste(copied_files)!r}\n{d.said()}"
    d.press("home")
    if not wait_for(lambda: ink() < whole - 0x30, 5):
        return f"a file that was cut is drawn as any other: {ink():#x} beside {whole:#x}"

    # Pasted where its name is taken, it is asked about; the question let
    # go, the file is where it was and is the clipboard's still.
    d.press("ret")
    time.sleep(0.5)
    g.qmp.keys("ctrl", "v")
    if not d.asked():
        return f"a paste of what was cut onto a name taken was not asked about:\n{d.said()}"
    time.sleep(0.5)
    if d.paste(copied_files) != cut:
        return f"what was cut left the clipboard before its paste was answered: {d.paste(copied_files)!r}"
    d.press("esc")
    time.sleep(1.0)
    if d.text("one.txt") != "one" or d.text("box/one.txt") != "boxed":
        return f"a paste let go did something: {d.text('one.txt')!r} {d.text('box/one.txt')!r}"
    if d.paste(copied_files) != cut:
        return f"a paste let go took what was cut off the clipboard: {d.paste(copied_files)!r}\n{d.said()}"

    # Pasted again and answered, it is moved, and the clipboard's no
    # longer.
    g.qmp.keys("ctrl", "v")
    if not d.asked():
        return f"what was cut could not be pasted again:\n{d.said()}"
    d.press("left", "ret")
    if not wait_for(lambda: d.text("box/one.txt") == "one" and not d.there("one.txt"), 5):
        return f"what was cut was not moved over the name it took: {d.text('box/one.txt')!r}\n{d.said()}"
    if not wait_for(lambda: d.paste("text/uri-list").strip() == "", 5):
        return f"what was cut and moved is still the clipboard's: {d.paste('text/uri-list')!r}"

    # Ctrl+L types in the address with the folder's path selected, which
    # Ctrl+C puts on the clipboard as text.
    time.sleep(0.5)
    g.qmp.keys("ctrl", "l")
    time.sleep(0.3)
    g.qmp.keys("ctrl", "c")
    if not wait_for(lambda: d.paste("text/plain") == f"{d.HOME}/box", 10):
        return f"the address was not copied as text: {d.paste('text/plain')!r}\n{d.said()}"
    # Another program's text, pasted over it and gone to with Return: A
    # folder made then is made there.
    s.sh(f"printf '%s' '{d.HOME}' | {WAYLAND} setsid -f wl-copy > /dev/null 2>&1")
    if not wait_for(lambda: d.paste("text/plain") == d.HOME, 10):
        return f"wl-copy's text never reached the clipboard: {d.paste('text/plain')!r}"
    time.sleep(0.5)
    g.qmp.keys("ctrl", "a")
    time.sleep(0.15)
    g.qmp.keys("ctrl", "v")
    time.sleep(0.5)
    d.press("ret")
    time.sleep(0.7)
    g.qmp.keys("ctrl", "shift", "n")
    if not wait_for(lambda: d.folder("New folder"), 5):
        return f"the text pasted into the address was not the folder gone to:\n{d.listed()} {d.listed('box')}\n{d.said()}"
    return None


# GNOSIS takes its config as it is saved, written in place or renamed over:
# The places leave and come back, the accent is another, and a config that
# does not load leaves the window as it was.
def test_gnosis_takes_its_config_as_it_is_saved(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, "echo one > one.txt")

    # The one row, selected, lies on a bar of the accent: Over the list,
    # right of the places, and not over them.
    on_bar = lambda x: d.at(x, d.row(0))  # noqa: E731
    g.qmp.keys("home")
    if not wait_for(lambda: on_bar(300) == ACCENT, 5):
        return f"the row selected is not drawn on the accent: {on_bar(300)}\n{d.said()}"
    if on_bar(100) == ACCENT:
        return "the selected row's bar lies over the places"

    # Written in place with no places: The list, and the bar, are the
    # window's width.
    d.configure("places = false\n")
    if not wait_for(lambda: on_bar(100) == ACCENT, 5):
        return f"a config saved with no places left them there: {on_bar(100)}\n{d.said()}"

    # Another renamed over it, the places back and the accent another.
    d.configure('[appearance]\naccent = "#ff00ff"\n', renamed=True)
    if not wait_for(lambda: on_bar(300) == MAGENTA and on_bar(100) != MAGENTA, 5):
        return f"a config renamed over the one read was not taken: {on_bar(300)} {on_bar(100)}\n{d.said()}"

    # One that does not load: The window stays as it was, and says why
    # where it was started from.
    d.configure('columns = ["owner"]\n[appearance]\naccent = "#00ff00"\n')
    if not wait_for(lambda: "gnosis.columns" in d.said(), 5):
        return f"a config that does not load was not told of:\n{d.said()}"
    time.sleep(0.5)
    if on_bar(300) != MAGENTA:
        return f"a config that does not load was taken: {on_bar(300)}"
    return None


# In GNOSIS's side the places are Home and Computer, their rows 27 apart and
# Home's middle 94 down; the drives are under a label of their own, USB
# STICK's middle 183 down and data's 210.
SIDE_HOME_Y, SIDE_STICK_Y, SIDE_DATA_Y = BAR_HEIGHT + 94, BAR_HEIGHT + 183, BAR_HEIGHT + 210
# What udisks2 is asked of the stick, the user asked with it.
STICK_MOUNT, STICK_UNMOUNT = (f"{call} /org/freedesktop/UDisks2/block_devices/sdb1 true" for call in ("Mount", "Unmount"))


def udisks_calls(s: Session) -> list[str]:
    return s.probe_log("/tmp/udisks.log").splitlines()[1:]


# GNOSIS over a fake udisks2 on a bus of the test's, which says that bus in
# its log's first line and each call it takes in the next. It tells of two
# drives, USB STICK not mounted and data mounted: GNOSIS's home is the folder
# shown, at-home.txt in it, and the stick mounts at a folder that holds
# carried.txt.
def over_drives(g: Guest, s: Session) -> Gnosis:
    media = "/tmp/gnosis-media"
    d = Gnosis(g, s, f"rm -rf {media} && mkdir {media} && echo here > at-home.txt && echo carried > {media}/carried.txt"
                     f" && (setsid -f fake-udisks {media} > /tmp/udisks.log 2>&1 < /dev/null)"
                     " && for i in $(seq 100); do [ -s /tmp/udisks.log ] && break; sleep 0.1; done",
               env='DBUS_SYSTEM_BUS_ADDRESS="$(head -n 1 /tmp/udisks.log)"')

    # Something is written across a row of the side where its name begins.
    def written(y: int) -> bool:
        shot = g.qmp.screendump()
        return len({pixel(shot, x, y) for x in range(16, 60)}) > 1

    if not wait_for(lambda: written(SIDE_STICK_Y) and written(SIDE_DATA_Y), 10):
        raise Fail(f"the drives are not under the places:\n{s.probe_log('/tmp/udisks.log')}\n{d.said()}")
    return d


# The drives under GNOSIS's places: A press on one that is not mounted mounts
# it, and the folder it is mounted at is shown; a press on the mark at its
# row's end unmounts it, the home shown in place of the folder that was on it;
# and one mounted already is asked no mount.
def test_gnosis_mounts_and_unmounts_a_drive(g: Guest, s: Session) -> str | None:
    d = over_drives(g, s)
    # A row is pressed 60 across, on its name; the mark that unmounts a
    # mounted drive is 174 across.
    name_x, mark_x = 60, 174

    # The stick is not mounted: A press on it mounts it, and the folder it
    # is mounted at is the one listed, its one file the first row.
    d.click(name_x, SIDE_STICK_Y)
    if not wait_for(lambda: udisks_calls(s) == [STICK_MOUNT], 5):
        return f"a press on a drive that is not mounted asked for no mount: {udisks_calls(s)}\n{d.said()}"
    time.sleep(0.6)
    d.press("down", "ret")
    if not d.given("carried.txt"):
        return f"the drive mounted was not the folder shown:\n{d.said()}"

    # Mounted, its row ends in the mark that unmounts it. The folder
    # shown is on it, so the home is shown in its place.
    d.click(mark_x, SIDE_STICK_Y)
    if not wait_for(lambda: udisks_calls(s) == [STICK_MOUNT, STICK_UNMOUNT], 5):
        return f"a press on a mounted drive's mark asked for no unmount: {udisks_calls(s)}\n{d.said()}"
    time.sleep(0.6)
    d.press("down", "ret")
    if not d.given("at-home.txt"):
        return f"the home was not shown in place of a folder on the drive unmounted:\n{d.said()}"

    # The data is mounted already: A press on it asks for no mount.
    d.click(name_x, SIDE_DATA_Y)
    time.sleep(0.6)
    if udisks_calls(s) != [STICK_MOUNT, STICK_UNMOUNT]:
        return f"a mounted drive was mounted again, or a call asked the user nothing: {udisks_calls(s)}"
    if not s.ok("pgrep -x gnosis"):
        return f"GNOSIS did not outlast its drives:\n{d.said()}"
    return None


# GNOSIS's places and drives by the keyboard alone: Tab takes the keys from
# the list to the side, onto the place shown, and the row they are on is
# ringed. Down goes along to the stick, Return mounts it to show it, its menu
# by Shift+F10 ejects it, and Shift+Tab gives the keys back to the list.
def test_gnosis_side_is_walked_by_the_keys(g: Guest, s: Session) -> str | None:
    d = over_drives(g, s)
    # The pointer is over the list, clear of the side and of the rows.
    g.qmp.place(d.w - 60, d.h - 60, d.w, d.h)
    time.sleep(0.3)

    # The pixels down a row of the side and a little past it, 140 across,
    # where no name reaches: The ring of the row the keys are on crosses
    # them above and below.
    def column(shot: tuple, y: int) -> list[tuple[int, int, int]]:
        return [pixel(shot, 140, y + dy) for dy in range(-14, 15)]

    # Whether Home's row and the stick's are drawn otherwise than they were
    # while the list had the keys, the same folder shown.
    def ringed(plain: tuple) -> list[bool]:
        shot = g.qmp.screendump()
        return [column(shot, y) != column(plain, y) for y in (SIDE_HOME_Y, SIDE_STICK_Y)]

    # Tab: The keys are on Home, the folder shown, and it is ringed.
    plain = g.qmp.screendump()
    d.press("tab")
    if not wait_for(lambda: ringed(plain) == [True, False], 3):
        return f"Tab ringed no place, or not the one shown: Home and the stick are ringed {ringed(plain)}\n{d.said()}"
    # Down past Computer is the stick. Return mounts it, and the folder it
    # is mounted at is the one listed: The list has the keys again after
    # Shift+Tab, and its one file is the first row.
    d.press("down", "down")
    if not wait_for(lambda: ringed(plain) == [False, True], 3):
        return f"Down twice from Home is not on the stick: Home and the stick are ringed {ringed(plain)}\n{d.said()}"
    d.press("ret")
    if not wait_for(lambda: udisks_calls(s) == [STICK_MOUNT], 5):
        return f"Return on a drive that is not mounted asked for no mount: {udisks_calls(s)}\n{d.said()}"
    time.sleep(0.6)
    g.qmp.keys("shift", "tab")
    time.sleep(0.15)
    d.press("down", "ret")
    if not d.given("carried.txt"):
        return f"the drive mounted was not the folder shown, or Shift+Tab left the keys on the side:\n{d.said()}"

    # Tab again is on the stick, the drive the folder shown is on. Its menu
    # hangs by Shift+F10 with Open chosen: Up from it is Eject, its last
    # row. The folder shown was on the stick, so the home is shown in its
    # place, at-home.txt its first row.
    time.sleep(0.3)
    on_stick = g.qmp.screendump()
    d.press("tab")
    if not wait_for(lambda: ringed(on_stick) == [False, True], 3):
        return f"Tab is not on the drive the folder shown is on: Home and the stick are ringed {ringed(on_stick)}\n{d.said()}"
    g.qmp.keys("shift", "f10")
    time.sleep(0.5)
    d.press("up", "ret")
    if not wait_for(lambda: udisks_calls(s) == [STICK_MOUNT, STICK_UNMOUNT], 5):
        return f"Eject in a drive's menu, picked by its keys, asked for no unmount: {udisks_calls(s)}\n{d.said()}"
    time.sleep(0.6)
    g.qmp.keys("shift", "tab")
    time.sleep(0.15)
    d.press("down", "ret")
    if not d.given("at-home.txt"):
        return f"the home was not shown in place of a folder on the drive ejected:\n{d.said()}"
    if udisks_calls(s) != [STICK_MOUNT, STICK_UNMOUNT]:
        return f"the keys asked udisks2 for more than a mount and an unmount: {udisks_calls(s)}"
    if not s.ok("pgrep -x gnosis"):
        return f"GNOSIS did not outlast its drives:\n{d.said()}"
    return None


# GNOSIS under its own bar, floating: Its surface reaches a margin past the
# window on every side, with nothing drawn there, and a press in the margin
# resizes the window by the edge it is beside. The right edge dragged takes
# the window's right with it and leaves its left; the corner below it takes
# both its sides. Its strip is its handle, and a press there ends what was
# typed in the address.
def test_gnosis_is_resized_by_its_margin_and_moved_by_its_strip(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, "echo one > a.txt", session=TITLED)

    # The list's ground along a row and a column through the middle of the
    # screen: Where it begins and ends is where the list does, and the list
    # ends at the window's right and above its status bar. The pointer is
    # kept off both lines.
    def list_ends() -> tuple[int, int, int] | None:
        shot = g.qmp.screendump()
        across = [x for x in range(d.w) if pixel(shot, x, d.h // 2) == CYAN]
        down = [y for y in range(d.h) if pixel(shot, d.w // 2, y) == CYAN]
        return (across[0], across[-1], down[-1]) if across and down else None

    def drag(x1: int, y1: int, x2: int, y2: int) -> None:
        d.drag(x1, y1, x2, y2)
        d.drop()
        time.sleep(0.2)
        g.qmp.place(d.w // 2 + 40, d.h // 2 + 40, d.w, d.h)

    g.qmp.place(d.w // 2 + 40, d.h // 2 + 40, d.w, d.h)
    time.sleep(0.5)
    left, right, bottom = list_ends()
    if right > d.w - 150 or left < 150:
        return f"the window does not float with room beside it: its list is from {left} to {right} of {d.w}"
    near = lambda got, want: got is not None and all(abs(a - b) <= 2 for a, b in zip(got, want))  # noqa: E731

    # Three pixels past the window's right is in its margin: Dragged 80 to
    # the right, the window is 80 wider and begins where it did.
    drag(right + 3, d.h // 2 + 80, right + 83, d.h // 2 + 80)
    if not wait_for(lambda: near(list_ends(), (left, right + 80, bottom)), 5):
        return (f"a drag of the margin beside the right edge did not widen the window: its list was {(left, right, bottom)}"
                f" and is {list_ends()}\n{d.said()}\n{s.log()}")
    right += 80

    # The status bar is under the list, and the window's bottom under
    # that: A press past the window's right, level with the status bar, is
    # by its corner. Dragged 40 right and 30 down, both sides go with it.
    drag(right + 3, bottom + 10, right + 43, bottom + 40)
    if not wait_for(lambda: near(list_ends(), (left, right + 40, bottom + 30)), 5):
        return (f"a drag of the margin by the corner did not take both sides: its list was {(left, right, bottom)}"
                f" and is {list_ends()}\n{d.said()}\n{s.log()}")

    # A press a pixel inside the window is the window's own, and resizes
    # nothing.
    right, bottom = right + 40, bottom + 30
    drag(right - 2, d.h // 2 + 80, right + 60, d.h // 2 + 80)
    time.sleep(0.5)
    if not near(list_ends(), (left, right, bottom)):
        return f"a press inside the window resized it: its list was {(left, right, bottom)} and is {list_ends()}"

    # The address, where it is empty, is on the list's ground, the first of
    # it down the window. Typed in, it is another; and a press on the strip,
    # where nothing is between its buttons and the address, draws it as it
    # was. The press drags nothing: The compositor's word on a window that
    # moves would have it drawn.
    shot = g.qmp.screendump()
    middle = next(y for y in range(BAR_HEIGHT, d.h) if pixel(shot, d.w // 2, y) == CYAN) + 13

    def address() -> list[tuple[int, int, int]]:
        shot = g.qmp.screendump()
        return [pixel(shot, x, middle) for x in range(left + 40, right - 10)]

    idle = address()
    g.qmp.keys("ctrl", "l")
    if not wait_for(lambda: address() != idle, 5):
        return f"Ctrl+L did not type in the address:\n{d.said()}"
    d.click(left - 16, middle)
    if not wait_for(lambda: address() == idle, 5):
        return f"a press on the strip left the address drawn as it is typed in:\n{d.said()}"

    # Held, the strip takes the window along. A press on it this soon after
    # the last would be the second of two.
    time.sleep(0.6)
    d.drag(left - 16, middle, left - 56, middle + 20)
    d.drop()
    if not wait_for(lambda: near(list_ends(), (left - 40, right - 40, bottom + 20)), 5):
        return (f"a drag of the strip did not take the window along: its list was {(left, right, bottom)}"
                f" and is {list_ends()}\n{d.said()}\n{s.log()}")
    return None


# What is selected in GNOSIS is dragged by its name, the drag carried by the
# compositor: Dropped on a folder's row it is moved into the folder, and from
# there, dropped on a place, to the place.
def test_gnosis_drags_what_is_selected(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, "mkdir box && echo one > a.txt && echo two > b.txt")

    # The listing: box, a.txt, b.txt; a name begins a little into its
    # column. a.txt, held by its name, is dropped on box's row.
    d.drag(215, d.row(1), 400, d.row(0))
    d.drop()
    if not wait_for(lambda: d.text("box/a.txt") == "one" and not d.there("a.txt"), 5):
        return f"a file dropped on a folder's row was not moved into it: {d.listed()} {d.listed('box')}\n{d.said()}\n{s.log()}"
    if d.text("b.txt") != "two":
        return f"more went than was dragged: {d.listed()}"

    # Into the folder, whose one file is its first row. Dropped on the
    # first of the places, the home, it is moved back there.
    time.sleep(0.5)
    d.press("home", "ret")
    time.sleep(0.6)
    d.drag(215, d.row(0), 95, SIDE_HOME_Y)
    d.drop()
    if not wait_for(lambda: d.text("a.txt") == "one" and not d.there("box/a.txt"), 5):
        return f"a file dropped on a place was not moved to it: {d.listed()} {d.listed('box')}\n{d.said()}\n{s.log()}"
    return None


# Files dropped into GNOSIS from another window, which keeps the keyboard, are
# moved into the folder it shows, and copied where Ctrl is held as they are let
# go, though it was pressed with the pointer at rest there.
def test_gnosis_takes_a_drop_from_another_window(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, "mkdir box && echo one > a.txt && echo two > b.txt")
    s.sh(f"{WAYLAND} HOME={d.HOME} setsid -f gnosis {d.HOME}/box > {d.LOG}.box 2>&1 < /dev/null")
    # The home is on the left half, box on the right: Its list's ground, empty,
    # is where both files are let go.
    ground = (d.w * 7 // 8, d.h * 2 // 3)
    if not wait_for(lambda: s.mapped() == 2 and d.at(*ground) == CYAN and d.at(d.w * 3 // 8, d.h * 2 // 3) == CYAN, 10):
        return f"the two windows do not share the screen:\n{d.said()}\n{s.probe_log(d.LOG + '.box')}\n{s.log()}"
    time.sleep(0.5)

    d.drag(215, d.row(1), *ground)
    g.qmp.hold("ctrl", True)
    time.sleep(0.4)
    d.drop()
    time.sleep(0.2)
    g.qmp.hold("ctrl", False)
    if not wait_for(lambda: d.text("box/a.txt") == "one", 5):
        return f"a file dropped into another window never came there: {d.listed()} {d.listed('box')}\n{d.said()}\n{s.log()}"
    if d.text("a.txt") != "one":
        return f"a file dropped into another window with Ctrl held was moved there: {d.listed()} {d.listed('box')}"

    # A press takes the selection to its row: b.txt alone is carried.
    d.drag(215, d.row(2), *ground)
    d.drop()
    if not wait_for(lambda: d.text("box/b.txt") == "two" and not d.there("b.txt"), 5):
        return f"a file dropped into another window was not moved there: {d.listed()} {d.listed('box')}\n{d.said()}\n{s.log()}"
    return None


# What is dragged out of GNOSIS goes under the pointer as a picture of it: A
# plate of the accent, on a surface the drag is begun with, which the
# compositor draws beside the pointer wherever that goes and takes off the
# screen when the drag is over.
def test_a_drag_out_of_gnosis_carries_its_picture(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, "echo one > a.txt", '[appearance]\naccent = "#ff00ff"\n')

    # How much of the accent is where the picture lies when the pointer is
    # at a point: A box from 10 right of it and 16 below, 40 by 20.
    def carried(x: int, y: int) -> int:
        shot = g.qmp.screendump()
        accent = lambda p: p[0] > 200 and p[1] < 70 and p[2] > 200  # noqa: E731
        return sum(accent(pixel(shot, px, py)) for px in range(x + 10, x + 50) for py in range(y + 16, y + 36))

    # Two points of the list's ground, far under its one row and apart.
    first, second = (d.w // 2, d.h // 2 + 60), (d.w // 2 + 200, d.h // 2 + 140)
    if carried(*first) or carried(*second):
        return "the list's ground is not clear where the picture is looked for"

    # The one file, held by its name, and the picture going where the
    # pointer goes.
    d.drag(215, d.row(0), *first)
    try:
        if not wait_for(lambda: carried(*first) >= 300, 5):
            return f"no picture of what is dragged beside the pointer: {carried(*first)} of 800 pixels are the accent\n{d.said()}\n{s.log()}"
        g.qmp.place(*second, d.w, d.h)
        if not wait_for(lambda: carried(*second) >= 300 and carried(*first) == 0, 5):
            return (f"the picture did not follow the pointer: {carried(*first)} pixels where it was and"
                    f" {carried(*second)} where the pointer is")
    finally:
        d.drop()

    # Let go over the folder the file is in, nothing is moved, and the
    # picture is gone.
    if not wait_for(lambda: carried(*second) == 0, 5):
        return f"the picture stayed after the drag was over: {carried(*second)} pixels of it\n{s.log()}"
    if d.text("a.txt") != "one":
        return f"the file dragged did not stay where it was: {d.listed()}"
    return None


# An icon theme, and the MIME type one of its icons is for, in a home's own
# .local/share: Each icon a square of a color nothing else on the screen is.
FOLDER_ICON, TEXT_ICON, HOME_ICON = (200, 0, 100), (0, 120, 200), (120, 200, 0)
PROBE_THEME = """mkdir -p .local/share/mime .local/share/icons/probe/places/16 .local/share/icons/probe/mimetypes/16
echo '50:text/plain:*.txt' > .local/share/mime/globs2
cat > .local/share/icons/probe/index.theme << 'EOF'
[Icon Theme]
Name=probe
Directories=places/16,mimetypes/16

[places/16]
Size=16
Context=Places
Type=Fixed

[mimetypes/16]
Size=16
Context=MimeTypes
Type=Fixed
EOF
""" + "".join(f"""echo '<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="rgb{color}"/></svg>' \\
    > .local/share/icons/probe/{name}.svg
""" for name, color in (("places/16/folder", FOLDER_ICON), ("mimetypes/16/text-plain", TEXT_ICON), ("places/16/user-home", HOME_ICON)))


# GNOSIS wears the icons of the theme its config names, drawn through the
# system's librsvg: A folder's and a text file's in the list, and Home's in
# the places.
def test_gnosis_wears_the_icons_of_the_theme_named(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, f"mkdir box && echo one > a.txt && {PROBE_THEME}", '[appearance]\nicon_theme = "probe"\n')

    # How many pixels of each icon's color lie in the list's first rows, and
    # of Home's in the places, left of the list. Each icon is a square 16
    # across: 256 pixels of its color.
    def counted() -> tuple[int, ...]:
        shot = g.qmp.screendump()
        rows = range(BAR_HEIGHT + 60, BAR_HEIGHT + 200)
        listed = Counter(pixel(shot, x, y) for y in rows for x in range(190, 300))
        placed = Counter(pixel(shot, x, y) for y in rows for x in range(190))
        return listed[FOLDER_ICON], listed[TEXT_ICON], placed[HOME_ICON]

    if not wait_for(lambda: all(200 <= n <= 300 for n in counted()), 5):
        return f"the theme's icons are not drawn, one each: {counted()} pixels of the folder's, the text file's and Home's\n{d.said()}"
    return None


# An image in GNOSIS wears its thumbnail where its row's icon would be: Made
# into the freedesktop cache the session's applications share, and drawn into
# the icon's square as the text file's icon beside it is.
def test_gnosis_draws_an_images_thumbnail_in_its_icons_place(g: Guest, s: Session) -> str | None:
    photo = (200, 60, 160)
    d = Gnosis(g, s, f"echo one > notes.txt && echo {base64.b64encode(png_of(64, 64, photo)).decode()} | base64 -d > photo.png"
                     f" && {PROBE_THEME}", '[appearance]\nicon_theme = "probe"\n')

    # How many pixels of the photo's color and of the text file's icon lie in
    # the list's first rows. The thumbnail fills the icon's square, 16
    # across: 256 pixels, as the text file's icon has.
    def counted() -> tuple[int, int]:
        shot = g.qmp.screendump()
        seen = Counter(pixel(shot, x, y) for y in range(BAR_HEIGHT + 60, BAR_HEIGHT + 200) for x in range(190, 300))
        return seen[photo], seen[TEXT_ICON]

    if not wait_for(lambda: all(200 <= n <= 300 for n in counted()), 10):
        return (f"the photo's thumbnail is not drawn where its icon would be: {counted()} pixels of it and of the"
                f" text file's icon\n{d.said()}")
    if len(made := d.listed(".cache/thumbnails/normal")) != 1:
        return f"the photo's thumbnail is not in the freedesktop cache, alone: {made}"
    return None


# GNOSIS reads no file's size or date off the disk for a list that shows
# neither, and reads them once a config saved shows one: The bytes of what is
# selected are then told in the status bar under the list.
def test_gnosis_reads_sizes_only_for_a_list_that_shows_them(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, "head -c 2048 /dev/zero > one.txt", 'places = false\ncolumns = ["type"]\n')

    # one.txt selected, in a list of names and types: One item selected,
    # and no bytes.
    g.qmp.keys("home")
    if not wait_for(lambda: d.at(300, d.row(0)) == ACCENT, 5):
        return f"the row was not selected:\n{d.said()}"
    time.sleep(0.5)
    plain = d.told()

    # Saved with a column of sizes, the folder is read for them: The bytes
    # of what is selected are told beside it.
    d.configure('places = false\ncolumns = ["size", "type"]\n')
    if not wait_for(lambda: d.told() > plain + 40, 5):
        return f"the bytes of what is selected were not told once a column showed sizes: {d.told()} beside {plain}\n{d.said()}"
    return None


# GNOSIS's menus, each on a popup surface of its own that the compositor
# places beside the window, drawn as the bar's are: A row's hangs from where
# the right button pressed it, and a press on its first row opens the row; the
# list's, chosen from by its keys, makes a folder; Shift+F10 hangs the menu of
# the row selected from under that row, and Escape closes it; and a press on
# the window beside a menu closes the menu and does nothing else.
def test_gnosis_hangs_its_menus_on_surfaces_of_their_own(g: Guest, s: Session) -> str | None:
    d = Gnosis(g, s, "echo one > a.txt && echo two > b.txt")

    # A menu's panel is the bar's ground lifted a shade toward white, and
    # holds nothing else above its first row: Looked for 3 below the top
    # of a panel whose corner is at (x, y), clear of the corner's rounding.
    def panel_at(x: int, y: int) -> bool:
        p = d.at(x + 40, y + 3)
        return abs(p[0] - 15) <= 3 and p[1] > 250 and p[2] > 250

    def hung(x: int, y: int) -> bool:
        return wait_for(lambda: panel_at(x, y), 5)

    def gone(x: int, y: int) -> bool:
        return wait_for(lambda: not panel_at(x, y), 5)

    # The listing is a.txt and b.txt. The right button on the first hangs
    # its menu from just under the pointer, and a press on the menu's first
    # row opens the row.
    x, y = 300, d.row(0)
    d.click(x, y, "right")
    if not hung(x, y + 1):
        return f"the right button hung no menu from the pointer:\n{d.said()}\n{s.log()}"
    d.click(x + 40, y + 12)
    if not d.given("a.txt"):
        return f"a press on the menu's first row did not open the row it hung from:\n{d.said()}"
    if not gone(x, y + 1):
        return "the menu stayed after a row of it was picked"

    # Below the rows the list's own menu hangs. Up chooses its last row,
    # New Folder, and Return picks it: The folder is made, and its name
    # typed over, which Escape leaves as it is.
    x, y = 400, BAR_HEIGHT + 220
    d.click(x, y, "right")
    if not hung(x, y + 1):
        return f"the right button below the rows hung no menu:\n{d.said()}"
    d.press("up", "ret")
    if not wait_for(lambda: d.folder("New folder"), 5):
        return f"Up and Return on the list's menu made no folder: {d.listed()}\n{d.said()}"
    if not gone(x, y + 1):
        return "the list's menu stayed after a row of it was picked by its keys"
    d.press("esc")

    # The new folder is the first row. Selected, Shift+F10 hangs its menu
    # from under the row, where its name begins after the places; Escape
    # closes it.
    d.press("home")
    time.sleep(0.3)
    g.qmp.keys("shift", "f10")
    if not hung(206, BAR_HEIGHT + 100):
        return f"Shift+F10 hung no menu under the row selected:\n{d.said()}"
    d.press("esc")
    if not gone(206, BAR_HEIGHT + 100):
        return "Escape did not close the menu"

    # The right button on b.txt, the third row, selects it and hangs its
    # menu. A press on the window beside the menu closes it and does
    # nothing else: Below the rows it would let the selection go.
    x, y = 300, d.row(2)
    d.click(x, y, "right")
    if not hung(x, y + 1):
        return f"the right button on the third row hung no menu:\n{d.said()}"
    d.click(d.w - 100, d.h - 100)
    if not gone(x, y + 1):
        return "a press on the window beside the menu did not close it"
    time.sleep(0.5)
    if not d.selected(2):
        return f"the press that closed the menu did more: b.txt is selected no longer\n{d.said()}"
    return None


def test_the_clipboard_crosses_between_x11_and_wayland(g: Guest, s: Session) -> str | None:
    s.start(xwayland=True)
    x11 = "/tmp/x11.log"
    s.x11_client("0000ff", x11)
    if not wait_for(lambda: "focus in" in s.probe_log(x11), 10):
        return f"the X11 window never got the keyboard:\n{s.probe_log(x11)}\n{s.log()}"
    display = s.x11_display()
    paste_wayland = lambda: s.sh(f"{WAYLAND} timeout 5 wl-paste -n").stdout  # noqa: E731
    paste_x11 = lambda: s.sh(f"DISPLAY={display} timeout 5 xclip -o -selection clipboard").stdout  # noqa: E731
    # Copied in X11 while its window has the keyboard, pasted in Wayland.
    s.sh(f"printf from-x11 | DISPLAY={display} setsid -f xclip -selection clipboard > /dev/null 2>&1")
    if not wait_for(lambda: paste_wayland() == "from-x11", 10):
        return f"a Wayland client pasted {paste_wayland()!r}, not what X11 copied\n{s.log()}"
    # Copied in Wayland, pasted in X11 once its window has the keyboard back.
    s.sh(f"printf from-wayland | {WAYLAND} setsid -f wl-copy > /dev/null 2>&1")
    if not wait_for(lambda: paste_x11() == "from-wayland", 10):
        return f"an X11 client pasted {paste_x11()!r}, not what Wayland copied\n{s.probe_log(x11)}\n{s.log()}"
    return None


def test_what_is_selected_is_pasted_by_the_next_window_and_across_x11(g: Guest, s: Session) -> str | None:
    """The PRIMARY selection, which the middle button pastes: What a
    Wayland window selects is offered to the next window to take the
    keyboard, and read by an X11 client once its window has it; what an X11
    client selects is offered to a Wayland window; and what a window
    selected is gone with it."""
    s.start(xwayland=True)
    a, b, c, d, x11 = "/tmp/a.log", "/tmp/b.log", "/tmp/c.log", "/tmp/d.log", "/tmp/x11.log"
    s.client("from-wayland", log=a, kind="select")
    if not wait_for(lambda: "primary offered" in s.probe_log(a), 10):
        return f"the window never offered what it selected:\n{s.probe_log(a)}\n{s.log()}"
    s.client("00ff00", log=b, kind="selected")
    if not wait_for(lambda: "primary holds from-wayland" in s.probe_log(b), 10):
        return f"the next window was not offered what the first selected:\n{s.probe_log(b)}\n{s.log()}"
    if "primary sent" not in s.probe_log(a):
        return f"what was selected was read from another than the window that selected it:\n{s.probe_log(a)}"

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
    copied = s.sh(f"{WAYLAND} timeout 5 wl-paste -n").stdout
    if copied in ("from-wayland", "from-x11"):
        return f"what was selected went to the clipboard too: {copied!r}"

    s.client("soon-gone", log=d, kind="select")
    if not wait_for(lambda: "primary offered" in s.probe_log(d), 10):
        return f"the last window never offered what it selected:\n{s.probe_log(d)}\n{s.log()}"
    s.sh("pkill -f '^probe select soon-gone'")
    if not wait_for(lambda: s.probe_log(c).splitlines()[-1:] == ["primary empty"], 10):
        return f"what was selected outlived the window that selected it:\n{s.probe_log(c)}\n{s.log()}"
    return None


@heads_back
def test_a_monitor_resized_unplugged_and_plugged_back_is_followed(g: Guest, s: Session) -> str | None:
    s.start()
    s.tile()
    size = lambda: g.qmp.screendump()[:2]  # noqa: E731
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
@heads_back
def test_a_pinned_mode_holds_through_a_change_of_the_mode_list(g: Guest, s: Session) -> str | None:
    s.start(config=CONFIG + '\n[[display]]\nmatch = "virtual-1"\nmode = "1024x768"\n')
    s.tile()
    size = lambda: g.qmp.screendump()[:2]  # noqa: E731
    if size() != (1024, 768):
        return f"the pinned head runs at {size()}, not 1024x768:\n{s.log()}"

    def said(output: str, what: str) -> int:
        return len([line for line in s.logged(what) if f"output={output}" in line])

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


@heads_back
def test_each_monitor_supersamples_as_its_display_entry_asks(g: Guest, s: Session) -> str | None:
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
    s.start(xwayland=True, config=CONFIG + first + second)

    def told(log: str) -> list[str]:
        return [line for line in s.probe_log(log).splitlines() if "scale" in line]

    # `Xft/DPI` as GTK on X11 reads it, in 1024ths; -1 for none.
    def dpi() -> int | None:
        read = gtk_reads(s).get("gtk-xft-dpi", "")
        return int(read) if read.lstrip("-").isdigit() else None

    s.tile(log="/tmp/a.log")
    if not wait_for(lambda: {"buffer scale 2", "scale 240/120"} <= set(told("/tmp/a.log")), 5):
        return f"a window on a monitor rendered at twice its size was told {told('/tmp/a.log')}\n{s.log()}"
    w, h, _ = g.qmp.screendump()
    if not s.logged(f"allocated offscreen {2 * w}x{2 * h} (multiplier 2)"):
        return f"the first monitor's pass was never made at {2 * w}x{2 * h}:\n{s.log()}"

    # Three tiles: One the left half, two sharing the right. The pass shows
    # the whole of what it rendered, each tile where it lies.
    s.client("ff00ff", log="/tmp/c.log")
    s.client("ffff00", log="/tmp/d.log")
    colors = {(0, 255, 0), (255, 0, 255), (255, 255, 0)}
    below = h - BAR_HEIGHT
    tiles = [(w // 4, BAR_HEIGHT + below // 4), (w * 3 // 4, BAR_HEIGHT + below // 4), (w * 3 // 4, BAR_HEIGHT + below * 3 // 4),
             (w // 4, h - 2), (w - 2, h - 2), (w - 2, BAR_HEIGHT + 2), (2, BAR_HEIGHT + 2)]

    def shown() -> list[tuple[int, int, int]]:
        shot = g.qmp.screendump()
        return [pixel(shot, *p) for p in tiles]

    def tiled() -> bool:
        left, top, bottom, low_left, low_right, high_right, high_left = shown()
        return {left, top, bottom} == colors and (low_left, high_left, low_right, high_right) == (left, left, bottom, top)

    if not wait_for(tiled, 10):
        return f"three tiles under the pass show {shown()} at {tiles}\n{s.log()}"
    if pixel(g.qmp.screendump(), w // 2, 2) != BAR:
        return "the bar is not drawn over a monitor with a pass"
    if not wait_for(lambda: dpi() == 138 * 1024, 5):
        return f"an X11 application reads {dpi()!r} for the first monitor's DPI of 138\n{s.log()}"

    # The second monitor, with an entry of its own.
    g.vnc1.head(1024, 768)
    if not wait_for(lambda: len(s.logged("monitor lit")) == 2, 10):
        return f"the second monitor was never lit:\n{s.log()}"
    # Onto it from the first monitor's right edge.
    g.qmp.point(0.99, 0.5)
    time.sleep(0.3)
    g.qmp.move(300, 0)
    time.sleep(0.3)
    s.client("0000ff", log="/tmp/b.log")
    want = {(512, 2): BAR, (1024 // 3, 768 * 2 // 3): BLUE, (1022, 766): BLUE}
    if not wait_for(lambda: all(pixel(g.qmp.screendump(head=1), *p) == c for p, c in want.items()), 10):
        shot = g.qmp.screendump(head=1)
        return f"the second monitor shows {[pixel(shot, *p) for p in want]} where it wants {list(want.values())}\n{s.log()}"
    if not wait_for(lambda: {"buffer scale 2", "scale 180/120"} <= set(told("/tmp/b.log")), 5):
        return f"a window on a monitor rendered at one and a half times its size was told {told('/tmp/b.log')}\n{s.log()}"
    if not s.logged("allocated offscreen 1536x1152 (multiplier 1.5)"):
        return f"the second monitor's pass was never made at 1536x1152:\n{s.log()}"
    if "scale 180/120" in told("/tmp/a.log") or not tiled():
        return f"the first monitor's windows took the second's pass: {told('/tmp/a.log')} {shown()}"

    # Saved without the first monitor's entry: Its windows render at 1, the
    # second's as they did, and the DPI is the second's once it names one.
    s.configure(CONFIG + second)
    if not wait_for(lambda: told("/tmp/a.log")[-2:] == ["buffer scale 1", "scale 120/120"], 5):
        return f"a window whose monitor's pass a save took away was told {told('/tmp/a.log')}\n{s.log()}"
    if not wait_for(tiled, 5):
        return f"three tiles with their pass gone show {shown()} at {tiles}\n{s.log()}"
    if "scale 120/120" in told("/tmp/b.log"):
        return f"the second monitor's window lost its pass with the first's: {told('/tmp/b.log')}"
    if not wait_for(lambda: dpi() == -1, 5):
        return f"an X11 application reads {dpi()!r} with no entry naming a DPI"
    s.configure(f"{CONFIG + second}dpi = 110")
    if not wait_for(lambda: dpi() == 110 * 1024, 5):
        return f"an X11 application reads {dpi()!r} for the second monitor's DPI of 110\n{s.log()}"

    g.vnc1.head(0, 0)
    if not wait_for(lambda: s.logged("monitor dropped"), 10):
        return f"the unplugged monitor was never dropped:\n{s.log()}"
    if not wait_for(lambda: dpi() == -1, 5):
        return f"an X11 application reads {dpi()!r} once the monitor naming a DPI is gone"
    log("INFO", f"  the first monitor's window was told {told('/tmp/a.log')}, the second's {told('/tmp/b.log')}")
    return None


@heads_back
def test_a_second_monitor_gets_a_tag_and_bar_of_its_own(g: Guest, s: Session) -> str | None:
    """A monitor plugged into the second head is lit to the right of the
    first, under a bar of its own; the mouse carries the pointer across
    onto it, and a window opened there tiles on it. Unplugged, it is
    dropped, and the first monitor's window is untouched."""
    s.start()
    s.tile(log="/tmp/a.log")

    g.vnc1.head(1024, 768)
    if not wait_for(lambda: len(s.logged("monitor lit")) == 2, 10):
        return f"the second monitor was never lit:\n{s.log()}"
    g.qmp.point(0.99, 0.5)
    time.sleep(0.3)
    g.qmp.move(300, 0)
    time.sleep(0.3)
    s.client("0000ff", log="/tmp/b.log")
    want = {(512, 2): BAR, (1024 // 3, 768 * 2 // 3): BLUE}
    if not wait_for(lambda: all(pixel(g.qmp.screendump(head=1), *p) == c for p, c in want.items()), 10):
        shot = g.qmp.screendump(head=1)
        return f"the second monitor shows {[pixel(shot, *p) for p in want]} where it wants {list(want.values())}\n{s.log()}"
    if drawn(g) is not None:
        return f"the first monitor lost its window: {drawn(g)}"
    g.vnc1.head(0, 0)
    if not wait_for(lambda: s.logged("monitor dropped"), 10):
        return f"the unplugged monitor was never dropped:\n{s.log()}"
    if not wait_for(lambda: drawn(g) is None, 5):
        return f"the first monitor lost its window when the second went: {drawn(g)}"
    return None


def test_a_vt_switch_leaves_and_comes_back_drawn(g: Guest, s: Session) -> str | None:
    s.start()
    s.tile()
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


# A session that ends leaves its monitors lit on its last frame, for
# whoever draws on them next: Nothing of smithay's switches a head off on
# the way out, and neither does the kernel as the session's DRM file
# closes, the framebuffers on the screen let go with CLOSEFB first. The
# kernel's console is kept from drawing over what is left: fbcon is unbound
# for the test, and a second open of the card keeps the kernel from putting
# its own framebuffer back as the last one closes. The next session takes
# the lit monitors and draws.
def test_a_session_that_ends_leaves_its_last_frame_on_the_screen(g: Guest, s: Session) -> str | None:
    def console(bound: bool) -> None:
        s.sh('for c in /sys/class/vtconsole/vtcon*; do read -r name < $c/name; case "$name" in *"frame buffer"*)'
             f" echo {int(bound)} | sudo -n tee $c/bind > /dev/null;; esac; done")

    s.start()
    s.tile()
    try:
        console(False)
        s.sh("sudo -n setsid -f sh -c 'exec -a card-holder sleep 300 < /dev/dri/card0' > /dev/null 2>&1 < /dev/null")
        if not wait_for(lambda: s.ok("pgrep -f '^card-holder '"), 5):
            return "nothing holds the card open beside the session"
        # The session alone is ended, as greetd or systemd ends it: Its
        # client's window is in its last frame.
        s.sh("pkill -x demiurge")
        if not wait_for(lambda: not s.running(), 10, step=0.2):
            return f"demiurge never ended:\n{s.log()}"
        # seatd closes the DRM file once it sees the session gone, so the
        # frame is watched for a while after.
        began = time.monotonic()
        while time.monotonic() - began < 3:
            if (lost := drawn(g)) is not None:
                return f"the session's last frame was gone {time.monotonic() - began:.1f} s after it ended: {lost}\n{s.log()}"
            time.sleep(0.25)
        ended = s.sh("cat /tmp/demiurge.log").stdout
        lit = re.search(r"the monitors are left lit on the session's last frame.*?framebuffers=(\d+)", ended)
        if not lit or int(lit.group(1)) < 1:
            return f"the session let go of no framebuffer on the screen as it ended:\n{s.log()}"
        if "was not let go" in ended or "was not put back" in ended:
            return f"the session could not leave its monitors as it meant to:\n{s.log()}"
        log("INFO", f"  the session ended; {lit.group(1)} framebuffers left on the screen")
        s.start()
        s.client("0000ff")
        if not wait_for(lambda: drawn(g, BLUE) is None, 10):
            return f"the next session never drew on the monitors left lit: {drawn(g, BLUE)}\n{s.log()}"
        return None
    finally:
        s.stop()
        s.sh("sudo -n pkill -f '^card-holder '")
        console(True)


# The session's target as its installer installs it, and a service standing
# in for ABRAXAS, wanted by graphical-session.target as ABRAXAS is.
SESSION_TARGET = shlex.quote(str(REPO / "contrib" / "systemd" / "demiurge.target"))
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
    # Lingering keeps the user manager, and the runtime directory the
    # compositor's socket is in, past each ssh command's login.
    s.configure(CONFIG)
    s.sh(f"sudo -n loginctl enable-linger $USER && mkdir -p {units} && cp {SESSION_TARGET} {units}/"
         f" && cat > {units}/stand-in.service << 'EOF'\n{STAND_IN}EOF\n"
         "systemctl --user daemon-reload && systemctl --user enable stand-in.service")

    def environment() -> dict[str, str]:
        out = s.sh("systemctl --user show-environment").stdout
        return dict(line.split("=", 1) for line in out.splitlines() if "=" in line)

    def active(unit: str) -> bool:
        return s.ok(f"systemctl --user is-active --quiet {unit}")

    try:
        # The ssh login's own runtime directory, the user manager's.
        s.sh("LIBSEAT_BACKEND=seatd DEMIURGE_NO_XWAYLAND=1 setsid -f demiurge > /tmp/demiurge.log 2>&1 < /dev/null")
        if not wait_for(lambda: "WAYLAND_DISPLAY" in environment(), 20):
            return "the session never handed the user manager its display:\n" + s.log()
        display = environment()["WAYLAND_DISPLAY"]
        if not s.ok(f'test -S "$XDG_RUNTIME_DIR/{display}"'):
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


# A sleep begun outside the session, through logind as a lid's closing or
# the power key begins one: logind tells DEMIURGE, which holds the sleep off
# until GORDIAN KNOT covers the screen, and holds the next one off as the
# machine wakes. The locker here is two seconds in coming, so a sleep that
# waits for the lock is told from one that does not by when the machine
# sleeps, and logind's own limit on the wait is not what ends it. A guest
# that has slept is asked nothing more of its own screen.
#
# The guest's screen is no witness across the sleep: virtio-gpu is reset
# for it and loses every framebuffer, so a sleeping head shows nothing of
# the session, and the woken one is given another size for the compositor
# to make new ones, and shows the lock.
def test_a_sleep_begun_through_logind_waits_for_the_lock(g: Guest, s: Session) -> str | None:
    late = 2
    s.sh(f"printf '#!/bin/sh\\nsleep {late}\\nexec gordian_knot\\n' > /tmp/late-locker && chmod +x /tmp/late-locker")
    s.start(config=LOCK_CONFIG + '\n[session]\nlocker = "/tmp/late-locker"\n')
    s.tile()

    def state() -> str:
        return g.qmp.call("query-status")["return"]["status"]

    def inhibitors() -> str:
        return s.sh("systemd-inhibit --list --no-legend --no-pager").stdout

    def held() -> bool:
        return any("DEMIURGE" in line and line.split()[-1:] == ["delay"] for line in inhibitors().splitlines())

    try:
        if not wait_for(held, 10):
            return f"the session holds no delay on the machine's sleep:\n{inhibitors()}\n{s.log()}"
        asked = time.monotonic()
        s.sh("setsid -f sudo -n systemctl suspend > /dev/null 2>&1 < /dev/null")
        if not wait_for(lambda: state() == "suspended", 30, step=0.1):
            return f"the machine never slept, and is {state()}:\n{s.log()}"
        waited = time.monotonic() - asked
        log("INFO", f"  the machine slept {waited:.2f} s after it was asked, its locker {late} s in coming")
        g.qmp.call("system_wakeup")
        if not wait_for(g.answers, 60, step=1):
            return f"the machine never answered after its wake, and is {state()}"
        if waited < late:
            return f"the machine slept {waited:.2f} s after it was asked, before its lock could be up:\n{s.log()}"
        logind = s.sh("sudo -n journalctl --boot --unit systemd-logind --no-pager").stdout
        if "inhibitor timeout is reached" in logind:
            return f"logind's limit ended the wait, and not the lock:\n{s.log()}"
        if not s.ok("pgrep -x gordian_knot"):
            return f"the machine woke with no lock:\n{s.log()}"
        if not wait_for(held, 10):
            return f"the session holds no delay on the next sleep:\n{inhibitors()}\n{s.log()}"
        g.vnc.head(1024, 768)
        if not wait_for(lambda: lock_covers(g), 10):
            return f"the woken machine does not show the lock:\n{s.log()}"
        s.unlock()
        return None
    finally:
        # A machine left asleep would fail every test after this one.
        if state() == "suspended":
            g.qmp.call("system_wakeup")
            wait_for(g.answers, 60, step=1)
        g.vnc.head(1280, 800)


def gamma_comes_and_goes(s: Session, card: str) -> None:
    """ABRAXAS at 2900 K puts ramps of its own on `card`'s CRTCs, goes on where
    the kernel turns to a clock that only a system call reads, as it does once
    it finds the processor's unstable and as the daemon's filter has none for,
    and once stopped leaves the ramps there were before."""
    def gamma() -> dict[str, str | None]:
        return json.loads(s.sh(f"sudo -n python3 {CRTC} gamma {card}").stdout)

    s.start()
    found = gamma()
    # Greenwich, as ABRAXAS runs nowhere without a place.
    s.sh("abraxas --set-location 51.48,0 && abraxas --set 2900 0;"
         f" {WAYLAND} setsid -f abraxas --daemon > /tmp/abraxas.log 2>&1 < /dev/null")
    if not wait_for(lambda: gamma() != found, 15):
        raise Fail(f"ABRAXAS at 2900 K changed no CRTC's gamma, {found}:\n{s.sh('cat /tmp/abraxas.log').stdout}\n{s.log()}")
    warm = gamma()
    clock = "/sys/devices/system/clocksource/clocksource0/current_clocksource"
    own = s.sh(f"cat {clock}").stdout.strip()
    s.sh(f"echo acpi_pm | sudo -n tee {clock}")
    if (now := s.sh(f"cat {clock}").stdout.strip()) != "acpi_pm":
        raise Fail(f"the guest's clock is still {now} (premise)")
    s.sh("abraxas --set 4500 0")
    read = wait_for(lambda: gamma() not in (found, warm), 10)
    s.sh(f"echo {own} | sudo -n tee {clock}")
    if not read:
        raise Fail(f"ABRAXAS did not outlast a clock the vDSO cannot read, or never came to 4500 K: {gamma()}\n{s.sh('cat /tmp/abraxas.log').stdout}")
    s.sh("pkill -x abraxas")
    if not wait_for(lambda: gamma() == found, 5):
        raise Fail(f"the gamma was {found}, {warm} under ABRAXAS and {gamma()} after it:\n{s.log()}")
    log("INFO", f"  gamma {found}, {warm} at 2900 K, then as it was")


# virtio-gpu's CRTCs have no gamma table, and those of vkms, the kernel's card
# with no hardware, have one. DEMIURGE drives the boot card alone, so the
# guest's own is let go first and its screen goes dark: The last test.
def test_gamma_is_one_controls_at_a_time_and_handed_back(g: Guest, s: Session) -> str | None:
    s.stop()
    s.sh("sudo -n sh -c 'cd /sys/bus/virtio/drivers/virtio_gpu && echo virtio* > unbind; modprobe vkms && udevadm settle'")
    cards = s.sh("ls -d /dev/dri/card*").stdout.split()
    if len(cards) != 1:
        return f"vkms is not the guest's one card: {cards}"
    if why := protocol(s, "gamma", "GAMMA"):
        return f"on a card with a gamma table {why}"
    gamma_comes_and_goes(s, cards[0])
    return None


def ready(g: Guest) -> tuple[Guest, Session]:
    for name, path in build().items():
        g.install(path, f"/usr/local/bin/{name}")
    # The password GORDIAN KNOT is given is the guest's own user's.
    g.ssh(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo chpasswd")
    return g, Session(g)


if __name__ == "__main__":
    sys.exit(guest.stage(globals(), build, ready))
