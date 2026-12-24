#!/usr/bin/env python3
"""
DEMIURGE's PKGBUILD in the QEMU guest: The package makepkg builds from this
tree (on the host, where it installs nothing), what namcap says of it, its
install by pacman, a login to its session and its removal.

    tests/qemu/package_test.py [-k NAME]
"""

import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from guest import BINARIES, GUEST_USER, REPO, TEST_PASSWORD, Guest, log  # noqa: E402
from install_test import GREETD, LOCATION, SERVICES, Desk  # noqa: E402

PKGBUILD = REPO / "contrib" / "arch" / "PKGBUILD"
OUT = Path("/tmp/demiurge-pkg")
BIN = "/usr/lib/demiurge/bin"


def version() -> str:
    pkgver = re.search(r"^pkgver=(\S+)$", PKGBUILD.read_text(), re.M).group(1)
    workspace = tomllib.loads((REPO / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    if pkgver != workspace:
        guest.die(f"the PKGBUILD's pkgver {pkgver} is not the workspace's {workspace}")
    return pkgver


def makepkg() -> None:
    version()
    OUT.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, BUILDDIR=str(OUT), PKGDEST=str(OUT), SRCDEST=str(OUT), LOGDEST=str(OUT))
    subprocess.run(["makepkg", "-f", "--noconfirm"], cwd=PKGBUILD.parent, env=env, check=True)


def test_the_pkgbuild_installs_logs_in_and_removes_demiurge(d: Desk, pkg: str, ver: str) -> str | None:
    lint = d.sh(f"namcap {pkg}")
    log("INFO", "namcap:\n" + lint.stdout.rstrip())
    setuid = f"File ({BIN.lstrip('/')}/gordian_knot) is setuid or setgid."
    if lint.returncode != 0 or setuid not in lint.stdout or " E: " in lint.stdout:
        return f"namcap, which should name gordian_knot's setuid bit and no error, exited {lint.returncode}:\n{lint.stdout}{lint.stderr}"

    out = d.sh(f"sudo -n pacman -U --noconfirm {pkg}")
    if out.returncode != 0:
        return f"pacman -U failed:\n{out.stdout}{out.stderr}"
    files = [f for f in d.sh("pacman -Qlq demiurge").stdout.split() if not f.endswith("/")]
    if missing := [name for name in BINARIES if f"{BIN}/{name}" not in files]:
        return f"the package holds no {', '.join(missing)} in {BIN}"
    if d.sh(f"stat -c %a:%U {BIN}/gordian_knot").stdout.strip() != "4755:root":
        return "gordian_knot is not setuid root"
    if "/etc/xdg/demiurge/settings.toml" not in files or "/etc/xdg/demiurge/config.toml" in files:
        return "the system's config is not the package's /etc/xdg/demiurge/settings.toml"

    # The scriptlet pacman installed, called as pacman calls it on an upgrade:
    # From v0.10.0 it says where the config files went, and from this version
    # it says nothing.
    def upgraded_from(old: str) -> str:
        return d.sh(f"bash -c '. /var/lib/pacman/local/demiurge-{ver}-1/install && post_upgrade {ver}-1 {old}'").stdout

    if "settings.toml (was config.toml), cherrypie.toml and abraxas.toml" not in upgraded_from("0.10.0-1"):
        return f"an upgrade from 0.10.0 is not told where the config files went:\n{upgraded_from('0.10.0-1')}"
    if upgraded_from(f"{ver}-1"):
        return f"an upgrade from {ver} is told of a move it does not make:\n{upgraded_from(f'{ver}-1')}"

    # A login through greetd, the package's greeter config copied in place.
    if not d.ok(f"echo '{d.user}:{TEST_PASSWORD}' | sudo -n chpasswd"
                f" && sudo -n install -m 0644 /usr/share/demiurge/greetd.toml {GREETD}"
                " && sudo -n loginctl enable-linger $USER"):
        return "the guest could not be readied for the login"
    d.write("demiurge/abraxas.toml", LOCATION)
    try:
        d.log_in()
        if (exe := d.sh(f"readlink /proc/$(pgrep -u {d.user} -x demiurge)/exe").stdout.strip()) != f"{BIN}/demiurge":
            return f"the session runs {exe!r}"
        d.serves()
        for unit in SERVICES:
            # ABRAXAS is undumpable in its sandbox, its /proc/PID/exe closed
            # even to its user: The unit says what it runs.
            start = d.as_user(f"systemctl --user show -p ExecStart --value {unit}").stdout
            if f"path={BIN}/{unit.removesuffix('.service')} " not in start:
                return f"{unit} runs {start.strip()!r}"
    finally:
        d.leave()

    out = d.sh("sudo -n pacman -R --noconfirm demiurge")
    if out.returncode != 0:
        return f"pacman -R failed:\n{out.stdout}{out.stderr}"
    left = d.g.there(*files, "/usr/lib/demiurge", "/usr/share/demiurge", "/etc/xdg/demiurge")
    left += d.sh("find /etc -name '*.pacsave' -path '*demiurge*' -o -name 'gordian_knot.pacsave'").stdout.split()
    if left:
        return "pacman -R left behind:\n" + "\n".join(left)
    return None


def ready(g: Guest) -> tuple[Desk, str, str]:
    ver = version()
    pkg = f"demiurge-{ver}-1-x86_64.pkg.tar.zst"
    g.push(OUT / pkg, f"/tmp/{pkg}")
    return Desk(g, GUEST_USER, BIN), f"/tmp/{pkg}", ver


if __name__ == "__main__":
    sys.exit(guest.stage(globals(), makepkg, ready))
