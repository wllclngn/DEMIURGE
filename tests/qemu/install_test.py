#!/usr/bin/env python3
"""
DEMIURGE's installer in the QEMU guest, from this tree's release binaries:
What it puts in for a user and for an account root names, as an arch-chroot
runs it, the greeter it sets greetd up with and the sessions the account logs
in to there, an update from inside one, and what an uninstall leaves.

    tests/qemu/install_test.py [-k NAME]
"""

import json
import re
import shlex
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from guest import BINARIES, GUEST_USER, REPO, TEST_PASSWORD, TEST_USER, Fail, Guest, log, wait_for  # noqa: E402

PREFIX = "/usr/local/lib/demiurge"
BIN = f"{PREFIX}/bin"
UNITS = ".config/systemd/user"
SERVICES = ("abraxas.service", "cherrypie.service")
GREETD = "/etc/greetd/config.toml"
GNOSIS_ENTRY = "/usr/share/applications/gnosis.desktop"
CRTC = shlex.quote(str(Path(__file__).resolve().parent / "crtc.py"))
# The greeter's background, the lock's own.
BACKGROUND = (0x12, 0x12, 0x12)
# How long nvidia-drm holds a commit that switches a lit head off.
HELD = 3.0
# Greenwich, for ABRAXAS, which runs nowhere without a place.
LOCATION = "[location]\nlatitude = 51.48\nlongitude = 0.0\n"


