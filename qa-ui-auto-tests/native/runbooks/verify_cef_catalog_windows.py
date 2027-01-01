"""Windows TASK-02A observation. Never run, register or install a CEF binary."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts/browser-v2"))
from verify_cef_windows import PINS, check_distribution, inspect, relative, require

# These standalone SDK checks also run under python -I, outside the QA runner.
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)

SIGNER = "3906F72B1D5FA45A6334A8590495FAEB93347E5B"
CATALOG = "catalog.cat"


def file_digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check_amd64_dll(path: Path, size: int) -> None:
    """Check PE machine, DLL flag and PE32+ magic without loading the image."""
    with path.open("rb") as stream:
        header = stream.read(64)
        require(len(header) == 64 and header[:2] == b"MZ", "invalid PE DOS header")
        offset = struct.unpack_from("<I", header, 60)[0]
        require(64 <= offset <= size - 26, "invalid PE offset")
        stream.seek(offset)
        coff = stream.read(26)
        require(len(coff) == 26 and coff[:4] == b"PE\0\0", "invalid PE header")
        machine = struct.unpack_from("<H", coff, 4)[0]
        length, flags, magic = struct.unpack_from("<HHH", coff, 20)
        require(2 <= length <= size - offset - 24, "invalid PE optional header")
        require(flags & 0x2002 == 0x2002, "expected executable DLL image")
        require(machine == 0x8664 and magic == 0x20B, "expected Windows x86_64 DLL")


def check_tree(root: Path, inventory: dict) -> list[str]:
    """Check exact paths and bytes in our exclusive temporary directory."""
    remaining = dict(inventory)
    directories = {parent.as_posix() for name in inventory for parent in Path(name).parents}
    dlls = []
    work = [root]
    while work:
        current = work.pop()
        info = current.lstat()
        attributes = getattr(info, "st_file_attributes", 0)
        require(not attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT
                and not stat.S_ISLNK(info.st_mode), "linked staging entry")
        name = current.relative_to(root).as_posix()
        if stat.S_ISDIR(info.st_mode):
            require(name in directories, "unlisted staging directory")
            work.extend(current.iterdir())
            continue
        require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "linked or special file")
        expected = remaining.pop(name, None)
        require(expected is not None, "unlisted staging file")
        require(info.st_size == expected["bytes"] and file_digest(current) == expected["sha256"],
                "staging digest mismatch")
        if current.suffix.lower() == ".dll":
            check_amd64_dll(current, info.st_size)
            dlls.append(name)
    require(not remaining, "missing staged file")
    return sorted(dlls)


def publish_verified(stage: Path, target: Path, inventory: dict) -> list[str]:
    """Rename only to a fresh sibling inside this run's disposable QA tree."""
    require(target.parent == stage.parent and not os.path.lexists(target), "target exists or is not a sibling")
    dlls = check_tree(stage, inventory)
    stage.rename(target)
    require(check_tree(target, inventory) == dlls, "published DLL inventory changed")
    return dlls


def materialize(cache: Path, stage: Path, inventory: dict) -> None:
    """Only copy previously inventoried regular files to a private empty tree."""
    pin = PINS["signed"]
    remaining = dict(inventory)
    required = sum(item["bytes"] for item in remaining.values())
    require(shutil.disk_usage(stage).free >= required, "insufficient staging disk space")
    with (cache / pin.filename).open("rb") as stream:
        require(hashlib.file_digest(stream, "sha256").hexdigest() == pin.digest,
                "archive changed since inspection")
        stream.seek(0)
        with tarfile.open(fileobj=stream, mode="r|*") as archive:
            for member in archive:
                name = relative(member.name, pin.root)
                if member.isdir():
                    continue
                expected = remaining.pop(name, None)
                require(member.isfile() and not member.issparse() and expected is not None
                        and member.size == expected["bytes"], "unexpected signed member")
                target = stage / name
                target.parent.mkdir(parents=True, exist_ok=True)
                require(target.resolve() == target and target.is_relative_to(stage),
                        "unexpected staging destination")
                with archive.extractfile(member) as source, target.open("xb") as output:
                    shutil.copyfileobj(source, output)
                require(file_digest(target) == expected["sha256"], "staging digest mismatch")
    require(not remaining, "incomplete staging tree")


