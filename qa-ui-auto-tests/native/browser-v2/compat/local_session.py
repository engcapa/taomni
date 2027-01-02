"""Run real Linux Native cases on an owned desktop without impersonating a hosted image."""
from __future__ import annotations

from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import secrets
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time

import yaml

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
SCRIPTS = ROOT / ".agents/skills/qa-ui-auto/scripts"
sys.path.insert(0, str(SCRIPTS))
from native_build import QA_APP_ID, qa_binary, verify_identity
from qa_ui_auto.provenance import input_digest
from qa_ui_auto.runner_receipt import verify_runner_receipt


def require(test, reason):
    if not test:
        raise RuntimeError(reason)


def isolated(env, home):
    keep = {"PATH", "LANG", "LC_ALL", "TERM", "PYTHONPATH", "PYTHONDONTWRITEBYTECODE",
            "RUST_BACKTRACE", "RUST_LOG", "TZ", "WEBKIT_DISABLE_DMABUF_RENDERER",
            "TAOMNI_QA_BROWSER_COMPAT", "TAOMNI_QA_BROWSER_COMPAT_STAGE",
            "TAOMNI_QA_BROWSER_CHROME", "TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_DIAGNOSTIC",
            "TAOMNI_QA_BROWSER_OS_INPUT"}
    session = {name: env[name] for name in keep if name in env}
    for name in ("config", "cache", "run", "data", "state", "work"):
        (home / name).mkdir(mode=0o700)
    session.update(HOME=str(home), TMPDIR=str(home / "work"), XDG_RUNTIME_DIR=str(home / "run"),
                   XDG_DATA_HOME=str(home / "data"), XDG_STATE_HOME=str(home / "state"),
                   XDG_CONFIG_HOME=str(home / "config"), XDG_CACHE_HOME=str(home / "cache"),
                   LC_ALL="C.UTF-8", LANG="C.UTF-8", GDK_BACKEND="x11", XDG_SESSION_TYPE="x11",
                   GTK_IM_MODULE="fcitx", QT_IM_MODULE="fcitx", XMODIFIERS="@im=fcitx")
    return session


def owned(stack, output, program, *args, env=None, logname=None, private_input=None):
    log = stack.enter_context((output / ((logname or program) + ".log")).open("xb"))
    incoming = subprocess.DEVNULL if private_input is None else subprocess.PIPE
    process = subprocess.Popen([program, *args], stdin=incoming,
                               stdout=log, stderr=subprocess.STDOUT, start_new_session=True, env=env)
    def retire():
        if process.poll() is not None:
            return
        process.terminate()
        try:
            process.wait(timeout=6)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=6)
    stack.callback(retire)
    if private_input is not None:
        with process.stdin:
            process.stdin.write(private_input)
    return process


def query(*args):
    return subprocess.run(args, timeout=6, check=True, text=True,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE).stdout.strip()


def await_ready(process, test):
    end = time.monotonic() + 15
    while time.monotonic() < end and process.poll() is None:
        try:
            if test():
                return
        except (RuntimeError, OSError, subprocess.SubprocessError):
            pass
        time.sleep(.15)
    raise RuntimeError(f"Private desktop process {process.args[0]} not ready")


def temporary_secrets(stack, output):
    # A cold GNOME session otherwise blocks Chromium cookie initialization
    # behind an interactive keyring prompt. Keep encrypted storage enabled.
    runtime = Path(os.environ["XDG_RUNTIME_DIR"])
    require(runtime == Path.home() / "run" and runtime.resolve(strict=True) == runtime
            and runtime.stat().st_uid == os.getuid() and runtime.stat().st_mode & 0o077 == 0,
            "Expected the private QA runtime directory")
    control = runtime / "keyring"
    control.mkdir(mode=0o700)
    bus = ("gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
           "--object-path", "/org/freedesktop/DBus", "--method")
    name = "org.freedesktop.secrets"
    require(query(*bus, "org.freedesktop.DBus.NameHasOwner", name) == "(false,)",
            "The disposable bus must not already have a credential provider")
    service = owned(stack, output, "gnome-keyring-daemon", "--foreground", "--unlock",
                    "--components=secrets", "--control-directory", str(control),
                    private_input=secrets.token_hex(32).encode("ascii"))
    await_ready(service, lambda: query(*bus, "org.freedesktop.DBus.GetConnectionUnixProcessID", name)
                == f"(uint32 {service.pid},)")
    return service


