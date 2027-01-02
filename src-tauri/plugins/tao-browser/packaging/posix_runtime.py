"""Flatten a verified POSIX CEF distribution into a signed module payload.

The SDK digest is checked by the caller before extraction. Only regular files
are archived. The macOS adapter rebuilds the four precise CEF links and checks
the bundle signature again after installing a single-use executable copy.
"""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import plistlib
import stat
import shutil
import subprocess

CEF = "158.0.7+g8900448+chromium-158.0.8127.108"
APP = "taomni_browser"
FRAMEWORK = "Chromium Embedded Framework"
IDENTIFIER = "com.taomni.app.qa.browserengine"
RELEASE_IDENTIFIER = "com.taomni.browser"
APP_DIR = APP + ".app"
DIAGNOSTIC = "diagnostic/"
FRAMEWORKS = APP_DIR + "/Contents/Frameworks/"
CEF_DIR = FRAMEWORKS + FRAMEWORK + ".framework/"
CEF_VERSION = CEF_DIR + "Versions/A/"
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
            and all(isinstance(values[key], str) and values[key].strip()
                    for key in ("NSCameraUsageDescription", "NSMicrophoneUsageDescription")),
            "unexpected signed browser identity")
    image = bundle / "Contents/MacOS" / name
    ordinary(image)
    return image


def signed(bundle: Path) -> None:
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep",
                    "--all-architectures", str(bundle)], check=True)


def mac_bundles(identifier: str, *, diagnostic=False):
    prefix = DIAGNOSTIC if diagnostic else ""
    if diagnostic:
        identifier += ".diagnostic"
    yield prefix + APP_DIR, APP, identifier
    for suffix, role in HELPERS.items():
        name = APP + " Helper" + suffix
        yield prefix + FRAMEWORKS + name + ".app", name, identifier + ".helper" + role


def validate_aliases(root: Path, *, bundle_only=False) -> None:
    framework = root / CEF_DIR
    scope = root / APP_DIR if bundle_only else root
    links = {path for path in scope.rglob("*") if path.is_symlink()}
    require(links == {framework / name for name in ALIASES}, "unexpected CEF framework aliases")
    for name, target in ALIASES.items():
        link = framework / name
        require(os.readlink(link) == target and link.resolve(strict=True) == link.parent / target,
                "invalid framework link")


def flatten(root: Path) -> None:
    # Reject the entire tree before unlinking anything. Never follow or copy
    # a package-provided link into the signed archive.
    validate_aliases(root)
    for name in ALIASES:
        (root / CEF_DIR / name).unlink()


@contextmanager
def framework_links(root: Path):
    """Recreate only SDK-owned aliases for codesign, including during verification."""
    require(root.resolve(strict=True) == root and root.is_dir()
            and not any(p.is_symlink() for p in root.rglob("*")), "indirect CEF resource")
    created = []
    try:
        for name, relative in ALIASES.items():
            link = root / CEF_DIR / name
            target = link.parent / relative
            require(link.parent.resolve(strict=True) == link.parent and target.resolve(strict=True) == target
                    and not link.exists() and not link.is_symlink(), "unexpected CEF alias target")
            link.symlink_to(relative)
            created.append(link)
        validate_aliases(root)
        yield
        validate_aliases(root)
    finally:
        for link in reversed(created):
            if link.is_symlink():
                link.unlink()


@contextmanager
def diagnostic_framework(root: Path):
    """Sign and verify against the sealed framework, then discard the extra copy.

    A second SDK is never accepted from an artifact. Upon installation the
    same authenticated framework is extracted into exactly one of the apps.
    """
    source = root / CEF_DIR
    target = root / DIAGNOSTIC / CEF_DIR
    validate_aliases(root, bundle_only=True)
    require(target.parent.resolve(strict=True) == target.parent and not target.exists()
            and not target.is_symlink(), "duplicate diagnostic framework")
    target.mkdir()
    try:
        shutil.copytree(source, target, symlinks=True, dirs_exist_ok=True)
        validate_aliases(root / DIAGNOSTIC, bundle_only=True)
        yield
        validate_aliases(root / DIAGNOSTIC, bundle_only=True)
    finally:
        shutil.rmtree(target)


def executable(name: str) -> bool:
    return (name == APP or name == CEF_VERSION + FRAMEWORK
            or (name.startswith(CEF_VERSION + "Libraries/") and name.endswith(".dylib"))
            or any(name == f"{bundle}/Contents/MacOS/{image}"
                   for diagnostic in (False, True)
                   for bundle, image, _ in mac_bundles(RELEASE_IDENTIFIER, diagnostic=diagnostic)))


def darwin(files: dict, output: Path, platform: str) -> None:
    images = [output / CEF_VERSION / FRAMEWORK]
    validate_aliases(output, bundle_only=True)
    for diagnostic in (False, True):
        bundles = list(mac_bundles(IDENTIFIER, diagnostic=diagnostic))
        app = output / bundles[0][0]
        frameworks = app / "Contents/Frameworks"
        helpers = {output / path for path, _, _ in bundles[1:]}
        require(set(frameworks.glob("*.app")) == helpers, "unexpected helper set")
        for bundle, name, identifier in bundles:
            images.append(validate_plist(output / bundle, name, identifier))
        for helper in helpers:
            signed(helper)
        if diagnostic:
            with diagnostic_framework(output):
                signed(app)
        else:
            signed(app)
        for path in sorted(app.rglob("*")):
            if not path.is_symlink() and not path.is_dir():
                key = path.relative_to(output).as_posix()
                add(files, key, path, executable(key))
    for image in images:
        ordinary(image)
        require(os.access(image, os.X_OK), "non-executable CEF image")
        subprocess.run(["/usr/bin/lipo", str(image), "-verify_arch",
                        "arm64" if platform == "darwin-aarch64" else "x86_64"], check=True)


def inventory(sdk: Path, output: Path, platform: str) -> tuple[bytes, dict]:
    require(CEF in (sdk / "include/cef_version.h").read_text(), "wrong CEF version")
    files = {}
    for name in ("LICENSE.txt", "CREDITS.html"):
        add(files, name, sdk / name)
    if platform in ("linux-x86_64", "linux-aarch64"):
        linux(files, sdk, output)
    elif platform in ("darwin-aarch64", "darwin-x86_64"):
        darwin(files, output, platform)
    else:
        raise ValueError("unsupported architecture")
    return encode(files, platform), files


def encode(files: dict, platform: str) -> bytes:
    require(len(files) <= 4096 and len(files) == len({name.casefold() for name in files}),
            "unsafe runtime tree")
    index = {name: {"bytes": path.stat().st_size, "sha256": digest(path), "executable": execute}
             for name, (path, execute) in files.items()}
    data = canonical({"schema": 3, "cef": CEF, "platform": platform, "files": index})
    require(len(data) <= 2 * 1024 * 1024, "oversized SDK inventory")
    return data
