"""A real previous QA build writes an isolated profile before candidate launch."""
from __future__ import annotations

from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import sqlite3
import subprocess
import sys

from .backup_policy import isolated_data_root

CASE = "TC-BV2-UPGRADE-001"
SOURCE = "9cc7e79f69beaa6f6d25f7352ad8d11ef1b6a0b7"
PROJECT = Path(__file__).resolve().parents[6]
WRITER = Path(__file__).resolve().parents[1] / "browser_upgrade_writer.py"


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def regular(path: Path, limit: int) -> Path:
    require(path.is_file() and path.resolve() == path and not path.is_symlink(),
            "missing or redirected historical input")
    meta = path.stat()
    require(meta.st_nlink == 1 and 0 < meta.st_size <= limit,
            "unexpected historical file size or hard link")
    return path


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def retained(data: Path) -> dict:
    """Compare business rows rather than volatile SQLite pages or WAL bytes.
    Never decode or export old URLs, history titles, credentials or keys.
    """
    root = data / "browser/private"
    key = regular(root / "key", 64 * 1024)
    database = regular(root / "browsing.sqlite", 16 * 1024 * 1024)
    for suffix in ("-shm", "-wal", "-journal"):
        sidecar = Path(str(database) + suffix)
        if os.path.lexists(sidecar):
            require(sidecar.resolve() == sidecar and sidecar.is_file()
                    and sidecar.stat().st_nlink == 1, "redirected SQLite sidecar")
    with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True, timeout=5)) as db:
        db.execute("PRAGMA query_only=ON")
        db.execute("PRAGMA trusted_schema=OFF")
        require(db.execute("PRAGMA quick_check").fetchall() == [("ok",)], "damaged history")
        rows = db.execute(
            "SELECT seq,id,url_enc,title_enc,site_hash,visited_at FROM history ORDER BY seq LIMIT 3"
        ).fetchall()
    require(len(rows) == 1 and rows[0][2] and rows[0][3], "expected exactly one ordinary visit")
    return {
        "historyCount": len(rows),
        "historySha256": hashlib.sha256(json.dumps(rows).encode()).hexdigest(),
        "keySha256": digest(key),
        "databaseFileId": database.stat().st_ino,
        "keyFileId": key.stat().st_ino,
    }


def requests(case_dir: Path) -> dict:
    log = regular(case_dir / "browser-site.jsonl", 2 * 1024 * 1024)
    rows = [json.loads(line) for line in log.read_text("utf8").splitlines()]
    records = [r for r in rows if r.get("event") == "request"]
    paths = [r["path"] for r in records if r.get("role") == "origin" and r.get("method") == "GET"]
    require(paths.count("/one") == 1 and paths.count("/icons/one.png") == 1,
            "expected the original page and icon exactly once")
    return {"count": len(records), "digest": hashlib.sha256(json.dumps(records, sort_keys=True).encode()).hexdigest()}


def writer_root() -> Path:
    supplied = os.environ.get("TAOMNI_QA_BROWSER_V0613")
    require(bool(supplied), "provide the clean v0.6.13 QA build root for the upgrade case")
    root = Path(supplied)
    require(root.is_absolute() and root.resolve() == root and root.is_dir() and root != PROJECT,
            "expected an independent previous release worktree")
    return root


def run_writer(old: Path, args: dict, env: dict, log) -> None:
    """Bound the previous driver lifetime, including a timeout during startup."""
    with subprocess.Popen([sys.executable, "-I", "-X", "utf8", str(WRITER)], cwd=old,
                          env=env, stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT) as child:
        try:
            child.communicate(json.dumps(args).encode(), timeout=240)
        except BaseException:
            if child.poll() is None:
                # Match the Windows NativeHarness fallback. Never select a
                # process by executable name or interrupt the candidate driver.
                tool = Path(os.environ["SystemRoot"]) / "System32/taskkill.exe"
                try:
                    subprocess.run([str(tool), "/PID", str(child.pid), "/T", "/F"],
                                   stdout=log, stderr=subprocess.STDOUT, check=True, timeout=20)
                finally:
                    if child.poll() is None:
                        child.kill()
            raise
        require(child.returncode == 0, "legacy writer failed, inspect legacy-writer.log")


def setup(ctx):
    require(platform.system() == "Windows" and ctx.case_id == CASE,
            "legacy browser writer is restricted to the Windows upgrade scenario")
    require(tuple(ctx.fixtures) == ("reset_db", "browser_site", "browser_v0613"),
            "upgrade requires an empty profile and a controlled site")
    data = isolated_data_root(ctx)
    require(not any(data.iterdir()), "a new empty QA profile is required")
    old = writer_root()
    report = Path(ctx.report_root).absolute()
    case_dir = Path(ctx.case_dir).absolute()
    require(case_dir == report / CASE and case_dir.resolve() == case_dir,
            "unexpected upgrade output")
    require(WRITER.resolve() == WRITER and WRITER.is_file(), "missing pinned writer")
    writer_sha256 = digest(WRITER)
    drivers = {}
    for name, fallback in (("tauri_driver", "tauri-driver"), ("native_driver", "msedgedriver")):
        program = shutil.which((ctx.cfg.get("webdriver") or {}).get(name) or fallback)
        require(program is not None, "missing native QA driver")
        drivers[name] = str(Path(program).resolve(strict=True))
    args = {"report": str(report), "origin": ctx.values["browser_site_origin"], "drivers": drivers}
    require(args["origin"] == ctx.browser_site_servers.origin, "controlled site changed")
    # Use the release's own NativeHarness, with the same run-owned roots and
    # different driver sockets. An old runner cannot authorize a new binary.
    env = os.environ.copy()
    temp = case_dir / "previous-temp"
    temp.mkdir()
    env.update({"TEMP": str(temp), "TMP": str(temp)})
    with (case_dir / "legacy-writer.log").open("xb") as log:
        run_writer(old, args, env, log)
    require(digest(WRITER) == writer_sha256, "writer changed during setup")
    receipt = json.loads(regular(case_dir / "previous/writer.json", 16 * 1024).read_bytes())
    require(receipt.get("sourceCommit") == SOURCE and receipt.get("version") == "0.6.13"
            and receipt.get("identifier") == "com.taomni.app.qa" and receipt.get("profile") == "release"
            and all(receipt.get(flag) is True for flag in
                    ["closed", "draftCreated", "temporaryReleased", "ordinaryLoaded"]),
            "incomplete historical writer evidence")
    candidate = json.loads((report / "native-isolation.json").read_bytes())
    require(candidate["identifier"] == receipt["identifier"] and candidate.get("profile") == "release"
            and candidate["binary_sha256"] != receipt["binarySha256"]
            and candidate["source_sha256"] != receipt["sourceSha256"], "upgrade requires distinct QA releases")
    require(not os.path.lexists(data / "plugins/tao-browser"), "previous app installed a browser module")
    before = {"writer": receipt, "writerSha256": writer_sha256,
              "candidateSha256": candidate["binary_sha256"], "candidateSource": candidate["source_sha256"],
              "retained": retained(data), "requests": requests(case_dir)}
    (case_dir / "upgrade-before.json").write_text(json.dumps(before, sort_keys=True, indent=2), "utf-8")
    ctx.browser_upgrade = before
