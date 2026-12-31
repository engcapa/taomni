"""Bind the Linux QA runtime's ELF requirements to this Debian x86-64 system."""

from __future__ import annotations

import argparse
from hashlib import sha256
import os
from pathlib import Path
import re
import stat
import subprocess
import sys

from distribution import LIBRARIES, canonical, digest, index_hash, require
from notices import bom
from runtime_image import IMAGES, LOADER, SYSTEM, check_machine
from signed_package import REVIEWED


SONAME = re.compile(r"[A-Za-z0-9_+-][A-Za-z0-9_.+-]*\.so(?:\.[0-9]+)*")
PACKAGE = re.compile(r"[a-z0-9][a-z0-9+.-]+")
VERSION = re.compile(r"[0-9][a-zA-Z0-9.+:~-]*")
DOC = Path("/usr/share/doc")
QUERY = "/usr/bin/dpkg-query"
READELF = "/usr/bin/readelf"
# The candidate has no reason to select an unbounded portion of a machine.
MAX_LIBRARIES = 512


def system_name(value: str):
    require(SONAME.fullmatch(value) and len(value) <= 255 and value not in LIBRARIES,
            "invalid or bundled receiver library")


def imports(table: str, name: str) -> list[str]:
    """Only the default system directory is modelled here. Reject other policies."""
    system_name(name)
    require(not re.search(r"\((?:RPATH|RUNPATH|AUDIT|DEPAUDIT|AUXILIARY|FILTER)\)|\bNODEFLIB\b", table),
            "unmodelled loader policy")
    entries = []
    names = []
    for line in table.splitlines():
        if "(SONAME)" in line or "(NEEDED)" in line:
            match = re.fullmatch(r"\s*0x[0-9a-f]+\s+\((SONAME|NEEDED)\)\s+"
                                 r"(?:Library soname|Shared library): \[([^\]]+)\]\s*", line)
            require(match, "unrecognized dynamic entry")
            value = match[2]
            system_name(value)
            (names if match[1] == "SONAME" else entries).append(value)
    require(names == [name], "missing, duplicate or mismatched SONAME")
    require(len(entries) == len(set(entries)), "duplicate library dependency")
    return sorted(entries)


def closure(initial: list[str], inspect) -> dict:
    """Visit aliases once per name, preserving shared edges and dependency cycles."""
    pending = set(initial)
    require(pending and len(pending) == len(initial), "missing or duplicate direct requirement")
    files = {}
    targets = set()
    while pending:
        require(len(files) + len(pending) <= MAX_LIBRARIES, "unexpected receiver graph size")
        name = min(pending)
        pending.remove(name)
        system_name(name)
        file = inspect(name)
        require(file["target"] not in targets, "ambiguous library target")
        targets.add(file["target"])
        files[name] = file
        pending.update(set(file["needed"]).difference(files))
    return files


def owners(paths: list[Path], text: str) -> dict:
    result = {}
    for line in text.splitlines():
        package, sep, value = line.rpartition(": ")
        binary, _, arch = package.partition(":")
        path = Path(value)
        require(sep and PACKAGE.fullmatch(binary) and arch == "amd64" and str(path) == value
                and path not in result and path in paths, "unexpected Debian owner")
        result[path] = package
    require(len(result) == len(paths) and result, "missing Debian owner")
    return result


def metadata(expected: set[str], text: str) -> dict:
    packages = {}
    for line in text.splitlines():
        fields = line.split("\t")
        require(len(fields) == 6, "invalid package record")
        name, source, source_version, version, arch, status = fields
        require(name in expected and name not in packages and status == "installed" and arch == "amd64"
                and PACKAGE.fullmatch(source) and VERSION.fullmatch(source_version) and VERSION.fullmatch(version),
                "unexpected package identity or status")
        packages[name] = {
            "source": source, "sourceVersion": source_version, "version": version, "arch": arch,
        }
    require(packages.keys() == expected and packages, "incomplete package data")
    return packages


def checked_file(path: Path, root: Path) -> Path:
    real = path.resolve(strict=True)
    info = real.stat()
    require(real.is_relative_to(root) and stat.S_ISREG(info.st_mode) and info.st_size > 0
            and info.st_uid == 0 and not info.st_mode & 0o022, "unexpected system file")
    return real


