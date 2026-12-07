#!/usr/bin/env python3
"""
DEMIURGE's installer in the QEMU guest, from this tree's release binaries:
`./install.py --tty`, run by a user, installs DEMIURGE and leaves greetd
alone, and its uninstall takes DEMIURGE away whole; `./install.py --user gk`,
run as root as an arch-chroot runs it, installs DEMIURGE for an account that
has never logged in, leaving nothing in its home the account does not own,
and sets greetd up with GORDIAN KNOT's greeter, through which the account
logs in to a session running its own ABRAXAS, cherrypie and MEDUSA; and the
uninstall gives greetd back its own config and keeps DEMIURGE's. Over
v0.9.0's install, `./install.py update` moves it: Its directory a link to the
new one until the next boot and gone at the first update after one, its
units retired, ABRAXAS's ZIP database and weather cache removed and greetd's
config pointed at the new directory.

    tests/qemu/install_test.py          (after tests/qemu/guest.py provision)
"""

import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from guest import BUILD_DIR, GUEST_USER, REPO, TEST_PASSWORD, TEST_USER, Guest, log  # noqa: E402

# What the installer reads from the source tree besides the binaries.
SOURCE = ["install.py", "manifest.py", "config.default.toml",
          "contrib/systemd/demiurge.target", "contrib/systemd/abraxas.service",
          "contrib/systemd/cherrypie.service", "contrib/greetd/config.toml"]
PREFIX = "/usr/local/lib/demiurge"
BIN = f"{PREFIX}/bin"
UNITS = ".config/systemd/user"
GREETD = "/etc/greetd/config.toml"
GNOSIS_ENTRY = "/usr/share/applications/gnosis.desktop"
BINARIES = ["demiurge", "gordian_knot", "abraxas", "cherrypie", "medusa", "gnosis"]
KEYS = {"-": "minus", " ": "spc"}

# v0.9.0's install as its installer left it: A directory a stack, its
# compositor demiurge-wl-tty, and ABRAXAS and cherrypie as instances of unit
# templates under demiurge-wayland.target.
OLD_BIN = f"{PREFIX}/wayland/bin"
OLD_WM = "demiurge-wl-tty"
OLD_UNITS = {
    "demiurge-wayland.target": "[Unit]\nDescription=DEMIURGE Wayland graphical session\n"
                               "BindsTo=graphical-session.target\nWants=graphical-session-pre.target\n"
                               "After=graphical-session-pre.target\n",
    **{f"{name}@.service": f"[Unit]\nPartOf=graphical-session.target\nAfter=graphical-session.target\n\n"
                           f"[Service]\nExecStart=/usr/local/lib/demiurge/%i/bin/{name}\n\n"
                           f"[Install]\nWantedBy=demiurge-%i.target\n" for name in ("abraxas", "cherrypie")},
}


def wait_for(pred, timeout: float, step: float = 0.5) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if pred():
            return True
        time.sleep(step)
    return pred()


def build() -> list[Path]:
    env = dict(os.environ, CARGO_TARGET_DIR=str(BUILD_DIR))
    packages = [arg for p in BINARIES for arg in ("-p", p)]
    subprocess.run(["cargo", "build", "--release", *packages], cwd=REPO, env=env, check=True)
    return [BUILD_DIR / "release" / b for b in BINARIES]


class Run:
    def __init__(self, g: Guest):
        self.g = g

    def sh(self, cmd: str) -> subprocess.CompletedProcess:
        return self.g.ssh(cmd, check=False, capture=True)

    def ok(self, cmd: str) -> bool:
        return self.sh(cmd).returncode == 0

    def install(self, flags: str, user: str | None = None) -> subprocess.CompletedProcess:
        """The installer run as the ssh user, or as root for `user`."""
        run = f"sudo -n python3 install.py --user {user}" if user else "python3 install.py"
        return self.sh(f"cd /tmp/demiurge-src && {run} {flags} -y --skip-build")

    def greetd(self) -> str:
        return self.sh(f"sha256sum {GREETD} 2>/dev/null; systemctl is-enabled greetd.service").stdout

    def typed(self, text: str) -> None:
        for c in text:
            self.g.qmp.keys(KEYS.get(c, c))
            time.sleep(0.05)
        time.sleep(0.2)
        self.g.qmp.keys("ret")


