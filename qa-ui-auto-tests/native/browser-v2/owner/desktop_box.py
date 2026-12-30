"""Expose separate displays only to windowed entries. OSR gets no display."""
from __future__ import annotations

import os
from pathlib import Path
import re
import shutil
import stat

import build_owner
from distribution import digest, regular, require
import offline
from runtime_image import check_root


def displays(*, windowless=False):
    number = os.environ.get("QA_DESKTOP_SCREEN", "")
    require(re.fullmatch(r":[1-9][0-9]{1,4}", number) and (windowless or number != os.environ["DISPLAY"]),
            "separate Xvfb screens required")
    path = Path("/tmp/.X11-unix") / ("X" + number[1:])
    require(path.resolve() == path and stat.S_ISSOCK(path.lstat().st_mode)
            and path.stat().st_uid == os.getuid(), "untrusted desktop display")
    auth = Path(os.environ.get("QA_DESKTOP_AUTH", ""))
    require(auth.name == "Xauthority" and auth.parent.parent == Path("/tmp")
            and re.fullmatch(r"xvfb-run\.[A-Za-z0-9]+", auth.parent.name),
            "use the dual xvfb-run launcher")
    check_root(auth.parent, executable=False)
    meta = regular(auth)
    require(meta.st_uid == os.getuid() and not meta.st_mode & 0o077
            and 0 < meta.st_size <= 4096 and (windowless or not auth.samefile(os.environ["XAUTHORITY"])),
            "unexpected desktop authorization")
    if windowless:
        return (["--ro-bind", str(path), str(path), "--ro-bind", str(auth), "/etc/desktop-auth"],
                {"DISPLAY": number, "XAUTHORITY": "/etc/desktop-auth"})
    mounts = offline.x11()
    require(mounts[0] == mounts[3] == "--ro-bind", "unexpected child display")
    return (["--ro-bind", str(path), str(path), "--ro-bind", str(auth), "/etc/desktop-auth",
             "--ro-bind", mounts[1], "/opt/screen", "--ro-bind", mounts[4], "/opt/auth"],
            {"DISPLAY": number, "XAUTHORITY": "/etc/desktop-auth", "QA_CHILD_SCREEN": os.environ["DISPLAY"]})


def system(command: list[str]):
    extra = os.environ.get("BV2_QA_USR")
    if extra:
        path = Path(extra)
        require(path.is_absolute() and path.resolve() == path
                and (path / "lib/x86_64-linux-gnu").is_dir(), "invalid Debian desktop runtime")
        command.extend(["--overlay-src", "/usr", "--overlay-src", extra, "--ro-overlay", "/usr"])
    else:
        command.extend(["--ro-bind", "/usr", "/usr"])
    for path in ("ld.so.cache", "passwd", "group", "fonts", "ssl/certs", "xdg", "alternatives"):
        command.extend(["--ro-bind", "/etc/" + path, "/etc/" + path])
    for name in ("lib", "lib64", "bin", "sbin"):
        command.extend(["--symlink", "usr/" + name, "/" + name])
    for folder in ("block", "bus", "class", "dev", "devices"):
        command.extend(["--dir", "/sys/" + folder])


def signed_mounts(runtime: Path, version: str) -> list[str]:
    """Expose only the installed metadata, pointer and proof, never profile data."""
    root = runtime.parent.parent
    require(version in ("0.0.3-qa.1", "0.0.4-qa.1", "0.0.5-qa.1") and root.name == "tao-browser"
            and runtime.parent.name == "runtime" and root.parent.name == "plugins",
            "unexpected signed SDK runtime")
    version_dir = "versions/" + version + "/"
    names = ["active.json"] + [version_dir + item for item in (
        "module.json", "qa-inventory.json", ".taomni-trust/package.taomni-plugin",
        ".taomni-trust/signature.minisig")]
    mounts = []
    for name in names:
        path = root / name
        require(path.resolve() == path and regular(path).st_uid == os.getuid()
                and not path.stat().st_mode & 0o7022, "invalid SDK proof file")
        mounts.extend(["--ro-bind", str(path), "/opt/qa-activation/tao-browser/" + name])
    return mounts


