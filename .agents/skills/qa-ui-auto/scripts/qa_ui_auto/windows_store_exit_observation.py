"""Finite evidence from the one isolated app's own SDK logger; no site data."""
from __future__ import annotations
import os
import re
import stat
from pathlib import Path

from .steps import StepError

ENTRY = re.compile(rb"^\[\d{4}-\d{2}-\d{2}\]\[\d{2}:\d{2}:\d{2}\]\[taomni::qa::browser_store\]\[INFO\] "
                   rb"(original regular site release: (?:Normal|Failed|Unconfirmed)|native site binding: OwnedPersistent)$")
KEY = "_qa010_original_sdk_log_position"
MAX = 2 * 1024 * 1024


def observe(fc, phase, checked_stat):
    root = Path(fc.report_root).resolve()
    if (fc.case_id != "TC-BROWSER-010" or fc.cfg["app"]["mode"] != "native" or "reset_db" not in fc.fixtures
            or Path(fc.case_dir).resolve() != root / "TC-BROWSER-010"):
        raise StepError("Expected the original isolated regular store case")
    # Deliberately fixed, not a caller-provided path or a log search. These
    # bytes never leave this function. No browser storage contents are read.
    p = root / "native-appdata" / "com.taomni.app.qa" / "logs" / "Taomni QA.log"
    s = checked_stat(p, root, directory=False)
    if not stat.S_ISREG(s.st_mode) or not s.st_ino or not 0 <= s.st_size <= MAX:
        raise StepError("Isolated original SDK receipt source is unavailable")
    before = fc.values.get(KEY)
    if phase == "record" and before is None:
        fc.values[KEY] = (s.st_dev, s.st_ino, s.st_size)
        return "armed"
    if phase != "compare" or not isinstance(before, tuple) or len(before) != 3:
        raise StepError("Original SDK observation was not armed once before exit")
    dev, inode, offset = before
    if (s.st_dev, s.st_ino) != (dev, inode) or not 0 <= offset <= s.st_size:
        raise StepError("Original SDK receipt log changed or was truncated")
    fd = os.open(p, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_BINARY", 0))
    with os.fdopen(fd, "rb") as f:
        held = os.fstat(f.fileno())
        if (held.st_dev, held.st_ino) != (dev, inode) or held.st_size > MAX:
            raise StepError("Original SDK receipt source was replaced")
        f.seek(offset)
        rows = [m.group(1) for line in f.read(s.st_size-offset).splitlines() if (m := ENTRY.fullmatch(line))]
    # The normal release must be NEW and must precede the replacement's owned
    # regular binding. Wrong logger/phase/duplicate/failed releases never pass.
    if (not rows or rows[0] != b"original regular site release: Normal" or len(rows) < 2
            or any(x != b"native site binding: OwnedPersistent" for x in rows[1:])):
        raise StepError("No single normal release of the original regular site before rebinding")
    return "normal-before-rebind"
