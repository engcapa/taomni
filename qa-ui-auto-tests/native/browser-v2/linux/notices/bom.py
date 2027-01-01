"""Emit a reproducible CycloneDX 1.6 file and ELF inventory for Linux QA only."""
from __future__ import annotations

import argparse
from pathlib import Path
import sys

from build_candidate import CXX_ID as CXX
from distribution import (
    API, API_HASH, CHROMIUM, COMMIT, INDEX_SHA256, LIBRARIES, PIN, VERSION,
    canonical, index_hash, layout, pinned_sdk, require,
)
from notices.inventory import verify_notices
from runtime_image import CLIENT, EXECUTABLES, HOST, IMAGES
from signed_package import PLATFORM, REVIEWED, reviewed_candidate


ROOT_REF = "qa-runtime-" + REVIEWED
FILE_GROUP = "taomni-cef-qa-runtime"
ABI_GROUP = "linux-system-soname"
ENTRY_SOURCES = {HOST: "host.cc", CLIENT: "client.cc"}


def properties(values: dict) -> list[dict]:
    return [{"name": "taomni:qa:" + name, "value": str(value)}
            for name, value in sorted(values.items())]


def hashes(sha256: str) -> list[dict]:
    return [{"alg": "SHA-256", "content": sha256}]


def file_ref(name: str) -> str:
    # Do not merge files by hash. Even identical locales occupy different paths.
    return "runtime/" + name


def component(name: str, entry: dict, sdk_paths: dict, images: dict) -> dict:
    data = {"bytes": entry["bytes"]}
    if name in EXECUTABLES:
        data["source"] = ENTRY_SOURCES[name]
    else:
        data["sdkPath"] = sdk_paths[name]
    if name in images:
        image = images[name]
        data["maximumGlibcRequirement"] = image["glibc"]
        for pos, path in enumerate(image["runpath"]):
            data[f"runpath:{pos}"] = path
    kind = "file"
    if name in EXECUTABLES:
        kind = "application"
    elif name in LIBRARIES:
        kind = "library"
    result = {
        "bom-ref": file_ref(name),
        "name": name,
        "type": kind,
        "group": FILE_GROUP,
        "hashes": hashes(entry["sha256"]),
        "properties": properties(data),
    }
    if name == "libcef.so":
        result["version"] = VERSION
    return result


def elf_dependencies(images: dict) -> tuple[list[dict], list[dict]]:
    """Keep unbundled ABI names separate from files actually shipped."""
    require(set(images) == set(IMAGES), "missing or extra ELF image")
    edges = []
    external = set()
    for name, image in sorted(images.items()):
        deps = []
        for needed in sorted(image["needed"]):
            if needed in LIBRARIES:
                deps.append(file_ref(needed))
            else:
                external.add(needed)
                deps.append("abi/" + needed)
        require(len(set(deps)) == len(deps), "duplicate ELF dependency")
        edges.append({"ref": file_ref(name), "dependsOn": deps})
    requirements = [{
        "bom-ref": "abi/" + name, "name": name, "type": "library", "group": ABI_GROUP,
        "description": "External DT_NEEDED name. The QA runtime does not ship this file.",
    } for name in sorted(external)]
    return requirements, edges


def tools(compiler: dict) -> dict:
    entries = []
    for path, sha256 in sorted(compiler["tools"].items()):
        tool = {"type": "application", "name": path, "hashes": hashes(sha256)}
        if path == CXX:
            tool["version"] = compiler["version"]
        entries.append(tool)
    return {"components": entries}


def build_document(record: dict, sdk: dict, sdk_paths: dict, credits_digest: str) -> dict:
    files = record["files"]
    require(set(files) == set(sdk_paths) | set(EXECUTABLES)
            and set(sdk_paths).isdisjoint(EXECUTABLES), "incorrect runtime partition")
    require(all(files[target] == sdk.get(source) for target, source in sdk_paths.items()),
            "unmatched SDK input")
    external, edges = elf_dependencies(record["images"])
    bundled = [component(name, files[name], sdk_paths, record["images"]) for name in sorted(files)]
    details = {
        "platform": PLATFORM, "candidateSha256": REVIEWED, "sdkInventorySha256": INDEX_SHA256,
        "sdkArchive": PIN.name + ".tar.bz2", "sdkArchiveSha256": PIN.sha256,
        "cefCommit": COMMIT, "chromiumCommit": CHROMIUM, "cefApi": API, "cefApiHash": API_HASH,
        "orderedCreditsSha256": credits_digest,
        "redistributionReview": "pending", "codecReview": "pending",
    }
    details.update({"sourceSha256:" + path: sha for path, sha in record["sources"].items()})
    return {
        "$schema": "http://cyclonedx.org/schema/bom-1.6.schema.json",
        "bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
        "metadata": {
            "component": {
                "bom-ref": ROOT_REF, "type": "application", "name": FILE_GROUP,
                "description": "Unreleased Linux CEF QA runtime. File inventory and ELF imports only.",
                "properties": properties(details),
            },
            "tools": tools(record["compiler"]),
        },
        "components": [*bundled, *external],
        "dependencies": [
            {"ref": ROOT_REF, "dependsOn": [entry["bom-ref"] for entry in bundled]},
            *edges,
        ],
        # Third-party source versions, optional runtime loads and host dependency
        # closure cannot be inferred from Chromium credits or the ELF tables.
        "compositions": [{"aggregate": "incomplete", "assemblies": [ROOT_REF]}],
    }


def audit(cache: Path) -> dict:
    cache = cache.absolute()
    sdk = pinned_sdk(cache)
    candidate = reviewed_candidate(cache)
    credits = verify_notices(cache / "sdk", sdk, candidate.runtime, candidate.files)
    require(index_hash(candidate.record) == REVIEWED, "different candidate during inventory")
    return build_document(candidate.record, sdk, layout(sdk), credits["entriesSha256"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    args = parser.parse_args()
    sys.stdout.buffer.write(canonical(audit(args.cache)) + b"\n")


if __name__ == "__main__":
    main()
