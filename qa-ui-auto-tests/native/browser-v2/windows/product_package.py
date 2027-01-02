"""Prepare unsigned Windows images inside two signed, private QA envelopes.

The public key and SHA-256 pin are build inputs for exactly one isolated
desktop. This tool cannot sign with or modify an installed release identity.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import zipfile

from candidate import ROOT, check_tree, file_digest, require
from package_qa import FIXTURE, MODULE, PLATFORM, PROFILE, QaSigner, _qa_envelope, canonical, disposable_root
from product_stage import NAMES, STAGE, unsigned

PLUGIN = ROOT / "src-tauri/plugins/tao-browser"
HOST = MODULE + ".exe"
ARTIFACTS = STAGE.parent
SOURCE_PLATFORMS = ["linux-aarch64", "windows-aarch64", "linux-x86_64", "windows-x86_64",
                    "darwin-aarch64", "darwin-x86_64"]
VERSIONS = {"workbench": "0.3.0", "upgrade": "0.3.1-qa.1"}


def payload(host: Path) -> tuple[dict[str, Path], dict]:
    index = STAGE / "cef-index.json"
    require(STAGE.resolve() == STAGE and index.resolve() == index, "indirect runtime")
    data = json.loads(index.read_bytes())
    files = data["files"]
    require(data["cef"] == "158.0.7" and len(files) == 236
            and hashlib.sha256("\n".join(sorted(files)).encode()).hexdigest() == NAMES,
            "unexpected inventory")
    check_tree(STAGE / "runtime", files)
    require(host.name == HOST and host.resolve() == host
            and host.is_relative_to(ARTIFACTS) and file_digest(index).encode() in host.read_bytes(),
            "expected the installed x64 host built for this exact inventory")
    unsigned(host)
    unsigned(STAGE / "runtime/taomni_browser.dll")
    paths = {HOST: host, "frontend/index.js": PLUGIN / "dist/frontend/index.js",
             "cef-index.json": index, **{"runtime/" + k: STAGE / "runtime" / k for k in files}}
    require(all(v.is_file() and v.resolve() == v and v.stat().st_nlink == 1 for v in paths.values()),
            "nonordinary workbench content")
    return paths, data


def workbench_manifest(name: str) -> dict:
    manifest = json.loads((PLUGIN / "module.json").read_bytes())
    require(manifest["id"] == MODULE and manifest["version"] == VERSIONS["workbench"]
            and manifest["status"] == "stable" and manifest["platforms"] == SOURCE_PLATFORMS
            and manifest["coreApiVersion"] == "1" and manifest["minCoreVersion"] == "0.6.16"
            and manifest["entry"]["host"] == MODULE
            and manifest["permissions"] == ["fs.dataDir", "network.egress"], "unexpected module source")
    manifest.update(name="Tao Browser (isolated QA)", platforms=[PLATFORM], version=VERSIONS[name])
    manifest["entry"]["host"] = HOST
    return manifest


def assemble(output: Path, name: str, signer: QaSigner, paths: dict[str, Path]) -> dict:
    metadata = canonical(workbench_manifest(name))
    checksums = {key: file_digest(path) for key, path in paths.items()}
    checksums["module.json"] = hashlib.sha256(metadata).hexdigest()
    listing = "".join(f"{checksums[k]}  {k}\n" for k in sorted(checksums)).encode()
    archive = output / (name + ".taomni-plugin")
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=1) as z:
        z.writestr("module.json", metadata)
        z.writestr("SHA256SUMS", listing)
        for key in sorted(paths):
            z.write(paths[key], key)
    with zipfile.ZipFile(archive) as z:
        require(len(z.infolist()) == 241 and z.read("SHA256SUMS") == listing, "invalid archive")
        for key, sha in checksums.items():
            with z.open(key) as f:
                require(hashlib.file_digest(f, "sha256").hexdigest() == sha, "payload changed")
    digest = file_digest(archive)
    public, signature = _qa_envelope(archive, digest, signer, VERSIONS[name])
    with (output / (name + ".minisig")).open("xb") as f:
        f.write(signature)
    return {"sha256": digest, "public": public, "bytes": archive.stat().st_size}


def build(host: Path) -> Path:
    output = ARTIFACTS / ("bv2-package-" + secrets.token_hex(8))
    output.mkdir()
    # Cargo normally hard-links the target to deps. Sign a private byte
    # snapshot and never make the mutable build output an installed image.
    require(host.name == HOST and host.is_relative_to(ARTIFACTS) and host.is_file(),
            "expected a local QA host build")
    shutil.copyfile(host, output / HOST)
    paths, index = payload(output / HOST)
    signer = QaSigner()
    record = {k: assemble(output, k, signer, paths) for k in VERSIONS}
    require(record["workbench"]["public"] == record["upgrade"]["public"], "different signers")
    record.update({k: index[k] for k in ("site", "proxy", "tls", "reject")})
    record.update(inventory=file_digest(paths["cef-index.json"]))
    (output / "receipt.json").write_bytes(canonical(record))
    return output


def receipt(output: Path) -> dict:
    require(output.parent == ARTIFACTS and output.resolve() == output
            and re.fullmatch(r"bv2-package-[a-f0-9]{16}", output.name), "invalid output")
    record = json.loads((output / "receipt.json").read_bytes())
    for key in VERSIONS:
        archive = output / (key + ".taomni-plugin")
        require(archive.resolve() == archive and file_digest(archive) == record[key]["sha256"],
                "different candidate archive")
    return record


def snapshot(output: Path, active: Path, record: dict):
    """Keep only the Core-produced pointer and version proofs, never profile data."""
    destination = output / "installed"
    require(not os.path.lexists(destination), "use a fresh package for each verification")
    versions = active.parent / "versions"
    require(active.resolve() == active and active.stat().st_nlink == 1
            and versions.resolve() == versions
            and {p.name for p in versions.iterdir()} == set(VERSIONS.values()),
            "unexpected installed version tree")
    for path in versions.rglob("*"):
        require(path.resolve() == path and (path.is_dir() or
                (path.is_file() and path.stat().st_nlink == 1)), "indirect installed entry")
    target = output / "pending"
    target.mkdir()
    module = target / PROFILE / "plugins/tao-browser"
    module.mkdir(parents=True)
    shutil.copyfile(active, module / active.name)
    shutil.copytree(versions, module / "versions")
    for key, version in VERSIONS.items():
        retained = module / "versions" / version / ".taomni-trust/package.taomni-plugin"
        require(file_digest(retained) == record[key]["sha256"], "changed installation proof")
    target.rename(destination)


def install(output: Path, root: Path):
    record = receipt(output)
    env = dict(os.environ, TAOMNI_CEF_QA_RUN=root.name.removeprefix("TaomniCefQA-"),
               TAOMNI_CEF_QA_PUBLIC=record["workbench"]["public"])
    for key in VERSIONS:
        env["TAOMNI_CEF_QA_" + key.upper()] = record[key]["sha256"]
        for suffix in [".taomni-plugin", ".minisig"]:
            source = output / (key + suffix)
            require(source.resolve() == source, "indirect source")
            shutil.copyfile(source, root / source.name)
    test = FIXTURE + "workbench::install_upgrade_and_rollback"
    subprocess.run(["cargo", "test", "--locked", "--offline", "--lib", "--",
                    "--ignored", "--exact", test, "--nocapture", "--test-threads=1"],
                   env=env, cwd=ROOT / "src-tauri", timeout=1800, check=True)
    active = root / PROFILE / "plugins/tao-browser/active.json"
    pointer = json.loads(active.read_bytes())
    require(pointer["activeVersion"] == VERSIONS["workbench"]
            and pointer["previousVersion"] == VERSIONS["upgrade"], "unexpected rollback")
    snapshot(output, active, record)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--host", type=Path)
    mode.add_argument("--verify", type=Path)
    args = parser.parse_args()
    if args.host:
        print(build(args.host.resolve()).name)
    else:
        with disposable_root() as run:
            install(args.verify.resolve(), run)
        require(not run.exists(), "installation cleanup failed")
        print("workbench upgrade, rollback and cleanup passed")
