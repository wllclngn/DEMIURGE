#!/usr/bin/env python3
"""
The greeter in the QEMU guest: greetd starts cage and gordian_knot --login
on vt1, from the greetd config the installer writes; a wrong password shows
greetd's error and asks again; the right one starts demiurge as the
user who logged in.

    tests/qemu/greeter_test.py          (after tests/qemu/guest.py provision)
"""

import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from guest import BUILD_DIR, CACHE, REPO, TEST_PASSWORD, TEST_USER, Guest, log  # noqa: E402

BIN = "/usr/local/lib/demiurge/bin"
# The session, as the greeter starts it: The process to look for.
SESSION = "demiurge"
SHOT = CACHE / "greeter.ppm"
BG = (0x12, 0x12, 0x12)
KEYS = {"-": "minus", " ": "spc"}


def wait_for(pred, timeout: float, step: float = 0.5) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if pred():
            return True
        time.sleep(step)
    return pred()


# The greeter and the compositor: (built, installed) pairs.
def build() -> list[tuple[Path, str]]:
    env = dict(os.environ, CARGO_TARGET_DIR=str(BUILD_DIR))
    subprocess.run(["cargo", "build", "--release", "-p", "gordian_knot", "-p", "demiurge",
                    "--bin", "gordian_knot", "--bin", "demiurge"],
                   cwd=REPO, env=env, check=True)
    release = BUILD_DIR / "release"
    return [(release / "gordian_knot", f"{BIN}/gordian_knot"),
            (release / "demiurge", f"{BIN}/demiurge")]


def typed(g: Guest, text: str, enter: bool = True) -> None:
    for c in text:
        g.qmp.keys(KEYS.get(c, c))
        time.sleep(0.05)
    time.sleep(0.2)
    if enter:
        g.qmp.keys("ret")


# The screen's lower half, where the USER panel is: What the greeter asks,
# what is typed and the status, without the SYSTEM panel's ticking clock.
def user_half(g: Guest) -> bytes:
    w, h, data = g.qmp.screendump(SHOT)
    return data[(h // 2) * w * 3:]


# The rows of pixels where two of those halves differ.
def changed_rows(a: bytes, b: bytes, w: int) -> list[int]:
    row = w * 3
    return [y for y in range(len(a) // row) if a[y * row:(y + 1) * row] != b[y * row:(y + 1) * row]]


def test_the_greeter_logs_in_through_greetd_in_cage(g: Guest) -> str | None:
    def sh(cmd: str) -> subprocess.CompletedProcess:
        return g.ssh(cmd, check=False, capture=True)

    def journal() -> str:
        return sh("sudo journalctl -b -u greetd --no-pager -o cat | tail -n 30").stdout

    # greetd's config as the installer writes it.
    config = CACHE / "greetd.toml"
    config.write_text((REPO / "contrib" / "greetd" / "config.toml").read_text()
                      .replace("/usr/local/bin/gordian_knot", f"{BIN}/gordian_knot"))
    g.push(config, "/tmp/greetd.toml")
    g.ssh("sudo install -D -m 0644 /tmp/greetd.toml /etc/greetd/config.toml")
    sh("sudo systemctl restart greetd")
    if not wait_for(lambda: sh("pgrep -x cage && pgrep -f -- 'gordian_knot --login'").returncode == 0, 20):
        return f"greetd never started cage and the greeter:\n{journal()}"
    if sh("cat /sys/class/tty/tty0/active").stdout.strip() != "tty1":
        return f"the greeter is not on vt1 but {sh('cat /sys/class/tty/tty0/active').stdout.strip()}"
    # The panels drawn: The background at a corner, more than it in the middle.
    if not wait_for(lambda: len(set(user_half(g)[::3])) > 2, 10):
        return "the greeter drew no panels"
    w, h, data = g.qmp.screendump(SHOT)
    if tuple(data[:3]) != BG:
        return f"the greeter's background is {tuple(data[:3])}, not the lock's {BG}"
    asking = user_half(g)
    # Enter on no username: The STATUS row alone changes. The wrong
    # password's error must be another text than this one.
    g.qmp.keys("ret")
    if not wait_for(lambda: user_half(g) != asking, 5):
        return "Enter on no username showed nothing"
    time.sleep(0.5)
    required = user_half(g)

    # A wrong password: The username asked for again, the screen as it
    # first was but for greetd's error in STATUS, the row below those the
    # username and the password are typed into.
    typed(g, TEST_USER)
    time.sleep(0.5)
    typed(g, "not-the-password", enter=False)
    fields = changed_rows(user_half(g), asking, w)
    if not fields:
        return "the typed username and password did not show"
    g.qmp.keys("ret")

    def error_shown() -> bool:
        shown = user_half(g)
        rows = changed_rows(shown, asking, w)
        return bool(rows) and min(rows) > max(fields) and shown != required
    if not wait_for(error_shown, 15):
        return f"the greeter did not ask again with greetd's error shown:\n{journal()}"
    # Nothing comes after the error, as a key held through PAM's delay and
    # repeated once it answered would bring.
    time.sleep(2)
    if user_half(g) == required:
        return "the greeter took a key nobody pressed after the wrong password"
    if sh(f"pgrep -u {TEST_USER} -x {SESSION}").returncode == 0:
        return "a wrong password started the session"

    # The right one starts the session as the user.
    typed(g, TEST_USER)
    time.sleep(0.5)
    typed(g, TEST_PASSWORD)
    if not wait_for(lambda: sh(f"pgrep -u {TEST_USER} -x {SESSION}").returncode == 0, 30):
        return f"the right password started no {SESSION} as {TEST_USER}:\n{journal()}"
    if not wait_for(lambda: sh("pgrep -x cage").returncode != 0, 10):
        return "the greeter outlived the login"
    return None


def main() -> int:
    if not guest.PROVISIONED.exists():
        guest.die("no provisioned image; run: tests/qemu/guest.py provision")
    binaries = build()
    guest.overlay(guest.RUN, guest.PROVISIONED)
    with Guest(guest.RUN, gpu="virtio", qmp=True) as g:
        for built, installed in binaries:
            g.push(built, f"/tmp/{built.name}")
            mode = "-o root -g root -m 4755" if installed.endswith("gordian_knot") else "-m 0755"
            g.ssh(f"sudo install -D {mode} /tmp/{built.name} {installed}")
        # The session's entry point, as the installer links it.
        g.ssh(f"sudo ln -sfn {BIN}/demiurge /usr/local/bin/demiurge")
        name = test_the_greeter_logs_in_through_greetd_in_cage.__name__
        failure = test_the_greeter_logs_in_through_greetd_in_cage(g)
    if failure:
        log("ERROR", f"{name}: {failure}")
        return 1
    log("INFO", f"{name}: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
