#!/usr/bin/env python3
"""A GTK 3 window with no header bar, 400 by 300 of one color, for
tests/qemu/demiurge_suite.py. Who draws its title bar is GTK's own answer
to what the compositor says over KDE's server-decoration: A bar of GTK's
is none of the color.

    gtk_window.py RRGGBB
"""

import sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk  # noqa: E402


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    css = Gtk.CssProvider()
    css.load_from_data(f"window.background {{ background: #{sys.argv[1]}; }}".encode())
    Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_USER)
    window = Gtk.Window(title="gtk")
    window.set_default_size(400, 300)
    window.connect("destroy", Gtk.main_quit)
    window.show_all()
    Gtk.main()
    return 0


if __name__ == "__main__":
    sys.exit(main())
