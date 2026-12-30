"""Launch only a verified QA runtime in an offline mount, network and PID namespace."""
from __future__ import annotations

from contextlib import ExitStack, nullcontext
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tempfile

from build_candidate import CXX, ENV, FLAGS, GRAPHICS, HERE, SYSTEM, graphics_inputs
from offline_traffic import calibrated
import offline_profile
from control_review import authorized_release, review, save_frames
from control_scenarios import accepted, actions
from distribution import digest, regular, require
from nested_display import CLIENT_BASE, MODES, isolated_display
from runtime_image import check_root
from runtime_tree import check_tree
from signed_package import Package, check_install
from weston_build import observer


FONT_POLICY = """<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <include>/etc/fonts/fonts.conf</include>
  <selectfont>
    <rejectfont><glob>/usr/share/fonts/openai-sans/*.woff2</glob></rejectfont>
  </selectfont>
</fontconfig>
"""


def x11() -> list[str]:
    display = os.environ.get("DISPLAY", "")
    require(re.fullmatch(r":[1-9][0-9]{1,4}", display), "a dedicated Xvfb display is required")
    socket = Path("/tmp/.X11-unix") / ("X" + display[1:])
    require(socket.resolve() == socket and stat.S_ISSOCK(socket.lstat().st_mode)
            and socket.stat().st_uid == os.getuid(), "untrusted X11 socket")
    auth = Path(os.environ.get("XAUTHORITY", ""))
    require(auth.name == "Xauthority" and auth.parent.parent == Path("/tmp")
            and re.fullmatch(r"xvfb-run\.[A-Za-z0-9]+", auth.parent.name),
            "use the isolated xvfb-run launcher")
    check_root(auth.parent, executable=False)
    require(0 < regular(auth).st_size <= 4096 and auth.stat().st_uid == os.getuid()
            and not auth.stat().st_mode & 0o077, "unexpected Xauthority")
    return ["--ro-bind", str(socket), str(socket), "--ro-bind", str(auth), "/etc/qa-xauth",
            "--setenv", "DISPLAY", display, "--setenv", "XAUTHORITY", "/etc/qa-xauth"]


def private_mounts(root: Path) -> list[str]:
    check_root(root, executable=False)
    harness = root / "harness"
    harness.mkdir(mode=0o700)
    state = root / "state"
    state.mkdir(mode=0o700)
    for name in ("control.py", "offline_profile.py", "offline_traffic.py", "control_channels.py", "control_clock.py", "control_history.py",
                 "control_loss.py", "control_outcomes.py", "control_spawn.py", "control_spawn_check.py",
                 "control_targets.py", "control_diagnostics.py", "launch_evidence.py",
                 "control_scenarios.py", "control_review.py", "thread_evidence.py",
                 "sandbox_observer.py", "role_namespaces.py", "mapped_system.py", "weston_live.py", "x11_surface.py", "x11_selfcheck.py"):
        source = HERE / name
        regular(source)
        shutil.copyfile(source, harness / name)
        require(digest(source) == digest(harness / name), "probe changed")
    passwd = f"qa:x:{os.getuid()}:{os.getgid()}::/run/taomni-cef-qa/home:/bin/false\n"
    group = f"qa:x:{os.getgid()}:\n"
    args = ["--ro-bind", str(harness), "/probe", "--bind", str(state), "/run/taomni-cef-qa"]
    for name, content in (("passwd", passwd), ("group", group), ("qa-fonts.conf", FONT_POLICY)):
        path = root / name
        path.write_text(content, encoding="utf-8")
        args.extend(["--ro-bind", str(path), "/etc/" + name])
    return [*args, *offline_profile.mounts(root)]