class Desk:
    """DEMIURGE installed in the guest, its binaries in `bin`, and `user`'s
    sessions in it through greetd's greeter."""

    def __init__(self, g: Guest, user: str = TEST_USER, bin: str = BIN):
        self.g, self.user, self.bin = g, user, bin
        self.home = f"/home/{user}"
        # What runs a command as the account, its `systemctl --user` reaching
        # the account's own manager.
        self.account = f"sudo -n -u {user} env -u SUDO_USER XDG_RUNTIME_DIR=/run/user/$(id -u {user})"
        self.sh, self.ok = g.sh, g.ok

    def bring(self) -> None:
        """The release binaries, where the installer finds them built."""
        release = guest.release()
        self.g.ssh(f"mkdir -p {release}")
        for name in BINARIES:
            self.g.push(release / name, f"{release}/{name}")

    def installer(self, command: str, by: str = "") -> str:
        """`./install.py` run as the ssh user, or as whom `by` runs what
        follows it, and what it said."""
        out = self.sh(f"cd {shlex.quote(str(REPO))} && {by} python3 install.py {command} -y --skip-build")
        if out.returncode != 0:
            raise Fail(f"{by} ./install.py {command} failed:\n{out.stdout}{out.stderr}")
        return out.stdout

    def furnish(self) -> None:
        """DEMIURGE installed for the account, which has never logged in, by
        root as an arch-chroot does it, unless it is there from before."""
        if not self.g.there(BIN):
            self.installer(f"--user {self.user}", by="sudo -n")

    def greetd(self) -> str:
        """greetd's config and whether a boot starts it."""
        return self.sh(f"sha256sum {GREETD}; systemctl is-enabled greetd.service").stdout

    def as_user(self, command: str) -> subprocess.CompletedProcess:
        return self.sh(f"{self.account} {command}")

    def write(self, name: str, text: str) -> None:
        """`text` as the account's own file `name` in its ~/.config."""
        path = f"{self.home}/.config/{name}"
        out = self.sh(f"{self.account} mkdir -p {path.rpartition('/')[0]} && {self.account} tee {path} > /dev/null << 'EOF'\n{text}EOF")
        if out.returncode != 0:
            raise Fail(f"{path} could not be written: {out.stderr}")

    def settle(self, *changes: tuple[str, str]) -> None:
        """The account's config: The one DEMIURGE ships, with `changes` made
        to it."""
        settings = (REPO / "config.default.toml").read_text()
        for key, value in changes:
            settings, found = re.subn(rf"^{key} = .*$", f"{key} = {value}", settings, flags=re.M)
            if found != 1:
                raise Fail(f"config.default.toml has {found} lines for {key}")
        self.write("demiurge/settings.toml", settings)
        self.write("demiurge/abraxas.toml", LOCATION)

    def journal(self) -> str:
        return self.sh("sudo -n journalctl -b --no-pager -o short-monotonic -u greetd -t demiurge -t abraxas -t cherrypie"
                       " | tail -n 60").stdout

    def runs(self) -> bool:
        return self.ok(f"pgrep -u {self.user} -x demiurge")

    def leave(self) -> None:
        """No session, and no greeter."""
        self.sh(f"sudo -n systemctl stop greetd; sudo -n pkill -u {self.user} -x demiurge;"
                " for i in $(seq 50); do pgrep -x demiurge > /dev/null || break; sleep 0.1; done")

    def greeter(self) -> None:
        """greetd started afresh, and its greeter in cage on the screen."""
        self.leave()
        self.sh("sudo -n systemctl start greetd")
        if not wait_for(lambda: self.ok(f"pgrep -x cage && pgrep -f -- '^{self.bin}/gordian_knot --login'"), 20):
            raise Fail(f"greetd never started cage and the greeter:\n{self.journal()}")
        # The greeter's panels, drawn before it is typed into.
        time.sleep(2)

    def answer(self, password: str = TEST_PASSWORD) -> None:
        """The account's name and its password typed into the greeter, and the
        session that follows: demiurge up as the account, and cage gone."""
        self.g.qmp.typed(self.user, enter=True)
        time.sleep(0.5)
        self.g.qmp.typed(password, enter=True)
        if not wait_for(self.runs, 30):
            raise Fail(f"logging in through the greeter started no demiurge:\n{self.journal()}")
        if not wait_for(lambda: not self.ok("pgrep -x cage"), 10):
            raise Fail("the greeter outlived the login")

    def log_in(self) -> None:
        self.greeter()
        self.answer()

    def serves(self) -> None:
        """The session's own ABRAXAS and cherrypie, up beside it."""
        for unit in SERVICES:
            if not wait_for(lambda: self.as_user(f"systemctl --user is-active --quiet {unit}").returncode == 0, 20):
                raise Fail(f"the session never ran {unit}:\n"
                           + self.as_user(f"systemctl --user status demiurge.target {unit} --no-pager").stdout + self.journal())

    def heads(self) -> list[list]:
        """Each lit head, and who drew what it shows."""
        return json.loads(self.sh(f"sudo -n python3 {CRTC} heads").stdout)

    def end(self, seconds: int) -> list[dict]:
        """The session ended, and what its heads did in the seconds after."""
        out = self.sh(f"sudo -n python3 {CRTC} end demiurge {seconds}", timeout=seconds + 30)
        if out.returncode != 0:
            raise Fail(f"the session could not be watched ending: {out.stderr.strip()}")
        return [json.loads(line) for line in out.stdout.splitlines()]


def check_installed(d: Desk, home: str) -> None:
    if missing := [name for name in BINARIES if not d.ok(f"test -x {BIN}/{name}")]:
        raise Fail(f"{BIN} was not given {', '.join(missing)}")
    if (mode := d.sh(f"stat -c %a:%U {BIN}/gordian_knot").stdout.strip()) != "4755:root":
        raise Fail(f"gordian_knot is {mode}, not setuid root")
    if (link := d.sh("readlink /usr/local/bin/demiurge").stdout.strip()) != f"{BIN}/demiurge":
        raise Fail(f"/usr/local/bin/demiurge links to {link!r}")
    # As GIO answers its programs, a type of each kind GNOSIS opens: A
    # folder, an archive, and a tar under gzip by both its names.
    for kind in ("inode/directory", "application/zip", "application/x-compressed-tar", "application/gzip"):
        if "gnosis.desktop" not in (asked := d.sh(f"gio mime {kind}").stdout):
            raise Fail(f"{GNOSIS_ENTRY} is no opener of {kind}: {asked!r}")
    wanted = [f"{home}/{UNITS}/demiurge.target.wants/{unit}" for unit in SERVICES]
    if (linked := d.g.there(*wanted)) != wanted:
        raise Fail(f"of {wanted} only {linked} are enabled")


