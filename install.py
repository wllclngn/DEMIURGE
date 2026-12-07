#!/usr/bin/env python3
"""
DEMIURGE's installer. It builds DEMIURGE and installs its binaries into one
directory:

    /usr/local/lib/demiurge/bin/  demiurge, gordian_knot, abraxas,
                                  cherrypie, medusa, gnosis

What is installed lives in manifest.py beside this file, which the PKGBUILD
reads too: The binaries, the session entry and what pacman must have put on
the disk. How it is installed is here.

The session puts its own directory first on its children's PATH, so a bind
(`medusa gui`, the lock) runs the binary beside the compositor. It also
starts demiurge.target, which wants ABRAXAS and cherrypie (abraxas.service,
cherrypie.service). /usr/local/bin keeps a symlink to demiurge for starting
it by hand.

Beside the binaries: The config, GORDIAN KNOT's PAM file, the ABRAXAS and
cherrypie units and greetd's config.

Login is greetd, its greeter gordian_knot --login inside cage; --tty leaves
login on the TTY.

An install or an update over v0.9.0's, in /usr/local/lib/demiurge/wayland/bin,
moves it here, the old directory a link to this one until the next boot.

Running from an Arch install (arch-chroot), where everything is root and
there is no user session yet:

    ./install.py -y --user <name>

--user names the account whose $HOME receives the config and the systemd
user units; as root the installer writes them directly and chowns, instead
of shelling out to sudo.
"""

import argparse
import functools
import importlib.util
import os
import pwd
import sys
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path
from datetime import datetime


# CONFIGURATION

PREFIX = Path("/usr/local/lib/demiurge")
BIN_DIR = PREFIX / "bin"
BIN_LINKS = Path("/usr/local/bin")
BUILD_DIR = Path("/tmp/demiurge-build")

# The session's user target, which wants ABRAXAS and cherrypie.
TARGET = "demiurge.target"

# greetd is the display manager; gordian_knot --login is its greeter. The
# config greetd shipped is kept beside DEMIURGE's for the uninstall to put
# back.
INSTALL_GREETD_CONFIG = Path("/etc/greetd/config.toml")
GREETD_BACKUP = Path("/etc/greetd/config.toml.bak")

# GORDIAN KNOT's PAM service, which its locks authenticate through.
INSTALL_GK_PAM = Path("/etc/pam.d/gordian_knot")


@dataclass
class Manifest:
    """What is installed, as manifest.py says."""
    wm: str
    binaries: list[str]
    packages: list[str]
    desktop: Path
    desktop_kind: str
    desktop_content: str
    gnosis_desktop: Path
    gnosis_desktop_content: str
    build_deps: list
    session_deps: list

    def installed(self, name: str) -> Path:
        return BIN_DIR / name

    def built(self, name: str) -> Path:
        return BUILD_DIR / "release" / name


# TARGET USER
#
# Everything above is root-owned and absolute. The config and the
# systemd *user* units are not: they live in the home directory of the
# account that will actually log in, which is not necessarily the
# account running this script. Under `arch-chroot` during an Arch
# install there is no such account logged in at all -- we're root, $HOME
# is /root, and the user was created minutes ago by useradd.
#
# resolve_target() binds the home-relative paths below once the target
# user is known: --user wins, then $SUDO_USER, then whoever is running
# us. The values here are placeholders so loading this file and --help
# work without resolution.

TARGET_USER = ""
TARGET_HOME = Path.home()
TARGET_UID = os.getuid()
TARGET_GID = os.getgid()

USER_UNITS = TARGET_HOME / ".config/systemd/user"
INSTALL_CONFIG_DIR = TARGET_HOME / ".config/demiurge"
INSTALL_CONFIG = INSTALL_CONFIG_DIR / "config.toml"

# True when we hold root directly (arch-chroot, or a `sudo` invocation).
# Privileged writes then skip sudo, and user-owned files get chowned to
# the target user after being written.
IS_ROOT = os.geteuid() == 0


def resolve_target(name: str | None) -> bool:
    """Bind the home-relative install paths to the target account.
    Returns False (with an error logged) if the account can't be
    resolved, which as root is fatal -- installing a user unit into
    /root is never what was meant."""
    global TARGET_USER, TARGET_HOME, TARGET_UID, TARGET_GID
    global USER_UNITS, INSTALL_CONFIG_DIR, INSTALL_CONFIG

    candidate = name or os.environ.get("SUDO_USER") or os.environ.get("USER")
    try:
        pw = pwd.getpwnam(candidate) if candidate else pwd.getpwuid(os.getuid())
    except KeyError:
        log_error(f"No such user: {candidate}")
        return False

    if pw.pw_uid == 0 and not name:
        log_error("Refusing to install the session for root.")
        log_error("Pass --user <name> to name the account that will log in.")
        return False

    TARGET_USER = pw.pw_name
    TARGET_HOME = Path(pw.pw_dir)
    TARGET_UID = pw.pw_uid
    TARGET_GID = pw.pw_gid

    USER_UNITS = TARGET_HOME / ".config/systemd/user"
    INSTALL_CONFIG_DIR = TARGET_HOME / ".config/demiurge"
    INSTALL_CONFIG = INSTALL_CONFIG_DIR / "config.toml"
    return True


def chown_to_target(path: Path) -> None:
    """Give a file we wrote as root back to the target user. No-op when
    we're not root -- the file is already theirs."""
    if not IS_ROOT:
        return
    try:
        os.chown(path, TARGET_UID, TARGET_GID)
    except OSError as e:
        log_warn(f"chown {path}: {e}")


def chown_tree_to_target(root: Path) -> None:
    """chown -R for a directory we created as root."""
    if not IS_ROOT or not root.exists():
        return
    chown_to_target(root)
    for entry in root.rglob("*"):
        chown_to_target(entry)


# LOGGING

def _timestamp() -> str:
    return datetime.now().strftime("[%H:%M:%S]")


def log_info(msg: str) -> None:
    print(f"{_timestamp()} [INFO]   {msg}")


def log_warn(msg: str) -> None:
    print(f"{_timestamp()} [WARN]   {msg}")


def log_error(msg: str) -> None:
    print(f"{_timestamp()} [ERROR]  {msg}")


# COMMAND EXECUTION

