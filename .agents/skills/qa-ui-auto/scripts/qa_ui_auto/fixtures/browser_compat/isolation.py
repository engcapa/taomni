"""Cross-window debugger owners, injected creation failure and revocation."""
from __future__ import annotations

from dataclasses import replace
import os
import time

from . import recovery
from .desktop import painted
from .desktop_input import Input
from .lab import Lab
from .monitor import alive, census, discover, engine_tree, redact, runtime_roots, sample, until
from .package import check, obj
from .tools import no_listener, windows


def plan(_):
    return ("detached", "magnolia", "main", "lilac", "two-readers", "original-reader",
            "delay-started", "late-discarded", "private", "private-window", "private-retired",
            "atlas", "adjacent", "!decline", "unavailable", "retried", "route-retired",
            "untouched", "locked", "unlocked", "after-lock", "!interrupt", "lost", "reconnected",
            "fresh", "agent", "disabled")


def prepare(case):
    check(case.package.record.get("failureProbes") is True, "Expected a QA build with the local refusal probe")
    Lab(case, secure=False, paths=("duet", "delayed", "secret", "atlas", "adjacent", "after-lock", "fresh"))
    Input(case)
    check(not case.input.port.clipboard(), "An empty disposable clipboard is required")
    case.handles = set()
    case.observed = set()


def detached(ctx):
    return ctx.session.execute("return !!document.querySelector('[data-testid=plugin-detached-window]')")


def listing(case, tree, count):
    current = windows(case, tree)
    check(len(current) == count and not case.input.port.clipboard(),
          "Unexpected visible debugger count or cross-window clipboard write")
    return current


def new_tool(case, tree, expected, *, console=None, private=False):
    io = case.input
    native = listing(case, tree, expected)
    check(case.handles < native and len(native - case.handles) == 1, "A debugger was replaced or reused")
    (handle, pid), = native - case.handles
    prefix = "Tao Browser · Private · DevTools · " if private else "Tao Browser · DevTools · "
    title = prefix + case.lab.access.origin(secure=False)
    until(lambda: any(h == handle and p == pid and t.rstrip("/") == title for h, p, t in io.port.windows()),
          "Missing an owned tool with a sanitized title")
    check(io.port.foreground() == handle, "The indicated debugger never received focus")
    if console:
        from .desktop_input import Window
        proc, = [p for p in tree.children if p.pid == pid]
        io.pinned[handle] = proc
        window = Window(handle, pid, next(t for h, p, t in io.port.windows() if h == handle and p == pid))
        io.click_label(window, "Console")
        other = "lilac" if console == "magnolia" else "magnolia"

        def label(words):
            text = "".join(word for word, _, _ in words)
            check(other not in text, "A same-origin page received the other window's log")
            return console in text

        io.text(window, find=label)
    case.handles = native
    case.observed.update(native)
    return dict(handles=sorted(redact(k) for k in native), checked=no_listener(tree),
                private=private, marker=console)


def no_old_tools(case):
    return all((h, p) not in case.observed for h, p, _ in case.input.port.windows())


def armed(case):
    root = case.package.home / "data"
    identities = obj(case.package.preferences())["profile"]["identities"]
    identity, = [item["id"] for item in identities if item["name"] == "Atlas"]
    cache = root / "engines" / identity / "cef" / identity
    check(cache.is_dir() and cache.resolve(strict=True) == cache and
          any(path == cache.parent.parent for path, _ in case.atlas.roots.values()),
          "Refusing to signal a debugger outside the isolated second identity")
    marker = cache / ".qa-decline-tool"
    with marker.open("xb") as file:
        file.write(b"deny")
    info = marker.stat()
    def cleanup():
        if os.path.lexists(marker):
            check(not marker.is_symlink() and os.path.samestat(info, marker.stat()) and
                  marker.read_bytes() == b"deny", "The controlled refusal file changed")
            marker.unlink()
    case.stack.callback(cleanup)
    case.disarm = cleanup
    return {"qaOnly": True, "identity": redact(identity)}


