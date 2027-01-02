"""Installed stock POSIX CEF via the authenticated relay, never a Chrome transport comparison."""
from __future__ import annotations

import os
from urllib.parse import urlsplit

from ..browser_public import observe
from . import engine_lifetime, recovery, tools
from .desktop import painted
from .desktop_input import Input, MAC
from .lab import Lab
from .monitor import discover, redact, runtime_roots, sample, until
from .package import check, target
from .posix_metrics import TRAFFIC

POLICY = "restrictedFixture"
LINUX = "linux-x86_64"
MACOS = {"darwin-x86_64", "darwin-aarch64"}
PAGES = ("opening", "child", "next")


def plan(number):
    check(number == 19, "A stock relay exercise requires its own installed session")
    return ("installed-a", "restricted", "!ordinary", "repainted", "other", "!close-window",
            "dismissed", "!click-link", "child", "returned", "second", "original-reader",
            "snapshot", "reader-closed", "before-close", "closed", "receipts", "stopped")


def role(case):
    package = case.package
    record = package.record
    check(case.number == 19 and target() in MACOS | {LINUX} and record["platform"] == target()
          and package.active == "current" and not package.release and record.get("relayDesktop") is True
          and "namespaceSdk" not in record and not record.get("mediaSource") and not record.get("failureProbes")
          and not os.path.lexists(package.home / "data/.qa-restrict-fixture")
          and not os.getenv("TAOMNI_QA_BROWSER_DIAGNOSTIC") and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC"),
          "Expected the installed stock POSIX relay without a comparison marker, SDK or diagnostic mode")


def prepare(case):
    role(case)
    lab = Lab(case, secure=True, paths=(*PAGES, "scripted", "automatic"))
    lab.bind("opening", secure=False)
    lab.options["opening"] = {"links": {
        key: case.owner.values["compat_" + key] for key in ("child", "scripted", "automatic")
    }}
    Input(case)


def arrivals(lab, expected):
    lab.healthy()
    # "direct" here describes only the leg from the host into the controlled
    # origin. The browser itself must use the signed authenticated relay.
    pages = [row for row in lab.rows if row["task"] != "mark"]
    check(tuple(row["task"] for row in pages) == expected
          and all(row["method"] == "GET" and row["tls"] is (row["task"] != "opening")
                  and row["milestone"] == 158 and row["route"] == "direct" for row in pages)
          and all(lab.seen(key, "ready") == lab.seen(key, "bridge-absent") == 1 for key in expected),
          "Unexpected URL, retry, script popup, wrong TLS leg or missing controlled CEF document")
    return [{"page": row["task"], "tls": row["tls"], "milestone": row["milestone"]} for row in pages]


def installed(case, ctx):
    role(case)
    case.package.installed("current", None)
    panel = recovery.ready(ctx)
    check(panel and not panel["trouble"] and panel["closed"] == panel["retired"] == 0
          and not runtime_roots(case.package) and not case.lab.rows, "Unexpected previous page or browser lease")
    case.settings_panel = panel
    case.owner_pair = until(lambda: discover(case.package), "No verified installed adapter host", 8)
    return {"session": redact(panel["session"]), "view": "global-settings", "platform": target(),
            "relayDesktop": True, "policy": POLICY, "namespaceSdk": False}


def workbench_session(case, ctx):
    # BrowserView assigns a separate opaque comparison ID to each renderer.
    # A global Settings slot and a full workbench share the signed host, not
    # the slot's ID. Pin the foreground workbench before opening any child.
    visible = ctx.session.execute("""
        const views = [...document.querySelectorAll('[data-testid=bv2-workbench]')]
          .filter(node => node.getClientRects().length);
        if (views.length !== 1) return null;
        return views[0].closest('[data-testid=bv2-control]')?.dataset.browserSession ?? null;
    """)
    panel = recovery.ready(ctx)
    settings = case.settings_panel
    check(panel and not panel["trouble"] and panel["session"] == visible and visible != settings["session"],
          "The relay page is not owned by the visible signed workbench")
    if not hasattr(case, "panel"):
        check(panel["closed"] == settings["closed"] == 0 and panel["retired"] == settings["retired"] == 0,
              "A page or engine retired before the first relay document")
        case.panel = panel
    check(panel["session"] == case.panel["session"], "The relay workbench changed during browsing")
    return redact(visible)


