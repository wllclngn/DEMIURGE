#!/usr/bin/env python3
"""
The cargo test targets of every crate, in the QEMU guest. cargo builds them
on the host (`cargo test --workspace --no-run`) and runs none of them there.
A fresh guest takes the tree and what cargo built, each at its own path, so
every path cargo compiled into a test (CARGO_MANIFEST_DIR, CARGO_BIN_EXE_*)
holds there as on the host, and runs each target from its package's
directory, as cargo would, the tests cargo leaves out included: Each of
those is one only this stage can run. demiurge's protocol tests nest its test
window in a headless Xvfb.

Usage:
  tests/qemu/cargo_suite.py [-p PACKAGE]... [--test TARGET]... [-k NAME]...
                            [--renders DIR] [--montauk ARGS --montauk-out FILE]
      -p and --test narrow the build as cargo's own flags do, -k runs only
      the tests whose name contains NAME, and --renders keeps the menus and
      the bar demiurge-core's tests draw, and GNOSIS's window from
      gnosis-core's, as PNGs in DIR. --montauk traces the targets' run
      inside the guest with the host's montauk, ARGS its own, and writes
      its trace to FILE.
"""

import argparse
import io
import json
import os
import re
import shlex
import subprocess
import sys
import tarfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from guest import BUILD_DIR, REPO, Guest, die, log, wait_for  # noqa: E402

DISPLAY = ":99"
RENDERS = "/tmp/renders"
# Where the guest's disk holds the build: Its /tmp is memory, half of what
# it has, and the build is larger.
GUEST_BUILD = "/var/lib/demiurge-build"
LOG = Path("/tmp/demiurge/cargo_suite.log")
# A target's whole run, killed in the guest past it. The longest takes 24 s.
TARGET_TIMEOUT = 300
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed", re.MULTILINE)


def build(packages: list[str], tests: list[str]) -> tuple[list[tuple[str, Path, Path]], list[Path]]:
    """Each test target cargo builds, as its name, its executable and its
    package's directory, and every file the targets need of the build:
    Themselves, the binaries and the examples they start."""
    env = dict(os.environ, CARGO_TARGET_DIR=str(BUILD_DIR))
    scope = [arg for package in packages for arg in ("-p", package)] or ["--workspace"]
    commands = [["test", *scope, *(arg for test in tests for arg in ("--test", test)), "--no-run"]]
    if tests:
        # cargo builds no example beside a target named alone.
        commands.append(["build", *scope, "--examples"])
    needed = set()
    targets = []
    for command in commands:
        out = subprocess.run(["cargo", *command, "--message-format=json"], cwd=REPO, env=env,
                             check=True, stdout=subprocess.PIPE, text=True).stdout
        for line in out.splitlines():
            msg = json.loads(line)
            if msg.get("reason") != "compiler-artifact" or not msg.get("executable"):
                continue
            exe = Path(msg["executable"])
            needed.add(exe)
            if msg["profile"]["test"]:
                package = Path(msg["manifest_path"]).parent
                targets.append((f"{package.relative_to(REPO)} {msg['target']['name']}", exe, package))
    if not targets:
        die("cargo built no test target")
    return sorted(targets), sorted(needed)


def send(g: Guest, needed: list[Path]) -> None:
    """The build's files into the guest, each at the path it has here."""
    g.ssh(f"sudo mkdir -p {GUEST_BUILD} {BUILD_DIR} && sudo mount --bind {GUEST_BUILD} {BUILD_DIR}")
    names = [str(path.relative_to(BUILD_DIR)) for path in needed]
    log("INFO", f"{len(names)} built files into the guest, "
                f"{sum(path.stat().st_size for path in needed) / (1 << 30):.1f} GiB")
    with subprocess.Popen(["tar", "-C", str(BUILD_DIR), "-cf", "-", *names], stdout=subprocess.PIPE) as tar:
        subprocess.run(g.ssh_base() + [f"sudo tar -C {BUILD_DIR} --no-same-owner -xf -"], stdin=tar.stdout, check=True)
    if tar.returncode != 0:
        die(f"tar exited {tar.returncode} packing the build")


