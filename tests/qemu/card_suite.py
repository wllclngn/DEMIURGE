#!/usr/bin/env python3
"""
DEMIURGE on archd's RTX 2060, in the guest of tests/qemu/guest-2060.toml:
What virtio-gpu cannot answer.

    tests/qemu/card_suite.py [-k NAME]

The host's own screen is on the card, so a run ends the session on it with
everything in there, and the monitor is the guest's until the run is over and
greetd's greeter comes back. The run goes on in a systemd unit of its own,
demiurge-2060, for which sudo asks for a password first: Root takes the card
for the guest and gives it back however the run ends (tests/qemu/card.py),
and the rest is the user's. Its log is /tmp/demiurge/2060.log, which is all
that is left of it to read where it was started from the session it ended.

    tests/qemu/card_suite.py --without-card [-k NAME]

boots the same image with a virtio-gpu in the card's place, which needs no
password and ends no session. What the card alone answers is left out, and
the taking of a card and its giving back are tested in the guest.
"""

import argparse
import getpass
import json
import os
import re
import shlex
import subprocess
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import demiurge_suite  # noqa: E402
import guest  # noqa: E402
import install_test  # noqa: E402
from guest import GUEST_USER, Guest, log, wait_for  # noqa: E402
from install_test import (test_a_logout_keeps_the_monitor_lit_until_the_greeter,  # noqa: E402, F401
                          test_a_session_ends_at_once_with_its_monitors_off)

GUEST_FILE = HERE / "guest-2060.toml"
CARD = HERE / "card.py"
UNIT = "demiurge-2060"
LOG = Path("/tmp/demiurge/2060.log")


def unit(user: str, addresses: list[str], where: str, said: Path, command: list[str]) -> list[str]:
    """What runs `command` in `where` as `user`, the devices at `addresses`
    taken for it and what it says in the file `said`, and exits as it did: A
    unit of systemd's own, which outlives the session on the screen, may lock
    a guest's memory and has the card given back once it ends."""
    card = f'/usr/bin/python3 "{CARD}"'
    properties = [f"User={user}", f"WorkingDirectory={where}", "Delegate=yes", "LimitMEMLOCK=infinity",
                  "TimeoutStartSec=300", "TimeoutStopSec=300", f"StandardOutput=append:{said}", f"StandardError=append:{said}",
                  f"ExecStartPre=+{card} take {user} {' '.join(addresses)}", f"ExecStopPost=+{card} give"]
    return ["sudo", "systemd-run", f"--unit={UNIT}", "--collect", "--wait", "--quiet", "--expand-environment=no",
            f"--setenv=PATH={os.environ['PATH']}", *(word for p in properties for word in ("-p", p)), *command]


def given() -> list[str]:
    """The host's devices the guest file gives its guest, by their addresses."""
    words = tomllib.loads(GUEST_FILE.read_text())["run"]["qemu"]
    return [re.search(r"host=([^,]+)", word).group(1) for word in words if word.startswith("vfio-pci,")]


def without_card() -> Path:
    """The guest file with a virtio-gpu in the card's place, and a device on
    the card's root port, behind an IOMMU, that a guest could be given."""
    file = tomllib.loads(GUEST_FILE.read_text())
    words = file["run"]["qemu"]
    rest = [word for option in zip(words[::2], words[1::2], strict=True) if not option[1].startswith("vfio-pci,") for word in option]
    file["run"] |= {
        "push": [str((HERE / tree).resolve()) for tree in file["run"]["push"]],
        "qemu": [*rest, "-device", "amd-iommu,dma-remap=on", "-device", "virtio-gpu-pci,id=gpu", "-device", "virtio-rng-pci,bus=card"],
    }
    # A string, a number and a list of strings are written in TOML as in JSON.
    text = f"name = {json.dumps(file['name'])}\n" + "".join(
        f"\n[{table}]\n" + "".join(f"{key} = {json.dumps(value)}\n" for key, value in file[table].items())
        for table in ("image", "machine", "run"))
    path = LOG.parent / "guest-2060-without-card.toml"
    path.write_text(text)
    return path


class Desk(install_test.Desk):
    """DEMIURGE installed in the guest, with greetd's sessions in it and,
    as `s`, those demiurge_suite starts over ssh."""

    def __init__(self, g: Guest):
        super().__init__(g)
        # Ahead of the installer, whose link to demiurge stands in the end.
        _, self.s = demiurge_suite.ready(g)
        self.bring()
        self.furnish()

    def leave(self) -> None:
        """No session of either kind, and no greeter."""
        self.sh("sudo -n systemctl stop greetd; sudo -n pkill -x demiurge")
        self.s.stop()

    def node(self) -> str:
        """The card's, the last there is."""
        return self.sh("ls -d /dev/dri/card*").stdout.split()[-1]


