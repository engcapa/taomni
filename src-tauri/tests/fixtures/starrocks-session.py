"""Trusted Linux runner only. Never install, modify or seed the vendor service."""
import contextlib
import hashlib
import select
import socketserver
import threading
import json
import os
import socket
import subprocess
import sys
import tempfile
from pathlib import Path

TEST = "orchestration::worker_sessions::tests::hosted::starrocks_cases::orchestration_native_starrocks_https_authority_and_disconnect"
EVENTS = (
    "columns",
    "wrong_host",
    "wrong_leaf",
    "wrong_ca",
    "wrong_release",
    "wrong_reader_host",
    "wrong_table",
    "wrong_type",
    "wrong_nullable",
    "missing_column",
    "wide",
    "implicit",
    "proxy",
    "bad_proxy",
    "after",
)
HOST = "catalog.sr.test"
ALIAS = "unlisted.sr.test"


def require(condition):
    if not condition:
        raise SystemExit("StarRocks fixture or evidence refused")


def required(name):
    value = os.environ.get("TAOMNI_QA_STARROCKS_" + name, "")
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
    require(Path("Cargo.toml").is_file() and Path("tests/fixtures/starrocks-session.py").is_file())
    port = int(required("PORT"))
    require(port == 8443)
    for host in (HOST, ALIAS):
        answers = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
        require(answers and all(row[4][0] == "127.0.0.1" for row in answers))
    pin = json.loads(required("PIN"), object_pairs_hook=unique)
    require(pin["sessionPort"] == 9030 and pin["readerHost"] == "127.0.0.1")
    require(pin["columns"] == [{"dataType":"bigint","nullable":False},{"dataType":"varchar","nullable":True}])
    require(pin["rootSha256"] == hashlib.sha256(required("CA_PEM").encode()).hexdigest())
    secrets = {required(k) for k in ("PASSWORD", "WIDE_PASSWORD", "IMPLICIT_PASSWORD")}
    require(len(secrets)==3 and all(len(secret)>=32 for secret in secrets))
    return pin, port


def target(pin, port, event):
    pin = {**pin, "columns":[dict(c) for c in pin["columns"]]}
    if event == "wrong_table":
        pin["tableId"] = "24571" if pin["tableId"] != "24571" else "24572"
    if event == "wrong_reader_host":
        pin["readerHost"] = "192.0.2.1"
    if event == "wrong_release":
        first = "4.1.0 2222222"
        pin["release"] = first if pin["release"] != first else "4.1.0 3333333"
    if event == "wrong_type":
        pin["columns"][0]["dataType"] = "int"
    if event == "wrong_nullable":
        pin["columns"][1]["nullable"] = False
    for label, key in [("wrong_ca", "rootSha256"), ("wrong_leaf", "certificateSha256")]:
        if event == label:
            pin[key] = hashlib.sha256(pin[key].encode()).hexdigest()
    return {
        "id": "sr_geometry",
        "sessionId": "feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        "credentialId": "9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
        "engine": "starrocks", "environment": "test", "classification": "internal",
        "host": ALIAS if event == "wrong_host" else HOST, "port": port,
        "principal": "sr_reader_" + event if event in ("wide","implicit") else "sr_reader",
        "serverMajor": 4, "database": "geometry", "schema": "geometry", "table": "shapes",
        "columns": ["missing" if event == "missing_column" else "shape_id", "name"], "starrocks": pin,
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
            if b"authorization" in raw.lower() or b"sr_reader" in raw.lower():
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
        env["TAOMNI_QA_STARROCKS_PROXY"] = str(server.server_address[1])
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield
        finally:
            server.shutdown()
            worker.join(timeout=8)
        require(not worker.is_alive())
        require(server.attempts == (6 if event=="proxy" else 1))


def run():
    pin, port = settings()
    # The integration job builds this libtest binary at the pinned source SHA
    # before injecting secrets. No compilation runs with fixture credentials.
    binary = Path(required("LIBTEST")).resolve(strict=True)
    require(binary.is_file() and os.access(binary, os.X_OK))
    require(binary.name.startswith("taomni_lib-") and binary.parent.name == "deps")
    with binary.open("rb") as stream:
        require(hashlib.file_digest(stream, "sha256").hexdigest() == required("LIBTEST_SHA256"))
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="sr-catalog-") as private:
        for event in EVENTS:
            env = {
                "PATH": "/usr/bin:/bin", "LANG": "C.UTF-8", "HOME": private, "TMPDIR": private,
                "GITHUB_ACTIONS": "true", "RUNNER_OS": "Linux",
                "TAOMNI_QA_STARROCKS_DISPOSABLE": "isolated-https",
                "TAOMNI_QA_STARROCKS_CASE": event,
                "TAOMNI_ORCH_STARROCKS_CA_PEM": required("CA_PEM"),
                "TAOMNI_QA_STARROCKS_PASSWORD": required(event.upper()+"_PASSWORD" if event in ("wide","implicit") else "PASSWORD"),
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
            cancel = "StarRocks connection closed without claiming server cancellation and fresh pickup revoked on lock"
            lines = result.stdout.splitlines()
            if (result.returncode or lines.count(success) != 1 or
                    sum(line.startswith(summary) for line in lines) != 1 or
                    lines.count(cancel) != int(event == "columns")):
                print(f"StarRocks fixture failed at {event}", file=sys.stderr)
                raise SystemExit(1)
            for line in lines:
                if line == success or line == cancel or line.startswith(summary):
                    print(line, flush=True)
            print(f"Checked StarRocks column authority {event}", flush=True)


if __name__ == "__main__":
    run()
