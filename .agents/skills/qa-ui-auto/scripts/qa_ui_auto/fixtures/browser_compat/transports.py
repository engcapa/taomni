"""Run Chrome and Tao Browser sequentially against the same endpoints and route."""
from __future__ import annotations

import time

from . import chrome_reference, h3_lab, rtc_lab, transport_denial
from .desktop import painted
from .lab import Lab
from .monitor import runtime_roots, sample, until
from .package import check


def runs(number):
    return h3_lab.RUNS if number == 3 else rtc_lab.RUNS


def plan(number):
    reference = ["chrome-" + key for key in runs(number)]
    comparisons = [key for name in runs(number) for key in ("!arm-" + name, "tao-" + name, "quiet")]
    return (*reference, "!arm-restricted", "restricted", "restricted-closed", *comparisons, "matched")


def prepare(case):
    service = h3_lab.H3() if case.number == 3 else rtc_lab.Rtc()
    Lab(case, routes=True, paths=tuple("tao-" + key for key in runs(case.number)), service=service)
    case.references = {}
    case.results = {}
    case.old = []
    case.live = None
    transport_denial.prepare(case)


def route(key):
    return key.removesuffix("-relay")


def web(key):
    return "direct" if key == "blocked" else route(key)


def begin(case, ident):
    lab = case.lab
    check(not case.live and not lab.proxies.tunnels and not runtime_roots(case.package),
          "Old browser, tunnel or engine would make the measurements ambiguous")
    case.cursor = len(lab.rows)
    case.previous = len(lab.proxies.connects)
    lab.service.begin(ident)
    return dict(armed=True, outstanding=0)


def measure(case, key, client):
    lab = case.lab
    identity = client + "-" + key
    check(lab.service.current == identity, "Wrong comparison document")
    observed = lab.service.collect(route(key))
    lab.healthy()
    rows = lab.rows[case.cursor:]
    path = web(key)
    check(lab.count(identity, path) == lab.count(identity) == 1 and rows
          and all(r["tls"] and r["route"] == path for r in rows),
          "An origin, frame or signaling request used a different route")
    check(all(r["milestone"] == 158 for r in rows if r["task"] == identity),
          "The observed browser did not match Chromium milestone 158")
    if path != "direct":
        check(path in lab.proxies.connects[case.previous:], "No matching controlled proxy connection")
    return observed


def reference(case, key):
    ident = "chrome-" + key
    begin(case, ident)
    with chrome_reference.opened(case, ident, web(key)):
        result = measure(case, key, "chrome")
    if case.number == 4:
        case.lab.service.quiet()
    case.references[key] = result
    return dict(result, version=chrome_reference.VERSION, profile="new", extensions=False, userPolicies=False)


def compare(number, key, expected, actual):
    if number == 3:
        for realm in h3_lab.REALMS | {"tls", "fetch"}:
            first, second = expected["outcomes"][realm], actual["outcomes"][realm]
            if key == "blocked" and first in {"rejected", "timeout"} and second in {"rejected", "timeout"}:
                continue
            check(first == second, "Chrome and CEF produced different WebTransport or HTTPS outcomes")
        check(expected["alpn"] == actual["alpn"] and expected["exchanges"] == actual["exchanges"],
              "Chrome and CEF negotiated different protocols or streams")
    else:
        check(expected["reach"] == actual["reach"] and expected["pair"]["remote"] == actual["pair"]["remote"]
              and expected["pair"]["relayProtocol"] == actual["pair"]["relayProtocol"],
              "The selected ICE paths do not reach equivalent controlled peers")
        # A host, reflexive or peer-reflexive local candidate is path dependent.
        # Never assume that the same NAT or a specific public IP must be used.
        check((expected["pair"]["local"] == "relay") == (actual["pair"]["local"] == "relay"),
              "Unexpected change between direct and relay ICE pairing")


def product(case, ctx, key):
    content = painted(case, ctx, "tao-" + key, route=web(key))
    case.live = sample(case.package)
    transport_denial.separate(case, case.live)
    check(all(set(prev.roles).isdisjoint(case.live.roles)
              and set(prev.roots).isdisjoint(case.live.roots) for prev in case.old),
          "A prior execution tree or lease was reused")
    observed = measure(case, key, "tao")
    check(sample(case.package).roots == case.live.roots, "A different engine completed the comparison")
    compare(case.number, key, case.references[key], observed)
    case.results[key] = observed
    return dict(result=observed, content=content, tree=case.live.proof())


def quiet(case):
    until(lambda: case.live.released() and not case.lab.proxies.tunnels and not runtime_roots(case.package),
          "The route change did not retire the old peer, tunnel or process tree", 20)
    if case.number == 4:
        result = case.lab.service.quiet()
    else:
        time.sleep(.5)
        count = case.lab.service.packets
        time.sleep(.6)
        check(count == case.lab.service.packets, "Old UDP packets survived route retirement")
        result = dict(latePackets=0)
    result.update(case.live.normal_exit(case.package))
    case.old.append(case.live)
    case.live = None
    return dict(result, tunnels=0, oldProcesses=0)


def run(case, ctx, phase):
    if phase == "restricted":
        return transport_denial.observe(case, ctx)
    if phase == "restricted-closed":
        return transport_denial.retired(case)
    if phase.startswith("chrome-"):
        return reference(case, phase[7:])
    if phase == "arm-restricted":
        check(tuple(case.references) == runs(case.number), "Missing positive comparison")
        return begin(case, "restricted")
    if phase.startswith("arm-"):
        return begin(case, "tao-" + phase[4:])
    if phase.startswith("tao-"):
        return product(case, ctx, phase[4:])
    if phase == "quiet":
        return quiet(case)
    keys = runs(case.number)
    check(phase == "matched" and tuple(case.results) == tuple(case.references) == keys
          and len(case.old) == len(keys) and not case.live and not case.lab.proxies.tunnels,
          "Comparison incomplete")
    case.lab.healthy()
    evidence = dict(compared=list(keys), independentProfiles=len(keys), previousEngines=0, unexpectedTraffic=0)
    if case.number == 3:
        result = case.results["direct"]
        evidence.update(extendedConnect=result["h3ExtendedConnect"], ordinaryFetch=result["outcomes"]["fetch"])
        if result["outcomes"]["fetch"] != "h3":
            evidence["gap"] = "ordinary-alt-svc-https-both-fell-back"
    return evidence
