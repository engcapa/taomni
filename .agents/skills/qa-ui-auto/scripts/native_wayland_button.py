"""Physical non-left clicks inside the job-owned GNOME desktop.

The compositor calls authorize_button using distro Python. Keep all driver
imports lazy so that the compositor never needs the runner virtualenv.
"""
from __future__ import annotations

from contextlib import suppress
import json
import time


def authorize_button(request, state, window, actors, position):
    """Recheck the same profile-owned window and hovered actor before down."""
    if (not request.get("data_home") or not request.get("title")
            or state.get("overview") or not window.get("focused") or not window.get("visible")
            or window["pid"] != request["pid"] or window["title"] != request["title"]
            or window["frame"] != request["frame"]):
        raise RuntimeError("Wayland target changed before input")
    hit = next((actor for actor in actors if actor.get("pid") is not None), None)
    if not hit or (hit["pid"], hit.get("title")) != (window["pid"], window["title"]):
        raise RuntimeError("Wayland target is covered by another native actor")
    if position != request["position"]:
        raise RuntimeError("Wayland pointer moved before input")


def screen_point(viewport, frame, point):
    result = {}
    for axis, size in (("x", "width"), ("y", "height")):
        if frame[size] <= 0 or not 0 <= point[axis] < viewport[size]:
            raise RuntimeError("invalid Wayland viewport or frame")
        offset = round(point[axis] * frame[size] / viewport[size])
        if not 0 <= offset < frame[size]:
            raise RuntimeError("Wayland point outside frame")
        result[axis] = frame[axis] + offset
    return result


def prepare_wayland_button(session, origin, data_home, button, prepare_target):
    from native_pointer_buttons import _native_window
    from native_webdriver_transport import WebDriverError
    from qa_ui_auto.wayland import command

    viewport = _native_window(session)
    owner = dict(application=str(session.application.resolve()), title=viewport["title"],
                 data_home=str(data_home))
    command("activate", **owner)
    for _ in range(3):
        point = prepare_target(session, origin, allow_alternate=button == 2)
        viewport = _native_window(session)
        if viewport["title"] != owner["title"]:
            raise WebDriverError("Wayland WebView changed during preparation")
        window = command("geometry", **owner)
        xy = screen_point(viewport, window["frame"], point)
        position = command("pointer", exact=True, **xy)
        if (position == [xy["x"], xy["y"]]
                and prepare_target(session, origin, allow_alternate=button == 2) == point
                and _native_window(session) == viewport):
            return dict(**owner, frame=window["frame"], pid=window["pid"], position=position)
    raise WebDriverError("Wayland pointer could not settle on the original target")


def click_wayland_button(session, target, button, selector):
    from native_webdriver_transport import WebDriverError
    from qa_ui_auto.wayland import command

    transport = "Wayland Mutter RemoteDesktop"
    observation = {"transport": transport, "button": button, "selector": selector,
                   "pid": target["pid"], "position": target["position"],
                   "session_id": session.session_id, "started_at_unix_ms": round(time.time() * 1000),
                   "status": "failed"}
    session.last_pointer_click = observation
    try:
        if command("owned_button", button={1: "middle", 2: "right"}[button], **target) is not True:
            raise WebDriverError("Missing Wayland button acknowledgement")
        observation["status"] = "completed"
        return f"pointer button {button} clicked {selector} via {transport}"
    finally:
        observation["finished_at_unix_ms"] = round(time.time() * 1000)
        if session.pointer_observations_path is not None:
            with suppress(OSError):
                with session.pointer_observations_path.open("a", encoding="utf-8") as stream:
                    stream.write(json.dumps(observation) + "\n")