def as_user(user: str, cmd: str) -> str:
    """`cmd` as `user`, its `systemctl --user` reaching that user's manager."""
    return f"sudo -n -u {user} env XDG_RUNTIME_DIR=/run/user/$(id -u {user}) {cmd}"


def check_installed(r: Run, home: str) -> str | None:
    for name in BINARIES:
        if not r.ok(f"test -x {BIN}/{name}"):
            return f"{BIN}/{name} was not installed"
    mode = r.sh(f"stat -c %a {BIN}/gordian_knot").stdout.strip()
    if mode != "4755":
        return f"gordian_knot is mode {mode}, not setuid root"
    link = r.sh("readlink /usr/local/bin/demiurge").stdout.strip()
    if link != f"{BIN}/demiurge":
        return f"/usr/local/bin/demiurge links to {link!r}"
    if "MimeType=inode/directory;" not in r.sh(f"cat {GNOSIS_ENTRY}").stdout:
        return f"{GNOSIS_ENTRY} does not take inode/directory"
    for unit in ("abraxas.service", "cherrypie.service"):
        if not r.ok(f"sudo -n test -e {home}/{UNITS}/demiurge.target.wants/{unit}"):
            return f"{unit} was not enabled under demiurge.target in {home}"
    return None


def check_removed(r: Run, home: str) -> str | None:
    for gone in (PREFIX, "/usr/local/bin/demiurge", f"/usr/local/bin/{OLD_WM}",
                 "/usr/share/wayland-sessions/demiurge.desktop", GNOSIS_ENTRY, "/etc/pam.d/gordian_knot",
                 f"{GREETD}.bak",
                 *(f"{home}/{UNITS}/{unit}" for unit in ("abraxas.service", "cherrypie.service", "demiurge.target",
                                                         "demiurge.target.wants", *OLD_UNITS,
                                                         "demiurge-wayland.target.wants"))):
        if r.ok(f"sudo -n test -e {gone} -o -L {gone}"):
            return f"{gone} outlived the uninstall"
    if not r.ok(f"sudo -n test -e {home}/.config/demiurge/config.toml"):
        return f"{home}'s config went with the uninstall"
    return None


def greeter(r: Run) -> bool:
    return f"{BIN}/gordian_knot --login" in r.sh(f"cat {GREETD}").stdout


def login(r: Run, home: str) -> str | None:
    """Log in as TEST_USER through greetd's greeter; the session it starts
    runs its own ABRAXAS and cherrypie, and its children find its binaries
    first."""
    def journal() -> str:
        return r.sh("sudo journalctl -b -u greetd --no-pager -o cat | tail -n 30").stdout

    r.sh(f"sudo -n -u {TEST_USER} tee {home}/.config/demiurge/config.toml > /dev/null << 'EOF'\n[startup]\n"
         "commands = [\"sh -c 'command -v gordian_knot medusa > /tmp/which'\"]\nEOF")
    r.sh("sudo systemctl restart greetd")
    if not wait_for(lambda: r.ok(f"pgrep -x cage && pgrep -f -- '^{BIN}/gordian_knot --login'"), 20):
        return f"greetd never started cage and the greeter:\n{journal()}"
    # The greeter's panels drawn before typing into them.
    time.sleep(2)
    r.typed(TEST_USER)
    time.sleep(0.5)
    r.typed(TEST_PASSWORD)
    if not wait_for(lambda: r.ok(f"pgrep -u {TEST_USER} -x demiurge"), 30):
        return f"logging in through the greeter started no demiurge:\n{journal()}"
    for unit in ("abraxas.service", "cherrypie.service"):
        if not wait_for(lambda: r.ok(as_user(TEST_USER, f"systemctl --user is-active --quiet {unit}")), 20):
            return (f"the session never ran {unit}:\n"
                    + r.sh(as_user(TEST_USER, f"systemctl --user status demiurge.target {unit} --no-pager")).stdout
                    + r.sh(f"pgrep -a -u {TEST_USER}; sudo journalctl -b --no-pager -o short-monotonic"
                           " -t demiurge -t greetd -u greetd | tail -n 60").stdout)
    pid = r.sh(as_user(TEST_USER, "systemctl --user show -p MainPID --value cherrypie.service")).stdout.strip()
    exe = r.sh(f"sudo -n readlink /proc/{pid}/exe").stdout.strip()
    if exe != f"{BIN}/cherrypie":
        return f"cherrypie.service runs {exe!r}"
    if not wait_for(lambda: r.ok("test -s /tmp/which"), 10):
        return "the session's startup command never ran"
    which = r.sh("cat /tmp/which").stdout.split()
    if which != [f"{BIN}/gordian_knot", f"{BIN}/medusa"]:
        return f"the session's children find {which!r} first"
    return None


