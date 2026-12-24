"""
What the stages of DEMIURGE's suite (tests/suite.toml) drive their QEMU
guest with, and what they share. None of their tests runs on the host, which
only builds: A failure in there strands a throwaway VM, never the host
session.

PRISM owns the guest: `prism vm` provisions what tests/qemu/guest.toml
describes, boots it afresh for each stage and ends it, with nothing on the
host needing root. A stage's script builds on the host, then starts again
beside its guest through `prism vm drive` (drive), which names the guest's
ssh port, its key and the folder of the run in the environment. In that
folder are the sockets the guest file gives QEMU, and the screendumps and
the guest's console stay there after.
"""

import argparse
import contextlib
import functools
import json
import os
import shlex
import shutil
import socket
import struct
import subprocess
import sys
import time
from collections.abc import Callable
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
BUILD_DIR = Path("/tmp/demiurge-build")
GUEST_FILE = Path(__file__).resolve().parent / "guest.toml"
GUEST_TRACE = "/tmp/montauk.trace"
# The run's folder, once `prism vm drive` has started this script, and in it
# what the screen last showed.
RUN = Path(os.environ.get("PRISM_VM_RUN", "/tmp/demiurge"))
SHOT = RUN / "screen.ppm"

# As the guest file has them: The image's own user, the account its steps
# make and the GPU.
GUEST_USER = "arch"
TEST_USER = "gk"
TEST_PASSWORD = "knot-test-pw"
GPU_ID = "gpu"

# Every program an install, a package and a session hold, listed here a second
# time: A name lost from manifest.py's list is told by it.
BINARIES = ["demiurge", "gordian_knot", "abraxas", "cherrypie", "medusa", "gnosis", "demiurge-settings"]

# What a stage exits with where nothing of it can run on this box.
NOTHING_RAN = 77


class Fail(Exception):
    """What a test found wrong, where the one that found it is no test: The
    test's failure, in these words."""


def log(level: str, msg: str) -> None:
    print(f"[{time.strftime('%H:%M:%S')}] {'[' + level + ']':<8} {msg}", flush=True)


def die(msg: str) -> None:
    log("ERROR", msg)
    sys.exit(1)


