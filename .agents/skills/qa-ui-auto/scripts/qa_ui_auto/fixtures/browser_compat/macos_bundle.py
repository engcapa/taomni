"""Verify Darwin image ownership against the signed execution tree, without logging paths."""
from __future__ import annotations

import os
from pathlib import PurePosixPath

from .package import check


def observe(root, proc, host, pending, role, diagnostic, args):
    """Read independent OS identity and the CEF bundle override on each helper."""
    check(role in {"browser", "gpu", "renderer", "network", "storage", "audio", "video"}
          and not (diagnostic and role in {"audio", "video"}), "Unexpected Darwin child role")
    app = PurePosixPath(root) / ("diagnostic" if diagnostic else "") / "taomni_browser.app"
    browser = app / "Contents/MacOS/taomni_browser"
    parent = proc.parent()
    check(parent is not None, "Darwin engine descendant has no owner")
    pins = [arg for arg in args if arg.startswith("--main-bundle-path")]
    check(not any(arg.startswith(("--browser-subprocess-path", "--framework-dir-path")) for arg in args),
          "Unexpected macOS subprocess or framework override")
    if role == "browser":
        # The browser has no caller-supplied switches. Its authenticated
        # owner sets CefSettings in memory before Chromium starts children.
        check(parent == host and proc.exe() == str(browser) and not pins,
              "Darwin browser is not the selected application's main executable")
        owner = proc
        variant = "main"
    else:
        variant = "renderer" if role == "renderer" else "normal"
        name = "taomni_browser Helper" + (" (Renderer)" if role == "renderer" else "")
        helper = app / "Contents/Frameworks" / (name + ".app") / "Contents/MacOS" / name
        check(parent in pending and parent.parent() == host and parent.exe() == str(browser)
              and proc.exe() == str(helper), "Darwin helper role or application owner changed")
        check(pins == ["--main-bundle-path=" + str(app)],
              "Darwin helper lacks the exact inner application selection")
        owner = parent
    try:
        same_group = os.getpgid(proc.pid) == os.getpgid(owner.pid) == owner.pid
    except ProcessLookupError as exc:
        # census() retries the entire snapshot for a process exiting between
        # the two independent reads. A live process in another group fails.
        import psutil
        raise psutil.NoSuchProcess(proc.pid) from exc
    uid = proc.uids()
    check(same_group and uid.real == uid.effective == os.getuid() and proc.parent() == parent
          and proc.is_running() and parent.is_running(), "Darwin process group or user mismatch")
    return dict(bundle="diagnostic" if diagnostic else "ordinary", image=variant,
                binding="owner" if role == "browser" else "main-bundle-path"), parent
