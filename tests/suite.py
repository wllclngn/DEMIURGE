#!/usr/bin/env python3
"""
DEMIURGE's suite, every test of it in a QEMU guest and none on the host,
which only builds. Each stage boots a fresh guest of tests/qemu/guest.py:

  cargo     the test targets of every crate (tests/qemu/cargo_suite.py)
  gk        the VT lock (tests/qemu/guest.py test)
  demiurge  demiurge on virtio-gpu (tests/qemu/demiurge_suite.py)
  greeter   greetd, cage and the greeter (tests/qemu/greeter_test.py)
  install   the installer, through a login at its greeter
            (tests/qemu/install_test.py)
  package   the PKGBUILD (tests/qemu/package_test.py)

Usage:
  tests/suite.py [STAGE...] [-p PACKAGE]... [--test TARGET]... [-k NAME]
                 [--renders DIR]
      after `tests/qemu/guest.py provision`. Stages named run alone, in the
      order above. -p and --test narrow the cargo stage as cargo's own flags
      do, and without a stage named run it alone; -k runs only the tests
      whose name contains NAME, in the stages that take it (cargo, gk and
      demiurge), and without a stage named runs those three; --renders is
      the cargo stage's.
"""

import argparse
import subprocess
import sys
import time
from pathlib import Path

QEMU = Path(__file__).resolve().parent / "qemu"
sys.path.insert(0, str(QEMU))
from guest import log  # noqa: E402

STAGES = {
    "cargo": ["cargo_suite.py"],
    "gk": ["guest.py", "test"],
    "demiurge": ["demiurge_suite.py"],
    "greeter": ["greeter_test.py"],
    "install": ["install_test.py"],
    "package": ["package_test.py"],
}
FILTERED = ("cargo", "gk", "demiurge")


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("stages", nargs="*", metavar="STAGE", help=", ".join(STAGES))
    p.add_argument("-p", "--package", action="append", default=[], metavar="PACKAGE",
                   help="the cargo stage for PACKAGE's targets alone")
    p.add_argument("--test", action="append", default=[], metavar="TARGET",
                   help="the cargo stage for the test target TARGET alone")
    p.add_argument("-k", metavar="NAME", help="run only tests whose name contains NAME")
    p.add_argument("--renders", type=Path, metavar="DIR", help="keep what the cargo tests draw as PNGs in DIR")
    a = p.parse_args()
    unknown = [s for s in a.stages if s not in STAGES]
    if unknown:
        p.error(f"no stage {', '.join(unknown)}; the stages: {', '.join(STAGES)}")
    if a.stages:
        stages = [s for s in STAGES if s in a.stages]
    elif a.package or a.test or a.renders:
        stages = ["cargo"]
    elif a.k:
        stages = list(FILTERED)
    else:
        stages = list(STAGES)

    results = []
    for stage in stages:
        script, *args = STAGES[stage]
        command = [sys.executable, str(QEMU / script), *args]
        if stage == "cargo":
            command += [arg for package in a.package for arg in ("-p", package)]
            command += [arg for test in a.test for arg in ("--test", test)]
            if a.renders:
                command += ["--renders", str(a.renders.resolve())]
        if a.k and stage in FILTERED:
            command += ["-k", a.k]
        log("INFO", f"{stage}: {' '.join(command[1:])}")
        start = time.monotonic()
        code = subprocess.run(command).returncode
        results.append((stage, code, time.monotonic() - start))

    for stage, code, took in results:
        verdict = "passed" if code == 0 else f"failed (exit {code})"
        log("INFO" if code == 0 else "ERROR", f"{stage}: {verdict} in {took:.0f} s")
    return 0 if all(code == 0 for _, code, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
