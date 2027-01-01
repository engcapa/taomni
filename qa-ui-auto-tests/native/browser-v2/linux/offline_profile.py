"""Host name and desktop extension boundaries for signed offline Linux controls.

These mounts belong only to the isolated blank-window experiment. They are
not a network policy for a real browser or a substitute for service sandboxes.
"""
from __future__ import annotations

import os
from pathlib import Path
import re
import socket
import stat

import offline_traffic


ETC = Path("/etc")
MODULES = Path("/usr/lib/x86_64-linux-gnu/gio/modules")
LABEL = re.compile(r"[A-Za-z0-9_](?:[A-Za-z0-9_-]{0,61}[A-Za-z0-9_])?")


def require(ok, reason: str):
    if not ok:
        raise ValueError(reason)


def configuration(hostname: str) -> dict[str, bytes]:
    # Keep the local Xauthority name. Do not copy the host's address book,
    # resolver, search domains, name service plugins or network interfaces.
    require(0 < len(hostname) <= 253 and all(LABEL.fullmatch(p) for p in hostname.split("."))
            and not hostname.replace(".", "").isdigit()
            and hostname.lower() != "qa.invalid", "invalid-offline-hostname")
    try:
        socket.inet_aton(hostname)
    except OSError:
        pass
    else:
        raise ValueError("numeric-offline-hostname")
    aliases = "localhost"
    if hostname.lower() != "localhost":
        aliases += " " + hostname
    return {"hosts": f"127.0.0.1 {aliases}\n::1 {aliases}\n".encode("ascii"),
            "nsswitch.conf": b"hosts: files\n"}


def mounts(root: Path) -> list[str]:
    """Construct the arguments for an unshared mount namespace only."""
    args = []
    for name, contents in configuration(socket.gethostname()).items():
        path = root / name
        with path.open("xb") as output:
            os.fchmod(output.fileno(), 0o600)
            output.write(contents)
        args.extend(["--ro-bind", str(path), str(ETC / name)])
    # Loading a GLib backend can load extensions even with the in-memory
    # backend selected. Do not set a module search path. Keep the existing
    # /usr tree read-only and mask this optional desktop extension directory.
    require(MODULES.is_dir() and MODULES.resolve(strict=True) == MODULES, "unknown-gio-root")
    empty = root / "empty-gio"
    empty.mkdir(mode=0o700)
    args.extend(["--ro-bind", str(empty), str(MODULES)])
    return args


def sealed(path: Path, mode: int):
    info = path.lstat()
    require(info.st_uid == os.getuid() and info.st_mode == mode
            and os.statvfs(path).f_flag & os.ST_RDONLY, "unexpected-offline-mount")
    return info


def observe() -> dict:
    files = configuration(socket.gethostname())
    for name, contents in files.items():
        path = ETC / name
        info = sealed(path, stat.S_IFREG | 0o600)
        require(info.st_nlink == 1 and info.st_size == len(contents)
                and path.read_bytes() == contents, "unexpected-offline-configuration")
    sealed(MODULES, stat.S_IFDIR | 0o700)
    require(not any(MODULES.iterdir()), "external-desktop-modules")
    return {"readOnlyFiles": len(files), "hosts": "files", "desktopModules": 0}


def after_cleanup() -> dict | None:
    # Keep the failed session visible while withholding its final proof.
    try:
        return observe()
    except (OSError, ValueError):
        return None


def valid(row) -> bool:
    return (isinstance(row, dict) and row.keys() == {"readOnlyFiles", "hosts", "desktopModules"}
            and type(row["readOnlyFiles"]) is int and row["readOnlyFiles"] == 2
            and row["hosts"] == "files" and type(row["desktopModules"]) is int
            and row["desktopModules"] == 0)


def check_names() -> None:
    """Run fixed positive and negative lookups only in the inert control."""
    require(not Path("/opt/taomni-cef-qa").exists() and not Path("/workspace").exists()
            and Path("/proc/1/exe").readlink().name == "bwrap" and valid(observe())
            and offline_traffic.silent(offline_traffic.sample()), "invalid-resolver-control")
    for name in ("localhost", socket.gethostname()):
        addresses = socket.getaddrinfo(name, None, socket.AF_UNSPEC, socket.SOCK_STREAM)
        require(addresses and all(item[4][0] in ("127.0.0.1", "::1") for item in addresses),
                "nonlocal-host")
    try:
        socket.getaddrinfo("qa.invalid", None, socket.AF_UNSPEC, socket.SOCK_STREAM)
    except socket.gaierror as error:
        require(error.errno == socket.EAI_NONAME, "nonlocal-resolution-error")
    else:
        raise ValueError("unexpected-name-resolution")
    require(offline_traffic.silent(offline_traffic.sample()), "resolver-generated-traffic")
    print("Verified local name resolution and a missing name with zero traffic", flush=True)