def start_xvfb(g: Guest) -> None:
    g.ssh(f"setsid -f Xvfb {DISPLAY} -screen 0 1920x1080x24 -nolisten tcp > /tmp/xvfb.log 2>&1 < /dev/null")
    if not wait_for(lambda: g.ok(f"test -S /tmp/.X11-unix/X{DISPLAY[1:]}"), 20):
        die("Xvfb never opened its socket:\n" + g.sh("cat /tmp/xvfb.log").stdout)


def run(g: Guest, targets: list[tuple[str, Path, Path]], filters: list[str],
        renders: bool) -> tuple[list[int], list[str]]:
    """Each target run in the guest: The tests passed and failed, and the
    targets that failed."""
    start_xvfb(g)
    env = f"DISPLAY={DISPLAY}"
    if renders:
        g.ssh(f"mkdir -p {RENDERS}")
        env += f" DEMIURGE_RENDERS={RENDERS}"
    args = "".join(f" {shlex.quote(f)}" for f in filters)
    totals = [0, 0]
    failed = []
    LOG.parent.mkdir(parents=True, exist_ok=True)
    with LOG.open("w") as sink:
        for name, exe, package in targets:
            command = (f"cd {shlex.quote(str(package))} && env -u WAYLAND_DISPLAY {env}"
                       f" timeout -k 10 {TARGET_TIMEOUT} {shlex.quote(str(exe))} --include-ignored{args} 2>&1")
            r = g.sh(command, timeout=TARGET_TIMEOUT + 60)
            output, results = r.stdout, RESULT.findall(r.stdout)
            sink.write(f"{name}\n{output}\n")
            sink.flush()
            counts = [sum(int(result[i]) for result in results) for i in range(2)]
            totals = [t + c for t, c in zip(totals, counts)]
            # One that exits 0 with no result of its own was ended by what it
            # tests, its tests left unrun.
            if r.returncode == 0 and results:
                log("INFO", f"{name}: {counts[0]} passed")
            else:
                failed.append(name)
                log("ERROR", f"{name}: {counts[1]} failed, {counts[0]} passed (exit {r.returncode}"
                             f"{'' if results else ', with no result'})")
                print(output, flush=True)
    return totals, failed


def fetch_renders(g: Guest, into: Path) -> None:
    data = subprocess.run(g.ssh_base() + [f"tar -C {RENDERS} -cf - ."], check=True,
                          stdout=subprocess.PIPE).stdout
    into.mkdir(parents=True, exist_ok=True)
    with tarfile.open(fileobj=io.BytesIO(data)) as tar:
        tar.extractall(into, filter="data")
    log("INFO", f"renders in {into}")


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("-p", "--package", action="append", default=[], metavar="PACKAGE",
                   help="only PACKAGE's targets, as cargo's -p")
    p.add_argument("--test", action="append", default=[], metavar="TARGET",
                   help="only the test target TARGET, as cargo's --test")
    p.add_argument("-k", action="append", default=[], metavar="NAME",
                   help="run only tests whose name contains NAME")
    p.add_argument("--renders", type=Path, metavar="DIR", help="keep what the tests draw as PNGs in DIR")
    guest.add_montauk_arguments(p)
    a = p.parse_args()
    if not guest.driven():
        return guest.drive(lambda: build(a.package, a.test))
    targets, needed = build(a.package, a.test)
    g = Guest()
    send(g, needed)
    with guest.montauk(g, a.montauk, a.montauk_out):
        (passed, failed_tests), failed = run(g, targets, a.k, a.renders is not None)
    if a.renders:
        fetch_renders(g, a.renders)
    log("ERROR" if failed else "INFO",
        f"{passed} passed, {failed_tests} failed across {len(targets)} targets; log: {LOG}")
    for name in failed:
        log("ERROR", f"failed: {name}")
    if not failed and not passed:
        log("ERROR", "no test ran")
        return 1
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
