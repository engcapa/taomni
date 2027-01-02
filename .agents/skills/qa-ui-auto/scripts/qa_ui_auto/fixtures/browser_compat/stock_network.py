"""Exercise the signed vendor SDK without a namespace kit or enrolled Windows UDP peers."""
from __future__ import annotations

from collections import Counter
import os
import time

from ..browser_public import observe
from . import chrome_reference, h3_lab, profile_trust, routes, rtc_lab, transports
from .desktop import painted
from .lab import Lab
from .monitor import discover, runtime_roots, sample, until
from .package import check, target
from .posix_metrics import TRAFFIC

TRANSPORTS = (
    "h3", "ice", "ice-relay",
    "h3-http", "ice-http", "ice-http-relay",
    "h3-socks", "ice-socks", "ice-socks-relay",
)
DENIALS = ("refused-http", "refused-socks")


def web_route(key):
    check(key in TRANSPORTS or key in DENIALS, "Unknown stock transport key")
    return next((kind for kind in ("http", "socks") if kind in key.split("-")), "direct")


def plan(number):
    if number == 33:
        return ("installed-a", "lures", "blocked-input", "direct", "ipv4", "ipv6",
                "local-http", "local-name", "closed", "complete")
    if number == 34:
        return ("installed-a", "lures", "http", "changed", "socks", "closed",
                "!refuse", "refused", "closed", "!arm-offline", "offline", "closed",
                "!repair", "repaired", "closed", "complete")
    check(number == 35, "Unsupported stock transport case")
    steps = ["installed-a"]
    for key in TRANSPORTS:
        if key in ("h3-http", "h3-socks"):
            steps.extend(("!refuse", "refused", "closed", "!repair"))
        steps.extend(("chrome-" + key, "!arm-" + key, "tao-" + key, "quiet"))
    return (*steps, "matched")


def identity(case):
    bundle = case.package
    record = bundle.record
    check(case.number in (33, 34, 35) and bundle.active == "current" and not bundle.release
          and record["platform"] == target() and record.get("stockDesktop") is True
          and not (record.get("mediaSource") or record.get("dock") or record.get("failureProbes"))
          and not {"namespaceSdk", "relayDesktop", "ports", "upgrade", "legacy"}.intersection(record)
          and not os.path.lexists(bundle.home / "data/.qa-restrict-fixture")
          and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC") and not os.getenv("TAOMNI_QA_BROWSER_DIAGNOSTIC"),
          "Expected the ordinary SDK and a clean, isolated, sandboxed desktop")


def prepare(case):
    identity(case)
    if case.number in (33, 34):
        routes.prepare(case)
        if case.number == 33:
            case.lab.bind("local-http", host="127.0.0.1", secure=False)
            case.lab.bind("local-name", host="localhost", secure=False)
    else:
        Lab(case, routes=True, paths=tuple("tao-" + key for key in TRANSPORTS), service=h3_lab.H3())
        for key in DENIALS:
            case.lab.bind(key)
        case.references = {}
        case.results = {}
        case.refusals = []
        case.lifetimes = {}
        case.live = None
    profile_trust.follow(case)
    case.retirements = []


def packet_gate(number, record, key):
    proof = record["evidence"]
    check(proof["namespaceSdk"] is False and proof["trafficOrder"] == TRAFFIC,
          "This comparison cannot borrow namespace-SDK receipts")
    for side in ("outbound", "inbound"):
        frames = dict(zip(TRAFFIC, proof[side], strict=True))
        fixed = number == 34 or number == 35 and web_route(key) != "direct"
        if fixed:
            check(frames["proxy"] and not frames["webTcp"] and not frames["quic"],
                  "A fixed web route produced direct TCP or QUIC, or had no proxy traffic")
        else:
            check(frames["webTcp"] and not frames["proxy"], "No direct controlled TCP exchange")
        if number == 34 or key in DENIALS:
            check(frames["proxy"] and not any(frames[t] for t in ("webTcp", "quic", "ice", "turn", "rtc")),
                  "A fixed web route bypassed the proxy or produced no traffic")
        elif number == 33 or fixed and key.startswith("h3-"):
            check(not any(frames[t] for t in ("quic", "ice", "turn", "rtc")),
                  "Unexpected datagrams on a TCP-only path")
        elif key == "h3":
            check(frames["quic"], "No registered HTTP/3 datagram exchange")
        elif key.endswith("-relay"):
            check(frames["turn"], "Missing TURN traffic")
        else:
            check(frames["ice"] and frames["rtc"], "Missing ICE nomination or data channel traffic")


def retirement(case, tree, key):
    check((tree.desktop, tree.host) == case.owner_pair
          and all(set(tree.roles).isdisjoint(other.roles) and set(tree.roots).isdisjoint(other.roots)
                  for other in case.retirements), "The signed desktop or route lifetime changed unexpectedly")
    proof = tree.normal_exit(case.package)
    if target().startswith("linux-"):
        record, = proof["nativeExit"]
        packet_gate(case.number, record, key)
    if case.number == 35:
        check(key not in case.lifetimes, "Repeated stock route retirement")
        case.lifetimes[key] = tree.verified
    case.retirements.append(tree)
    return proof