def plant_v090(r: Run, home: str) -> str | None:
    """v0.9.0's install for the ssh user, greetd's config backed up and
    naming its greeter, as its installer left them, and ABRAXAS's ZIP
    database and weather cache beside its config."""
    planted = [f"sudo -n install -d {OLD_BIN}", f"sudo -n ln -s {OLD_BIN}/{OLD_WM} /usr/local/bin/{OLD_WM}",
               f"sudo -n cp -a {GREETD} {GREETD}.bak", "sudo -n systemctl enable greetd.service",
               f"mkdir -p {home}/{UNITS}/demiurge-wayland.target.wants {home}/.config/abraxas",
               f"touch {home}/.config/abraxas/us_zipcodes.bin {home}/.config/abraxas/weather_cache.json"]
    for name in BINARIES:
        mode = "4755" if name == "gordian_knot" else "755"
        planted.append(f"sudo -n install -m{mode} /tmp/demiurge-build/release/{name} "
                       f"{OLD_BIN}/{OLD_WM if name == 'demiurge' else name}")
    for unit, text in OLD_UNITS.items():
        planted.append(f"cat > {home}/{UNITS}/{unit} << 'EOF'\n{text}EOF")
    for name in ("abraxas", "cherrypie"):
        planted.append(f"ln -s {home}/{UNITS}/{name}@.service "
                       f"{home}/{UNITS}/demiurge-wayland.target.wants/{name}@wayland.service")
    greetd = (REPO / "contrib" / "greetd" / "config.toml").read_text().replace("/usr/local/bin/gordian_knot",
                                                                              f"{OLD_BIN}/gordian_knot")
    planted.append(f"sudo -n tee {GREETD} > /dev/null << 'EOF'\n{greetd}EOF")
    for cmd in planted:
        if (out := r.sh(cmd)).returncode != 0:
            return f"v0.9.0's install could not be planted: {cmd}\n{out.stdout}{out.stderr}"
    return None


def check_moved(r: Run, home: str) -> str | None:
    """v0.9.0's install moved: Its directory a link to the new one, its link,
    its units and ABRAXAS's ZIP database and weather cache gone, and
    greetd's config naming the new directory."""
    if (link := r.sh(f"readlink {OLD_BIN}").stdout.strip()) != "../bin":
        return f"{OLD_BIN} is no link to ../bin but {link!r}"
    if (lock := r.sh(f"readlink -f {OLD_BIN}/gordian_knot").stdout.strip()) != f"{BIN}/gordian_knot":
        return f"{OLD_BIN}/gordian_knot reaches {lock!r}"
    for gone in (f"/usr/local/bin/{OLD_WM}", *(f"{home}/{UNITS}/{unit}" for unit in OLD_UNITS),
                 f"{home}/{UNITS}/demiurge-wayland.target.wants", f"{home}/.config/abraxas/us_zipcodes.bin",
                 f"{home}/.config/abraxas/weather_cache.json"):
        if r.ok(f"test -e {gone} -o -L {gone}"):
            return f"{gone} outlived the update"
    if not greeter(r) or OLD_BIN in (text := r.sh(f"cat {GREETD}").stdout):
        return f"the update did not point greetd's config at {BIN}:\n{text}"
    return None


