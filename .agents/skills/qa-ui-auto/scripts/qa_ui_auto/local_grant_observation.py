"""Fixed cancellation and retired option checks on isolated local reports."""
import hashlib
import json
from pathlib import Path
import re
import time
import uuid

from .steps import StepError

# Keep all operations, rejection matching and cleanup inside the original
# WebView. The browser runner uses the same IPC contract with VFS blobs.
# Return only the individual, fixed verdicts to the runner.
OFFLINE_PROBE = """
async (invoke, path, requestId, browser = false) => {
  const ipc = request => invoke("viewer_local_html", {request});
  const {label, instance} = await ipc({op: "attach"});
  const send = (op, input = {}) => ipc({op, instance, ...input});
  const deny = async (action, detail, code = "STALE_OWNER") => {
    try { await action(); return false; }
    catch (error) { return error?.code === code && error?.detailId === detail; }
  };
  if (label !== "main" || !/^[0-9a-f]{32}$/.test(instance) || (await send("snapshot")).length)
    return {initial: false};
  // The standalone Core owner is the only issuer now. Exercise a distinct
  // workspace request first, before interleaving further grants and reloads.
  const cancelledId = requestId + "-cancel";
  const firstGrant = await send("grant", {path, source: "workspace", requestId: cancelledId});
  const issued = typeof firstGrant.grantId === "string" && firstGrant.grantId.length > 0
    && Number.isFinite(firstGrant.expiresAt) && firstGrant.ownerWindow === label
    && firstGrant.path.replaceAll(String.fromCharCode(92), "/") === path.replaceAll(String.fromCharCode(92), "/")
    && firstGrant.source === "workspace";
  if (!issued) return {issued: false};
  for (let i = 0; i < 2; ++i) {
    await invoke("viewer_local_html_cancel_grant", {grantId: firstGrant.grantId});
  }
  let rejection;
  try {
    await send("open", {grantId: firstGrant.grantId, requestId: cancelledId});
    return {accepted: true};
  } catch (error) {
    rejection = {
      issued, cancelledTwice: true, beforeExpiry: Date.now() < firstGrant.expiresAt,
      staleOwner: error?.code === "STALE_OWNER", unknownGrant: error?.detailId === "grant-unknown"
    };
  }
  if ((await send("snapshot")).length) return {unexpectedOwner: true};
  const grant = () => send("grant", {path, source: "workspace", requestId});
  const {grantId, expiresAt} = await grant();
  const cancel = () => invoke("viewer_local_html_cancel_grant", {grantId});
  await cancel();
  await cancel();
  const offlineReturned = grantId !== firstGrant.grantId && await deny(() => send("open", {grantId, requestId}), "grant-unknown")
    && Date.now() < expiresAt && (await send("snapshot")).length === 0;
  const prohibited = await deny(() => send("grant", {
    path, source: "workspace", requestId, allowScripts: true
  }), "invalid-operation", "POLICY_DENIED");
  const next = await grant();
  const consume = args => send("open", {grantId: next.grantId, requestId, ...args});
  const foreign = await deny(() => consume({instance: instance + "x"}), "preview-window");
  const wrongRequest = await deny(() => consume({requestId: requestId + "x"}), "grant-request");
  const result = await consume();
  if (result.kind !== "opened") return {opened: false};
  const first = result.preview;
  const version = ({id, generation}) => ({id, generation});
  const rejectedBeforeExpiry = async grant => await deny(
    () => send("open", {grantId: grant.grantId, requestId}), "grant-unknown"
  ) && Date.now() < grant.expiresAt;
  let current = first;
  let beforeClose;
  let checks;
  try {
    const replay = await deny(() => consume(), "grant-unknown");
    const repeated = await send("open", {grantId: (await grant()).grantId, requestId});
    const reuse = repeated.kind === "reused" && first.id === repeated.preview.id
      && first.token === repeated.preview.token && first.generation === repeated.preview.generation;
    const beforeReload = await grant();
    current = await send("reload", version(first));
    const staleAfterReload = await rejectedBeforeExpiry(beforeReload);
    const rotated = first.id === current.id && first.generation < current.generation
      && first.token !== current.token && first.url !== current.url
      && (browser ? current.url.startsWith("blob:") && first.url.startsWith("blob:")
                  : current.url.includes("/" + current.token + "/"))
      && current.source === "workspace";
    const staleClose = await deny(() => send("close", version(first)), "preview-generation");
    const snapshot = await send("snapshot");
    beforeClose = await grant();
    checks = {offlineReturned, prohibited, foreign, wrongRequest, replay, reuse, rotated, staleClose, staleAfterReload,
      preserved: snapshot.length === 1 && snapshot[0].token === current.token};
  } finally {
    await send("close", version(current));
  }
  const staleAfterClose = await rejectedBeforeExpiry(beforeClose);
  if (!staleAfterClose || (await send("snapshot")).length) return {staleAfterClose, closed: false};
  const fresh = await send("open", {grantId: (await grant()).grantId, requestId});
  let freshOwner = false;
  try {
    freshOwner = fresh.kind === "opened" && fresh.preview.id !== current.id
      && fresh.preview.token !== current.token && fresh.preview.generation > current.generation;
  } finally {
    if (fresh.preview) await send("close", version(fresh.preview));
  }
  return {...rejection, ...checks, staleAfterClose, freshOwner, closed: (await send("snapshot")).length === 0};
}
"""

