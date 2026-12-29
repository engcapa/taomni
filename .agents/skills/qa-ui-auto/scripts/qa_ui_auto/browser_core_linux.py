"""Point-in-time evidence for the Linux Core-only QA executable, not an installer."""
from __future__ import annotations

import os
from pathlib import Path
import re
import subprocess

from native_window_close_x11 import owned_application_pid
from .browser_core_contract import CEF, RUNTIME_FILES, _inspect_image_and_resources
from .provenance import digest_file
from .steps import StepError


def _check_images(names: set[str], source: str) -> None:
    if any(CEF.search(name) or name.casefold() in RUNTIME_FILES for name in names):
        raise StepError(f"Found a CEF image in the Linux {source}")
    if not any(re.fullmatch(r"libwebkit2gtk-4\.1\.so(?:\.\d+)*", name) for name in names):
        raise StepError(f"Missing WebKitGTK positive control in the Linux {source}")


def inspect_linux_package(binary: Path, names: tuple[str, ...]) -> dict:
    """Use the verified image's dynamic table, never ldd or a process from PATH."""
    if binary.name != "taomni" or binary.resolve() != binary or not binary.is_file():
        raise StepError("Expected the unredirected Linux QA binary")
    evidence = _inspect_image_and_resources(binary, names, b"\x7fELF")
    table = subprocess.run(
        ["/usr/bin/readelf", "--wide", "--dynamic", str(binary)],
        capture_output=True, check=True, timeout=15, text=True, env={**os.environ, "LC_ALL": "C"},
    ).stdout
    libs = set(re.findall(r"\(NEEDED\).*?\[([^\]]+)\]", table))
    _check_images(libs, "ELF dependencies")
    return {**evidence, "neededCount": len(libs), "directCef": False, "webkitGtk": True}


def _children(app) -> int:
    # Inspect only descendants of the verified executable. No URLs, environment,
    # command lines, file contents or unrelated application details are needed.
    children = app.children(recursive=True)
    names = {Path(p.exe()).name for p in children}
    if any(CEF.search(name) or name.casefold() in RUNTIME_FILES for name in names):
        raise StepError("A CEF process started below the Linux QA application")
    if not {"WebKitWebProcess", "WebKitNetworkProcess"} <= names:
        raise StepError("Missing live WebKitGTK content or network child")
    return len(children)


def _listeners(app) -> set[tuple[str, int]]:
    """Use only the already verified Core process. Keep TCP endpoints in memory."""
    import psutil

    return {(item.laddr.ip, item.laddr.port) for item in app.net_connections(kind="tcp")
            if item.status == psutil.CONN_LISTEN}


def observe_linux_core(session, expected: str, *, listeners: set[tuple[str, int]] | None = None) -> dict:
    """Never infer a pass from a missing owner, unreadable maps or an empty tree."""
    import psutil

    capture = getattr(session, "capture_linux_owner", None)
    if not callable(capture) or session.transport != "tauri-driver":
        raise StepError("Missing Linux QA driver ownership")
    binary = Path(session.application).resolve(strict=True)
    if binary.name != "taomni" or digest_file(binary) != expected:
        raise StepError("Linux QA application differs from the verified candidate")
    group = capture()
    pid = owned_application_pid(binary, group)
    app = psutil.Process(pid)
    if not os.path.samefile(f"/proc/{pid}/exe", binary):
        raise StepError("Running Linux application image has been replaced")
    before = _children(app)
    images = {Path(mapping.path).name for mapping in app.memory_maps(grouped=True)
              if mapping.path.startswith("/")}
    _check_images(images, "application mappings")
    if binary.name not in images:
        raise StepError("Missing the Linux QA application in its mapped images")
    if listeners is not None:
        listeners.update(_listeners(app))
    after = _children(app)
    final = capture()
    if (owned_application_pid(binary, final) != pid or group[pid] != final[pid]
            or not app.is_running() or not os.path.samefile(f"/proc/{pid}/exe", binary)):
        raise StepError("The Linux QA owner changed during observation")
    return {
        "binarySha256": expected, "pid": pid, "created": group[pid],
        "mappedNames": len(images), "childrenBefore": before, "childrenAfter": after,
        "webkitGtk": True, "mappedCef": False, "cefChild": False,
    }
