"""Fixed cancellation check on the isolated workspace report only."""
import hashlib
import json
from pathlib import Path
import re
import time
import uuid

from .steps import StepError

# Keep the capability inside the owning WebView. Only classification and
# timing information leave the page, including on unexpected failures.
PROBE = """
async (invoke, path, requestId) => {
  const {grantId, expiresAt} = await invoke("browser_local_grant", {
    path, source: "workspace", requestId
  });
  if (!grantId || !Number.isFinite(expiresAt)) return {issued: false};
  await invoke("viewer_local_html_cancel_grant", {grantId});
  await invoke("viewer_local_html_cancel_grant", {grantId});
  try {
    await invoke("browser_request_open", {
      request: {requestId, source: "local-html", resource: {kind: "local", grantId}}
    });
    return {accepted: true};
  } catch (e) {
    return {
      issued: true, cancelledTwice: true, beforeExpiry: Date.now() < expiresAt,
      staleOwner: e?.code === "STALE_OWNER", unknownGrant: e?.detailId === "grant-unknown"
    };
  }
}
"""


# Native-only corroboration while the page has no visible local document.
# Keep all operations, rejection matching and cleanup inside the original
# trusted WebView. Return only the individual, fixed verdicts to WebDriver.
NATIVE_PROBE = """
async (invoke, path, requestId) => {
  const legacy = await (""" + PROBE + """)(invoke, path, requestId);
  const ipc = request => invoke("viewer_local_html", {request});
  const {label, instance} = await ipc({op: "attach"});
  const send = (op, input = {}) => ipc({op, instance, ...input});
  const deny = async (action, detail, code = "STALE_OWNER") => {
    try { await action(); return false; }
    catch (error) { return error?.code === code && error?.detailId === detail; }
  };
  if (label !== "main" || !/^[0-9a-f]{32}$/.test(instance) || (await send("snapshot")).length)
    return {initial: false};
  const grant = () => send("grant", {path, source: "workspace", requestId});
  const {grantId, expiresAt} = await grant();
  const cancel = () => invoke("viewer_local_html_cancel_grant", {grantId});
  await cancel();
  await cancel();
  const offlineReturned = await deny(() => send("open", {grantId, requestId}), "grant-unknown")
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
  let current = first;
  let checks;
  try {
    const replay = await deny(() => consume(), "grant-unknown");
    const repeated = await send("open", {grantId: (await grant()).grantId, requestId});
    const reuse = repeated.kind === "reused" && first.id === repeated.preview.id
      && first.token === repeated.preview.token && first.generation === repeated.preview.generation;
    current = await send("reload", version(first));
    const rotated = first.id === current.id && first.generation < current.generation
      && first.token !== current.token && first.url !== current.url
      && current.url.includes("/" + current.token + "/") && current.source === "workspace";
    const staleClose = await deny(() => send("close", version(first)), "preview-generation");
    const snapshot = await send("snapshot");
    checks = {offlineReturned, prohibited, foreign, wrongRequest, replay, reuse, rotated, staleClose,
      preserved: snapshot.length === 1 && snapshot[0].token === current.token};
  } finally {
    await send("close", version(current));
  }
  return {...legacy, ...checks, closed: (await send("snapshot")).length === 0};
}
"""

NATIVE_CHECKS = {"offlineReturned", "prohibited", "foreign", "wrongRequest", "replay",
                 "reuse", "rotated", "staleClose", "preserved", "closed"}


def target(ctx, mode):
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
    if (owner.case_id != "TC-BV2-005" or root != owner.values["file_open_root"]
            or path.resolve() != path or not path.is_file()
            or hashlib.sha256(path.read_bytes()).hexdigest() != manifest["files"]["report.html"]):
        raise StepError("Expected the original workspace report")
    return str(path)


def native_result(session, path, request_id):
    slot = json.dumps("__qaGrant_" + uuid.uuid4().hex)
    session.execute(
        f"window[{slot}]=null; ({NATIVE_PROBE})(window.__TAURI_INTERNALS__.invoke,"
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
            f"return ({PROBE})(invoke, path, id); }}", [path, request_id],
        )
    keys = {"issued", "cancelledTwice", "beforeExpiry", "staleOwner", "unknownGrant"}
    if mode == "native":
        keys |= NATIVE_CHECKS
    if not isinstance(result, dict) or set(result) != keys or any(v is not True for v in result.values()):
        missing = sorted(key for key in keys if not isinstance(result, dict) or result.get(key) is not True)
        raise StepError("Local preview authority checks failed: " + ", ".join(missing))
    summary = "Cancelled twice, rejected as STALE_OWNER/grant-unknown before expiry"
    if mode == "native":
        summary += ". Native offline owner verified " + ", ".join(sorted(NATIVE_CHECKS))
    return summary


def native(ctx, args):
    return run(ctx, args, "native")