def ibus_keyboard(stack, output):
    endpoint = Path(os.environ["XDG_RUNTIME_DIR"]) / "test-ibus"
    address = "unix:path=" + str(endpoint)
    require(not endpoint.exists() and not endpoint.is_symlink(), "Unexpected IME socket")
    os.environ["IBUS_ADDRESS"] = address
    ime = owned(stack, output, "ibus-daemon", "--panel=disable", "--config=/usr/libexec/ibus-memconf",
                "--cache=none", "--address=" + address)
    await_ready(ime, endpoint.is_socket)
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.settimeout(3)
        client.connect(str(endpoint))
        pid, uid, _ = struct.unpack("3i", client.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
    require(pid == ime.pid and uid == os.getuid(), "Unexpected IBus authority")
    await_ready(ime, lambda: "libpinyin" in query("ibus", "list-engine", "--name-only").splitlines())
    query("gdbus", "call", "--address", address, "--dest", "org.freedesktop.IBus",
          "--object-path", "/org/freedesktop/IBus", "--method", "org.freedesktop.IBus.SetGlobalEngine",
          "xkb:us::eng")
    await_ready(ime, lambda: query("ibus", "engine") == "xkb:us::eng")
    return ime


def keyboard(stack, output):
    if os.getenv("TAOMNI_QA_BROWSER_IME") == "ibus":
        return ibus_keyboard(stack, output)
    root = Path(os.environ["XDG_CONFIG_HOME"]) / "fcitx5"
    root.mkdir(mode=0o700)
    (root / "profile").write_text(
        "[Groups/0]\nName=QA\nDefault Layout=us\nDefaultIM=pinyin\n"
        "[Groups/0/Items/0]\nName=keyboard-us\nLayout=\n"
        "[Groups/0/Items/1]\nName=pinyin\nLayout=\n[GroupOrder]\n0=QA\n", encoding="utf-8")
    (root / "config").write_text(
        "[Hotkey]\nEnumerateWithTriggerKeys=False\n[Hotkey/TriggerKeys]\n[Hotkey/AltTriggerKeys]\n"
        "[Hotkey/ActivateKeys]\n[Hotkey/DeactivateKeys]\n"
        "[Hotkey/EnumerateForwardKeys]\n[Hotkey/EnumerateBackwardKeys]\n", encoding="utf-8")
    ime = owned(stack, output, "fcitx5")
    await_ready(ime, lambda: query(
        "gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
        "--object-path", "/org/freedesktop/DBus",
        "--method", "org.freedesktop.DBus.GetConnectionUnixProcessID",
        "org.fcitx.Fcitx5") == f"(uint32 {ime.pid},)")
    return ime


def verify_report(output, ids, desktop, code):
    files = list(output.glob("run-*/summary.json"))
    require(len(files) == 1, "Missing or ambiguous run result")
    path = files[0]
    raw = path.read_bytes()
    report = json.loads(raw)
    receipt = json.loads(path.with_name("runner_receipt.json").read_bytes())
    receipt_binding = [binding for binding in receipt["artifacts"] if binding["path"] == "summary.json"]
    identity = report["native_identity"]
    require(code in (0, 1) and code == report["exit_code"] == receipt["exitCode"]
            and report["identity_stable"] and report["dry_run"] is False
            and report["mode"] == "native" and report["platform"] == "Linux" and report["workers"] == 1
            and identity["identifier"] == QA_APP_ID and identity["profile"] == "release"
            and identity["binary_sha256"] == desktop["binary_sha256"]
            and identity["source_sha256"] == desktop["source_sha256"] == report["identity"]["source_sha256"]
            and sorted(report["selection"]["selected"]) == sorted(ids)
            and sorted(c["id"] for c in report["cases"]) == sorted(ids)
            and receipt["purpose"] == "native-runner" and verify_runner_receipt(receipt)["valid"]
            and len(receipt_binding) == 1 and receipt_binding[0]["bytes"] == len(raw)
            and receipt_binding[0]["sha256"] == "sha256:" + hashlib.sha256(raw).hexdigest(),
            "Native results are stale, unbound or incomplete")
    for row in report["cases"]:
        root = ROOT / "qa-ui-auto-tests/cases"
        case, = (path for path in root.glob(row["id"] + "*.testcase.yaml")
                 if yaml.safe_load(path.read_bytes()).get("id") == row["id"])
        require(row["case_sha256"] == input_digest(case), "Test case changed during execution")
    print("Verified isolated desktop, runner receipt, inputs and totals", report["totals"], flush=True)
    require(code == 0 and report["totals"]["passed"] == len(ids), "Some native cases did not pass")
    return report


def owned_xvfb():
    import psutil
    screen = os.environ["DISPLAY"]
    require(re.fullmatch(":[1-9][0-9]{1,4}", screen), "Unexpected virtual display")
    pid = int(Path("/tmp/.X" + screen[1:] + "-lock").read_text())
    server = psutil.Process(pid)
    ancestors = {p.pid for p in psutil.Process().parents()}
    require(server.name() == "Xvfb" and screen in server.cmdline() and server.uids().real == os.getuid()
            and server.ppid() in ancestors and "XTEST" in query("xdpyinfo")
            and Path(f"/proc/{pid}/ns/net").stat().st_ino == Path("/proc/self/ns/net").stat().st_ino,
            "Unowned virtual display")
    os.environ["TAOMNI_QA_BROWSER_XSERVER"] = str(pid)
    return server


def desktop(output, ids):
    server = owned_xvfb()
    binary = qa_binary(release=True)
    build = verify_identity(binary)
    require(build["identifier"] == QA_APP_ID and build["profile"] == "release", "Need QA Release")
    config = output / "config.yaml"
    config.write_text(yaml.safe_dump({
        "app": {"base_url": "http://127.0.0.1:5000", "mode": "native", "native_binary": str(binary)},
        "worker": {"parallel": 1}, "report": {"dir": str(output), "keep_runs": 0}
    }), encoding="utf-8")
    with ExitStack() as stack:
        keyring = (temporary_secrets(stack, output)
                   if os.getenv("TAOMNI_QA_BROWSER_COMPAT_STAGE") else None)
        wm = owned(stack, output, "openbox", "--sm-disable")
        await_ready(wm, lambda: "window id" in query("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        query("xset", "s", "off")
        backend = os.environ.get("TAOMNI_QA_BROWSER_DISPLAY", "x11")
        children = []
        if backend != "x11":
            from linux_display import enter
            children = enter(backend, stack, output, owned, query, await_ready)
        ime = keyboard(stack, output)
        facts = {"platform": platform.freedesktop_os_release()["PRETTY_NAME"], "kernel": platform.release(),
                 "arch": platform.machine(), "backend": backend, "seat": "Xvfb", "scale": 1,
                 "display": os.getenv("DISPLAY") or os.environ["WAYLAND_DISPLAY"],
                 "server": {"x11": "Xvfb", "xwayland": "Xwayland", "wayland": "Sway"}[backend],
                 "wm": "Sway" if backend == "wayland" else "Openbox",
                 "ime": "ibus-libpinyin" if os.getenv("TAOMNI_QA_BROWSER_IME") == "ibus" else "fcitx5-pinyin",
                 "privateSecretService": keyring is not None,
                 "isolatedIceInterface": os.getenv("TAOMNI_QA_BROWSER_LAB_ICE") == "1",
                 "fcitxSynchronous": os.getenv("FCITX_ENABLE_SYNC_MODE") == "1",
                 "network": "private" if os.getenv("TAOMNI_QA_BROWSER_LAB") else "public",
                 "runner": "local", "hosted": False, "cases": list(ids)}
        (output / "local-session.json").write_text(json.dumps(facts), encoding="utf-8")
        code = subprocess.run([sys.executable, "-B", "-m", "qa_ui_auto", "run",
                               "--mode", "native", "--config", str(config), "--require-pass",
                               "--filter", ",".join(ids)], cwd=ROOT).returncode
        require(server.is_running() and wm.poll() is None and ime.poll() is None
                and (keyring is None or keyring.poll() is None)
                and all(child.poll() is None for child in children),
                "The owned desktop stopped before the test completed")
        verify_report(output, ids, build, code)


def execute(group, ids, output, env, *, display="x11", ime="fcitx5"):
    require(platform.system() == "Linux" and os.getuid() != 0 and not os.getenv("GITHUB_ACTIONS"),
            "Expected an unprivileged local Linux desktop")
    with tempfile.TemporaryDirectory(prefix="bv3-desktop-") as raw:
        home = Path(raw).resolve()
        session = isolated(env, home)
        # Only the STUN migration proof and the ICE comparison gather
        # candidates. Leave all other private desktops loopback-only.
        if (group == "controlled" and "TC-BV2-COMPAT-004" in ids or
                group == "stock" and "TC-BV2-COMPAT-035" in ids or
                group == "media" and any(cid in ids for cid in ("TC-BV2-COMPAT-026", "TC-BV2-COMPAT-027")) or
                group == "migration" and "TC-BV2-COMPAT-001" in ids):
            session["TAOMNI_QA_BROWSER_LAB_ICE"] = "1"
        if group == "core":
            from local_regression import environment
            session.update(environment(ids, env))
        require(display == "x11" or display in ("xwayland", "wayland") and group in ("controlled", "media", "dock"),
                "Unrecognized local display or comparison group")
        require(ime == "fcitx5" or ime == "ibus" and group in ("controlled", "media", "dock"),
                "A separate IME is only permitted in local controlled groups")
        session["TAOMNI_QA_BROWSER_DISPLAY"] = display
        session["TAOMNI_QA_BROWSER_IME"] = ime
        if ime == "ibus":
            session.update(GTK_IM_MODULE="ibus", QT_IM_MODULE="ibus", XMODIFIERS="@im=ibus")
        else:
            # Fcitx's asynchronous GTK forwarder replays a single Return
            # as repeat=true on WebKitGTK. Do not turn off IME or bypass
            # the page's repeat/composition guards.
            session["FCITX_ENABLE_SYNC_MODE"] = "1"
        # Give activated desktop services the same owned display as the app.
        # Starting the session bus outside Xvfb leaves portals without a seat.
        command = ["xvfb-run", "-a", "-s",
                   "-screen 0 1920x1080x24 -nolisten tcp +extension XTEST +extension RANDR",
                   "dbus-run-session", "--", sys.executable, "-B", str(Path(__file__).resolve()), "--desktop", str(output), *ids]
        if group != "public":
            command = [sys.executable, "-B", str(HERE / "linux_lab.py"), "--", *command]
        subprocess.run(command, env=session, cwd=ROOT, check=True)


if __name__ == "__main__":
    from campaign import GROUPS
    from local_regression import REGISTERED
    args = sys.argv[1:]
    require(len(args) >= 3 and args[0] == "--desktop" and os.getuid() != 0
            and not os.getenv("GITHUB_ACTIONS") and platform.system() == "Linux"
            and any(set(args[2:]) <= set(group) for group in (*GROUPS.values(), REGISTERED))
            and bool(os.getenv("TAOMNI_QA_BROWSER_PUBLIC")) != bool(os.getenv("TAOMNI_QA_BROWSER_LAB")),
            "Use campaign.py to prepare a private desktop")
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    desktop(Path(args[1]), args[2:])
