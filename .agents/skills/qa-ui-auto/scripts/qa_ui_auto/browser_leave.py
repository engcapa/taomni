"""Explicit consent for a controlled browser_site leave prompt."""
import platform
import re
import time

from .browser_probes import _read_manifest
from .steps import StepError

SELECTOR = '[data-testid="browser-leave-dialog"][open] [data-testid="browser-leave-confirm"]'
OBSERVE = """
const dialogs = document.querySelectorAll('[data-testid="browser-leave-dialog"][open]');
if (!dialogs.length) return null;
const d = dialogs[0], meta = d.querySelector('[data-testid="browser-leave-meta"]');
const buttons = d.querySelectorAll('[data-testid="browser-leave-confirm"]');
return {
  count: dialogs.length, intent: meta?.dataset.intent, generic: meta?.dataset.generic,
  other: [...document.querySelectorAll('dialog[open]')].some(e =>
    e !== d && !e.contains(d) && !(meta?.dataset.intent === 'switch' &&
      e.matches('[data-testid="browser-proxy-modal"]') && e.querySelector('[data-testid="browser-proxy-save"]'))),
  sources: [...d.querySelectorAll('[data-testid="browser-leave-source"]')].map(e => e.textContent.trim()),
  enabled: buttons.length === 1 && !buttons[0].disabled && buttons[0].getClientRects().length > 0
};
"""


def controlled_origin(ctx):
    manifest = _read_manifest(ctx)
    origin = manifest.get("origin", "")
    fixture = getattr(ctx, "fixture_context", None)
    alias = getattr(fixture, "browser_site_loopback_alias", "")
    servers = getattr(fixture, "browser_site_servers", None)
    if (manifest.get("mode") == "native" and platform.system() == "Darwin"
            and servers is not None
            and re.fullmatch(r"qa-[a-f0-9]{32}\.(?:test|local)", alias)
            and origin == servers.origin == f"http://{alias}:{servers.origin_port}"):
        return origin
    if (manifest.get("mode") == "native" and platform.system() == "Linux"
            and servers is not None and getattr(servers, "origin_host", "") == "127.0.0.2"
            and origin == servers.origin == f"http://127.0.0.2:{servers.origin_port}"):
        return origin
    if manifest.get("mode") != "native" or not re.fullmatch(r"http://127\.0\.0\.1:[0-9]+", origin):
        raise StepError("A native browser_site loopback origin is required")
    return origin


def validate(dialog, intent, origin):
    if (not isinstance(dialog, dict) or dialog.get("count") != 1
            or dialog.get("intent") != intent or dialog.get("generic") != "true"
            or dialog.get("other") is not False or dialog.get("enabled") is not True
            or not isinstance(dialog.get("sources"), list) or not dialog["sources"]
            or any(source != origin for source in dialog["sources"])):
        raise StepError("Unexpected browser leave dialog, sources or controls")


def confirm_leave(ctx, intent):
    if intent not in ("switch", "close"):
        raise StepError("Expected switch or close")
    if platform.system() == "Linux":
        return "Linux probes beforeunload directly"
    origin = controlled_origin(ctx)
    end = time.monotonic() + 10
    while time.monotonic() < end:
        dialog = ctx.session.execute(OBSERVE)
        if dialog:
            validate(dialog, intent, origin)
            ctx.session.click(SELECTOR)
            return f"Confirmed generic {intent} for {len(dialog['sources'])} controlled pages"
        time.sleep(0.1)
    raise StepError(f"Missing generic {intent} warning")


ROUTE_STATUS = """
const mode = document.querySelector('[data-testid="browser-proxy-mode"]');
return {
  warning: !!document.querySelector('[data-testid="browser-leave-dialog"][open]'),
  editing: !!document.querySelector('[data-testid="browser-proxy-modal"][open]'),
  ready: !!mode && !mode.disabled, mode: mode?.value, focused: document.hasFocus()
};
"""


def complete_route(ctx, expected):
    """WebKitGTK switches live. WKWebView and WebView2 rebuild after consent."""
    if expected not in ("custom", "app"):
        raise StepError("Expected a configured custom or app route")
    macos = platform.system() == "Darwin"
    rebuild = macos or platform.system() == "Windows"
    restored_focus = False
    if rebuild:
        confirm_leave(ctx, "switch")
    else:
        controlled_origin(ctx)
    end = time.monotonic() + 10
    while time.monotonic() < end:
        state = ctx.session.execute(ROUTE_STATUS)
        if state and state.get("warning") is True and not rebuild:
            raise StepError("Unexpected destructive warning during a live proxy update")
        if (state and state.get("warning") is False and state.get("editing") is False
                and state.get("ready") is True and state.get("mode") == expected):
            # Removing the page's WKWebView can leave the Settings WebView
            # without a first responder. Re-select only the current W3C window
            # before continuing with address entry and the next route change.
            if not macos or state.get("focused") is True:
                return f"Applied {expected} route and dismissed the proxy editor"
            if not restored_focus:
                window = ctx.session.endpoint("/window")
                handle = ctx.session.request("GET", window)
                ctx.session.request("POST", window, {"handle": handle})
                restored_focus = True
        time.sleep(0.1)
    raise StepError(f"Proxy settings did not settle on {expected}")
