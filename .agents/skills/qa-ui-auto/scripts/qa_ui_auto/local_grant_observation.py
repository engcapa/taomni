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
        f"window[{slot}]=null; ({PROBE})(window.__TAURI_INTERNALS__.invoke,"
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
    if not isinstance(result, dict) or set(result) != keys or any(v is not True for v in result.values()):
        raise StepError("Expected the cancelled local grant to be unknown before expiry")
    return "Cancelled twice, rejected as STALE_OWNER/grant-unknown before expiry"


def native(ctx, args):
    return run(ctx, args, "native")
