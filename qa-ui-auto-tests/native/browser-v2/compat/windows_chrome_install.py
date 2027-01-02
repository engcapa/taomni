"""Reproduce Chromium's install-file access in disposable Windows comparisons."""
from __future__ import annotations

import hashlib
import io
import os
from pathlib import Path, PureWindowsPath
import re
import shutil
import stat
import tempfile
import zipfile

from qa_ui_auto.fixtures.browser_compat.chrome_preflight_win import INSTALL_CAPABILITIES

ROOT = "chrome-win64"
# Chromium 158 chrome/installer/setup/configure_app_container_sandbox.cc
READ_EXECUTE = 0x1200A9  # FILE_GENERIC_READ | FILE_GENERIC_EXECUTE
INHERIT = 3  # OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE


def require(ok):
    if not ok:
        raise RuntimeError("Unexpected Windows Chrome comparison installation")


def ordinary(path, directory):
    info = path.lstat()
    require(not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)
    require(stat.S_ISDIR(info.st_mode) if directory else
            stat.S_ISREG(info.st_mode) and info.st_nlink == 1)
    require(path.is_absolute() and path.resolve(strict=True) == path)
    return info.st_dev, info.st_ino


def validate_scope(archive, target, env, temp):
    require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and env.get("RUNNER_OS") == "Windows" and env.get("RUNNER_ARCH") == "X64"
            and env.get("QA_GROUP") in {"stock", "controlled", "public-h3"}
            and not any(env.get(key) for key in ("TAOMNI_QA_BROWSER_PUBLIC",
                        "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_CHROME")))
    if env["QA_GROUP"] == "public-h3":
        require(env.get("GITHUB_EVENT_NAME") == "workflow_dispatch" and target.name == "chrome"
                and not any(v for k, v in env.items() if k.startswith(("TAOMNI_", "QA_BROWSER_RELEASE_"))))
    runner = Path(env["RUNNER_TEMP"])
    require(archive == runner / "tao-verified-sdk" / "chrome-win64.zip")
    scratch = target.parent
    if target.name == "reference":
        require(env["QA_GROUP"] == "stock" and scratch.parent == runner
                and re.fullmatch(r"tao-origin-[a-z0-9_]{8}", scratch.name))
    else:
        require(target.name == "chrome" and scratch.parent == temp
                and re.fullmatch(r"browser-qa-[a-z0-9_]{8}", scratch.name))
    for folder in (runner, archive.parent, scratch.parent, scratch):
        ordinary(folder, True)
    ordinary(archive, False)
    require(not os.path.lexists(target))


def members(package):
    # The pinned CfT zip has only regular files. Never delegate reparse or
    # link creation to a general-purpose extractor in this ACL-bearing tree.
    files = {}
    directories = set()
    for entry in package.infolist():
        fields = entry.filename.split("/")
        require(entry.orig_filename == entry.filename and len(fields) >= 2 and fields[0] == ROOT)
        require(stat.S_ISREG(entry.external_attr >> 16)
                and not entry.external_attr & stat.FILE_ATTRIBUTE_REPARSE_POINT)
        for part in fields:
            require(re.fullmatch(r"[a-zA-Z0-9_. -]+", part) and not part.endswith((".", " "))
                    and not PureWindowsPath(part).is_reserved())
        name = PureWindowsPath(*fields)
        require(name not in files and name not in directories)
        for folder in name.parents:
            require(folder not in files)
            if folder.parts:
                directories.add(folder)
        files[name] = entry
    require(all(PureWindowsPath(ROOT, image) in files for image in ("chrome.exe", "chrome.dll")))
    return files, directories


def read_acl(security, path):
    descriptor = security.GetFileSecurity(str(path), security.DACL_SECURITY_INFORMATION)
    acl = descriptor.GetSecurityDescriptorDacl()
    require(acl is not None and 0 < acl.GetAceCount() <= 64)
    entries = []
    for i in range(acl.GetAceCount()):
        (kind, flags), mask, sid = acl.GetAce(i)
        entries.append((security.ConvertSidToStringSid(sid), kind, flags, mask))
    return acl, sorted(entries)


def grant_empty_root(security, root):
    # Grant on the newly created empty program directory only. All files
    # subsequently inherit these two read/execute rules when created.
    identity = ordinary(root, True)
    require(not any(root.iterdir()))
    acl, existing = read_acl(security, root)
    require(not any(sid in INSTALL_CAPABILITIES for sid, *_ in existing))
    expected = list(existing)
    for sid in INSTALL_CAPABILITIES:
        acl.AddAccessAllowedAceEx(2, INHERIT, READ_EXECUTE, security.ConvertStringSidToSid(sid))
        expected.append((sid, 0, INHERIT, READ_EXECUTE))
    security.SetNamedSecurityInfo(str(root), security.SE_FILE_OBJECT, security.DACL_SECURITY_INFORMATION,
                                  None, None, acl, None)
    require(ordinary(root, True) == identity and read_acl(security, root)[1] == sorted(expected))


def unpack(package, target, security):
    files, directories = members(package)
    target.mkdir(mode=0o700)
    ordinary(target, True)
    parent_acl = read_acl(security, target)[1]
    require(not any(sid in INSTALL_CAPABILITIES for sid, *_ in parent_acl))
    root = target / ROOT
    root.mkdir(mode=0o700)
    grant_empty_root(security, root)
    identities = {root: ordinary(root, True)}
    for directory in sorted(directories, key=lambda name: len(name.parts)):
        path = target.joinpath(*directory.parts)
        if path != root:
            require(ordinary(path.parent, True) == identities[path.parent])
            path.mkdir()
            identities[path] = ordinary(path, True)
    for name, entry in files.items():
        path = target.joinpath(*name.parts)
        require(ordinary(path.parent, True) == identities[path.parent])
        with package.open(entry) as source, path.open("xb") as output:
            shutil.copyfileobj(source, output, length=1024 * 1024)
        identities[path] = ordinary(path, False)
        require(path.stat().st_size == entry.file_size)

    # Bind all grants to ordinary archive entries. Reject a second name for
    # any file, a substituted junction or any additional child before launch.
    require(list(target.iterdir()) == [root] and read_acl(security, target)[1] == parent_acl)
    observed = {root}
    for path, identity in identities.items():
        folder = PureWindowsPath(*path.relative_to(target).parts) in directories
        require(ordinary(path, folder) == identity)
        if folder:
            observed.update(path.iterdir())
        grants = [(sid, kind, flags & ~16, mask) for sid, kind, flags, mask in read_acl(security, path)[1]
                  if sid in INSTALL_CAPABILITIES]
        require(grants == sorted((sid, 0, INHERIT if folder else 0, READ_EXECUTE)
                                 for sid in INSTALL_CAPABILITIES))
    require(observed == set(identities))


def verified_package(archive, pin):
    # Unpack the very same bytes whose size and SHA-256 we checked, even if
    # the download cache path is replaced during the comparison.
    size, sha = pin
    with archive.open("rb") as stream:
        data = stream.read(size + 1)
    require(len(data) == size and hashlib.sha256(data).hexdigest() == sha)
    return zipfile.ZipFile(io.BytesIO(data))


def install(archive, target, pin):
    require(os.name == "nt")
    validate_scope(archive, target, os.environ, Path(tempfile.gettempdir()).resolve(strict=True))
    import win32security
    with verified_package(archive, pin) as package:
        unpack(package, target, win32security)
