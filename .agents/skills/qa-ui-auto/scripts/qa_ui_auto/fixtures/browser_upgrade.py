"""A real previous QA build writes an isolated profile before candidate launch."""
from __future__ import annotations

from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import sqlite3
import subprocess
import sys

from ..console_process import console_kwargs
from . import browser_upgrade_linux as linux
from .backup_policy import isolated_data_root
from .browser_route_origin import owned_windows_origin
from ..browser_upgrade_writer import BASELINE, CASE, REVISIONS

SOURCES = {
    CASE: ("browser_v0613", "TAOMNI_QA_BROWSER_V0613"),
    BASELINE: ("browser_pre_v2", "TAOMNI_QA_BROWSER_PRE_V2"),
}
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


def identity_root(data: Path) -> tuple[Path, dict]:
    """Resolve only the original ordinary identity and reject private residue."""
    private = data / "browser/private-sessions"
    if os.path.lexists(private):
        require(private.resolve() == private and private.is_dir() and not any(private.iterdir()),
                "private session survived the previous release")
    base = data / "browser/identities"
    index = regular(base / "directory.json", 256 * 1024)
    directory = json.loads(index.read_bytes())
    key = directory.get("defaultId")
    entries = directory.get("identities")
    require(directory.get("formatVersion") == 1 and isinstance(key, str)
            and re.fullmatch("idn-[0-9a-f]{32}", key) and isinstance(entries, list)
            and len(entries) == 1 and entries[0]["id"] == key and entries[0]["isDefault"] is True,
            "unexpected legacy identity directory")
    root = base / key
    require(root.resolve() == root and root.is_dir(), "missing ordinary identity partition")
    return root, {"directorySha256": digest(index), "privateSessionAbsent": True}


def retained(data: Path, *, partitioned=False) -> dict:
    """Compare business rows rather than volatile SQLite pages or WAL bytes.
    Never decode or export old URLs, history titles, credentials or keys.
    """
    owner, extra = identity_root(data) if partitioned else (data / "browser", {})
    root = owner / "private"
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
        **extra,
        "historyCount": len(rows),
        "historySha256": hashlib.sha256(json.dumps(rows).encode()).hexdigest(),
        "keySha256": digest(key),
        "databaseFileId": database.stat().st_ino,
        "keyFileId": key.stat().st_ino,
    }


def requests(case_dir: Path, *, partitioned=False, linux_markers=False) -> dict:
    log = regular(case_dir / "browser-site.jsonl", 2 * 1024 * 1024)
    rows = [json.loads(line) for line in log.read_text("utf8").splitlines()]
    records = [r for r in rows if r.get("event") == "request"]
    paths = [r["path"] for r in records if r.get("role") == "origin" and r.get("method") == "GET"]
    require(paths.count("/one") == 1 and paths.count("/icons/one.png") == 1,
            "expected the original page and icon exactly once")
    if partitioned:
        require(paths.count("/three") == 1 and paths.count("/icons/three.png") == 1,
                "expected one temporary visit and icon")
    controls = linux.check_markers(records) if partitioned and linux_markers else {}
    return {**controls, "count": len(records), "digest": hashlib.sha256(json.dumps(records, sort_keys=True).encode()).hexdigest()}


def writer_root(case: str) -> Path:
    supplied = os.environ.get(SOURCES[case][1])
    require(bool(supplied), "provide the requested clean historical QA build root")
    root = Path(supplied)
    require(root.is_absolute() and root.resolve() == root and root.is_dir() and root != PROJECT,
            "expected an independent previous release worktree")
    return root


def run_writer(old: Path, args: dict, env: dict, log) -> None:
    """Bound the previous driver lifetime, including a timeout during startup."""
    system = platform.system()
    require(system in ("Windows", "Linux"), "unsupported previous browser writer platform")
    command = [sys.executable, "-I", "-X", "utf8", str(WRITER)]
    if system == "Linux":
        command = linux.writer_command(WRITER, Path(args["report"]), Path(env["TEMP"]))
    with subprocess.Popen(command, cwd=old, env=env, stdin=subprocess.PIPE,
                          stdout=log, stderr=subprocess.STDOUT, **console_kwargs()) as child:
        try:
            child.communicate(json.dumps(args).encode(), timeout=240)
        except BaseException:
            if child.poll() is None:
                if system == "Linux":
                    # Terminate this wrapper only. Kernel PID namespace teardown
                    # contains its descendants even if a driver changed groups.
                    child.kill()
                    child.wait(timeout=10)
                    raise
                # Match the Windows NativeHarness fallback. Never select a
                # process by executable name or interrupt the candidate driver.
                tool = Path(os.environ["SystemRoot"]) / "System32/taskkill.exe"
                try:
                    subprocess.run([str(tool), "/PID", str(child.pid), "/T", "/F"],
                                   stdout=log, stderr=subprocess.STDOUT, check=True, timeout=20, **console_kwargs())
                finally:
                    if child.poll() is None:
                        child.kill()
            raise
        require(child.returncode == 0, "legacy writer failed, inspect legacy-writer.log")


