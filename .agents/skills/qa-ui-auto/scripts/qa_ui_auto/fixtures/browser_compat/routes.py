"""Require route observations on the wire and a fresh profile on each change."""
from __future__ import annotations

import asyncio
import os
from pathlib import Path
import time

from ..browser_public import observe
from . import route_environment
from .desktop import painted
from .desktop_input import Input
from .lab import Lab
from .lab_access import IP, V6, SYSTEM_NAME, TLS
from .monitor import alive, discover, runtime_roots, sample, until
from .package import check, obj, read
from .recovery import state_files
from .route_download import Payload


PAGES = {"direct": "direct", "http": "http", "socks": "socks", "repaired": "socks",
         "disabled-app": "direct", "enabled-app": "http", "restart": "http",
         "bound-manual": "auth", "bound-session": "auth",
         "authenticated": "auth", "unlocked": "auth", "explicit": "direct"}
DENIALS = {"refused": "refused", "offline": "offline", "wrong": "bad-password"}


def plan(_):
    return ("lures", "blocked-input", "direct", "ipv4", "ipv6", "download-page",
            "!start-download", "direct-prefix", "direct-paused", "http", "http-complete", "saved-cleared",
            "!start-download", "http-prefix", "http-paused", "socks", "mismatch", "discarded",
            "!start-download", "cancel-prefix", "cancelled", "closed", "!refuse", "refused", "closed",
            "!arm-offline", "offline", "closed", "!repair", "repaired", "closed", "disabled-app",
            "changed", "enabled-app", "closed", "restart", "closed", "!wrong-password", "wrong",
            "closed", "!store-secret", "authenticated", "locked", "unlocked", "changed", "explicit",
            "closed", "!bound-stage", "bound-test", "bound-cancelled", "bound-manual", "closed",
            "bound-session", "closed", "bound-reset", "complete")


class Forbidden:
    """Require zero connections to the reserved desktop control port, including via DNS."""
    def __init__(self):
        self.servers = []
        self.connections = 0

    async def start(self, lab):
        def reject(reader, writer):
            self.connections += 1
            writer.close()
        for address in ("127.0.0.1", "::1"):
            self.servers.append(await asyncio.start_server(reject, address, 1980))

    def config(self, key):
        return {"route": key in PAGES, "blocked": key == "direct"}

    async def stop(self):
        for server in self.servers:
            server.close()
            await server.wait_closed()
        check(self.connections == 0, "A forbidden loopback peer was reached")


def prepare(case):
    lab = Lab(case, routes=True, paths=(*PAGES, *DENIALS, "bounce", "download-page"),
              service=Forbidden())
    lab.bind("ipv4", host=IP)
    lab.bind("ipv6", host=V6)
    lab.options["http"] = {"artifact": "artifact-bad"}
    lab.options["socks"] = {"artifact": "artifact-cancel"}
    if case.number in (2, 33):
        from .route_socket import NavigationSocket
        lab.options["direct"] = {"observeHistory": True}
        lab.navigation_socket = NavigationSocket()
    route_environment.install(case)
    Payload(case)
    Input(case)
    case.cursor = 0
    case.proxy = 0
    case.active = None
    case.last = None


def verify_boundary(case):
    lab = case.lab
    lab.healthy()
    check(lab.proxies.connects.count("system") == 1 and not lab.service.connections
          and not lab.seen("direct", "unexpected-address"),
          "The application used the environment or system proxy, or reached a local listener")
    if SYSTEM_NAME != "Linux":
        return {"systemProxy": True, "controlledName": True}
    token = lab.token
    dns = Path(os.environ["TAOMNI_QA_BROWSER_DNS"])
    records = [row.split() for row in dns.read_text().splitlines() if token in row]
    return {"positiveDNS": sum(name == token for name, kind in records),
            "privateDNS": sum(name == "private-" + token for name, kind in records),
            "systemProxy": True}


def navigation(case, ctx, phase):
    # All of these steps navigate the original direct tab. They must each
    # produce a new signed host document, even for the two loopback forms.
    destination = {
        "direct": (None, True), "ipv4": (IP, True), "ipv6": (V6, True),
        "download-page": (None, True), "local-http": ("127.0.0.1", False),
        "local-name": ("localhost", False),
    }
    host, secure = destination[phase]
    previous = None if phase == "direct" else case.direct_page
    origin = case.lab.access.origin(host, secure=secure)
    page = painted(case, ctx, phase, previous=previous, origin=origin)
    case.direct_page = page
    return page


