"""Keep the running Core-only application separate from the signed CEF probe."""
from __future__ import annotations

import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

from ..console_process import console_kwargs
from native_build import ROOT
from ..browser_core_contract import retired_commands
from ..browser_core_windows import observe_core
from ..deadline import remaining_timeout
from ..steps import StepError
from .browser_core_only import ORIGINS, Scope, candidate, retained_marker

CASES = {
    "TC-BV2-WIN-001": ("browser_cef_windows", "TAOMNI_QA_CEF_WINDOWS", "offline-osr"),
    "TC-BV2-WIN-002": ("browser_cef_windows_ac", "TAOMNI_QA_CEF_WINDOWS_AC", "offline-ac-osr"),
    "TC-BV2-WIN-003": ("browser_cef_windows_engine", "TAOMNI_QA_CEF_WINDOWS_ENGINE", "signed-routes"),
}
PROBE = ROOT / "qa-ui-auto-tests/native/browser-v2/windows/review_offscreen.py"


def authorize(owner):
    target = Path(owner.case_dir).absolute()
    if owner.case_id not in CASES:
        raise StepError("Unexpected Windows CEF case")
    fixture, variable, _ = CASES[owner.case_id]
    pins = os.getenv(variable, "")
    pattern = r"[a-f0-9]{16},[a-f0-9]{16}(?:,[a-f0-9]{64}){5}"
    if owner.case_id == "TC-BV2-WIN-003":
        pattern += ";" + pattern
    if (tuple(owner.fixtures) != ("reset_db", fixture)
            or owner.cfg["app"]["mode"] != "native" or platform.system() != "Windows"
            or platform.machine() != "AMD64" or not target.is_dir() or target.resolve() != target
            or target.name != owner.case_id or target.parent != Path(owner.report_root).absolute()
            or not re.fullmatch(pattern, pins)):
        raise StepError("Expected isolated Windows x64 QA and pinned CEF build, controller and run receipts")
    return target, pins


def setup(owner):
    target, pins = authorize(owner)
    if hasattr(owner, "browser_cef_windows"):
        raise StepError("Duplicate Windows CEF fixture")
    scope = Scope("native", target, retired_commands(ROOT), ORIGINS["Windows"])
    proof = candidate(owner, scope)
    with (target / "cef-core-preflight.json").open("x", encoding="utf-8") as stream:
        json.dump(proof, stream)
    owner.browser_cef_windows = (scope, pins)


def run(ctx, phase):
    owner = getattr(ctx, "fixture_context", None)
    if not hasattr(owner, "browser_cef_windows"):
        raise StepError("Missing Windows CEF observation owner")
    scope, pins = owner.browser_cef_windows
    target, configured = authorize(owner)
    steps = ("startup", "restart", "routes" if owner.case_id == "TC-BV2-WIN-003" else "osr")
    if (target != scope.directory or pins != configured or Path(ctx.case_dir).absolute() != target
            or ctx.cfg["app"]["mode"] != "native" or scope.current >= len(steps)
            or steps[scope.current] != phase):
        raise StepError("Wrong Windows CEF observation order, source or owner")
    core = observe_core(ctx.session, scope.binary_digest)
    identity = (core["pid"], core["created"])
    evidence = {"core": core, "retained": retained_marker(owner)}
    if phase == "restart" and identity == scope.application:
        raise StepError("QA Core was not restarted")
    if phase in ("osr", "routes"):
        if identity != scope.application or PROBE.resolve(strict=True) != PROBE:
            raise StepError("Windows CEF owner or probe changed")
        flags = {"TC-BV2-WIN-002": ["--standard-comparison"],
                 "TC-BV2-WIN-003": ["--engine-routes"]}.get(owner.case_id, [])
        process = subprocess.run([sys.executable, "-B", "-E", "-s", str(PROBE), *flags], cwd=ROOT,
                                 input=pins.encode("ascii"), capture_output=True, timeout=remaining_timeout(120),
                                 **console_kwargs())
        if process.returncode or not 0 < len(process.stdout) < 16384:
            raise StepError("Windows CEF signed OSR evidence is incomplete or mismatched")
        result = json.loads(process.stdout)
        if result["case"] != owner.case_id or result["scope"] != CASES[owner.case_id][2]:
            raise StepError("Unexpected Windows CEF evidence")
        evidence["routes" if phase == "routes" else "offscreen"] = result
    with (target / f"cef-{phase}.json").open("x", encoding="utf-8") as stream:
        json.dump(evidence, stream)
    scope.application = identity
    scope.current += 1
    return f"Windows QA Core and {phase} observations verified"
