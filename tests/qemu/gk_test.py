#!/usr/bin/env python3
"""
The VT lock in the QEMU guest: GORDIAN KNOT installed setuid and its probe
beside it, then tests/qemu/gk_suite.py run there as root.

Usage:
  tests/qemu/gk_test.py [-k NAME] [--montauk ARGS --montauk-out FILE]
      -k runs only the tests whose name contains NAME. --montauk traces the
      run inside the guest with the host's montauk, ARGS its own, and
      writes its trace to FILE.
"""

import argparse
import shlex
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guest  # noqa: E402
from guest import TEST_PASSWORD, TEST_USER, Guest  # noqa: E402

SUITE = Path(__file__).resolve().parent / "gk_suite.py"


def build() -> tuple[Path, Path]:
    return guest.release() / "gordian_knot", guest.probes() / "gk_probe"


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("-k", metavar="NAME", help="run only tests whose name contains NAME")
    guest.add_montauk_arguments(p)
    a = p.parse_args()
    if not guest.driven():
        return guest.drive(build)
    locker, probe = build()
    g = Guest()
    g.install(locker, "/usr/local/bin/gordian_knot", mode="4755")
    g.install(probe, "/usr/local/bin/gk-probe")
    args = f" -k {shlex.quote(a.k)}" if a.k else ""
    with guest.montauk(g, a.montauk, a.montauk_out):
        r = g.ssh(f"sudo python3 {shlex.quote(str(SUITE))} --user {TEST_USER} --password {TEST_PASSWORD}{args}",
                  check=False)
    return r.returncode


if __name__ == "__main__":
    sys.exit(main())
