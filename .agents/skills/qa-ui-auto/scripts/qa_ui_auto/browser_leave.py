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
    from .fixtures.browser_route_origin import owned_windows_origin
    if manifest.get("mode") == "native" and owned_windows_origin(fixture, origin):
        return origin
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
    """GTK can apply a complete live route. Existing WK views require exact
    review and reinstallation for a changed route; WebView2 rebuilds its
    environment. Never accept a warning in the live-only GTK path.
    """
    if expected not in ("custom", "app"):
        raise StepError("Expected a configured custom or app route")
    if platform.system() == "Darwin":
        # An installed WK view retains its original route proof. Both authored
        # 006 transitions replace that route while one original page exists.
        from .browser_wk_route_review import complete_wk_route
        return complete_wk_route(ctx, expected, ROUTE_STATUS)
    if platform.system() == "Windows":
        confirm_leave(ctx, "switch")
    else:
        controlled_origin(ctx)
    end = time.monotonic() + 10
    while time.monotonic() < end:
        state = ctx.session.execute(ROUTE_STATUS)
        if state and state.get("warning") is True and platform.system() != "Windows":
            raise StepError("Unexpected destructive warning during a live proxy update")
        if (state and state.get("warning") is False and state.get("editing") is False
                and state.get("ready") is True and state.get("mode") == expected):
            return f"Applied {expected} route and dismissed the proxy editor"
        time.sleep(0.1)
    raise StepError(f"Proxy settings did not settle on {expected}")
