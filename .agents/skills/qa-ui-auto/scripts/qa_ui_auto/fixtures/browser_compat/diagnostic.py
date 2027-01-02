"""Per-window native consent, real isolation evidence and teardown."""
from __future__ import annotations

import os

from . import diagnostic_failures as fault, native_consent as dialog, recovery
from .desktop import painted
from .desktop_input import Input
from .lab import Lab
from .monitor import engine_children, discover, redact, runtime_roots, sample, until
from .package import check, obj

WINDOWS = ("initial", "detached", "synchronized", "!bind", "!decline", "cancelled",
           "!bind", "!ordinary", "normal", "reused", "released",
           "!bind", "!proxy-ordinary", "partner", "released",
           "!bind", "!cancel-start", "cancelled", "!bind", "!ordinary", "private", "released",
           "unauthorized", "!bind", "!choose-off", "!cancel-final", "cancelled",
           "!bind", "!choose-off", "!confirm-off", "blank", "!visit-local", "diagnostic",
           "!end-window", "retired", "!bind", "!expire", "cancelled",
           "!bind", "!confirm-off", "blank", "!visit-local", "reopened", "retired",
           "!bind", "!close-parent", "orphan-cancelled", "retained", "always", "automatic", "released")


def plan(number):
    return WINDOWS if number == 6 else fault.PLAN


def prepare(case):
    lab = Lab(case, secure=False, routes=True,
              paths=("normal", "reused", "partner", "private", "automatic", "forbidden", "ordinary", "failed",
                     "diagnostic", "reopened", "recovered"))
    lab.options = {name: {"checkProfile": True} for name in lab.paths}
    dialog.authorized(case)
    Input(case)
    case.parent = case.detached = case.live = case.window = case.mutation = case.previous = None
    case.answers = []
    case.temporary = set()
    case.version = "current"
    case.bound = None
    if case.number == 7:
        check(case.package.record.get("failureProbes") is True, "Missing the signed failure qualification")


def policy(case, mode):
    from ...module_restore_observation import generation
    current = generation(case.package.profile)
    data = obj(case.package.policy())
    check(data.keys() == {"schema", "revision", "sandboxPrompt", "identities"}
          and data["schema"] == 1 and data["sandboxPrompt"] == mode
          and all(rule.keys() == {"acceptedNetworkPolicyVersion", "acceptedRiskClasses", "routeFingerprint",
                                  "profileGeneration"}
                  and rule["profileGeneration"] == current
                  and rule["acceptedNetworkPolicyVersion"] == 1
                  and rule["acceptedRiskClasses"] and set(rule["acceptedRiskClasses"]) <= {"direct", "proxy"}
                  and len(rule["routeFingerprint"]) == 64
                  and all(c in "0123456789abcdef" for c in rule["routeFingerprint"])
                  for rule in data["identities"].values()), "Unexpected local preference, token or grant")
    return dict(sandboxPrompt=mode, revision=data["revision"], reviewed=len(data["identities"]))


def capability(case, ctx):
    config = ctx.session.execute("""
      const button = document.querySelector('[data-testid=bv2-diagnostic-start]');
      const status = document.querySelector('[data-testid=bv2-diagnostic-capability]');
      if (!button || !status) return null;
      return {enabled: !button.disabled, text: status.innerText};
    """)
    check(config and config["text"], "The platform did not display diagnostic availability")
    if not config["enabled"]:
        check("Unavailable" in config["text"] or "Unsupported" in config["text"]
              or "Denied" in config["text"] or "Unknown" in config["text"],
              "Disabled diagnostics require a reason")
        case.record("capability", {"gap": "no-verified-diagnostic-on-this-platform", "disabled": True})
    return config["enabled"]


def no_grant(case, ctx):
    # Rejection tests only. No token or real credentials enter this call.
    ctx.session.execute("""
      const invoke = window.__TAURI_INTERNALS__.invoke;
      const id = crypto.randomUUID();
      window.qaBrowserUnauthorized = null;
      Promise.allSettled([
        invoke("core_web_link", {request:{op:"openBrowser", token:id, diagnostic:true}}),
        invoke("core_browser_page", {request:{intent:"diagnostic", requestId:id, grant:true,
          identityId:"private", hostInstance:id, revision:0, routeRevision:0, address:"about:blank"}}),
        invoke("core_browser_page", {request:{intent:"diagnostic", requestId:id, language:"en",
          identityId:"private", hostInstance:id, revision:0, routeRevision:0, noSandbox:true}})
      ]).then(results => {window.qaBrowserUnauthorized=results.map(item => item.status)});
    """)
    states = until(lambda: ctx.session.execute("return window.qaBrowserUnauthorized"),
                   "No external-link rejection evidence", 6)
    check(states == ["rejected"]*3 and not runtime_roots(case.package) and not case.lab.count("forbidden"),
          "An external request or unauthorized payload created a diagnostic")
    return dict(externalLinkRejected=True, rejectedDecisions=2)


def quiet(case, *, orphan=False):
    pair = discover(case.package)
    check(pair and len(case.lab.rows) == case.at_start and case.before == runtime_roots(case.package)
          and not engine_children(case.package, pair) and not case.lab.proxies.tunnels
          and recovery.state_files(case.package) == case.bound,
          "A closed or stale question created a new launch, preference or request")
    if orphan:
        check(all(h != case.detached for h, _, _ in case.input.port.windows()),
              "The stale decision outlived its detached owner")
    return dict(consumed=False, requests=0, newProcesses=0, orphan=orphan)