def check_removed(d: Desk, home: str) -> None:
    if left := d.g.there(PREFIX, "/usr/local/bin/demiurge", "/usr/share/wayland-sessions/demiurge.desktop", GNOSIS_ENTRY,
                         "/etc/pam.d/gordian_knot", f"{GREETD}.bak",
                         *(f"{home}/{UNITS}/{unit}" for unit in (*SERVICES, "demiurge.target", "demiurge.target.wants"))):
        raise Fail(f"the uninstall left {', '.join(left)}")
    if not d.g.there(f"{home}/.config/demiurge/settings.toml"):
        raise Fail(f"{home}'s config went with the uninstall")


def test_a_users_install_leaves_greetd_alone_and_comes_off_whole(d: Desk) -> str | None:
    """`--tty`: Login stays where it was."""
    home = f"/home/{GUEST_USER}"
    # Lingering keeps the user's manager past each ssh command's login, as a
    # logged-in user's is.
    if not d.ok("sudo -n loginctl enable-linger $USER"):
        return "the guest's user manager could not be kept"
    d.installer("--tty")
    check_installed(d, home)
    if (now := d.greetd()) != d.own:
        return f"./install.py --tty touched greetd:\n{d.own}->\n{now}"
    d.installer("uninstall")
    check_removed(d, home)
    if (now := d.greetd()) != d.own:
        return f"uninstalling a --tty install touched greetd:\n{d.own}->\n{now}"
    return None


def test_a_root_install_sets_up_an_account_and_the_greeter(d: Desk) -> str | None:
    d.furnish()
    check_installed(d, d.home)
    if foreign := d.sh(f"sudo -n find {d.home} ! -user {d.user}").stdout.strip():
        return f"the root install left what {d.user} does not own in its home:\n{foreign}"
    config = d.sh(f"cat {GREETD}").stdout
    if f"{BIN}/gordian_knot --login" not in config or not d.ok("systemctl is-enabled --quiet greetd.service"):
        return f"the root install did not set greetd up with the greeter:\n{config}"
    if not d.ok(f"sudo -n cmp {shlex.quote(str(REPO / 'config.default.toml'))} {d.home}/.config/demiurge/settings.toml"):
        return f"{d.user}'s settings.toml is not the config DEMIURGE ships"
    return None


