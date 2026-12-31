"""Two public, disposable metadata fixtures for one authorized native QA case."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import stat

CASE = "TC-AGENT-330"
SAMPLES = (
    ("alpha.csv", b"a,b\nred,11\n", 11, 1704067200000,
     "b2d7af4e62d7c06df3764f14429f8ffd041c7e5ed75e1b3ca41329f6c88f8b48"),
    ("beta.csv", b"fruit,qty\ncherry,20\n", 20, 1704153600000,
     "a5ddaecbddaa185ac1f6d44c449de635e671e7d64fdd39ed8f6ea5d6dcb11838"),
)


def _root(ctx):
    from native_build import QA_APP_ID
    from tauri_webdriver import native_isolation_env

    report = Path(ctx.report_root).resolve()
    cache = Path(native_isolation_env(report)["NEWMOB_CACHE_DIR"])
    if QA_APP_ID != "com.taomni.app.qa" or cache != report / "native-appcache":
        raise RuntimeError("The isolated QA cache is required")
    return cache / QA_APP_ID / "agent-owner-file-pair"


def _exact(path, original, directory=False):
    info = path.lstat()
    if (path.resolve() != path or path.is_symlink() or getattr(info, "st_file_attributes", 0) & 0x400
            or not os.path.samestat(info, original)
            or (directory and not stat.S_ISDIR(info.st_mode))
            or (not directory and (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1))):
        raise RuntimeError("The original file pair changed")
    return info


def _unchanged(root, original, entries):
    _exact(root, original, directory=True)
    if sorted(p.name for p in root.iterdir()) != [item[0] for item in SAMPLES]:
        raise RuntimeError("The file pair folder changed")
    for name, _, length, ms, digest in SAMPLES:
        path = root / name
        info = _exact(path, entries[name])
        if (info.st_size != length or info.st_mtime_ns != ms * 1_000_000
                or hashlib.sha256(path.read_bytes()).hexdigest() != digest):
            raise RuntimeError("The file pair bytes or timestamp changed")


def setup(ctx):
    if ctx.case_id != CASE or getattr(ctx, "agent_file_pair", None) is not None:
        raise RuntimeError("File pair fixture identity mismatch")
    for _, data, length, _, digest in SAMPLES:
        if len(data) != length or hashlib.sha256(data).hexdigest() != digest:
            raise RuntimeError("Unexpected file pair fixture")
    if (ctx.cfg.get("app") or {}).get("mode") == "browser":
        return
    if (ctx.cfg.get("app") or {}).get("mode") != "native":
        raise RuntimeError("A specific QA mode is required")
    root = _root(ctx)
    root.mkdir(mode=0o700, parents=True, exist_ok=False)
    original = root.lstat()
    _exact(root, original, directory=True)
    entries = {}
    for name, data, _, ms, _ in SAMPLES:
        path = root / name
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
        with os.fdopen(os.open(path, flags, 0o600), "wb") as stream:
            stream.write(data)
            stream.flush()
            entries[name] = os.fstat(stream.fileno())
        _exact(root, original, directory=True)
        _exact(path, entries[name])
        os.utime(path, ns=(ms * 1_000_000, ms * 1_000_000))
    ctx.agent_file_pair = (root, original, entries)
    _unchanged(root, original, entries)


def teardown(ctx):
    state = getattr(ctx, "agent_file_pair", None)
    if state is None:
        return
    root, original, entries = state
    if (ctx.case_id != CASE or (ctx.cfg.get("app") or {}).get("mode") != "native"
            or _root(ctx) != root):
        raise RuntimeError("File pair fixture identity mismatch")
    # Refuse changes to either member before considering either removal.
    _unchanged(root, original, entries)
    for name, _, _, _, _ in SAMPLES:
        _exact(root, original, directory=True)
        _exact(root / name, entries[name])
        (root / name).unlink()
    _exact(root, original, directory=True)
    root.rmdir()
    del ctx.agent_file_pair
