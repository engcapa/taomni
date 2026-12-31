"""Select the mounted Tauri main window before any Windows QA actions.

The screenshot overlay is prewarmed and can be the WebView EdgeDriver
attaches to first. Its React root, like an independent viewer, is not the
desktop shell. Only consider handles from this same WebDriver session.
"""
import json
import time
import urllib.error

from native_webdriver_transport import WebDriverError

PROBE = """
const label = window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label;
if (!label) return "unidentified";
if (label !== "main") return "auxiliary";
return document.readyState === "complete" && !!document.querySelector("#root > *");
"""
TRANSIENT = (WebDriverError, urllib.error.URLError, OSError, json.JSONDecodeError)


def _select_main(session, end):
    handles = session.request("GET", session.endpoint("/window/handles"))
    if not isinstance(handles, list):
        return "unidentified"
    for handle in handles:
        if session.deadline:
            session.deadline.remaining()
        if time.monotonic() >= end:
            break
        if not isinstance(handle, str) or not handle:
            continue
        try:
            session.request("POST", session.endpoint("/window"), {"handle": handle})
            state = session.execute(PROBE)
        except TRANSIENT:
            # WebViews can be destroyed between enumeration and selection.
            continue
        if isinstance(state, bool):
            return state
    return "auxiliary"


def wait_for_windows_main(session, timeout):
    end = time.monotonic() + timeout
    last_error = "no identified main WebView"
    navigated = False
    while time.monotonic() < end:
        if session.deadline:
            session.deadline.remaining()
        try:
            try:
                state = session.execute(PROBE)
            except TRANSIENT:
                state = "unidentified"
            if not isinstance(state, bool):
                state = _select_main(session, end)
            if state is True:
                return
            if state is False:
                last_error = "main document root is not mounted"
                current_url = None if navigated else session.request("GET", session.endpoint("/url"))
                if not navigated and isinstance(current_url, str) and current_url.strip().lower() == "about:blank":
                    # A verified blank main context may need the app URL.
                    # Never navigate another window or replay an uncertain POST.
                    navigated = True
                    session.request("POST", session.endpoint("/url"), {"url": "http://tauri.localhost/"})
            else:
                last_error = "no identified main WebView"
        except TRANSIENT as exc:
            last_error = str(exc)
        delay = min(.1, end - time.monotonic())
        if session.deadline:
            delay = min(delay, session.deadline.remaining())
        if delay > 0:
            time.sleep(delay)
    raise WebDriverError(f"native app document did not become ready within {timeout:.1f}s: {last_error}")