OFFLINE_CHECKS = {"offlineReturned", "prohibited", "foreign", "wrongRequest", "replay",
                 "reuse", "rotated", "staleClose", "staleAfterReload", "staleAfterClose", "freshOwner",
                 "preserved", "closed"}


# Exercise the renderer transaction against the real IndexedDB fixture. Parse
# the generated blob inertly so this step never mounts an author frame.
BROWSER_OWNER = """
async path => {
  const {LocalHtmlOwner} = await import("/src/lib/openFile/localHtmlOwner.ts");
  const {localHtmlTransport} = await import("/src/lib/ipc/localHtml.ts");
  const owner = new LocalHtmlOwner(localHtmlTransport);
  const request = {path, documentKey: path, source: "workspace"};
  let typed, embedded, typedRotation;
  try {
    const opened = await owner.open(request);
    const again = await owner.open(request);
    const [doc] = owner.getSnapshot().documents;
    typed = opened.kind === "opened" && again.kind === "reused" && doc?.source === "workspace"
      && opened.ownerId === doc.id && opened.previewRef === "preview:" + doc.id
      && again.previewRef === opened.previewRef && !JSON.stringify(opened).includes(doc.token)
      && owner.getSnapshot().documents.length === 1;
    if (!typed || !doc.url.startsWith("blob:")) return {typed: false};
    const html = await (await fetch(doc.url)).text();
    const page = new DOMParser().parseFromString(html, "text/html");
    embedded = page.querySelector("h1")?.textContent === "File open HTML"
      && page.querySelector("link[rel=stylesheet]")?.href.startsWith("data:text/css;base64,")
      && page.querySelector("#pixel")?.src.startsWith("data:image/png;base64,")
      && page.querySelector("meta[http-equiv]")?.content.includes("connect-src 'none'")
      && page.scripts[0]?.textContent.includes(doc.token);
    await owner.reload(doc);
    const [next] = owner.getSnapshot().documents;
    typedRotation = next.id === doc.id && next.generation > doc.generation && next.token !== doc.token
      && next.url !== doc.url && next.url.startsWith("blob:");
  } finally {
    for (const doc of owner.getSnapshot().documents) await owner.close(doc);
  }
  await owner.synchronize();
  const typedCleanup = !owner.getSnapshot().documents.length && owner.getSnapshot().activeId === null;
  return {typed, embedded, typedRotation, typedCleanup};
}
"""

BROWSER_CHECKS = {"typed", "embedded", "typedRotation", "typedCleanup"}


def target(ctx, mode, case_id="TC-BV2-005"):
    manifest = json.loads((ctx.case_dir / "file-open-fixture.json").read_text(encoding="utf-8"))
    root = manifest.get("root", "")
    if (manifest.get("schema") != "qa.file-open-fixture.v1" or manifest.get("mode") != mode
            or not re.fullmatch("file-open-[0-9a-f]{10}", Path(root).name)):
        raise StepError("Expected the current file-open fixture")
    if mode == "browser":
        if not root.startswith("/preview/file-open-") or root.count("/") != 2:
            raise StepError("Expected the isolated VFS root")
        return root + "/report.html"
    path = Path(root) / "report.html"
    owner = ctx.fixture_context
    if (owner.case_id != case_id or root != owner.values["file_open_root"]
            or path.resolve() != path or not path.is_file()
            or hashlib.sha256(path.read_bytes()).hexdigest() != manifest["files"]["report.html"]):
        raise StepError("Expected the original workspace report")
    return str(path)


