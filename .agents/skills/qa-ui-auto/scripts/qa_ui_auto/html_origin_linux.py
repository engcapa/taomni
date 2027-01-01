"""Exercise the exact run-owned HTML fixture origin through the real native review."""
from pathlib import Path
import json
import os
import platform
import re
import subprocess
import time


def run(ctx, phase):
    from .steps import StepError
    from .html_preview_observation import manifest

    if getattr(ctx.fixture_context, "case_id", None) != "TC-FILE-OPEN-009" or phase not in ("default", "custom", "none", "invalid", "slow"):
        raise StepError("Unexpected development origin review")
    if getattr(ctx, "dry_run", False):
        return "dry-run"
    system = platform.system()
    if system == "Darwin":
        from .html_origin_macos import run as run_macos
        return run_macos(ctx, phase)
    if system not in ("Linux", "Windows"):
        return "No native origin reviewer on this platform"
    from .fixtures.html_network_test import Servers
    if system == "Windows":
        from native_pointer_buttons import _native_window
        from .browser_windows_input import _window, window_api
        window, pid = _window(window_api(), ctx.session.application, _native_window(ctx.session)["title"])
    else:
        from .browser_probes import _xdotool
        active = _xdotool("getactivewindow").stdout.strip()
        if not active.isdecimal() or _xdotool("getwindowname", active).stdout.strip() != "Taomni":
            raise StepError("The original QA client is not active")
        pid = int(_xdotool("getwindowpid", active).stdout.strip())
        if Path(f"/proc/{pid}/exe").resolve(strict=True) != Path(ctx.session.application).resolve(strict=True):
            raise StepError("The active window does not belong to the QA binary")
        if not re.fullmatch(r":[1-9][0-9]*(?:\.0)?", os.getenv("DISPLAY", "")) or not os.getenv("DBUS_SESSION_BUS_ADDRESS"):
            raise StepError("Missing owned Linux QA desktop")
    fixture = manifest(ctx, "native")
    servers = ctx.fixture_context.html_network_servers
    if (not isinstance(servers, Servers) or servers.stopping.is_set() or not servers.servers
            or servers.directory.resolve() != Path(ctx.case_dir).resolve()
            or fixture["nonce"] != servers.nonce or fixture["root"] != ctx.fixture_context.values["html_network_root"]
            or ctx.cfg["app"]["mode"] != "native"):
        raise StepError("The original native HTML fixture is no longer available")
    origin = servers.origin
    if (type(pid) is not int or pid < 2
            or origin != f"http://127.0.0.1:{servers.origin_port}" or not 1024 <= servers.origin_port <= 65535
            or fixture["origin"] != origin or servers.servers[0].socket.getsockname() != ("127.0.0.1", servers.origin_port)):
        raise StepError("Missing owned HTML fixture listener")
    path = Path(fixture["root"]) / (phase + ".html")
    if path.resolve() != path or not path.is_file() or path.parent.name != "html-network-" + fixture["nonce"][:10]:
        raise StepError("Unexpected local HTML fixture document")
    session = ctx.session
    address = """return document.querySelector('[data-testid="html-address"]')?.value"""
    current = """return document.querySelector('[data-testid="html-network-origin-current"]')?.textContent"""
    if session.execute(address) != path.as_uri():
        raise StepError("Local preview is not showing the owned fixture")
    session.click('[data-testid="html-network-scope"] summary')
    if session.execute(current) != "No local origin allowed":
        raise StepError("The document already has local network access")
    session.fill('[data-testid="html-network-origin-input"]', origin)
    if session.execute(address) != path.as_uri():
        raise StepError("Original fixture changed before review")
    session.click('[data-testid="html-network-origin-review"]:enabled')
    if system == "Windows":
        import shutil
        from .console_process import console_kwargs
        command = [shutil.which("pwsh.exe") or "powershell.exe", "-NoLogo", "-NoProfile", "-NonInteractive",
                   "-File", str(Path(__file__).with_name("html_origin_windows.ps1")),
                   "-OwnerHandle", str(window), "-OwnerPid", str(pid), "-Port", str(servers.origin_port)]
        result = subprocess.run(command, capture_output=True, text=True, timeout=15, **console_kwargs())
    else:
        command = ["/usr/bin/python3", "-I", __file__, str(pid), str(ctx.case_dir.resolve())]
        result = subprocess.run(command, capture_output=True, text=True, timeout=15)
    if result.returncode or result.stdout.strip() != "approved":
        raise StepError(f"Could not verify the exact run-owned development origin prompt (stage {result.returncode})")
    for _ in range(60):
        if session.execute(address) == path.as_uri() and session.execute(current) == origin:
            if session.count('[data-testid="html-network-scope"][open]'):
                session.click('[data-testid="html-network-scope"] summary')
            return f"Native dialog confirmed the fixture origin for {phase}.html"
        time.sleep(.1)
    raise StepError("Origin approval did not reach the original document")