def wait_for(pred: Callable[[], object], timeout: float, step: float = 0.5) -> bool:
    """Whether `pred` holds within `timeout` seconds, asked every `step`."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if pred():
            return True
        time.sleep(step)
    return bool(pred())


def judge(script: dict[str, object], k: str | None, *given: object) -> int:
    """The tests of a stage's script, its globals, whose name contains `k`:
    One after another as they are written there, each handed `given` and
    saying what it found wrong, or None. What their stage exits with."""
    picked = {name: test for name, test in script.items() if name.startswith("test_") and (k or "") in name}
    if not picked:
        log("ERROR", f"no test's name contains {k!r}")
        return 1
    failed = 0
    for name, test in picked.items():
        log("INFO", name)
        SHOT.unlink(missing_ok=True)
        try:
            why = test(*given)
        except Fail as e:
            why = str(e)
        except Exception as e:  # a broken harness step fails the test, not the run
            why = f"{type(e).__name__}: {e}"
        if why is None:
            log("INFO", f"{name}: ok")
            continue
        failed += 1
        if SHOT.exists():
            why += f"\nits last screendump: {SHOT.replace(RUN / f'{name}.ppm')}"
        log("ERROR", f"{name}: {why}")
    log("ERROR" if failed else "INFO", f"{len(picked) - failed}/{len(picked)} passed")
    return 1 if failed else 0


def stage(script: dict[str, object], build: Callable[[], object], ready: Callable[["Guest"], tuple]) -> int:
    """A stage's script, its globals: `build` run on the host, then its tests
    beside a guest, each handed what `ready` made of it. What it exits with."""
    p = argparse.ArgumentParser(description=script["__doc__"], formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("-k", metavar="NAME", help="run only the tests whose name contains NAME")
    add_montauk_arguments(p)
    a = p.parse_args()
    if not driven():
        return drive(build)
    g = Guest()
    given = ready(g)
    with montauk(g, a.montauk, a.montauk_out):
        return judge(script, a.k, *given)


def release() -> Path:
    """The programs as the installer builds them: The directory they are in."""
    build("--release", *(arg for name in BINARIES for arg in ("-p", name)))
    return BUILD_DIR / "release"


def probes() -> Path:
    """The programs the tests are the other side of, the examples of three
    crates, in a build of their own: What an example needs beside its crate
    would go into the programs built with it."""
    build("--release", "--examples", "-p", "demiurge", "-p", "gordian_knot", "-p", "gnosis-core")
    return BUILD_DIR / "release" / "examples"


def build(*args: str) -> None:
    subprocess.run(["cargo", "build", *args], cwd=REPO, env=dict(os.environ, CARGO_TARGET_DIR=str(BUILD_DIR)), check=True)


def prism() -> str | None:
    """PRISM, or None with the one line said that nothing runs without it."""
    path = shutil.which("prism")
    if not path:
        log("ERROR", "every test runs in a QEMU guest that PRISM boots, and prism is not on PATH")
    return path


def driven() -> bool:
    """Whether this script was started beside a guest."""
    return "PRISM_VM_RUN" in os.environ


def drive(build: Callable[[], object]) -> int:
    """This script again, with the arguments it has, beside a fresh guest: 0
    where it exits 0 there and 1 where it does not, or NOTHING_RAN without
    PRISM. `build` runs on the host first, so no guest waits on a compiler."""
    path = prism()
    if not path:
        return NOTHING_RAN
    if subprocess.run([path, "vm", "build", str(GUEST_FILE)]).returncode != 0:
        return 1
    build()
    return subprocess.run([path, "vm", "drive", str(GUEST_FILE), sys.executable, *sys.argv]).returncode


class Qmp:
    """QEMU's machine protocol: Key events, screendumps, power."""

    # The keys of what is typed, where a character is not its key's name.
    NAMES = {" ": ("spc",), "/": ("slash",), "-": ("minus",), ".": ("dot",), "_": ("shift", "minus")}

    def __init__(self, path: Path):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.connect(str(path))
        self.buf = b""
        self.at = ()
        self.read()  # greeting
        self.call("qmp_capabilities")

    def read(self) -> dict:
        while b"\n" not in self.buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise ConnectionError("QMP closed")
            self.buf += chunk
        line, self.buf = self.buf.split(b"\n", 1)
        return json.loads(line)

    def call(self, cmd: str, **arguments) -> dict:
        msg = {"execute": cmd}
        if arguments:
            msg["arguments"] = arguments
        self.sock.sendall(json.dumps(msg).encode() + b"\n")
        while True:
            reply = self.read()
            # A key QEMU does not know is one nobody pressed, and a test that
            # wants nothing to come of it would pass.
            if "error" in reply:
                raise RuntimeError(f"QEMU refused {cmd} {arguments}: {reply['error'].get('desc')}")
            if "return" in reply:
                return reply

    def keys(self, *qcodes: str, hold_ms: int | None = None) -> None:
        """Press the keys together, then release them, after `hold_ms`."""
        args = {"keys": [{"type": "qcode", "data": q} for q in qcodes]}
        if hold_ms is not None:
            args["hold-time"] = hold_ms
        self.call("send-key", **args)

    def typed(self, text: str, enter: bool = False) -> None:
        """`text` on the keyboard, a key a character, and Enter after it."""
        for c in text:
            self.keys(*self.NAMES.get(c, ("shift", c.lower()) if c.isupper() else (c,)))
            # QEMU holds a key 10 ms and waits as long before the next: The
            # guest has had this one by now, and Shift with it.
            time.sleep(0.05)
        if enter:
            self.keys("ret")

    def tablet(self, *at: int) -> None:
        """The tablet's pointer to `at`, each axis 0 to 32767. The guest hears
        nothing of a place the tablet is at already, whoever moved the pointer
        since, so a place asked for again is left first."""
        if at == self.at:
            self.tablet(*(v ^ 4096 for v in at))
            time.sleep(0.3)
        self.at = at
        self.call("input-send-event", events=[{"type": "abs", "data": {"axis": axis, "value": v}} for axis, v in zip("xy", at)])

    def point(self, x: float, y: float) -> None:
        """Move the tablet's pointer to a fraction of the screen."""
        self.tablet(round(x * 32767), round(y * 32767))

    def place(self, x: int, y: int, width: int, height: int) -> None:
        """Move the tablet's pointer onto pixel (x, y) of a width x height
        screen exactly: libinput scales its 0..32767 by size / 32768."""
        self.tablet(-(-x * 32768 // width), -(-y * 32768 // height))

    def move(self, dx: int, dy: int) -> None:
        """Relative motion, from the PS/2 mouse beside the tablet."""
        self.call("input-send-event", events=[
            {"type": "rel", "data": {"axis": "x", "value": dx}},
            {"type": "rel", "data": {"axis": "y", "value": dy}},
        ])

    def click(self, button: str = "left") -> None:
        for down in (True, False):
            self.button(button, down)
        # libinput takes a release and a press inside 25 ms of each other
        # for a bouncing contact and drops both: The next click waits it out.
        time.sleep(0.05)

    def button(self, button: str, down: bool) -> None:
        """A mouse button pressed, held until let go."""
        self.call("input-send-event", events=[{"type": "btn", "data": {"down": down, "button": button}}])

    def hold(self, qcode: str, down: bool) -> None:
        """A key pressed, held until let go."""
        self.call("input-send-event", events=[{"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": qcode}}}])

    def screendump(self, head: int = 0) -> tuple[int, int, bytes]:
        """What `head` shows, as (width, height, RGB bytes)."""
        SHOT.unlink(missing_ok=True)
        self.call("screendump", filename=str(SHOT), device=GPU_ID, head=head)
        data = SHOT.read_bytes()
        # P6 header: magic, width height, maxval, one whitespace byte.
        fields, end = [], 0
        while len(fields) < 4:
            while data[end:end + 1].isspace():
                end += 1
            start = end
            while not data[end:end + 1].isspace():
                end += 1
            fields.append(data[start:end])
        if fields[0] != b"P6" or fields[3] != b"255":
            raise RuntimeError(f"screendump is not 8-bit P6: {fields}")
        return int(fields[1]), int(fields[2]), data[end + 1:]