def connected(case, ctx, phase):
    lab = case.lab
    wanted = PAGES.get(phase, "direct")
    if phase in ("direct", "ipv4", "ipv6", "download-page"):
        row = navigation(case, ctx, phase)
    else:
        row = painted(case, ctx, phase, route=wanted)
    if phase in PAGES:
        for key in ("worker", "socket"):
            check(lab.wait(phase, key) == 1, "Unexpected repeated worker or web socket response")
        check(len(lab.channels) == 1, "The document does not own exactly one open WebSocket")
    if phase == "direct":
        lab.wait(phase, "rejected-addresses", seconds=22)
        if case.number in (2, 33):
            lab.perform(lab.navigation_socket.opened(lab, row))
    if phase == "ipv4":
        if case.number in (2, 33):
            lab.navigation_socket.departed(case, row)
        else:
            until(lambda: not lab.channels, "The old document's WebSocket did not close", 8)
    info = verify_boundary(case)
    if phase == "direct":
        check(lab.count("bounce", "direct") == 1 and lab.count("bounce") == 1,
              "Missing the original redirect or changed initial route")
        if SYSTEM_NAME == "Linux":
            check(info["positiveDNS"] and info["privateDNS"] and info["positiveDNS"] > case.lure_dns,
                  "No independent address query or private final-answer comparison")
    recent = lab.rows[case.cursor:]
    check(recent and all(r["route"] == wanted and r["tls"] for r in recent),
          "A redirect, subresource or websocket changed routes or lost TLS")
    if phase in PAGES:
        check(all(sum(row["task"] == resource for row in recent) == 1 for resource in ("socket", "worker-js")),
              "Missing or repeated WebSocket handshake or Worker script")
    if phase in ("ipv4", "ipv6"):
        check(all(r["v6"] == (phase == "ipv6") for r in recent), "Unexpected actual peer address family")
    if wanted != "direct":
        check(wanted in lab.proxies.connects[case.proxy:], "Missing an independent proxy connection")
    tree = sample(case.package)
    if case.active:
        check(tree.roots == case.active.roots, "An ordinary navigation replaced the active lease")
    if case.last:
        check(set(case.last.roots).isdisjoint(tree.roots) and set(case.last.roles).isdisjoint(tree.roles),
              "Reused a retired profile or process tree after an exit")
    if phase == "restart":
        check(not alive(case.before_restart.desktop) and tree.desktop != case.before_restart.desktop
              and case.saved == state_files(case.package), "Restart changed the selected application route")
    case.active = tree
    case.cursor = len(lab.rows)
    case.proxy = len(lab.proxies.connects)
    return dict(page=row, requests=len(recent), tree=tree.proof(), **info)


def retired(case, *, lock=False):
    tree = case.active
    until(lambda: (tree.released(keep_host=not lock) and not case.lab.proxies.tunnels and
                   not case.lab.channels and not case.payload.active and not runtime_roots(case.package)),
          "Prior engine, tunnel, transport or profile did not retire", 20)
    check(not lock or not alive(tree.host), "Vault lock did not retire the authenticated host")
    if case.lab.count("enabled-app") and not case.lab.count("restart"):
        case.before_restart = tree
        case.saved = state_files(case.package)
    case.last = tree
    case.active = None
    case.cursor = len(case.lab.rows)
    case.proxy = len(case.lab.proxies.connects)
    return dict(priorSessions=0, tunnels=0, webSockets=0, **verify_boundary(case))


def failure(case, ctx, phase):
    lab = case.lab
    expected = DENIALS[phase]
    if phase == "offline":
        check(lab.proxies.offline and not lab.proxies.refuse, "The transport outage was not armed")
    until(lambda: expected in lab.proxies.connects[case.proxy:], "The designated failing proxy was not reached")
    until(lambda: observe(ctx)["error"] in ("proxy", "network"), "No visible route failure", 18)
    time.sleep(.7)
    row = observe(ctx)
    check(row["error"] == "proxy" or phase == "offline" and row["error"] == "network",
          "An explicit proxy refusal was misclassified")
    check(not lab.count(phase) and not lab.channels and len(lab.rows) == case.cursor,
          "The browser bypassed a failed proxy")
    case.active = sample(case.package)
    return dict(reason=expected, bypass=False, **verify_boundary(case))


def password(case, ctx, correct):
    # Never include the generated disposable password in YAML, step
    # parameters, screenshots or execution receipts.
    user = case.lab.proxies.secret if correct else "qa-reject"
    ctx.session.fill('[data-testid=app-proxy-password]', user)
    ctx.session.click('[data-testid=app-proxy-password-store]:enabled')
    until(lambda: ctx.session.execute("""
      const input=document.querySelector('[data-testid=app-proxy-password]');
      const state=document.querySelector('[data-testid=proxy-credential-status]');
      return !!input && !input.value && !input.disabled && state?.dataset.hasPassword==='true';
    """), "The application did not accept a Vault-backed proxy credential")
    return {"cleared": True, "expected": "valid" if correct else "rejected"}