def run_cmd(cmd: list, cwd: Path | None = None, env: dict | None = None) -> int:
    print(f">>> {' '.join(cmd)}")
    result = subprocess.run(cmd, cwd=cwd, env=env)
    return result.returncode


def run_cmd_capture(cmd: list, cwd: Path | None = None,
                    env: dict | None = None) -> tuple[int, str, str]:
    result = subprocess.run(cmd, capture_output=True, text=True, cwd=cwd, env=env)
    return result.returncode, result.stdout, result.stderr


def run_cmd_sudo(cmd: list) -> int:
    """Run a command with root privilege. Already root (arch-chroot, or
    the whole script under sudo) means running it directly -- sudo may
    not even be installed in a freshly pacstrapped system."""
    return run_cmd(cmd if IS_ROOT else ["sudo"] + cmd)


def popen_sudo(cmd: list, **kwargs) -> subprocess.Popen:
    return subprocess.Popen(cmd if IS_ROOT else ["sudo"] + cmd, **kwargs)


def check_sudo_available(interactive: bool) -> bool:
    """Fail fast rather than blocking forever on a password prompt that
    nobody is there to answer. A scripted run (-y, or no tty) needs
    sudo to be passwordless; an interactive one just needs sudo to
    exist."""
    if IS_ROOT:
        return True
    if not shutil.which("sudo"):
        log_error("sudo not found and not running as root.")
        log_error("Run as root and pass --user <name>, or install sudo.")
        return False
    if interactive:
        return True
    ret, _, _ = run_cmd_capture(["sudo", "-n", "true"])
    if ret != 0:
        log_error("Non-interactive install needs passwordless sudo.")
        log_error("Run as root with --user <name>, or authenticate first")
        log_error("with `sudo -v` and re-run.")
        return False
    return True


def atomic_sudo_install(flags: list, src: Path, dst: Path) -> int:
    """Atomic binary install. GNU `install` opens with O_TRUNC and is not
    interrupt-safe: a SIGKILL between open and write leaves a 0-byte stub
    where the working binary used to be. That has burned us (GORDIAN KNOT
    auto-lock fired mid-install, user force-rebooted, returned to empty
    /usr/local/bin/demiurge).

    We write to <dst>.new, then rename. Rename within the same filesystem
    is atomic -- crash between the two steps leaves <dst> untouched and a
    stale <dst>.new alongside, which the next install overwrites."""
    staging = Path(str(dst) + ".new")
    ret = run_cmd_sudo(["install", "-D"] + flags + [str(src), str(staging)])
    if ret != 0:
        return ret
    return run_cmd_sudo(["mv", "-f", str(staging), str(dst)])


def atomic_write_user_file(dst: Path, content: str) -> bool:
    """Write a user-owned file atomically via staging + rename. Creates
    the parent dir if needed, chowning anything it had to create back to
    the target user. Returns True on success."""
    try:
        missing = [p for p in (dst.parent, *dst.parent.parents)
                   if not p.exists()]
        dst.parent.mkdir(parents=True, exist_ok=True)
        for created in missing:
            chown_to_target(created)
        staging = Path(str(dst) + ".new")
        staging.write_text(content)
        os.replace(staging, dst)
        chown_to_target(dst)
        return True
    except OSError as e:
        log_error(f"write {dst}: {e}")
        return False


def atomic_write_root_file(dst: Path, content: str, mode: str = "0644") -> bool:
    """Write a root-owned file atomically: `install -m MODE /dev/stdin`
    into <dst>.new, then rename. `install` sets the mode as it creates
    the file, so the staging path is never briefly world-writable the
    way a `tee` + `chmod` pair leaves it -- which matters most for the
    PAM stack, where a truncated or open file is the difference between
    unlocking the session and not."""
    staging = Path(str(dst) + ".new")
    try:
        run_cmd_sudo(["mkdir", "-p", str(dst.parent)])
        proc = popen_sudo(
            ["install", "-m", mode, "/dev/stdin", str(staging)],
            stdin=subprocess.PIPE,
        )
        proc.communicate(input=content.encode("utf-8"))
        if proc.returncode != 0:
            log_error(f"write {staging}: install exited {proc.returncode}")
            return False
    except OSError as e:
        log_error(f"write {staging}: {e}")
        return False
    return run_cmd_sudo(["mv", "-f", str(staging), str(dst)]) == 0


def user_bus_available() -> bool:
    """Whether the target user has a running systemd user manager. In an
    arch-chroot nobody is logged in, so there is no bus and every
    `systemctl --user` call is a guaranteed failure -- worth skipping
    loudly once instead of failing silently a dozen times."""
    if IS_ROOT:
        return False
    return Path(f"/run/user/{TARGET_UID}/bus").exists()


def systemctl_user(*args: str) -> int:
    if not user_bus_available():
        return 0
    ret, _, _ = run_cmd_capture(["systemctl", "--user", *args])
    return ret


def systemctl_system(*args: str) -> int:
    return run_cmd_sudo(["systemctl", *args])


def unit_active(unit: str) -> bool:
    return user_bus_available() and systemctl_user("is-active", "--quiet", unit) == 0


# SYSTEM DEPENDENCIES
#
# Rust crates are cargo's problem; these are the C libraries and the
# runtime programs pacman has to have put on the disk first. Split
# because the consequences differ: a missing BUILD library fails the
# cargo build outright, a missing RUNTIME program means the session
# installs and then can't start.
#
# Each entry: (pkg-config name or None, program name or None, pacman
# package, what it's for).

BUILD_DEPS = [
    ("cairo", None, "cairo", "Cairo: bar, lock screen, greeter, MEDUSA"),
    ("pango", None, "pango", "Pango text shaping"),
    ("pangocairo", None, "pango", "Pango/Cairo glue"),
    ("librsvg-2.0", None, "librsvg", "the icon theme's SVGs in GNOSIS"),
    ("xkbcommon", None, "libxkbcommon", "keymap handling"),
    (None, "pkg-config", "pkgconf", "used by the cairo/pango build scripts"),
    (None, "cmake", "cmake", "builds sublimation, GNOSIS's sort and search core"),
    (None, "cargo", "rust", "a working Rust toolchain (rustup needs a "
                            "`rustup default stable` first)"),
]

GREETD_DEPS = [
    (None, "greetd", "greetd", "the display manager"),
    (None, "cage", "cage", "kiosk compositor hosting the greeter"),
]