class Vnc:
    """One of QEMU's VNC servers, on head 0 or head 1, for the one thing QMP
    has no command for: RFB's SetDesktopSize reaches the guest through the
    console's UI info, as a QEMU window's resize does, so the head's
    monitor changes size, at 0x0 is unplugged, and on head 1, which starts
    unplugged, is plugged in."""

    def __init__(self, path: Path):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.connect(str(path))
        self.recv(12)  # the server's protocol version
        self.sock.sendall(b"RFB 003.008\n")
        types = self.recv(self.recv(1)[0])
        if 1 not in types:
            raise RuntimeError(f"VNC offers no unauthenticated access: {list(types)}")
        self.sock.sendall(bytes([1]))
        if struct.unpack(">I", self.recv(4))[0] != 0:
            raise RuntimeError("VNC refused the connection")
        self.sock.sendall(bytes([1]))  # ClientInit, shared
        # ServerInit: Size and pixel format, then the desktop's name.
        self.recv(struct.unpack(">20xI", self.recv(24))[0])
        # SetEncodings: ExtendedDesktopSize, the extension SetDesktopSize
        # belongs to.
        self.sock.sendall(struct.pack(">BxHi", 2, 1, -308))

    def recv(self, n: int) -> bytes:
        data = b""
        while len(data) < n:
            chunk = self.sock.recv(n - len(data))
            if not chunk:
                raise ConnectionError("VNC closed")
            data += chunk
        return data

    def head(self, width: int, height: int) -> None:
        """The head's monitor at width x height; 0 x 0 unplugs it."""
        self.sock.sendall(struct.pack(">BxHHBx", 251, width, height, 1)
                          + struct.pack(">IHHHHI", 0, 0, 0, width, height, 0))


