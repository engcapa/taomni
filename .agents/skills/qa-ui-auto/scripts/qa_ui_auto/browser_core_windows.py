"""Point-in-time CEF absence checks for owned Windows QA processes."""
from __future__ import annotations

from contextlib import closing
from pathlib import Path, PureWindowsPath

from native_windows_integrity import process_table
from .provenance import digest_file
from .steps import StepError


IMAGE_NAMES = frozenset({
    "taomni_browser.exe", "taomni_browser.dll",
    "libcef.dll", "chrome_elf.dll", "taomni_cef_qa.dll", "taomni_cef_qa.exe",
    "taomni_cef_host_qa.exe", "taomni-plugin-tao-browser.exe", "cefclient.exe",
    "cefsimple.exe", "cef_sandbox.dll", "cef_subprocess.exe",
})


def descendants(rows, core_pid: int, roots: set[int], hosted=None) -> set[int]:
    """Only classify names in the verified QA process tree, without command lines."""
    by_pid = {pid: (parent, name.casefold()) for pid, parent, name in rows}
    parent = core_pid
    if hosted is not None:
        if hosted.app.pid != core_pid or roots != {hosted.browser.pid}:
            raise StepError("The brokered WebView2 receipt belongs to another application")
        hosted.verify(rows)
        parent = hosted.parent
    if core_pid not in by_pid or not roots or any(
        by_pid.get(pid) != (parent, "msedgewebview2.exe") for pid in roots
    ):
        raise StepError("Owned WebView2 roots changed during the Windows startup census")
    # Include both trees even when a runtime broker created the browser.
    owned = {core_pid, *roots}
    while children := {pid for pid, (parent, _) in by_pid.items() if parent in owned} - owned:
        owned.update(children)
    owned.remove(core_pid)
    if any(by_pid[pid][1] in IMAGE_NAMES for pid in owned):
        raise StepError("A CEF process started below the Windows QA application")
    return owned


def mapped_names(pid: int) -> set[str]:
    import psutil
    return {PureWindowsPath(item.path).name.casefold()
            for item in psutil.Process(pid).memory_maps(grouped=True) if item.path}


def _listeners(pid: int) -> set[tuple[str, int]]:
    """Read the verified application's listeners only. Never probe or connect."""
    import psutil
    return {(item.laddr.ip, item.laddr.port)
            for item in psutil.Process(pid).net_connections(kind="tcp")
            if item.status == psutil.CONN_LISTEN}


def observe_core(session, expected: str, *, listeners: set[tuple[str, int]] | None = None) -> dict:
    """Bind the snapshots to live process objects and the candidate binary digest.

    This cannot rule out a short-lived process between observations or replace
    release bundle inspection. No program other than the QA app is opened for
    memory mapping queries. WebView2 is a positive control for a populated tree.
    """
    capture = getattr(session, "capture_windows_owner", None)
    if not callable(capture) or session.transport != "tauri-driver":
        raise StepError("Missing Windows QA driver ownership")
    with closing(capture()) as owner:
        apps = [p for p in owner.held if p.role == "application"]
        roots = {p.pid for p in owner.held if p.role == "WebView2 browser root"}
        if len(apps) != 1 or not roots or any(p.exit_code(0) is not None for p in owner.held):
            raise StepError("Missing live application or WebView2 process")
        app = apps[0]
        binary = Path(session.application).resolve(strict=True)
        if (Path(app.image) != binary or binary.name.casefold() != "taomni.exe"
                or digest_file(binary) != expected):
            raise StepError("Windows QA binary differs from the verified candidate")
        if any(item.name.casefold() in IMAGE_NAMES for item in binary.parent.iterdir()):
            raise StepError("Found an adjacent CEF runtime in the QA application directory")
        hosted = getattr(owner, "hosted", None)
        before = descendants(process_table(), app.pid, roots, hosted)
        images = mapped_names(app.pid)
        if binary.name.casefold() not in images:
            raise StepError("Missing the QA executable in the process image census")
        if images & IMAGE_NAMES:
            raise StepError("The Windows QA application mapped a CEF image")
        if listeners is not None:
            # Keep endpoints in memory only while comparing this owned process.
            listeners.update(_listeners(app.pid))
        after = descendants(process_table(), app.pid, roots, hosted)
        if any(p.exit_code(0) is not None for p in owner.held):
            raise StepError("The Windows QA process changed during observation")
        return {
            "binarySha256": expected, "pid": app.pid, "created": app.created,
            "webview2Roots": len(roots), "mappedNames": len(images),
            "webview2Owner": "driver-and-controller" if hosted is not None else "direct-child",
            "childrenBefore": len(before), "childrenAfter": len(after),
            "adjacentCef": False, "mappedCef": False, "cefChild": False,
        }
