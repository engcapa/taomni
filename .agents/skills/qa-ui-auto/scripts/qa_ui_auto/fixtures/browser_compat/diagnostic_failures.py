"""Failure and cleanup injections restricted to byte-verified, disposable test owners."""
from __future__ import annotations

import os

from . import recovery, release
from .monitor import engine_children, alive, classify, discover, runtime_roots, until
from .package import check, obj, ordinary, read

PLAN = ("initial", "retained", "!refuse-sandbox", "!bind", "!ordinary", "sandbox-failed",
        "!bind", "!ordinary", "seeded", "released", "disabled", "!bad-signature", "signature-refused",
        "!restore-signature", "restored", "!bind", "!confirm-off", "blank", "!interrupt-child", "interrupted",
        "!bind", "!confirm-off", "blank", "!occupy", "quarantined", "still-quarantined",
        "!release-directory", "cleaned", "new-version", "rolled-back", "restarted", "retained",
        "!bind", "!confirm-off", "blank", "!visit-local", "recovered", "retired", "original-intact")


def arm(case):
    check(not runtime_roots(case.package) and not case.lab.rows and discover(case.package),
          "Only an idle signed browser may be targeted")
    base = case.package.home / "data" / "cef"
    base.mkdir(mode=0o700, exist_ok=True)
    check(base.resolve(strict=True) == base, "No direct test profile directory")
    marker = base / ".qa-refuse-sandbox"
    with marker.open("xb") as stream:
        stream.write(case.lab.token.encode())
    case.probe = ordinary(marker)
    return dict(ordinaryOnly=True)


def refused(case):
    marker = case.package.home / "data/cef/.qa-refused-sandbox"
    until(lambda: marker.exists() and not runtime_roots(case.package) and not engine_children(case.package, discover(case.package)),
          "Missing one-shot refusal or a browser survived the sandbox failure", 20)
    check(os.path.samestat(case.probe, ordinary(marker)) and read(marker) == case.lab.token.encode()
          and not case.lab.rows and not case.lab.proxies.connects and not case.temporary,
          "A failed ordinary initialization retried or reached a page")
    marker.unlink()
    return dict(probeConsumed=True, activeChildren=0, directFallback=False, unsandboxedFallback=False)


def interrupt(case):
    tree = case.live
    check(discover(case.package) == (tree.desktop, tree.host) and len(tree.roots) == 1
          and case.temp in case.temporary and case.temp.parent.name == "volatile",
          "Expected exactly one temporary QA engine")
    targets = [p for p in tree.children if alive(p) and classify(p.cmdline()) == "renderer"]
    check(targets and all(tree.host in item.parents() for item in targets), "No verified diagnostic renderer")
    for item in targets:
        if alive(item):
            item.kill()
    return dict(verifiedRenderers=len(targets))


def occupancy(case):
    check(case.temp.resolve(strict=True) == case.temp and case.temp in case.temporary
          and case.temp.parent.name == "volatile" and case.window, "Temporary engine ownership changed")
    item = case.temp / ".held-by-comparison"
    handle = case.stack.enter_context(item.open("xb"))
    handle.write(case.lab.token.encode())
    handle.flush()
    case.held = (handle, item, ordinary(item))
    case.proof = read(case.temp / ".temporary-owner.json", 1024)
    return dict(occupied=True)


def quarantined(case):
    handle, item, info = case.held
    proof = case.temp / ".closed-owner.json"
    until(lambda: case.live.released() and proof.exists(), "The isolated directory or process was not retired", 20)
    check(not handle.closed and os.path.samestat(ordinary(item), info) and read(item) == case.lab.token.encode()
          and read(proof, 1024) == case.proof and not runtime_roots(case.package)
          and recovery.state_files(case.package) == case.saved,
          "Cleanup erased a locked or unverified directory")
    return dict(exited=True, locked=True, reused=False, proofRetained=True)


def run(case, ctx, phase):
    check(case.number == 7 and case.package.record["failureProbes"], "Missing controlled fault eligibility")
    bundle = case.package
    if phase == "refuse-sandbox":
        return arm(case)
    if phase == "sandbox-failed":
        return refused(case)
    if phase == "seeded":
        from .diagnostic import normal
        result = normal(case, ctx, "ordinary")
        case.saved = recovery.state_files(bundle)
        return result
    if phase in ("disabled", "signature-refused"):
        until(lambda: not discover(bundle) and not runtime_roots(bundle), "An untrusted or disabled host is live", 15)
        if phase == "signature-refused":
            check(read(case.mutation[0]) == case.mutation[2] and not case.lab.count("failed")
                  and recovery.state_files(bundle) == case.saved, "Unexpected replacement or fallback")
        return dict(hosts=0, activeLeases=0, modified=bool(case.mutation))
    if phase == "bad-signature":
        return release.damage(case)
    if phase == "restore-signature":
        check(case.mutation and not discover(bundle), "No stopped comparison signature to restore")
        release.restore(case)
        return bundle.installed("current", None)
    if phase in ("restored", "new-version", "rolled-back", "restarted"):
        active = "upgrade" if phase == "new-version" else "current"
        previous = None if phase == "restored" else ("current" if active == "upgrade" else "upgrade")
        result = release.active(case, ctx, active, previous, restart=phase == "restarted")
        check(recovery.state_files(bundle) == case.saved, "Upgrade or rollback changed the original identity")
        return result
    if phase == "interrupt-child":
        return interrupt(case)
    if phase == "interrupted":
        until(lambda: case.live.released() and not os.path.lexists(case.temp) and not runtime_roots(bundle),
              "Diagnostic crash left a live or unidentified tree", 25)
        check(discover(bundle)[1] == case.live.host and recovery.state_files(bundle) == case.saved,
              "The crash changed the ordinary installation or identity")
        case.window = case.live = None
        return dict(retired=True, ownerUnchanged=True)
    if phase == "occupy":
        return occupancy(case)
    if phase in ("quarantined", "still-quarantined"):
        return quarantined(case)
    if phase == "release-directory":
        quarantined(case)
        handle, owned, info = case.held
        handle.close()
        check(os.path.samestat(ordinary(owned), info), "Unexpected directory occupant")
        owned.unlink()
        return dict(released=True)
    if phase == "cleaned":
        check(not os.path.lexists(case.temp) and not runtime_roots(bundle), "The exact retired profile was not cleaned")
        case.window = case.live = None
        return dict(retired=True, occupied=False)
    check(phase == "original-intact" and len(case.temporary) == 3 and not any(map(os.path.lexists, case.temporary))
          and not case.lab.count("failed") and recovery.state_files(bundle) == case.saved
          and obj(bundle.policy())["sandboxPrompt"] == "askEachLaunch"
          and case.answers.count("confirm-off") == len(case.temporary),
          "The old authorization or a temporary directory was reused")
    return dict(temporary=3, launches=3, grantsRetained=0, persistentIdentity="unchanged")
