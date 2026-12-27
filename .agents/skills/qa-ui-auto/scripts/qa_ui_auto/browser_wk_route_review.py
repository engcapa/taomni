"""Verify the two authored 006 route rebuilds. No generic prompt approval."""
from __future__ import annotations

import json
import re
import time
from pathlib import Path

from .browser_probes import _read_manifest
from .fixtures.browser_http import BrowserServers
from .steps import StepError

READ_REVIEW = Path(__file__).with_name("wk_route_observe.js").read_text(encoding="utf-8")
_REQUIRED = ("isolated", "originalSource", "visibleDestination", "ownerMatches", "enabled", "oneView")


def _observed_fixture(ctx, requested):
    fc = getattr(ctx, "fixture_context", None)
    servers = getattr(fc, "browser_site_servers", None)
    directory = Path(ctx.case_dir).resolve()
    if (requested not in ("app", "custom") or getattr(fc, "case_id", None) != "TC-BROWSER-006"
            or directory.name != "TC-BROWSER-006" or not isinstance(servers, BrowserServers)
            or getattr(ctx, "cfg", {}).get("app", {}).get("mode") != "native"
            or getattr(fc, "cfg", {}).get("app", {}).get("mode") != "native"
            or Path(fc.case_dir).resolve() != directory or Path(servers.directory).resolve() != directory
            or servers.stopping.is_set()):
        raise StepError("Original native route fixture is unavailable")
    # Independently prove the current fixture still owns its two loopback
    # listeners; never dial the endpoint, change name resolution or inspect auth.
    for role, port in (("origin", servers.origin_port), ("app", servers.proxy_ports.get("app"))):
        original = [s for s in servers.servers if getattr(s, "role", None) == role and getattr(s, "owner", None) is servers]
        endpoint = ("127.0.0.1", port)
        try:
            live = len(original) == 1 and original[0].server_address == endpoint and original[0].socket.getsockname() == endpoint
        except (OSError, ValueError):
            live = False
        if not live or type(port) is not int or not 1 <= port <= 65535:
            raise StepError("Original route listener cannot be verified")
    manifest = _read_manifest(ctx)
    origin = manifest.get("origin")
    alias = getattr(fc, "browser_site_loopback_alias", None)
    allowed = {f"http://127.0.0.1:{servers.origin_port}"}
    if isinstance(alias, str) and re.fullmatch(r"qa-[a-f0-9]{32}\.(?:test|local)", alias):
        allowed.add(f"http://{alias}:{servers.origin_port}")
    closed = manifest.get("closedPort")
    if (manifest.get("mode") != "native" or origin not in allowed or servers.origin != origin
            or fc.values.get("browser_site_origin") != origin
            or fc.values.get("browser_site_proxy_app_port") != str(servers.proxy_ports["app"])
            or type(closed) is not int or not 1 <= closed <= 65535
            or closed in (servers.origin_port, *servers.proxy_ports.values())
            or fc.values.get("browser_site_closed_port") != str(closed)):
        raise StepError("Original route fixture identity, origin or ports do not match")
    return READ_REVIEW.replace("__ROUTE_MODE__", json.dumps(requested)).replace(
        "__ROUTE_ORIGIN__", json.dumps(origin)).replace("__ROUTE_CLOSED_PORT__", str(closed))


def complete_wk_route(ctx, requested, status_script):
    script = _observed_fixture(ctx, requested)
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        row = ctx.session.execute(script)
        if not isinstance(row, dict) or row.get("state") not in ("waiting", "shown"):
            raise StepError("Required WebKit route review is missing or ambiguous")
        if row["state"] == "shown":
            break
        time.sleep(0.1)
    else:
        raise StepError("Original WebKit route review was not presented")
    restored_focus = False
    presentation = row.get("presentation")
    if (not isinstance(presentation, str) or not re.fullmatch(r"[1-9][0-9]{0,15}", presentation)
            or int(presentation) > (1 << 53) - 1 or not all(row.get(k) is True for k in _REQUIRED)):
        raise StepError("Refused an unqualified or replaced WebKit route review")
    # The normal app button belongs to this one presentation. A successor,
    # even with the same owner/source/mode, never reuses this UI-only number.
    ctx.session.click('[data-testid="browser-leave-dialog"][open] '
                      '[data-testid="browser-leave-confirm"][data-presentation="' + presentation + '"]')
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        state = ctx.session.execute(status_script) or {}
        if state.get("warning") is True:
            later = ctx.session.execute(script) or {}
            if later.get("presentation") != presentation:
                raise StepError("A different route review replaced the original; not confirmed")
        elif (state.get("warning") is False and state.get("editing") is False
                and state.get("ready") is True and state.get("mode") == requested):
            # Only a UI transition. The original downstream request and
            # independent proxy/origin assertions remain mandatory.
            if state.get("focused") is not False:
                return f"Reviewed one original WebKit view and settled on {requested}"
            if not restored_focus:
                window = ctx.session.endpoint("/window")
                handle = ctx.session.request("GET", window)
                ctx.session.request("POST", window, {"handle": handle})
                restored_focus = True
        time.sleep(0.1)
    raise StepError("Original WebKit route review did not settle")
