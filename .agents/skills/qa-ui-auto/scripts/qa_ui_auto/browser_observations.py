"""Cross-mode observations for the unified browser link dispatcher.

`assert_system_open` counts external system-browser dispatches for one URL.
Browser mode reads the stub's `window.__taomniExternalOpens`; native mode reads
the per-case `$BROWSER` recorder log (or any host log the fixture provides).
Neither substitutes for the other's evidence: native counts real OS dispatches,
browser counts the trusted shell's stub calls.
"""
from __future__ import annotations

import hashlib
import json
import os
import stat
import sys
import time
from pathlib import Path
from typing import Any


def _norm(value: str) -> str:
    return value.strip().rstrip("/")


def browser(ctx: Any, args: Any) -> str:
    from .steps import StepError

    if not isinstance(args, dict) or not isinstance(args.get("url"), str):
        raise StepError("assert_system_open: expected {url, count?}")
    url, expected = args["url"], int(args.get("count", 1))
    if getattr(ctx, "dry_run", False):
        return "dry-run: system-open count not observed"
    deadline = time.monotonic() + float(args.get("timeout_sec", 10))
    seen: list[str] = []
    while True:
        opens = ctx.page.evaluate("() => window.__taomniExternalOpens || []")
        if not isinstance(opens, list):
            opens = []
        seen = [str(item) for item in opens]
        if sum(1 for item in seen if _norm(item) == _norm(url)) == expected:
            return f"browser stub recorded {expected} system open(s) for {url}"
        if time.monotonic() >= deadline:
            raise StepError(
                f"assert_system_open: expected {expected} browser stub open(s) of {url}, observed {seen!r}"
            )
        time.sleep(0.1)


def native(ctx: Any, args: Any) -> str:
    from .steps import StepError

    if not isinstance(args, dict) or not isinstance(args.get("url"), str) or not isinstance(args.get("log"), str):
        raise StepError("assert_system_open: native requires {url, log, count?}")
    url, expected = args["url"], int(args.get("count", 1))
    if getattr(ctx, "dry_run", False):
        return "dry-run: system-open count not observed"
    log = Path(args["log"])
    deadline = time.monotonic() + float(args.get("timeout_sec", 10))
    state = "not read"
    while True:
        try:
            lines = [line for line in log.read_text(encoding="utf-8", errors="replace").splitlines() if line.strip()]
        except (FileNotFoundError, PermissionError) as exc:
            state = f"{type(exc).__name__}: {exc}"
            lines = []
        else:
            state = f"lines={len(lines)}"
        hits = [line for line in lines if _norm(line) == _norm(url)]
        if len(hits) == expected:
            return f"native {log.name} recorded {expected} OS browser open(s) for {url}"
        if time.monotonic() >= deadline:
            raise StepError(
                f"assert_system_open: expected {expected} OS open(s) of {url} in {log} ({state}), observed {lines!r}"
            )
        time.sleep(0.2)


def save_path_browser(ctx: Any, args: Any) -> str:
    """Answer the browser-mode Save-as prompt for a browser download offer."""
    from .steps import StepError

    if not isinstance(args, dict) or args.get("action") not in {"choose", "cancel"}:
        raise StepError("save_download_path: expected {action: choose|cancel, path?}")
    if getattr(ctx, "dry_run", False):
        return "dry-run: save dialog not operated"
    action = args["action"]
    path = args.get("path")
    if action == "choose" and (not isinstance(path, str) or not path):
        raise StepError("save_download_path: choose requires path")
    ctx.page.locator('[data-testid="text-input-dialog-input"]').wait_for(state="visible", timeout=15000)
    if action == "cancel":
        ctx.page.locator('[data-testid="text-input-dialog-cancel"]').click()
        return "browser Save-as prompt cancelled; no task created"
    ctx.page.locator('[data-testid="text-input-dialog-input"]').fill(path)
    ctx.page.locator('[data-testid="text-input-dialog-confirm"]').click()
    return f"browser Save-as prompt accepted {path}"


def save_path_native(ctx: Any, args: Any) -> str:
    """Operate the real native Save chooser started by a browser download offer."""
    from .file_dialog import run
    from .steps import StepError

    if not isinstance(args, dict) or args.get("action") not in {"choose", "cancel"}:
        raise StepError("save_download_path: expected {action: choose|cancel, path?}")
    if getattr(ctx, "dry_run", False):
        return "dry-run: save dialog not operated"
    from .browser_offer_caption import original_caption
    request: dict[str, Any] = {"kind": "save", "action": args["action"], "title": original_caption(ctx, args)}
    if args.get("path"):
        request["path"] = args["path"]
    return run(ctx, request)