def check_harness() -> dict:
    """Exercise namespace and display setup without mounting or loading any QA image."""
    with tempfile.TemporaryDirectory(prefix="taomni-x11-") as temp:
        mounts = private_mounts(Path(temp))
        harness = Path(temp) / "harness"
        # Only this preflight namespace gets either of the mapping controls.
        # No client or supervisor namespace mounts the inert executable.
        check_root(harness, executable=True)
        before = graphics_inputs()
        source = HERE / "mapping_control.py"
        regular(source)
        shutil.copyfile(source, harness / source.name)
        require(digest(source) == digest(harness / source.name), "changed mapping control")
        subprocess.run([CXX, *FLAGS, "test_mapped_client.cc", "-o", str(harness / "graphics-control"),
                        "-Wl,--push-state,--no-as-needed", *(str(SYSTEM / name) for name in GRAPHICS),
                        "-Wl,--pop-state"], check=True, timeout=90, cwd=HERE, env=ENV)
        require(graphics_inputs() == before, "changed graphics inputs")
        cmd = [*CLIENT_BASE, *x11(), *mounts, "/usr/bin/python3", "-B", "-S", "-c", """
import os, sys
sys.path.insert(0, '/probe')
import sandbox_observer as observer
from control import Link
import x11_selfcheck
import control_loss
observer.require(observer.loopback_only() and not observer.processes(), 'unexpected namespace')
observer.require(not os.path.exists('/workspace') and not os.path.exists('/opt/taomni-cef-qa'), 'mount')
import mapping_control
from pathlib import Path
import threading
import thread_evidence
root = Path("/proc") / str(os.getpid())
started = threading.Event()
finish = threading.Event()
def live_worker():
    started.set()
    finish.wait(15)
worker = threading.Thread(target=live_worker)
worker.start()
try:
    observer.require(started.wait(3), 'no control worker')
    stamp = observer.identity(root)
    leader = dict(pid=os.getpid(), start=stamp[0], parent=stamp[1], **observer.status(root))
    leader["threads"] = thread_evidence.collect(root, leader)
    observer.require(leader["threads"]["total"] == 2 and not thread_evidence.validate(leader),
                     'incomplete worker observation')
    leader["threads"]["observed"] -= 1
    observer.require(thread_evidence.validate(leader) == {"thread-coverage"}, 'missing worker accepted')
finally:
    finish.set()
    worker.join(timeout=3)
observer.require(not worker.is_alive(), 'control worker failed to exit')
print('Observed both threads of the isolated control and rejected incomplete coverage.')
mapping_control.run()
x11_selfcheck.run()
control_loss.check_harness()
import offline_traffic
import offline_profile
offline_profile.check_names()
import json
with Path("/run/taomni-cef-qa/loopback.json").open("x") as stream:
    json.dump(offline_traffic.check_harness(), stream)
print('X11 accessible without network or SDK', observer.environment())
"""]
        subprocess.run(cmd, env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"}, check=True, timeout=60)
        output = Path(temp) / "state/loopback.json"
        require(output.resolve() == output and 0 < regular(output).st_size <= 512, "missing loopback proof")
        counters = json.loads(output.read_bytes())
        require(calibrated(counters), "wrong loopback calibration")
        return counters


def check_nested() -> None:
    """Check both actual client namespaces before touching a signed runtime."""
    for mode in MODES:
        with (tempfile.TemporaryDirectory(prefix="taomni-display-") as temp,
              isolated_display(mode) as (mounts, peers)):
            cmd = [*CLIENT_BASE, *mounts, *private_mounts(Path(temp)),
                   "/usr/bin/python3", "-B", "-S", "-c", """
import ctypes
import os
import sys
sys.path.insert(0, "/probe")
from control import display_environment
from sandbox_observer import require, loopback_only, processes
require(loopback_only() and not processes(), "unexpected namespace")
require(not os.path.exists("/workspace") and not os.path.exists("/opt/taomni-cef-qa"), "mount")
require(not os.path.exists("/tmp/.X11-unix/X94"), "seat exposed")
env = display_environment(os.environ)
if sys.argv[1] == "xwayland":
    require(env.get("DISPLAY") == ":95" and not os.path.exists("/run/bv2-wayland"), "wrong X11")
    import x11_selfcheck
    x11_selfcheck.run()
else:
    require("WAYLAND_DISPLAY" in env and not os.listdir("/tmp/.X11-unix")
            and not os.path.exists("/etc/qa-xauth"), "X11 fallback")
    wl = ctypes.CDLL("libwayland-client.so.0")
    wl.wl_display_connect.argtypes = [ctypes.c_char_p]
    wl.wl_display_connect.restype = ctypes.c_void_p
    wl.wl_display_roundtrip.argtypes = [ctypes.c_void_p]
    wl.wl_display_roundtrip.restype = ctypes.c_int
    wl.wl_display_disconnect.argtypes = [ctypes.c_void_p]
    wl.wl_display_disconnect.restype = None
    handle = wl.wl_display_connect(None)
    require(handle, "Wayland connection failed")
    try:
        require(wl.wl_display_roundtrip(handle) >= 0, "Wayland roundtrip failed")
    finally:
        wl.wl_display_disconnect(handle)
""", mode]
            subprocess.run(cmd, env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"}, check=True, timeout=30)
        print("Verified isolated compositor connection", peers["backend"], flush=True)


def execute(package: Package, runtime: Path, output: Path, topology: str, action: str,
            backend: str = "Xvfb", *, tools=None, gpu_order=False, display_blank=False):
    comparison = gpu_order or display_blank
    require(type(gpu_order) is bool and type(display_blank) is bool and not (gpu_order and display_blank)
            and (not comparison or (topology, action) == ("direct", "control")),
            "invalid graphics comparison")
    require(action == "control" or action in actions(topology), "unrecognized action")
    stem = topology if action == "control" else topology + "-" + action
    require(backend == "Xvfb" or (action == "control" and backend in MODES), "invalid backend")
    if backend != "Xvfb":
        stem = backend + "-" + stem
    target = ["/probe/control.py", topology] if action == "control" else [
        "/probe/control_loss.py", topology, action,
    ]
    if comparison:
        target.append("display-blank" if display_blank else "gpu-order-blank")
    require(topology in ("host", "direct"), "unrecognized layout")
    pointer = check_install(package, updated=False)
    require(runtime == package.module / "runtime" / ("linux-" + package.base["sha256"][:20]),
            "not the installed QA runtime")
    check_tree(runtime, package)
    require(tools is None or backend == "wayland", "unexpected observation")
    with tempfile.TemporaryDirectory(dir=package.root, prefix="session-") as temp, ExitStack() as stack:
        monitor = stack.enter_context(observer(tools, runtime / "taomni_cef_qa"))
        display = nullcontext((x11(), None)) if backend == "Xvfb" else isolated_display(backend, monitor)
        mounts, peers = stack.enter_context(display)
        # Only the display comparison gets the additional read-only alias.
        # The signed client must also authenticate its own matching challenge.
        scope = (["--ro-bind", str(runtime / "vk_swiftshader_icd.json"),
                  "/opt/taomni-display-blank"] if display_blank else [])
        cmd = [*CLIENT_BASE, *mounts, *private_mounts(Path(temp)), *scope,
               "--ro-bind", str(runtime), "/opt/taomni-cef-qa",
               "/usr/bin/python3", "-B", "-S", *target]
        environment = {"PATH": "/usr/bin:/bin", "LC_ALL": "C"}
        if monitor:
            child = monitor.run(cmd, environment)
        else:
            child = subprocess.run(cmd, env=environment, stdin=subprocess.DEVNULL,
                                   capture_output=True, timeout=100)
        require(child.returncode == 0 and 0 < len(child.stdout) < 1024**2,
                "private CEF control did not complete")
        result = json.loads(child.stdout)
        require(("seatProof" in result) == (monitor is not None), "unexpected compositor channel")
        require(result["topology"] == topology and result["onlyLoopback"], "unexpected session")
        require(("gpuOrderControl" in result) == gpu_order
                and ("displayBlankControl" in result) == display_blank, "wrong graphics control")
        if comparison:
            flag = "displayBlankControl" if display_blank else "gpuOrderControl"
            other = "gpu-order-blank" if display_blank else "display-blank"
            require(result[flag] is True and result["fixtureReleased"] is False and other not in result["events"]
                    and not {"accepted", "fixture-sent", "script", "pixels"}.intersection(result["events"])
                    and "fixture" not in result["frames"], "unexpected graphics control activity")
        result["packageSha256"] = package.base["sha256"]
        result["activeSha256"] = pointer
        result["backend"] = backend
        if peers:
            result["display"] = peers
        if backend == "wayland":
            require(result["fixtureReleased"] is False and not result["frames"],
                    "unverified native Wayland surface")
            if monitor:
                monitor.finish(result)
        if action == "control":
            save_frames(result, Path(temp) / "state", output,
                        prefix="" if backend == "Xvfb" else backend + "-")
            result["refusals"] = review(result)
        else:
            require(result["action"] == action and result["fixtureReleased"] is False,
                    "unexpected loss control")
        path = output / (stem + ".json")
        with path.open("x") as file:
            json.dump(result, file, sort_keys=True, indent=2)
        if action == "control":
            require(not result["residueAfterCleanup"], "surviving process in the offline namespace")
            require(not result["fixtureReleased"] or authorized_release(result),
                    "unauthorized fixture release")
    require(digest(package.module / "active.json") == pointer, "activation changed")
    check_tree(runtime, package)
    result["receipt"] = digest(path)
    return result


def run_control(package: Package, runtime: Path, output: Path, topology: str,
                backend: str = "Xvfb", *, tools=None, gpu_order=False, display_blank=False) -> dict:
    result = execute(package, runtime, output, topology, "control", backend, tools=tools,
                     gpu_order=gpu_order, display_blank=display_blank)
    return {
        "backend": backend,
        "topology": topology, "receipt": result["receipt"],
        "blank": result.get("blankWindow", False), "script": "script" in result["events"],
        "fixtureReleased": result["fixtureReleased"], "events": result["events"],
        "clean": not result["residueBeforeCleanup"] and not result["forcedOwnerCleanup"],
        "exit": result["exitCode"], "failure": result.get("failure"),
        "blockers": result["refusals"], "controlMs": result["controlMs"],
        "frames": result["frames"], "diagnostics": result["diagnostics"],
        "launchCounts": result["launchCounts"], "requestGuards": result["requestGuards"],
    }


def run_loss(package: Package, runtime: Path, output: Path, topology: str, action: str) -> dict:
    result = execute(package, runtime, output, topology, action)
    return {
        "topology": topology, "action": action, "receipt": result["receipt"],
        "passed": accepted(result, topology, action), "scope": result["scope"],
        "stoppedEntry": result.get("stoppedEntry"), "stoppedClient": result.get("stoppedClient"),
        "stoppedThreads": result.get("stoppedThreads"),
        "timeout": result.get("timeout"), "expiryMs": result.get("expiryMs"),
        "failure": result.get("failure"), "exitMs": result.get("exitMs"),
        "failureObservation": result.get("failureObservation"),
    }


if __name__ == "__main__":
    check_harness()
