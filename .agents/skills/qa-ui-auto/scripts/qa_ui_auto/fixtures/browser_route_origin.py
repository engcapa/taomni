"""Route an ordinary test hostname to the isolated fixture, never to the LAN."""
from __future__ import annotations

import os
import platform
import re
import socket
import subprocess
import time
from pathlib import Path
from uuid import uuid4


# These cases exercise proxy routing, not numeric loopback admission. WK
# rejects plain HTTP numeric loopback before a proxy can authenticate.
_NAMED_PROXY_CASES = {"TC-BROWSER-006", "TC-BROWSER-046", "TC-BROWSER-075", "TC-BROWSER-076"}


# These workflows require an ordinary web origin (history, subresources,
# proxy routing, downloads, popups). Keep development-site, TLS and native
# permission tests on their explicitly authored numeric loopback origins.
_WINDOWS_WEB_CASES = {
    "TC-BROWSER-" + number for number in (
        "002", "003", "005", "006", "007", "020", "021", "022", "036",
        "037", "052", "056", "062", "073", "074",
    )
} | {"TC-BV2-UPGRADE-002"}
PORT_KEY = "TAOMNI_QA_BROWSER_SITE_PORT"


def map_windows_fixture(ctx, server):
    host, port = server.socket.getsockname()
    if host != "127.0.0.1" or not 1024 <= port <= 65535:
        raise RuntimeError("Expected the owned loopback listener")
    ctx.previous_browser_site_port = os.environ.get(PORT_KEY)
    os.environ[PORT_KEY] = str(port)
    return f"http://browser.taomni.test:{port}"


def owned_windows_origin(ctx, origin):
    from .browser_http import BrowserServers
    servers = getattr(ctx, "browser_site_servers", None)
    if (platform.system() != "Windows" or getattr(ctx, "case_id", None) not in _WINDOWS_WEB_CASES
            or not isinstance(servers, BrowserServers) or not servers.servers or servers.stopping.is_set()
            or not hasattr(ctx, "previous_browser_site_port")):
        return False
    listener = servers.servers[0]
    port = servers.origin_port
    return (listener.owner is servers and listener.role == "origin"
            and listener.socket.getsockname() == ("127.0.0.1", port)
            and os.environ.get(PORT_KEY) == str(port)
            and origin == servers.origin == f"http://browser.taomni.test:{port}"
            and Path(ctx.case_dir).resolve() == servers.directory.resolve())


def _local_alias(ctx, port):
    # WKWebView bypasses proxies for localhost and numeric loopback addresses.
    # A .localhost subdomain need not resolve on macOS. Register a unique record
    # with mDNSResponder on its local-only interface for this fixture's lifetime.
    label = "qa-" + uuid4().hex
    name = label + ".local"
    process = subprocess.Popen(
        ["/usr/bin/dns-sd", "-lo", "-P", label, "_http._tcp", "local", str(port),
         name + ".", "127.0.0.1"],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    ctx.browser_site_dns = process
    for _ in range(30):
        if process.poll() is not None:
            raise RuntimeError(f"browser_site: dns-sd exited with {process.returncode}")
        try:
            addresses = {row[4][0] for row in socket.getaddrinfo(name, None)}
        except socket.gaierror:
            addresses = set()
        if addresses:
            if addresses != {"127.0.0.1"}:
                raise RuntimeError("browser_site: local origin name is not loopback-only")
            return name
        time.sleep(0.1)
    raise RuntimeError("browser_site: local macOS loopback name did not resolve")


def configure_origin(ctx, servers):
    if platform.system() == "Windows" and ctx.case_id in _WINDOWS_WEB_CASES:
        servers.origin = map_windows_fixture(ctx, servers.servers[0])
        return
    if platform.system() != "Darwin" or ctx.case_id not in _NAMED_PROXY_CASES:
        return
    if (os.getenv("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.getenv("GITHUB_ACTIONS") == "true"):
        name = "qa-" + uuid4().hex + ".test"
        entry = "127.0.0.1 " + name + " # taomni-browser-route"
        subprocess.run(["sudo", "-n", "tee", "-a", "/etc/hosts"], input="\n" + entry + "\n",
                       text=True, stdout=subprocess.DEVNULL, check=True, timeout=10)
        ctx.browser_site_loopback_alias = name
        addresses = {row[4][0] for row in socket.getaddrinfo(name, None)}
        if addresses != {"127.0.0.1"}:
            raise RuntimeError("browser_site: hosted origin name did not resolve solely to loopback")
    elif ctx.case_id == "TC-BROWSER-006" and os.getenv("GITHUB_ACTIONS") != "true":
        name = _local_alias(ctx, servers.origin_port)
        # On macOS 14 HTTP CONNECT does not tunnel this plain HTTP origin.
        servers.route_proxy_kind = "socks5"
        ctx.browser_site_loopback_alias = name
    else:
        return
    servers.origin = f"http://{name}:{servers.origin_port}"


def restore_origin(ctx):
    if hasattr(ctx, "previous_browser_site_port"):
        previous = ctx.previous_browser_site_port
        del ctx.previous_browser_site_port
        if previous is None:
            os.environ.pop(PORT_KEY, None)
        else:
            os.environ[PORT_KEY] = previous
    process = getattr(ctx, "browser_site_dns", None)
    if process is not None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)
        del ctx.browser_site_dns
    name = getattr(ctx, "browser_site_loopback_alias", None)
    if name is None:
        return
    if not re.fullmatch(r"qa-[a-f0-9]{32}\.(?:test|local)", name):
        raise ValueError("Unexpected fixture alias")
    if name.endswith(".test"):
        entry = "127.0.0.1 " + name + " # taomni-browser-route"
        if entry in Path("/etc/hosts").read_text().splitlines():
            pattern = entry.replace(".", "[.]")
            subprocess.run(["sudo", "-n", "sed", "-i", "", "/^" + pattern + "$/d", "/etc/hosts"],
                           check=True, timeout=10)
    del ctx.browser_site_loopback_alias