def read(tool: str, *args: str) -> str:
    require(tool in (QUERY, READELF), "unexpected tool")
    checked_file(Path(tool), Path("/usr/bin"))
    result = subprocess.run(
        [tool, *args], text=True, encoding="utf-8", capture_output=True, check=True,
        timeout=120, env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"},
    )
    require(not result.stderr and result.stdout, "incomplete system metadata")
    return result.stdout


def inspect_library(name: str) -> dict:
    system_name(name)
    path = checked_file(SYSTEM / name, SYSTEM)
    require(path.parent == SYSTEM and SONAME.fullmatch(path.name), "unexpected system target")
    check_machine(path)
    table = read(READELF, "-W", "-d", str(path))
    return {
        "target": path.name, "sha256": digest(path),
        "bytes": path.stat().st_size, "needed": imports(table, name),
    }


def bind_packages(files: dict) -> dict:
    paths = [SYSTEM / item["target"] for item in files.values()]
    by_file = owners(paths, read(QUERY, "--search", *map(str, sorted(paths))))
    names = set(by_file.values())
    fields = ("binary:Package", "source:Package", "source:Version", "Version", "Architecture", "db:Status-Status")
    fmt = "\\t".join("${" + field + "}" for field in fields) + "\\n"
    packages = metadata(names, read(QUERY, "--show", "--showformat=" + fmt, *sorted(names)))
    for package, info in packages.items():
        path = DOC / package.split(":")[0] / "copyright"
        real = checked_file(path, DOC)
        info["notice"] = {"path": real.relative_to(DOC).as_posix(), "sha256": digest(real)}
    for name, item in files.items():
        target = SYSTEM / item["target"]
        require(checked_file(SYSTEM / name, SYSTEM) == target and digest(target) == item["sha256"],
                "system library changed during inventory")
        item["owner"] = by_file[target]
    return packages


def requirements(document: dict) -> tuple[list[str], list[dict]]:
    """The supplemental graph must start at exactly the direct ABI references."""
    root, *links = document["dependencies"]
    require(document["metadata"]["component"]["bom-ref"] == root["ref"] == bom.ROOT_REF,
            "inventory does not identify the reviewed runtime")
    require(sorted(edge["ref"] for edge in links) == sorted(map(bom.file_ref, IMAGES)),
            "incomplete image coverage")
    direct = [row for row in document["components"] if row["group"] == bom.ABI_GROUP]
    labels = sorted(row["name"] for row in direct)
    refs = {ref for edge in links for ref in edge["dependsOn"] if ref.startswith("abi/")}
    require(len(refs) == len(labels) and refs == {"abi/" + name for name in labels}
            and all(row["bom-ref"] == "abi/" + row["name"] for row in direct),
            "ABI names and edges disagree")
    return labels, links


def audit(cache: Path) -> dict:
    # Reuse the review pin, complete tree check and original ELF tables. Never
    # run a candidate, invoke ldd or infer dynamic loads from DT_NEEDED.
    return inventory(bom.audit(cache.absolute()))


def inventory(document: dict) -> dict:
    required, links = requirements(document)
    require(Path(LOADER).resolve(strict=True) == SYSTEM / Path(LOADER).name
            and Path(LOADER).name in required, "unexpected ELF interpreter")
    files = closure(required, inspect_library)
    packages = bind_packages(files)
    return {
        "format": "taomni-linux-qa-debian-receiver-v1",
        "reviewed": REVIEWED, "directLinksSha256": index_hash(links),
        "cycloneDxSha256": sha256(canonical(document) + b"\n").hexdigest(),
        "system": str(SYSTEM), "interpreter": LOADER,
        "scope": "Static Debian amd64 requirements under the reviewed default library root",
        "actualLoadsVerified": False, "completeSbom": False,
        "tools": {name: digest(Path(name)) for name in (QUERY, READELF)},
        "required": required, "libraries": files, "packages": packages,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    require(os.geteuid() != 0, "unprivileged observation required")
    sys.stdout.buffer.write(canonical(audit(parser.parse_args().cache)) + b"\n")