# SUBLIMATION
#
# GNOSIS orders and searches through sublimation, which lives in montauk
# (montauk/sublimation) and is copied nowhere. It is found as OUROBOROS's
# installer finds its own: In the montauk checkout beside this one where
# there is one, read and never changed; else in a shallow clone holding
# sublimation alone, kept in the user's cache and brought up to date at each
# build. MONTAUK_DIR names another checkout, and then nothing is fetched.

MONTAUK_REPO = "https://github.com/wllclngn/montauk.git"


def has_sublimation(montauk: Path) -> bool:
    return (montauk / "sublimation/src/include/sublimation.h").exists()


def fetched_montauk() -> Path:
    return TARGET_HOME / ".cache/demiurge/montauk"


def montauk_checkout(source_dir: Path) -> Path | None:
    """The montauk checkout there is to build from, nothing fetched."""
    named = os.environ.get("MONTAUK_DIR")
    found = [Path(named)] if named else [source_dir.parent / "montauk", fetched_montauk()]
    return next((montauk for montauk in found if has_sublimation(montauk)), None)


@functools.cache
def ensure_montauk(source_dir: Path) -> Path | None:
    """The montauk checkout to build from: Fetched where there is none, and
    brought up to date where it was fetched before."""
    named = os.environ.get("MONTAUK_DIR")
    if named:
        if not has_sublimation(Path(named)):
            log_error(f"No sublimation in MONTAUK_DIR ({named}): GNOSIS is built on it.")
            return None
        return Path(named)
    sibling = source_dir.parent / "montauk"
    if has_sublimation(sibling):
        log_info(f"sublimation: From the montauk checkout at {sibling}")
        return sibling

    if shutil.which("git") is None:
        log_error("git not found: It fetches sublimation where no montauk checkout is beside this one.")
        log_error("pacman -S --needed git")
        return None
    into = fetched_montauk()
    # Root may be working in the user's clone.
    git = ["git", "-c", f"safe.directory={into}"]
    if has_sublimation(into):
        log_info(f"sublimation: Bringing {into} up to date")
        if run_cmd(git + ["-C", str(into), "pull", "--ff-only"]) != 0:
            log_warn(f"{into} could not be brought up to date; building from it as it is.")
            log_warn("Remove it to have it fetched again.")
        chown_tree_to_target(into)
        return into

    log_info(f"sublimation: Fetching montauk into {into}")
    missing = [p for p in (into.parent, *into.parent.parents) if not p.exists()]
    into.parent.mkdir(parents=True, exist_ok=True)
    for created in missing:
        chown_to_target(created)
    shutil.rmtree(into, ignore_errors=True)
    # Shallow and sparse: The last commit's sublimation/ and nothing else,
    # or all of the last commit where git cannot make that.
    sparse = (run_cmd(["git", "clone", "--depth", "1", "--filter=blob:none", "--sparse", MONTAUK_REPO, str(into)]) == 0
              and run_cmd(git + ["-C", str(into), "sparse-checkout", "set", "sublimation"]) == 0)
    if not (sparse and has_sublimation(into)):
        shutil.rmtree(into, ignore_errors=True)
        run_cmd(["git", "clone", "--depth", "1", MONTAUK_REPO, str(into)])
    chown_tree_to_target(into)
    if not has_sublimation(into):
        log_error("montauk could not be fetched, and GNOSIS is built on its sublimation. Is the network up?")
        return None
    return into


# WHAT IS INSTALLED
#
# manifest.py holds it, the session entry's contents inlined: As a separate
# static file it desynced once (demiurge.desktop went missing from the
# deploy copy between v0.3.0 and v0.4.0). The units live in contrib/systemd/,
# where the session code's tests read them too.

