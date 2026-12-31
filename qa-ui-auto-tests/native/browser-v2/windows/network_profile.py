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
from network_sandbox import free_sid, network_name, network_sid, userenv, validate_runtime
from package_qa import guarded_cleanup
from win_process import PTR, api, display_sid

create_profile = api(userenv, "CreateAppContainerProfile", w.LONG, w.LPCWSTR,
                     w.LPCWSTR, w.LPCWSTR, PTR, w.DWORD, c.POINTER(PTR))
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
def network_profile(runtime: Path, record: dict, *, precreate: bool = False):
    # Each materialization has a new, unpredictable name. No arbitrary SID,
    # container name or cleanup path can be passed to this operation.
    validate_runtime(runtime)
    name = network_name(runtime / EXE)
    sid = network_sid(runtime / EXE)
    require(sid == record["expectedNetworkSid"], "unexpected runtime identity")
    before = observe(name, sid)
    state = record["appContainerLifecycle"] = {"before": before, "restored": False}
    require(not any(before.values()), "pre-existing AppContainer profile")
    yielded = False

    def restore():
        if yielded:
            require(record.get("remainingAfterCleanup") == [], "unconfirmed Job cleanup")
        validate_runtime(runtime)
        require(network_sid(runtime / EXE) == sid, "network profile scope changed")
        created = state["afterExit"] = observe(name, sid)
        if any(created.values()):
            if created["folder"]:
                verify_folder(Path(os.environ["LOCALAPPDATA"]) / "Packages" / name)
            # Use Windows' documented profile cleanup API. Never edit registry
            # mappings or recursively remove a user profile ourselves.
            removed = remove_profile(name)
            state["removeResult"] = f"0x{removed & 0xffffffff:08X}"
        state["afterCleanup"] = observe(name, sid)
        state["restored"] = state["afterCleanup"] == before
        require(state["restored"], "QA network AppContainer was not removed")

    # The inert loader and the explicit no-fixture comparison may provision
    # an empty profile. Normal CEF launches still exercise broker creation.
    # Ownership starts only on successful creation. Never delete a profile
    # that raced our initial check and already existed at the platform call.
    allocated = PTR()
    if precreate:
        result = create_profile(name, "Taomni isolated QA", "Temporary offline control",
                                None, 0, c.byref(allocated))
        record["createResult"] = f"0x{result & 0xffffffff:08X}"
        require(result == 0, "isolated network profile creation failed")
    with guarded_cleanup("engine and network profile cleanup failed", restore):
        if precreate:
            try:
                require(allocated.value and display_sid(allocated.value) == sid,
                        "incorrect network package identity")
            finally:
                if allocated.value:
                    free_sid(allocated)
            state["beforeProcess"] = observe(name, sid)
            require(state["beforeProcess"] == {"registered": True, "folder": True},
                    "incomplete network profile creation")
            verify_folder(Path(os.environ["LOCALAPPDATA"]) / "Packages" / name)
        yielded = True
        yield
