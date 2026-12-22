"""Require a public, disposable test pair only on this case's owned custom proxy."""
from __future__ import annotations

# These are intentionally public QA input examples, not OS/vault credentials.
ACCOUNT = "browser-qa-only"
PASSWORD = "relay-fixture-only"


def setup(ctx):
    servers = getattr(ctx, "browser_site_servers", None)
    if servers is None:
        raise RuntimeError("browser_proxy_auth needs browser_site first")
    servers.custom_proxy_auth_required = True


def teardown(ctx):
    servers = getattr(ctx, "browser_site_servers", None)
    if servers is not None:
        servers.custom_proxy_auth_required = False