def local(case, ctx, phase):
    lab = case.lab
    content = routes.navigation(case, ctx, phase)
    tree = sample(case.package)
    check(tree.roots == case.active.roots and set(tree.roles) == set(case.active.roles),
          "An ordinary loopback navigation replaced the engine")
    recent = lab.rows[case.cursor:]
    check(len([r for r in recent if r["task"] == phase]) == 1 and
          all(not r["tls"] and r["route"] == "direct" and r["milestone"] == 158 for r in recent),
          "Missing loopback HTTP or an unexpected request")
    case.cursor = len(lab.rows)
    return dict(content=content, tree=tree.proof(), **routes.verify_boundary(case))


def web(case, ctx, phase):
    if phase in ("local-http", "local-name"):
        return local(case, ctx, phase)
    if phase in ("closed", "changed"):
        tree = case.active
        result = routes.retired(case)
        return dict(result, **retirement(case, tree, None))
    if phase == "complete":
        lab = case.lab
        direct = case.number == 33
        pages = ("bounce", "direct", "ipv4", "ipv6", "local-http", "local-name") if direct else (
            "http", "socks", "repaired")
        check(len(case.retirements) == (1 if direct else 5) and all(lab.count(key) == 1 for key in pages)
              and not lab.channels and not lab.proxies.tunnels and not runtime_roots(case.package)
              and not any(lab.count(key) for key in routes.DENIALS), "Missing complete desktop route evidence")
        if direct:
            check(lab.proxies.connects == ["system"], "A direct request touched a proxy")
        else:
            check({"http", "socks", "offline", "refused"} <= set(lab.proxies.connects)
                  and not any(row["route"] == "direct" for row in lab.rows),
                  "The proxy did not account for every successful and failed request")
        return dict(summary=lab.summary(), orderly=len(case.retirements), **routes.verify_boundary(case))
    return routes.run(case, ctx, phase)


def windows_paths(proof, lifetimes):
    # The ETW totals include positive *direct* exchanges. Account for every
    # OS sender under one retired engine so a proxy leak cannot hide in them.
    check(set(lifetimes) == set(TRANSPORTS + DENIALS), "Missing Windows route lifetimes")
    by_key = {key: Counter() for key in lifetimes}
    for row in proof["peers"]:
        owned = [key for key, tree in lifetimes.items() if row["owner"] in tree]
        check(len(owned) == 1, "Ambiguous Windows stock sender")
        totals = by_key[owned[0]]
        totals.update({k: v for k, v in row.items() if isinstance(v, int)})
    for key, totals in by_key.items():
        direct = web_route(key) == "direct"
        origin = totals["origin"] + totals["origin6"]
        check(totals["sends"] and (origin if direct else totals["loopback"] and not origin),
              "Missing web send or a fixed web connection escaped to an origin")
        if key == "h3":
            check(totals["h3"] and totals["h3v6"], "Missing direct dual-stack QUIC")
        else:
            check(not totals["h3"] and not totals["h3v6"], "Unexpected QUIC on a fixed or RTC path")
        if key in DENIALS or key.startswith("h3-"):
            check(not totals["datagrams"], "A TCP-only engine sent a datagram")
        elif key.endswith("-relay"):
            check(totals["turn"] + totals["turn6"], "TURN was not attributed to this engine")
        elif key.startswith("ice"):
            check(all(totals[k] + totals[k + "6"] for k in ("stun", "rtc")),
                  "Missing STUN or data peer traffic on the selected web route")


async def switch_service(lab, want_h3):
    # Reuse one TLS origin and certificate throughout the comparison, but
    # retire one service before replacing its script and UDP listeners.
    check(isinstance(lab.service, rtc_lab.Rtc if want_h3 else h3_lab.H3),
          "Unexpected transport service transition")
    await lab.service.stop()
    for path in (("offer", "pair") if want_h3 else ("exchange", "protocol")):
        del lab.extensions[path]
    del lab.extensions["transport-js"]
    lab.service = h3_lab.H3() if want_h3 else rtc_lab.Rtc()
    await lab.service.start(lab)


def verify_requests(case, ident, route):
    lab = case.lab
    lab.healthy()
    recent = lab.rows[case.cursor:]
    check(lab.count(ident, route) == lab.count(ident) == 1 and recent
          and all(row["route"] == route and row["tls"] for row in recent)
          and all(row["milestone"] == 158 for row in recent if row["task"] == ident),
          "A frame, signaling request or page escaped the selected web route")
    if route == "direct":
        check(not lab.proxies.connects, "Direct web traffic touched a proxy")
    else:
        connects = lab.proxies.connects[case.previous:]
        # Chrome can issue unrelated startup requests. The isolated proxy
        # rejects those before opening any tunnel to another destination.
        check(route in connects and set(connects) <= {route, "unrelated"},
              "Missing or incorrect fixed proxy tunnel")
    return {"route": route, "tlsRequests": len(recent), "tunnels": lab.proxies.connects[case.previous:].count(route)}


