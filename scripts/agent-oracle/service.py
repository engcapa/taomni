"""A dedicated HTTPS WSGI endpoint for exactly one enrolled Oracle table."""
from contextlib import closing
from dataclasses import dataclass
import hashlib
import hmac
import json
import os
from pathlib import Path
import re
import sqlite3
import stat
import threading
import time

from catalog import DRIVER, VERSION, Refused, observe, parse, require, uuid4

PATH = "/taomni/oracle/v1/columns"
MIME = "application/vnd.taomni.oracle-columns.v1+json"
LEDGER = "operations.db"
MAX_USES = 100000


def private(path, *, directory=False):
    info = path.lstat()
    if directory:
        require(stat.S_ISDIR(info.st_mode))
    else:
        require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1)
    require(info.st_uid == os.geteuid() != 0 and not info.st_mode & 0o077)
    return info


def source(key, limit):
    info = private(key)
    require(0 < info.st_size <= limit)
    with os.fdopen(os.open(key, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as handle:
        before = os.fstat(handle.fileno())
        require(os.path.samestat(before, info))
        content = handle.read(limit + 1)
        after = os.fstat(handle.fileno())
        require(len(content) == info.st_size and before.st_ctime_ns == after.st_ctime_ns)
        require(os.path.samestat(after, private(key)))
        return content


@dataclass(frozen=True, repr=False)
class Configuration:
    root: Path
    row: dict
    pem: bytes
    password: str

    @classmethod
    def load(cls):
        root = Path(os.environ["TAOMNI_ORACLE_SERVICE_DIR"])
        require(root.is_absolute() and root.resolve(strict=True) == root)
        for parent in root.parents:
            info = parent.lstat()
            require(stat.S_ISDIR(info.st_mode) and info.st_uid in (0, os.geteuid())
                    and not info.st_mode & 0o022)
        private(root, directory=True)
        pem = source(root / "database-root.pem", 16384)
        row = parse(source(root / "profile.json", 16384), pem)
        password = source(root / "login.txt", 512).decode("utf-8").removesuffix("\n")
        require(password and password.isprintable())
        return cls(root, row, pem, password)


class Registry:
    """Offline enrollment creates a new ledger. Never recreate it on startup."""

    @staticmethod
    def initialize(config):
        path = config.root / LEDGER
        os.close(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW, 0o600))
        with closing(sqlite3.connect(path.as_uri() + "?mode=rw", uri=True)) as db, db:
            db.execute("CREATE TABLE profile(service TEXT, target TEXT)")
            db.execute("INSERT INTO profile VALUES(?,?)", (
                config.row["oracle"]["serviceId"], config.row["targetRef"]))
            db.execute("CREATE TABLE consumed(operation TEXT PRIMARY KEY) WITHOUT ROWID")

    def __init__(self, config):
        self.config = config
        self.path = config.root / LEDGER
        self.info = private(self.path)
        self.verify()

    def verify(self):
        require(os.path.samestat(self.info, private(self.path)))
        require(Configuration.load() == self.config)

    def reserve(self, operation):
        self.verify()
        with closing(sqlite3.connect(self.path.as_uri() + "?mode=rw", uri=True,
                                     timeout=0.2)) as db, db:
            db.execute("PRAGMA trusted_schema=OFF")
            db.execute("PRAGMA synchronous=FULL")
            db.execute("BEGIN IMMEDIATE")
            row = self.config.row
            require(db.execute("SELECT service,target FROM profile LIMIT 2").fetchall() ==
                    [(row["oracle"]["serviceId"], row["targetRef"])])
            require(db.execute("SELECT COUNT(*) FROM consumed").fetchone()[0] < MAX_USES)
            db.execute("INSERT INTO consumed VALUES(?)", (operation,))
        self.verify()


def authorize(env, row):
    require(env.get("wsgi.url_scheme") == "https" and env.get("wsgi.multithread") is True)
    require(env.get("wsgi.multiprocess") is False and env.get("SERVER_PROTOCOL") == "HTTP/1.1")
    require(env.get("HTTP_HOST") == row["host"] + ":9443" and env.get("SCRIPT_NAME") == "")
    require(env.get("PATH_INFO") == PATH and env.get("QUERY_STRING") == "")
    require(env.get("REQUEST_METHOD") in ("POST", "DELETE"))
    require(env.get("CONTENT_LENGTH") == "0" and not env.get("CONTENT_TYPE"))
    allowed = {"HTTP_HOST", "HTTP_AUTHORIZATION", "HTTP_ACCEPT", "HTTP_CACHE_CONTROL",
               "HTTP_X_TAOMNI_TARGET", "HTTP_X_TAOMNI_OPERATION", "HTTP_X_TAOMNI_SERVICE",
               "HTTP_CONNECTION"}
    require(all(k in allowed for k in env if k.startswith("HTTP_")))
    require(env.get("HTTP_ACCEPT") == MIME and env.get("HTTP_CACHE_CONTROL") == "no-store")
    require(env.get("HTTP_CONNECTION", "close").lower() in ("keep-alive", "close"))
    pin = row["oracle"]
    require(env.get("HTTP_X_TAOMNI_TARGET") == row["targetRef"])
    require(env.get("HTTP_X_TAOMNI_SERVICE") == pin["serviceId"])
    operation = uuid4(env["HTTP_X_TAOMNI_OPERATION"])
    require(operation != pin["serviceId"])
    match = re.fullmatch(r"Bearer ([0-9a-f]{64})", env["HTTP_AUTHORIZATION"])
    require(match and match[1] != "0" * 64)
    digest = hashlib.sha256(match[1].encode("ascii")).hexdigest()
    require(hmac.compare_digest(digest, pin["tokenSha256"]))
    return operation


class Job:
    def __init__(self, operation):
        self.operation = operation
        self.deadline = time.monotonic() + 10
        self.interrupted = threading.Event()
        self.lock = threading.Lock()
        self.active = None

    def check(self):
        require(not self.interrupted.is_set() and time.monotonic() < self.deadline)

    def attach(self, login):
        with self.lock:
            self.check()
            require(self.active is None)
            self.active = login

    def detach(self):
        with self.lock:
            self.active = None

    def stop(self):
        self.interrupted.set()
        with self.lock:
            if self.active is not None:
                self.active.cancel()


class Endpoint:
    def __init__(self, driver, registry):
        self.driver = driver
        self.registry = registry
        self.lock = threading.Lock()
        self.active = None

    def cancel(self, operation):
        with self.lock:
            job = self.active
            if job is None or job.operation != operation:
                # DELETE may race ahead of the first POST on a new socket.
                # Tombstone this exact id. No other operation is interrupted.
                self.registry.reserve(operation)
            else:
                job.stop()
        return "204 No Content", b""

    def read(self, operation):
        with self.lock:
            self.registry.reserve(operation)
            require(self.active is None)
            job = Job(operation)
            self.active = job
        try:
            cfg = self.registry.config
            observe(self.driver, job, cfg.row, cfg.pem, cfg.password)
            self.registry.verify()
            data = {**cfg.row, "operationId": operation,
                    "serviceId": cfg.row["oracle"]["serviceId"],
                    "driver": DRIVER, "readOnlyFirst": True,
                    "directReadOnly": True, "checkedTwice": True,
                    "rolledBack": True, "closed": True}
            body = json.dumps(data, separators=(",", ":")).encode("ascii")
            require(len(body) <= 12288)
            with self.lock:
                job.check()
                self.active = None
                return "200 OK", body
        finally:
            with self.lock:
                if self.active is job:
                    self.active = None

    def __call__(self, env, start_response):
        try:
            identifier = authorize(env, self.registry.config.row)
            self.registry.verify()
            if env["REQUEST_METHOD"] == "DELETE":
                status, body = self.cancel(identifier)
            else:
                status, body = self.read(identifier)
        except (Refused, ValueError, KeyError, TypeError, sqlite3.IntegrityError):
            status, body = "403 Forbidden", b""
        except Exception:
            status, body = "503 Service Unavailable", b""
        headers = [("Cache-Control", "no-store")]
        if status != "204 No Content":
            headers.append(("Content-Length", str(len(body))))
        if body:
            headers.append(("Content-Type", MIME))
        start_response(status, headers)
        return [body]


def create():
    """Configure the WSGI host with service:create() after offline enrollment."""
    import oracledb
    require(oracledb.__version__ == VERSION)
    oracledb.enable_thin_mode()
    return Endpoint(oracledb, Registry(Configuration.load()))


if __name__ == "__main__":
    import sys
    if sys.argv[1:] != ["enroll"]:
        raise SystemExit("Only offline enrollment is supported here.")
    try:
        Registry.initialize(Configuration.load())
    except Exception:
        raise SystemExit("Enrollment refused. Preserve existing files.") from None