def browser_download(ctx: Any, args: Any) -> str:
    from .steps import StepError

    if not isinstance(args, dict) or not isinstance(args.get("path"), str):
        raise StepError("assert_browser_download: expected {path, sha256?|absent, size?}")
    if args.get("origin_marker"):
        raise StepError("assert_browser_download: origin metadata requires native mode")
    path = args["path"]
    absent = bool(args.get("absent", False))
    expected_sha = args.get("sha256")
    expected_size = int(args["size"]) if args.get("size") is not None else None
    if not absent and not isinstance(expected_sha, str):
        raise StepError("assert_browser_download: completed download needs sha256")
    if getattr(ctx, "dry_run", False):
        return "dry-run: download artifact not observed"
    deadline = time.monotonic() + float(args.get("timeout_sec", 20))
    state = "not read"
    while True:
        raw = ctx.page.evaluate("() => localStorage.getItem('taomni.browser.stub.state.v1')")
        try:
            data = json.loads(raw) if raw else {}
        except json.JSONDecodeError:
            data = {}
        tasks = [task for task in (data.get("downloads") or []) if task.get("targetPath") == path]
        if absent:
            if not tasks:
                return f"browser stub has no download task targeting {path}"
            state = f"tasks={[(t.get('state'), t.get('receivedBytes')) for t in tasks]}"
        else:
            for task in tasks:
                if (task.get("state") == "completed" and task.get("actualSha256") == expected_sha
                        and (expected_size is None or (task.get("receivedBytes") == expected_size and task.get("totalBytes") == expected_size))):
                    return f"browser stub completed {path} ({task.get('receivedBytes')} bytes, sha256 {expected_sha[:12]})"
            state = f"tasks={[(t.get('state'), t.get('receivedBytes'), t.get('actualSha256')) for t in tasks]}"
        if time.monotonic() >= deadline:
            raise StepError(f"assert_browser_download failed for {path} ({state})")
        time.sleep(0.2)


def download_marker(target: Path, origin: str, digest: str, fd: int) -> bool:
    """Independently observe metadata; never mark an artifact or read a profile."""

    try:
        if sys.platform == "win32":
            with open(str(target) + ":Zone.Identifier", "rb") as stream:
                return b"ZoneId=3" in stream.read(1024).splitlines()
        if sys.platform == "darwin":
            from .macos_quarantine import has_quarantine
            return has_quarantine(fd)
        if sys.platform.startswith("linux"):
            return (os.getxattr(fd, "user.xdg.origin.url").decode() == origin
                    and os.getxattr(fd, "user.taomni.sha256").decode() == digest)
    except (OSError, UnicodeError):
        return False
    return False


def native_download(ctx: Any, args: Any) -> str:
    from .steps import StepError

    if not isinstance(args, dict) or not isinstance(args.get("path"), str):
        raise StepError("assert_browser_download: expected {path, sha256?|absent, size?}")
    target = Path(args["path"]).expanduser()
    absent = bool(args.get("absent", False))
    expected_sha = args.get("sha256")
    expected_size = int(args["size"]) if args.get("size") is not None else None
    if not absent and not isinstance(expected_sha, str):
        raise StepError("assert_browser_download: completed download needs sha256")
    if getattr(ctx, "dry_run", False):
        return "dry-run: download artifact not observed"
    deadline = time.monotonic() + float(args.get("timeout_sec", 25))
    state = "not read"
    while True:
        exists = os.path.lexists(target)
        if absent:
            if not exists:
                return f"download target absent on disk: {target}"
            state = "an object still exists at the intended destination"
        elif exists:
            # Require the actual published regular file. Do not follow a link,
            # inspect a private profile, or read metadata on replacement bytes.
            before = target.lstat()
            if not stat.S_ISREG(before.st_mode) or target.is_symlink():
                raise StepError("download destination is not the published regular file")
            flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
            with os.fdopen(os.open(target, flags), "rb") as stream:
                opened = os.fstat(stream.fileno())
                # Darwin/Linux have descriptor-identifiable inodes. Preserve the
                # Windows ADS check even on filesystems without POSIX inode IDs.
                same_identity_required = os.name == "posix"
                if not stat.S_ISREG(opened.st_mode) or (same_identity_required and not os.path.samestat(before, opened)):
                    raise StepError("download destination changed before inspection")
                checksum, size = hashlib.sha256(), 0
                while chunk := stream.read(256 * 1024):
                    checksum.update(chunk)
                    size += len(chunk)
                digest = checksum.hexdigest()
                if digest == expected_sha and (expected_size is None or size == expected_size):
                    if args.get("origin_marker") and not download_marker(target, args["origin_marker"], digest, stream.fileno()):
                        raise StepError("published download is missing its required OS origin marker")
                    final = target.lstat()
                    now = os.fstat(stream.fileno())
                    if not stat.S_ISREG(final.st_mode) or (same_identity_required and not os.path.samestat(opened, final)):
                        raise StepError("download destination changed during inspection")
                    if (opened.st_size, opened.st_mtime_ns) != (now.st_size, now.st_mtime_ns):
                        raise StepError("download bytes changed during inspection")
                    return f"disk verified {target} ({size} bytes, sha256 {digest[:12]})"
                state = f"exists size={size} sha256={digest}"
        else:
            state = "missing"
        if time.monotonic() >= deadline:
            raise StepError(f"assert_browser_download failed for {target} ({state})")
        time.sleep(0.25)
