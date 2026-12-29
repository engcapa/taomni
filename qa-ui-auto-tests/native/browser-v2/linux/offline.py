"""Launch only a verified QA runtime in an offline mount, network and PID namespace."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tempfile

from build_candidate import HERE
from control_review import review, save_frames
from distribution import digest, regular, require
from runtime_image import check_root
from runtime_tree import check_tree
from signed_package import Package, check_install


FONT_POLICY = """<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <include>/etc/fonts/fonts.conf</include>
  <selectfont>
    <rejectfont><glob>/usr/share/fonts/openai-sans/*.woff2</glob></rejectfont>
  </selectfont>
</fontconfig>
"""
BASE = [
    "/usr/bin/bwrap", "--unshare-all", "--new-session", "--die-with-parent", "--clearenv",
    "--ro-bind", "/usr", "/usr",
    "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
    "--symlink", "usr/bin", "/bin", "--symlink", "usr/sbin", "/sbin",
    "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run",
    "--dir", "/etc", "--ro-bind", "/etc/ld.so.cache", "/etc/ld.so.cache",
    "--ro-bind", "/etc/fonts", "/etc/fonts", "--setenv", "LANG", "C.UTF-8",
    "--dir", "/tmp/.X11-unix", "--dir", "/opt",
]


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
    for name in ("control.py", "control_clock.py", "control_history.py", "control_loss.py",
                 "sandbox_observer.py", "x11_surface.py", "x11_selfcheck.py"):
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
    return args


def check_harness() -> None:
    """Exercise namespace and display setup without mounting or loading any QA image."""
    with tempfile.TemporaryDirectory(prefix="taomni-x11-") as temp:
        cmd = [*BASE, *x11(), *private_mounts(Path(temp)), "/usr/bin/python3", "-B", "-S", "-c", """
import os, subprocess, sys
sys.path.insert(0, '/probe')
import sandbox_observer as observer
from control import Link
import x11_selfcheck
import control_loss
observer.require(observer.loopback_only() and not observer.processes(), 'unexpected namespace')
observer.require(not os.path.exists('/workspace') and not os.path.exists('/opt/taomni-cef-qa'), 'mount')
subprocess.run(['/usr/bin/xdpyinfo'], stdout=subprocess.DEVNULL, check=True)
x11_selfcheck.run()
control_loss.check_harness()
print('X11 accessible without network or SDK', observer.environment())
"""]
        subprocess.run(cmd, env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"}, check=True, timeout=60)


def execute(package: Package, runtime: Path, output: Path, topology: str, action: str):
    require(action in ("control", "owner-loss", "entry-loss", "engine-loss"), "unrecognized action")
    stem = topology if action == "control" else topology + "-" + action
    target = ["/probe/control.py", topology] if action == "control" else [
        "/probe/control_loss.py", topology, action,
    ]
    require(topology in ("host", "direct"), "unrecognized layout")
    pointer = check_install(package, updated=False)
    require(runtime == package.module / "runtime" / ("linux-" + package.base["sha256"][:20]),
            "not the installed QA runtime")
    check_tree(runtime, package)
    with tempfile.TemporaryDirectory(dir=package.root, prefix="session-") as temp:
        cmd = [*BASE, *x11(), *private_mounts(Path(temp)),
               "--ro-bind", str(runtime), "/opt/taomni-cef-qa",
               "/usr/bin/python3", "-B", "-S", *target]
        child = subprocess.run(cmd, env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"},
                               capture_output=True, timeout=100)
        require(child.returncode == 0 and 0 < len(child.stdout) < 1024**2,
                "private CEF control did not complete")
        result = json.loads(child.stdout)
        require(result["topology"] == topology and result["onlyLoopback"], "unexpected session")
        result["packageSha256"] = package.base["sha256"]
        result["activeSha256"] = pointer
        result["backend"] = "Xvfb"
        if action == "control":
            save_frames(result, Path(temp) / "state", output)
            result["refusals"] = review(result)
        else:
            require(result["action"] == action and result["fixtureReleased"] is False,
                    "unexpected loss control")
        path = output / (stem + ".json")
        with path.open("x") as file:
            json.dump(result, file, sort_keys=True, indent=2)
        if action == "control":
            require(not result["residueAfterCleanup"], "surviving process in the offline namespace")
            require(not result["fixtureReleased"] or (
                len(result["samples"]) == 3 and all(not row["blockers"] for row in result["samples"])
            ), "unauthorized fixture release")
    require(digest(package.module / "active.json") == pointer, "activation changed")
    check_tree(runtime, package)
    result["receipt"] = digest(path)
    return result


def run_control(package: Package, runtime: Path, output: Path, topology: str) -> dict:
    result = execute(package, runtime, output, topology, "control")
    return {
        "topology": topology, "receipt": result["receipt"],
        "blank": result.get("blankWindow", False), "script": "script" in result["events"],
        "fixtureReleased": result["fixtureReleased"], "events": result["events"],
        "clean": not result["residueBeforeCleanup"] and not result["forcedOwnerCleanup"],
        "exit": result["exitCode"], "failure": result.get("failure"),
        "blockers": result["refusals"], "controlMs": result["controlMs"],
        "frames": result["frames"], "diagnostics": result["diagnostics"],
    }


def run_loss(package: Package, runtime: Path, output: Path, topology: str, action: str) -> dict:
    result = execute(package, runtime, output, topology, action)
    return {
        "topology": topology, "action": action, "receipt": result["receipt"],
        "passed": (result.get("failure") is None and result["unrelatedSurvived"]
                   and result["authenticated"] and not result["residue"]
                   and result.get("residueBeforeCleanup") == []),
        "failure": result.get("failure"), "exitMs": result.get("exitMs"),
    }


if __name__ == "__main__":
    check_harness()
