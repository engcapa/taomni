"""Fixed Browser and native QA observations for the Core-only cutover."""
from __future__ import annotations

import json
import os
from pathlib import Path

from .browser_core_contract import inspect_windows_package
from .browser_core_linux import inspect_linux_package, observe_linux_core
from .browser_core_windows import observe_core
from .browser_upgrade_observation import candidate_windows
from .fixtures.browser_core_only import ORIGINS, Scope, require_scope, retained_marker
from .module_signed_observation import invoke
from .steps import StepError

WINDOW_ID = "b420028f-f145-458e-9292-6acdd7dd1843"
CONTROL = "browser_qa_unregistered_control"
# The old side tab was transient Zustand state, never an application storage key.
# Exercise that stale value as history metadata beside both real detached URLs.
# The historical preview actor, unlike the native renderer, had a stored group.
LABEL = f"browser-{WINDOW_ID}"
PREVIEW_GROUP = json.dumps({
    "revision": 7, "epochCounter": 3, "activeWindow": LABEL, "leases": {},
    "groups": {LABEL: {"id": "qa-previous", "windowLabel": LABEL, "activeTabId": None, "tabs": []}},
}, separators=(",", ":"))


def _options(scope: Scope, phase: str) -> str:
    return json.dumps({
        "mode": scope.mode, "origin": scope.origin, "phase": phase, "id": WINDOW_ID,
        "preview": PREVIEW_GROUP, "expectedPath": scope.initial_uri,
    }, separators=(",", ":"))


# No command names, storage keys, URLs, scripts or fields are accepted from YAML.
_ROUTE = """
(options) => {
  const {mode, phase, origin, id, preview, expectedPath} = options;
  const native = mode === "native";
  const key = "taomni.browser.stub.state.v1";
  if (window.top !== window || location.origin !== origin || location.username || location.password
      || !["/", "/index.html"].includes(location.pathname)
      || (expectedPath && location.pathname !== expectedPath)
      || (native && window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label !== "main")
      || (!native && (!Array.isArray(window.__taomniExternalOpens)
          || window.__taomniExternalOpens.length !== 0 || "__taomniBrowserQa" in window))) return null;
  if (window.__QA_CORE_ONLY_RELOAD_PENDING__ || !document.querySelector('[data-testid="status-bar"]'))
    return null;
  const hash = "#browser=" + id;
  const query = "?browser=" + id;
  const allowed = (!location.search && !location.hash) ||
    (!location.search && location.hash === hash) || (!location.hash && location.search === query);
  if (!allowed) return null;
  const before = localStorage.getItem(key);
  if (native ? before !== null : before !== (["startup","hash"].includes(phase) ? null : preview))
    return null;
  if (["hash", "query", "clean"].includes(phase)) {
    if (!native && phase === "hash") localStorage.setItem(key, preview);
    const state = {...history.state};
    if (phase === "clean") delete state.activeSideTab;
    else state.activeSideTab = "browser";
    const suffix = phase === "hash" ? hash : phase === "query" ? query : "";
    history.replaceState(state, "", location.pathname + suffix);
    if (location.search + location.hash !== suffix
        || (phase === "clean" ? "activeSideTab" in history.state : history.state.activeSideTab !== "browser"))
      return null;
    window.__QA_CORE_ONLY_RELOAD_PENDING__ = true;
    return {prepared: phase, path: location.pathname};
  }
  const suffix = location.search + location.hash;
  const expected = phase === "after-hash" ? hash : phase === "after-query" ? query : "";
  if (suffix && suffix !== expected) return null;
  if (document.querySelector('[data-testid="side-tab-browser"],[data-testid="browser-surface"],' +
      '[data-testid="browser-settings-panel"],[data-testid="browser-address"],' +
      '[data-testid="browser-window-loading"],[data-testid="browser-toolbar"]')) return null;
  const home = document.querySelector('[data-testid="nav-mode-home"][aria-pressed="true"]');
  const welcome = document.querySelector('[data-testid="welcome-panel"]');
  if (!home || !welcome || !home.getClientRects().length || !welcome.getClientRects().length) return null;
  return {ready: phase, path: location.pathname, routeRemoved: !suffix};
}
"""


