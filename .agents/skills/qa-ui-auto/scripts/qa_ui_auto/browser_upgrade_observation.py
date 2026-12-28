"""Read-only checks of the actual Windows v0.6.13 to candidate transition."""
import json
import os
from pathlib import Path

from .fixtures.backup_policy import isolated_data_root
from .fixtures.browser_v0613 import CASE, retained, requests
from .module_signed_observation import invoke
from .steps import StepError


def run(ctx, phase):
    owner = getattr(ctx, "fixture_context", None)
    if (phase not in ("startup", "restart") or getattr(owner, "case_id", None) != CASE
            or not getattr(owner, "browser_upgrade", None)):
        raise StepError("Browser upgrade observation requires the fixed Windows upgrade fixture")
    data = isolated_data_root(owner)
    case_dir = Path(ctx.case_dir).absolute()
    if case_dir != Path(owner.case_dir).absolute() or case_dir.resolve() != case_dir:
        raise StepError("Unexpected upgrade report directory")
    before = owner.browser_upgrade
    record = {"phase": phase, "passed": False}
    try:
        record["retained"] = retained(data)
        if record["retained"] != before["retained"]:
            raise StepError("The legacy history row, database or key changed")
        registry = invoke(ctx.session, "plugin_list", {"slugs": ["tao-browser"]})
        if "error" in registry or registry.get("value") != [] or os.path.lexists(data / "plugins/tao-browser"):
            raise StepError("The candidate installed or registered a browser module")
        record["absent"] = True
        record["requests"] = requests(case_dir)
        if record["requests"] != before["requests"]:
            raise StepError("The candidate replayed a legacy request")
        record["passed"] = True
        return f"{phase} preserved the historical visit and key, no new requests or plugin"
    finally:
        (case_dir / f"upgrade-{phase}.json").write_text(
            json.dumps(record, indent=2, sort_keys=True), encoding="utf-8",
        )
