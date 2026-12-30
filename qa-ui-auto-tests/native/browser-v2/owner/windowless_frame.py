"""Read back exactly one post-load, non-accelerated blank view, without X."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import stat

from sandbox_observer import require
from x11_surface import HEIGHT, WIDTH, png


BYTES = WIDTH * HEIGHT * 4
FORMAT = "BGRA8"
MARKERS = {"windowless": "/opt/taomni-windowless-blank", "cpu-view": "/opt/taomni-cpu-view-blank"}
SCHEMAS = {"windowless": "taomni-linux-qa-windowless-v1", "cpu-view": "taomni-linux-qa-cpu-view-v1"}


# These fixed tags locate startup failures. No log text, option values
# or names supplied by a child may leave the isolated controller.
REFUSALS = {
    "view-created": b"CEF QA windowless view established",
    "invalidated": b"CEF QA windowless invalidation requested",
    "painted": b"CEF QA windowless paint acknowledged",
    "invalid-replay": b"CEF QA windowless invalid replay",
    "command-policy": b"CEF windowless policy refused",
    "session": b"CEF windowless session refused",
    "invalid-ozone": b"Invalid ozone platform",
    "no-x11": b"Missing X server",
    "platform-init": b"The platform failed to initialize",
    "display-init": b"Failed to initialize platform",
    "gl-unavailable": b"Requested GL implementation",
    "context": b"Failed to create shared context",
    "no-visual": b"Unable to find a suitable visual",
    "vulkan-instance": b"vkCreateInstance failed",
    "gpu-access": b"GPU access is blocked",
    "sandbox-refused": b"Failed to initialize sandbox",
}


def failure_kinds(stream) -> list[str]:
    try:
        fd = stream.fileno()
        require(stat.S_ISREG(os.fstat(fd).st_mode), "invalid error stream")
        sample = os.pread(fd, 128 * 1024, 0)
        return [key for key, value in REFUSALS.items() if value in sample]
    except (OSError, ValueError):
        return ["unavailable"]


def isolated(mode: str | None = None) -> None:
    active = [key for key, path in MARKERS.items() if os.path.lexists(path)]
    require(len(active) == 1 and (mode is None or mode == active[0]), "ambiguous screenless marker")
    require(not any(key in os.environ for key in ("DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY",
                                                 "WAYLAND_SOCKET", "DBUS_SESSION_BUS_ADDRESS"))
            and not any(os.path.lexists(path) for path in ("/tmp/.X11-unix", "/etc/qa-xauth",
                                                         "/opt/taomni-display-blank",
                                                         "/opt/taomni-host-display-blank"))
            and (os.statvfs(MARKERS[active[0]]).f_flag & os.ST_RDONLY) != 0,
            "unexpected windowless display scope")


def stamp(info):
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_uid == os.getuid()
            and stat.S_IMODE(info.st_mode) == 0o600 and info.st_size == BYTES, "invalid view buffer")
    return info.st_dev, info.st_ino, info.st_ctime_ns


def read_frame(path: Path) -> bytes:
    original = stamp(path.lstat())
    require(path.resolve() == path, "redirected buffer")
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as stream:
        require(original == stamp(os.fstat(stream.fileno())), "replaced buffer")
        data = stream.read(BYTES + 1)
        require(original == stamp(os.fstat(stream.fileno())) == stamp(path.lstat())
                and data == b"\xff" * BYTES, "unconfirmed white buffer")
    return data


def proof(data: bytes, owner: int, image: bytes) -> dict:
    require(type(owner) is int and owner > 1, "wrong buffer owner")
    return {"owner": owner, "kind": "on-paint", "format": FORMAT, "width": WIDTH, "height": HEIGHT,
            "sourceBytes": len(data), "sourceSha256": hashlib.sha256(data).hexdigest(),
            "bytes": len(image), "sha256": hashlib.sha256(image).hexdigest()}


def capture(state: Path, owner: int, mode: str) -> dict:
    isolated(mode)
    raw = read_frame(state / "windowless.bgra")
    rgb = bytearray(WIDTH * HEIGHT * 3)
    for channel in range(3):
        rgb[channel::3] = raw[2-channel::4]
    image = png(bytes(rgb))
    with (state / "blank.png").open("xb") as stream:
        stream.write(image)
    return proof(raw, owner, image)


def check(frame: dict, image: bytes) -> None:
    raw = b"\xff" * BYTES
    require(frame == proof(raw, frame["owner"], image)
            and all(type(frame[k]) is int for k in ("width", "height", "sourceBytes", "bytes")),
            "unverified windowless buffer")
