"""Read-only snapshots of the pinned Chrome preflight on the hosted Windows VM."""
from __future__ import annotations

from pathlib import Path

from ...steps import StepError

# The two capability SIDs come from Chromium 158's
# chrome/installer/setup/configure_app_container_sandbox.cc. Keep the installer
# pair separate from all other principals observed in the read-only snapshot.
INSTALL_CAPABILITIES = {
    "S-1-15-3-1024-3424233489-972189580-2057154623-747635277-1604371224-316187997-3786583170-1043257646":
        "chromeInstall",
    "S-1-15-3-1024-2302894289-466761758-1166120688-1039016420-2430351297-4240214049-4028510897-3317428798":
        "lpacChromeInstall",
}
CAPABILITIES = {
    **INSTALL_CAPABILITIES,
    "S-1-15-2-1": "allPackages",
    "S-1-15-2-2": "restrictedPackages",
    "S-1-3-4": "ownerRights",
    "S-1-1-0": "everyone",
    "S-1-5-32-545": "users",
}


def read_execute(acl, sid_string, account):
    if acl is None:
        return ["nullDacl"]
    count = acl.GetAceCount()
    if not 0 <= count <= 256:
        return ["oversize"]
    grants = set()
    for index in range(count):
        ace = acl.GetAce(index)
        # ACCESS_ALLOWED_ACE without INHERIT_ONLY_ACE. Ignore object ACEs and
        # permissions on descendants when describing the file itself.
        if len(ace) != 3 or ace[0][0] != 0 or ace[0][1] & 8:
            continue
        _, mask, sid = ace
        name = sid_string(sid)
        if mask & 0x1200a9 == 0x1200a9 or mask & 0x10000000 or mask & 0xa0000000 == 0xa0000000:
            if name == account:
                grants.add("currentUser")
            elif name in CAPABILITIES:
                grants.add(CAPABILITIES[name])
    return sorted(grants)


def install(browser):
    import pywintypes
    import win32api
    import win32security as security

    try:
        token = security.OpenProcessToken(win32api.GetCurrentProcess(), 8)
        try:
            account, _ = security.GetTokenInformation(token, security.TokenUser)
            user = security.ConvertSidToStringSid(account)
        finally:
            token.Close()
        result = {}
        for kind, path in (("executable", browser), ("library", browser.with_name("chrome.dll"))):
            if not path.is_file() or path.resolve(strict=True) != path:
                result[kind] = ["missing"]
                continue
            descriptor = security.GetFileSecurity(str(path), security.DACL_SECURITY_INFORMATION)
            result[kind] = read_execute(descriptor.GetSecurityDescriptorDacl(),
                                        security.ConvertSidToStringSid, user)
        return result
    except (OSError, ValueError, TypeError, pywintypes.error):
        return {"status": "unavailable"}


def role(args):
    types = [item for item in args if item.startswith("--type=")]
    if len(types) == 1:
        if types[0] == "--type=renderer":
            return "renderer"
        if types[0] == "--type=gpu-process":
            return "gpu"
        if (types[0] == "--type=utility" and
                "--utility-sub-type=network.mojom.NetworkService" in args):
            return "network"
    return "other"


def processes(owner, browser):
    import psutil
    from .windows_identity import read_token

    result = set()
    try:
        if not owner.is_running() or not Path(owner.exe()).samefile(browser):
            return ["ownerGone"]
        children = owner.children(recursive=True)
        if len(children) > 128:
            return ["oversize"]
        for child in children:
            try:
                if not Path(child.exe()).samefile(browser):
                    result.add("otherImage")
                    continue
                kind = role(child.cmdline())
                if not child.is_running():
                    result.add("exited")
                    continue
                result.add(kind)
                if kind == "network":
                    result.add("networkContainer" if read_token(child).container else "networkDesktop")
            except (psutil.Error, OSError, StepError):
                result.add("unavailable")
        return sorted(result) if owner.is_running() else ["ownerGone"]
    except (psutil.Error, OSError):
        return ["unavailable"]


def windows(owner):
    import pywintypes
    import win32gui as gui
    import win32process

    result = set()

    def collect(hwnd, _):
        if gui.IsWindowVisible(hwnd) and win32process.GetWindowThreadProcessId(hwnd)[1] == owner.pid:
            name = gui.GetClassName(hwnd)
            if name == "Chrome_WidgetWin_1":
                result.add("browser")
                if gui.GetForegroundWindow() == hwnd:
                    result.add("foreground")
            elif name == "#32770":
                result.add("dialog")
        return True

    try:
        gui.EnumWindows(collect, None)
        return sorted(result) if owner.is_running() else ["ownerGone"]
    except (OSError, pywintypes.error):
        return ["unavailable"]