def verify_signatures(tool: Path, catalog: Path) -> None:
    shell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    script = """
    $ErrorActionPreference = 'Stop'
    $tool = Get-AuthenticodeSignature -LiteralPath $env:CEF_QA_TOOL
    $catalog = Get-AuthenticodeSignature -LiteralPath $env:CEF_QA_CATALOG
    if ($tool.Status -ne 'Valid' -or $tool.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,') {exit 2}
    if ($catalog.Status -ne 'Valid' -or $catalog.SignerCertificate.Thumbprint -ne $env:CEF_QA_SIGNER) {exit 3}
    """
    subprocess.run([str(shell), "-NoProfile", "-NonInteractive", "-Command", script],
                   env={**os.environ, "PSModulePath": str(shell.parent / "Modules"),
                        "CEF_QA_TOOL": str(tool), "CEF_QA_CATALOG": str(catalog),
                        "CEF_QA_SIGNER": SIGNER}, check=True, timeout=90, creationflags=NO_WINDOW)


def check_member(tool: Path, catalog: Path, path: Path) -> int:
    result = subprocess.run(
        [str(tool), "verify", "/pa", "/c", str(catalog), str(path)],
        cwd=tool.parent, capture_output=True, timeout=60, creationflags=NO_WINDOW,
    )
    return result.returncode


def verify(cache: Path) -> dict:
    require(sys.platform == "win32", "Windows SDK required")
    sdk = Path(os.environ["ProgramFiles(x86)"]) / "Windows Kits/10/bin"
    tools = sorted(sdk.glob("10.*/x64/signtool.exe"), key=lambda p: tuple(map(int, p.parts[-3].split("."))))
    require(bool(tools), "Windows SDK x64 SignTool required")
    tool = tools[-1].resolve()
    pin = PINS["signed"]
    inventory, metadata = inspect(cache, pin)
    identity = check_distribution("signed", inventory, metadata)
    with tempfile.TemporaryDirectory(prefix="cef-catalog-") as directory:
        parent = Path(directory).resolve()
        stage = parent / "partial"
        stage.mkdir()
        materialize(cache, stage, inventory)
        catalog = stage / CATALOG
        verify_signatures(tool, catalog)
        results = {}
        for name in sorted(inventory):
            if name == CATALOG:
                continue
            code = check_member(tool, catalog, stage / name)
            results[name] = {**inventory[name], "exitCode": code}
        # A modified resource must fail while the original still passes.
        original = stage / "Release/resources.pak"
        control = parent / "negative-control.pak"
        shutil.copyfile(original, control)
        with control.open("ab") as stream:
            stream.write(b"QA changed resource")
        negative = check_member(tool, catalog, control)
        positive = check_member(tool, catalog, original)
        passed = (negative == 1 and positive == 0 and bool(results)
                  and all(item["exitCode"] == 0 for item in results.values()))
        dlls = publish_verified(stage, parent / "verified", inventory) if passed else []
        require(not passed or "Release/libcef.dll" in dlls, "missing checked CEF DLL")
    return {
        "scope": "Windows signed CEF input catalog membership only",
        "archiveSha256": pin.digest, "catalogSha256": inventory[CATALOG]["sha256"],
        "catalogSigner": SIGNER, "sdk": tool.parts[-3], "signToolSha256": file_digest(tool),
        "executables": identity["executables"], "members": results,
        "changedResourceExit": negative, "originalResourceExit": positive,
        "verifiedX64Dlls": dlls, "reopenedVendorFiles": len(inventory) if passed else 0,
        "passed": passed,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    observation = verify(parser.parse_args().cache)
    print(json.dumps(observation, indent=2, sort_keys=True))
    sys.exit(0 if observation["passed"] else 1)