def user_panel(d: Desk) -> list[bytes]:
    """The rows of the screen's lower half, where the USER panel is: What the
    greeter asks, what is typed and the status, without the SYSTEM panel's
    clock."""
    w, h, rgb = d.g.qmp.screendump()
    return [rgb[y * w * 3:(y + 1) * w * 3] for y in range(h // 2, h)]


def changed(now: list[bytes], then: list[bytes]) -> list[int]:
    """The rows two of those differ in."""
    return [y for y, (a, b) in enumerate(zip(now, then, strict=True)) if a != b]


def test_the_greeter_asks_again_after_a_wrong_password(d: Desk) -> str | None:
    d.furnish()
    d.greeter()
    if (vt := d.sh("cat /sys/class/tty/tty0/active").stdout.strip()) != "tty1":
        return f"the greeter is not on VT 1 but on {vt}"
    if not wait_for(lambda: len(set(b"".join(user_panel(d))[::3])) > 2, 10):
        return "the greeter drew no panels"
    if (corner := tuple(d.g.qmp.screendump()[2][:3])) != BACKGROUND:
        return f"the greeter's background is {corner}, not the lock's {BACKGROUND}"
    asking = user_panel(d)
    # Enter on no username: The STATUS row alone changes. The wrong
    # password's error must be another text than this one.
    d.g.qmp.keys("ret")
    if not wait_for(lambda: changed(user_panel(d), asking), 5):
        return "Enter on no username showed nothing"
    time.sleep(0.5)
    required = user_panel(d)

    # A wrong password: The username asked for again, the screen as it first
    # was but for greetd's error in STATUS, the row below those the username
    # and the password are typed into.
    d.g.qmp.typed(d.user, enter=True)
    time.sleep(0.5)
    d.g.qmp.typed("not-the-password")
    fields = changed(user_panel(d), asking)
    if not fields:
        return "the typed username and password did not show"
    d.g.qmp.keys("ret")

    def refused() -> bool:
        rows = changed(shown := user_panel(d), asking)
        return bool(rows) and min(rows) > max(fields) and shown != required
    if not wait_for(refused, 15):
        return f"the greeter did not ask again with greetd's error shown:\n{d.journal()}"
    # Nothing comes after the error, as a key held through PAM's delay and
    # repeated once it answered would bring.
    time.sleep(2)
    if user_panel(d) == required:
        return "the greeter took a key nobody pressed after the wrong password"
    if d.runs():
        return "a wrong password started the session"
    d.answer()
    return None


def test_the_first_login_after_v0100_carries_its_config_files(d: Desk) -> str | None:
    """v0.10.0 kept DEMIURGE's config as config.toml and cherrypie's and
    ABRAXAS's in directories of their own: Each program carries its own as
    the session starts it. That session runs its own ABRAXAS and cherrypie,
    its children find its binaries first, and what it logs is the journal's."""
    d.furnish()
    d.leave()
    config = f"{d.home}/.config"
    d.sh(f"sudo -n rm -rf {config}/demiurge {d.home}/.local/state/abraxas /tmp/which")
    # A startup command, which the session is told by.
    d.write("demiurge/config.toml", "[startup]\ncommands = [\"sh -c 'command -v gordian_knot medusa > /tmp/which'\"]\n")
    d.write("cherrypie/config.toml", "[[rule]]\nclass = \"carried\"\nworkspace = 2\n")
    d.write("abraxas/config.toml", LOCATION)
    d.log_in()
    d.serves()

    pid = d.as_user("systemctl --user show -p MainPID --value cherrypie.service").stdout.strip()
    if (exe := d.sh(f"sudo -n readlink /proc/{pid}/exe").stdout.strip()) != f"{BIN}/cherrypie":
        return f"cherrypie.service runs {exe!r}"
    if not wait_for(lambda: d.ok("test -s /tmp/which"), 10):
        return "the session's startup command never ran"
    if (which := d.sh("cat /tmp/which").stdout.split()) != [f"{BIN}/gordian_knot", f"{BIN}/medusa"]:
        return f"the session's children find {which!r} first"
    if not d.sh("sudo -n journalctl -b -q --no-pager -o cat -t demiurge").stdout.strip():
        return f"nothing demiurge logged is in the journal:\n{d.journal()}"

    holds = {"settings.toml": "command -v gordian_knot medusa", "cherrypie.toml": 'class = "carried"',
             "abraxas.toml": "latitude = 51.48"}

    def lacking() -> str | None:
        for name, text in holds.items():
            if text not in d.sh(f"sudo -n cat {config}/demiurge/{name}").stdout:
                return f"{name} does not hold what v0.10.0's file did"
        if left := d.g.there(f"{config}/demiurge/config.toml", f"{config}/abraxas", f"{config}/cherrypie"):
            return f"{', '.join(left)} outlived the first login"
        if not d.g.there(f"{d.home}/.local/state/abraxas/daemon.pid"):
            return "ABRAXAS's pid file is not in its state directory"
        return None

    # A unit is active as its process starts, which is before it has carried.
    if not wait_for(lambda: lacking() is None, 10):
        return f"{lacking()}:\n{d.sh(f'sudo -n find {config} {d.home}/.local -maxdepth 3').stdout}{d.journal()}"
    return None


def test_an_update_leaves_the_session_it_is_run_in(d: Desk) -> str | None:
    """The compositor is the one it was, on the config it had, and ABRAXAS
    and cherrypie run anew."""
    d.furnish()
    if not d.runs():
        d.settle()
        d.log_in()
    d.serves()

    def running() -> list[str]:
        pids = [d.as_user(f"systemctl --user show -p MainPID --value {unit}").stdout.strip() for unit in SERVICES]
        return [d.sh(f"pgrep -u {d.user} -x demiurge").stdout.strip(), *pids]

    config = f"sudo -n cat {d.home}/.config/demiurge/settings.toml"
    sudoers = f"/etc/sudoers.d/{d.user}"
    before, was = running(), d.sh(config).stdout
    d.sh(f"echo '{d.user} ALL=(ALL) NOPASSWD: ALL' | sudo -n tee {sudoers} > /dev/null")
    try:
        said = d.installer("update", by=d.account)
    finally:
        d.sh(f"sudo -n rm {sudoers}")
    d.serves()
    after = running()
    if after[0] != before[0] or not after[0]:
        return f"the update did not leave the session running: demiurge was {before[0]!r} and is {after[0]!r}"
    if d.sh(config).stdout != was:
        return "the update changed the config the session runs on"
    for unit, then, now in zip(SERVICES, before[1:], after[1:]):
        if then == now:
            return f"{unit} runs on from before the update, as {now}:\n{said}"
    return None


def test_a_logout_keeps_the_monitor_lit_until_the_greeter(d: Desk) -> str | None:
    d.furnish()
    d.settle()
    d.log_in()
    time.sleep(3)
    seen = d.end(8)
    lit = seen[0]["heads"]
    if not lit:
        return f"no head was lit before the logout: {seen[0]}"
    for line in seen:
        log("INFO", f"  {line['at']:6.3f} s  {'session' if line['runs'] else '       '}  "
                    f"{', '.join(f'{head} on {by}' for head, by in line['heads']) or 'dark'}")
    gone = next((line["at"] for line in seen if not line["runs"]), None)
    greeter = next((line["at"] for line in seen if any(by == "cage" for _, by in line["heads"])), None)
    if gone is None or greeter is None:
        return f"the session ended after {gone} s and the greeter drew after {greeter} s of the 8 watched"
    dark = next((line["at"] for line in seen if len(line["heads"]) < len(lit)), None)
    if dark is not None:
        return f"a head went dark {dark} s after the logout"
    log("INFO", f"  session gone after {gone:.2f} s, the greeter's first frame after {greeter:.2f} s,"
                f" the longest wait on the card {max(line['read'] for line in seen):.2f} s")
    return None if greeter < HELD else f"the greeter's first frame came {greeter} s after the logout"


def test_a_session_ends_at_once_with_its_monitors_off(d: Desk) -> str | None:
    """What a session puts back on a head as it ends, ABRAXAS's gamma among
    it, does not wait where the head is powered off."""
    d.furnish()
    d.settle(("dpms_off_seconds", "3"))
    d.log_in()
    d.as_user(f"{BIN}/abraxas --set 2900 0")
    if not wait_for(lambda: not d.heads(), 20):
        return f"the idle session never powered its monitors off: {d.heads()}"
    seen = d.end(8)
    gone = next((line["at"] for line in seen if not line["runs"]), None)
    log("INFO", f"  session gone after {gone} s with its monitors off")
    return None if gone is not None and gone < HELD else f"the session was gone {gone} s after it was asked to end"


def test_a_root_uninstall_gives_greetd_its_own_config_back(d: Desk) -> str | None:
    d.furnish()
    d.leave()
    d.installer(f"--user {d.user} uninstall", by="sudo -n")
    check_removed(d, d.home)
    if (now := d.greetd()) != d.own:
        return f"the uninstall did not give greetd back its own config:\n{d.own}->\n{now}"
    return None


def ready(g: Guest) -> tuple[Desk]:
    d = Desk(g)
    d.bring()
    d.own = d.greetd()
    return (d,)


if __name__ == "__main__":
    sys.exit(guest.stage(globals(), guest.release, ready))
