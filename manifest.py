"""What DEMIURGE installs, a module of ./install.py and the PKGBUILD, never
run on its own: Its binaries, its session entry and what pacman must have
put on the disk for it."""

import sys
from pathlib import Path

# The compositor, also its /usr/local/bin link.
WM = "demiurge"
# Each binary installed into its directory, by the name cargo builds it under.
BINARIES = ["demiurge", "gordian_knot", "abraxas", "cherrypie", "medusa", "gnosis", "demiurge-settings"]
# The packages built for it.
PACKAGES = ["demiurge", "gordian_knot", "abraxas", "cherrypie", "medusa", "gnosis", "demiurge-settings"]

DESKTOP = Path("/usr/share/wayland-sessions/demiurge.desktop")
DESKTOP_KIND = "wayland-session"
DESKTOP_CONTENT = """\
[Desktop Entry]
Name=DEMIURGE
Comment=Opinionated Linux desktop
Exec=/usr/local/lib/demiurge/bin/demiurge
TryExec=/usr/local/lib/demiurge/bin/demiurge
Type=Application
DesktopNames=DEMIURGE
"""

# What GNOSIS opens: A folder, and an archive, whose folder it shows with the
# archive selected. An archive has two names for its type, the shared MIME
# database's, which GIO's programs ask by, and file(1)'s, which xdg-open asks
# by where no desktop answers it: To file a tar under gzip is gzip.
GNOSIS_TYPES = [
    "inode/directory",
    "application/zip", "application/x-7z-compressed", "application/vnd.rar", "application/x-rar",
    "application/vnd.efi.iso", "application/x-cd-image", "application/x-iso9660-image", "application/x-tar",
    "application/x-compressed-tar", "application/x-bzip1-compressed-tar", "application/x-bzip2-compressed-tar",
    "application/x-xz-compressed-tar", "application/x-zstd-compressed-tar", "application/x-lz4-compressed-tar",
    "application/x-lzip-compressed-tar", "application/x-lzma-compressed-tar", "application/x-tarz",
    "application/gzip", "application/x-bzip2", "application/x-xz", "application/zstd", "application/x-lz4",
    "application/x-lzip", "application/x-lzma", "application/x-compress",
]

# GNOSIS's entry, through which xdg-open finds the opener of each.
GNOSIS_DESKTOP = Path("/usr/share/applications/gnosis.desktop")
GNOSIS_DESKTOP_CONTENT = f"""\
[Desktop Entry]
Name=GNOSIS
Comment=DEMIURGE's file manager
Exec=/usr/local/lib/demiurge/bin/gnosis %f
TryExec=/usr/local/lib/demiurge/bin/gnosis
Type=Application
MimeType={';'.join(GNOSIS_TYPES)};
Categories=System;FileTools;FileManager;
"""

# (pkg-config name or None, program name or None, pacman package, what it's
# for.) A missing build library fails the build; a missing session program
# only warns, since a machine being provisioned may install it later in the
# same pacman transaction.
BUILD_DEPS = [
    ("wayland-client", None, "wayland", "Wayland client protocol"),
    ("libinput", None, "libinput", "input devices in the TTY backend"),
    ("libseat", None, "seatd", "seat management in the TTY backend"),
    ("libdrm", None, "libdrm", "mode setting"),
    ("gbm", None, "mesa", "buffer allocation"),
    ("libudev", None, "systemd", "device enumeration"),
    ("libarchive", None, "libarchive", "archives in GNOSIS"),
]
SESSION_DEPS = [
    (None, "Xwayland", "xorg-xwayland", "X11 applications"),
]

if __name__ == "__main__":
    sys.exit("manifest.py is a module of ./install.py; run: ./install.py")
