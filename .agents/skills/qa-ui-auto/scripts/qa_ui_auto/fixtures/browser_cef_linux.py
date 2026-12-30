"""Bind the Linux CEF prototype checks to a fresh, verified Core owner."""
from __future__ import annotations

import json
import os
from pathlib import Path
import platform
import re

from native_build import ROOT
from ..browser_core_contract import retired_commands
from ..steps import StepError
from .browser_core_only import ORIGINS, Scope, candidate

ENV = "TAOMNI_QA_CEF_LINUX"
SDK_ENV = "TAOMNI_QA_CEF_SDK"
SDK_CASE = "TC-BV2-SDK-001"
CASES = {"TC-BV2-010": "package", "TC-BV2-011": "engine", SDK_CASE: "sdk"}
SDK_FIXTURES = ("reset_db", "browser_cef_sdk")
FIXTURES = ("reset_db", "browser_cef_linux")


def directory(owner):
    target = Path(owner.case_dir).absolute()
    if (owner.case_id not in CASES or owner.cfg["app"]["mode"] != "native"
            or platform.system() != "Linux" or platform.machine() != "x86_64"
            or tuple(owner.fixtures) != (SDK_FIXTURES if owner.case_id == SDK_CASE else FIXTURES)
            or target.name != owner.case_id
            or target.resolve() != target or not target.is_dir()
            or target.parent != Path(owner.report_root).absolute()):
        raise StepError("Linux CEF requires a registered x86_64 Native case and a fresh profile")
    return target


def configured(case=None):
    name = SDK_ENV if case == SDK_CASE else ENV
    pins = os.environ.get(name, "")
    if not re.fullmatch(r"[a-z0-9@=,-]{1,512}", pins):
        raise StepError(f"Set {name} to the independently pinned Linux prototype receipts")
    return pins


def setup(owner):
    target = directory(owner)
    if hasattr(owner, "browser_cef_linux"):
        raise StepError("Duplicate CEF fixture")
    pins = configured(owner.case_id)
    scope = Scope("native", target, retired_commands(ROOT), ORIGINS["Linux"])
    # The same reserved-name and retained-file checks as TC-BV2-009 apply.
    proof = candidate(owner, scope)
    with (target / "cef-core-preflight.json").open("x", encoding="utf-8") as stream:
        json.dump(proof, stream, sort_keys=True)
    owner.browser_cef_linux = (scope, pins)


def authorize(ctx, phase):
    owner = getattr(ctx, "fixture_context", None)
    held = getattr(owner, "browser_cef_linux", None)
    if not held:
        raise StepError("Native CEF observation outside its fixture")
    scope, pins = held
    target = directory(owner)
    steps = ("startup", "restart", CASES[owner.case_id])
    if (not isinstance(scope, Scope) or scope.directory != target
            or ctx.cfg["app"]["mode"] != "native"
            or Path(ctx.case_dir).absolute() != target or scope.current >= len(steps)
            or steps[scope.current] != phase or configured(owner.case_id) != pins):
        raise StepError("Wrong CEF observation phase, owner or input")
    return owner, scope, pins
