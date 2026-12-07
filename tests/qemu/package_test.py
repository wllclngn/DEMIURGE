#!/usr/bin/env python3
"""
DEMIURGE's PKGBUILD in the QEMU guest: makepkg builds the package from this
tree (on the host, where it installs nothing), namcap passes it but for the
setuid binary it must carry, `pacman -U` installs it, greetd with the config
the package ships logs the user in to demiurge with ABRAXAS and
cherrypie running from /usr, and `pacman -R` leaves none of its files
behind.

    tests/qemu/package_test.py          (after tests/qemu/guest.py provision)
"""

import os
import re
import subprocess
import sys
import time
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from guest import GUEST_USER, REPO, TEST_PASSWORD, Guest, log  # noqa: E402
from install_test import GREETD, Run, wait_for  # noqa: E402

PKGBUILD = REPO / "contrib" / "arch" / "PKGBUILD"
OUT = Path("/tmp/demiurge-pkg")
BIN = "/usr/lib/demiurge/bin"


def version() -> str:
    pkgver = re.search(r"^pkgver=(\S+)$", PKGBUILD.read_text(), re.M).group(1)
    workspace = tomllib.loads((REPO / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    if pkgver != workspace:
        guest.die(f"the PKGBUILD's pkgver {pkgver} is not the workspace's {workspace}")
    return pkgver


def makepkg(ver: str) -> Path:
    OUT.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, BUILDDIR=str(OUT), PKGDEST=str(OUT), SRCDEST=str(OUT), LOGDEST=str(OUT))
    subprocess.run(["makepkg", "-f", "--noconfirm"], cwd=PKGBUILD.parent, env=env, check=True)
    return OUT / f"demiurge-{ver}-1-x86_64.pkg.tar.zst"


def test(g: Guest, pkg: Path) -> str | None:
    r = Run(g)
    g.push(pkg, f"/tmp/{pkg.name}")

    if not r.ok("sudo -n pacman -S --noconfirm --needed namcap"):
        return "namcap could not be installed in the guest"
    lint = r.sh(f"namcap /tmp/{pkg.name}").stdout
    log("INFO", "namcap:\n" + lint.rstrip())
    errors = [line for line in lint.splitlines() if " E: " in line and "setuid" not in line.lower()]
    if errors:
        return "namcap finds errors:\n" + "\n".join(errors)

    out = r.sh(f"sudo -n pacman -U --noconfirm /tmp/{pkg.name}")
    if out.returncode != 0:
        return f"pacman -U failed:\n{out.stdout}{out.stderr}"
    files = [f for f in r.sh("pacman -Qlq demiurge").stdout.split() if not f.endswith("/")]
    for name in ("demiurge", "gordian_knot", "abraxas", "cherrypie", "medusa", "gnosis"):
        if f"{BIN}/{name}" not in files:
            return f"{BIN}/{name} is not in the package"
    if r.sh(f"stat -c %a:%U {BIN}/gordian_knot").stdout.strip() != "4755:root":
        return "gordian_knot is not setuid root"

    # A login through greetd, the package's greeter config copied in place.
    if not r.ok(f"echo '{GUEST_USER}:{TEST_PASSWORD}' | sudo -n chpasswd"
                f" && sudo -n install -m 0644 /usr/share/demiurge/greetd.toml {GREETD}"
                " && sudo -n loginctl enable-linger $USER && mkdir -p ~/.config/abraxas"
                " && printf '[location]\\nlatitude = 51.48\\nlongitude = 0.0\\n' > ~/.config/abraxas/config.toml"):
        return "the guest could not be readied for the login"

    def journal() -> str:
        return r.sh("sudo journalctl -b --no-pager -o cat -u greetd -t demiurge | tail -n 40").stdout

    try:
        r.sh("sudo systemctl restart greetd")
        if not wait_for(lambda: r.ok(f"pgrep -x cage && pgrep -f -- '^{BIN}/gordian_knot --login'"), 20):
            return f"greetd never started the packaged greeter:\n{journal()}"
        # The greeter's panels drawn before typing into them.
        time.sleep(2)
        r.typed(GUEST_USER)
        time.sleep(0.5)
        r.typed(TEST_PASSWORD)
        if not wait_for(lambda: r.ok(f"pgrep -u {GUEST_USER} -x demiurge"), 30):
            return f"the login started no demiurge:\n{journal()}"
        exe = r.sh(f"readlink /proc/$(pgrep -u {GUEST_USER} -x demiurge)/exe").stdout.strip()
        if exe != f"{BIN}/demiurge":
            return f"the session runs {exe!r}"
        for name in ("abraxas", "cherrypie"):
            unit = f"{name}.service"
            if not wait_for(lambda: r.ok(f"systemctl --user is-active --quiet {unit}"), 20):
                return (f"the session never ran {unit}:\n"
                        + r.sh(f"systemctl --user status demiurge.target {unit} --no-pager").stdout)
            # ABRAXAS is undumpable in its sandbox, its /proc/PID/exe closed
            # even to its user: The unit says what it runs.
            start = r.sh(f"systemctl --user show -p ExecStart --value {unit}").stdout
            if f"path={BIN}/{name} " not in start:
                return f"{unit} runs {start.strip()!r}"
    finally:
        r.sh(f"sudo systemctl stop greetd; pkill -u {GUEST_USER} -x demiurge; sleep 2")

    out = r.sh("sudo -n pacman -R --noconfirm demiurge")
    if out.returncode != 0:
        return f"pacman -R failed:\n{out.stdout}{out.stderr}"
    left = [f for f in files if r.ok(f"test -e {f} -o -L {f}")]
    left += [d for d in ("/usr/lib/demiurge", "/usr/share/demiurge", "/etc/xdg/demiurge") if r.ok(f"test -e {d}")]
    left += r.sh("find /etc -name '*.pacsave' -path '*demiurge*' -o -name 'gordian_knot.pacsave'").stdout.split()
    if left:
        return "pacman -R left behind:\n" + "\n".join(left)
    return None


def main() -> int:
    if not guest.PROVISIONED.exists():
        guest.die("no provisioned image; run: tests/qemu/guest.py provision")
    pkg = makepkg(version())
    guest.overlay(guest.RUN, guest.PROVISIONED)
    with Guest(guest.RUN, gpu="virtio", qmp=True) as g:
        failure = test(g, pkg)
    name = "test_the_pkgbuild_installs_logs_in_and_removes_demiurge"
    if failure:
        log("ERROR", f"{name}: {failure}")
        log("ERROR", "0/1 passed")
        return 1
    log("INFO", f"{name}: ok")
    log("INFO", "1/1 passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