class Guest:
    """The guest this script was started beside."""

    def __init__(self) -> None:
        self.port = os.environ["PRISM_VM_SSH_PORT"]
        self.key = os.environ["PRISM_VM_SSH_KEY"]

    @functools.cached_property
    def qmp(self) -> Qmp:
        return Qmp(RUN / "qmp.sock")

    @functools.cached_property
    def vnc(self) -> Vnc:
        """Head 0's, told the size it has: QEMU passes over the one it was told
        last, and before any was that is 0 x 0, which unplugs it."""
        vnc = Vnc(RUN / "vnc.sock")
        vnc.head(1280, 800)
        return vnc

    @functools.cached_property
    def vnc1(self) -> Vnc:
        """Head 1's."""
        return Vnc(RUN / "vnc1.sock")

    def ssh_base(self) -> list[str]:
        return ["ssh", "-i", self.key, "-p", self.port,
                "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null",
                "-o", "LogLevel=ERROR", "-o", "ConnectTimeout=10", "-o", "BatchMode=yes",
                f"{GUEST_USER}@127.0.0.1"]

    def ssh(self, command: str, check: bool = True, timeout: float | None = None,
            capture: bool = False) -> subprocess.CompletedProcess:
        return subprocess.run(self.ssh_base() + [command], check=check, timeout=timeout,
                              text=True, capture_output=capture)

    def sh(self, command: str, timeout: float = 60) -> subprocess.CompletedProcess:
        """`command` run in the guest and what it said, whatever it exits
        with. No answer in `timeout` seconds, a guest ssh cannot reach and a
        command a signal ended, which ssh gives the same code, are the test's
        failure: One that wants the command to fail would take any of them
        for its answer."""
        try:
            out = self.ssh(command, check=False, timeout=timeout, capture=True)
        except subprocess.TimeoutExpired:
            raise Fail(f"the guest gave no answer in {timeout} s to {command!r}") from None
        if out.returncode == 255:
            raise Fail(f"ssh never reached the guest for {command!r}, or a signal ended it there: "
                       f"{out.stdout[-2000:]}{out.stderr.strip()}")
        return out

    def ok(self, command: str) -> bool:
        return self.sh(command).returncode == 0

    def there(self, *paths: str) -> list[str]:
        """Those of `paths` that are in the guest as root sees it, a link to
        nothing among them."""
        look = "".join(f"[ -e {path} ] || [ -L {path} ] && echo {path}; " for path in paths)
        out = self.sh(f"sudo -n sh -c {shlex.quote(look + 'echo looked')}")
        found = out.stdout.split()
        if not found or found.pop() != "looked":
            raise Fail(f"the guest never said which of {paths} it has: {out.stdout}{out.stderr}")
        return found

    def answers(self) -> bool:
        """Whether ssh reaches the guest at all."""
        try:
            return self.ssh("true", check=False, timeout=5, capture=True).returncode == 0
        except subprocess.TimeoutExpired:
            return False

    def scp(self, source: str, target: str) -> None:
        subprocess.run(["scp", "-q", "-i", self.key, "-P", self.port,
                        "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null",
                        "-o", "LogLevel=ERROR", "-o", "BatchMode=yes", source, target], check=True)

    def push(self, local: Path, remote: str) -> None:
        self.scp(str(local), f"{GUEST_USER}@127.0.0.1:{remote}")

    def install(self, local: Path, remote: str, mode: str = "0755") -> None:
        """`local` as the guest's own `remote`, root's."""
        self.push(local, "/tmp/pushed")
        self.ssh(f"sudo install -D -o root -g root -m {mode} /tmp/pushed {remote}")

    def pull(self, remote: str, local: Path) -> None:
        self.scp(f"{GUEST_USER}@127.0.0.1:{remote}", str(local))


def add_montauk_arguments(p: argparse.ArgumentParser) -> None:
    p.add_argument("--montauk", metavar="ARGS",
                   help="trace the run inside the guest with the host's montauk, ARGS its own "
                        "(--montauk='--trace gordian_knot --trace-syscall-set')")
    p.add_argument("--montauk-out", metavar="FILE", type=Path, help="where --montauk's trace is written")


@contextlib.contextmanager
def montauk(g: Guest, args: str | None, out: Path | None):
    """The host's montauk tracing inside the guest for the length of the
    block, ARGS its own: Run as root over an ssh session of its own, the
    block entered once its probes are attached, stopped with SIGINT, on
    which it writes out what it still holds, and its trace pulled back to
    OUT, its log beside it in OUT.log. Without ARGS the block runs
    untraced."""
    if bool(args) != bool(out):
        die("--montauk and --montauk-out go together")
    if not args:
        yield
        return
    binary = shutil.which("montauk")
    if not binary:
        die("montauk not found")
    g.push(Path(binary), "/tmp/montauk")
    out.parent.mkdir(parents=True, exist_ok=True)
    trace_log = out.with_name(out.name + ".log")
    command = f"echo $$; exec /tmp/montauk {args} --trace-out {GUEST_TRACE}"
    with trace_log.open("w") as sink:
        proc = subprocess.Popen(g.ssh_base() + ["sudo -n sh -c " + shlex.quote(command)],
                                stdin=subprocess.DEVNULL, stdout=sink, stderr=subprocess.STDOUT)
    deadline = time.monotonic() + 60
    while "eBPF trace attached" not in trace_log.read_text(errors="replace"):
        if proc.poll() is not None or time.monotonic() > deadline:
            proc.kill()
            die(f"montauk never attached in the guest; see {trace_log}")
        time.sleep(0.5)
    pid = int(trace_log.read_text(errors="replace").split()[0])
    log("INFO", f"montauk tracing in the guest: {args}")
    try:
        yield
    finally:
        g.ssh(f"sudo -n kill -INT {pid}", check=False)
        try:
            proc.wait(timeout=180)
        except subprocess.TimeoutExpired:
            proc.kill()
            die(f"montauk did not stop within 180 s of its SIGINT; see {trace_log}")
        g.ssh(f"sudo -n chmod a+r {GUEST_TRACE}")
        g.pull(GUEST_TRACE, out)
        log("INFO", f"wrote {out}")
