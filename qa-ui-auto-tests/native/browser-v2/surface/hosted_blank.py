"""Disposable signed tree for native, blank-only CI diagnostics. No platform credentials."""
from __future__ import annotations

import hashlib
import json
import mmap
import os
import re
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import time

from blank_peer import observe, require
from bundle_inventory import APP, FRAMEWORK, inventory
from sdk import VERSION


def service_key(value):
    key = 0
    for c in value:
        key = (131 * key + c) & 0xffffffffffffffff
    return key


def identify_service(library, key):
    # An identifier is recorded only if it occurs as a NUL-terminated
    # Mojo name in the verified SDK and the lookup is unambiguous.
    with library.open("rb") as source, mmap.mmap(source.fileno(), 0, access=mmap.ACCESS_READ) as buf:
        names = set()
        start = 0
        while (index := buf.find(b".mojom.", start)) >= 0:
            start = index + 7
            left = buf.rfind(b"\0", max(0, index - 65), index)
            right = buf.find(b"\0", start, start + 97)
            if left < 0 or right < 0:
                continue
            name = buf[left + 1:right]
            if re.fullmatch(rb"[a-z_0-9.]{1,64}\.mojom\.[A-Za-z0-9_]{1,96}", name) and service_key(name) == key:
                names.add(name.decode("ascii"))
    return next(iter(names)) if len(names) == 1 else "unknown"


def mac_postflight(binary, result):
    # Chromium can briefly hold a hard link to the main executable for
    # its code-sign clone. Still require a single link in the final manifest.
    result["initialExecutableLinks"] = binary.lstat().st_nlink
    for _ in range(50):
        if binary.lstat().st_nlink == 1:
            break
        time.sleep(.1)
    result["finalExecutableLinks"] = binary.lstat().st_nlink
    if "refusedServiceKey" in result:
        library = binary.parents[1] / "Frameworks" / (FRAMEWORK + ".framework") / "Versions/A" / FRAMEWORK
        result["refusedService"] = identify_service(library, result.pop("refusedServiceKey"))


def manifest(tree, report=None):
    entries = {}
    for path in sorted(tree.rglob("*")):
        info = path.lstat()
        mode = stat.S_IMODE(info.st_mode)
        require(path.resolve(strict=True).is_relative_to(tree), "external runtime link")
        if path.is_symlink():
            require(not path.readlink().is_absolute(), "absolute runtime link")
            value = ["link", str(path.readlink())]
        elif path.is_dir():
            value = ["dir", mode]
        else:
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
                if report is not None:
                    report["specialFile"] = {"type": stat.filemode(info.st_mode)[0],
                                             "links": info.st_nlink,
                                             "depth": len(path.relative_to(tree).parts),
                                             "isExecutable": bool(mode & 0o111)}
                raise ValueError("special runtime file")
            with path.open("rb") as source:
                value = ["file", mode, info.st_size, hashlib.file_digest(source, "sha256").hexdigest()]
        entries[path.relative_to(tree).as_posix()] = value
    require(entries, "empty tree")
    return json.dumps(entries, sort_keys=True, separators=(",", ":")).encode()


def sign(root, tree):
    # The key and proof remain outside the launch tree. Remove the private
    # key before admitting any subprocess from that tree.
    private, public, signature = (root / name for name in ("once.pem", "public.pem", "tree.sig"))
    payload = manifest(tree)
    try:
        subprocess.run(["openssl", "genrsa", "-out", private, "3072"], check=True,
                       stderr=subprocess.DEVNULL)
        subprocess.run(["openssl", "rsa", "-in", private, "-pubout", "-out", public], check=True)
        subprocess.run(["openssl", "dgst", "-sha256", "-sign", private, "-out", signature],
                       input=payload, check=True)
    finally:
        private.unlink(missing_ok=True)
    subprocess.run(["openssl", "dgst", "-sha256", "-verify", public, "-signature", signature],
                   input=manifest(tree), check=True)
    return hashlib.sha256(payload).hexdigest()


def mac_image(root, sdk):
    tree = root / "image"
    tree.mkdir(mode=0o700)
    source, = (root / "surface").rglob(APP + ".app")
    app = tree / source.name
    shutil.copytree(source, app, symlinks=True)
    frameworks = app / "Contents/Frameworks"
    framework = frameworks / (FRAMEWORK + ".framework")
    # Ad-hoc code seals for the private QA copy, not a release Apple identity.
    # The independent one-use signature covers the entire staged bundle.
    libraries = sorted((framework / "Versions/A/Libraries").glob("*.dylib"))
    for path in [*libraries, framework, *sorted(frameworks.glob("*.app")), app]:
        if path.suffix == ".app":
            # Chromium validates the running process with an XML serialization
            # of NSBundle's cached dictionary. Seal those exact bytes, including
            # Apple's current DOCTYPE, instead of CMake's template spelling.
            subprocess.run(["/usr/bin/plutil", "-convert", "xml1", path / "Contents/Info.plist"],
                           check=True, timeout=10)
        subprocess.run(["codesign", "--force", "--sign", "-", "--timestamp=none", path], check=True)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    inventory(tree, sdk)
    return tree, app / "Contents/MacOS" / APP


