"""Portable Browser archive controls for the isolated QA backup history."""
from __future__ import annotations
import hashlib
import json
import zipfile
from pathlib import Path


MEMBER = "browser/portable-v1.json"
OTHER = "configs/tunnels.json"


def _profile() -> dict:
    identity = {"id": "archived-fixture-id", "name": "QA Restored Identity",
                "enabled": True, "bookmarks": [{"title": "Portable bookmark", "url": "https://book.example/"}],
                "preferences": {"link": "internal", "search": "https://search.example/?q={query}",
                                "network": {"mode": "direct"}, "htmlScripts": False, "htmlNetwork": "block",
                                "htmlRoute": {"mode": "application"}, "showCompleted": True}}
    return {"version": 1, "defaultId": identity["id"], "lastId": identity["id"],
            "identities": [identity], "rules": [], "unavailableTargets": [],
            "startup": "newTab", "historyIncluded": False}


def _manifest(entries: dict[str, bytes]) -> dict:
    manifest = {"formatVersion": 1, "appName": "Taomni", "appVersion": "1", "createdAt": 1,
                "backupScope": "custom", "encrypted": False,
                "files": [{"path": member, "sizeBytes": len(payload), "sha256": hashlib.sha256(payload).hexdigest()}
                          for member, payload in entries.items()]}
    return manifest


def _write(root: Path, name: str, entries: dict[str, bytes], *, bad_digest=False) -> Path:
    directory = root / "backups"
    directory.mkdir(exist_ok=True)
    path = directory / name
    manifest = _manifest(entries)
    if bad_digest:
        browser = next(row for row in manifest["files"] if row["path"] == MEMBER)
        browser["sha256"] = "0" * 64
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as output:
        output.writestr("manifest.json", json.dumps(manifest))
        for member, payload in entries.items():
            output.writestr(member, payload)
    return path


def seed(root: Path) -> Path:
    return _write(root, "portable-browser.taobak", {MEMBER: json.dumps(_profile()).encode()})


def mixed_preview() -> dict:
    return _manifest({MEMBER: json.dumps(_profile()).encode(), OTHER: b"[\n]\n"})


def seed_mixed(root: Path) -> dict:
    # Both byte sequences encode the same safe empty tunnel list. Their
    # digests distinguish an actual restore from a skipped or no-op write.
    before, restored = b"[ ]\r\n", b"[\n]\n"
    tunnel = root / "tunnels.json"
    with tunnel.open("xb") as output:
        output.write(before)
    values = {
        "restore_intent_path": str(root / "restore_intent.json"),
        "pending_restore_path": str(root / ".pending_restore"),
        "restore_journal_path": str(root / "restore_journal.json"),
        "browser_inbox": str(root / ".browser-restore-v1.json"),
        "browser_plan": str(root / ".browser-restore-plan-v1.json"),
        "restored_config": str(tunnel),
        "safety_config": str(root / "backups" / "pre_restore_safety_copy" / tunnel.name),
        "earlier_sha": hashlib.sha256(before).hexdigest(),
        "restored_sha": hashlib.sha256(restored).hexdigest(),
    }
    for kind in ("mixed", "history", "damaged"):
        data = _profile()
        if kind == "history":
            data["historyIncluded"] = True
            data["identities"][0]["history"] = []
        archive = _write(root, f"browser-{kind}.taobak",
                         {MEMBER: json.dumps(data).encode(), OTHER: restored}, bad_digest=kind == "damaged")
        values[kind + "_path"] = str(archive)
        values[kind + "_sha"] = hashlib.sha256(archive.read_bytes()).hexdigest()
    return values
