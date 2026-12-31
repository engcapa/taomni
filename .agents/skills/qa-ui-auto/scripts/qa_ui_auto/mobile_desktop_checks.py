"""Independent refusal and input checks for the isolated mobile desktop."""
from __future__ import annotations

import base64
from io import BytesIO
import json
from pathlib import Path
from urllib.parse import quote

from .deadline import budget_time as time
from . import mobile_wire

RETIRED = "tauri:mobile-remote-browser"
UNSUPPORTED = {"error": "desktop_browser_unsupported"}
MAIN = "tauri:main"
DRAFT = '[data-testid="mobile-settings-allowed-hosts"]'


def refuse(endpoint, token, url, receipt, *, enabled):
    """A timeout, a success with a warning or a response with data must fail."""
    mark = "retired-open-with-screen" if enabled else "retired-open-without-screen"
    receipt["last_started_operation"] = mark
    try:
        status, _, result = mobile_wire.http(endpoint, "/desktop/browser", token, {"url": url}, origin=endpoint)
    except TimeoutError:
        raise TimeoutError("Timed out checking the retired desktop browser") from None
    assert status == 410 and result == UNSUPPORTED, f"Expected the fixed retirement response (HTTP {status})"
    receipt["last_completed_operation"] = mark
    receipt["browser_unsupported"] = True
    receipt["storage_capability_absent"] = True
    receipt["enabled_status" if enabled else "disabled_status"] = status


def authentication_checks(endpoint, url, receipt):
    status, _, data = mobile_wire.http(endpoint, "/desktop/browser", None, {"url": url}, origin=endpoint)
    assert status == 401 and data == {"error": "unauthorized"}, f"Anonymous browser request returned HTTP {status}"
    receipt["anonymous_status"] = status


def window_checks(endpoint, token, receipt, *, enabled):
    status, _, data = mobile_wire.http(endpoint, "/desktop/windows", token, origin=endpoint)
    assert status == 200 and isinstance(data, dict), f"Window listing returned HTTP {status}"
    assert data.get("screen_capture_enabled") is enabled, "Desktop request changed screen consent"
    windows = data.get("windows")
    assert isinstance(windows, list) and windows, "No desktop windows"
    assert all(w.get("id") != RETIRED and w.get("kind") != "tauri_browser" for w in windows), "Old browser listed"
    main = [w for w in windows if w.get("id") == MAIN]
    assert len(main) == 1 and main[0].get("kind") == "tauri", "Original application window missing"
    receipt.update(window_count=len(windows), retired_window_absent=True)
    return main[0]


def check_retired_input(endpoint, token, receipt):
    path = f"/desktop/windows/{quote(RETIRED, safe='')}/input"
    status, _, result = mobile_wire.http(endpoint, path, token, {"text": "QA_RETIRED"}, origin=endpoint)
    assert status == 404 and result == {"error": "window_not_found"}, f"Retired input returned HTTP {status}"
    receipt["retired_input_status"] = status


def screen_image(endpoint, token):
    """Validate the complete PNG in memory. Never retain the desktop or its titles."""
    from PIL import Image
    status, _, data = mobile_wire.http(endpoint, "/desktop/screen", token, origin=endpoint)
    assert status == 200 and data.get("mime") == "image/png", f"Expected a PNG (HTTP {status})"
    assert data.get("displays") and data["width"] > 0 and data["height"] > 0, "Invalid screen metadata"
    raw = base64.b64decode(data["image_b64"], validate=True)
    with Image.open(BytesIO(raw), formats=["PNG"]) as image:
        image.load()
        assert image.size == (data["width"], data["height"]), "Decoded screen size mismatch"
    return data["captured_at"], len(data["displays"]), len(raw)


def no_navigation(lock, state, receipt, quiet_seconds=.45):
    """Observe the loopback peer after the response, including late navigation."""
    end = time.monotonic() + quiet_seconds
    while True:
        with lock:
            counts = {"target_document_gets": state["document_gets"], "target_loaded_posts": state["loaded"],
                      "target_event_posts": state["events"], "target_requests": state["requests"]}
        receipt.update(counts)
        assert not any(counts.values()), "The retired command contacted the controlled listener"
        if time.monotonic() >= end:
            return
        time.sleep(.05)


def verify_main(session, info):
    # Use the exact run's application, not a desktop title or the first result.
    import psutil
    pid = info.get("pid")
    assert type(pid) is int and pid > 0 and info["id"] == MAIN
    launch = Path(session.application).resolve(strict=True)
    assert Path(psutil.Process(pid).exe()).resolve(strict=True) == launch, "Window belongs to another application"
    owned = getattr(session, "owned_app_pid", None)
    if owned:
        assert pid == owned, "QA application identity changed"
    else:
        candidates = []
        for proc in psutil.process_iter(["name"]):
            if (proc.info["name"] or "").casefold() != launch.name.casefold():
                continue
            try:
                if Path(proc.exe()).resolve(strict=True) == launch:
                    candidates.append(proc.pid)
            except (psutil.Error, OSError):
                continue
        assert candidates == [pid], "Expected one running copy of the isolated application"


def watch_draft(session):
    # The empty, unsaved host-list textarea is an ordinary multi-line field
    # in the isolated profile. The probe never presses Save or changes policy.
    session.focus(DRAFT)
    observed = session.execute("""
        const target = document.querySelector(%s);
        if (!target || target.tagName !== "TEXTAREA" || target.disabled ||
            document.activeElement !== target || target.value !== "" || window.__qaMobileDraft) return false;
        const events = {input:0, enter:0, backspace:0};
        function track(e) {
          if (!e.isTrusted || e.target !== target) return;
          if (e.type === "input") events.input++;
          if (e.type === "keydown" && e.key === "Enter") events.enter++;
          if (e.type === "keydown" && e.key === "Backspace") events.backspace++;
        }
        target.addEventListener("keydown", track, true);
        target.addEventListener("input", track, true);
        window.__qaMobileDraft = {
          read: expected => target.isConnected && target.value === expected ? {...events} : null,
          dispose: () => {
            target.removeEventListener("keydown", track, true);
            target.removeEventListener("input", track, true);
            delete window.__qaMobileDraft;
          }
        };
        return true;
    """ % json.dumps(DRAFT))
    assert observed is True, "Expected a fresh, empty QA draft before desktop input"


def observed_input(session, expected, *, enters, backspaces, after=0):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        info = session.execute(f"return window.__qaMobileDraft?.read({json.dumps(expected)})")
        if (info and info.get("input", 0) > after and info.get("enter") == enters
                and info.get("backspace") == backspaces):
            return info["input"]
        time.sleep(.05)
    raise AssertionError("The original QA textarea did not receive the expected trusted edit and exact text")


def send(endpoint, token, payload):
    path = f"/desktop/windows/{quote(MAIN, safe='')}/input"
    status, _, result = mobile_wire.http(endpoint, path, token, payload, origin=endpoint)
    assert status == 200 and result.get("ok") is True and result.get("window_id") == MAIN, (
        f"Selected window did not accept the input (HTTP {status})")
