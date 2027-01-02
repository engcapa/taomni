"""Signed upgrade, first-use, pending resume, link delivery and live backup."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import tempfile
import time
import zipfile

from . import recovery
from .desktop import painted
from .lab import Lab
from .lab_access import IP, PROXY, STUN
from .monitor import engine_children, WINDOWS, alive, discover, redact, sample, until
from .package import V2, VERSION, check, obj, ordinary, read
from .release import exchange

BEFORE, AFTER = ("legacy", "current") if WINDOWS else ("current", "upgrade")
ENTRY = "plugins/tao-browser/data/preferences.json"


def plan(_):
    return ("base", "!choose-custom", "!save-custom", "profiles", "upgraded",
            "no-navigation", "initial", "!corrupt", "blocked", "repaired",
            "no-navigation", "continued", "retired", "restarted", "repeat", "suspended", "forgotten", "backup", "mutated", "restored",
            "link-pending", "no-navigation", "no-navigation", "proxy", "retired",
            "no-navigation", "private", "retired", "no-navigation", "link-review",
            "linked-draft", "external", "retired", "disabled")


class Gather:
    async def start(self, lab):
        import asyncio
        from .rtc_relay import Server
        self.lab = lab
        self.current = True
        self.relay = False
        self.calibrate = None
        _, self.server = await asyncio.get_running_loop().create_datagram_endpoint(
            lambda: Server(self, STUN), local_addr=(IP, STUN))

    def config(self, key):
        return {"gather": f"stun:{IP}:{STUN}"}

    async def stop(self):
        self.server.transport.close()


def base_selector(descriptor):
    if not WINDOWS:
        check("migrationSource" not in descriptor and "legacy" not in descriptor["versions"],
              "A desktop comparison cannot use an unexpected V2 baseline")
        return '[data-engine="ready"][data-version="' + VERSION["current"] + '"]'
    check(descriptor.get("migrationSource") == V2 and descriptor.get("platform") == "windows-x86_64"
          and descriptor["versions"].get("legacy", {}).get("version") == VERSION["legacy"],
          "Missing the frozen Windows V2 settings contract")
    # 09d56900f control.ts accepts only blocked or ready. BrowserView.tsx
    # always renders bv2-gate for blocked. Its live panel has no data-engine
    # or data-version attributes until the separately verified V3 upgrade.
    return (':is([data-testid="plugin-tab-panel"][data-plugin-slug="tao-browser"]'
            '[data-plugin-version="0.1.0"] > .tb-settings):not([data-engine]):not([data-version])'
            ':not(:has([data-testid="bv2-gate"], [role="alert"]))'
            ':has([data-testid="bv2-identity"]:enabled)'
            ' fieldset:enabled [data-testid="bv2-proxy-mode"][data-value="none"]:enabled')


def prepare(case):
    check(not case.package.home.exists(), "Migration starts without an installed module")
    case.owner.values["compat_base_ready"] = base_selector(case.package.descriptor)
    for tag, name in (("base", BEFORE), ("next", AFTER)):
        for suffix in ("", "_signature"):
            case.owner.values["compat_" + tag + suffix] = case.owner.values["compat_" + name + suffix]
    lab = Lab(case, routes=True, service=Gather(), paths=("initial", "external", "repeat"))
    for key in ("proxy", "private"):
        lab.bind(key, secure=False)
    links = Path(case.stack.enter_context(tempfile.TemporaryDirectory(prefix="bv3-review-"))).resolve()
    (links / "review.md").write_text("[Open the test page](" + case.owner.values["compat_external"] + ")\n",
                                     encoding="utf-8")
    case.owner.values["compat_link_folder"] = str(links)
    case.journal = case.package.home / "data/resume-v1.json"
    case.primary = None
    case.wire = counts(case)
    case.saved = None


def counts(case):
    lab = case.lab
    lab.healthy()
    dns = os.getenv("TAOMNI_QA_BROWSER_DNS")
    # The Linux resolver is in this test's own network namespace. Hosts
    # file mappings on other platforms do not constitute DNS observations.
    lookups = sum(lab.token in line for line in Path(dns).read_text().splitlines()) if dns else None
    return dict(dns=lookups, requests=len(lab.rows), tunnels=len(lab.proxies.connects),
                bindings=lab.service.server.counts["binding"])


def policy(case):
    path = case.package.policy()
    return read(path) if os.path.lexists(path) else None


def preserve(case):
    case.wire = counts(case)
    case.saved = policy(case)


def idle(case):
    time.sleep(.45)
    pair = discover(case.package)
    check(pair and not engine_children(case.package, pair) and not os.path.lexists(case.package.marker),
          "A pending review created an engine or acquired its lease")
    current = counts(case)
    check(current == case.wire and policy(case) == case.saved,
          "Pending review admitted a request or persisted a confirmation")
    return dict(traffic=current, changed=False, engines=0)


def profiles(case):
    bundle = case.package
    result = recovery.identity_proof(bundle, 2)
    settings = obj(bundle.preferences())
    first, second = settings["profile"]["identities"]
    target = dict(mode="manual", kind="http", host="127.0.0.1", port=PROXY)
    check(first["id"] == settings["profile"]["defaultId"] and first["preferences"]["network"] == {"mode": "direct"}
          and second["name"] == "Atlas" and second["preferences"]["network"] == target
          and settings["custom"] == {second["id"]: target}, "Identity, endpoint or saved proxy reference changed")
    case.ids = first["id"], second["id"]
    return result


def original_control(case, ctx, phase):
    if WINDOWS:
        check(not ctx.session.execute("return !!document.querySelector('[data-testid=bv2-route-review]')"),
              "The original V2 host unexpectedly uses the new review protocol")
    else:
        ctx.session.find("[data-testid=bv2-route-review]")
        check(ctx.session.execute("return document.activeElement?.dataset.testid") == "bv2-route-cancel",
              "A modern fresh install must offer explicit cancellation")
        ctx.session.click("[data-testid=bv2-route-accept]")
    if phase == "choose-custom":
        ctx.session.find("[data-testid=bv2-proxy-edit]")
    else:
        ctx.session.wait_absent("[data-testid=bv2-proxy-editor]")
    return {"reviewed": not WINDOWS, "version": VERSION[BEFORE]}


def upgrade(case, ctx, phase):
    bundle = case.package
    if phase == "base":
        bundle.active = BEFORE
        case.original = until(lambda: discover(bundle), "No active baseline host")
        info = bundle.installed(BEFORE, None)
        control = '[data-testid="bv2-control"]' + base_selector(bundle.descriptor)
        ctx.session.find(control)
        if not WINDOWS:
            check(recovery.ready(ctx, VERSION[BEFORE]), "The initial desktop host is not ready")
        check(not engine_children(case.package, case.original) and policy(case) is None,
              "Fresh install acquired an engine or inherited policy")
        return dict(initial=info, v2=WINDOWS, gap=bundle.descriptor.get("migrationGap"))
    if phase in ("choose-custom", "save-custom"):
        return original_control(case, ctx, phase)
    if phase == "profiles":
        case.prefs = read(bundle.preferences())
        preserve(case)
        check(not WINDOWS or case.saved is None, "The V2 baseline cannot pre-accept V3 routes")
        return dict(profiles=profiles(case), before=VERSION[BEFORE])
    bundle.active = AFTER
    info = bundle.installed(AFTER, BEFORE)
    until(lambda: recovery.ready(ctx, VERSION[AFTER]), "The upgraded SDK did not report its installed version")
    pair = until(lambda: discover(bundle), "The replacement host is not installed")
    check(not alive(case.original[1]) and pair[0] == case.original[0]
          and read(bundle.preferences()) == case.prefs, "Upgrade changed the old identity data or kept its host")
    return dict(upgraded=info, profiles=profiles(case), cold=idle(case))


def interrupt_policy(case):
    bundle = case.package
    until(lambda: not alive(case.primary.host) and not discover(bundle)
          and not any(map(alive, case.primary.children)) and not os.path.lexists(bundle.marker),
          "Cannot exercise unreadable local settings while the module is active")
    file = bundle.policy()
    before = read(file)
    source = json.loads(before)
    check(source["schema"] == 1 and source["identities"][case.ids[0]]["acceptedNetworkPolicyVersion"] == 1,
          "Expected a real foreground approval")
    proof = ordinary(file)
    corrupt = json.dumps(dict(source, schema=999, sandboxPrompt="disabled")).encode("utf-8")
    exchange(file, before, corrupt, (proof.st_dev, proof.st_ino))
    case.resume = read(case.journal)
    preserve(case)
    case.primary = None
    return {"corruption": "unknown-schema-and-prompt", "checkpoint": hashlib.sha256(case.resume).hexdigest()}


def backup(case, ctx):
    from ...module_backup_observation import wait_manual_job
    from ...module_restore_observation import generation
    bundle = case.package
    profile = bundle.profile
    case.generation = generation(profile)
    job_id, job = wait_manual_job(ctx, profile, set())
    path = Path(job["localPath"])
    ordinary(path)
    check(path.is_relative_to(profile), "Backup is outside this run")
    case.portable = read(bundle.preferences())
    with zipfile.ZipFile(path) as archive:
        names = archive.namelist()
        manifest = json.loads(archive.read("manifest.json"))
        data = [row for row in manifest["pluginDatasets"] if row["slug"] == "tao-browser"]
        check(len(names) == len(set(names)) and len(data) == 1
              and data[0]["files"] == [{"path": "preferences.json", "kind": "file"}]
              and data[0]["profileGeneration"] == case.generation
              and [n for n in names if n.startswith("plugins/tao-browser/")] == [ENTRY]
              and archive.read(ENTRY) == case.portable
              and all(not n.endswith(("local-policy-v1.json", "resume-v1.json", "site-denials-v1.json"))
                      for n in names),
              "Portable backup includes local state or omits the original identity settings")
    case.owner.values.update(compat_job=job_id, compat_archive=path.name)
    case.pointer = read(bundle.home / "active.json")
    case.original = discover(bundle)
    return dict(job=redact(job_id), generation=redact(case.generation), files=[ENTRY])


def restored(case, ctx):
    from ...module_restore_observation import generation
    bundle = case.package
    next_id = generation(bundle.profile)
    receipt = getattr(ctx.session, "restore_relaunch_observation", {})
    check(receipt.get("passed") is True and receipt["manual_launch"] is False
          and not alive(case.original[0]) and not alive(case.original[1])
          and next_id != case.generation and read(bundle.preferences()) == case.portable
          and read(bundle.home / "active.json") == case.pointer and case.saved == policy(case),
          "The real restore did not replace data, advance ownership and preserve code and local settings")
    return dict(generation=redact(next_id), identities=profiles(case), selection="unchanged")


def opened(case, ctx, phase):
    key = {"continued": "initial", "repeat": "repeat"}.get(phase, phase)
    route = "http" if key == "proxy" else "direct"
    page = painted(case, ctx, key, number=2 if phase == "continued" else 1, route=route,
                   tabs=2 if key in ("private", "external") else 1, lease=key != "private")
    case.primary = sample(case.package)
    until(lambda: counts(case)["bindings"] > case.wire["bindings"],
          "The allowed comparison page did not gather real STUN candidates")
    current = policy(case)
    entries = json.loads(current)["identities"]
    if key == "private":
        check(current == case.saved and read(case.journal) == case.private_journal,
              "A private page persisted policy or a recovery address")
    else:
        entry = entries[case.ids[int(key == "proxy")]]
        required = "proxy" if key == "proxy" else "direct"
        check(entry["acceptedNetworkPolicyVersion"] == 1 and required in entry["acceptedRiskClasses"],
              "Missing confirmed risk class for the selected identity")
        if key in ("initial", "repeat"):
            def matched():
                if not case.journal.exists():
                    return False
                return obj(case.journal)["sites"] == {case.ids[0]: case.owner.values["compat_" + key]}
            until(matched, "The successful foreground GET did not produce its exact continuation")
        if key in ("external", "repeat"):
            check(current == case.saved, "An accepted route was confirmed implicitly a second time")
    return dict(page=page, census=case.primary.proof(), traffic=counts(case))


def run(case, ctx, phase):
    if phase in ("base", "choose-custom", "save-custom", "profiles", "upgraded"):
        return upgrade(case, ctx, phase)
    bundle = case.package
    if phase == "corrupt":
        return interrupt_policy(case)
    if phase == "blocked":
        check(read(case.journal) == case.resume, "A damaged policy consumed the pending GET")
        return idle(case)
    if phase == "repaired":
        fresh = obj(bundle.policy())
        check(fresh["schema"] == 1 and fresh["identities"] == {} and fresh["sandboxPrompt"] == "always"
              and read(case.journal) == case.resume, "Repair granted access or deleted the pending GET")
        preserve(case)
        return idle(case)
    if phase == "suspended":
        until(lambda: not alive(case.primary.host) and case.primary.released(keep_host=False),
              "Stopping the host did not retire the engine")
        check(obj(case.journal)["sites"] == {case.ids[0]: case.owner.values["compat_repeat"]},
              "Stopping the host lost or substituted the pending GET")
        case.primary = None
        preserve(case)
        return {"host": "stopped", "pending": 1}
    if phase == "forgotten":
        check(obj(case.journal)["sites"] == {}, "The removed address survived on disk")
        return idle(case)
    if phase == "backup":
        return backup(case, ctx)
    if phase == "mutated":
        check(read(bundle.preferences()) != case.portable, "Expected an independent portable edit before restore")
        preserve(case)
        return {"edited": True}
    if phase == "restored":
        return restored(case, ctx)
    if phase in ("no-navigation", "link-pending", "linked-draft", "restarted"):
        if phase == "link-pending":
            until(lambda: ctx.session.execute('return document.body.innerText.includes("Review the saved route in Settings")'),
                  "The external caller did not receive the required review and retry message")
        if phase == "linked-draft":
            def matching():
                return ctx.session.execute("""
                  return [...document.querySelectorAll('[data-testid=bv2-address]')]
                    .filter(x=>x.getClientRects().length).map(x=>x.value);
                """) == [case.owner.values["compat_external"]]
            until(matching, "The explicit retry did not reach the exact original destination draft")
        if phase == "restarted":
            pair = discover(bundle)
            check(pair and pair[0] != case.old_desktop and not alive(case.old_desktop),
                  "The desktop did not restart with the confirmed profile")
        return idle(case)
    if phase == "link-review":
        check(policy(case) != case.saved and case.ids[0] in obj(bundle.policy())["identities"],
              "Reviewing the saved route did not record the foreground decision")
        case.saved = policy(case)
        return idle(case)
    if phase == "retired":
        until(lambda: case.primary.released() and not case.lab.proxies.routes,
              "The comparison page did not release its process tree and network resources", 15)
        case.old_desktop = case.primary.desktop
        case.primary = None
        case.private_journal = read(case.journal)
        check(not obj(case.journal)["sites"], "Explicit close retained a recovery address")
        preserve(case)
        return dict(engines=0, activeTunnels=0, traffic=case.wire)
    if phase == "disabled":
        until(lambda: discover(bundle) is None, "The installed browser host survived disable")
        return {"host": "retired", "profiles": profiles(case)}
    return opened(case, ctx, phase)
