#!/usr/bin/env python3
"""
GORDIAN KNOT suite. Runs INSIDE the QEMU guest only, as root; gk_test.py
starts it there. It refuses to run anywhere else: These tests take VTs, PAM
attempts and faillock tallies, which on a host can strand the session.

Each test drives the installed setuid /usr/local/bin/gordian_knot through
its VT lock (`--vt`): Keys go in through gk-probe's keyboard on
/dev/uinput, and what the lock draws is read back from the framebuffer.
Its session lock under demiurge is demiurge_suite.py's.
"""

import argparse
import fcntl
import os
import pwd
import signal
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from guest import Fail, judge, log, wait_for  # noqa: E402

LOCKER = "/usr/local/bin/gordian_knot"
PROBE = "/usr/local/bin/gk-probe"
LOG_DIR = Path("/tmp/gk-suite")

USER = ""
PASSWORD = ""
HOME = ""
UID = -1


def check(cond: bool, msg: str) -> None:
    if not cond:
        raise Fail(msg)


def as_user(argv: list[str], env: dict[str, str], **kw) -> subprocess.Popen:
    # setpriv execs in place (runuser forks and lingers), so the Popen pid
    # is the process itself and its /proc children are its own.
    return subprocess.Popen(["setpriv", f"--reuid={USER}", f"--regid={USER}", "--init-groups",
                             "--", *argv], env=env, **kw)


def user_env() -> dict[str, str]:
    return {"HOME": HOME, "USER": USER, "LOGNAME": USER, "PATH": "/usr/local/bin:/usr/bin"}


def children(pid: int) -> list[int]:
    """The children of every thread of `pid`."""
    kids = []
    for task in Path(f"/proc/{pid}/task").glob("*"):
        try:
            kids += [int(k) for k in (task / "children").read_text().split()]
        except FileNotFoundError:
            pass
    return kids


def gone(pid: int) -> bool:
    """Exited: No process, or one left for its parent to reap."""
    try:
        return Path(f"/proc/{pid}/stat").read_text().rpartition(")")[2].split()[0] == "Z"
    except FileNotFoundError:
        return True


class Locker:
    """The VT lock, asked for by the user."""

    def __init__(self, name: str):
        LOG_DIR.mkdir(exist_ok=True)
        self.log_path = LOG_DIR / f"{name}.log"
        self.log = self.log_path.open("w")
        self.proc = as_user([LOCKER, "--vt"], user_env(), stdout=self.log, stderr=subprocess.STDOUT)

    def alive(self) -> bool:
        return self.proc.poll() is None

    def output(self) -> str:
        self.log.flush()
        return self.log_path.read_text(errors="replace")

    def close(self) -> None:
        if self.alive():
            for pid in children(self.proc.pid):
                kill_tree(pid)
            os.kill(self.proc.pid, signal.SIGKILL)
            self.proc.wait(timeout=10)
        self.log.close()


