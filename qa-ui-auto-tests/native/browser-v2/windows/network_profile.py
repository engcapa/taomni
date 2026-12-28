"""Track only the new per-runtime network container on the current Windows user."""
from __future__ import annotations

from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
import os
from pathlib import Path
import stat
import winreg

from candidate import EXE, require
from network_sandbox import network_name, network_sid, userenv, validate_runtime
from package_qa import guarded_cleanup
from win_process import api

remove_profile = api(userenv, "DeleteAppContainerProfile", w.LONG, w.LPCWSTR)
MAPPINGS = (r"Software\Classes\Local Settings\Software\Microsoft\Windows"
            r"\CurrentVersion\AppContainer\Mappings")


def observe(name: str, sid: str) -> dict:
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, MAPPINGS + "\\" + sid):
            registered = True
    except FileNotFoundError:
        registered = False
    folder = Path(os.environ["LOCALAPPDATA"]) / "Packages" / name
    return {"registered": registered, "folder": os.path.lexists(folder)}


def verify_folder(folder: Path) -> None:
    """Refuse redirected or shared files, even in the newly assigned profile."""
    require(folder.resolve() == folder, "redirected network profile")
    pending = [folder]
    count = 0
    while pending:
        path = pending.pop()
        meta = path.lstat()
        require(not (meta.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT),
                "link in network profile")
        if stat.S_ISDIR(meta.st_mode):
            pending.extend(path.iterdir())
        else:
            require(stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1, "shared network file")
        count += 1
        require(count < 4096, "unexpected network profile size")


@contextmanager
def network_profile(runtime: Path, record: dict):
    # Each materialization has a new, unpredictable name. No arbitrary SID,
    # container name or cleanup path can be passed to this operation.
    validate_runtime(runtime)
    name = network_name(runtime / EXE)
    sid = network_sid(runtime / EXE)
    require(sid == record["expectedNetworkSid"], "unexpected runtime identity")
    before = observe(name, sid)
    state = record["appContainerLifecycle"] = {"before": before, "restored": False}
    require(not any(before.values()), "pre-existing AppContainer profile")

    def restore():
        require(record.get("remainingAfterCleanup") == [], "unconfirmed Job cleanup")
        validate_runtime(runtime)
        require(network_sid(runtime / EXE) == sid, "network profile scope changed")
        created = state["afterExit"] = observe(name, sid)
        if any(created.values()):
            if created["folder"]:
                verify_folder(Path(os.environ["LOCALAPPDATA"]) / "Packages" / name)
            # Use Windows' documented profile cleanup API. Never edit registry
            # mappings or recursively remove a user profile ourselves.
            result = remove_profile(name)
            state["removeResult"] = f"0x{result & 0xffffffff:08X}"
        state["afterCleanup"] = observe(name, sid)
        state["restored"] = state["afterCleanup"] == before
        require(state["restored"], "QA network AppContainer was not removed")

    with guarded_cleanup("engine and network profile cleanup failed", restore):
        yield