# Only test the exact offline request schema against the case-owned selected
# report. The caller cannot supply an option, destination, command or path.
RETIRED_OPTIONS = r"""
async (invoke, path, requestId) => {
  const ipc = request => invoke("viewer_local_html", {request});
  const {label, instance} = await ipc({op: "attach"});
  const snapshot = () => ipc({op: "snapshot", instance});
  const selected = document.querySelectorAll('[data-testid="html-document-tab"][data-active="true"]');
  const original = await snapshot();
  const prior = original[0];
  const key = p => p.replaceAll("\\", "/");
  if (label !== "main" || original.length !== 1 || selected.length !== 1 ||
      selected[0].dataset.tabId !== prior.id || Number(selected[0].dataset.generation) !== prior.generation ||
      key(prior.path) !== key(path) || prior.source !== "local" || prior.allowScripts !== false)
    return {unchanged: false};

  async function rejected(extra) {
    let grant;
    try {
      grant = await ipc({op: "grant", instance, path, source: "local", requestId, ...extra});
      return false;
    } catch (e) {
      return e?.code === "POLICY_DENIED" && e?.detailId === "invalid-operation";
    } finally {
      if (grant?.grantId) await invoke("viewer_local_html_cancel_grant", {grantId: grant.grantId});
    }
  }
  const network = await rejected({allowNetwork: true});
  const origin = await rejected({developmentOrigin: "not-an-origin"});
  const proxy = await rejected({proxyMode: "app"});
  const scripts = await rejected({allowScripts: true});
  const current = await snapshot();
  const doc = current[0];
  const unchanged = current.length === 1 && doc.id === prior.id && doc.path === prior.path
    && doc.generation === prior.generation && doc.token === prior.token && doc.url === prior.url
    && doc.allowScripts === false && doc.source === prior.source && selected[0].isConnected;
  return {network, origin, proxy, scripts, unchanged};
}
"""


def retired_options(ctx, args):
    owner = getattr(ctx, "fixture_context", None)
    if args is not None or getattr(owner, "case_id", None) != "TC-BROWSER-071":
        raise StepError("Expected the fixed offline options check for TC-BROWSER-071")
    if getattr(ctx, "dry_run", False):
        return "dry-run"
    path = target(ctx, "native", "TC-BROWSER-071")
    result = native_result(ctx.session, path, "qa-retired-" + uuid.uuid4().hex, RETIRED_OPTIONS)
    keys = {"network", "origin", "proxy", "scripts", "unchanged"}
    if not isinstance(result, dict) or set(result) != keys or any(v is not True for v in result.values()):
        raise StepError("Retired options must be rejected without replacing the selected document")
    return "Core rejected four unsupported fields and retained the same document and generation"


def native_result(session, path, request_id, probe=OFFLINE_PROBE):
    slot = json.dumps("__qaGrant_" + uuid.uuid4().hex)
    session.execute(
        f"window[{slot}]=null; ({probe})(window.__TAURI_INTERNALS__.invoke,"
        f"{json.dumps(path)}, {json.dumps(request_id)}).then("
        f"v=>window[{slot}]=v,()=>window[{slot}]={{failed:true}}); return true;"
    )
    try:
        end = time.monotonic() + 15
        while time.monotonic() < end:
            value = session.execute(f"return window[{slot}];")
            if value is not None:
                return value
            time.sleep(.05)
        raise StepError("Timed out waiting for the local grant check")
    finally:
        session.execute(f"delete window[{slot}]; return true;")


def run(ctx, args, mode):
    owner = getattr(ctx, "fixture_context", None) if mode == "native" else ctx
    if args is not None or getattr(owner, "case_id", None) != "TC-BV2-005":
        raise StepError("Expected the fixed TC-BV2-005 grant check without arguments")
    if getattr(ctx, "dry_run", False):
        return "dry-run"
    path = target(ctx, mode)
    request_id = "qa-grant-" + uuid.uuid4().hex
    if mode == "native":
        result = native_result(ctx.session, path, request_id)
    else:
        result = ctx.page.evaluate(
            "async ([path, id]) => { const {invoke} = await import('/src/stubs/tauri-core.ts');"
            f"const checks = await ({OFFLINE_PROBE})(invoke, path, id, true);"
            f"const typed = await ({BROWSER_OWNER})(path); return {{...checks, ...typed}}; }}",
            [path, request_id],
        )
    keys = {"issued", "cancelledTwice", "beforeExpiry", "staleOwner", "unknownGrant"}
    keys |= OFFLINE_CHECKS
    if mode == "browser":
        keys |= BROWSER_CHECKS
    if not isinstance(result, dict) or set(result) != keys or any(v is not True for v in result.values()):
        missing = sorted(key for key in keys if not isinstance(result, dict) or result.get(key) is not True)
        raise StepError("Local preview authority checks failed: " + ", ".join(missing))
    summary = "Cancelled twice, rejected as STALE_OWNER/grant-unknown before expiry"
    summary += f". {mode.title()} offline owner verified " + ", ".join(sorted(OFFLINE_CHECKS))
    if mode == "browser":
        summary += ". VFS verified " + ", ".join(sorted(BROWSER_CHECKS))
    return summary


def native(ctx, args):
    return run(ctx, args, "native")
