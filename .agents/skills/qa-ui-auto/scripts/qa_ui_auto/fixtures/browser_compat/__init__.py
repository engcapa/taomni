"""Native browser comparison cases. All privileged actions are case and phase bound."""
from __future__ import annotations

from contextlib import ExitStack
import errno
import importlib
import json
import os
from pathlib import Path
import platform
import subprocess
import time

from ...steps import StepError
from .package import Package, check

# Tuple order is contractual. Each case gets an independent native session,
# installation, set of fixed tasks and private network authority.
SCENARIOS = {
    1: ("migration", "upgrade"),
    2: ("routes", "routes"),
    3: ("transports", "routes h3"),
    4: ("transports", "routes rtc"),
    5: ("devices", "rtc devices"),
    6: ("diagnostic", "diagnostic"),
    7: ("diagnostic", "diagnostic upgrade"),
    8: ("desktop", "desktop"),
    9: ("tools", "desktop tools"),
    10: ("source", "tools routes"),
    11: ("isolation", "tools desktop"),
    12: ("release", "interruption"),
    13: ("release", "version_pair"),
    14: ("navigation", "desktop"),
    15: ("navigation", "desktop"),
    16: ("operations", "desktop"),
    17: ("media_playback", "desktop"),
    18: ("media_playback", "desktop devices"),
    19: ("relay_desktop", "desktop"),
    20: ("graphics", "desktop"),
    21: ("web_interactions", "desktop"),
    22: ("web_interactions", "desktop"),
    23: ("web_interactions", "desktop"),
    24: ("web_interactions", "desktop"),
    25: ("input_editing", "desktop"),
    26: ("conference", "desktop devices"),
    27: ("conference", "desktop devices rtc"),
    30: ("resilience", "desktop"),
    33: ("stock_network", "routes"),
    34: ("stock_network", "routes"),
    35: ("stock_network", "routes h3 rtc"),
}
PREFIX = "browser_compat_"
CASES = {f"TC-BV2-COMPAT-{n:03}": n for n in SCENARIOS}
PREPARATION = {"windows-observer", "scenario", "lab-access", "lab-trust", "lab-aliases",
               "lab-tls", "lab-origin", "lab-proxies", "lab-service"}


def _failure_kind(exc):
    # Neither the exception text nor an arbitrary subclass name is trusted.
    for kind in (StepError, subprocess.TimeoutExpired, subprocess.CalledProcessError,
                 TimeoutError, PermissionError, FileNotFoundError, OSError, ImportError,
                 KeyError, AttributeError, ValueError, TypeError, RuntimeError, Exception):
        if isinstance(exc, kind):
            return kind.__name__
    return "BaseException"


def required(num):
    first = "release" if num in (12, 13) else "installed"
    return ("reset_db", PREFIX + first, *(PREFIX + k for k in SCENARIOS[num][1].split()))


def authorized(owner):
    case = CASES.get(owner.case_id)
    check(case and owner.cfg["app"]["mode"] == "native" and tuple(owner.fixtures) == required(case),
          "Unexpected native browser case, fixture order or mode")
    env = {k: os.environ.get("TAOMNI_QA_BROWSER_" + k, "") for k in ("COMPAT", "DIAGNOSTIC", "PUBLIC")}
    check(env["COMPAT"] == "1" and env["DIAGNOSTIC"] == ("1" if case in (6, 7) else "")
          and env["PUBLIC"] == ("1" if case == 12 else ""),
          "Run controlled, public and one-shot diagnostic comparisons separately with explicit authorization")
    return case


