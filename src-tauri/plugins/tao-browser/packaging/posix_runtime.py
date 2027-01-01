"""Flatten a verified POSIX CEF distribution into a signed module payload.

The SDK digest is checked by the caller before extraction. Only regular files
are archived. The macOS adapter rebuilds the four precise CEF links and checks
the bundle signature again after installing a single-use executable copy.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import plistlib
import stat
import subprocess

CEF = "158.0.7+g8900448+chromium-158.0.8127.108"
APP = "taomni_browser"
FRAMEWORK = "Chromium Embedded Framework"
IDENTIFIER = "com.taomni.app.qa.browserengine"
HELPERS = {"": "", " (Alerts)": ".alerts", " (GPU)": ".gpu",
           " (Plugin)": ".plugin", " (Renderer)": ".renderer"}
ALIASES = {FRAMEWORK: "Versions/A/" + FRAMEWORK, "Libraries": "Versions/A/Libraries",
           "Resources": "Versions/A/Resources", "Versions/Current": "A"}
LINUX_NAMES = "5ddc2f912f5b8635b8301eb3987f1aade0df75455a55508d6bd128f9ab4adafc"


def require(value, message: str) -> None:
    if not value:
        raise ValueError(message)


def digest(path: Path) -> str:
    with path.open("rb") as src:
        return hashlib.file_digest(src, "sha256").hexdigest()


def canonical(data) -> bytes:
    return (json.dumps(data, sort_keys=True, separators=(",", ":")) + "\n").encode("utf-8")


def ordinary(path: Path) -> None:
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and 0 < info.st_size <= 3 * 1024 ** 3
            and path.resolve(strict=True) == path, "unexpected runtime source")


def add(files: dict, name: str, path: Path, executable=False) -> None:
    ordinary(path)
    require(0 < len(name.encode()) <= 1024 and all(part not in ("", ".", "..")
            and part.strip() == part for part in name.split("/")) and not set(name) & set("\\:")
            and all(ord(c) >= 32 for c in name) and name not in files, "invalid runtime name")
    files[name] = (path, executable)


def linux(files: dict, sdk: Path, output: Path) -> None:
    add(files, APP, output / APP, True)
    for group in ("Release", "Resources"):
        base = sdk / group
        for path in sorted(base.rglob("*")):
            require(not path.is_symlink(), "indirect SDK member")
            if path.is_dir() or path == sdk / "Release/chrome-sandbox":
                continue
            add(files, path.relative_to(base).as_posix(), path)
    names = "".join(n + "\n" for n in sorted(files))
    require(len(files) == 232 and hashlib.sha256(names.encode()).hexdigest() == LINUX_NAMES,
            "unrecognized Linux SDK inventory")


def validate_plist(bundle: Path, name: str, identifier: str) -> Path:
    info = bundle / "Contents/Info.plist"
    ordinary(info)
    values = plistlib.loads(info.read_bytes())
    require(values["CFBundleIdentifier"] == identifier and values["CFBundleExecutable"] == name
            and values["CFBundlePackageType"] == "APPL" and values["LSUIElement"] is True
            and values["NSCameraUsageDescription"] and values["NSMicrophoneUsageDescription"],
            "unexpected signed browser identity")
    image = bundle / "Contents/MacOS" / name
    ordinary(image)
    return image


def signed(bundle: Path) -> None:
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep",
                    "--all-architectures", str(bundle)], check=True)


def darwin(files: dict, output: Path, platform: str) -> None:
    app = output / (APP + ".app")
    frameworks = app / "Contents/Frameworks"
    framework = frameworks / (FRAMEWORK + ".framework")
    images = [validate_plist(app, APP, IDENTIFIER)]
    expected_helpers = set()
    for suffix, role in HELPERS.items():
        name = APP + " Helper" + suffix
        helper = frameworks / (name + ".app")
        expected_helpers.add(helper)
        images.append(validate_plist(helper, name, IDENTIFIER + ".helper" + role))
        signed(helper)
    require(set(frameworks.glob("*.app")) == expected_helpers, "unexpected helper set")
    images.append(framework / "Versions/A" / FRAMEWORK)
    links = {}
    for path in sorted(app.rglob("*")):
        if path.is_symlink():
            name = path.relative_to(framework).as_posix()
            require(name in ALIASES and os.readlink(path) == ALIASES[name]
                    and path.resolve(strict=True) == path.parent / ALIASES[name], "invalid framework link")
            links[name] = os.readlink(path)
        elif not path.is_dir():
            add(files, path.relative_to(output).as_posix(), path, bool(path.stat().st_mode & 0o111))
    require(links == ALIASES, "missing framework link")
    for image in images:
        ordinary(image)
        require(os.access(image, os.X_OK), "non-executable CEF image")
        subprocess.run(["/usr/bin/lipo", str(image), "-verify_arch",
                        "arm64" if platform == "darwin-aarch64" else "x86_64"], check=True)
    signed(app)


def inventory(sdk: Path, output: Path, platform: str) -> tuple[bytes, dict]:
    require(CEF in (sdk / "include/cef_version.h").read_text(), "wrong CEF version")
    files = {}
    for name in ("LICENSE.txt", "CREDITS.html"):
        add(files, name, sdk / name)
    if platform == "linux-x86_64":
        linux(files, sdk, output)
    elif platform in ("darwin-aarch64", "darwin-x86_64"):
        darwin(files, output, platform)
    else:
        raise ValueError("unsupported architecture")
    require(len(files) <= 4096 and len(files) == len({name.casefold() for name in files}),
            "unsafe runtime tree")
    index = {name: {"bytes": path.stat().st_size, "sha256": digest(path), "executable": execute}
             for name, (path, execute) in files.items()}
    data = canonical({"schema": 3, "cef": CEF, "platform": platform, "files": index})
    require(len(data) <= 2 * 1024 * 1024, "oversized SDK inventory")
    return data, files
