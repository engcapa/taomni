"""Windows TASK-02A observation. Never run, register or install a CEF binary."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts/browser-v2"))
from verify_cef_windows import PINS, check_distribution, inspect, relative, require

SIGNER = "3906F72B1D5FA45A6334A8590495FAEB93347E5B"
CATALOG = "catalog.cat"


def file_digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def materialize(cache: Path, stage: Path, inventory: dict) -> None:
    """Only copy previously inventoried regular files to a private empty tree."""
    pin = PINS["signed"]
    remaining = dict(inventory)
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
                        "CEF_QA_SIGNER": SIGNER}, check=True, timeout=90)


def check_member(tool: Path, catalog: Path, path: Path) -> int:
    result = subprocess.run(
        [str(tool), "verify", "/pa", "/c", str(catalog), str(path)],
        cwd=tool.parent, capture_output=True, timeout=60,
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
        stage = Path(directory).resolve()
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
        control = stage / "negative-control.pak"
        shutil.copyfile(original, control)
        with control.open("ab") as stream:
            stream.write(b"QA changed resource")
        negative = check_member(tool, catalog, control)
        positive = check_member(tool, catalog, original)
        require(all(file_digest(stage / name) == expected["sha256"]
                    for name, expected in inventory.items()), "staged bytes changed during observation")
    return {
        "scope": "Windows signed CEF input catalog membership only",
        "archiveSha256": pin.digest, "catalogSha256": inventory[CATALOG]["sha256"],
        "catalogSigner": SIGNER, "sdk": tool.parts[-3], "signToolSha256": file_digest(tool),
        "executables": identity["executables"], "members": results,
        "changedResourceExit": negative, "originalResourceExit": positive,
        "passed": negative == 1 and positive == 0 and bool(results)
                  and all(item["exitCode"] == 0 for item in results.values()),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    observation = verify(parser.parse_args().cache)
    print(json.dumps(observation, indent=2, sort_keys=True))
    sys.exit(0 if observation["passed"] else 1)
