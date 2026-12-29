"""Point-in-time checks around one fixed negative Agent call, no control channel."""
import json
from pathlib import Path
import re

from native_build import QA_APP_ID

from .browser_core_windows import observe_core
from .browser_upgrade_observation import candidate_windows
from .fixtures.browser_residue import AGENT_CASE
from .steps import StepError


def observe_agent_boundary(ctx, phase, record):
    owner = ctx.fixture_context
    case_dir = Path(ctx.case_dir).absolute()
    report = Path(owner.report_root).absolute()
    if (owner.case_id != AGENT_CASE or phase not in ("before-agent", "after-agent")
            or case_dir != report / AGENT_CASE or case_dir.resolve() != case_dir
            or case_dir != Path(owner.case_dir).absolute()):
        raise StepError("Unexpected Agent observation scope")
    identity = json.loads((report / "native-isolation.json").read_bytes())
    if (identity.get("identifier") != QA_APP_ID
            or not re.fullmatch(r"[0-9a-f]{64}", str(identity.get("binary_sha256", "")))):
        raise StepError("The Agent check requires the run-owned QA binary identity")

    listeners = set()
    core = observe_core(ctx.session, identity["binary_sha256"], listeners=listeners)
    windows = candidate_windows(ctx.session)
    record.update(core=core, nativeWindows=windows, coreListenerCount=len(listeners))
    snapshot = (core["pid"], core["created"], core["binarySha256"], frozenset(listeners), windows)
    previous = getattr(owner, "browser_agent_before", None)
    if phase == "before-agent":
        if previous is not None:
            raise StepError("The Agent baseline cannot be replaced")
        owner.browser_agent_before = snapshot
        return
    if previous is None or getattr(owner, "browser_agent_complete", False):
        raise StepError("The Agent check requires one fresh baseline")
    if snapshot != previous:
        raise StepError("The owned process, windows or listening endpoints changed")
    owner.browser_agent_complete = True
    record.update(sameApplication=True, sameWindows=True, sameCoreListeners=True)
