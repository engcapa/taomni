"""Explicit offline profile for legacy cases, plus one real local HTML access report."""

from __future__ import annotations

from contextlib import closing
import hashlib
import re
import sqlite3

from .backup_policy import isolated_data_root
from .platform_workspace_root import browser_eval


# These workflows have byte-for-byte frozen case files or fixture arrays in
# scripts/browser-v2/{document_retention,mixed_document_core}. Their existing
# file_open_files setup owns the explicit offline configuration. Importantly,
# this does not apply to new cases or to Mail, temporary and remote sources.
FROZEN_OFFLINE = frozenset({
    "TC-BROWSER-002", "TC-BROWSER-004", "TC-BROWSER-008", "TC-BROWSER-011",
    "TC-BROWSER-017", "TC-BROWSER-070", "TC-BROWSER-071",
    "TC-BV2-OFFLINE-CLOSE-001", "TC-BV2-OFFLINE-RETURN-001",
})


def setup_offline(ctx):
    """Seed the same persisted switches written by Settings, without a product test hook."""
    names = ctx.fixtures
    fixture = "file_open_files" if ctx.case_id in FROZEN_OFFLINE else "offline_local_html"
    if names.count(fixture) != 1 or "reset_db" not in names[:names.index(fixture)]:
        raise RuntimeError("Offline HTML is restricted to a reset, isolated QA profile")
    if ctx.cfg["app"]["mode"] == "browser":
        ctx.page.goto(ctx.cfg["app"]["base_url"], wait_until="domcontentloaded")
        browser_eval(ctx.page, """() => {
            const key = "taomni.core.localHtmlAccess.v1";
            const offline = JSON.stringify({
                revision: 1, access: { network: false, scripts: false, resources: true }
            });
            const previous = localStorage.getItem(key);
            if (previous !== null && previous !== offline) throw new Error("Local HTML profile is not empty");
            localStorage.setItem(key, offline);
        }""")
        return
    database = isolated_data_root(ctx) / "taomni.db"
    if database.resolve() != database:
        raise RuntimeError("The local HTML settings fixture refuses linked database paths")
    with closing(sqlite3.connect(database)) as db, db:
        db.executescript("""
            CREATE TABLE core_local_html_access (
                id INTEGER PRIMARY KEY CHECK(id=1),
                schema_version INTEGER NOT NULL CHECK(schema_version=1),
                revision INTEGER NOT NULL CHECK(revision>=1),
                scripts INTEGER NOT NULL CHECK(scripts IN (0,1)),
                network INTEGER NOT NULL CHECK(network IN (0,1)),
                resources INTEGER NOT NULL CHECK(resources IN (0,1)));
            INSERT INTO core_local_html_access VALUES(1,1,1,0,0,1);
        """)


def add_report(ctx, files):
    """The origin independently records static and script-initiated requests."""
    origin = ctx.values.get("browser_site_origin")
    if not isinstance(origin, str) or not re.fullmatch(r"http://127\.0\.0\.1:[1-9][0-9]{1,4}", origin):
        raise RuntimeError("The local HTML access report needs a runner-owned loopback origin")
    if "offline_local_html" in ctx.fixtures or "reset_db" not in ctx.fixtures:
        raise RuntimeError("The local HTML default case needs an unmodified, isolated profile")
    files["assets/access.js"] = b"window.__fixtureLocalScript = true;"
    files["access.html"] = """<!doctype html>
<html><head><meta charset="utf-8"><title>Local HTML access</title>
<link rel="stylesheet" href="assets/local.css">
<script src="assets/access.js"></script></head>
<body><p id="resource">Local HTML access report</p>
<img id="local" src="assets/pixel.png" alt="local">
<img id="remote" src="ORIGIN/icons/access-static.png" alt="network">
<script>
window.addEventListener("load", () => {
    let opaque = false;
    try { void parent.document.title; } catch (_) { opaque = true; }
    const isolated = opaque && typeof window.__TAURI__ === "undefined";
    const css = getComputedStyle(document.getElementById("resource")).color === "rgb(12, 34, 56)";
    const image = document.getElementById("local").naturalWidth > 0;
    const script = window.__fixtureLocalScript === true;
    const assets = css && image && script ? "on" : !css && !image && !script ? "off" : "partial";
    const network = document.getElementById("remote").naturalWidth > 0 ? "on" : "off";
    console.log("QA_ACCESS isolated=" + isolated + " assets=" + assets + " network=" + network);
    try {
        const probe = new Image();
        probe.src = "ORIGIN/icons/access-script.png";
        document.body.appendChild(probe);
    } catch (_) { console.log("QA_DYNAMIC_BLOCKED"); }
});
</script></body></html>""".replace("ORIGIN", origin).encode("utf-8")
    ctx.values["local_html_access_sha"] = hashlib.sha256(files["access.html"]).hexdigest()
