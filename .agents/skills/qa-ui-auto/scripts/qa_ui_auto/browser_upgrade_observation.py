"""Read-only checks of two historical Windows or Linux QA releases upgrading to this candidate."""
import json
import os
import platform
import uuid
from pathlib import Path

from .browser_core_linux import observe_linux_core
from .browser_core_windows import observe_core
from .document_policy_evidence import candidate_policy
from .document_upgrade_backup import startup_backup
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
        raise StepError("Browser upgrade observation requires the registered native upgrade fixture")
    data = isolated_data_root(owner)
    case_dir = Path(ctx.case_dir).absolute()
    if case_dir != Path(owner.case_dir).absolute() or case_dir.resolve() != case_dir:
        raise StepError("Unexpected upgrade report directory")
    before = owner.browser_upgrade
    system = platform.system()
    if system not in ("Windows", "Linux") or before.get("platform") != system:
        raise StepError("Browser upgrade platform changed since the historical writer")
    partitioned = owner.case_id == BASELINE
    processes = getattr(owner, "browser_upgrade_processes", ())
    starts = len(processes)
    # Reuse the existing restart verb. A second ordinary restart has its
    # own evidence and must retain the explicit change made after migration.
    suffix = "restart-2" if phase == "restart" and starts == 2 else phase
    record = {"phase": phase, "passed": False, "previousStarts": starts}
    try:
        record["retained"] = retained(data, partitioned=partitioned)
        if record["retained"] != before["retained"]:
            raise StepError("The legacy history row, database or key changed")
        registry = invoke(ctx.session, "plugin_list", {"slugs": ["tao-browser"]})
        if "error" in registry or registry.get("value") != [] or os.path.lexists(data / "plugins/tao-browser"):
            raise StepError("The candidate installed or registered a browser module")
        record["absent"] = True
        record["platform"] = system
        observe = observe_linux_core if system == "Linux" else observe_core
        record["core"] = observe(ctx.session, before["candidateSha256"])
        process = (record["core"]["pid"], record["core"]["created"])
        if phase == "restart" and (not processes or process in processes):
            raise StepError(f"The candidate upgrade did not start a new {system} process")
        if partitioned:
            record["nativeWindows"] = candidate_windows(ctx.session)
        record["requests"] = requests(case_dir, partitioned=partitioned, linux_markers=system == "Linux")
        if record["requests"] != before["requests"]:
            raise StepError("The candidate replayed a legacy request")
        if (phase == "startup") != (starts == 0) or starts > 2:
            raise StepError("Unexpected candidate observation sequence")
        if starts == 0:
            record["backup"] = startup_backup(ctx, data, before["legacyPolicy"])
        record["documentPolicy"] = candidate_policy(
            data, before["legacyPolicy"], partitioned=partitioned, starts=starts,
        )
        record["passed"] = True
    finally:
        # Never replace a prior success or hide a failed attempt. Advance the
        # process history only after persistence of the full observation.
        if not record["passed"]:
            suffix += "-failed-" + uuid.uuid4().hex
        output = case_dir / f"upgrade-{suffix}.json"
        try:
            with output.open("x", encoding="utf-8") as stream:
                json.dump(record, stream, indent=2, sort_keys=True)
        except OSError as error:
            raise StepError("Unsafe upgrade report destination") from error
    owner.browser_upgrade_processes = (*processes, process)
    return f"{phase} checked Core policy, retained history and no new requests or plugin"