def expect_release(case, tree):
    until(lambda: tree.released() and not list(case.package.home.glob("data/volatile/*")),
          "The private engine or its disposable profile survived")
    current = sample(case.package)
    check(current.roots == case.base.roots and listing(case, current, 2) == case.pair,
          "Retiring the private page closed or replaced another owner")
    case.handles = case.pair
    return {"twoOriginalTools": True, "noPrivateProfile": True}


def delayed(case, ctx, phase):
    if phase == "delay-started":
        until(lambda: case.lab.count("delayed") == 1, "The delayed request never reached the origin")
        check(case.lab.seen("delayed", "ready") == 0, "The document completed before the cancellation")
        case.delayed = time.monotonic()
        return {"pending": True}
    until(lambda: time.monotonic() - case.delayed >= 3.25, "Missing cancellation interval", 5)
    check(not case.lab.seen("delayed", "ready") and case.lab.count("duet") == 2
          and listing(case, sample(case.package), 2) == case.pair,
          "A closed document produced late content or retargeted a tool")
    row = painted(case, ctx, "duet", number=2)
    check(row["mount"] == case.first["mount"], "Delayed work replaced the detached page")
    return {"sameDetachedPage": True, "lateObservers": 0}


def session(case, ctx, phase):
    lab = case.lab
    if phase == "locked":
        check(detached(ctx), "The lock must reach the original detached owner")
        until(lambda: not alive(case.base.host) and case.base.released(keep_host=False)
              and not runtime_roots(case.package) and no_old_tools(case),
              "Lock failed to retire both sender windows, profiles and tools", 18)
        case.locked = len(lab.rows)
        case.handles = set()
        return {"nativeOwners": 0, "cleared": True, "requests": case.locked}
    if phase == "unlocked":
        time.sleep(.8)
        check(no_old_tools(case) and not runtime_roots(case.package) and case.locked == len(lab.rows),
              "An unlock replayed a page without consent")
        return {"automaticNavigation": False}
    if phase == "after-lock":
        data = recovery.capture(case, ctx, identities=2)
        check(case.original.host != case.base.host and case.original.desktop == case.base.desktop,
              "Vault lock preserved a launch owner")
        data["tools"] = new_tool(case, case.original, 1)
        data["page"] = painted(case, ctx, "after-lock")
        return data
    if phase == "interrupt":
        return recovery.interrupt(case)
    if phase == "lost":
        result = recovery.disconnected(case, ctx)
        check(no_old_tools(case), "A debugger survived its host")
        case.handles = set()
        return result
    if phase == "reconnected":
        return recovery.reconnected(case, ctx)
    if phase == "fresh":
        result = recovery.capture(case, ctx, repeat=True, identities=2)
        result["page"] = painted(case, ctx, "fresh")
        result["tool"] = new_tool(case, case.active, 1)
        case.manual = len(lab.rows)
        return result
    if phase == "agent":
        current = sample(case.package)
        check(len(lab.rows) == case.manual and listing(case, current, 1) == case.handles
              and current.roots == case.active.roots, "The Agent altered the manual debugger or visited a URL")
        return dict(noAgentNavigation=True, checked=no_listener(current),
                    permissions=case.package.installed("current", None)["permissions"])
    check(phase == "disabled", "Unexpected comparison phase")
    until(lambda: not discover(case.package) and not any(map(alive, case.active.children))
          and no_old_tools(case), "Disable did not retire signed tools and the host", 15)
    check(alive(case.active.desktop) and not case.input.port.clipboard() and len(lab.rows) == case.manual,
          "Disable caused a clipboard write, navigation or desktop exit")
    return {"engineProcesses": 0, "visibleTools": 0, "desktopAlive": True}


