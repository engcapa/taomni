"""Build the exact ignored Rust fixtures before creating any signed QA archive."""
from __future__ import annotations

from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import subprocess
import time

from distribution import digest, regular, require


PREFIX = "plugin::verify::cef_linux_qa::"
TESTS = {"install_signed_candidate", "verify_signed_update", "uninstall_signed_candidate",
         "install_sdk_candidate", "uninstall_sdk_candidate",
         "faults::reject_signed_update", "replacement::activate_replacement", "replacement::rollback_replacement",
         "replacement::activate_sdk_upgrade", "replacement::rollback_sdk_upgrade"}


def select(messages: bytes, manifest: Path) -> Path:
    candidates = []
    for line in messages.splitlines():
        row = json.loads(line)
        if (row["reason"] != "compiler-artifact" or not row.get("executable")
                or row["target"]["name"] != "taomni_lib" or row["profile"]["test"] is not True):
            continue
        require(row["manifest_path"] == str(manifest), "wrong test manifest")
        candidates.append(Path(row["executable"]))
    require(len(candidates) == 1, "expected the unique Linux Core test executable")
    path = candidates[0]
    require(path.is_absolute() and re.fullmatch(r"taomni_lib-[0-9a-f]{16}", path.name)
            and path.parent.name == "deps" and path.parent.parent.name == "debug", "wrong test output")
    return path


@dataclass(frozen=True)
class Installer:
    file: Path
    sha256: str

    def verify(self):
        meta = regular(self.file)
        require(meta.st_uid == os.getuid() != 0 and not meta.st_mode & 0o6022
                and os.access(self.file, os.X_OK) and digest(self.file) == self.sha256,
                "unexpected or changed Linux test runner")

    def execute(self, test: str, *, root: Path, env: dict, stream):
        require(test in TESTS, "unknown test entry")
        self.verify()
        result = subprocess.run(
            [self.file, "--exact", "--ignored", PREFIX + test, "--nocapture", "--test-threads=1"],
            cwd=root, env=env, stdout=stream, stderr=subprocess.STDOUT, timeout=3600,
        )
        self.verify()
        return result


# Only speed up the standard digest and signature libraries. Keep the actual
# installer, its assertions, limits, archive reopening and negative cases in
# the ordinary test profile. The CLI overrides never affect a product build.
PROFILE = ("profile.test.package.minisign-verify.opt-level=3",
           'profile.test.package."sha2@0.11.0".opt-level=3')


def build(root: Path, output: Path) -> tuple[Installer, dict]:
    started = time.monotonic()
    versions = {binary: subprocess.check_output([binary, "--version"], cwd=root, encoding="utf-8",
                                                 timeout=30).strip() for binary in ("cargo", "rustc")}
    manifest = root / "Cargo.toml"
    log = output / "compile.log"
    with log.open("xb") as stream:
        result = subprocess.run(
            ["cargo", "test", "--offline", "--locked", "--lib", "--no-run", "--message-format=json",
             *[arg for value in PROFILE for arg in ("--config", value)]],
            cwd=root, stdout=subprocess.PIPE, stderr=stream,
        )
        if result.returncode:
            for line in result.stdout.splitlines():
                row = json.loads(line)
                if row["reason"] == "compiler-message" and row["message"]["level"] == "error":
                    stream.write(row["message"]["rendered"].encode())
            raise ValueError("Linux test build failed; inspect compile.log")
    path = select(result.stdout, manifest)
    regular(path)
    runner = Installer(path, digest(path))
    runner.verify()
    entries = subprocess.check_output(
        [path, "--list", "--ignored", "--format=terse", PREFIX],
        cwd=root, encoding="utf-8", timeout=60,
    )
    require(set(entries.splitlines()) == {PREFIX + name + ": test" for name in TESTS},
            "missing or extra ignored Linux fixture")
    return runner, {
        "toolchain": versions, "sha256": runner.sha256, "elapsed": time.monotonic() - started,
        "profileOverrides": list(PROFILE), "compileSha256": digest(log), "fixtures": sorted(TESTS),
        "manifestSha256": digest(manifest), "lockSha256": digest(root / "Cargo.lock"),
    }
