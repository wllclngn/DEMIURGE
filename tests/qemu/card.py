#!/usr/bin/env python3
"""
The host's part, as root, of a run whose guest is given the card the host's
own screen is on (tests/qemu/card_suite.py):

    card.py take USER ADDRESS...
        greetd stopped and the session on the screen ended, nvidia's modules
        unloaded and each PCI device named handed to vfio-pci, their IOMMU
        group made USER's to open
    card.py give
        each device back with the driver it had, nvidia's modules loaded and
        greetd started, or nothing where nothing is taken

Both run from the unit the guest does, `give` however that ended. Started by
hand over ssh `give` does the same, and a reboot undoes a take as well.
"""

import json
import os
import pwd
import subprocess
import sys
import time
from collections.abc import Callable
from pathlib import Path

PCI = Path("/sys/bus/pci")
# What `take` found, which `give` puts back. A boot clears /run.
TAKEN = Path("/run/demiurge-card.json")
GREETER = "greetd.service"
# nvidia's modules, each ahead of those it stands on.
MODULES = ("nvidia_uvm", "nvidia_drm", "nvidia_modeset", "nvidia")


def log(level: str, msg: str) -> None:
    print(f"[{time.strftime('%H:%M:%S')}] {'[' + level + ']':<8} card: {msg}", flush=True)


def run(*command: str, check: bool = True) -> int:
    done = subprocess.run(command, timeout=90, capture_output=True, text=True)
    if check and done.returncode != 0:
        raise RuntimeError(f"{' '.join(command)} exited {done.returncode}: {done.stderr.strip()}")
    return done.returncode


def driver(address: str) -> str | None:
    link = PCI / "devices" / address / "driver"
    return link.resolve().name if link.exists() else None


def holders() -> list[str]:
    """The processes with a GPU open."""
    found = []
    for proc in Path("/proc").glob("[0-9]*"):
        try:
            if any(os.readlink(fd).startswith(("/dev/nvidia", "/dev/dri/")) for fd in (proc / "fd").iterdir()):
                found.append(f"{(proc / 'comm').read_text().strip()} ({proc.name})")
        except OSError:
            continue
    return found


def console(bound: bool) -> None:
    """The kernel's console on its framebuffer, or off it."""
    for vt in Path("/sys/class/vtconsole").glob("vtcon*"):
        if "frame buffer" in (vt / "name").read_text():
            (vt / "bind").write_text(str(int(bound)))


def take(user: str, addresses: list[str]) -> None:
    uid = pwd.getpwnam(user).pw_uid
    groups = {(PCI / "devices" / address / "iommu_group").resolve(strict=True) for address in addresses}
    group = groups.pop()
    beside = [d.name for d in (group / "devices").iterdir()
              if d.name not in addresses and not (d / "class").read_text().startswith("0x0604")]
    if groups or beside:
        raise RuntimeError(f"{' '.join(addresses)} are not one IOMMU group whole: {[g.name for g in groups]} {beside}")
    # Ahead of anything that darkens the screen.
    run("modprobe", "vfio-pci")
    loaded = [module for module in MODULES if (Path("/sys/module") / module).is_dir()]
    TAKEN.write_text(json.dumps({
        "drivers": {address: driver(address) for address in addresses},
        "modules": loaded,
        "greeter": run("systemctl", "is-active", "--quiet", GREETER, check=False) == 0,
    }))

    log("INFO", "ending the session on the screen")
    run("systemctl", "stop", GREETER)
    run("loginctl", "terminate-seat", "seat0", check=False)
    deadline = time.monotonic() + 45
    while (held := holders()) and time.monotonic() < deadline:
        time.sleep(0.5)
    if held:
        raise RuntimeError(f"still open in {', '.join(held)}")
    console(False)
    if loaded:
        run("modprobe", "-r", *loaded)
    for address in addresses:
        device = PCI / "devices" / address
        (device / "driver_override").write_text("vfio-pci\n")
        if driver(address):
            (device / "driver" / "unbind").write_text(address)
        (PCI / "drivers_probe").write_text(address)
        if driver(address) != "vfio-pci":
            raise RuntimeError(f"{address} went to {driver(address)}, not to vfio-pci")
    os.chown(Path("/dev/vfio") / group.name, uid, -1)
    log("INFO", f"{' '.join(addresses)} are vfio-pci's, IOMMU group {group.name}, for {user}")


def give() -> bool:
    if not TAKEN.exists():
        log("INFO", "nothing is taken")
        return True
    taken = json.loads(TAKEN.read_text())
    held = True

    def attempt(what: str, step: Callable[[], object]) -> None:
        nonlocal held
        try:
            step()
        except (OSError, RuntimeError, subprocess.SubprocessError) as e:
            held = False
            log("ERROR", f"{what}: {e}")

    def let_go(address: str) -> None:
        (PCI / "devices" / address / "driver_override").write_text("\n")
        if driver(address) == "vfio-pci":
            (PCI / "devices" / address / "driver" / "unbind").write_text(address)

    def back(address: str, had: str | None) -> None:
        if driver(address) is None:
            (PCI / "drivers_probe").write_text(address)
        if had and driver(address) != had:
            raise RuntimeError(f"it is {driver(address)}'s and was {had}'s")

    # nvidia's module loads only onto a card it can take, so every device is
    # let go of before any driver is asked for.
    for address in taken["drivers"]:
        attempt(f"{address} from vfio-pci", lambda: let_go(address))
    for module in reversed(taken["modules"]):
        attempt(module, lambda: run("modprobe", module))
    for address, had in taken["drivers"].items():
        attempt(address, lambda: back(address, had))
    attempt("the console", lambda: console(True))
    if taken["greeter"]:
        attempt(GREETER, lambda: run("systemctl", "start", GREETER))
    TAKEN.unlink()
    log("INFO" if held else "ERROR", "given back: " + ", ".join(f"{a} to {driver(a)}" for a in taken["drivers"]))
    return held


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["take", user, *addresses] if addresses:
            try:
                take(user, addresses)
            except (OSError, KeyError, RuntimeError, subprocess.SubprocessError) as e:
                log("ERROR", str(e))
                sys.exit(1)
        case ["give"]:
            sys.exit(0 if give() else 1)
        case _:
            sys.exit(__doc__)
