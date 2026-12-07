#!/usr/bin/env python3
"""
The cargo test targets of every crate, in the QEMU guest of
tests/qemu/guest.py. cargo builds them on the host (`cargo test
--workspace --no-run`) and runs none of them there. A fresh guest sees the
tree and the build directory read-only over 9p, each at its own path, so
every path cargo compiled into a test (CARGO_MANIFEST_DIR, CARGO_BIN_EXE_*)
holds there as on the host, and runs each target from its package's
directory, as cargo would. demiurge's protocol tests nest its test window
in a headless Xvfb.

Usage:
  tests/qemu/cargo_suite.py [-p PACKAGE]... [--test TARGET]... [-k NAME]...
                            [--renders DIR] [--montauk ARGS --montauk-out FILE]
      after `tests/qemu/guest.py provision`. -p and --test narrow the build
      as cargo's own flags do, -k runs only the tests whose name contains
      NAME, and --renders keeps the menus and the bar demiurge-core's tests
      draw, and GNOSIS's window from gnosis-core's, as PNGs in DIR.
      --montauk traces the targets' run inside the guest with the host's
      montauk, ARGS its own, and writes its trace to FILE.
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
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from guest import BUILD_DIR, REPO, Guest, die, log  # noqa: E402

DISPLAY = ":99"
RENDERS = "/tmp/renders"
LOG = Path("/tmp/demiurge/cargo_suite.log")
# A target's whole run, killed in the guest past it.
TARGET_TIMEOUT = 1800
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored", re.MULTILINE)


def build(packages: list[str], tests: list[str]) -> list[tuple[str, Path, Path]]:
    """Each test target cargo builds: Its name, its executable and its
    package's directory."""
    env = dict(os.environ, CARGO_TARGET_DIR=str(BUILD_DIR))
    scope = [arg for package in packages for arg in ("-p", package)] or ["--workspace"]
    scope += [arg for test in tests for arg in ("--test", test)]
    out = subprocess.run(["cargo", "test", *scope, "--no-run", "--message-format=json"], cwd=REPO, env=env,
                         check=True, stdout=subprocess.PIPE, text=True).stdout
    targets = []
    for line in out.splitlines():
        msg = json.loads(line)
        if msg.get("reason") == "compiler-artifact" and msg["profile"]["test"] and msg.get("executable"):
            package = Path(msg["manifest_path"]).parent
            name = f"{package.relative_to(REPO)} {msg['target']['name']}"
            targets.append((name, Path(msg["executable"]), package))
    return sorted(targets)


def start_xvfb(g: Guest) -> None:
    g.ssh(f"setsid -f Xvfb {DISPLAY} -screen 0 1920x1080x24 -nolisten tcp > /tmp/xvfb.log 2>&1 < /dev/null")
    deadline = time.monotonic() + 20
    while g.ssh(f"test -S /tmp/.X11-unix/X{DISPLAY[1:]}", check=False).returncode != 0:
        if time.monotonic() > deadline:
            die("Xvfb never opened its socket:\n" + g.ssh("cat /tmp/xvfb.log", check=False, capture=True).stdout)
        time.sleep(0.5)


def run(g: Guest, targets: list[tuple[str, Path, Path]], filters: list[str],
        renders: bool) -> tuple[list[int], list[str]]:
    """Each target run in the guest: The tests passed, failed and ignored,
    and the targets that failed."""
    start_xvfb(g)
    env = f"DISPLAY={DISPLAY}"
    if renders:
        g.ssh(f"mkdir -p {RENDERS}")
        env += f" DEMIURGE_RENDERS={RENDERS}"
    args = "".join(f" {shlex.quote(f)}" for f in filters)
    totals = [0, 0, 0]
    failed = []
    LOG.parent.mkdir(parents=True, exist_ok=True)
    with LOG.open("w") as sink:
        for name, exe, package in targets:
            command = (f"cd {shlex.quote(str(package))} && env -u WAYLAND_DISPLAY {env}"
                       f" timeout -k 10 {TARGET_TIMEOUT} {shlex.quote(str(exe))}{args} 2>&1")
            try:
                r = g.ssh(command, check=False, timeout=TARGET_TIMEOUT + 60, capture=True)
                output, code = r.stdout, r.returncode
            except subprocess.TimeoutExpired:
                output, code = "the guest never answered past the target's timeout\n", 124
            sink.write(f"{name}\n{output}\n")
            sink.flush()
            counts = [sum(int(m[i]) for m in RESULT.findall(output)) for i in range(3)]
            totals = [t + c for t, c in zip(totals, counts)]
            if code == 0:
                log("INFO", f"{name}: {counts[0]} passed, {counts[2]} ignored")
            else:
                failed.append(name)
                log("ERROR", f"{name}: {counts[1]} failed, {counts[0]} passed (exit {code})")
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
    if not guest.PROVISIONED.exists():
        die("no provisioned image; run: tests/qemu/guest.py provision")
    targets = build(a.package, a.test)
    if not targets:
        die("cargo built no test target")
    guest.overlay(guest.RUN, guest.PROVISIONED)
    with Guest(guest.RUN, shares=(REPO, BUILD_DIR)) as g:
        with guest.montauk(g, a.montauk, a.montauk_out):
            (passed, failed_tests, ignored), failed = run(g, targets, a.k, a.renders is not None)
        if a.renders:
            fetch_renders(g, a.renders)
    log("ERROR" if failed else "INFO",
        f"{passed} passed, {failed_tests} failed, {ignored} ignored across {len(targets)} targets; log: {LOG}")
    for name in failed:
        log("ERROR", f"failed: {name}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
