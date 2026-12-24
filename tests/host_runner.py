#!/usr/bin/env python3
"""cargo's runner on the host, set in .cargo/config.toml. DEMIURGE's tests
run in the QEMU guest alone (tests/suite.toml), so a test binary cargo would
run here is turned away; what `cargo run` builds runs as it would with no
runner."""

import os
import re
import sys
from pathlib import Path

program = Path(sys.argv[1])
# cargo runs a test or bench harness from where it built it, its name
# ending in the build's hash; what it runs for `cargo run` it copies out
# under the target's own name.
if re.search(r"-[0-9a-f]{16}$", program.name):
    sys.exit(f"{program.name}: DEMIURGE's tests run in the QEMU guest, never on the host: prism suite run --only cargo")
os.execv(program, sys.argv[1:])
