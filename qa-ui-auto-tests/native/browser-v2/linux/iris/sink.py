"""Native GTK frame sink in a different PID, mount, IPC and network namespace."""
import hashlib
import json
import os
import sys

import cairo
import gi
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GLib, Gtk


def run():
    system = sys.argv[1]
    expected = "GdkWaylandDisplay" if system == "wayland" else "GdkX11Display"
    display = Gdk.Display.get_default()
    if not display or display.__gtype__.name != expected or os.path.exists("/dev/dri"):
        raise ValueError("wrong native seat or GPU exposed to sink")
    if ("DISPLAY" in os.environ) == ("WAYLAND_DISPLAY" in os.environ):
        raise ValueError("ambiguous display channel")
    pixels = bytearray(sys.stdin.buffer.read(1_600_000))
    if not pixels:
        # Fail-closed rejection before constructing a GTK window.
        print("withheld", flush=True)
        return
    if len(pixels) != 1_600_000 or pixels.count(255) != len(pixels):
        raise ValueError("unexpected frame")
    surface = cairo.ImageSurface.create_for_data(pixels, cairo.FORMAT_ARGB32, 800, 500, 3200)
    window = Gtk.Window()
    window.set_decorated(False)
    window.set_default_size(800, 500)
    window.set_resizable(False)
    drawn = False
    acknowledged = False

    def paint(widget, context):
        nonlocal drawn
        if (widget.get_allocated_width(), widget.get_allocated_height()) == (800, 500):
            context.set_source_surface(surface, 0, 0)
            context.paint()
            drawn = True
        return True

    def frame(clock):
        nonlocal acknowledged
        if drawn and not acknowledged and window.get_mapped() and window.get_window().is_viewable():
            display.sync()
            print(json.dumps(dict(backend=system, display=expected, width=800, height=500,
                                  sha256=hashlib.sha256(pixels).hexdigest(),
                                  mapped=True, afterPaint=clock.get_frame_counter())), flush=True)
            acknowledged = True

    def finish(_source, _condition):
        window.destroy()
        display.sync()
        Gtk.main_quit()
        return False

    window.connect("draw", paint)
    window.realize()
    window.get_frame_clock().connect("after-paint", frame)
    GLib.io_add_watch(sys.stdin.fileno(), GLib.IO_HUP, finish)
    GLib.timeout_add_seconds(40, Gtk.main_quit)
    window.show_all()
    Gtk.main()
    if not acknowledged or window.get_mapped() or window.get_realized():
        raise ValueError("unconfirmed display shutdown")
    print("closed", flush=True)


if __name__ == "__main__":
    run()
