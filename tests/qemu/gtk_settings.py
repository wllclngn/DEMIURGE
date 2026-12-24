#!/usr/bin/env python3
"""The desktop's settings as GTK 3 reads them, one `name=value` a line, for
tests/qemu/demiurge_suite.py. Under GDK_BACKEND=x11 they are XSETTINGS',
read by GTK's own client as every X11 application of GTK's reads them, the
byte order the manager names honored. `resolution` is the font DPI GTK
draws text at, -1.0 where the settings name none and GTK takes its own.

    gtk_settings.py
"""

import sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk  # noqa: E402

NAMES = ("gtk-font-name", "gtk-cursor-theme-name", "gtk-cursor-theme-size", "gtk-theme-name", "gtk-icon-theme-name",
         "gtk-xft-dpi")


def main() -> int:
    if len(sys.argv) != 1:
        print(__doc__, file=sys.stderr)
        return 2
    screen, settings = Gdk.Screen.get_default(), Gtk.Settings.get_default()
    if screen is None or settings is None:
        print("GTK opened no display", file=sys.stderr)
        return 1
    for name in NAMES:
        print(f"{name}={settings.get_property(name)}")
    print(f"resolution={screen.get_resolution()}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