def _render(ctx, scope: Scope, phase: str) -> dict:
    script = "(" + _ROUTE + ")(" + _options(scope, phase) + ")"
    if scope.mode == "native":
        result = ctx.session.execute("return " + script + ";")
    else:
        if len(ctx.page.context.pages) != 1:
            raise StepError("Unexpected preview window during Core recovery")
        result = ctx.page.evaluate(script)
    if not isinstance(result, dict) or result.get("path") not in ("/", "/index.html"):
        raise StepError("Unexpected window, route, preview store, handoff or retired control")
    if scope.initial_uri is not None and result["path"] != scope.initial_uri:
        raise StepError("The QA app path changed during a stale route reload")
    return result


def prepare_route(ctx, phase):
    if phase not in ("hash", "query", "clean"):
        raise StepError("Unexpected Browser route preparation")
    _, scope = require_scope(ctx, phase)
    result = _render(ctx, scope, phase)
    if result.get("prepared") != phase:
        raise StepError("The fixed detached route was not prepared")
    scope.current += 1
    return f"Prepared the fixed {phase} history entry in the current QA window"


# The static, package and owner preflights precede these empty rejection checks.
# Refuse an unfamiliar dispatcher and stop on the first unexpected outcome.
# Never supply a grant, actor, choice, target, credential, route or filesystem path.
_REJECTIONS = r"""
async (names, origin, native) => {
  const fail = index => ({rejected: index, unexpected: true});
  if (location.origin !== origin || window.top !== window) return fail(-1);
  const api = window.__TAURI_INTERNALS__;
  if (native && api?.metadata?.currentWindow?.label !== "main") return fail(-1);
  if (!native && ("__taomniBrowserQa" in window || !Array.isArray(window.__taomniExternalOpens)))
    return fail(-1);
  const send = native ? api.invoke.bind(api) : (await import("/src/stubs/tauri-core.ts")).invoke;
  if (typeof send !== "function" || (!native && /\binvokeBrowser\b/.test(String(send)))) return fail(-1);
  const rejected = [];
  if (native) {
    // A syntactically valid private page still needs a live signed host.
    const request = { tabId: "qa/1", identityId: "private", ephemeral: true,
      hostInstance: "26ed89a3-6170-4c9e-abd7-d299a25875e9", revision: 0,
      address: "https://example.invalid/" };
    // Validate both a DNS label and an ordinary loopback destination. Neither
    // can grant a missing module an activation or choose its own window.
    // A renderer also cannot pick a window or force the native preedit state.
    for (const page of [request, { ...request, address: "http://127.0.0.1:38571/" },
                         { ...request, windowInstance: request.hostInstance },
                         { intent: "syncPreedit", windowInstance: request.hostInstance },
                         { intent: "syncPreedit", windowInstance: request.hostInstance, enabled: true }]) {
      try {
        await send("core_browser_page", { request: page });
        return fail(-1);
      } catch (error) {
        if (error !== "LINK_DENIED") return fail(-1);
      }
    }
  }
  for (const name of names) {
    try {
      await send(name, {});
      return fail(rejected.length);
    } catch (reason) {
      const message = typeof reason === "string" ? reason : reason?.message;
      if (message !== "Command " + name + " not found") return fail(rejected.length);
      rejected.push(name);
    }
  }
  return {rejected};
}
"""