def test(g: Guest) -> str | None:
    r = Run(g)
    # Lingering keeps the user manager past each ssh command's login, as a
    # logged-in user's is.
    if not r.ok("sudo -n loginctl enable-linger $USER"):
        return "the guest's user manager could not be kept"
    original = r.greetd()
    home = f"/home/{GUEST_USER}"

    out = r.install("--tty")
    if out.returncode != 0:
        return f"./install.py --tty failed:\n{out.stdout}{out.stderr}"
    if (e := check_installed(r, home)) is not None:
        return e
    if r.greetd() != original:
        return f"./install.py --tty touched greetd:\n{original}->\n{r.greetd()}"

    out = r.install("uninstall")
    if out.returncode != 0:
        return f"./install.py uninstall failed:\n{out.stdout}{out.stderr}"
    if (e := check_removed(r, home)) is not None:
        return e
    if r.greetd() != original:
        return f"uninstalling a --tty install touched greetd:\n{original}->\n{r.greetd()}"

    # v0.9.0's install, moved by an update and its old directory taken away
    # at the first update after a boot, which a link older than the boot is.
    if (e := plant_v090(r, home)) is not None:
        return e
    out = r.install("update")
    if out.returncode != 0:
        return f"./install.py update over v0.9.0's install failed:\n{out.stdout}{out.stderr}"
    if (e := check_installed(r, home) or check_moved(r, home)) is not None:
        return f"{e}\n{out.stdout}"
    r.sh(f"sudo -n touch -h -d @0 {OLD_BIN}")
    out = r.install("update")
    if out.returncode != 0:
        return f"./install.py update after a boot failed:\n{out.stdout}{out.stderr}"
    if r.ok(f"test -e {PREFIX}/wayland -o -L {PREFIX}/wayland"):
        return f"{PREFIX}/wayland outlived the first update after a boot:\n{out.stdout}"
    out = r.install("uninstall")
    if out.returncode != 0:
        return f"./install.py uninstall after the move failed:\n{out.stdout}{out.stderr}"
    if (e := check_removed(r, home)) is not None:
        return e
    if r.greetd() != original:
        return f"uninstalling the moved install did not give greetd back its own config:\n{original}->\n{r.greetd()}"

    # As an arch-chroot runs it: Root, for an account that has never logged in,
    # with no user manager to enable through.
    home = f"/home/{TEST_USER}"
    out = r.install("", user=TEST_USER)
    if out.returncode != 0:
        return f"./install.py --user {TEST_USER} as root failed:\n{out.stdout}{out.stderr}"
    if (e := check_installed(r, home)) is not None:
        return e
    if foreign := r.sh(f"sudo -n find {home} ! -user {TEST_USER}").stdout.strip():
        return f"the root install left what {TEST_USER} does not own in its home:\n{foreign}"
    if not greeter(r) or not r.ok("systemctl is-enabled --quiet greetd.service"):
        return f"the root install did not set greetd up with the greeter:\n{r.sh(f'cat {GREETD}').stdout}"
    # The location ABRAXAS reads, which no install writes.
    if not r.ok(f"sudo -n -u {TEST_USER} mkdir -p {home}/.config/abraxas"
                f" && printf '[location]\\nlatitude = 51.48\\nlongitude = 0.0\\n'"
                f" | sudo -n -u {TEST_USER} tee {home}/.config/abraxas/config.toml > /dev/null"):
        return f"{TEST_USER} could not write its ABRAXAS config"
    try:
        if (e := login(r, home)) is not None:
            return e
    finally:
        r.sh(f"sudo systemctl stop greetd; sudo pkill -u {TEST_USER} -x demiurge; sleep 2")

    out = r.install("uninstall", user=TEST_USER)
    if out.returncode != 0:
        return f"./install.py --user {TEST_USER} uninstall as root failed:\n{out.stdout}{out.stderr}"
    if (e := check_removed(r, home)) is not None:
        return e
    if r.greetd() != original:
        return f"the uninstall did not give greetd back its own config:\n{original}->\n{r.greetd()}"
    return None


def main() -> int:
    if not guest.PROVISIONED.exists():
        guest.die("no provisioned image; run: tests/qemu/guest.py provision")
    binaries = build()
    guest.overlay(guest.RUN, guest.PROVISIONED)
    with Guest(guest.RUN, gpu="virtio", qmp=True) as g:
        g.ssh("mkdir -p /tmp/demiurge-build/release /tmp/demiurge-src/contrib/systemd /tmp/demiurge-src/contrib/greetd")
        for b in binaries:
            g.push(b, f"/tmp/demiurge-build/release/{b.name}")
        for f in SOURCE:
            g.push(REPO / f, f"/tmp/demiurge-src/{f}")
        failure = test(g)
    name = "test_the_installer_installs_logs_in_and_removes_demiurge"
    if failure:
        log("ERROR", f"{name}: {failure}")
        log("ERROR", "0/1 passed")
        return 1
    log("INFO", f"{name}: ok")
    log("INFO", "1/1 passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