def kill_tree(pid: int) -> None:
    for k in children(pid):
        kill_tree(k)
    try:
        os.kill(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass


def faillock_reset() -> None:
    subprocess.run(["faillock", "--user", USER, "--reset"], check=False)


def proc_status(pid: int) -> dict[str, str]:
    out = {}
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        k, _, v = line.partition(":")
        out[k] = v.strip()
    return out


def cpu_ticks(pid: int) -> int:
    """The time `pid` has run for, in hundredths of a second."""
    fields = Path(f"/proc/{pid}/stat").read_text().rpartition(")")[2].split()
    return int(fields[11]) + int(fields[12])


def renderers(pid: int) -> list[int]:
    """The children of `pid` running as the user: The lock's renderer."""
    def the_users(k: int) -> bool:
        try:
            return proc_status(k)["Uid"].split()[1] == str(UID)
        except FileNotFoundError:
            return False
    return [k for k in children(pid) if the_users(k)]


def active_vt() -> str:
    return Path("/sys/class/tty/tty0/active").read_text().strip()


def release_console(vt: str) -> None:
    """Whatever a failed test left: Every locker gone, VT switching unlocked,
    `vt` active again. VT_LOCKSWITCH outlives its process, and so does a
    console in graphics mode, which refuses every switch away from it."""
    for _ in range(3):
        if subprocess.run(["pkill", "-KILL", "-x", "gordian_knot"], check=False).returncode != 0:
            break
        time.sleep(0.5)
    with open("/dev/tty0", "wb", buffering=0) as console:
        fcntl.ioctl(console, 0x4B3A, 0)  # KDSETMODE KD_TEXT, on the console in front
        fcntl.ioctl(console, 0x560C, 1)  # VT_UNLOCKSWITCH
        fcntl.ioctl(console, 0x5606, int(vt.removeprefix("tty")))  # VT_ACTIVATE


def fb_geometry() -> tuple[int, int, int] | None:
    base = Path("/sys/class/graphics/fb0")
    if not base.exists() or (base / "bits_per_pixel").read_text().strip() != "32":
        return None
    w, h = (int(v) for v in (base / "virtual_size").read_text().strip().split(","))
    return w, h, int((base / "stride").read_text())


def fb_colors() -> int:
    """Distinct pixel values across the framebuffer's middle third, where the
    panels sit: A console or a flat fill shows a handful, the panels' text
    and borders dozens."""
    _, h, stride = fb_geometry()
    with open("/dev/fb0", "rb") as f:
        f.seek(stride * (h // 3))
        band = f.read(stride * (h // 3))
    return len({band[i:i + 4] for i in range(0, len(band), 4 * 5)})


def num_lock_on() -> bool:
    """Num Lock's state on the console in front, the lock's."""
    flags = bytearray(1)
    with open("/dev/tty0", "rb", buffering=0) as console:
        fcntl.ioctl(console, 0x4B64, flags, True)  # KDGKBLED
    return bool(flags[0] & 0x02)  # K_NUMLOCK


def typed(text: str) -> None:
    subprocess.run([PROBE, "uinput-type", text], check=True)


def pressed(name: str) -> None:
    subprocess.run([PROBE, "uinput-key", name], check=True)


def locked(lk: Locker, before: str) -> None:
    """The lock up: A console of its own in front, its panels drawn on it."""
    check(fb_geometry() is not None, "no 32-bit framebuffer in the guest (test premise)")
    check(wait_for(lambda: active_vt() != before, 8), f"never left {before}:\n" + lk.output())
    check(wait_for(lambda: fb_colors() > 16, 8), "the panels never reached the framebuffer:\n" + lk.output())


def unlock(lk: Locker, before: str) -> None:
    typed(PASSWORD)
    pressed("enter")
    unlocked(lk, before)


def unlocked(lk: Locker, before: str) -> None:
    """The lock gone as it goes on the right password, and no other way: It
    exits 0 and gives `before` back, its renderer sandboxed all along."""
    check(wait_for(lambda: not lk.alive(), 15), "the right password did not unlock:\n" + lk.output())
    check(lk.proc.returncode == 0, f"the lock exited {lk.proc.returncode}:\n" + lk.output())
    check(wait_for(lambda: active_vt() == before, 5), f"{before} not given back ({active_vt()})")
    check("; continuing" not in lk.output(), "the renderer drew outside a sandbox:\n" + lk.output())


# TESTS


def test_the_vt_lock_takes_a_console_and_draws_its_panels():
    before = active_vt()
    lk = Locker("panels")
    try:
        locked(lk, before)
        holder = proc_status(lk.proc.pid)
        check(holder["Uid"].split()[0] == "0", f"the holder's real uid is not 0: {holder['Uid']}")
        ui = renderers(lk.proc.pid)
        check(len(ui) == 1, f"want one renderer as the user, found {ui}")
        child = proc_status(ui[0])
        check(child["NoNewPrivs"] == "1" and child["Seccomp"] == "2", f"the renderer is not sandboxed: {child}")
        # Switching away is refused while the lock holds its console.
        taken = active_vt()
        subprocess.run(["timeout", "3", "chvt", "3"], check=False)
        check(active_vt() == taken, f"the console switched from the lock to {active_vt()}")
        time.sleep(2)  # clock ticks through the sandboxed renderer
        # An arrow key's escape sequence, and Escape's, must not land in the
        # password.
        pressed("up")
        pressed("escape")
        unlock(lk, before)
        check("seccomp: denied" not in lk.output(), "the renderer hit its seccomp filter:\n" + lk.output())
    finally:
        lk.close()
        release_console(before)
        faillock_reset()


def test_a_wrong_password_holds_and_the_right_one_unlocks():
    before = active_vt()
    lk = Locker("wrong_right")
    try:
        locked(lk, before)
        typed("not-the-password")
        pressed("enter")
        time.sleep(4)
        check(lk.alive() and active_vt() != before, "a wrong password released the lock:\n" + lk.output())
        unlock(lk, before)
    finally:
        lk.close()
        release_console(before)
        faillock_reset()


def test_ctrl_u_clears_the_field():
    before = active_vt()
    lk = Locker("ctrl_u")
    try:
        locked(lk, before)
        typed("garbage")
        pressed("ctrl+u")
        unlock(lk, before)
    finally:
        lk.close()
        release_console(before)
        faillock_reset()


def test_keypad_digits_count():
    pw = "knot42pw"
    subprocess.run(["chpasswd"], input=f"{USER}:{pw}", text=True, check=True)
    before = active_vt()
    lk = Locker("keypad")
    try:
        locked(lk, before)
        if not num_lock_on():
            pressed("num_lock")
        check(wait_for(num_lock_on, 3), "Num Lock never came on at the lock")
        typed("knot")
        pressed("kp4")
        pressed("kp2")
        typed("pw")
        pressed("enter")
        unlocked(lk, before)
    finally:
        lk.close()
        release_console(before)
        subprocess.run(["chpasswd"], input=f"{USER}:{PASSWORD}", text=True, check=True)
        faillock_reset()


# A renderer killed is started again, at once where it had run for a while and
# within a second where it had not, and the holder sleeps before and after: Each
# wait ended as it began for as long as the first's end of the socket was hung
# up, or the next one's first word unread.
def test_a_killed_renderer_keeps_the_lock():
    before = active_vt()
    lk = Locker("killed_renderer")

    def started(since: list[int]) -> bool:
        """Whether a renderer that is none of `since` is there."""
        return wait_for(lambda: any(k not in since for k in renderers(lk.proc.pid)), 8, step=0.05)

    try:
        locked(lk, before)
        killed = renderers(lk.proc.pid)
        check(bool(killed), "no renderer to kill: one process holds the console, so a crash unlocks")
        for k in killed:
            kill_tree(k)
        time.sleep(1)
        check(lk.alive() and active_vt() != before, "killing the renderer released the lock:\n" + lk.output())
        check(started(killed), "the renderer never came back after being killed:\n" + lk.output())
        ran = cpu_ticks(lk.proc.pid)
        again = [k for k in renderers(lk.proc.pid) if k not in killed]
        for k in again:
            kill_tree(k)
        check(started(killed + again), "the renderer never came back after being killed as it started:\n" + lk.output())
        time.sleep(3)
        ran = cpu_ticks(lk.proc.pid) - ran
        log("INFO", f"  the holder ran for {ran / 100} s of the four after its renderer was killed again")
        check(ran < 30, "the holder does not sleep once its renderer was killed")
        unlock(lk, before)
    finally:
        lk.close()
        release_console(before)
        faillock_reset()


def test_the_faillock_notice_reaches_the_user():
    before = active_vt()
    lk = Locker("faillock")
    try:
        locked(lk, before)
        for _ in range(3):
            typed("wrong-wrong")
            pressed("enter")
            time.sleep(4)
        typed(PASSWORD)
        pressed("enter")
        time.sleep(4)
        check(lk.alive(), "faillock did not engage after 3 failures (test premise)")
        notices = [line for line in lk.output().splitlines() if "pam:" in line and "locked" in line.lower()]
        check(bool(notices), "pam_faillock's notice never surfaced; the user sees only 'Authentication failed':\n"
              + lk.output())
        faillock_reset()
        unlock(lk, before)
    finally:
        lk.close()
        release_console(before)
        faillock_reset()


def test_a_killed_holder_is_locked_again_by_its_warden():
    before = active_vt()
    lk = Locker("killed_holder")
    try:
        locked(lk, before)
        drawing = renderers(lk.proc.pid)
        wardens = [k for k in children(lk.proc.pid) if k not in drawing]
        check(len(wardens) == 1, f"want one warden beside the renderer, found {children(lk.proc.pid)}")
        warden = wardens[0]
        time.sleep(1)
        # Stopped, the renderer cannot see its holder go, and goes with it.
        os.kill(drawing[0], signal.SIGSTOP)
        os.kill(lk.proc.pid, signal.SIGKILL)
        check(wait_for(lambda: "locking again" in lk.output(), 8), "no word from the warden:\n" + lk.output())
        check(wait_for(lambda: gone(drawing[0]), 5), "the killed holder's renderer is still there")
        # The warden gave the console back and is the lock again: A console
        # of its own in front, its own renderer drawing on it.
        check(wait_for(lambda: active_vt() != before and bool(renderers(warden)) and fb_colors() > 16, 10),
              "the warden did not lock again:\n" + lk.output())
        typed(PASSWORD)
        pressed("enter")
        check(wait_for(lambda: gone(warden) and active_vt() == before, 15),
              f"the lock the warden took did not give {before} back on the password ({active_vt()}):\n" + lk.output())
        # Switching is free again.
        subprocess.run(["chvt", "3"], check=True)
        check(wait_for(lambda: active_vt() == "tty3", 5), "VT switching is still locked")
        subprocess.run(["chvt", before.removeprefix("tty")], check=True)
    finally:
        lk.close()
        release_console(before)
        faillock_reset()


# With no framebuffer to draw on the lock's prompt is text on its console, a dot
# for each character. It takes a password as the panels do: An arrow key and a
# function key are none of it, BackSpace takes a character back and Ctrl+U all.
def test_with_no_framebuffer_the_prompt_is_text():
    before = active_vt()
    fb0, hidden = Path("/dev/fb0"), Path("/dev/fb0.hidden")
    fb0.rename(hidden)
    lk = Locker("text_prompt")

    def shown() -> str:
        """The text on the console in front."""
        return Path("/dev/vcsu").read_bytes().decode("utf-32-le", errors="replace")

    def dots(count: int) -> None:
        check(wait_for(lambda: shown().count("●") == count, 5), f"{shown().count('●')} dots, not {count}:\n{shown().rstrip()}")

    try:
        check(wait_for(lambda: active_vt() != before and "PASSWORD" in shown(), 8), "no prompt on the lock's console:\n" + lk.output())
        typed("wrong")
        dots(5)
        pressed("up")
        pressed("f1")
        pressed("backspace")
        dots(4)
        pressed("ctrl+u")
        dots(0)
        pressed("up")
        unlock(lk, before)
    finally:
        hidden.rename(fb0)
        lk.close()
        release_console(before)
        faillock_reset()


def in_guest() -> bool:
    """A step of tests/qemu/guest.toml wrote it."""
    return Path("/etc/demiurge-guest").exists()


def main() -> None:
    global USER, PASSWORD, HOME, UID
    p = argparse.ArgumentParser()
    p.add_argument("--user", required=True)
    p.add_argument("--password", required=True)
    p.add_argument("-k", help="run only tests whose name contains this")
    a = p.parse_args()
    if os.geteuid() != 0 or not in_guest():
        log("ERROR", "refusing to run outside the QEMU test guest (and as root)")
        sys.exit(2)
    USER, PASSWORD = a.user, a.password
    entry = pwd.getpwnam(USER)
    HOME, UID = entry.pw_dir, entry.pw_uid

    sys.exit(judge(globals(), a.k))


if __name__ == "__main__":
    main()