def desktop_command(target: Path, resources: Path, work: Path, runtime: Path,
                    *, sdk_version: str | None = None, seat=None, switch_data: Path | None = None) -> list[str]:
    check_root(work, executable=False)
    require(resources.resolve() == resources and resources.is_dir(), "no desktop resources")
    check_root(runtime, executable=True)
    inputs = work / "input"
    inputs.mkdir(mode=0o700)
    offline.private_mounts(inputs)
    for path in build_owner.OWNER_SCRIPTS:
        shutil.copyfile(path, inputs / "harness" / path.name)
    expected = build_owner.harness()
    require({p.name: {"bytes": regular(p).st_size, "sha256": digest(p)}
             for p in (inputs / "harness").iterdir()} == expected, "unexpected observer content")
    home = work / "profile"
    home.mkdir(mode=0o700)
    recovery = work / "recovery"
    recovery.mkdir(mode=0o700)
    (inputs / "images").mkdir(mode=0o700)
    windowless = sdk_version in ("0.0.4-qa.1", "0.0.5-qa.1")
    if seat is not None:
        require(sdk_version == "0.0.5-qa.1", "nested desktop requires the CPU-only SDK")
        screens, screen_env = seat.bindings()
    else:
        screens, screen_env = displays(windowless=windowless)
    if windowless:
        require("/opt/screen" not in screens and "/opt/auth" not in screens
                and "QA_CHILD_SCREEN" not in screen_env, "unexpected child display")
    cmd = ["/usr/bin/bwrap", "--clearenv", "--unshare-all", "--die-with-parent",
           "--new-session", "--cap-drop", "ALL"]
    system(cmd)
    cmd.extend(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run",
                "--tmpfs", "/home", "--dir", "/tmp/.X11-unix", "--dir", "/opt",
                "--perms", "0700", "--dir", "/run/qa", *screens,
                "--ro-bind", "/usr", "/opt/stock", "--ro-bind", "/etc/fonts", "/opt/fonts",
                "--ro-bind", str(target), "/opt/desktop/taomni",
                "--ro-bind", str(resources), "/opt/desktop/resources",
                "--ro-bind", str(inputs), "/opt/input", "--ro-bind", str(runtime), "/opt/input/images",
                "--bind", str(inputs / "state"), "/opt/state", "--bind", str(recovery), "/opt/recovery",
                "--bind", str(home), "/home/qa"])
    if switch_data is not None:
        require(seat is None and sdk_version in ("0.0.3-qa.1", "0.0.5-qa.1")
                and target.parent.name.startswith("sdk-upgrade-")
                and switch_data == target.parent / "desktop-profile/data", "wrong persistent QA profile")
        check_root(switch_data, executable=False)
        # Only the Core data tree survives. No previous WebKit cache,
        # engine state or executable is carried across the transition.
        (home / "data").mkdir(mode=0o700)
        cmd.extend(["--bind", str(switch_data), "/home/qa/data"])
    if sdk_version is not None:
        cmd.extend(signed_mounts(runtime, sdk_version))
    env = {
        "HOME": "/home/qa", "NEWMOB_DATA_DIR": "/home/qa/data", "NEWMOB_CACHE_DIR": "/home/qa/cache",
        "NEWMOB_CONFIG_DIR": "/home/qa/config", "PATH": "/usr/bin:/bin", "LANG": "C.UTF-8",
        "XDG_CURRENT_DESKTOP": "XFCE", "XDG_SESSION_TYPE": "x11", "XDG_RUNTIME_DIR": "/run/qa",
        "GDK_BACKEND": "x11", "NO_AT_BRIDGE": "1", **screen_env,
    }
    for name, value in env.items():
        cmd.extend(["--setenv", name, value])
    return [*cmd, "--chdir", "/home/qa", "/usr/bin/dbus-run-session", "--", "/opt/desktop/taomni"]