def census(case):
    role(case)
    tree = sample(case.package, chrome=False)
    check((tree.desktop, tree.host) == case.owner_pair and len(tree.roots) == len(tree.roles) == 1
          and len(tree.executions) == 1, "Missing the signed session or unique runtime owner")
    row, = tree.roles.values()
    profile, _ = next(iter(tree.roots.values()))
    check(profile.parent.name != "volatile" and row["browser"] >= 1 and row["renderer"] >= 1
          and row["network"] == row["gpu"] == 1 and (target() != LINUX or row["zygote"] == 2),
          "Missing a persistent, sandboxed stock browser process role")
    if hasattr(case, "active"):
        previous = case.active
        check(tree.roots == previous.roots and tree.roles.keys() == previous.roles.keys()
              and tree.executions == previous.executions, "The relay lost or replaced its original signed execution")
    case.active = tree
    return tree


def page(case, ctx, key, expected):
    tabs = 2 if key == "child" else 1
    result = painted(case, ctx, key, tabs=tabs, surfaces=tabs, policy=POLICY)
    result.pop("route")
    uri = urlsplit(case.owner.values["compat_" + key])
    row = observe(ctx)
    check(row["origin"].rstrip("/") == f"{uri.scheme}://{uri.netloc}" and not row["error"]
          and row["transport"] == POLICY and row["sandbox"] == "enabled"
          and row["lease"] and redact(row["mount"]) == result["mount"],
          "The selected page did not belong to the sandboxed relay or controlled origin")
    return dict(result, transport=POLICY, session=workbench_session(case, ctx),
                arrivals=arrivals(case.lab, expected))


def retirement(result, execution):
    rows = result["nativeExit"]
    check(len(rows) == 1 and rows[0]["platform"] == target() and rows[0]["binding"] == execution
          and rows[0]["diagnostic"] is False and rows[0]["phase"] == "shutdown" and rows[0]["admitted"]
          and rows[0]["retired"] and rows[0]["exitCode"] == 0 and rows[0]["failure"] is None,
          "The stock relay lacks a unique, normally retired signed execution")
    proof = rows[0]["evidence"]
    # Native process accounting orders these as zygote, GPU, network,
    # storage, renderer, audio, video. Zygote has separate launch rules.
    intent = proof["intent"]
    check(len(intent) == 7 and all(declared == observed for declared, observed in intent[1:])
          and all(intent[i][1] > 0 for i in (1, 2, 4)), "Incomplete native child accounting")
    if target() in MACOS:
        check(set(proof) == {"intent"}, "Linux packet counters cannot be attributed to macOS")
        return {"platform": target(), "processesReconciled": True}
    check(target() == LINUX and proof["namespaceSdk"] is False and proof["trafficOrder"] == TRAFFIC,
          "A namespace SDK or an unknown packet order cannot prove the stock relay")
    packets = {}
    for direction in ("inbound", "outbound"):
        counters = proof[direction]
        check(len(counters) == len(TRAFFIC) and counters[TRAFFIC.index("proxy")] > 0
              and all(count == 0 for name, count in zip(TRAFFIC, counters)
                      if name not in ("denied", "link", "proxy")),
              "The stock Linux relay has no bidirectional relay traffic or leaked direct packets")
        packets[direction] = counters[TRAFFIC.index("proxy")]
    return {"platform": target(), "proxyPackets": packets, "directPackets": 0}


def supervised(case):
    tree = census(case)
    proof = engine_lifetime.hold(case, tree, fresh=not hasattr(case, "service_keys"))
    return {**tree.proof(), **proof}


