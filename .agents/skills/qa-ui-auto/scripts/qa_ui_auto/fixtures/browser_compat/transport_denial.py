"""Paired, signed restricted launches against the real comparison endpoints."""
from __future__ import annotations

import asyncio
import os
from pathlib import Path
import time

from . import profile_trust
from .desktop import painted
from .monitor import alive, sample, until
from .package import check, ordinary
from .posix_metrics import TRAFFIC


def prepare(case):
    case.marker = case.package.home / "data/.qa-restrict-fixture"
    case.marker.parent.mkdir(mode=0o700, exist_ok=True)
    check(case.marker.parent.resolve() == case.marker.parent, "Unexpected control profile")
    case.marker.touch(mode=0o600, exist_ok=False)
    profile_trust.follow(case)
    lab = case.lab
    lab.bind("restricted")
    ready = asyncio.Event()
    case.denial = None

    async def script(request, route):
        from aiohttp import web
        return web.Response(content_type="text/javascript",
                            body=Path(__file__).with_name("transport_denial.js").read_bytes())

    async def permission(request, route):
        from aiohttp import web
        check(request.method == "GET" and not ready.is_set() and lab.count("permit-denial") == 1,
              "Unexpected negative control")
        await asyncio.wait_for(ready.wait(), 45)
        return web.json_response(lab.service.config("restricted") if case.number == 3 else {})

    async def proof(request, route):
        from aiohttp import web
        check(ready.is_set() and case.denial is None and request.method == "POST" and request.secure,
              "A result arrived outside the live observed document")
        result = await request.json()
        check(isinstance(result, dict) and all(result.get(k) is True for k in ("top", "initial", "frame")),
              "A browsing context exposed a disallowed transport")
        if case.number == 3:
            check(result.get("session") in ("unavailable", "rejected")
                  and result.get("worker") in ("unsupported", "rejected"),
                  "An insecure or successful WebTransport session cannot prove rejection")
        check(set(result) == ({"top", "initial", "frame"} | ({"session", "worker"} if case.number == 3 else set())),
              "Unexpected negative evidence")
        case.denial = result
        return web.Response(status=204)

    lab.extensions.update({"denial-js": script, "permit-denial": permission, "denial-result": proof})
    case.release_denial = lambda: lab.loop.call_soon_threadsafe(ready.set)


def no_packets(case):
    service = case.lab.service
    case.lab.healthy()
    check(service.current == "restricted", "Wrong service during restricted control")
    if case.number == 3:
        check(not any((service.packets, service.ipv6_packets, service.handshakes, service.alerts, service.sessions,
                       service.fetches, service.streams)), "Restricted QUIC packets reached the server")
    else:
        check(not service.traffic and not service.peer and not service.pulses and
              not any(s.counts or s.clients for s in service.servers.values()),
              "Restricted ICE or TURN traffic reached the peer")


def observe(case, ctx):
    lab = case.lab
    content = painted(case, ctx, "restricted", tabs=2, lease=False, policy="restrictedFixture")
    tree = case.control = sample(case.package, chrome=False)
    case.private, = [p for p, _ in tree.roots.values() if p.parent.name == "volatile"]
    until(lambda: lab.healthy() or lab.count("permit-denial") == 1,
          "Missing restricted control barrier", 10)
    check(not case.denial and not lab.count("denial-result"), "Premature negative receipt")
    no_packets(case)
    case.release_denial()
    until(lambda: lab.healthy() or case.denial, "Missing restricted document receipt", 48)
    check(sample(case.package, chrome=False).roots == tree.roots, "The restricted engine changed")
    time.sleep(.75)
    no_packets(case)
    check(lab.count("denial-result") == 1 and all(row["tls"] and row["route"] == "direct"
          and row["milestone"] == 158 for row in lab.rows[case.cursor:]), "Ambiguous comparison origin")
    return dict(policy="restrictedFixture", content=content, tree=tree.proof(),
                rejection=case.denial, receivedDatagrams=0)


def retired(case):
    until(lambda: case.control.released() and not os.path.lexists(case.private),
          "The restricted browser did not release its private root", 25)
    no_packets(case)
    if case.number == 4:
        case.lab.perform(case.lab.service.clear())
    verdict = case.control.normal_exit(case.package)
    for result in verdict.get("nativeExit", []):
        counts = result["evidence"].get("outbound")
        if counts:
            check(counts[TRAFFIC.index("proxy")] > 0 and not any(counts[i] for i, name in enumerate(TRAFFIC)
                  if name not in ("link", "denied", "proxy")), "A packet bypassed the restricted relay")
    check(ordinary(case.marker).st_size == 0, "Control marker changed")
    case.marker.unlink()
    return dict(verdict, priorEngines=0, priorProfile=False, lateDatagrams=0)


def separate(case, tree):
    previous = case.control
    check(not alive(previous.desktop) and not alive(previous.host)
          and tree.desktop != previous.desktop and tree.host != previous.host
          and not os.path.lexists(case.private) and not os.path.lexists(case.marker)
          and set(previous.roots).isdisjoint(tree.roots) and set(previous.roles).isdisjoint(tree.roles)
          and all(path.parent.name != "volatile" for path, _ in tree.roots.values()),
          "A restricted process, policy or temporary profile survived into the normal round")