def check_rejections(ctx, scope: Scope) -> dict:
    names = [CONTROL, *scope.names]
    code = "(" + _REJECTIONS + ")(" + json.dumps(names) + "," + json.dumps(scope.origin)
    if scope.mode == "native":
        script = ("const done = arguments[arguments.length - 1];"
                  + code + ",true).then(done, () => done({failed:true}));")
        result = ctx.session.request("POST", ctx.session.endpoint("/execute/async"),
                                     {"script": script, "args": []})
    else:
        result = ctx.page.evaluate(code + ",false)")
    if result != {"rejected": names}:
        position = result.get("rejected") if isinstance(result, dict) else None
        where = names[position] if type(position) is int and 0 <= position < len(names) else "dispatcher"
        raise StepError(f"Expected an exact command-not-found rejection at {where}")
    return {"control": CONTROL, "retiredCount": len(scope.names),
            "retiredRejected": list(scope.names), "argumentKeys": []}


def check_site(owner, scope: Scope):
    """Use the case's real loopback log even after the preview actor is removed."""
    site = owner.browser_site_servers
    log = scope.directory / "browser-site.jsonl"
    if (Path(site.log).absolute() != log or log.resolve() != log or not log.is_file()
            or not site.threads or not all(thread.is_alive() for thread in site.threads)
            or site.origin != f"http://127.0.0.1:{site.origin_port}"
            or owner.values["browser_site_origin"] != site.origin):
        raise StepError("The owned loopback receiver is unavailable")
    with site.lock:
        if log.stat().st_size:
            raise StepError("Core unexpectedly contacted the case-owned site or proxy")


def _native(ctx, owner, scope: Scope, phase: str) -> dict:
    log = scope.directory / "browser-system-urls.log"
    if (Path(ctx.session.application).resolve() != scope.binary or not scope.binary_digest
            or Path(os.environ.get("TAOMNI_QA_SYSTEM_URL_LOG", "")) != log
            or not log.is_file() or log.resolve() != log or log.stat().st_size != 0):
        raise StepError("Unexpected native binary or external handoff")
    if scope.system not in ORIGINS or ORIGINS[scope.system] != scope.origin:
        raise StepError("Missing platform-specific Core application owner check")
    linux = scope.system == "Linux"
    census = observe_linux_core if linux else observe_core
    evidence = {
        "retainedSha256": retained_marker(owner),
        "windows": candidate_windows(ctx.session),
        "core": census(ctx.session, scope.binary_digest),
    }
    core = evidence["core"]
    application = (core["pid"], core["created"], core["binarySha256"])
    if phase == "startup":
        scope.application = application
    if application != scope.application:
        raise StepError("A stale route or bookmark replaced the application process")
    if phase in ("startup", "finished"):
        registry = invoke(ctx.session, "plugin_list", {"slugs": ["tao-browser"]})
        if registry != {"done": True, "value": []}:
            raise StepError("Expected no installed or unverified Browser module")
        evidence["moduleAbsent"] = True
    if phase == "finished":
        inspect = inspect_linux_package if linux else inspect_windows_package
        evidence["package"] = inspect(scope.binary, scope.names)
    return evidence


def observe(ctx, phase):
    if phase not in ("startup", "after-hash", "after-query", "after-clean", "finished"):
        raise StepError("Unexpected Core retirement observation")
    owner, scope = require_scope(ctx, phase)
    record = {"mode": scope.mode, "phase": phase, "passed": False}
    path = scope.directory / f"core-only-{phase}.json"
    with path.open("x", encoding="utf-8") as stream:
        try:
            check_site(owner, scope)
            state = _render(ctx, scope, phase)
            if state.get("ready") != phase or type(state.get("routeRemoved")) is not bool:
                raise StepError("The main window did not recover after reloading the staged route")
            scope.initial_uri = state["path"]
            record["renderer"] = state
            if scope.mode == "native":
                record["windows"] = _native(ctx, owner, scope, phase)
            if phase in ("startup", "finished"):
                record["dispatch"] = check_rejections(ctx, scope)
            check_site(owner, scope)
            record["loopbackEvents"] = 0
            record["passed"] = True
        finally:
            json.dump(record, stream, sort_keys=True, indent=2)
    scope.current += 1
    return f"{phase}: main window recovered with no online Browser entry"
