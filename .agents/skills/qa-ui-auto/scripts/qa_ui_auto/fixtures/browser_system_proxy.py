"""Companion fixture: expose system/environment proxies pointing at the browser_site 'system' listener.

Older native drivers read HTTP(S)_PROXY from the app environment.  This fixture
sets those variables to the controlled ``system`` proxy listener (C) and bumps
PATH so the owned native driver restarts and passes the environment to the QA
app.  Direct mode and the browser's custom/app routes must bypass C; the
browser_site origin log proves the actual route.
"""
from __future__ import annotations

import os
import platform
from pathlib import Path
from typing import Any

from . import browser_site

ENV_KEYS = ("http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY", "all_proxy", "ALL_PROXY")
NO_PROXY_KEYS = ("NO_PROXY", "no_proxy")


def setup(ctx: Any) -> None:
    native = ctx.cfg["app"]["mode"] == "native"
    if not native:
        return
    if "browser_site" not in getattr(ctx, "case", {}).get("fixtures", []) and not hasattr(ctx, "browser_site_servers"):
        raise RuntimeError("browser_system_proxy requires the browser_site fixture (list it first)")
    servers = getattr(ctx, "browser_site_servers", None)
    if servers is None:
        raise RuntimeError("browser_system_proxy: browser_site has not started")
    proxy_url = servers.proxy_origins["system"]
    managed_keys = ENV_KEYS + (NO_PROXY_KEYS if platform.system() == "Linux" else ())
    previous_env = {key: os.environ.get(key) for key in managed_keys}
    ctx.browser_system_proxy_previous_env = previous_env
    for key in ENV_KEYS:
        os.environ[key] = proxy_url
    if platform.system() == "Linux":
        # Exempt only WebKitWebDriver's loopback inspector socket (127.0.0.1);
        # browser_site binds the origin on 127.0.0.2 so env-proxy fallback is
        # still caught by the system proxy listener.
        for key in NO_PROXY_KEYS:
            os.environ[key] = "127.0.0.1"
    # PATH changes make the owned native driver restart so the QA app inherits
    # these variables.  Use a harmless existing directory inside the case.
    bump = Path(ctx.case_dir) / "browser-system-proxy-path"
    bump.mkdir(parents=True, exist_ok=True)
    previous_path = os.environ.get("PATH", "")
    ctx.browser_system_proxy_previous_path = previous_path
    os.environ["PATH"] = str(bump) + os.pathsep + previous_path
    ctx.values["browser_site_system_proxy_url"] = proxy_url


def teardown(ctx: Any) -> None:
    previous_env = getattr(ctx, "browser_system_proxy_previous_env", None)
    if previous_env:
        for key, value in previous_env.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
    if hasattr(ctx, "browser_system_proxy_previous_path"):
        os.environ["PATH"] = ctx.browser_system_proxy_previous_path
