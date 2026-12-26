"""One balanced physical click on the original Settings switch or disclosure."""
import os
import platform
import time

from native_pointer import prepare_pointer_target
from native_pointer_buttons import click_x11_button, prepare_x11_button_target
from native_webdriver_transport import WebDriverError

SWITCH = '[data-testid="app-proxy-enabled"]'
DISCLOSURE = '[data-testid="browser-native-controls-toggle"]'
ELEMENT = "element-6066-11e4-a52e-4f735466cecf"

# Only the trusted Settings DOM. No text, input values, network or page content.
PROBE = """
const [el, selector, point, scroll] = arguments;
if (!el?.isConnected || document.querySelectorAll(selector).length !== 1
    || el !== document.querySelector(selector) || el.closest('[hidden],[inert]')
    || !el.closest('[data-testid="settings-panel"]')) return null;
let state;
if (el.matches('button[data-testid="app-proxy-enabled"][role="switch"]')
    && el.closest('[data-search-id="app-proxy"]')) {
  const checked = el.getAttribute('aria-checked');
  if (!['true','false'].includes(checked)) return null;
  state = checked === 'true';
} else if (el.matches('summary[data-testid="browser-native-controls-toggle"]')
    && el.parentElement?.matches('details[data-testid="browser-native-interactions"]')
    && el.closest('[data-testid="browser-security-report"]')) {
  state = el.parentElement.open;
} else return null;
if (scroll) el.scrollIntoView({block:'center', inline:'nearest', behavior:'instant'});
const hit = point ? document.elementFromPoint(point.x, point.y) : null;
return {state, enabled: !el.matches(':disabled,[aria-disabled="true"]'),
  pointed: !!(hit && el.contains(hit) && el.matches(':hover') && document.visibilityState === 'visible')};
"""


def handles(session, selector):
    if selector not in (SWITCH, DISCLOSURE) or platform.system() != "Linux" or getattr(session, "uses_bridge", True):
        return False
    backend = os.environ.get("GDK_BACKEND", "").split(",")[0]
    return bool(os.environ.get("DISPLAY")) and (backend == "x11" or (not backend and os.environ.get("XDG_SESSION_TYPE") != "wayland"))


def click(session, selector):
    element = session.find(selector, interactive=True)
    origin = {ELEMENT: element}
    get_window = lambda: session.request("GET", session.endpoint("/window"))
    window = get_window()
    if not isinstance(window, str) or not window:
        raise WebDriverError("Settings control lacks its original window")

    def observe(point=None, scroll=False):
        if get_window() != window:
            raise WebDriverError("Settings control changed window; input stopped")
        v = session.request("POST", session.endpoint("/execute/sync"), {
            "script": PROBE, "args": [origin, selector, point, scroll],
        })
        if not isinstance(v, dict) or set(v) != {"state", "enabled", "pointed"} or any(type(x) is not bool for x in v.values()):
            raise WebDriverError("Settings control changed owner or is ambiguous")
        return v

    original = observe(scroll=True)
    if not original["enabled"]:
        raise WebDriverError("Settings control is disabled")
    target = prepare_x11_button_target(session, origin, data_home=session._window_focus.data_home,
        allow_alternate=False, prepare_target=prepare_pointer_target, client_coordinates=True)

    def confirm():
        v = observe(target.point)
        if not v["enabled"] or not v["pointed"] or v["state"] != original["state"]:
            raise WebDriverError("Original Settings control does not own the pointer or changed before input")

    click_x11_button(session, target, 0, selector=selector, before_press=confirm)
    # No second click, synthetic activation or retry on uncertain delivery.
    end = time.monotonic() + 3
    while True:
        if observe()["state"] != original["state"]:
            return f"clicked {selector} and observed the original control change"
        if time.monotonic() >= end:
            raise WebDriverError("Original Settings control did not change after its one physical click")
        if getattr(session, "deadline", None):
            session.deadline.remaining()
        time.sleep(.05)