class Comparison:
    def __init__(self, owner, number):
        self.owner = owner
        self.number = number
        self.stack = ExitStack()
        self.module = importlib.import_module("." + SCENARIOS[number][0], __name__)
        self.plan = self.module.plan(number)
        self.case_dir = Path(owner.case_dir).resolve(strict=True)
        self.start = time.monotonic()
        self.report = self.case_dir / "browser-comparison.jsonl"
        self.events = []
        self.ready = []
        self.package = Package(owner, release=number in (12, 13), require_pair=number in (1, 7))
        self.record("inputs", self.package.descriptor)
        self.preparation = "scenario"
        try:
            if os.name == "nt" and number in (2, 3, 4, 33, 34, 35):
                self.preparation = "windows-observer"
                from .windows_trace import Observation
                Observation(self)
                self.preparation = "scenario"
            self.module.prepare(self)
        except BaseException as exc:
            message = self._failed_preparation(exc)
            if not isinstance(exc, Exception):
                raise
        else:
            return
        # Keep raw messages and their exception chains out of the runner summary.
        raise StepError(message)

    def _failed_preparation(self, exc):
        # ETW has no process owner if setup failed before the first launch.
        # Preserve its independent veto without replacing the original failure.
        stage = self.preparation
        if type(stage) is not str or stage not in PREPARATION:
            stage = "scenario"
        cleanup = []
        try:
            self.stack.close()
        except Exception as error:
            # ExitStack runs every callback and chains their failures. A bound
            # also protects the receipt from malformed or cyclic contexts.
            while error is not None and error is not exc and len(cleanup) < 8:
                cleanup.append(_failure_kind(error))
                error = error.__context__
        primary = dict(stage=stage, failed=_failure_kind(exc))
        if type(exc) is OSError and exc.errno in (errno.EADDRINUSE, 10048):
            primary["reason"] = "address-in-use"
        message = f"Browser preparation failed at {stage} ({primary['failed']})"
        if cleanup:
            message += " with cleanup failures (" + ", ".join(cleanup) + ")"
        try:
            self.record("prepare-failed", dict(**primary, cleanup=cleanup))
        except Exception as error:
            message += f" and receipt failure ({_failure_kind(error)})"
        return message

    def record(self, phase, result):
        # Result objects are constructed by the observer. Never dump page
        # bodies, launch parameters, raw identities, input or exceptions.
        row = dict(case=self.owner.case_id, phase=phase,
                   elapsedMs=round(1000 * (time.monotonic() - self.start)), result=result)
        with self.report.open("x" if phase == "inputs" else "a", encoding="utf-8") as out:
            out.write(json.dumps(row, sort_keys=True, ensure_ascii=True, allow_nan=False) + "\n")

    def perform(self, ctx, phase, active):
        from ..browser_cef_surface import ORIGIN
        check(ctx.fixture_context is self.owner and self.number == authorized(self.owner)
              and self.case_dir == Path(ctx.case_dir).resolve(strict=True)
              and tuple(self.ready) == required(self.number)[1:]
              and ctx.session.execute("return location.origin") == ORIGIN[platform.system()],
              "This comparison belongs to a different native desktop")
        i = len(self.events)
        check(isinstance(phase, str) and i < len(self.plan)
              and self.plan[i] == ("!" if active else "") + phase,
              "Unexpected, replayed or out-of-order browser operation")
        try:
            result = self.module.run(self, ctx, phase)
            check(isinstance(result, dict) and result, "A native observation produced no evidence")
        except BaseException as exc:
            self.record(phase, {"failed": type(exc).__name__})
            raise
        self.record(phase, result)
        self.events.append(phase)
        return f"{self.owner.case_id} {phase} ({i+1}/{len(self.plan)})"


def setup(owner, name):
    num = authorized(owner)
    prior = getattr(owner, "browser_comparison", None)
    if prior is None:
        check(name == required(num)[1], "Missing verified browser installation fixture")
        prior = owner.browser_comparison = Comparison(owner, num)
    check(required(num)[1 + len(prior.ready)] == name, "Unexpected browser fixture dependency")
    prior.ready.append(name)


def teardown(owner):
    instance = owner.browser_comparison
    try:
        instance.stack.close()
    finally:
        # A failed network trace may itself be the result of an early exit.
        # Preserve the independent host evidence and propagate the trace error.
        if os.name == "nt":
            from . import windows_admission
            instance.record("windows-admission", windows_admission.collect(instance.package.home))
            failures = windows_admission.watch_failures(instance.package.home)
            if failures:
                instance.record("windows-watch-failure", failures)
            refusals = windows_admission.token_denials(instance.package.home)
            if refusals:
                instance.record("windows-token-denial", refusals)
        elif os.name == "posix":
            # A quarantined engine may also prevent profile trust removal.
            # Collect the signed host's independent verdict even in that case.
            from . import posix_metrics
            instance.record("retirements", posix_metrics.collect(instance.package.home))
    instance.record("cleanup", {"completed": len(instance.events), "required": len(instance.plan)})
    check(len(instance.events) == len(instance.plan), "Native comparison did not complete every phase")


def fixtures(kind):
    from functools import partial
    keys = {name for n in SCENARIOS for name in required(n)[1:]}
    roots = {PREFIX + "installed", PREFIX + "release"}
    return {name: kind(name, partial(setup, name=name), teardown if name in roots else None)
            for name in sorted(keys)}


def dispatch(ctx, phase, active):
    instance = getattr(ctx.fixture_context, "browser_comparison", None)
    check(isinstance(instance, Comparison), "Missing browser comparison fixture")
    return instance.perform(ctx, phase, active)


def observe(ctx, phase):
    return dispatch(ctx, phase, False)


def action(ctx, phase):
    return dispatch(ctx, phase, True)
