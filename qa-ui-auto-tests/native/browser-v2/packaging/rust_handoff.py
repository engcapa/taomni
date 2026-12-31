"""Compile the exact Linux-only, unsigned packaging test and seal its two ZIP outputs."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

from deflate_layout import HERE, inspect
from distribution import canonical, digest, regular, require, verify_tree
from installer_binary import Installer
from installer_inputs import files, fingerprint
from signed_package import NEXT, PREFIX, ROOT, VERSION, Package, Signer, manifest

TOOL = ROOT / "scripts/plugin-package"
TEST = "cef_linux_qa::write_reviewed_archives"


def inputs():
    paths = [TOOL / "Cargo.toml", TOOL / "Cargo.lock", *files(TOOL / "src"), *HERE.glob("*.py")]
    return {p.relative_to(ROOT).as_posix(): fingerprint(p) for p in sorted(paths)}


def executable(messages):
    matches = []
    for line in messages.splitlines():
        row = json.loads(line)
        if (row.get("reason") != "compiler-artifact" or not row.get("executable")
                or row["target"]["name"] != "taomni_plugin_package" or row["profile"]["test"] is not True):
            continue
        require(row["manifest_path"] == str(TOOL / "Cargo.toml") and row["target"]["kind"] == ["lib"],
                "wrong packaging test")
        matches.append(Path(row["executable"]))
    require(len(matches) == 1, "expected one packaging test")
    path = matches[0]
    require(path.is_absolute() and re.fullmatch(r"taomni_plugin_package-[0-9a-f]{16}", path.name)
            and path.parent.name == "deps" and path.parent.parent.name == "release", "wrong packaging output")
    return path


def build(output, target):
    require(target.is_absolute() and target.resolve() == target, "indirect Cargo target")
    log = output / "writer-build.log"
    command = ["cargo", "test", "--release", "--locked", "--offline", "--lib", "--no-run",
               "--target-dir", target, "--message-format=json"]
    with log.open("xb") as stream:
        build = subprocess.run(command, cwd=TOOL, stdout=subprocess.PIPE, stderr=stream, timeout=1800)
    require(build.returncode == 0, "packager test did not compile")
    path = executable(build.stdout)
    require(path.parent.parent.parent == target, "wrong Cargo target")
    regular(path)
    tool = Installer(path, digest(path))
    tool.verify()
    entry = subprocess.check_output([tool.file, "--list", "--ignored", "--format=terse", "--exact", TEST],
                                    env={}, cwd=TOOL, timeout=20)
    require(entry.splitlines() == [f"{TEST}: test".encode()], "missing offline packaging entry")
    return tool, {"sha256": tool.sha256, "logSha256": digest(log)}


def check_log(log: bytes, base, update):
    text = log.decode("utf-8")
    require(text.count("running 1 test") == text.count("test result:") == 1 and
            text.count(TEST) == 1 and f"test {TEST} ... " in text and
            "test result: ok. 1 passed; 0 failed; 0 ignored;" in text and
            re.findall(r"TAOMNI_CEF_QA_DEFLATED (\S+) (\S+)", text) == [("test", base), ("next", update)]
            and text.count("TAOMNI_CEF_QA_") == 2, "unconfirmed Rust archive")


def write(root, candidate, tool, output, record):
    payload = root / "payload"
    payload.mkdir(mode=0o700)
    shutil.copytree(candidate.runtime, payload / "runtime", symlinks=True)
    verify_tree(payload / "runtime", candidate.files)
    (payload / "qa-inventory.json").write_bytes(canonical(candidate.record))
    (payload / "module.json").write_bytes(canonical(manifest(VERSION)))
    (root / "update.json").write_bytes(canonical(manifest(NEXT)))
    tool.verify()
    log = output / "writer.log"
    with log.open("xb") as stream:
        subprocess.run([tool.file, "--exact", "--ignored", TEST, "--nocapture", "--test-threads=1"],
                       env={"TAOMNI_CEF_QA_RUN": root.name.removeprefix(PREFIX)}, cwd=TOOL,
                       stdout=stream, stderr=subprocess.STDOUT, timeout=1800, check=True)
    tool.verify()
    base = inspect(root / "test.taomni-plugin", candidate, VERSION)
    update = inspect(root / "next.taomni-plugin", candidate, NEXT)
    check_log(log.read_bytes(), base["sha256"], update["sha256"])
    record["writerLogSha256"] = digest(log)
    require(shutil.rmtree.avoids_symlink_attacks and payload.resolve() == payload, "redirected payload")
    shutil.rmtree(payload)
    # No release signer or private key ever crosses this boundary.
    signer = Signer()
    for stem, info in (("test", base), ("next", update)):
        archive = root / f"{stem}.taomni-plugin"
        envelope = signer.envelope(archive, info["version"], info["sha256"])
        require(digest(archive) == info["sha256"], "archive changed while signing")
        with (root / f"{stem}.minisig").open("xb") as stream:
            stream.write(envelope)
        info["envelopeSha256"] = hashlib.sha256(envelope).hexdigest()
    record.update(base=base, update=update, qaPublicKeySha256=hashlib.sha256(signer.public.encode()).hexdigest())
    return Package(root, candidate, signer.public, base, update)
