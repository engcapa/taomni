"""Scoped installation-access comparison for one newly materialized QA copy.

Only use with the external operator's installation-specific acknowledgement.
Neither installed versions nor mutable profile/cache paths are eligible.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess

from candidate import EXE, require
from loader_install import INSTALL_SID, compare_readers
from network_sandbox import (READ_EXECUTE, current_user_sid, file_allow_entries,
                             inherited_rx, network_sid, validate_runtime)
from package_qa import Package
from runtime_tree import inventory, verify_for_launch
from sandbox_access import ENGINE_FILES

# The pinned CEF 158.0.7 and 156.0.35 x64 trees share these public names. The package
# inventory additionally checks every size and digest after re-signing.
PUBLIC_NAMES = "d909a15911895e8fd78d09d1fe0839e1a15a1c285545da8b24ee0026aa8165e1"


def public_files(package: Package) -> list[str]:
    names = sorted(inventory(package))
    digest = hashlib.sha256(json.dumps(names, separators=(",", ":")).encode()).hexdigest()
    require(len(names) == 237 and digest == PUBLIC_NAMES, "unexpected public code inventory")
    return names


def check_permissions(runtime: Path, files: list[str], *, applied: bool) -> None:
    validate_runtime(runtime)
    package_sid = network_sid(runtime / EXE)
    user = current_user_sid()
    for name in (".", "locales", *files):
        directory = name in {".", "locales"}
        path = runtime / name
        require(not file_allow_entries(path, package_sid, directory=directory),
                "unexpected package-specific allowance")
        entries = file_allow_entries(path, INSTALL_SID, directory=directory)
        flags = 3 if name == "." else 0x13 if directory else 0x10
        expected = [(flags, READ_EXECUTE)] if applied else []
        require(entries == expected, "installation permission mismatch")
        if applied and not directory:
            require(inherited_rx(path, user, exact=False), "missing user RX on public file")


def authorize_installation_copy(package: Package, runtime: Path) -> dict:
    validate_runtime(runtime)
    files = public_files(package)
    # Cross-check the version-bound path, exact inventory, bootstrap images
    # and Windows trust immediately before the only directory change.
    verify_for_launch(package, runtime)
    check_permissions(runtime, files, applied=False)
    tool = Path(os.environ["SystemRoot"]) / "System32/icacls.exe"
    user = current_user_sid()
    subprocess.run([str(tool), str(runtime), "/grant", f"*{INSTALL_SID}:(OI)(CI)(RX)",
                    f"*{user}:(OI)(CI)(RX)"], check=True, capture_output=True, timeout=60)
    check_permissions(runtime, files, applied=True)
    readers = compare_readers(runtime, control=False)
    expected = {name: True for name in (".", *ENGINE_FILES)}
    require(readers == {"normal": expected, "low": expected}, "installation code unavailable")
    return {"publicNamesSha256": PUBLIC_NAMES, "verifiedFiles": len(files),
            "capability": "lpacChromeInstallFiles", "readerRx": readers}
