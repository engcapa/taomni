"""Expected Save caption for the original isolated browser_site response.

This is an independent test expectation, not an OS search or the caption read
back from a candidate window. The existing exact title and owner checks stay in
file_dialog. No free-form caption, remote origin, guessed port or alternate
window can be supplied by a case. These registered cases request English UI.
"""
from __future__ import annotations

from pathlib import Path
from typing import Any

from .fixtures.browser_http import BrowserServers
from .fixtures.browser_route_origin import owned_windows_origin
from .steps import StepError


def original_caption(ctx: Any, args: dict) -> str:
    types = {"binary": "application/octet-stream", "html-utf8": "text/html; charset=utf-8"}
    media = args.get("offer_media")
    if not isinstance(media, str) or media not in types or set(args) - {"action", "path", "offer_media"}:
        raise StepError("save_download_path: expected the registered original fixture media, not a window title")
    fc = getattr(ctx, "fixture_context", None)
    servers = getattr(fc, "browser_site_servers", None)
    if (not isinstance(servers, BrowserServers) or getattr(fc, "cfg", {}).get("app", {}).get("mode") != "native"
            or getattr(ctx, "cfg", {}).get("app", {}).get("mode") != "native"
            or Path(fc.case_dir).resolve() != Path(ctx.case_dir).resolve()
            or Path(servers.directory).resolve() != Path(ctx.case_dir).resolve()
            or servers.stopping.is_set() or not servers.servers):
        raise StepError("save_download_path: original native browser-site fixture is unavailable")
    original = servers.servers[0]
    endpoint = original.server_address
    port = servers.origin_port
    host = servers.origin_host
    if (getattr(original, "owner", None) is not servers or getattr(original, "role", None) != "origin"
            or host not in ("127.0.0.1", "127.0.0.2") or type(port) is not int or not 1 <= port <= 65535
            or endpoint != (host, port)
            or (servers.origin != f"http://{host}:{port}" and not owned_windows_origin(fc, servers.origin))
            or getattr(fc, "values", {}).get("browser_site_origin") != servers.origin):
        raise StepError("save_download_path: the current original fixture origin could not be verified")
    return f"Save from {servers.origin} · {types[media]}"
