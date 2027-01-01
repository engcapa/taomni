"""Native checks of the live Core plus independently pinned Linux QA observations."""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys

from .console_process import console_kwargs
from native_build import ROOT
from .browser_core_linux import observe_linux_core
from .deadline import remaining_timeout
from .fixtures.browser_cef_linux import SDK_CASE, authorize
from .fixtures.browser_core_only import retained_marker
from .provenance import source_identity
from .steps import StepError

PROBE = ROOT / "qa-ui-auto-tests/native/browser-v2/linux/native_receipts.py"
SDK_PROBE = PROBE.parent.parent / "sdk_receipts.py"


def review(case, pins):
    probe = SDK_PROBE if case == SDK_CASE else PROBE
    if probe.resolve() != probe or not probe.is_file():
        raise StepError("Missing in-tree CEF receipt reader")
    script = hashlib.sha256(probe.read_bytes()).hexdigest()
    # All command arguments are constants or registered IDs. Run-specific
    # names are confined to private QA evidence by the reader.
    process = subprocess.run(
        [sys.executable, "-B", "-E", "-s", str(probe), case], cwd=ROOT,
        input=pins.encode("ascii"), capture_output=True, timeout=remaining_timeout(360),
        env={"PATH": "/usr/bin:/bin", "LC_ALL": "C.UTF-8"},
        **console_kwargs(),
    )
    if process.returncode or not 0 < len(process.stdout) <= 16384:
        raise StepError("Linux CEF evidence did not reconcile. Check the pinned runs, inputs and private mounts")
    data = json.loads(process.stdout)
    if (data["case"] != case or data["scriptSha256"] != script
            or data["sandboxGatePassed"] is not False
            or hashlib.sha256(probe.read_bytes()).hexdigest() != script):
        raise StepError("Changed Linux CEF observer or inconsistent observation")
    if case == SDK_CASE:
        if (data["receipts"].keys() != {"cpu", "upgrade"} or data["lifecycleVerified"] is not True
                or data["fixtureReleased"] is not False or data["desktopReadPixels"] is not True
                or data["retained"] is not True or data["guardsComplete"] is not True
                or len(data["operations"]) != 8 or data["reopened"] != 3 or len(data["cold"]) != 3
                or "passed" in data or "offlineMappings" in data):
            raise StepError("Incomplete SDK lifetime evidence or unexpected admission claim")
        return data
    required = {"matrix", "desktop"} if case == "TC-BV2-011" else {"matrix", "replacement", "faults"}
    mapped = data.get("offlineMappings")
    if (type(data["passed"]) is not bool or data["receipts"].keys() != required
            or mapped not in ([], ["direct"], ["host"], ["direct", "host"])
            or (data["passed"] and mapped != ["direct", "host"])):
        raise StepError("Changed Linux CEF observer or inconsistent observation")
    return data


def run(ctx, phase):
    owner, scope, pins = authorize(ctx, phase)
    record = {"case": owner.case_id, "phase": phase, "passed": False}
    try:
        live = observe_linux_core(ctx.session, scope.binary_digest)
        record.update(core=live, retained=retained_marker(owner))
        identity = (live["pid"], live["created"])
        if phase == "startup":
            scope.application = identity
        elif phase == "restart":
            if not scope.application or identity == scope.application:
                raise StepError("Core was not restarted after the Linux CEF observation")
            scope.application = identity
        else:
            if identity != scope.application:
                raise StepError("The Linux QA application changed before the CEF observation")
            record["prototype"] = evidence = review(owner.case_id, pins)
            if phase == "sdk":
                if (evidence["binarySha256"] != scope.binary_digest
                        or evidence["sourceSha256"] != source_identity(ROOT)
                        or evidence["lifecycleVerified"] is not True):
                    raise StepError("SDK lifetime evidence does not match the current Linux desktop")
            elif phase == "engine":
                desktop = evidence["desktop"]
                if (desktop["binarySha256"] != scope.binary_digest
                        or desktop["sourceSha256"] != source_identity(ROOT)
                        or desktop["fixtureReleased"] is not False):
                    raise StepError("The blank desktop receipt does not match the current Linux QA application")
                if evidence["passed"] and desktop["guardsComplete"] is not True:
                    raise StepError("The desktop service observations are incomplete")
            if phase != "sdk" and not evidence["passed"]:
                raise StepError("CEF launch remains blocked. Check mappings, display, desktop and supervision results")
        record["passed"] = True
        scope.current += 1
        return f"{phase} verified against the Linux QA Core"
    finally:
        with (scope.directory / f"cef-{phase}.json").open("x", encoding="utf-8") as stream:
            json.dump(record, stream, indent=2, sort_keys=True)