def additional_owner(case, tree, *, private):
    check(tree.desktop == case.base.desktop and tree.host == case.base.host
          and case.base.roots.items() <= tree.roots.items()
          and all(path.parent.name != "volatile" for path, _ in case.base.roots.values()),
          "The original debugger owner was replaced")
    roots = {k: v for k, v in tree.roots.items() if k not in case.base.roots}
    roles = {k: v for k, v in tree.roles.items() if k not in case.base.roles}
    processes = [p for p in tree.children if alive(p) and engine_tree(case.package, p, tree.roots)[0] in roles]
    check(len(roots) == len(roles) == 1 and processes and
          all((path.parent.name == "volatile") == private for path, _ in roots.values()),
          "Missing a separate execution tree for the additional owner")
    return replace(tree, roots=roots, roles=roles, children=processes)


def retained_owner(case):
    # A POSIX owner outlives its execution marker during teardown. Do not
    # sample a half-removed lease as if it were a new, live execution. The
    # release and the full retained census share the original 18 s deadline.
    def retained():
        if not case.retiring.released():
            return None
        return census(case.package)

    return until(retained, "The routed debugger failed to release its complete execution tree", 18, .25)


def run(case, ctx, phase):
    if phase == "detached":
        check(detached(ctx), "Not in the original detached owner")
        case.first = painted(case, ctx, "duet")
        case.base = sample(case.package)
        return {"detached": case.first}
    if phase == "magnolia":
        return new_tool(case, sample(case.package), 1, console=phase)
    if phase == "main":
        check(not detached(ctx), "Expected the main window")
        row = painted(case, ctx, "duet", number=2)
        check(sample(case.package).roots == case.base.roots, "Two same-identity windows did not share the lease")
        return {"main": row}
    if phase == "lilac":
        result = new_tool(case, sample(case.package), 2, console=phase)
        case.pair = case.handles
        return result
    if phase in ("two-readers", "original-reader"):
        check(detached(ctx) == (phase == "original-reader") and case.lab.count("duet") == 2
              and listing(case, sample(case.package), 2) == case.pair,
              "The reader, clipboard or native tools crossed a window boundary")
        return {"independent": True, "requests": 2}
    if phase in ("delay-started", "late-discarded"):
        return delayed(case, ctx, phase)
    if phase == "private":
        row = painted(case, ctx, "secret", tabs=2, surfaces=2)
        tree = sample(case.package, instances=2)
        case.private = additional_owner(case, tree, private=True)
        return {"private": row, "lease": case.private.proof()}
    if phase == "private-window":
        return new_tool(case, sample(case.package, instances=2), 3, private=True)
    if phase == "private-retired":
        return expect_release(case, case.private)
    if phase == "atlas":
        result = painted(case, ctx, "atlas")
        case.atlas = sample(case.package, instances=2)
        return {"otherIdentity": result, "tree": case.atlas.proof()}
    if phase == "adjacent":
        case.sibling = painted(case, ctx, "adjacent", tabs=2, surfaces=2)
        return case.sibling
    if phase == "decline":
        return armed(case)
    if phase == "unavailable":
        case.disarm()
        check(listing(case, sample(case.package, instances=2), 2) == case.pair and
              case.lab.count("adjacent") == 1, "A failed open affected an existing debugger or navigated")
        return {"failedCleanly": True}
    if phase == "retried":
        check(painted(case, ctx, "adjacent", tabs=2, surfaces=2)["mount"] == case.sibling["mount"],
              "Retry replaced the original page")
        tree = sample(case.package, instances=2)
        check(tree.roots == case.atlas.roots and tree.roles.keys() == case.atlas.roles.keys(),
              "Retry replaced the routed debugger owner")
        case.retiring = additional_owner(case, tree, private=False)
        return new_tool(case, tree, 3)
    if phase in ("route-retired", "untouched"):
        current = retained_owner(case)
        check(current.desktop == case.base.desktop and current.host == case.base.host
              and current.roots == case.base.roots and listing(case, current, 2) == case.pair
              and all(not path.exists() for path in case.atlas.roles.keys() - current.roles.keys()),
              "The route switch retired the wrong owner or left a runtime tree")
        case.handles = case.pair
        return {"retained": current.proof(), "otherWindow": detached(ctx), "checked": no_listener(current)}
    return session(case, ctx, phase)
