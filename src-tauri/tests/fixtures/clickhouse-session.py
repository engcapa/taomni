"""Trusted Linux runner only. Never install, modify or seed the vendor service."""
import contextlib
import hashlib
import select
import socketserver
import threading
import uuid
import json
import os
import socket
import subprocess
import sys
import tempfile
from pathlib import Path

TEST = "orchestration::worker_sessions::tests::hosted::clickhouse_cases::orchestration_native_clickhouse_https_authority_and_exact_query_cancel"
EVENTS = (
    "columns", "wrong_host", "wrong_leaf", "wrong_ca",
    "wrong_release", "wrong_profile", "wrong_server", "wrong_database",
    "wrong_table", "wrong_revision", "wrong_type", "missing_column",
    "wide", "proxy", "bad_proxy", "after",
)
HOST = "catalog.ch.test"
ALIAS = "unlisted.ch.test"


def require(condition):
    if not condition:
        raise SystemExit("ClickHouse fixture or evidence refused")


def required(name):
    value = os.environ.get("TAOMNI_QA_CLICKHOUSE_" + name, "")
    require(value and "\0" not in value)
    return value


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs))
    return obj


def settings():
    require(os.environ.get("GITHUB_ACTIONS") == "true")
    require(os.environ.get("RUNNER_OS") == "Linux" and os.getuid() != 0)
    require(required("DISPOSABLE") == "isolated-https")
    require(Path("Cargo.toml").is_file() and Path("tests/fixtures/clickhouse-session.py").is_file())
    port = int(required("PORT"))
    require(1024 < port < 65536)
    for host in (HOST, ALIAS):
        answers = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
        require(answers and all(row[4][0] == "127.0.0.1" for row in answers))
    pin = json.loads(required("PIN"), object_pairs_hook=unique)
    require(pin["columnTypes"] == ["UInt64","Nullable(String)"])
    require(pin["rootSha256"] == hashlib.sha256(required("CA_PEM").encode()).hexdigest())
    require(len(required("PASSWORD")) >= 32 and len(required("WIDE_PASSWORD")) >= 32)
    require(required("PASSWORD") != required("WIDE_PASSWORD"))
    return pin, port


def target(pin, port, event):
    pin = dict(pin)
    for label, key in [
        ("wrong_server", "serverUuid"), ("wrong_database", "databaseUuid"), ("wrong_table", "tableUuid"),
    ]:
        if event == label:
            pin[key] = str(uuid.uuid4())
    for label, key in [("wrong_ca", "rootSha256"), ("wrong_leaf", "certificateSha256")]:
        if event == label:
            pin[key] = hashlib.sha256(pin[key].encode()).hexdigest()
    if event == "wrong_revision":
        pin["metadataVersion"] ^= 1
    if event == "wrong_profile":
        pin["readerProfile"] = "taomni_ro_" + uuid.uuid4().hex
    if event == "wrong_release":
        pin["release"] = "26.3.1.1" if pin["release"] != "26.3.1.1" else "26.3.1.2"
    if event == "wrong_type":
        pin["columnTypes"] = ["Int64", "Nullable(String)"]
    return {
        "id": "ch_geometry",
        "sessionId": "feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        "credentialId": "9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
        "engine": "clickhouse", "environment": "test", "classification": "internal",
        "host": ALIAS if event == "wrong_host" else HOST, "port": port,
        "principal": "ch_reader_wide" if event == "wide" else "ch_reader",
        "serverMajor": 26, "database": "geometry", "schema": "geometry", "table": "shapes",
        "columns": ["missing" if event == "missing_column" else "shape_id", "name"], "clickhouse": pin,
    }


@contextlib.contextmanager
def local_proxy(event, port, env):
    if event not in ("proxy", "bad_proxy"):
        yield
        return

    class Tunnel(socketserver.BaseRequestHandler):
        def handle(self):
            stream = self.request
            stream.settimeout(6)
            raw = b""
            while b"\r\n\r\n" not in raw and len(raw) < 4096:
                chunk = stream.recv(1024)
                if not chunk:
                    return
                raw += chunk
            if not raw.endswith(b"\r\n\r\n") or not raw.startswith(f"CONNECT {HOST}:{port} HTTP/1.".encode()):
                return
            if b"authorization" in raw.lower() or b"ch_reader" in raw.lower():
                return
            self.server.attempts += 1
            if event == "bad_proxy":
                stream.sendall(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n")
                return
            with socket.create_connection(("127.0.0.1",port),timeout=6) as target:
                stream.sendall(b"HTTP/1.1 200 Connection established\r\n\r\n")
                while True:
                    pending, _, _ = select.select([stream,target], [], [], 6)
                    if not pending:
                        return
                    for source in pending:
                        part = source.recv(16384)
                        if not part:
                            return
                        (target if source is stream else stream).sendall(part)

    with socketserver.TCPServer(("127.0.0.1",0),Tunnel) as server:
        server.attempts = 0
        env["TAOMNI_QA_CLICKHOUSE_PROXY"] = str(server.server_address[1])
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield
        finally:
            server.shutdown()
            worker.join(timeout=8)
        require(not worker.is_alive())
        require(server.attempts == (4 if event=="proxy" else 1))


def run():
    pin, port = settings()
    # The integration job builds this libtest binary at the pinned source SHA
    # before injecting secrets. No compilation runs with fixture credentials.
    binary = Path(required("LIBTEST")).resolve(strict=True)
    require(binary.is_file() and os.access(binary, os.X_OK))
    require(binary.name.startswith("taomni_lib-") and binary.parent.name == "deps")
    with binary.open("rb") as stream:
        require(hashlib.file_digest(stream, "sha256").hexdigest() == required("LIBTEST_SHA256"))
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="ch-catalog-") as private:
        for event in EVENTS:
            env = {
                "PATH": "/usr/bin:/bin", "LANG": "C.UTF-8", "HOME": private, "TMPDIR": private,
                "GITHUB_ACTIONS": "true", "RUNNER_OS": "Linux",
                "TAOMNI_QA_CLICKHOUSE_DISPOSABLE": "isolated-https",
                "TAOMNI_QA_CLICKHOUSE_CASE": event,
                "TAOMNI_ORCH_CLICKHOUSE_CA_PEM": required("CA_PEM"),
                "TAOMNI_QA_CLICKHOUSE_PASSWORD": required("WIDE_PASSWORD" if event == "wide" else "PASSWORD"),
                "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target(pin, port, event)]),
            }
            with local_proxy(event,port,env):
                result = subprocess.run(
                    [str(binary), TEST, "--exact", "--ignored", "--show-output", "--test-threads=1"],
                    stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                    timeout=120, env=env, text=True,
                )
            success = f"test {TEST} ... ok"
            summary = "test result: ok. 1 passed; 0 failed; 0 ignored"
            cancel = "ClickHouse exact HTTP query cancelled before timeout and fresh pickup revoked on lock"
            lines = result.stdout.splitlines()
            if (result.returncode or lines.count(success) != 1 or
                    sum(line.startswith(summary) for line in lines) != 1 or
                    lines.count(cancel) != int(event == "columns")):
                print(f"ClickHouse fixture failed at {event}", file=sys.stderr)
                raise SystemExit(1)
            for line in lines:
                if line == success or line == cancel or line.startswith(summary):
                    print(line, flush=True)
            print(f"Checked ClickHouse column authority {event}", flush=True)


if __name__ == "__main__":
    run()
