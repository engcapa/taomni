"""Exercise the signed vendor SDK without a namespace kit or enrolled Windows UDP peers."""
from __future__ import annotations

import os
import time

from . import chrome_reference, h3_lab, profile_trust, routes, rtc_lab, transports
from .desktop import painted
from .lab import Lab
from .monitor import discover, runtime_roots, sample, until
from .package import check, target
from .posix_metrics import TRAFFIC

TRANSPORTS = ("h3", "ice", "ice-relay")


def plan(number):
    if number == 33:
        return ("installed-a", "lures", "blocked-input", "direct", "ipv4", "ipv6",
                "local-http", "local-name", "closed", "complete")
    if number == 34:
        return ("installed-a", "lures", "http", "changed", "socks", "closed",
                "!refuse", "refused", "closed", "!offline", "offline", "closed",
                "!repair", "repaired", "closed", "complete")
    check(number == 35, "Unsupported stock transport case")
    return ("installed-a", *(stage for key in TRANSPORTS for stage in (
        "chrome-" + key, "!arm-" + key, "tao-" + key, "quiet")), "matched")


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
        case.references = {}
        case.results = {}
        case.old = []
        case.live = None
    profile_trust.follow(case)
    case.retirements = []


def packet_gate(number, record, key):
    proof = record["evidence"]
    check(proof["namespaceSdk"] is False and proof["trafficOrder"] == TRAFFIC,
          "This comparison cannot borrow namespace-SDK receipts")
    for side in ("outbound", "inbound"):
        frames = dict(zip(TRAFFIC, proof[side], strict=True))
        if number == 34:
            check(frames["proxy"] and not any(frames[t] for t in ("webTcp", "quic", "ice", "turn", "rtc")),
                  "A fixed web route bypassed the proxy or produced no traffic")
        else:
            check(frames["webTcp"] and not frames["proxy"], "No direct controlled TCP exchange")
            if number == 33:
                check(not any(frames[t] for t in ("quic", "ice", "turn", "rtc")),
                      "Unexpected datagrams on the TCP-only page")
            elif key == "h3":
                check(frames["quic"], "No registered HTTP/3 datagram exchange")
            elif key == "ice":
                check(frames["ice"] and frames["rtc"], "Missing ICE nomination or data channel traffic")
            else:
                check(key == "ice-relay" and frames["turn"], "Missing TURN traffic")


def retirement(case, tree, key):
    check((tree.desktop, tree.host) == case.owner_pair
          and all(set(tree.roles).isdisjoint(other.roles) and set(tree.roots).isdisjoint(other.roots)
                  for other in case.retirements), "The signed desktop or route lifetime changed unexpectedly")
    proof = tree.normal_exit(case.package)
    if target().startswith("linux-"):
        record, = proof["nativeExit"]
        packet_gate(case.number, record, key)
    case.retirements.append(tree)
    return proof


def local(case, ctx, phase):
    lab = case.lab
    content = painted(case, ctx, phase)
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


async def switch_to_rtc(lab):
    # Keep the very same trusted origin. The previous server is retired
    # before assigning the shared script path to the next protocol.
    check(isinstance(lab.service, h3_lab.H3), "Unexpected transport service transition")
    await lab.service.stop()
    for path in ("exchange", "protocol", "transport-js"):
        del lab.extensions[path]
    lab.service = rtc_lab.Rtc()
    await lab.service.start(lab)


def collect(case, ident):
    lab = case.lab
    check(lab.service.current == ident, "Wrong active transport origin")
    result = lab.service.collect("direct")
    lab.healthy()
    recent = lab.rows[case.cursor:]
    check(lab.count(ident) == 1 and recent and all(row["route"] == "direct" and row["tls"] for row in recent)
          and all(row["milestone"] == 158 for row in recent if row["task"] == ident)
          and not lab.proxies.connects, "Unexpected proxy, protocol, browser build or repeated request")
    return result


def transport(case, ctx, phase):
    lab = case.lab
    if phase.startswith("chrome-"):
        key = phase[7:]
        if key == "ice":
            lab.perform(switch_to_rtc(lab))
        transports.begin(case, phase)
        with chrome_reference.opened(case, phase, "direct"):
            result = collect(case, phase)
        if key != "h3":
            lab.service.quiet()
        case.references[key] = result
        return dict(result, version=chrome_reference.VERSION, profile="new")
    if phase.startswith("arm-"):
        return transports.begin(case, "tao-" + phase[4:])
    if phase.startswith("tao-"):
        key = phase[4:]
        page = painted(case, ctx, phase)
        case.live = sample(case.package)
        result = collect(case, phase)
        check(case.live.roots == sample(case.package).roots, "The observed live transport changed owners")
        transports.compare(3 if key == "h3" else 4, "direct", case.references[key], result)
        case.results[key] = result
        return dict(content=page, result=result, tree=case.live.proof())
    if phase == "quiet":
        tree = case.live
        until(lambda: tree.released() and not runtime_roots(case.package) and not lab.proxies.tunnels,
              "Previous transport, profile lease or execution tree is still in use", 20)
        key = next(reversed(case.results))
        if key == "h3":
            time.sleep(.5)
            count = lab.service.packets
            time.sleep(.6)
            check(count == lab.service.packets, "Retired engine continued sending QUIC")
        else:
            lab.service.quiet()
        case.live = None
        return dict(lateMessages=0, **retirement(case, tree, key))
    check(phase == "matched" and tuple(case.references) == tuple(case.results) == TRANSPORTS
          and not case.live and len(case.retirements) == 3, "Incomplete stock transport comparison")
    lab.healthy()
    return dict(matched=list(TRANSPORTS), orderly=3, outstanding=0)


def run(case, ctx, phase):
    identity(case)
    if phase == "installed-a":
        case.package.installed("current", None)
        case.owner_pair = until(lambda: discover(case.package), "Missing the signed installed module", 12)
        check(not runtime_roots(case.package) and not case.lab.rows, "Unexpected page before review")
        return {"platform": target(), "stockDesktop": True, "namespaceSdk": False, "policy": "chromeDefault"}
    return transport(case, ctx, phase) if case.number == 35 else web(case, ctx, phase)
