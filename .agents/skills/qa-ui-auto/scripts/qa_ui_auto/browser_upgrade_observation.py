"""Read-only checks of two historical Windows releases upgrading to this candidate."""
import json
import os
from pathlib import Path

from .browser_core_windows import observe_core
from .fixtures.backup_policy import isolated_data_root
from .fixtures.browser_upgrade import BASELINE, SOURCES, retained, requests
from .module_signed_observation import invoke
from .steps import StepError


def candidate_windows(session) -> dict:
    # The screenshot module prewarms a hidden Windows WebView. Ask Tauri
    # for the actual labels and OS visibility, without opening any overlay.
    script = """
        const done = arguments[arguments.length - 1];
        const api = window.__TAURI_INTERNALS__;
        api.invoke("plugin:window|get_all_windows").then(async labels => {
          const main = api.metadata.currentWindow.label === "main" && labels.includes("main");
          const overlay = labels.includes("screenshot-overlay");
          const visible = label => api.invoke("plugin:window|is_visible", {label});
          return {main: main && await visible("main"), count: labels.length,
            overlay, hidden: overlay && !(await visible("screenshot-overlay")),
            extra: labels.some(label => label !== "main" && label !== "screenshot-overlay")};
        }).then(done, () => done({failed: true}));
    """
    state = session.request("POST", session.endpoint("/execute/async"), {"script": script, "args": []})
    if state not in [
        {"main": True, "count": 1, "overlay": False, "hidden": False, "extra": False},
        {"main": True, "count": 2, "overlay": True, "hidden": True, "extra": False},
    ]:
        raise StepError("Unexpected candidate window after private cleanup")
    return state


def run(ctx, phase):
    owner = getattr(ctx, "fixture_context", None)
    if (phase not in ("startup", "restart") or getattr(owner, "case_id", None) not in SOURCES
            or not getattr(owner, "browser_upgrade", None)):
        raise StepError("Browser upgrade observation requires the fixed Windows upgrade fixture")
    data = isolated_data_root(owner)
    case_dir = Path(ctx.case_dir).absolute()
    if case_dir != Path(owner.case_dir).absolute() or case_dir.resolve() != case_dir:
        raise StepError("Unexpected upgrade report directory")
    before = owner.browser_upgrade
    partitioned = owner.case_id == BASELINE
    record = {"phase": phase, "passed": False}
    try:
        record["retained"] = retained(data, partitioned=partitioned)
        if record["retained"] != before["retained"]:
            raise StepError("The legacy history row, database or key changed")
        registry = invoke(ctx.session, "plugin_list", {"slugs": ["tao-browser"]})
        if "error" in registry or registry.get("value") != [] or os.path.lexists(data / "plugins/tao-browser"):
            raise StepError("The candidate installed or registered a browser module")
        record["absent"] = True
        record["core"] = observe_core(ctx.session, before["candidateSha256"])
        if phase == "startup":
            owner.browser_upgrade_process = (record["core"]["pid"], record["core"]["created"])
        else:
            previous = getattr(owner, "browser_upgrade_process", None)
            if not previous or previous == (record["core"]["pid"], record["core"]["created"]):
                raise StepError("The candidate upgrade did not start a new Windows process")
        if partitioned:
            record["nativeWindows"] = candidate_windows(ctx.session)
        record["requests"] = requests(case_dir, partitioned=partitioned)
        if record["requests"] != before["requests"]:
            raise StepError("The candidate replayed a legacy request")
        record["passed"] = True
        return f"{phase} preserved the historical visit and key, no new requests or plugin"
    finally:
        (case_dir / f"upgrade-{phase}.json").write_text(
            json.dumps(record, indent=2, sort_keys=True), encoding="utf-8",
        )
