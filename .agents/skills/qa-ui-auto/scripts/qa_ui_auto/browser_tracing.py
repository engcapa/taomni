"""Own browser trace recording without adding DOM snapshots to frame probes."""
import os
from pathlib import Path
import sys
import time
from typing import Any

from .storage_evidence import PRIVATE_CASES


def start(context: Any, case: dict) -> dict:
    if case.get("id") in PRIVATE_CASES:
        # Even traces without screenshots record fill arguments.
        return {"started": False, "screenshots": False, "snapshots": False, "sources": False}
    # Playwright captures the entire DOM around each locator action. The CPU
    # profiles show captureSnapshot/visitNode inside measured frame gaps. Keep
    # action/network/console tracing, but exclude this observer work from file
    # responsiveness cases. Failure screenshots/HTML are captured separately.
    measures_frames = any(
        isinstance(step, dict) and "measure_workspace_file_open" in step
        for step in case.get("steps", [])
    )
    options = {"screenshots": not measures_frames, "snapshots": not measures_frames, "sources": False}
    try:
        context.tracing.start(**options)
        return {**options, "started": True}
    except Exception as error:
        return {**options, "started": False, "error": str(error)}


def stop(context: Any, case_dir: Path, report_root: Path, failure: dict | None,
         *, cleanup: dict | None = None) -> None:
    try:
        trace_path = case_dir / "trace.zip"
        context.tracing.stop(**({"path": str(trace_path)} if failure is not None else {}))
        if failure is not None:
            failure.setdefault("artifacts", {})["trace"] = trace_path.relative_to(report_root).as_posix()
    except Exception as error:
        # Diagnostic cleanup cannot replace the original product failure.
        if cleanup is not None:
            cleanup["trace_error"] = type(error).__name__


def finish(context: Any, evidence: Any, case_dir: Path, report_root: Path,
           failure: dict | None, trace: dict) -> None:
    """Release completed Windows pages before the recorder packs their full failure trace."""
    seconds = {}
    cleanup = {"process_id": os.getpid(), "seconds": seconds, "pages_closed": 0, "page_errors": []}
    trace["cleanup"] = cleanup
    started = time.monotonic()
    evidence.close()
    detached = time.monotonic()
    seconds["listeners"] = detached - started
    # The step, console, HTML and screenshot captures have finished. Large
    # renderers can otherwise stay alive throughout the synchronous ZIP write.
    # The recorder belongs to the context and stays active through page close.
    if sys.platform == "win32" and failure is not None:
        for page in list(context.pages):
            try:
                page.close(run_before_unload=False)
                cleanup["pages_closed"] += 1
            except Exception as error:
                # A crashed page can already be gone. Finish the recorder
                # and keep the normal context close as the final owner.
                cleanup["page_errors"].append(type(error).__name__)
    released = time.monotonic()
    seconds["pages"] = released - detached
    if case_dir.name not in PRIVATE_CASES:
        stop(context, case_dir, report_root, failure, cleanup=cleanup)
    exported = time.monotonic()
    seconds["trace"] = exported - released
    try:
        context.close()
    except Exception as error:
        cleanup["context_error"] = type(error).__name__
    seconds["context"] = time.monotonic() - exported
