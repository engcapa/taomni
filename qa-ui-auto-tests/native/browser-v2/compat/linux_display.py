"""Start a private Wayland compositor below the already verified Xvfb.

Only XTest events in the outer QA server can reach this seat. The nested
session never imports an existing user display, graphical shell or account.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import secrets
import subprocess


def require(value, reason):
    if not value:
        raise RuntimeError(reason)


def compositor_socket(runtime, pid):
    return runtime / f"sway-ipc.{os.getuid()}.{pid}.sock"


def compositor(stack, output, owned, query, await_ready):
    runtime = Path(os.environ["XDG_RUNTIME_DIR"])
    require(not any(runtime.glob("wayland-*")) and not any(runtime.glob("sway-ipc.*")),
            "Existing graphical session in temporary directory")
    config = runtime / "comparison.sway"
    config.write_text("xwayland disable\nfocus_follows_mouse no\nmouse_warping none\n"
                      "default_border none\ndefault_floating_border none\n"
                      "output * mode --custom 1800x960\noutput * scale 1\n"
                      "for_window [app_id=\".*\"] floating enable\n", encoding="utf-8")
    env = dict(os.environ, WLR_BACKENDS="x11", WLR_X11_OUTPUTS="1", WLR_RENDERER="pixman",
               WLR_LIBINPUT_NO_DEVICES="1", WLR_RENDERER_ALLOW_SOFTWARE="1",
               XDG_CURRENT_DESKTOP="sway", XDG_SESSION_TYPE="wayland")
    process = owned(stack, output, "sway", "-c", str(config), env=env)
    ipc = compositor_socket(runtime, process.pid)
    def ready():
        sockets = [path for path in runtime.glob("wayland-*") if path.is_socket()]
        return ipc.is_socket() and len(sockets) == 1
    await_ready(process, ready)
    sock, = [path for path in runtime.glob("wayland-*") if path.is_socket()]
    require(ipc.stat().st_uid == sock.stat().st_uid == os.getuid(), "Different desktop owner")
    os.environ.update(SWAYSOCK=str(ipc), WAYLAND_DISPLAY=sock.name, XDG_SESSION_TYPE="wayland",
                      XDG_CURRENT_DESKTOP="sway", TAOMNI_QA_BROWSER_COMPOSITOR=str(process.pid))
    def visible():
        screens = json.loads(query("swaymsg", "-r", "-t", "get_outputs"))
        return (len(screens) == 1 and screens[0]["name"] == "X11-1" and screens[0]["active"]
                and screens[0]["rect"] == {"x": 0, "y": 0, "width": 1800, "height": 960}
                and screens[0]["scale"] == 1)
    await_ready(process, visible)
    return process


def rootful(stack, output, owned, query, await_ready):
    # A separate rootful server provides XTest, X-Resource PIDs and an
    # independently authenticated X display. No access-control override.
    runtime = Path(os.environ["XDG_RUNTIME_DIR"])
    display = ":" + str(1500 + secrets.randbelow(2500))
    require(not Path("/tmp/.X" + display[1:] + "-lock").exists()
            and not Path("/tmp/.X11-unix/X" + display[1:]).exists(), "X display ID already taken")
    auth = runtime / "Xauthority"
    auth.touch(mode=0o600, exist_ok=False)
    subprocess.run(["xauth", "-f", str(auth)], input=f"add {display} . {secrets.token_hex(16)}\n",
                   text=True, timeout=5, stdout=subprocess.DEVNULL, check=True)
    os.environ.update(DISPLAY=display, XAUTHORITY=str(auth), GDK_BACKEND="x11")
    proc = owned(stack, output, "Xwayland", display, "-auth", str(auth), "-geometry", "1800x960",
                 "-nolisten", "tcp", "-noreset")
    await_ready(proc, lambda: "XTEST" in query("xdpyinfo"))
    os.environ["TAOMNI_QA_BROWSER_XSERVER"] = str(proc.pid)
    return proc


def enter(kind, stack, output, owned, query, await_ready):
    require(kind in {"wayland", "xwayland"} and os.getenv("TAOMNI_QA_BROWSER_LAB"),
            "A nested comparison requires the private network")
    seat = compositor(stack, output, owned, query, await_ready)
    monitors = [seat]
    if kind == "xwayland":
        monitors.append(rootful(stack, output, owned, query, await_ready))
        wm = owned(stack, output, "openbox", "--sm-disable", logname="openbox-xwayland")
        await_ready(wm, lambda: "window id" in query("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        monitors.append(wm)
        query("xset", "s", "off")
    else:
        # The application and CEF cannot use the outer X server by mistake.
        os.environ.update(GDK_BACKEND="wayland",
                          TAOMNI_QA_BROWSER_INPUT_DISPLAY=os.environ.pop("DISPLAY"))
    subprocess.run(["dbus-update-activation-environment", "WAYLAND_DISPLAY", "XDG_SESSION_TYPE",
                    "GDK_BACKEND", "XDG_CURRENT_DESKTOP", "DISPLAY=" + os.environ.get("DISPLAY", ""),
                    "XAUTHORITY=" + os.environ.get("XAUTHORITY", "")], timeout=5, check=True)
    return monitors
