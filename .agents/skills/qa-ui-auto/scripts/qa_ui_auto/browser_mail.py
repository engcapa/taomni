"""Release input for the passive Linux Mail/browser compatibility case only."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

CASE = "TC-BROWSER-012"
TAG = "v0.6.7"
PLATFORM = "linux-x86_64"
VERSION = "0.1.61"
ARCHIVE = f"taomni-plugin-mail-{VERSION}-{PLATFORM}.taomni-plugin"
RECEIPT = {
    "schema": "taomni.plugin-package.v1", "id": "taomni-plugin-mail", "slug": "mail",
    "version": VERSION, "platform": PLATFORM, "coreApiVersion": "1", "trust": "plugins.updater.pubkey",
    "archive": ARCHIVE, "signature": ARCHIVE + ".minisig", "releaseTag": TAG,
    "sourceSha": "82e4ea6bcc3a53dda05a6f0dbf62b6973132c7e5",
    "sha256": "6ceb407f1ad8ef329e40ea43b67e33c54fa243ee5c6502fc315b9fc6acb3525e",
    "size": 5766198,
}
SIGNATURE_SHA256 = "e9df1b853cedaacc74a992bc028a0f8ba088a79712ad2820215984f491fa5a36"


def use_release(plan, cases):
    if plan.get("module_profile"):
        return False
    consumers = set()
    for entry in plan["entries"]:
        if "signed-mail" not in entry["capabilities"]:
            continue
        if entry["platform_key"] != "linux" or entry["arch"] != "X64" or entry["mode"] != "native":
            return False
        users = {cid for cid in entry["selected_ids"] if "module_signed_mail_archive" in cases[cid].fixtures}
        if users != {CASE}:
            return False
        consumers.update(users)
    return bool(consumers)


def verify_files(root):
    for name, digest in [(ARCHIVE, RECEIPT["sha256"]), (ARCHIVE + ".minisig", SIGNATURE_SHA256)]:
        path = root / name
        if path.is_symlink() or not path.is_file():
            raise RuntimeError("Missing ordinary release asset")
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
                raise RuntimeError("Unexpected Mail release asset digest")


def fetch(root):
    root.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root.parent) as tmp:
        stage = Path(tmp) / "mail"
        subprocess.run(["gh", "release", "download", TAG, "--repo", "engcapa/taomni",
                        "--pattern", ARCHIVE, "--pattern", ARCHIVE + ".minisig", "--dir", str(stage)], check=True)
        verify_files(stage)
        (stage / "provenance.json").write_text(json.dumps(RECEIPT, indent=2) + "\n", encoding="utf-8")
        stage.rename(root)


def release_input(root, case_id, platform):
    receipt = json.loads((root / "provenance.json").read_text(encoding="utf-8"))
    if "releaseTag" not in receipt:
        return False
    if case_id != CASE or platform != PLATFORM or receipt != RECEIPT:
        raise RuntimeError("Unexpected Mail compatibility input")
    verify_files(root)
    return True


if __name__ == "__main__":
    command, path = sys.argv[1:]
    if command == "fetch":
        fetch(Path(path))
    elif command == "plan":
        from .testcase import discover
        selection = json.loads(Path(path).read_text(encoding="utf-8"))
        enabled = use_release(selection, {c.id: c for c in discover(Path("qa-ui-auto-tests/cases"))})
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"enabled={str(enabled).lower()}", file=output)
    else:
        raise SystemExit("expected plan or fetch")
