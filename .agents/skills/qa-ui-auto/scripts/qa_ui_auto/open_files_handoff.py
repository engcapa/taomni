"""Native OS file-handoff verb for single-instance reuse verification."""

from __future__ import annotations

import json
import os
import platform
import subprocess
from pathlib import Path
from typing import Any

from .deadline import budget_time as time, remaining_timeout
from .evidence import text_tail
from .steps import StepError


def _resolve_report_scoped_path(raw: str, report_root: Path) -> Path:
    candidate = Path(raw).expanduser()
    try:
        if candidate.exists() or candidate.is_symlink():
            resolved = candidate.resolve(strict=True)
        else:
            resolved = candidate.parent.resolve(strict=True) / candidate.name
    except OSError as exc:
        raise StepError(f"host_open_files_in_running_app: cannot resolve {raw}: {exc}") from exc
    if not resolved.is_relative_to(report_root):
        raise StepError(
            f"host_open_files_in_running_app: path must stay inside report root {report_root}: {resolved}"
        )
    return resolved


def run(ctx: Any, args: Any) -> str:
    """Launch the verified QA executable with file arguments against the active isolated profile."""
    if not isinstance(args, dict):
        raise StepError("host_open_files_in_running_app: expected {paths, timeout_sec?}")
    raw_paths = args.get("paths")
    if not isinstance(raw_paths, list) or not raw_paths or not all(isinstance(p, str) and p.strip() for p in raw_paths):
        raise StepError("host_open_files_in_running_app: paths must be a non-empty list of strings")
    timeout_raw = args.get("timeout_sec", 20)
    if not isinstance(timeout_raw, (int, float)) or timeout_raw <= 0:
        raise StepError("host_open_files_in_running_app: timeout_sec must be a positive number")
    timeout_sec = remaining_timeout(float(timeout_raw))

    application = getattr(ctx.session, "application", None)
    if application is None:
        raise StepError("host_open_files_in_running_app: native session has no application binary")
    app_path = Path(application).resolve()
    if not app_path.is_file():
        raise StepError(f"host_open_files_in_running_app: QA executable not found: {app_path}")

    report_root = ctx.case_dir.parent.resolve()
    resolved_paths = [str(_resolve_report_scoped_path(p, report_root)) for p in raw_paths]

    started = time.monotonic()
    try:
        completed = subprocess.run(
            [str(app_path), *resolved_paths],
            capture_output=True,
            text=True,
            timeout=timeout_sec,
            env=dict(os.environ),
        )
    except subprocess.TimeoutExpired as exc:
        raise StepError(
            f"host_open_files_in_running_app: secondary launch did not hand off and exit within {timeout_sec:.1f}s"
        ) from exc
    except OSError as exc:
        raise StepError(f"host_open_files_in_running_app: failed to spawn {app_path}: {exc}") from exc

    duration_ms = round((time.monotonic() - started) * 1000, 1)
    entry = {
        "platform": platform.system().lower(),
        "application": str(app_path),
        "paths": resolved_paths,
        "returncode": completed.returncode,
        "durationMs": duration_ms,
        "stdoutTail": text_tail(completed.stdout or ""),
        "stderrTail": text_tail(completed.stderr or ""),
        "verifiedAtUnixMs": int(time.time() * 1000),
    }
    artifact = ctx.case_dir / "native-open-files-handoff.json"
    records: list[dict[str, Any]] = []
    if artifact.exists():
        try:
            loaded = json.loads(artifact.read_text(encoding="utf-8"))
            if isinstance(loaded, list):
                records = loaded
        except (OSError, json.JSONDecodeError):
            records = []
    records.append(entry)
    artifact.write_text(json.dumps(records, indent=2, ensure_ascii=False, sort_keys=True) + "\n", encoding="utf-8")

    if completed.returncode != 0:
        raise StepError(
            f"host_open_files_in_running_app: secondary process exited with {completed.returncode} "
            f"(stderr={entry['stderrTail']!r})"
        )
    return f"handed off {len(resolved_paths)} path(s) to running QA app in {duration_ms}ms"
