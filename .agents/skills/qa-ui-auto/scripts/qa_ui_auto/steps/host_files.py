"""Host-file verbs shared with native mode for runner-host fixtures.

The VNC fixture's event log and command file live on the runner host, so a
case can prove what reached the "remote" (and drive it) the same way in both
modes. Browser-mode application files live in the in-browser VFS, never on
the host, so here both verbs are confined to the run's report root: they can
reach fixture files, never stand in for a native disk-effect proof.
"""

from __future__ import annotations

import hashlib
import json
import platform
import time
from pathlib import Path
from typing import Any

from . import StepContext, StepError, verb


def _report_root_path(ctx: StepContext, args: Any, name: str) -> None:
    if not isinstance(args, dict) or "path" not in args:
        raise StepError(f"{name}: expected {{path, ...}}")
    root = ctx.case_dir.parent.resolve()
    target = Path(str(args["path"])).expanduser().resolve()
    if not target.is_relative_to(root):
        raise StepError(f"{name}: browser mode reads/writes only inside the report root {root}")


def write_host_file(case_dir: Path, args: Any) -> str:
    """Simulate an external editor by writing text or an existing runner fixture."""
    if not isinstance(args, dict) or set(args) not in ({"path", "text"}, {"path", "copy_from"}):
        raise StepError("host_write_file: expected {path, text} or {path, copy_from}")
    report_root = case_dir.parent.resolve()
    requested = Path(str(args["path"])).expanduser()
    try:
        target = requested.resolve()
        target.parent.resolve(strict=True)
    except (OSError, RuntimeError) as exc:
        raise StepError(f"host_write_file: cannot resolve {requested}: {exc}") from exc
    if not target.is_relative_to(report_root):
        raise StepError(f"host_write_file: target must stay inside report root {report_root}")

    if "copy_from" in args:
        source = Path(str(args["copy_from"])).expanduser().resolve()
        if not source.is_relative_to(report_root) or not source.is_file():
            raise StepError(f"host_write_file: copy_from must be a file inside report root {report_root}")
        payload = source.read_bytes()
    else:
        payload = str(args["text"]).encode("utf-8")
    before = hashlib.sha256(target.read_bytes()).hexdigest() if target.exists() else None
    target.write_bytes(payload)
    after = hashlib.sha256(target.read_bytes()).hexdigest()

    artifact = case_dir / "native-host-write-observations.json"
    observations: list[dict[str, Any]] = []
    if artifact.exists():
        try:
            loaded = json.loads(artifact.read_text(encoding="utf-8"))
            if isinstance(loaded, list):
                observations = loaded
        except (OSError, json.JSONDecodeError):
            pass
    observations.append({
        "platform": platform.system().lower(),
        "path": str(target),
        "byteLength": len(payload),
        "sha256Before": before,
        "sha256After": after,
        "verifiedAtUnixMs": int(time.time() * 1000),
    })
    artifact.write_text(json.dumps(observations, indent=2, sort_keys=True), encoding="utf-8")
    return f"host wrote {target} ({len(payload)} bytes, sha256 {after[:12]})"


@verb("host_write_file")
def step_host_write_file(ctx: StepContext, args: Any) -> None:
    if ctx.dry_run:
        return
    _report_root_path(ctx, args, "host_write_file")
    ctx.case_dir.mkdir(parents=True, exist_ok=True)
    write_host_file(ctx.case_dir, args)


@verb("assert_file_contains")
def step_assert_file_contains(ctx: StepContext, args: Any) -> None:
    if ctx.dry_run:
        return
    from ..native_steps import _assert_file_contains

    _report_root_path(ctx, args, "assert_file_contains")
    _assert_file_contains(ctx, args)  # type: ignore[arg-type]

def _report_file(ctx: StepContext, args: Any, name: str) -> Path:
    if not isinstance(args, dict) or "path" not in args:
        raise StepError(f"{name}: expected {{path, ...}}")
    root = ctx.case_dir.parent.resolve()
    target = Path(str(args["path"])).expanduser().resolve()
    if not target.is_relative_to(root):
        raise StepError(f"{name}: browser mode reads only inside the report root {root}")
    return target


@verb("assert_file_absent")
def step_assert_file_absent(ctx: StepContext, args: Any) -> None:
    """The path must not exist (a marker written only by the action under test)."""
    if ctx.dry_run:
        return
    target = _report_file(ctx, args, "assert_file_absent")
    timeout = float(args.get("timeout_sec", 5))
    deadline = time.monotonic() + timeout
    while True:
        if not target.exists():
            return
        if time.monotonic() >= deadline:
            raise StepError(f"assert_file_absent failed: {target} exists")
        time.sleep(0.1)


@verb("assert_file_not_contains")
def step_assert_file_not_contains(ctx: StepContext, args: Any) -> None:
    """The file may exist (empty or with earlier records) but must not contain text."""
    if ctx.dry_run:
        return
    if not isinstance(args, dict) or "contains" not in args:
        raise StepError("assert_file_not_contains: expected {path, contains}")
    target = _report_file(ctx, args, "assert_file_not_contains")
    expected = str(args["contains"])
    timeout = float(args.get("timeout_sec", 5))
    deadline = time.monotonic() + timeout
    state = "not read"
    while True:
        try:
            body = target.read_text(encoding="utf-8", errors="replace")
        except (FileNotFoundError, PermissionError) as exc:
            state = f"{type(exc).__name__}: {exc}"
        else:
            if expected not in body:
                return
            state = f"len={len(body)}"
        if time.monotonic() >= deadline:
            raise StepError(f"assert_file_not_contains failed: {target} ({state}) contains {expected!r}")
        time.sleep(0.2)
