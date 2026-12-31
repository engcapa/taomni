"""Review two independent SDK host builds and their unsigned ZIP before pinning."""
from __future__ import annotations

import json
import os
from pathlib import Path
import sys
import tempfile

import sdk_bundle
from distribution import digest, index_hash, regular, require
from runtime_image import CLIENT, HOST, check_root
from signed_package import CPU_VIEW, WINDOWLESS, reviewed_candidate, unsigned_archive


def review(cache: Path, first: Path, second: Path) -> dict:
    require(not first.samefile(second) and not (first / HOST).samefile(second / HOST),
            "supply separate builds")
    original = reviewed_candidate(cache)
    record = sdk_bundle.variant(original, first)
    other = sdk_bundle.variant(original, second)
    require(record == other, "SDK builds differ")
    files = record["files"]
    version = sdk_bundle.version(record)
    changed = {HOST, CLIENT} if version in (WINDOWLESS, CPU_VIEW) else {HOST}
    require(set(original.files) == set(files) and len(files) == 234
            and {name for name in files if files[name] != original.files[name]} == changed,
            "unexpected change to an engine dependency")
    total = sum(item["bytes"] for item in files.values())
    with tempfile.TemporaryDirectory(dir=cache, prefix=".sdk-review-") as folder:
        root = Path(folder)
        check_root(root, executable=True, needed=total * 2 + 1024**3)
        with sdk_bundle.staged(original, first, record, root) as candidate:
            archive = unsigned_archive(candidate, root, version)
            return {"inventory": index_hash(record), "archive": digest(archive),
                    "archiveBytes": regular(archive).st_size, "runtimeBytes": total,
                    "version": version, "client": files[CLIENT], "sdkHost": files[HOST], "originalInventory": index_hash(original.record)}


if __name__ == "__main__":
    os.umask(0o077)
    print(json.dumps(review(*map(Path, sys.argv[1:])), sort_keys=True))
