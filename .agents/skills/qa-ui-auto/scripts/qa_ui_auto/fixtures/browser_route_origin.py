"""An isolated macOS runner can route a test hostname back to its own fixture."""
from __future__ import annotations

import os
import platform
import re
import socket
import subprocess
from pathlib import Path
from uuid import uuid4


# These cases exercise proxy routing, not numeric loopback admission. WK
# rejects plain HTTP numeric loopback before a proxy can authenticate.
_NAMED_PROXY_CASES = {"TC-BROWSER-006", "TC-BROWSER-046", "TC-BROWSER-075", "TC-BROWSER-076"}


def configure_origin(ctx, servers):
    # Distinguish a named origin from the numeric proxy endpoint.
    # Exercise DNS-name routing without exposing a listener on the LAN or
    # sending requests to an external DNS service. Never change local hosts.
    if (ctx.case_id not in _NAMED_PROXY_CASES or platform.system() != "Darwin"
            or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted"
            or os.getenv("GITHUB_ACTIONS") != "true"):
        return
    name = "qa-" + uuid4().hex + ".test"
    entry = "127.0.0.1 " + name + " # taomni-browser-route"
    subprocess.run(["sudo", "-n", "tee", "-a", "/etc/hosts"], input="\n" + entry + "\n",
                   text=True, stdout=subprocess.DEVNULL, check=True, timeout=10)
    ctx.browser_site_loopback_alias = name
    addresses = {row[4][0] for row in socket.getaddrinfo(name, None)}
    if addresses != {"127.0.0.1"}:
        raise RuntimeError("browser_site: hosted origin name did not resolve solely to loopback")
    servers.origin = f"http://{name}:{servers.origin_port}"


def restore_origin(ctx):
    name = getattr(ctx, "browser_site_loopback_alias", None)
    if name is None:
        return
    if not re.fullmatch(r"qa-[a-f0-9]{32}\.test", name):
        raise ValueError("Unexpected fixture alias")
    entry = "127.0.0.1 " + name + " # taomni-browser-route"
    if entry in Path("/etc/hosts").read_text().splitlines():
        pattern = entry.replace(".", "[.]")
        subprocess.run(["sudo", "-n", "sed", "-i", "", "/^" + pattern + "$/d", "/etc/hosts"],
                       check=True, timeout=10)
    del ctx.browser_site_loopback_alias
