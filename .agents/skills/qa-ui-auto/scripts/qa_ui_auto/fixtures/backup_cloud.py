"""Isolated backup UI data and a real loopback Feishu protocol fixture.

Native requests use production HTTP/auth/job/cache paths. Browser uses the
explicit renderer model and never claims network or system-credential evidence.
"""
from __future__ import annotations

import email.parser
import email.policy
import hashlib
import json
import os
import platform
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit
from typing import Any

from .backup_policy import isolated_data_root
from .credential_store import setup as setup_credential_store


def setup(ctx: Any) -> None:
    now = int(time.time() * 1000)
    device, target, connection = [str(uuid.uuid4()) for _ in range(3)]
    proxy = {"mode": "none", "custom": {"enabled": False, "mode": "manual", "session_id": "", "kind": "http", "host": "", "port": 3128, "username": "", "password_ref": ""}}
    config = {"formatVersion": 1, "device": {"id": device, "name": "QA device"}, "selectedTargetIds": [target], "targets": [{"id": target, "name": "QA cloud", "kind": "feishu", "enabled": True, "connectionId": connection, "rootToken": "", "proxy": proxy, "source": {"kind": "taomni", "schemaVersion": 1, "scope": "core", "customOptions": None}, "writesPaused": False}], "connections": [{"id": connection, "appId": "cli_qa_fixture", "label": "QA application", "origin": "native_registered", "accountId": "ou_qa", "accountName": "QA user", "tenantKey": "qa", "authProtocolVersion": 1, "scopeManifestVersion": 1, "registrationPending": False}]}
    jobs = []
    for phase, operation in [("retry_wait", "download"), ("failed", "download"), ("completed", "download")]:
        job_id = str(uuid.uuid4())
        jobs.append({"id": job_id, "revision": 1, "targetId": target, "operation": operation, "phase": phase, "bytes": 128, "total": 128, "error": "BACKUP_TRANSIENT: synthetic connection failure" if phase != "completed" else None, "artifact": {"path": "fixture", "size": 128, "sha256": "fixture", "snapshotId": "fixture", "sourceKind": "taomni"}, "remote": None, "receipt": None, "createdAt": now - 1000 * len(jobs), "updatedAt": now, "attempts": 1, "nextRetryAt": now + 3600_000 if phase == "retry_wait" else None, "failureKind": "transient" if phase != "completed" else None})
    sessions = [{"id": str(uuid.uuid4()), "targetId": target, "revision": 1, "createdAt": now, "phase": "expired", "verificationUrl": None, "userCode": None, "error": "BACKUP_REGISTRATION_RECOVERY: Previous synthetic registration expired"}]
    ctx.values.update(backup_target_id=target, backup_waiting_id=jobs[0]["id"], backup_failed_id=jobs[1]["id"], backup_completed_id=jobs[2]["id"])
    if ctx.case_id in {"TC-BACKUP-AUTH-714", "TC-BACKUP-AUTH-715"}:
        sessions = []
    if (ctx.cfg.get("app") or {}).get("mode") != "native":
        state = {"config": {"config": config, "statuses": [{"targetId": target, "connected": True, "passwordConfigured": True}], "cache": {"usedBytes": 384, "limitBytes": 2147483648, "retentionDays": 7}}, "jobs": jobs, "sessions": sessions, "files": []}
        if ctx.case_id in {"TC-BACKUP-AUTH-714", "TC-BACKUP-AUTH-715"}:
            state["sessions"] = [{"id": str(uuid.uuid4()), "targetId": target, "revision": 1, "createdAt": now,
                "phase": "awaiting_authorization", "cleanupComplete": False, "cancelRequested": False,
                "verificationUrl": None, "userCode": "QA714", "error": None}]
        if ctx.case_id == "TC-BACKUP-CLOUD-005":
            state["files"] = [{"targetId": target, "deviceId": id, "deviceName": name, "sourceKind": "taomni", "fileToken": "file" + id[0], "name": "Daily / current.taobak", "modifiedAt": ""} for id, name in [("11111111-1111-4111-8111-111111111111", "Office laptop"), ("22222222-2222-4222-8222-222222222222", "Home desktop")]]
        if ctx.case_id == "TC-BACKUP-CANCEL-001":
            state["jobs"] = [{**jobs[0], "phase": "snapshotting", "operation": "upload", "error": None, "nextRetryAt": None}, {**jobs[1], "phase": "packing", "operation": "local", "error": None, "nextRetryAt": None}]
        script = "if (!sessionStorage.getItem('qa.backup.seeded')) { localStorage.setItem('taomni.qa.backup.v1', " + json.dumps(json.dumps(state)) + "); sessionStorage.setItem('qa.backup.seeded','1'); }"
        if ctx.case_id == "TC-BACKUP-SETTINGS-003":
            script = ("if (!sessionStorage.getItem('qa.backup.failure.seeded')) {"
                      "localStorage.setItem('taomni.qa.backup.failSaves','1');"
                      "sessionStorage.setItem('qa.backup.vaultTimeout','1');"
                      "sessionStorage.setItem('qa.backup.failure.seeded','1'); }") + script
        if ctx.case_id == "TC-BACKUP-SETTINGS-001":
            policy = {"autoBackupEnabled": False, "frequency": "weekly", "maxRetainedCopies": 7, "defaultScope": "full", "includeMail": False}
            script = "if (!sessionStorage.getItem('qa.backup.policy.seeded')) { localStorage.setItem('taomni.backup.policy', " + json.dumps(json.dumps(policy)) + "); sessionStorage.setItem('qa.backup.policy.seeded','1'); }" + script
        if ctx.case_id == "TC-BACKUP-CANCEL-001":
            script = "localStorage.setItem('taomni.qa.backup.cancelDelayMs','10000');" + script
        if ctx.case_id == "TC-BV2-RESTORE-001":
            from .browser_portable import mixed_preview
            mixed = mixed_preview()
            other = {**mixed, "files": [mixed["files"][1]]}
            previews = {
                "/preview/backups/browser-mixed.taobak": {"manifest": mixed, "encrypted": False},
                "/preview/backups/core.taobak": {"manifest": other, "encrypted": False},
            }
            standalone = {**mixed, "files": [mixed["files"][0]]}
            ctx.values["changed_restore_preview"] = json.dumps({
                **previews,
                "/preview/backups/browser-mixed.taobak": {"manifest": standalone, "encrypted": False},
            })
            script += ("if (!sessionStorage.getItem('qa.backup.previews')) { "
                       "localStorage.setItem('taomni.stub.backup.archives.v1', " + json.dumps(json.dumps(previews)) + "); "
                       "sessionStorage.setItem('qa.backup.previews','1'); }")
        ctx.page.context.add_init_script(script)
        return
    root = isolated_data_root(ctx) / "backup-control"
    setup_credential_store(ctx)
    if (ctx.case_id == "TC-BACKUP-AUTH-715" and platform.system() == "Linux"
            and os.environ.get("GITHUB_ACTIONS") == "true"):
        from native_external_browser import ExternalBrowserOwner
        from native_authorization_route import AuthorizationBrowserRoute
        from tauri_webdriver import native_isolation_env
        # The desktop also receives NEWMOB_* overrides. Browser ownership is
        # checked against the three run-owned XDG paths it actually inherits.
        isolation = native_isolation_env(Path(ctx.report_root))
        expected = {key: isolation[key] for key in ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME")}
        route = AuthorizationBrowserRoute(Path(ctx.case_dir), expected)
        try:
            route.install()
            ctx._backup_browser = ExternalBrowserOwner(
                Path(ctx.report_root), Path(ctx.case_dir), expected,
                profile=route.profile, launch_record=route.record)
        except BaseException:
            route.restore()
            raise
        ctx._backup_browser_route = route
    root.mkdir(parents=True, exist_ok=True)
    ctx.values.update(backup_policy_path=str(root.parent / "backup_policy.json"), backup_control_path=str(root / "config.json"))
    if ctx.case_id == "TC-BV2-006":
        from .browser_portable import seed_mixed
        ctx.values.update(seed_mixed(root.parent))
    if ctx.case_id == "TC-BROWSER-049":
        from .browser_portable import seed
        archive = seed(root.parent)
        ctx.values.update(
            legacy_archive_path=str(archive),
            legacy_archive_sha=hashlib.sha256(archive.read_bytes()).hexdigest(),
            restore_intent_path=str(root.parent / "restore_intent.json"),
            pending_restore_path=str(root.parent / ".pending_restore"),
            restore_journal_path=str(root.parent / "restore_journal.json"),
        )
    if ctx.case_id == "TC-BACKUP-COMPAT-001":
        import shutil
        samples = Path(__file__).resolve().parents[6] / "src-tauri/tests/fixtures/backup"
        history = root.parent / "backups"
        history.mkdir(exist_ok=True)
        for sample in samples.glob("*.taobak"):
            shutil.copyfile(sample, history / sample.name)
    (root.parent / "backup_policy.json").write_text(json.dumps({"autoBackupEnabled": False, "frequency": "daily", "maxRetainedCopies": 7, "defaultScope": "core", "customBackupDir": None, "lastBackupAt": None}), encoding="utf-8")
    (root / "config.json").write_text(json.dumps(config), encoding="utf-8")
    if ctx.case_id in {"TC-BACKUP-CANCEL-002", "TC-BACKUP-MAIL-001"}:
        from . import backup_snapshot
        backup_snapshot.setup(ctx, root, config)
    for job in jobs:
        folder = root / "artifacts" / job["id"]
        folder.mkdir(parents=True)
        path = folder / "archive.taobak"
        path.write_bytes(b"synthetic cached data" * 8)
        job["artifact"]["path"] = str(path)
        journal = root / "jobs" / (job["id"] + ".json")
        journal.parent.mkdir(exist_ok=True)
        journal.write_text(json.dumps(job), encoding="utf-8")
    (root / "authorization").mkdir(exist_ok=True)
    for session in sessions:
        (root / "authorization" / (session["id"] + ".json")).write_text(json.dumps(session), encoding="utf-8")
    mode_path = Path(ctx.case_dir) / "backup-service-mode.txt"
    events_path = Path(ctx.case_dir) / "backup-service-events.txt"
    mode_path.write_text("normal", encoding="utf-8")
    events_path.write_text("", encoding="utf-8")
    ctx.values.update(backup_service_mode=str(mode_path), backup_service_events=str(events_path))
    naming_case = ctx.case_id == "TC-BACKUP-CLOUD-004"
    legacy = {
        "legacyRoot": {"token": "legacyRoot", "name": "taomni-backups-v1", "type": "folder", "parent": ""},
        "legacyDevice": {"token": "legacyDevice", "name": device, "type": "folder", "parent": "legacyRoot"},
        "legacyPlan": {"token": "legacyPlan", "name": target, "type": "folder", "parent": "legacyDevice"},
    } if naming_case else {}
    state = {"files": legacy, "list_failures": 3 if naming_case or ctx.case_id == "TC-STORAGE-017" else 0, "counter": 0, "archive_token": None}
    mutex = threading.Lock()
    readback_batches: set[str] = set()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_: Any) -> None:
            pass

        def reply(self, status: int, value: Any, binary: bool = False) -> None:
            payload = value if binary else json.dumps(value).encode()
            self.send_response(status)
            self.send_header("Content-Length", str(len(payload)))
            self.send_header("Content-Type", "application/octet-stream" if binary else "application/json")
            self.send_header("Retry-After", "0")
            if binary:
                self.send_header("ETag", '"' + hashlib.sha256(payload).hexdigest() + '"')
            self.end_headers()
            self.wfile.write(payload)

        def event(self, text: str) -> None:
            with events_path.open("a", encoding="utf-8") as out:
                out.write(text + "\n")

        def do_GET(self) -> None:
            with mutex:
                if ctx.case_id == "TC-STORAGE-017":
                    self.event("storage_get")
                path = urlsplit(self.path)
                if mode_path.read_text().strip() == "storage-offline":
                    self.event("storage_offline")
                    return self.reply(503, {})
                if mode_path.read_text().strip() == "revoked" or self.headers.get("Authorization") == "Bearer synthetic-qa-access":
                    return self.reply(401, {"code": 99991663})
                if path.path.endswith("/download"):
                    token = path.path.split("/")[-2]
                    data = state["files"][token]["bytes"]
                    self.event("download_sha256=" + hashlib.sha256(data).hexdigest())
                    # Re-reading the migration baseline must not count as a
                    # successful upload of the next local edit.
                    name = state["files"][token]["name"]
                    if name.startswith("t1-") and "-s1-" in name:
                        readback_batches.add(name)
                        self.event(f"sync_distinct_readbacks={len(readback_batches)}")
                    return self.reply(200, data, True)
                if state["list_failures"] < 3:
                    state["list_failures"] += 1
                    self.event("transient_list_failure")
                    return self.reply(503, {})
                parent = parse_qs(path.query).get("folder_token", [""])[0]
                files = [{k: v for k, v in entry.items() if k not in ("bytes", "parent")} for entry in state["files"].values() if entry["parent"] == parent]
                return self.reply(200, {"code": 0, "data": {"files": files, "has_more": False}})

        def do_POST(self) -> None:
            body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
            with mutex:
                if self.path == "/authorization":
                    self.event("authorization_started")
                    return self.reply(200, {"device_code": "qa-714-device", "user_code": "QA714", "expires_in": 600, "interval": 1,
                        "verification_uri_complete": "https://accounts.feishu.cn/oauth/v1/device/verify?flow_id=qa714"})
                if self.path == "/token" and b"device_code" in body:
                    self.event("authorization_pending")
                    return self.reply(400, {"error": "authorization_pending"})
                if self.path == "/token":
                    if mode_path.read_text().strip() == "revoked":
                        self.event("refresh_rejected")
                        return self.reply(400, {"error": "invalid_grant"})
                    self.event("refresh_ok")
                    return self.reply(200, {"code": 0, "access_token": "synthetic-qa-fresh", "refresh_token": "synthetic-qa-refresh-next", "expires_in": 7200, "refresh_token_expires_in": 86400})
                if self.path.endswith("create_folder"):
                    value = json.loads(body)
                    state["counter"] += 1
                    token = "folder" + str(state["counter"])
                    state["files"][token] = {"token": token, "name": value["name"], "type": "folder", "parent": value["folder_token"]}
                    return self.reply(200, {"code": 0, "data": {"token": token}})
                if self.path.endswith("upload_all"):
                    msg = email.parser.BytesParser(policy=email.policy.default).parsebytes(b"Content-Type: " + self.headers["Content-Type"].encode() + b"\r\n\r\n" + body)
                    parts = {part.get_param("name", header="content-disposition"): part.get_payload(decode=True) for part in msg.iter_parts()}
                    token = parts.get("file_token", b"").decode()
                    if not token:
                        state["counter"] += 1
                        token = "file" + str(state["counter"])
                    data = parts["file"]
                    state["files"][token] = {"token": token, "name": parts["file_name"].decode(), "type": "file", "parent": parts["parent_node"].decode(), "bytes": data}
                    if parts["file_name"] == b"current.taobak":
                        self.event("upload_sha256=" + hashlib.sha256(data).hexdigest())
                        for journal in (root / "jobs").glob("*.json"):
                            from .backup_journal import read_journal
                            job = read_journal(journal)
                            if job.get("operation") == "upload" and job.get("phase") not in {"completed", "discarded"}:
                                source = job.get("executionSource") or {}
                                self.event("execution_scope=" + source.get("scope", "legacy"))
                        if state["archive_token"] is not None:
                            if token != state["archive_token"]:
                                self.event("ERROR: archive identity changed")
                            else:
                                self.event("same_archive_token_after_rename")
                        state["archive_token"] = token
                    return self.reply(200, {"code": 0, "data": {"file_token": token, "version": "2"}})
                return self.reply(404, {})

        def do_PATCH(self) -> None:
            body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", "0"))))
            with mutex:
                path = urlsplit(self.path)
                token = path.path.split("/")[-1]
                if parse_qs(path.query).get("type") != ["folder"] or token not in state["files"]:
                    return self.reply(400, {})
                state["files"][token]["name"] = body["new_title"]
                self.event("renamed=" + token + ":" + body["new_title"])
                return self.reply(200, {"code": 0})

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    ctx._backup_server = server
    (root / "qa-fixture.json").write_text(json.dumps({"endpoint": f"http://127.0.0.1:{server.server_port}/", "connection_id": connection, "target_id": target}), encoding="utf-8")


def teardown(ctx: Any) -> None:
    from . import backup_snapshot
    backup_snapshot.teardown(ctx)
    try:
        browser = getattr(ctx, "_backup_browser", None)
        if browser is not None:
            browser.stop()
    finally:
        try:
            route = getattr(ctx, "_backup_browser_route", None)
            if route is not None:
                route.restore()
        finally:
            server = getattr(ctx, "_backup_server", None)
            if server:
                server.shutdown()
                server.server_close()
