"""Opt in a private native QA process to closed, passive WebKit fixture-link facts."""
from __future__ import annotations

import os
from urllib.parse import urlsplit

ENV = "TAOMNI_QA_JAMMY_FIXTURE_LINK"
FAMILIES = {
    "TC-BROWSER-007": "home-file",
    "TC-BROWSER-013": "changed-file",
    "TC-BROWSER-018": "same-page",
    "TC-BROWSER-036": "home-file",
    "TC-BROWSER-037": "home-file",
    "TC-BROWSER-052": "slow-file",
}


def arm(ctx, origin, *, native, system, env=None, private=None):
    env = os.environ if env is None else env
    if not native or system != "Linux" or ctx.case_id not in FAMILIES or ENV in env:
        return
    if private is None:
        from ci_jammy_accessibility import private_wrapper

        private = private_wrapper
    if not private(env):
        return
    try:
        u = urlsplit(origin)
        port = u.port
        if (
            u.scheme != "http" or u.hostname != "127.0.0.1" or port is None
            or not 1024 <= port <= 65535 or origin != f"http://127.0.0.1:{port}"
        ):
            return
    except (TypeError, ValueError):
        return
    marker = FAMILIES[ctx.case_id] + ":" + str(port)
    env[ENV] = marker
    ctx.browser_site_link_observer_marker = marker


def disarm(ctx, env=None):
    env = os.environ if env is None else env
    marker = getattr(ctx, "browser_site_link_observer_marker", None)
    if marker is None:
        return
    # A second cleanup must not remove an equal marker installed later.
    ctx.browser_site_link_observer_marker = None
    if env.get(ENV) == marker:
        env.pop(ENV)
