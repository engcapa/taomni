"""Release-configured host recovery and the signed A-B-A installer exercise."""
from __future__ import annotations

import os

from . import recovery
from .monitor import engine_children, alive, discover, process_key, redact, until
from .package import VERSION, check, obj, ordinary, read


def plan(number):
    if number == 12:
        return ("installed-a", "forbidden", "painted", "!interrupt", "lost", "reconnected", "repainted",
                "before-close", "closed", "receipts", "stopped")
    return ("installed-a", "retained-a", "upgraded-b", "restarted-b", "refused-downgrade",
            "!damage-previous", "refused-rollback", "!restore-previous", "rolled-back",
            "restarted-a", "retained-uninstall")


def prepare(case):
    check(case.package.release and not os.path.lexists(case.package.home),
          "An installer case cannot start from a staged installation")
    case.mutation = None
    case.previous = None
    case.version = None
    if case.number == 12:
        from ..browser_public import SITES
        case.owner.values["compat_public"] = SITES["bing"]


def active(case, ctx, key, previous, *, restart=False):
    package = case.package
    info = package.installed(key, previous)
    panel = until(lambda: recovery.ready(ctx, VERSION[key]), "Wrong live host or unavailable engine")
    pair = until(lambda: discover(package, key), "Could not confirm the installed host executable")
    check(not os.path.lexists(package.marker) and not engine_children(case.package, pair),
          "The installer or preferences started a page process")
    if case.previous:
        desktop, host = case.previous
        if restart:
            check(pair[0] != desktop and not alive(desktop), "The desktop did not restart")
        else:
            check(pair[0] == desktop, "Live upgrade or refusal restarted the desktop")
        if key != case.version or restart:
            check(pair[1] != host and not alive(host), "An old host survived its replacement")
    case.previous = pair
    case.version = key
    info.update(host=redact(process_key(pair[1])), desktop=redact(process_key(pair[0])),
                session=redact(panel["session"]), engine=panel["engine"])
    return info


def verify_prefs(case):
    check(read(case.package.preferences()) == case.prefs and not os.path.lexists(case.package.marker),
          "Unexpected migration, data loss or engine launch")
    return recovery.identity_proof(case.package, 2)


def exchange(file, expected, replacement, expected_key):
    # Never follow an alias or alter a replacement version, an unrelated
    # profile or a different mutation after a failed assertion.
    info = ordinary(file)
    check((info.st_dev, info.st_ino) == expected_key and info.st_size == len(expected),
          "QA corruption target was replaced")
    with file.open("r+b") as stream:
        current = os.fstat(stream.fileno())
        check(os.path.samestat(current, info) and current.st_nlink == 1 and stream.read() == expected,
              "QA corruption target is no longer the verified ordinary file")
        stream.seek(0)
        stream.write(replacement)
        stream.truncate()
        stream.flush()
        os.fsync(stream.fileno())
    check(read(file) == replacement, "Version-tree change was not durable")


def restore(case):
    if case.mutation is None:
        return
    file, original, changed, key = case.mutation
    exchange(file, changed, original, key)
    case.mutation = None


def damage(case):
    bundle = case.package
    check(case.number in (7, 13) and case.mutation is None and not discover(bundle)
          and bundle.profile.name == "com.taomni.app.qa", "Only the stopped QA target can be changed")
    if case.number == 13:
        bundle.installed("upgrade", "current")
    else:
        bundle.installed("current", None)
    target = ".taomni-trust/signature.minisig" if case.number == 7 else "cef-index.json"
    file = bundle.directory("current") / target
    info = ordinary(file)
    key = info.st_dev, info.st_ino
    raw = read(file)
    expected = bundle.stage / ("current/browser.minisig" if case.number == 7 else target)
    check(raw.strip() == read(expected).strip(), "Unexpected comparison target")
    # One byte of the detached signature, or the retained index in the
    # independent rollback case. Always restore the exact same inode.
    offset = raw.index(b"\n") + 24 if case.number == 7 else 0
    changed = raw[:offset] + (b"A" if raw[offset] != 65 else b"B") + raw[offset+1:]
    exchange(file, raw, changed, key)
    case.mutation = file, raw, changed, key
    case.stack.callback(restore, case)
    return {"version": VERSION["current"], "mutatedBytes": 1}


def lifecycle(case, ctx, phase):
    bundle = case.package
    if phase == "damage-previous":
        return damage(case)
    if phase == "restore-previous":
        check(case.mutation, "Missing the refusal target")
        restore(case)
        return bundle.installed("upgrade", "current")
    if phase == "retained-uninstall":
        pointer = obj(bundle.home / "active.json")
        check(pointer["activeVersion"] is None and pointer["previousVersion"] == VERSION["current"]
              and pointer["uninstalled"]["name"] == "Tao Browser (isolated QA)"
              and not any(os.path.lexists(bundle.home / p) for p in ["versions", "runtime"])
              and not alive(case.previous[1]) and alive(case.previous[0])
              and not discover(bundle) and not discover(bundle, "upgrade"), "Incomplete retained uninstall")
        return {"identity": verify_prefs(case), "removed": True}
    new = phase in ("upgraded-b", "restarted-b", "refused-downgrade", "refused-rollback")
    name = "upgrade" if new else "current"
    previous = "current" if new else ("upgrade" if phase != "retained-a" else None)
    if phase == "refused-rollback":
        check(case.mutation and read(case.mutation[0]) == case.mutation[2],
              "Rollback did not encounter the damaged target")
    result = active(case, ctx, name, previous, restart=phase.startswith("restarted-"))
    if phase == "retained-a":
        case.prefs = read(bundle.preferences())
        check([i["name"] for i in obj(bundle.preferences())["profile"]["identities"]] == ["Default", "Atlas"],
              "The settings form did not persist the second identity")
    result["identity"] = verify_prefs(case)
    return result


def run(case, ctx, phase):
    if phase == "installed-a":
        return active(case, ctx, "current", None)
    if case.number == 13:
        return lifecycle(case, ctx, phase)
    if phase == "forbidden":
        from ..browser_public import observe
        row = observe(ctx)
        check(not row["lease"] and not row["surfaces"] and row["error"]
              and not engine_children(case.package, case.previous), "Forbidden loopback triggered a navigation")
        return {"admitted": False}
    if phase in ("painted", "repainted"):
        from ..browser_public import visit
        repeat = phase == "repainted"
        doc = visit(ctx, "bing", repeat=repeat)
        check(doc["passed"], "Missing uninterrupted Bing HTTPS content in the signed workspace")
        if repeat:
            check(case.mount != doc["mount"], "The old surface carried over to the replacement")
        case.mount = doc["mount"]
        return {**recovery.capture(case, ctx, repeat=repeat),
                "document": {k: doc[k] for k in ("origin", "frame", "detail", "colors", "document", "seconds")}}
    handlers = {"lost": recovery.disconnected, "reconnected": recovery.reconnected,
                "closed": recovery.released, "receipts": recovery.receipts}
    if phase in handlers:
        return handlers[phase](case, ctx)
    return {"interrupt": recovery.interrupt, "before-close": recovery.closing, "stopped": recovery.stopped}[phase](case)