def bindings(case):
    data = case.package.home / "data"
    base = data / "proxy-local-v1"
    check(base.resolve() == base, "Unowned proxy control directory")
    names = list(base.glob("*.sealed"))
    metadata = obj(case.package.preferences())
    check(set(metadata) == {"profile", "custom"}, "Portable settings are no longer readable by V2")
    keys = {k: value["binding"] for k, value in obj(data / "local-policy-v1.json").get("proxies", {}).items()}
    check(sorted(item.name for item in names) == sorted(f"{k}.{v}.sealed" for k, v in keys.items()),
          "Proxy ownership and sealed records differ")
    for blob in (*state_files(case.package), *(read(path) for path in names)):
        check(case.lab.proxies.secret.encode("ascii") not in blob and b"vault:" not in blob,
              "Credential or storage key persisted in browser data")
    return set(names)


def independent(case, ctx, phase):
    proxy = case.lab.proxies
    if phase == "bound-stage":
        case.committed = state_files(case.package)
        check(not bindings(case) and not runtime_roots(case.package), "A draft already changed the route")
        ctx.session.fill('[data-testid=bv2-bound-password]', proxy.secret)
        ctx.session.click('[data-testid=bv2-bound-password-store]:enabled')
        until(lambda: ctx.session.execute("""
          const input = document.querySelector('[data-testid=bv2-bound-password]');
          return !!input && !input.value && !input.disabled &&
            !!document.querySelector('[data-testid=bv2-bound-save]:enabled');
        """), "No live staged credential")
        proxy.allow_draft = True
        return {"staged": True, "committed": False}
    if phase in ("bound-test", "bound-cancelled"):
        check(proxy.connects.count("draft-only") == 1 and not proxy.allow_draft and not proxy.tunnels
              and not bindings(case) and case.committed == state_files(case.package)
              and not runtime_roots(case.package) and len(case.lab.rows) == case.cursor,
              "A draft check or cancelled route review published the proxy or opened a page")
        return {"localDraftChecks": 1, "committed": False, "pages": 0}
    if phase == "bound-reset":
        check(not bindings(case) and not runtime_roots(case.package), "Reset retained an identity-owned secret")
        return {"retainedBindings": 0}
    evidence = connected(case, ctx, phase)
    files = bindings(case)
    check(len(files) == 1, "Expected exactly one independent proxy")
    if phase == "bound-manual":
        case.manual = files
    else:
        check(phase == "bound-session" and files.isdisjoint(case.manual),
              "Selecting the saved session did not retire the manual credential")
    return dict(evidence, sealed=1)


def run(case, ctx, phase):
    lab, payload = case.lab, case.payload
    if phase.startswith("bound-"):
        return independent(case, ctx, phase)
    if phase == "lures":
        info = verify_boundary(case)
        case.lure_dns = info.get("positiveDNS", 0)
        check(not lab.rows and not runtime_roots(case.package) and discover(case.package),
              "The initial route initiated traffic")
        return info
    if phase == "blocked-input":
        check(not runtime_roots(case.package) and not lab.rows and not observe(ctx)["surfaces"],
              "A prohibited address received a page")
        return dict(surface=False, **verify_boundary(case))
    if phase in PAGES or phase in ("ipv4", "ipv6", "download-page"):
        return connected(case, ctx, phase)
    if phase == "start-download":
        return payload.begin(ctx)
    if phase.endswith("-prefix"):
        return payload.checkpoint(ctx, {"direct-prefix": "direct", "http-prefix": "http",
                                        "cancel-prefix": "socks"}[phase])
    if phase.endswith("-paused"):
        data = payload.suspended(ctx)
        return dict(**retired(case), **data)
    if phase == "http-complete":
        return payload.check_range(ctx, "http")
    if phase in ("saved-cleared", "discarded", "cancelled"):
        return payload.clear()
    if phase == "mismatch":
        return payload.check_range(ctx, "socks", mismatch=True)
    if phase in ("changed", "closed", "locked"):
        return retired(case, lock=phase == "locked")
    if phase in ("refuse", "arm-offline", "repair"):
        check(not case.active and not lab.proxies.tunnels and not runtime_roots(case.package),
              "Previous route still active")
        lab.proxies.refuse = phase == "refuse"
        lab.proxies.offline = phase == "arm-offline"
        return dict(refusal=lab.proxies.refuse, offline=lab.proxies.offline)
    if phase in DENIALS:
        return failure(case, ctx, phase)
    if phase in ("store-secret", "wrong-password"):
        return password(case, ctx, phase == "store-secret")
    check(phase == "complete" and len(payload.events) == 5 and not payload.active and not lab.channels
          and all(lab.count(key) == 1 for key in PAGES) and not any(lab.count(k) for k in DENIALS)
          and {"offline", "refused", "bad-password", "http", "socks", "auth"} <= set(lab.proxies.connects),
          "The complete direct and proxy matrix has gaps")
    check(all(lab.proxies.secret.encode("ascii") not in blob for blob in state_files(case.package)),
          "A proxy password entered browser storage")
    return dict(routes=lab.summary(), downloads=payload.events, **verify_boundary(case))