def approve(pid, origin):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi as a

    def children(node):
        count = node.get_child_count()
        if count < 0 or count > 512:
            raise ValueError("Unverified accessibility tree")
        return [node.get_child_at_index(i) for i in range(count)]

    def descendants(node, depth=7):
        if depth:
            for item in children(node):
                if item is not None:
                    yield item
                    yield from descendants(item, depth - 1)

    expected = (f"Identity: Default\nOrigin: {origin}\nOnly this local document may use this scheme, host and port. "
                "No other origin, proxy, file or system permission is granted. Closing the document or blocking its network ends the grant.")
    title = "Allow one development origin for this preview?"
    for _ in range(80):
        dialogs = [dialog for app in children(a.get_desktop(0)) if app and app.get_process_id() == pid
                   for dialog in children(app) if dialog and dialog.get_role() in (a.Role.DIALOG, a.Role.ALERT)
                   and dialog.get_state_set().contains(a.StateType.MODAL)
                   and dialog.get_state_set().contains(a.StateType.ACTIVE)]
        if len(dialogs) == 1:
            dialog = dialogs[0]
            nodes = list(descendants(dialog))
            labels = [n.get_name() for n in nodes if n.get_role() == a.Role.LABEL]
            buttons = [n for n in nodes if n.get_role() == a.Role.PUSH_BUTTON and n.get_name() == "Allow this origin"]
            if ((dialog.get_name() == title or title in labels) and expected in labels and len(buttons) == 1
                    and all(buttons[0].get_state_set().contains(k) for k in (a.StateType.SHOWING, a.StateType.SENSITIVE))):
                for index in range(a.Action.get_n_actions(buttons[0])):
                    if a.Action.get_action_name(buttons[0], index) == "click":
                        return a.Action.do_action(buttons[0], index)
        time.sleep(.1)
    return False


def isolated_origin(pid, case_dir):
    """Bind the GTK subprocess to the same isolated run and binary before any UI access."""
    if (pid < 2 or case_dir.name != "TC-FILE-OPEN-009" or case_dir.resolve() != case_dir
            or not re.fullmatch(r":[1-9][0-9]*(?:\.0)?", os.getenv("DISPLAY", ""))
            or not os.getenv("DBUS_SESSION_BUS_ADDRESS")):
        return None
    root = case_dir.parent
    receipt = json.loads((root / "native-isolation.json").read_text())
    fixture = json.loads((case_dir / "html-network-fixture.json").read_text())
    origin = fixture.get("origin", "")
    if (receipt.get("identifier") != "com.taomni.app.qa" or fixture.get("mode") != "native"
            or Path(f"/proc/{pid}/exe").resolve(strict=True) != Path(receipt["binary"]).resolve(strict=True)
            or not re.fullmatch(r"http://127\.0\.0\.1:[0-9]{4,5}", origin)):
        return None
    env = dict(line.split(b"=", 1) for line in Path(f"/proc/{pid}/environ").read_bytes().split(b"\0")
               if b"=" in line)
    required = {"DISPLAY": os.environ["DISPLAY"], "DBUS_SESSION_BUS_ADDRESS": os.environ["DBUS_SESSION_BUS_ADDRESS"],
                "NEWMOB_DATA_DIR": str(root / "native-appdata"), "NEWMOB_CONFIG_DIR": str(root / "native-appconfig"),
                "NEWMOB_CACHE_DIR": str(root / "native-appcache")}
    if all(env.get(key.encode()) == value.encode() for key, value in required.items()):
        return origin
    return None


if __name__ == "__main__":
    import sys
    if len(sys.argv) != 3 or not sys.argv[1].isdigit():
        sys.exit(1)
    pid = int(sys.argv[1])
    origin = isolated_origin(pid, Path(sys.argv[2]))
    if not origin or not approve(pid, origin):
        sys.exit(1)
    print("approved")
