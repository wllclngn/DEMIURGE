"""What DEMIURGE installs, a module of ./install.py and the PKGBUILD, never
run on its own: Its binaries, its session entry and what pacman must have
put on the disk for it."""

import sys
from pathlib import Path

# The compositor, also its /usr/local/bin link.
WM = "demiurge"
# Each binary installed into its directory, by the name cargo builds it under.
BINARIES = ["demiurge", "gordian_knot", "abraxas", "cherrypie", "medusa", "gnosis"]
# The packages built for it.
PACKAGES = ["demiurge", "gordian_knot", "abraxas", "cherrypie", "medusa", "gnosis"]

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

# GNOSIS's entry, through which xdg-open finds a folder's opener.
GNOSIS_DESKTOP = Path("/usr/share/applications/gnosis.desktop")
GNOSIS_DESKTOP_CONTENT = """\
[Desktop Entry]
Name=GNOSIS
Comment=DEMIURGE's file manager
Exec=/usr/local/lib/demiurge/bin/gnosis %f
TryExec=/usr/local/lib/demiurge/bin/gnosis
Type=Application
MimeType=inode/directory;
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
]
SESSION_DEPS = [
    (None, "Xwayland", "xorg-xwayland", "X11 applications"),
]

if __name__ == "__main__":
    sys.exit("manifest.py is a module of ./install.py; run: ./install.py")
