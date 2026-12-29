"""Compare a pinned build.json with the Windows CEF controller, entirely offline.

Reads only the build receipt and local QA sources. No package, image, signing,
trust or installer check runs here. These checks remain mandatory in probe.py.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
from pathlib import Path
import re
import stat

from candidate import PIN, PROJECT, ROOT, VERSION, file_digest, relative, require

# candidate.build_candidate records the first set. Retain probe.run's original
# runner map for old readers, including signing scripts used again at reopen.
RUNNER_TYPES = {".py", ".ps1", ".cs"}
SOURCE_TYPES = RUNNER_TYPES | {".cc", ".h", ".txt"}
REQUIRED = {"CMakeLists.txt", "candidate.py", "client.cc", "host.cc", "control.h",
            "sign-qa.ps1", "Authenticode.cs", "probe.py", "engine.py", "package_qa.py",
            "win_process.py"}
# candidate.py imports these two repo helpers outside PROJECT. Historical build
# receipts did not capture them. Their hashes refer to the current runner only.
VERIFIERS = ("qa-ui-auto-tests/native/runbooks/verify_cef_catalog_windows.py",
             "scripts/browser-v2/verify_cef_windows.py")


def regular_file(path: Path):
    require(not path.drive.startswith("\\\\") and path.resolve(strict=True) == path,
            "expected a local unredirected QA file")
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1
            and not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT,
            "expected a regular unlinked QA file")
    return info


def unique_object(pairs: list[tuple]) -> dict:
    result = dict(pairs)
    require(len(pairs) == len(result), "duplicate build receipt field")
    return result


def validate_sources(entries: dict) -> None:
    require(isinstance(entries, dict) and REQUIRED <= entries.keys(), "incomplete QA sources")
    seen = set()
    for name, digest in entries.items():
        require(isinstance(name, str) and "/" not in relative(name, "")
                and Path(name).suffix in SOURCE_TYPES and name.casefold() not in seen,
                "invalid or ambiguous QA source")
        require(isinstance(digest, str) and re.fullmatch("[0-9a-f]{64}", digest),
                "invalid source digest")
        seen.add(name.casefold())


def recorded_build(candidate: Path, expected: str) -> dict:
    path = candidate / "build.json"
    limit = 1024**2
    require(regular_file(path).st_size <= limit, "oversized build receipt")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    require(len(data) <= limit and hashlib.sha256(data).hexdigest() == expected,
            "unexpected build receipt")
    record = json.loads(data, object_pairs_hook=unique_object)
    require(isinstance(record, dict) and record.get("platform") == "windows-x86_64"
            and record.get("cef") == VERSION and record.get("distributionSha256") == PIN.digest,
            "unexpected distribution")
    entries = record.get("sources")
    validate_sources(entries)
    return record


def recorded_sources(candidate: Path, expected: str) -> dict:
    return recorded_build(candidate, expected)["sources"]


def current_digest(path: Path) -> str:
    regular_file(path)
    return file_digest(path)


def source_changes(previous: dict, current: dict) -> dict:
    changes = {"build": [], "controller": []}
    for name in sorted(previous.keys() | current.keys()):
        if previous.get(name) == current.get(name):
            continue
        # The candidate builder, Authenticode implementation, CMake files,
        # C++ sources and tests must all still describe the same build.
        group = "controller" if name.endswith(".py") and name != "candidate.py" else "build"
        change = "added" if name not in previous else "removed" if name not in current else "modified"
        changes[group].append({"name": name, "change": change})
    return changes


@dataclass(frozen=True)
class SourceEvidence:
    candidate: Path
    build_sha256: str
    controller_sha256: str
    runner: dict
    verifiers: dict
    changes: dict

    def pins(self) -> dict:
        return {"buildReceiptSha256": self.build_sha256, "controllerSha256": self.controller_sha256}

    def report(self) -> dict:
        return {**self.pins(), "runner": self.runner, "verifiers": self.verifiers,
                "sourceChanges": self.changes}

    def require_pin(self, expected: str) -> None:
        require(not self.changes["build"], "changed CEF build inputs require a new candidate")
        require(self.controller_sha256 == expected, "unexpected Windows CEF controller digest")

    def recheck(self) -> None:
        compare_sources(self.candidate, self.build_sha256).require_pin(self.controller_sha256)


def controller_digest(expected: str, runner: dict, verifiers: dict) -> str:
    identity = {"buildReceiptSha256": expected, "runner": runner, "verifiers": verifiers}
    encoded = json.dumps(identity, sort_keys=True, separators=(",", ":")).encode("ascii")
    return hashlib.sha256(encoded).hexdigest()


def compare_sources(candidate: Path, expected: str) -> SourceEvidence:
    recorded = recorded_sources(candidate, expected)
    current = {path.name: current_digest(path) for path in PROJECT.iterdir()
               if path.suffix in SOURCE_TYPES}
    validate_sources(current)
    changes = source_changes(recorded, current)
    runner = {name: digest for name, digest in current.items() if Path(name).suffix in RUNNER_TYPES}
    verifiers = {name: current_digest(ROOT / name) for name in VERIFIERS}
    return SourceEvidence(candidate, expected, controller_digest(expected, runner, verifiers),
                          runner, verifiers, changes)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("receipt_sha256")
    args = parser.parse_args()
    evidence = compare_sources(args.candidate.absolute(), args.receipt_sha256)
    print(json.dumps(evidence.report(), sort_keys=True, indent=2))
    if evidence.changes["build"]:
        parser.error("changed CEF build inputs require a new candidate")
