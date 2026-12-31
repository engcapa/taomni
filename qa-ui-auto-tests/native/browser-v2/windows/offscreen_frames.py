"""Check actual CEF BGRA pixels both at frame delivery and during replay."""
from __future__ import annotations

import hashlib
from pathlib import Path

from PIL import Image

from candidate import require
from receipt_archive import read_bytes
from source_evidence import regular_file

EXTENT = (800, 500)
FRAME_BYTES = 800 * 500 * 4
FRAMES = {"blank": (255, 255, 255), "page": (23, 55, 86), "input": (115, 55, 83)}


def pixels(data: bytes, name: str) -> str:
    require(len(data) == FRAME_BYTES and data[3::4] == b"\xff" * (FRAME_BYTES // 4),
            "invalid opaque BGRA frame")
    image = Image.frombytes("RGB", EXTENT, data, "raw", "BGRX")
    if name == "blank":
        require(image.getextrema() == ((255, 255),) * 3, "unexpected blank frame")
    else:
        require(image.crop((0, 240, 800, 500)).getextrema() == tuple((v, v) for v in FRAMES[name]),
                "incorrect page background")
        for box, color in [((56, 168, 240, 208), (255, 255, 255)), ((272, 168, 456, 208), (93, 225, 191))]:
            counts = image.crop(box).getcolors(8192) or []
            require(sum(n for n, rgb in counts if rgb == color) > 4200, "missing fixture controls")
    return hashlib.sha256(data).hexdigest()


def receive(cwd: Path, output: Path, record: dict, name: str) -> None:
    source = cwd / (name + ".bgra")
    require(cwd.resolve(strict=True) == cwd and regular_file(source).st_size == FRAME_BYTES,
            "unexpected frame file")
    with source.open("rb") as stream:
        data = stream.read(FRAME_BYTES + 1)
    digest = pixels(data, name)
    with (output / source.name).open("xb") as stream:
        stream.write(data)
    record.setdefault("offscreenFrames", {})[name] = digest


def replay(directory: Path, record: dict, report: dict) -> None:
    frames = record["offscreenFrames"]
    require(frames.keys() == FRAMES.keys(), "missing offscreen frame")
    for name in FRAMES:
        data = read_bytes(directory / (name + ".bgra"), report)
        require(pixels(data, name) == frames[name], "offscreen frame mismatch")
