"""Seed one typed, history-free restore archive in the isolated QA history."""
from __future__ import annotations
import hashlib
import json
import zipfile
from pathlib import Path


def seed(root: Path) -> Path:
    directory = root / "backups"
    directory.mkdir(exist_ok=True)
    path = directory / "portable-browser.taobak"
    member = "browser/portable-v1.json"
    identity = {"id": "archived-fixture-id", "name": "QA Restored Identity",
                "enabled": True, "bookmarks": [{"title": "Portable bookmark", "url": "https://book.example/"}],
                "preferences": {"link": "internal", "search": "https://search.example/?q={query}",
                                "network": {"mode": "direct"}, "htmlScripts": False, "htmlNetwork": "block",
                                "htmlRoute": {"mode": "application"}, "showCompleted": True}}
    payload = json.dumps({"version": 1, "defaultId": identity["id"], "lastId": identity["id"],
                          "identities": [identity], "rules": [], "unavailableTargets": [],
                          "startup": "newTab", "historyIncluded": False}).encode()
    manifest = {"formatVersion": 1, "appName": "Taomni", "appVersion": "1", "createdAt": 1,
                "backupScope": "custom", "encrypted": False,
                "files": [{"path": member, "sizeBytes": len(payload), "sha256": hashlib.sha256(payload).hexdigest()}]}
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as output:
        output.writestr("manifest.json", json.dumps(manifest))
        output.writestr(member, payload)
    return path