def normal(case, ctx, key):
    path = "socks" if key == "partner" else "direct"
    same = key in ("reused", "automatic")
    content = painted(case, ctx, key, route=path, tabs=2 if key in ("reused", "private") else 1,
                      surfaces=2 if key == "reused" else 1)
    case.lab.wait(key, "same" if same else "different")
    case.lab.wait(key, "loaded")
    tree = sample(case.package)
    if key == "reused":
        check(tree.roots == case.live.roots and tree.roles.keys() == case.live.roles.keys(),
              "A new tab did not reuse the same sandboxed owner")
    if key == "partner":
        check("socks" in case.lab.proxies.connects and case.lab.proxies.tunnels, "The proxy identity used a direct path")
    if key == "private":
        case.temp, = [path for path, _ in tree.roots.values() if path.parent.name == "volatile"]
        check(case.temp not in case.temporary, "A private page inherited a diagnostic profile")
        case.temporary.add(case.temp)
    case.live = tree
    return dict(content=content, tree=tree.proof(), verified="sandbox")


def released(case):
    until(lambda: case.live.released() and not runtime_roots(case.package) and not case.lab.proxies.tunnels
          and not any(os.path.lexists(path) for path in case.temporary),
          "The old sandboxed user process or lease survived closure", 20)
    evidence = case.live.normal_exit(case.package)
    case.live = None
    return dict(leases=0, engines=0, temporary=0, **evidence)


def blank(case, ctx):
    check(case.answers[-1:] == ["confirm-off"] and not case.before,
          "Missing last-step native authorization for a blank window")
    case.live = sample(case.package, diagnostic=True)
    case.temp, = [path for path, _ in case.live.roots.values() if path.parent.name == "volatile"]
    receipt = obj(case.temp / ".temporary-owner.json")
    check(receipt["launch"] == case.temp.name and case.temp not in case.temporary
          and not case.lab.proxies.tunnels and len(case.lab.rows) == case.at_start
          and recovery.state_files(case.package) == case.bound, "The new engine inherited earlier state or a URL")
    check(not any((case.temp / "cef" / name).exists() for name in
                  ("preferences.json", "local-policy-v1.json", "site-denials-v1.json", "downloads-v1.json")),
          "Application records leaked into a temporary browser")
    case.temporary.add(case.temp)
    case.window = case.input.select(case.live.children, lambda title: title == dialog.TITLE)
    evidence = until(lambda: dialog.warning(case, True), "Missing permanent warning or blank diagnostic surface", 9)
    check(len(case.lab.rows) == case.at_start and not case.lab.count("forbidden"),
          "The original destination was loaded before explicit address entry")
    return dict(process=case.live.proof(), temporary=redact(case.temp.name), warning=evidence)


def visited(case, key):
    lab = case.lab
    for event in ("ready", "bridge-absent", "different", "loaded"):
        lab.wait(key, event)
    check(not lab.seen(key, "same") and not lab.count("forbidden") and lab.count(key, "direct") == 1
          and recovery.state_files(case.package) == case.bound and sample(case.package, diagnostic=True).roots == case.live.roots,
          "A diagnostic shared normal cookies, credentials, storage or approval state")
    return dict(isolated=True, visible=until(lambda: dialog.warning(case, False),
                                          "The warning was obscured after navigation", 5))


def retired(case):
    until(lambda: case.live.released() and not os.path.lexists(case.temp) and not runtime_roots(case.package)
          and all(h != case.window.handle for h, _, _ in case.input.port.windows()),
          "Missing confirmed process, window and temporary-profile retirement", 25)
    check(case.bound == recovery.state_files(case.package), "Diagnostics changed ordinary identity settings")
    evidence = case.live.normal_exit(case.package)
    case.window = case.live = None
    return dict(cleaned=True, liveProcesses=0, retainedIdentity=True, **evidence)


def run(case, ctx, phase):
    dialog.authorized(case)
    if phase == "initial":
        case.available = capability(case, ctx)
        check(not runtime_roots(case.package) and not case.lab.rows, "A page ran before first consent")
        return dict(available=case.available, ordinaryDefault=True, installations=1)
    if phase == "detached":
        case.detached = case.input.desktop(ctx).handle
        return policy(case, "askEachLaunch")
    if phase == "synchronized":
        check(case.input.desktop(ctx).handle != case.detached, "Both observers use the same application window")
        return policy(case, "askEachLaunch")
    if phase == "bind":
        case.bound = recovery.state_files(case.package)
        return dialog.bind(case, ctx)
    if phase in dialog.ACTIONS or phase == "proxy-ordinary":
        return dialog.answer(case, phase.removeprefix("proxy-"), fixed=phase.startswith("proxy-"))
    if phase in ("cancelled", "orphan-cancelled"):
        return quiet(case, orphan=phase == "orphan-cancelled")
    if phase in ("normal", "partner", "reused", "private", "automatic"):
        return normal(case, ctx, phase)
    if phase == "released":
        return released(case)
    if phase == "unauthorized":
        return no_grant(case, ctx)
    if phase == "blank":
        return blank(case, ctx)
    if phase == "visit-local":
        key = ("diagnostic" if not case.lab.count("diagnostic") else "reopened") if case.number == 6 else "recovered"
        return dialog.type_local(case, key)
    if phase in ("diagnostic", "reopened", "recovered"):
        return visited(case, phase)
    if phase == "end-window":
        device = case.input
        device.focus(case.window)
        _, _, width, height = device.port.rect(case.window)
        device.button(case.window, width-60, 26)
        return dict(pressed=True)
    if phase == "retired":
        return retired(case)
    if phase in ("retained", "always"):
        return policy(case, "always" if phase == "always" else "askEachLaunch")
    return fault.run(case, ctx, phase)
