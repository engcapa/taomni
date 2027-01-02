"""Receipts common to controlled lifecycle, public recovery and tool ownership."""
from __future__ import annotations

import hashlib
import os
import time
import uuid

from .monitor import engine_children, alive, discover, process_key, redact, sample, until
from .package import VERSION, check, obj, read


def view(ctx):
    result = ctx.session.execute("""
      const node = [...document.querySelectorAll('[data-testid=bv2-control]')]
        .find(x=>x.getClientRects().length);
      if (!node || !node.dataset.browserSession) return null;
      const n=node.dataset;
      return {session:n.browserSession, engine:n.engine, version:n.version,
        closed:Number(n.closedPages || 0), retired:Number(n.retiredEngines || 0),
        identities:node.querySelector('[data-testid=bv2-identity]')?.textContent.trim(),
        visible:!!node.querySelector('[data-testid=bv2-host-version]'),
        trouble:!!node.querySelector('[data-page-failure],[data-navigation-error]')};
    """)
    if not result:
        return None
    check(str(uuid.UUID(result["session"])) == result["session"], "Missing a stable host comparison")
    return result


def ready(ctx, version=VERSION["current"]):
    state = view(ctx)
    return state if state and state["version"] == version and state["engine"] == "ready" else None


def state_files(bundle):
    return read(bundle.preferences()), read(bundle.policy())


def identity_proof(bundle, count=1):
    profile = obj(bundle.preferences())["profile"]
    rows = profile["identities"]
    ids = {str(uuid.UUID(item["id"])) for item in rows}
    check(len(ids) == len(rows) == count and profile["defaultId"] in ids
          and all(item["enabled"] for item in rows), "Unexpected identities or permissions")
    return {"count": len(rows), "default": redact(profile["defaultId"]),
            "preferences": hashlib.sha256(read(bundle.preferences())).hexdigest()}


def capture(case, ctx, *, repeat=False, identities=1):
    tree = sample(case.package)
    panel = ready(ctx)
    check(panel and not panel["trouble"] and len(tree.roots) == 1,
          "Expected a healthy installed renderer and exactly one CEF owner")
    files = state_files(case.package)
    if repeat:
        previous = case.original
        check(previous.desktop == tree.desktop and previous.host != tree.host and not alive(previous.host)
              and set(previous.roots).isdisjoint(tree.roots)
              and set(previous.roles).isdisjoint(tree.roles)
              and case.first["session"] != panel["session"]
              and files == case.files, "The interrupted owner, preferences or lease was reused")
    else:
        case.original, case.first, case.files = tree, panel, files
    case.active, case.panel = tree, panel
    return {"tree": tree.proof(), "identity": identity_proof(case.package, identities), "session": redact(panel["session"])}


def interrupt(case):
    case.original.interrupt(case.package)
    return {"oldProcessesExited": True, "desktop": redact(process_key(case.original.desktop))}


def disconnected(case, ctx):
    from ..browser_public import observe
    previous = case.original
    def lost():
        row = observe(ctx)
        return row if row["error"] and not row["surfaces"] else None
    until(lost, "Loss of the native browser never reached the owning page", 12)
    # The standard host supervisor may restore its control transport. It
    # must not create a page or lease without an explicit new user action.
    end = time.monotonic() + 2
    while time.monotonic() < end:
        check(lost() and alive(previous.desktop) and not any(map(alive, previous.children)),
              "A browser surface recovered without explicit user input")
        current = discover(case.package)
        if current:
            check(current[0] == previous.desktop and current[1] != previous.host
                  and not engine_children(case.package, current), "Automatic navigation after a host interruption")
        time.sleep(.15)
    until(lambda: previous.released(keep_host=False), "Product did not reclaim the interrupted lease", 15)
    check(state_files(case.package) == case.files, "Preferences changed during host recovery")
    return {"automaticNavigation": False, "oldLeaseReleasedByApp": True, "reported": True}


def reconnected(case, ctx):
    def changed():
        state = ready(ctx)
        if not state or state["session"] == case.first["session"]:
            return None
        pair = discover(case.package)
        return pair if pair and pair[1] != case.original.host else None
    desktop, host = until(changed, "Explicit reconnect did not restore the verified host", 15)
    check(desktop == case.original.desktop and not engine_children(case.package, (desktop, host))
          and not os.path.lexists(case.package.marker) and state_files(case.package) == case.files,
          "Reconnecting control restored a page or selected another identity")
    return {"host": redact(process_key(host)), "retained": True, "navigated": False}


def closing(case):
    check(alive(case.active.host) and any(map(alive, case.active.children)),
          "Missing the last active page before close")
    case.deadline = time.monotonic() + 15
    return {"limitMs": 15000}


def released(case, ctx):
    from ..browser_public import observe
    tree = case.active
    def complete():
        row = observe(ctx)
        check(not row["error"], "Page was revoked or failed during ordinary close")
        return (row["tabs"] == 1 and row["empty"] and not row["surfaces"]
                and not row["lease"] and tree.released())
    until(complete, "Missing normal page, process or owner release",
          max(.01, case.deadline - time.monotonic()))
    check(time.monotonic() <= case.deadline and discover(case.package) == (tree.desktop, tree.host),
          "Normal release was slow or replaced the still-required host")
    return {"pageGone": True, "leaseGone": True, "hostStillRunning": True,
            "elapsedMs": round(1000 * (time.monotonic() - (case.deadline - 15)))}


def receipts(case, ctx, *, pages=1, engines=1):
    def confirmed():
        state = ready(ctx)
        if not state:
            return None
        check(state["session"] == case.panel["session"], "Changed host instance on orderly closure")
        return state if (state["closed"] == case.panel["closed"] + pages
                         and state["retired"] == case.panel["retired"] + engines) else None
    state = until(confirmed, "Missing the native page-close or final engine acknowledgement", 8)
    check(discover(case.package) == (case.active.desktop, case.active.host)
          and case.active.released() and state_files(case.package) == case.files,
          "Unstable host, release or preference proof")
    return {**case.active.normal_exit(case.package),
            "session": redact(state["session"]), "closed": state["closed"], "shutdown": state["retired"],
            "engine": state["engine"]}


def stopped(case):
    until(lambda: not alive(case.active.host), "The explicitly disabled host is still active", 15)
    check(alive(case.active.desktop) and not discover(case.package)
          and case.active.released(keep_host=False), "Host descendants survived disable")
    return {"hostExited": True, "desktopActive": True}
