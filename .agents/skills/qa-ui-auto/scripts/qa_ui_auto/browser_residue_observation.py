"""Read-only registry and disk evidence for the reserved Browser V2 name."""
import json
from pathlib import Path

from .fixtures.browser_residue import AGENT_CASE, CASE, SLUG, inventory
from .fixtures.module_download import plugin_root
from .module_signed_observation import invoke
from .steps import StepError


def check(records):
    if not isinstance(records, list) or len(records) != 1 or not isinstance(records[0], dict):
        raise StepError("Expected exactly one quarantined registry record for the candidate slug")
    row = records[0]
    manifest = row.get("manifest") or {}
    if (row.get("state") != "disabled" or not row.get("reason")
            or row.get("dataRetained") is not True or manifest.get("slug") != SLUG
            or manifest.get("version") != "0.0.0" or manifest.get("name") != SLUG):
        raise StepError("Native discovery must report a disabled placeholder and retained data")
    if (manifest.get("entry") != {"host": None, "frontend": None, "protocol": 0}
            or any(manifest.get(field) != [] for field in ("tabs", "commands", "permissions"))):
        raise StepError("The untrusted directory acquired a module entry or grants")
    return {"state": row["state"], "slug": SLUG, "version": manifest["version"],
            "reasonPresent": True, "dataRetained": True, "entry": manifest["entry"],
            "tabs": [], "commands": [], "permissions": []}


def run(ctx, phase):
    owner = getattr(ctx, "fixture_context", None)
    case = getattr(owner, "case_id", None)
    allowed = {CASE: ("startup", "restart"), AGENT_CASE: ("before-agent", "after-agent")}
    if phase not in allowed.get(case, ()) or not getattr(owner, "browser_residue", None):
        raise StepError("Browser residue observation requires its native fixture and fixed phase")
    root = plugin_root(ctx) / SLUG
    record = {"phase": phase, "passed": False}
    try:
        reply = invoke(ctx.session, "plugin_list", {"slugs": [SLUG]})
        if "error" in reply:
            raise StepError("Native registry lookup failed")
        record["registry"] = check(reply.get("value"))
        record["files"] = inventory(root)
        if record["files"] != owner.browser_residue:
            raise StepError("The original residue changed")
        if case == AGENT_CASE:
            from .browser_agent_observation import observe_agent_boundary
            observe_agent_boundary(ctx, phase, record)
        record["passed"] = True
        return f"{phase}: disabled placeholder, no module entry, three original files retained"
    finally:
        (Path(ctx.case_dir) / f"residue-{phase}.json").write_text(
            json.dumps(record, indent=2, sort_keys=True), encoding="utf-8",
        )