def test_the_protocol_suite_holds_on_it(d: Desk) -> str | None:
    d.leave()
    return demiurge_suite.test_protocol_suite(d.g, d.s, "GAMMA")


def test_a_fullscreen_gpu_window_goes_straight_to_the_screen(d: Desk) -> str | None:
    d.leave()
    demiurge_suite.scans_out(d.g, d.s, d.node())
    return None


def test_abraxas_hands_back_the_gamma_it_found(d: Desk) -> str | None:
    d.leave()
    demiurge_suite.gamma_comes_and_goes(d.s, d.node())
    return None


def test_a_card_is_taken_and_given_back(d: Desk) -> str | None:
    """card.py from the unit a run with the card starts, on a device of the
    guest's own: The session on the screen ends, the device is vfio-pci's and
    its group's node the user's, who may lock memory without a limit and make
    a cgroup, as PRISM and QEMU do. A run that fails gives all of it back, and
    what it exits with is what is heard of it."""
    d.settle()
    address = d.sh('cd /sys/bus/pci/devices && for a in *; do [ "$(cat $a/device)" = 0x1044 ] && echo $a; done').stdout.strip()
    device = f"/sys/bus/pci/devices/{address}"
    d.log_in()
    said = Path("/tmp/2060.log")
    d.sh(f"rm -f /tmp/held {said}")
    held = {
        "the device is vfio-pci's": f"test $(basename $(readlink {device}/driver)) = vfio-pci",
        "its group's node is the user's": f"test -O /dev/vfio/$(basename $(readlink {device}/iommu_group))",
        "memory locks without a limit": 'test "$(ulimit -H -l)" = unlimited',
        "a cgroup is the user's to make": "mkdir /sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)/probe",
        "the session has ended": "! pgrep -x demiurge",
        "the greeter is stopped": "! systemctl is-active -q greetd",
    }
    checks = "; ".join(f"{check} && echo {shlex.quote(what)} >> /tmp/held" for what, check in held.items())
    run = d.sh(shlex.join(unit(GUEST_USER, [address], "/tmp", said, ["sh", "-c", f"{checks}; exit 3"])), timeout=180)
    words = f"{run.stderr}{d.sh(f'cat {said}; sudo -n journalctl -u {UNIT} --no-pager -o cat').stdout}"
    if run.returncode != 3:
        return f"the unit's command exits 3, and {run.returncode} was heard of it:\n{words}"
    if missing := [what for what in held if what not in d.sh("cat /tmp/held").stdout.splitlines()]:
        return f"in the run it does not hold that {', nor that '.join(missing)}:\n{words}"
    if (now := d.sh(f"basename $(readlink {device}/driver)").stdout.strip()) != "virtio-pci":
        return f"the device went back to {now!r}:\n{words}"
    if not wait_for(lambda: d.ok("pgrep -x cage"), 20):
        return f"the greeter never came back:\n{words}"
    if d.g.there("/run/demiurge-card.json"):
        return f"what was taken is still said to be:\n{words}"
    return None


# What a run without the card leaves out, and what one with it does.
ON_THE_CARD = (test_the_protocol_suite_holds_on_it, test_abraxas_hands_back_the_gamma_it_found)
OFF_THE_CARD = (test_a_card_is_taken_and_given_back,)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("-k", metavar="NAME", help="run only the tests whose name contains NAME")
    p.add_argument("--without-card", action="store_true", help="a virtio-gpu in the card's place")
    a = p.parse_args()
    if guest.driven():
        left_out = ON_THE_CARD if a.without_card else OFF_THE_CARD
        return guest.judge({name: test for name, test in globals().items() if test not in left_out}, a.k, Desk(Guest()))
    prism = guest.prism()
    if not prism:
        return guest.NOTHING_RAN
    if subprocess.run([prism, "vm", "build", str(GUEST_FILE)]).returncode != 0:
        return 1
    demiurge_suite.build()
    LOG.parent.mkdir(exist_ok=True)
    this = [sys.executable, *sys.argv]
    if a.without_card:
        return subprocess.run([prism, "vm", "drive", str(without_card()), *this]).returncode
    LOG.unlink(missing_ok=True)
    log("INFO", f"the session on the screen ends now, and the greeter is back once the run is over; its log is {LOG}")
    return subprocess.run(unit(getpass.getuser(), given(), os.getcwd(), LOG, [prism, "vm", "drive", str(GUEST_FILE), *this])).returncode


if __name__ == "__main__":
    sys.exit(main())