def setup(ctx):
    # Load the observer after fixture registration completes.
    from ..document_policy_evidence import historical_profile

    system = platform.system()
    require(system in ("Windows", "Linux") and ctx.case_id in SOURCES,
            "legacy browser writer requires a registered Windows or Linux upgrade case")
    case = ctx.case_id
    source, version = REVISIONS[case]
    partitioned = case == BASELINE
    require(tuple(ctx.fixtures) == ("reset_db", "browser_site", SOURCES[case][0]),
            "upgrade requires an empty profile and a controlled site")
    data = isolated_data_root(ctx)
    require(not any(data.iterdir()), "a new empty QA profile is required")
    old = writer_root(case)
    report = Path(ctx.report_root).absolute()
    case_dir = Path(ctx.case_dir).absolute()
    require(case_dir == report / case and case_dir.resolve() == case_dir,
            "unexpected upgrade output")
    require(WRITER.resolve() == WRITER and WRITER.is_file(), "missing pinned writer")
    writer_sha256 = digest(WRITER)
    drivers = {}
    native = "WebKitWebDriver" if system == "Linux" else "msedgedriver"
    for name, fallback in (("tauri_driver", "tauri-driver"), ("native_driver", native)):
        program = shutil.which((ctx.cfg.get("webdriver") or {}).get(name) or fallback)
        require(program is not None, "missing native QA driver")
        drivers[name] = str(Path(program).resolve(strict=True))
    args = {"case": case, "report": str(report), "origin": ctx.values["browser_site_origin"], "drivers": drivers}
    require(args["origin"] == ctx.browser_site_servers.origin, "controlled site changed")
    if system == "Linux":
        linux.validate_origin(ctx, args["origin"], partitioned=partitioned)
    elif partitioned:
        require(owned_windows_origin(ctx, args["origin"]), "unverified pre-V2 test origin")
    # Use the release's own NativeHarness, with the same run-owned roots and
    # different driver sockets. An old runner cannot authorize a new binary.
    env = os.environ.copy()
    temp = case_dir / "previous-temp"
    temp.mkdir(mode=0o700)
    env.update({"TEMP": str(temp), "TMP": str(temp)})
    with (case_dir / "legacy-writer.log").open("xb") as log:
        run_writer(old, args, env, log)
    require(digest(WRITER) == writer_sha256, "writer changed during setup")
    receipt = json.loads(regular(case_dir / "previous/writer.json", 16 * 1024).read_bytes())
    require(receipt.get("sourceCommit") == source and receipt.get("version") == version
            and receipt.get("identifier") == "com.taomni.app.qa" and receipt.get("profile") == "release"
            and all(receipt.get(flag) is True for flag in
                    ["closed", "draftCreated", "temporaryReleased", "ordinaryLoaded", "documentChoicesSaved"]),
            "incomplete historical writer evidence")
    if partitioned:
        require(all(receipt.get(key) is True for key in ("privateLoaded", "privateClosed", "privateReleased")),
                "historical private window was not verified")
    if system == "Linux":
        linux.verify_exit(receipt, partitioned=partitioned)
    elif partitioned:
        log = regular(data / "logs/Taomni QA.log", 2 * 1024 * 1024)
        bindings = re.findall(r"native site binding: (OwnedPersistent|OwnedPrivate)",
                              log.read_text(encoding="utf-8", errors="replace"))
        require(bindings == ["OwnedPersistent", "OwnedPrivate"], "incorrect native store binding order")
        receipt["physicalBindings"] = bindings
    candidate = json.loads((report / "native-isolation.json").read_bytes())
    require(candidate["identifier"] == receipt["identifier"] and candidate.get("profile") == "release"
            and candidate["binary_sha256"] != receipt["binarySha256"]
            and candidate["source_sha256"] != receipt["sourceSha256"], "upgrade requires distinct QA releases")
    require(not os.path.lexists(data / "plugins/tao-browser"), "previous app installed a browser module")
    before = {"writer": receipt, "writerSha256": writer_sha256, "platform": system,
              "candidateSha256": candidate["binary_sha256"], "candidateSource": candidate["source_sha256"],
              "legacyPolicy": historical_profile(data, partitioned=partitioned),
              "retained": retained(data, partitioned=partitioned),
              "requests": requests(case_dir, partitioned=partitioned, linux_markers=system == "Linux")}
    (case_dir / "upgrade-before.json").write_text(json.dumps(before, sort_keys=True, indent=2), "utf-8")
    jobs = data / "backup-control/jobs"
    if os.path.lexists(jobs):
        require(jobs.resolve() == jobs and jobs.is_dir(), "redirected historical job directory")
    ctx.browser_upgrade_prior_jobs = {path.stem for path in jobs.glob("*.json")}
    ctx.browser_upgrade = before