def load_manifest() -> Manifest:
    path = Path(__file__).resolve().parent / "manifest.py"
    spec = importlib.util.spec_from_file_location("manifest", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return Manifest(wm=module.WM, binaries=module.BINARIES,
                    packages=module.PACKAGES, desktop=module.DESKTOP, desktop_kind=module.DESKTOP_KIND,
                    desktop_content=module.DESKTOP_CONTENT,
                    gnosis_desktop=module.GNOSIS_DESKTOP,
                    gnosis_desktop_content=module.GNOSIS_DESKTOP_CONTENT,
                    build_deps=module.BUILD_DEPS, session_deps=module.SESSION_DEPS)


MANIFEST = load_manifest()

# What v0.9.0 installed: A directory a stack, PREFIX/wayland/bin for the one
# there is, its compositor demiurge-wl-tty, and ABRAXAS and cherrypie as
# instances of unit templates (abraxas@wayland.service) under
# demiurge-wayland.target.
OLD_BIN_DIR = PREFIX / "wayland" / "bin"
OLD_WM = "demiurge-wl-tty"
OLD_TARGET = "demiurge-wayland.target"


def is_installed(manifest: Manifest) -> bool:
    return manifest.installed(manifest.wm).exists() or (OLD_BIN_DIR / OLD_WM).exists()


# Programs whose presence on disk isn't proof they work. /usr/bin/cargo
# is a rustup shim: it exists the moment `pacman -S rustup` lands and
# errors on every invocation until `rustup default stable` has run,
# which needs network. A which() check passes and the build then fails
# for a reason that has nothing to do with the build. The `rust` package
# ships a real toolchain instead, which is what provisioning should use.
DEP_PROBES = {
    "cargo": ["cargo", "--version"],
}


def dep_present(pc_name: str | None, program: str | None) -> bool:
    if program is not None:
        if shutil.which(program) is None:
            return False
        probe = DEP_PROBES.get(program)
        if probe is not None:
            ret, _, _ = run_cmd_capture(probe)
            if ret != 0:
                return False
    if pc_name is not None:
        ret, _, _ = run_cmd_capture(["pkg-config", "--exists", pc_name])
        if ret != 0:
            return False
    return True


def report_deps(deps: list, label: str) -> list:
    """Print one group's status. Returns the pacman packages that are
    missing, de-duplicated, in listed order."""
    print(f"  {label}:")
    missing = []
    for pc_name, program, package, purpose in deps:
        ok = dep_present(pc_name, program)
        mark = "present" if ok else "MISSING"
        print(f"    {package:<16} {mark:<8} {purpose}")
        if not ok and package not in missing:
            missing.append(package)
    print()
    return missing


def cmd_deps(manifest: Manifest, args, source_dir: Path) -> bool:
    """Report what the build and the session need from pacman."""
    log_info("DEMIURGE system dependencies")
    print()

    if shutil.which("pkg-config") is None:
        log_warn("pkg-config missing; library checks below will all read")
        log_warn("MISSING. Install pkgconf and re-run for a true picture.")
        print()

    missing = report_deps(BUILD_DEPS, "Build")
    montauk = montauk_checkout(source_dir)
    if montauk is not None:
        print(f"  sublimation: From the montauk checkout at {montauk}")
    elif os.environ.get("MONTAUK_DIR"):
        print(f"  sublimation: MISSING from MONTAUK_DIR ({os.environ['MONTAUK_DIR']})")
    else:
        print(f"  sublimation: Fetched from {MONTAUK_REPO} when DEMIURGE is built")
        if shutil.which("git") is None:
            print(f"    {'git':<16} {'MISSING':<8} fetches it")
            missing.append("git")
    print()
    missing += [p for p in report_deps(manifest.build_deps + manifest.session_deps, "Session")
                if p not in missing]
    missing += [p for p in report_deps(GREETD_DEPS, "Login (greetd)") if p not in missing]

    if missing:
        print("  pacman -S --needed " + " ".join(missing))
    else:
        print("  Everything DEMIURGE needs is present.")
    print()
    return not missing


def preflight_deps(manifest: Manifest, greetd: bool) -> bool:
    """Check only what this install actually needs. Build libraries are
    fatal; runtime programs warn, since a machine being provisioned may
    install them later in the same pacman transaction."""
    deps = list(BUILD_DEPS) + manifest.build_deps
    missing = [pkg for pc, prog, pkg, _ in deps
               if not dep_present(pc, prog)]
    if missing:
        log_error("Missing build dependencies: " + " ".join(dict.fromkeys(missing)))
        log_error("pacman -S --needed " + " ".join(dict.fromkeys(missing)))
        log_error("Run `./install.py deps` for the full picture.")
        return False

    runtime = list(manifest.session_deps)
    if greetd:
        runtime += GREETD_DEPS
    absent = [pkg for pc, prog, pkg, _ in runtime if not dep_present(pc, prog)]
    if absent:
        log_warn("Not installed yet, needed to start a session: "
                 + " ".join(dict.fromkeys(absent)))
    return True


# CONFIG VALIDATION

def validate_config(binary: Path, config_path: Path) -> bool:
    """Validate the user's config against the freshly-built schema.
    Used at install time to catch a stale config that would otherwise
    crash the session at first login.

    gordian_knot takes `--check-config` and loads demiurge_core's schema,
    and it always builds.

    Note: gordian_knot reads $HOME/.config/demiurge/config.toml
    directly and takes no path argument, so `config_path` is steered by
    handing the child a $HOME whose config dir is the one we mean --
    which is also what makes this work when we're root installing for
    somebody else."""
    if not binary.exists():
        # Binary not available yet (build hasn't run). Skip.
        return True
    log_info(f"Validating {config_path}")
    env = os.environ.copy()
    env["HOME"] = str(config_path.parent.parent.parent)
    ret, _, stderr = run_cmd_capture([str(binary), "--check-config"], env=env)
    if ret != 0 and stderr.strip():
        for line in stderr.strip().splitlines():
            print(f"         {line}")
    return ret == 0


def should_replace_config(args) -> bool:
    """Decide whether to back up and replace a broken config. --yes or
    non-interactive stdin both default to yes."""
    if getattr(args, "yes", False):
        return True
    try:
        response = input(
            "Back up the broken config and replace with shipped default? [Y/n]: "
        ).strip().lower()
        return response in ("", "y", "yes")
    except EOFError:
        log_info("Non-interactive -- defaulting to replace.")
        return True


def phase(name: str) -> None:
    """Print a phase banner. Called between major install steps."""
    print()
    log_info(f"PHASE: {name}")


# BUILD

def build(manifest: Manifest, source_dir: Path, args) -> bool:
    """Cargo build the packages the module names."""
    if args.skip_build:
        log_info(f"Using the binaries already in {BUILD_DIR}/release")
    else:
        if shutil.which("cargo") is None:
            log_error("cargo not found. Install Rust: https://rustup.rs")
            return False
        montauk = ensure_montauk(source_dir)
        if montauk is None:
            return False
        log_info("Building DEMIURGE")
        env = os.environ.copy()
        env["CARGO_TARGET_DIR"] = str(BUILD_DIR)
        env["MONTAUK_DIR"] = str(montauk)
        cmd = ["cargo", "build", "--release"] + [arg for p in manifest.packages for arg in ("-p", p)]
        print(f">>> CARGO_TARGET_DIR={BUILD_DIR} {' '.join(cmd)}")
        if subprocess.run(cmd, cwd=source_dir, env=env).returncode != 0:
            log_error("Build failed")
            return False

    wm = manifest.built(manifest.wm)
    if not wm.exists():
        log_error(f"{wm} not found")
        return False
    log_info(f"Built: {wm} ({wm.stat().st_size // 1024} KB)")

    # A build run as root leaves a root-owned target dir that the user's
    # own later `install.py update` can't write to. Hand it over now.
    if IS_ROOT and not args.skip_build:
        log_info(f"Handing {BUILD_DIR} to {TARGET_USER}")
        chown_tree_to_target(BUILD_DIR)
    return True


# INSTALL STEPS

def install_config(manifest: Manifest, source_dir: Path, args) -> bool:
    """The config: Written from config.default.toml when there is
    none, and validated against the new build when there is."""
    source_config = source_dir / "config.default.toml"
    try:
        # ~/.config among them, which an account that never logged in lacks.
        created = [p for p in INSTALL_CONFIG_DIR.parents if not p.exists()]
        INSTALL_CONFIG_DIR.mkdir(parents=True, exist_ok=True)
        for path in (INSTALL_CONFIG_DIR, *created):
            chown_to_target(path)
    except OSError as e:
        log_error(f"Failed to create {INSTALL_CONFIG_DIR}: {e}")
        return False

    if not INSTALL_CONFIG.exists():
        if source_config.exists():
            log_info(f"Writing default config: {INSTALL_CONFIG}")
            shutil.copy2(source_config, INSTALL_CONFIG)
            chown_to_target(INSTALL_CONFIG)
        else:
            log_warn("config.default.toml not found in source")
        return True

    # A bad config would kill the session at login.
    if validate_config(manifest.built("gordian_knot"), INSTALL_CONFIG):
        log_info(f"Config preserved: {INSTALL_CONFIG}")
        return True
    log_warn(f"Existing config fails validation: {INSTALL_CONFIG}")
    if should_replace_config(args):
        backup = INSTALL_CONFIG.with_suffix(".toml.bak")
        log_info(f"Backing up to {backup}")
        shutil.copy2(INSTALL_CONFIG, backup)
        chown_to_target(backup)
        if source_config.exists():
            log_info(f"Writing fresh default config: {INSTALL_CONFIG}")
            shutil.copy2(source_config, INSTALL_CONFIG)
            chown_to_target(INSTALL_CONFIG)
        else:
            log_warn("config.default.toml not found in source; not replaced")
    else:
        log_warn("Keeping broken config per user choice. The session will fail to start.")
    return True


def install_binaries(manifest: Manifest) -> bool:
    """The binaries into their directory, GORDIAN KNOT setuid root: The VT
    lock's holder becomes root fully (the VT, PAM in forked children); the
    renderer, the session lock and the greeter drop to the user
    (core/gordian_knot's privsep.rs)."""
    for name in manifest.binaries:
        src = manifest.built(name)
        if not src.exists():
            log_warn(f"{src} not found in the build output; skipping {name}")
            continue
        dst = manifest.installed(name)
        flags = ["-m4755", "-o", "root", "-g", "root"] if name == "gordian_knot" else ["-m755"]
        log_info(f"Installing {dst}" + (" (setuid-root)" if name == "gordian_knot" else ""))
        if atomic_sudo_install(flags, src, dst) != 0:
            log_error(f"Failed to install {dst}")
            return False
    return True


def link_entry_points(manifest: Manifest) -> bool:
    """/usr/local/bin links into the binaries' directory: The compositor,
    for starting it by hand, and any name an older install left there, as a
    file or as a link into v0.9.0's directory, so a session still running
    the old binaries finds its locker and tools until it is restarted.
    v0.9.0's link to its compositor goes."""
    def into_old(link: Path) -> bool:
        return link.is_symlink() and Path(os.readlink(link)).parent == OLD_BIN_DIR

    names = [manifest.wm] + [n for n in manifest.binaries if n != manifest.wm and (
        (BIN_LINKS / n).is_file() and not (BIN_LINKS / n).is_symlink() or into_old(BIN_LINKS / n))]
    for name in names:
        target = manifest.installed(name)
        if not target.exists():
            continue
        log_info(f"Linking {BIN_LINKS / name} -> {target}")
        if run_cmd_sudo(["ln", "-sfn", str(target), str(BIN_LINKS / name)]) != 0:
            log_error(f"Failed to link {BIN_LINKS / name}")
            return False
    if into_old(BIN_LINKS / OLD_WM):
        log_info(f"Removing {BIN_LINKS / OLD_WM}")
        run_cmd_sudo(["rm", "-f", str(BIN_LINKS / OLD_WM)])
    return True


def boot_time() -> float:
    """When this boot began, in seconds since the epoch."""
    for line in Path("/proc/stat").read_text().splitlines():
        if line.startswith("btime "):
            return float(line.split()[1])
    return 0.0


def repoint_greetd() -> bool:
    """greetd's config, where it names v0.9.0's directory, naming the
    binaries' own, the rest of it as it was. greetd reads it as it next
    starts."""
    try:
        text = INSTALL_GREETD_CONFIG.read_text()
    except OSError:
        return True
    if f"{OLD_BIN_DIR}/" not in text:
        return True
    log_info(f"Pointing {INSTALL_GREETD_CONFIG} at {BIN_DIR}")
    return atomic_write_root_file(INSTALL_GREETD_CONFIG, text.replace(f"{OLD_BIN_DIR}/", f"{BIN_DIR}/"), "0644")


def retire_old_layout() -> bool:
    """v0.9.0's directory, moved: A link to the binaries' own until the next
    boot, since what started from it looks there until it ends. The running
    session keeps it first on its children's PATH, for the lock and its
    tools, and greetd, which reads its config only as it starts, starts its
    greeter from it. The first install or update after a boot takes it
    away."""
    if not repoint_greetd():
        log_error(f"Failed to point {INSTALL_GREETD_CONFIG} at {BIN_DIR}")
        return False
    if OLD_BIN_DIR.is_symlink():
        if OLD_BIN_DIR.lstat().st_mtime < boot_time():
            log_info(f"Removing {OLD_BIN_DIR.parent}: Nothing started before this boot is left to look there")
            if run_cmd_sudo(["rm", "-rf", str(OLD_BIN_DIR.parent)]) != 0:
                log_warn(f"Failed to remove {OLD_BIN_DIR.parent}")
        return True
    if not OLD_BIN_DIR.is_dir():
        return True
    log_info(f"Linking {OLD_BIN_DIR} to {BIN_DIR} until the next boot, for what started from it")
    moved = OLD_BIN_DIR.with_name("bin.old")
    run_cmd_sudo(["rm", "-rf", str(moved)])
    if (run_cmd_sudo(["mv", "-T", str(OLD_BIN_DIR), str(moved)]) != 0
            or run_cmd_sudo(["ln", "-s", "../bin", str(OLD_BIN_DIR)]) != 0):
        log_error(f"Failed to link {OLD_BIN_DIR} to {BIN_DIR}")
        return False
    run_cmd_sudo(["rm", "-rf", str(moved)])
    return True


def install_session(manifest: Manifest, source_dir: Path) -> bool:
    """The session entry the display manager lists, GNOSIS's entry and the
    session's target."""
    log_info(f"Installing {manifest.desktop_kind} entry: {manifest.desktop}")
    if not atomic_write_root_file(manifest.desktop, manifest.desktop_content, "0644"):
        log_error(f"Failed to install {manifest.desktop_kind} entry")
        return False
    log_info(f"Installing GNOSIS's entry: {manifest.gnosis_desktop}")
    if not atomic_write_root_file(manifest.gnosis_desktop, manifest.gnosis_desktop_content, "0644"):
        log_error("Failed to install GNOSIS's entry")
        return False

    # demiurge.target, where v0.9.0 had demiurge-wayland.target, wanting
    # ABRAXAS's and cherrypie's instances, and an install before it
    # demiurge-session.target.
    for old in (OLD_TARGET, "demiurge-session.target"):
        if (USER_UNITS / old).exists():
            log_info(f"Retiring {old} for {TARGET}")
            (USER_UNITS / old).unlink()
    old_wants = USER_UNITS / f"{OLD_TARGET}.wants"
    for name in ("abraxas", "cherrypie"):
        if (old_wants / f"{name}@wayland.service").is_symlink():
            (old_wants / f"{name}@wayland.service").unlink()
    if old_wants.is_dir() and not any(old_wants.iterdir()):
        old_wants.rmdir()
    log_info(f"Installing {USER_UNITS / TARGET}")
    if not atomic_write_user_file(USER_UNITS / TARGET,
                                  (source_dir / "contrib" / "systemd" / TARGET).read_text()):
        log_error(f"Failed to install {TARGET}")
        return False
    systemctl_user("daemon-reload")
    return True


def install_pam() -> bool:
    """GORDIAN KNOT's PAM service. Minimal -- delegate to system-auth for
    the real password machinery."""
    log_info(f"Installing PAM stack: {INSTALL_GK_PAM}")
    if not atomic_write_root_file(INSTALL_GK_PAM, "auth include system-auth\n", "0644"):
        log_error("Failed to install PAM stack file")
        return False
    return True


def wants_link(unit: str) -> Path:
    return USER_UNITS / f"{TARGET}.wants" / unit


def install_units(source_dir: Path) -> bool:
    """ABRAXAS's and cherrypie's units, enabled under the session's target,
    and what older installs left retired: v0.9.0's template instances and,
    before them, a binary each in ~/.local/bin, and ABRAXAS's ZIP database
    and weather cache, which it no longer reads. One this replaces while it
    ran is started at once, so the screen keeps its temperature until the
    next login."""
    replace_now = False
    for name in ("abraxas", "cherrypie"):
        template, instance = USER_UNITS / f"{name}@.service", f"{name}@wayland.service"
        if template.exists():
            replace_now |= unit_active(instance)
            log_info(f"Retiring {instance} for {name}.service")
            systemctl_user("disable", "--now", instance)
            template.unlink()
        old = TARGET_HOME / ".local" / "bin" / name
        if old.exists():
            log_info(f"Removing {old}")
            old.unlink()
    for old in ("us_zipcodes.bin", "weather_cache.json"):
        path = TARGET_HOME / ".config" / "abraxas" / old
        if path.exists():
            log_info(f"Removing {path}")
            path.unlink()

    for name in ("abraxas", "cherrypie"):
        unit = USER_UNITS / f"{name}.service"
        content = (source_dir / "contrib" / "systemd" / unit.name).read_text()
        # One of this name that differs, an install's before v0.9.0 or this
        # one's before it changed: The links its [Install] made go with it.
        if unit.exists() and unit.read_text() != content:
            replace_now |= unit_active(unit.name)
            systemctl_user("disable", unit.name)
        log_info(f"Installing {unit}")
        if not atomic_write_user_file(unit, content):
            log_error(f"Failed to install {unit.name}")
            return False
    systemctl_user("daemon-reload")

    ok = True
    for name in ("abraxas", "cherrypie"):
        unit = f"{name}.service"
        if not user_bus_available():
            # What `enable` makes, made by hand: The unit is wanted by the
            # session's target.
            link = wants_link(unit)
            if not link.is_symlink():
                log_info(f"No user systemd manager for {TARGET_USER}; linking {link}")
                link.parent.mkdir(parents=True, exist_ok=True)
                chown_to_target(link.parent)
                link.symlink_to(USER_UNITS / unit)
                if IS_ROOT:
                    os.lchown(link, TARGET_UID, TARGET_GID)
            continue
        if systemctl_user("enable", unit) != 0:
            log_warn(f"Failed to enable {unit}; enable it by hand: systemctl --user enable {unit}")
            ok = False
            continue
        log_info(f"Enabled {unit}")
        if replace_now or unit_active(TARGET):
            systemctl_user("restart", unit)
    return ok


def greetd_runs_ours() -> bool:
    """Whether greetd's config is one this installer wrote: Its greeter is a
    gordian_knot under PREFIX."""
    try:
        text = INSTALL_GREETD_CONFIG.read_text()
    except OSError:
        return False
    return f"{PREFIX}/" in text


def install_greetd(manifest: Manifest, source_dir: Path) -> bool:
    """greetd's config naming DEMIURGE's greeter, and greetd enabled, so
    the machine boots to gordian_knot --login instead of a bare TTY: The
    one thing DEMIURGE installs into /etc that isn't its own. A config
    that isn't DEMIURGE's is kept as config.toml.bak for the uninstall to
    put back."""
    source = source_dir / "contrib" / "greetd" / "config.toml"
    if not source.exists():
        log_error(f"greetd config not found in source: {source}")
        return False

    if not shutil.which("greetd"):
        log_warn("greetd is not installed; writing the config anyway.")
        log_warn("pacman -S greetd cage, then: systemctl enable greetd.service")

    if INSTALL_GREETD_CONFIG.exists() and not greetd_runs_ours():
        log_info(f"Backing up existing greetd config to {GREETD_BACKUP}")
        if run_cmd_sudo(["cp", "-a", str(INSTALL_GREETD_CONFIG), str(GREETD_BACKUP)]) != 0:
            log_error("Failed to back up the existing greetd config")
            return False

    log_info(f"Installing greetd config, the GORDIAN KNOT greeter: {INSTALL_GREETD_CONFIG}")
    content = source.read_text().replace("/usr/local/bin/gordian_knot", str(manifest.installed("gordian_knot")))
    if not atomic_write_root_file(INSTALL_GREETD_CONFIG, content, "0644"):
        log_error("Failed to install greetd config")
        return False

    # greetd's own package creates the `greeter` user; without it the
    # daemon starts and then fails to drop privileges for the greeter.
    try:
        pwd.getpwnam("greeter")
    except KeyError:
        log_warn("No `greeter` user; greetd will fail to start its greeter.")
        log_warn("The greetd package creates it -- install greetd first.")

    log_info("Enabling greetd.service")
    if systemctl_system("enable", "greetd.service") != 0:
        log_warn("Failed to enable greetd.service; enable it by hand.")
        return True

    log_info("The session greetd starts on login comes from")
    log_info(f"[gordian_knot].session_cmd in {INSTALL_CONFIG}")
    return True


def retire_greetd() -> None:
    """greetd once DEMIURGE, whose greeter its config names, is
    uninstalled: The config greetd had before DEMIURGE's, with greetd
    disabled."""
    if not greetd_runs_ours():
        return
    if GREETD_BACKUP.exists():
        log_info(f"Restoring {INSTALL_GREETD_CONFIG} from {GREETD_BACKUP}")
        run_cmd_sudo(["mv", "-f", str(GREETD_BACKUP), str(INSTALL_GREETD_CONFIG)])
    log_info("Disabling greetd.service; its greeter went with DEMIURGE")
    systemctl_system("disable", "greetd.service")


# COMMANDS

def cmd_install(manifest: Manifest, args, source_dir: Path) -> bool:
    if not args.skip_build and not preflight_deps(manifest, not args.tty):
        return False

    print()
    log_info("Plan:")
    log_info(f"  - Target user: {TARGET_USER} ({TARGET_HOME})")
    log_info(f"  - DEMIURGE into {BIN_DIR}")
    log_info(f"  - Login: {'the TTY' if args.tty else 'greetd and the GORDIAN KNOT greeter'}")
    if not user_bus_available():
        log_info("  - No user systemd manager: units installed, not enabled")

    phase("DEMIURGE")
    steps = (
        lambda: build(manifest, source_dir, args),
        lambda: install_config(manifest, source_dir, args),
        lambda: install_binaries(manifest),
        lambda: link_entry_points(manifest),
        retire_old_layout,
        lambda: install_session(manifest, source_dir),
        install_pam,
    )
    if not all(step() for step in steps):
        return False
    units_ok = install_units(source_dir)

    greetd_ok = True
    if not args.tty:
        phase("greetd login")
        greetd_ok = install_greetd(manifest, source_dir)
        if not greetd_ok:
            log_warn("greetd wiring failed; the machine will boot to a TTY")

    print()
    log_info(f"DEMIURGE installed in {BIN_DIR}")
    log_info(f"Session:  {manifest.desktop}")
    log_info(f"Config:   {INSTALL_CONFIG}")
    log_info(f"Target:   {USER_UNITS / TARGET}")
    if not (units_ok and greetd_ok):
        log_warn("Some steps failed; see the PHASE logs above for details.")
    if args.tty:
        log_info(f"Login stays on the TTY; start {manifest.wm} from it.")
    else:
        log_info("Reboot: greetd shows the GORDIAN KNOT login screen.")
    return True


def cmd_update(manifest: Manifest, args, source_dir: Path) -> bool:
    """Rebuilt and reinstalled where the source changed, and v0.9.0's install
    moved whatever changed; installed whole where DEMIURGE is not
    installed."""
    if not is_installed(manifest):
        log_info("DEMIURGE is not installed -- running a full install")
        return cmd_install(manifest, args, source_dir)
    log_info("Checking for updates")
    wm = manifest.installed(manifest.wm)
    if not wm.exists():
        log_info(f"DEMIURGE is installed in {OLD_BIN_DIR}; moving it to {BIN_DIR}")
    installed_mtime = wm.stat().st_mtime if wm.exists() else 0.0
    # A montauk fetched before is brought up to date first, so that what
    # changed in its sublimation is seen here.
    montauk = None if args.skip_build else ensure_montauk(source_dir)
    sublimation = (montauk or source_dir) / "sublimation"
    changed = next((f for f in [*source_dir.glob("**/src/**/*.rs"), *source_dir.glob("**/Cargo.toml"),
                                *source_dir.glob("core/*/build.rs"), *source_dir.glob("contrib/systemd/*"),
                                *sublimation.glob("CMakeLists.txt"), *sublimation.glob("src/**/*.[ch]")]
                    if f.stat().st_mtime > installed_mtime), None)
    if changed is None and not args.skip_build:
        log_info("Already up to date")
        return retire_old_layout()
    if changed is not None and wm.exists():
        log_info(f"Source updated: {changed.relative_to(source_dir) if changed.is_relative_to(source_dir) else changed}")
    steps = (
        lambda: build(manifest, source_dir, args),
        lambda: install_binaries(manifest),
        lambda: link_entry_points(manifest),
        retire_old_layout,
        lambda: install_session(manifest, source_dir),
        install_pam,
        lambda: install_units(source_dir),
    )
    if not all(step() for step in steps):
        return False

    # An update is exactly when the schema moves out from under a config
    # that was fine yesterday, and the symptom is a session that dies at
    # the next login.
    if INSTALL_CONFIG.exists():
        if validate_config(manifest.built("gordian_knot"), INSTALL_CONFIG):
            log_info(f"Config still valid: {INSTALL_CONFIG}")
        else:
            log_warn(f"Config fails validation against the new build: {INSTALL_CONFIG}")
            log_warn("Fix it before logging out, or the session won't start.")

    log_info("Update complete")
    log_info("Log out and back in to pick up the new binaries.")
    return True


def cmd_uninstall(manifest: Manifest, args, source_dir: Path) -> bool:
    log_info("Uninstalling DEMIURGE")

    # This install's units, and v0.9.0's instances where it was never moved.
    for name in ("abraxas", "cherrypie"):
        for unit in (f"{name}.service", f"{name}@wayland.service"):
            systemctl_user("disable", "--now", unit)

    removed = False
    for link in BIN_LINKS.iterdir() if BIN_LINKS.exists() else []:
        if link.is_symlink() and Path(os.readlink(link)).parent in (BIN_DIR, OLD_BIN_DIR):
            log_info(f"Removing {link}")
            removed |= run_cmd_sudo(["rm", "-f", str(link)]) == 0
    for path in (manifest.desktop, manifest.gnosis_desktop, BIN_DIR, OLD_BIN_DIR.parent):
        if path.exists():
            log_info(f"Removing {path}")
            removed |= run_cmd_sudo(["rm", "-rf", str(path)]) == 0
    user_files = [USER_UNITS / unit for unit in (TARGET, "abraxas.service", "cherrypie.service",
                                                 OLD_TARGET, "abraxas@.service", "cherrypie@.service")]
    user_files += [wants_link(f"{name}.service") for name in ("abraxas", "cherrypie")]
    user_files += [USER_UNITS / f"{OLD_TARGET}.wants" / f"{name}@wayland.service" for name in ("abraxas", "cherrypie")]
    if INSTALL_GK_PAM.exists():
        log_info(f"Removing {INSTALL_GK_PAM}")
        removed |= run_cmd_sudo(["rm", "-f", str(INSTALL_GK_PAM)]) == 0
    if PREFIX.exists() and not any(PREFIX.iterdir()):
        run_cmd_sudo(["rmdir", str(PREFIX)])
    for f in user_files:
        if f.is_symlink() or f.exists():
            log_info(f"Removing {f}")
            f.unlink()
            removed = True
    for target in (TARGET, OLD_TARGET):
        wants = USER_UNITS / f"{target}.wants"
        if wants.is_dir() and not any(wants.iterdir()):
            wants.rmdir()
    systemctl_user("daemon-reload")
    retire_greetd()

    if not removed:
        log_warn("No DEMIURGE files found")
    else:
        log_info("DEMIURGE uninstalled")
    if INSTALL_CONFIG_DIR.exists():
        log_info(f"Config directory preserved: {INSTALL_CONFIG_DIR}")
    return True


def cmd_status(manifest: Manifest, args, source_dir: Path) -> bool:
    log_info("DEMIURGE status")
    print()
    print(f"  User:     {TARGET_USER} ({TARGET_HOME})")
    print()
    print(f"  DEMIURGE: {BIN_DIR}")
    for name in manifest.binaries:
        path = manifest.installed(name)
        state = "NOT INSTALLED"
        if path.exists():
            state = f"{path.stat().st_size // 1024} KB"
            if name == "gordian_knot":
                state += f", mode {oct(path.stat().st_mode)[-4:]} (setuid-root expected: 4755)"
        print(f"    {name:<16} {state}")
    if OLD_BIN_DIR.is_dir() and not OLD_BIN_DIR.is_symlink():
        print(f"    v0.9.0's install in {OLD_BIN_DIR}: ./install.py update moves it")
    print(f"    session          {'installed' if manifest.desktop.exists() else 'NOT INSTALLED'}: {manifest.desktop}")
    print(f"    gnosis entry     {'installed' if manifest.gnosis_desktop.exists() else 'NOT INSTALLED'}: {manifest.gnosis_desktop}")
    print(f"    target           {'installed' if (USER_UNITS / TARGET).exists() else 'NOT INSTALLED'}: {TARGET}")
    for name in ("abraxas", "cherrypie"):
        unit = f"{name}.service"
        print(f"    {unit:<25} {'enabled' if wants_link(unit).is_symlink() else 'not enabled'}")
    print()

    print(f"  Config:      {INSTALL_CONFIG} ({'exists' if INSTALL_CONFIG.exists() else 'NOT FOUND'})")
    print(f"  PAM stack:   {INSTALL_GK_PAM} ({'installed' if INSTALL_GK_PAM.exists() else 'NOT INSTALLED'})")
    enabled = run_cmd_capture(["systemctl", "is-enabled", "--quiet", "greetd.service"])[0] == 0
    print(f"  greetd:      {INSTALL_GREETD_CONFIG} "
          f"({'the GORDIAN KNOT greeter' if greetd_runs_ours() else 'no DEMIURGE greeter'}, "
          f"{'enabled' if enabled else 'not enabled'})")
    print("  Idle lock:   [input.idle] lock_seconds > 0 in the config")
    print()
    installed = is_installed(manifest)
    print(f"  Overall: {'INSTALLED' if installed else 'NOT INSTALLED'}")
    return installed


# MAIN

def main() -> int:
    parser = argparse.ArgumentParser(
        prog="./install.py",
        description="Install DEMIURGE",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="""
Commands:
  (default)   Build and install DEMIURGE
  uninstall   Remove DEMIURGE; the config is preserved
  update      Rebuild and reinstall if the source changed (not installed:
              install as the default does)
  status      Show what is installed
  deps        Report system dependencies and the pacman line

Login is greetd running the GORDIAN KNOT greeter inside cage; --tty leaves
login on the TTY.

From an Arch install, inside arch-chroot:
  ./install.py -y --user <name>
"""
    )

    parser.add_argument("command", nargs="?", default="install",
                       choices=["install", "uninstall", "status", "deps", "update"],
                       help="Command to run (default: install)")
    parser.add_argument("--user", metavar="NAME",
                       help="Account whose $HOME receives the config and the "
                            "systemd user units. Required when running as "
                            "root; otherwise defaults to $SUDO_USER or you.")
    parser.add_argument("--tty", action="store_true",
                       help="Leave login on the TTY rather than set up greetd "
                            "with the GORDIAN KNOT greeter")
    parser.add_argument("-y", "--yes", action="store_true",
                       help="Assume yes to prompts (non-interactive installs)")
    parser.add_argument("--skip-build", action="store_true",
                       help=f"Install the binaries already in {BUILD_DIR}/release")

    args = parser.parse_args()
    manifest = MANIFEST
    source_dir = Path(__file__).parent.resolve()

    print()
    log_info("DEMIURGE installer")
    log_info(f"Source: {source_dir}")

    if args.command == "deps":
        print()
        return 0 if cmd_deps(manifest, args, source_dir) else 1

    if not resolve_target(args.user):
        return 1
    log_info(f"Target user: {TARGET_USER} ({TARGET_HOME})")
    if IS_ROOT:
        log_info("Running as root; privileged writes skip sudo.")

    # -y also means "nobody is watching", which is the case that has to
    # fail fast instead of parking on an unanswerable sudo prompt.
    if args.command in ("install", "update", "uninstall"):
        if not check_sudo_available(interactive=not args.yes and sys.stdin.isatty()):
            return 1
    print()

    commands = {
        "install": cmd_install,
        "uninstall": cmd_uninstall,
        "status": cmd_status,
        "update": cmd_update,
    }
    return 0 if commands[args.command](manifest, args, source_dir) else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        print("\nInterrupted by user.")
        sys.exit(130)
