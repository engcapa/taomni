"""Read-only CEF startup directory for the isolated NetworkService comparison."""
from __future__ import annotations

import os
from pathlib import Path
import re
import stat
import subprocess

from candidate import EXE, require
from package_qa import PROFILE
from network_sandbox import READ_EXECUTE, file_allow_entries, network_sid, validate_runtime


def directory(cwd: Path, runtime: Path) -> Path:
    validate_runtime(runtime)
    owner = runtime.parent / PROFILE if runtime.name.startswith("g-") else runtime.parents[3]
    require(cwd.parent == owner and re.fullmatch(r"run-[0-9a-f]{16}", cwd.name)
            and cwd.resolve(strict=True) == cwd and cwd.is_dir(), "wrong network startup owner")
    return cwd / "network-startup"


def check_directory(cwd: Path, runtime: Path) -> None:
    root = directory(cwd, runtime)
    sid = network_sid(runtime / EXE)
    dictionaries = root / "Dictionaries"
    for path in (root, dictionaries):
        require(path.is_dir() and path.resolve(strict=True) == path and not path.lstat().st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT,
                "redirected network startup directory")
        require(file_allow_entries(path, sid, directory=True) == [(0, READ_EXECUTE)],
                "unexpected network startup access")
    require(list(root.iterdir()) == [dictionaries] and not any(dictionaries.iterdir()),
            "unexpected network startup data")
    for path in (cwd, cwd / "profile", cwd / "profile/Local State"):
        require(not file_allow_entries(path, sid, directory=path.name != "Local State"),
                "network startup permission escaped its empty directories")


def prepare_directory(cwd: Path, runtime: Path) -> None:
    # No inheritance, writable cache, profile data, or shared capability.
    # Chromium remains responsible for brokering the network context itself.
    root = directory(cwd, runtime)
    root.mkdir()
    dictionaries = root / "Dictionaries"
    dictionaries.mkdir()
    sid = network_sid(runtime / EXE)
    tool = Path(os.environ["SystemRoot"]) / "System32/icacls.exe"
    for path in (root, dictionaries):
        require(path.resolve(strict=True) == path and not path.lstat().st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT
                and not file_allow_entries(path, sid, directory=True), "not a fresh startup directory")
        subprocess.run([str(tool), str(path), "/grant", f"*{sid}:(RX)"],
                       check=True, capture_output=True, timeout=30)
    check_directory(cwd, runtime)
