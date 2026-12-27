"""Opt in only the original Windows QA round-trip case to closed transfer facts."""
from __future__ import annotations
import os
import re

FLAG = "TAOMNI_QA_WINDOWS_HANDOFF_TRACE"
MARK = "original-b004-v1"


def arm(ctx, *, native, system, env=None):
    env = os.environ if env is None else env
    if (native is not True or system != "Windows" or ctx.case_id != "TC-BROWSER-004"
            or FLAG in env or env.get("GITHUB_ACTIONS") != "true"
            or env.get("RUNNER_ENVIRONMENT") != "github-hosted" or env.get("RUNNER_OS") != "Windows"
            or not re.fullmatch(r"[1-9][0-9]{0,19}", env.get("GITHUB_RUN_ID", ""))):
        return
    env[FLAG] = MARK
    ctx.browser_site_original_handoff_trace = True


def disarm(ctx, env=None):
    env = os.environ if env is None else env
    if getattr(ctx,"browser_site_original_handoff_trace",False):
        ctx.browser_site_original_handoff_trace = False
        if env.get(FLAG) == MARK:
            env.pop(FLAG)