def run(case, ctx, phase):
    if phase == "installed-a":
        return installed(case, ctx)
    if phase == "restricted":
        case.opening = page(case, ctx, "opening", PAGES[:1])
        case.lab.wait("opening", "online")
        check(not case.lab.seen("opening", "offline"), "The ordinary web page reported offline")
        case.files = recovery.state_files(case.package)
        return {"page": case.opening, "tree": supervised(case), "identity": recovery.identity_proof(case.package)}
    if phase == "ordinary":
        case.input.page(ctx, 320, 74)
        return {"button": "submit", "nativeClick": True}
    if phase == "repainted":
        case.lab.wait("opening", "click")
        current = page(case, ctx, "opening", PAGES[:1])
        check(case.lab.seen("opening", "click") == 1 and current["mount"] == case.opening["mount"]
              and current["frame"] > case.opening["frame"], "The button failed to repaint exactly once")
        return {"page": current, "clicks": 1}
    if phase == "other":
        tree = census(case)
        engine_lifetime.hold(case, tree)
        title = "Tao Browser · DevTools · " + case.lab.access.origin(secure=False)
        win = case.input.select(tree.children, lambda text: text.rstrip("/") == title, activate=False)
        until(lambda: case.input.port.foreground() == win.handle, "Native DevTools did not take focus", 4)
        check(tools.windows(case, tree) == {(win.handle, win.pid)}, "Unexpected DevTools window or owner")
        case.tool = win
        return {"window": redact((win.handle, win.pid)), "owned": True, "tree": tree.proof()}
    if phase == "close-window":
        case.input.focus(case.tool)
        case.input.key(case.tool, "Meta+w" if MAC else "Alt+F4")
        return {"nativeClose": True}
    if phase == "dismissed":
        tree = census(case)
        engine_lifetime.hold(case, tree)
        until(lambda: not tools.windows(case, tree), "The native DevTools window survived closure", 8)
        current = page(case, ctx, "opening", PAGES[:1])
        check(current["mount"] == case.opening["mount"], "Closing DevTools lost its inspected page")
        return {"page": current, "closed": True}
    if phase == "click-link":
        case.input.link_hover(ctx)
        case.input.page(ctx, 84, 131)
        return {"nativeClick": True, "target": "_blank"}
    if phase in ("child", "returned"):
        child = phase == "child"
        current = page(case, ctx, "child" if child else "opening", PAGES[:2])
        check((current["mount"] != case.opening["mount"]) == child, "The child replaced or lost its opener")
        return {"page": current, "tree": supervised(case)}
    if phase == "second":
        case.second = page(case, ctx, "next", PAGES)
        check(case.second["mount"] == case.opening["mount"] and case.second["frame"] > case.opening["frame"]
              and case.second["document"] > case.opening["document"], "Address navigation did not replace the document")
        return {"page": case.second, "tree": supervised(case)}
    if phase in ("original-reader", "snapshot"):
        return {"mode": phase, "arrivals": arrivals(case.lab, PAGES), "tree": supervised(case)}
    if phase == "reader-closed":
        current = page(case, ctx, "next", PAGES)
        check(current["mount"] == case.second["mount"] and current["document"] == case.second["document"],
              "The source reader replaced or reloaded its owner")
        return {"page": current, "tree": supervised(case)}
    if phase == "before-close":
        return recovery.closing(case)
    if phase == "closed":
        return {**recovery.released(case, ctx), **engine_lifetime.drained(case)}
    if phase == "receipts":
        result = recovery.receipts(case, ctx, pages=2, engines=1)
        return {**result, "relay": retirement(result, case.active.executions[0]), "arrivals": arrivals(case.lab, PAGES)}
    check(phase == "stopped", "Unexpected relay action")
    result = recovery.stopped(case)
    role(case)
    check(not runtime_roots(case.package), "A relay execution survived module disable")
    return {**result, "arrivals": arrivals(case.lab, PAGES)}
