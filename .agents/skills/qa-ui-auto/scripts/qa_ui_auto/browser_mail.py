"""Pinned releases for the passive Mail/browser compatibility case only."""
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
# The latest signed catalog (v0.6.13, sequence 542) retains Mail 0.1.61
# from the same v0.6.7 tag. This explicit **local** Intel compatibility
# input is not a matching-source hosted gate and never changes that plan.
LOCAL_MACOS_PLATFORM = "darwin-x86_64"
LOCAL_MACOS_ARCHIVE = f"taomni-plugin-mail-{VERSION}-{LOCAL_MACOS_PLATFORM}.taomni-plugin"
LOCAL_MACOS_RECEIPT = {
    **RECEIPT,
    "platform": LOCAL_MACOS_PLATFORM,
    "archive": LOCAL_MACOS_ARCHIVE,
    "signature": LOCAL_MACOS_ARCHIVE + ".minisig",
    "sha256": "8271d6d73effc26858071a9ef211fdd2e436fc9b1a8f13c2a8e6e7b767774156",
    "size": 5700716,
}
LOCAL_MACOS_SIGNATURE_SHA256 = "6032f800f7e8cc31b4e77fd202b2dcf33f83d9ac05ebf050a167819ff5a48b53"


WINDOWS_ARCHIVE = f"taomni-plugin-mail-{VERSION}-windows-x86_64.taomni-plugin"
WINDOWS_RECEIPT = {
    **RECEIPT, "platform": "windows-x86_64", "archive": WINDOWS_ARCHIVE,
    "signature": WINDOWS_ARCHIVE + ".minisig", "size": 5388574,
    "sha256": "0419e1259e732ed781e71ca6dc7421df04547bfb9e0d048eb51f89e026a07407",
}
WINDOWS_SIGNATURE_SHA256 = "c85876ec87ab5abc60bbf5976cd74d6340b09a5d1ed0d705acebf25df29b05bb"


def release_profile(platform):
    if platform == PLATFORM:
        return RECEIPT, SIGNATURE_SHA256
    if os.getenv("GITHUB_ACTIONS") == "true" or os.getenv("RUNNER_ENVIRONMENT") == "github-hosted":
        return None
    if platform == WINDOWS_RECEIPT["platform"]:
        return WINDOWS_RECEIPT, WINDOWS_SIGNATURE_SHA256
    if platform == LOCAL_MACOS_PLATFORM and os.getenv("QA_LOCAL_MACOS_RELEASE_MAIL") == "1":
        return LOCAL_MACOS_RECEIPT, LOCAL_MACOS_SIGNATURE_SHA256
    return None


def use_release(plan, cases=None):
    """Consult fixtures only if the plan can use the pinned Linux exception."""
    if plan.get("module_profile"):
        return False
    consumers = [e for e in plan["entries"] if "signed-mail" in e["capabilities"]]
    if not consumers or any(
        e["platform_key"] != "linux" or e["arch"] != "X64" or e["mode"] != "native"
        for e in consumers
    ):
        return False
    if cases is None:
        from .testcase import discover
        cases = {c.id: c for c in discover(Path("qa-ui-auto-tests/cases"))}
    for entry in consumers:
        users = {cid for cid in entry["selected_ids"] if "module_signed_mail_archive" in cases[cid].fixtures}
        if users != {CASE}:
            return False
    return True


def verify_files(root, receipt=RECEIPT, signature_sha256=SIGNATURE_SHA256):
    for name, digest in [(receipt["archive"], receipt["sha256"]), (receipt["signature"], signature_sha256)]:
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
    profile = release_profile(platform)
    if case_id != CASE or profile is None or receipt != profile[0]:
        raise RuntimeError("Unexpected Mail compatibility input")
    verify_files(root, *profile)
    return True


if __name__ == "__main__":
    command, path = sys.argv[1:]
    if command == "fetch":
        fetch(Path(path))
    elif command == "plan":
        selection = json.loads(Path(path).read_text(encoding="utf-8"))
        enabled = use_release(selection)
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"enabled={str(enabled).lower()}", file=output)
    else:
        raise SystemExit("expected plan or fetch")
