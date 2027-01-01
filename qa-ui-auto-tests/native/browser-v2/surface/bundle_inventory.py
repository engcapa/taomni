"""Verify the build layout and target CPU before any signing or execution."""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import plistlib
import struct


APP = "taomni_cef_qa"
IDENTIFIER = "com.taomni.app.qa.cefsurface"
HELPERS = {"": "", " (Alerts)": ".alerts", " (GPU)": ".gpu",
           " (Plugin)": ".plugin", " (Renderer)": ".renderer"}
FRAMEWORK = "Chromium Embedded Framework"


def inspect_binary(path: Path, sdk: str, *, library: bool) -> str:
    if not path.is_file() or path.is_symlink() or not os.access(path, os.X_OK):
        raise ValueError("missing executable or unexpected executable link")
    with path.open("rb") as source:
        header = source.read(64)
        if len(header) != 64:
            raise ValueError("truncated native header")
        if sdk == "linux64":
            kind, cpu = struct.unpack_from("<HH", header, 16)
            if header[:7] != b"\x7fELF\x02\x01\x01" or cpu != 62 or kind not in ((3,) if library else (2, 3)):
                raise ValueError("expected an x86-64 Linux ELF image")
        else:
            # Both pinned minimal distributions ship single-architecture images.
            magic, cpu, _, kind = struct.unpack_from("<IIII", header)
            target = {"macosarm64": 0x0100000C, "macosx64": 0x01000007}[sdk]
            if magic != 0xFEEDFACF or cpu != target or kind != (6 if library else 2):
                raise ValueError("wrong Mach-O type or architecture")
        source.seek(0)
        return hashlib.file_digest(source, "sha256").hexdigest()


def check_app(app: Path, name: str, identifier: str, *, helper: bool) -> Path:
    contents = app / "Contents"
    info = contents / "Info.plist"
    if info.resolve(strict=True) != info or not info.is_file():
        raise ValueError("unexpected bundle metadata link")
    with info.open("rb") as source:
        values = plistlib.load(source)
    if (values.get("CFBundleIdentifier") != identifier or values.get("CFBundleExecutable") != name
            or values.get("CFBundlePackageType") != "APPL"
            or (helper and values.get("LSUIElement") is not True)):
        raise ValueError("unexpected bundle identity or executable")
    return contents / "MacOS" / name


def inventory(target: Path, sdk: str) -> dict[str, str]:
    target = target.resolve(strict=True)
    if sdk == "linux64":
        paths = list(target.rglob(APP))
        if len(paths) != 1:
            raise ValueError("expected one Linux surface")
    else:
        apps = list(target.rglob(APP + ".app"))
        if len(apps) != 1:
            raise ValueError("expected one QA app")
        paths = [check_app(apps[0], APP, IDENTIFIER, helper=False)]
        frameworks = apps[0] / "Contents/Frameworks"
        expected = {APP + " Helper" + suffix + ".app" for suffix in HELPERS}
        if {p.name for p in frameworks.glob("*.app")} != expected:
            raise ValueError("unexpected helper set")
        for suffix, role in HELPERS.items():
            helper = APP + " Helper" + suffix
            paths.append(check_app(frameworks / (helper + ".app"), helper,
                                   IDENTIFIER + ".helper" + role, helper=True))
        bundle = frameworks / (FRAMEWORK + ".framework")
        aliases = {FRAMEWORK: "Versions/A/" + FRAMEWORK, "Libraries": "Versions/A/Libraries",
                   "Resources": "Versions/A/Resources", "Versions/Current": "A"}
        for name, destination in aliases.items():
            alias = bundle / name
            if (not alias.is_symlink() or alias.readlink() != Path(destination)
                    or alias.resolve(strict=True) != alias.parent / destination):
                raise ValueError("unexpected CEF framework alias")
        paths.append(bundle / "Versions/A" / FRAMEWORK)
    result = {}
    for path in paths:
        if path.resolve(strict=True) != path:
            raise ValueError("unexpected executable link")
        result[path.relative_to(target).as_posix()] = inspect_binary(path, sdk, library=path.name == FRAMEWORK)
    return result