def collect(case, ident, route):
    lab = case.lab
    check(lab.service.current == ident, "Wrong active transport origin")
    result = lab.service.collect(route)
    result["web"] = verify_requests(case, ident, route)
    return result


def refusal(case, ctx, phase):
    lab = case.lab
    proxy = lab.proxies
    key = DENIALS[len(case.refusals)]
    route = web_route(key)
    if phase == "refuse":
        check(not case.live and not runtime_roots(case.package) and not proxy.tunnels and not proxy.refuse,
              "A prior engine or connection would make the refusal ambiguous")
        case.cursor = len(lab.rows)
        case.previous = len(proxy.controlled_refusals)
        proxy.refuse = True
        return {"route": route, "armed": True}
    check(proxy.refuse, "The failing proxy was restored early")
    if phase == "refused":
        until(lambda: route in proxy.controlled_refusals[case.previous:], "Expected the chosen proxy to refuse the page")
        until(lambda: observe(ctx)["error"] == "proxy", "The proxy failure was not visible", 18)
        case.live = sample(case.package)
    if phase == "closed":
        until(lambda: case.live.released() and not runtime_roots(case.package),
              "The failed proxy engine did not release its identity", 20)
    lab.healthy()
    check(set(proxy.controlled_refusals[case.previous:]) == {route} and not proxy.tunnels
          and len(lab.rows) == case.cursor and not lab.count(key), "The failed web route was bypassed")
    if phase == "refused":
        return {"route": route, "bypass": False, "tree": case.live.proof()}
    if phase == "closed":
        result = retirement(case, case.live, key)
        case.live = None
        return dict(result, bypass=False)
    check(phase == "repair" and key in case.lifetimes and not case.live, "Unverified route repair")
    proxy.refuse = False
    case.refusals.append(key)
    return {"route": route, "restored": True}


def transport(case, ctx, phase):
    lab = case.lab
    if phase in ("refuse", "refused", "closed", "repair"):
        return refusal(case, ctx, phase)
    if phase.startswith("chrome-"):
        key = phase[7:]
        route = web_route(key)
        h3 = key.startswith("h3")
        if h3 != isinstance(lab.service, h3_lab.H3):
            lab.perform(switch_service(lab, h3))
        transports.begin(case, phase)
        with chrome_reference.opened(case, phase, route):
            result = collect(case, phase, route)
        if not h3:
            lab.service.quiet()
        verify_requests(case, phase, route)
        case.references[key] = result
        return dict(result, version=chrome_reference.VERSION, profile="new")
    if phase.startswith("arm-"):
        return transports.begin(case, "tao-" + phase[4:])
    if phase.startswith("tao-"):
        key = phase[4:]
        route = web_route(key)
        page = painted(case, ctx, phase, route=route)
        case.live = sample(case.package)
        result = collect(case, phase, route)
        check(case.live.roots == sample(case.package).roots, "The observed live transport changed owners")
        transports.compare(3 if key.startswith("h3") else 4, route, case.references[key], result)
        case.results[key] = result
        return dict(content=page, result=result, tree=case.live.proof())
    if phase == "quiet":
        tree = case.live
        until(lambda: tree.released() and not runtime_roots(case.package) and not lab.proxies.tunnels,
              "Previous transport, profile lease or execution tree is still in use", 20)
        key = next(reversed(case.results))
        if key.startswith("h3"):
            time.sleep(.5)
            count = lab.service.packets
            time.sleep(.6)
            check(count == lab.service.packets, "Retired engine continued sending QUIC")
        else:
            lab.service.quiet()
        verify_requests(case, "tao-" + key, web_route(key))
        case.live = None
        return dict(lateMessages=0, **retirement(case, tree, key))
    count = len(TRANSPORTS) + len(DENIALS)
    check(phase == "matched" and tuple(case.references) == tuple(case.results) == TRANSPORTS
          and tuple(case.refusals) == DENIALS and not case.live and len(case.retirements) == count
          and set(case.lifetimes) == set(TRANSPORTS + DENIALS) and not lab.proxies.tunnels
          and all(not lab.count(key) for key in DENIALS), "Incomplete stock transport comparison")
    lab.healthy()
    result = case.results["h3"]
    evidence = dict(matched=list(TRANSPORTS), failedClosed=list(DENIALS), orderly=count, outstanding=0,
                    extendedConnect=result["h3ExtendedConnect"], ordinaryFetch=result["outcomes"]["fetch"])
    if result["outcomes"]["fetch"] != "h3":
        evidence["gap"] = "ordinary-alt-svc-https-both-fell-back"
    return evidence


def run(case, ctx, phase):
    identity(case)
    if phase == "installed-a":
        case.package.installed("current", None)
        case.owner_pair = until(lambda: discover(case.package), "Missing the signed installed module", 12)
        check(not runtime_roots(case.package) and not case.lab.rows, "Unexpected page before review")
        return {"platform": target(), "stockDesktop": True, "namespaceSdk": False, "policy": "chromeDefault"}
    return transport(case, ctx, phase) if case.number == 35 else web(case, ctx, phase)