def linux_image(root, cef):
    tree = root / "image"
    tree.mkdir(mode=0o700)
    for name in [APP, "taomni_cef_host_qa"]:
        entry, = (root / "surface").rglob(name)
        shutil.copyfile(entry, tree / name)
    for directory in ("Release", "Resources"):
        for path in (cef / directory).iterdir():
            if path.name == "chrome-sandbox":
                continue
            require(not (tree / path.name).exists() and not path.is_symlink(), "runtime collision")
            if path.is_dir():
                shutil.copytree(path, tree / path.name, symlinks=True)
            else:
                shutil.copyfile(path, tree / path.name)
    for path in tree.rglob("*"):
        require(not path.is_symlink(), "unexpected runtime link")
        path.chmod(0o700 if path.is_dir() else
                   0o500 if path.name in {APP, "taomni_cef_host_qa"} else 0o400)
    inventory(tree, "linux64")
    return tree


def linux_observe(tree, work, result):
    probe = Path(__file__).with_name("blank_peer.py")
    command = ["/usr/bin/bwrap", "--unshare-all", "--new-session", "--die-with-parent",
               "--clearenv", "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib",
               "--symlink", "usr/lib64", "/lib64", "--proc", "/proc", "--dev", "/dev",
               "--tmpfs", "/tmp", "--dir", "/opt", "--ro-bind", tree, "/opt/taomni-cef-qa",
               "--ro-bind", probe, "/peer.py", "--bind", work, "/work", "--chdir", "/work"]
    command.extend(["--dir", "/observer"])
    for name in ("sandbox_observer", "control_channels", "mapped_system", "thread_evidence",
                 "role_namespaces", "offline_traffic"):
        source = probe.parent.parent / "linux" / (name + ".py")
        require(source.is_file() and not source.is_symlink(), "missing observer input")
        command.extend(["--ro-bind", source, "/observer/" + source.name])
    for path in ["/etc/fonts", "/etc/ld.so.cache", "/etc/localtime", "/etc/machine-id"]:
        if Path(path).exists():
            command.extend(["--ro-bind", path, path])
    result["renderDeviceAvailable"] = bool(list(Path("/dev/dri").glob("renderD*")))
    command.extend(["/usr/bin/python3", "-I", "-B", "/peer.py", VERSION])
    completed = subprocess.run(command, stdout=subprocess.PIPE, timeout=50,
                               env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"})
    if completed.stdout:
        result.update(json.loads(completed.stdout))
    require(completed.returncode == 0 and result.get("ok"), "linux diagnostic failed")


def mac_observe(binary, work, result, metal):
    if not metal or metal["kind"] != "intel":
        observe(binary, work, VERSION, result)
        return
    from mac_graphics import sample_intel, verified_intel
    observe(binary, work, VERSION, result, mac_gpu=sample_intel)
    # Evaluate after normal shutdown. A missing counter must not be the
    # reason the observer terminates an otherwise healthy browser.
    result["intelHardwareVerified"] = verified_intel(metal, result["helpers"])
    require(result["intelHardwareVerified"], "missing Intel GPU work at first frame")


def run(root, cef, sdk, record):
    require(os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("QA_BLANK") == "1"
            and os.getuid() != 0, "explicit hosted blank only")
    repeat = os.environ.get("QA_MAC_SHUTDOWN") == "1"
    require(not repeat or sys.platform == "darwin", "macOS shutdown only")
    if sdk == "linux64":
        tree, binary = linux_image(root, cef), None
    else:
        tree, binary = mac_image(root, sdk)
    digest = sign(root, tree)
    metal = None
    if sdk != "linux64" and record["graphics"] == "angle":
        from mac_graphics import preflight
        metal = preflight(root, sdk, record)
    for index in range(3 if repeat else 1):
        result = {"releaseEligible": False, "documentReleased": False,
                  "signer": "disposable-qa", "spawned": False, "treeSha256": digest}
        if repeat:
            record.setdefault("blankRuns", []).append(result)
        else:
            record["blank"] = result
        work = root / (f"work-{index}" if repeat else "work")
        work.mkdir(mode=0o700)
        try:
            if sys.platform == "linux":
                linux_observe(tree, work, result)
            else:
                mac_observe(binary, work, result, metal)
        finally:
            record["cefLaunched"] = record.get("cefLaunched", False) or result["spawned"]
            result["unchanged"] = False
            if sys.platform == "darwin":
                mac_postflight(binary, result)
                subprocess.run(["codesign", "--verify", "--deep", "--strict", binary.parents[2]], check=True)
                result["postflightCodeSignature"] = True
            result["unchanged"] = hashlib.sha256(manifest(tree, result)).hexdigest() == digest
        require(result["unchanged"], "candidate changed")
