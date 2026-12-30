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

TEST = "orchestration::worker_sessions::tests::hosted::sqlserver_cases::orchestration_native_sqlserver_bound_columns_tds_socket_cancel_and_lock"
EVENTS = (
    "columns",
    "wrong_host",
    "wrong_ca",
    "wrong_sid",
    "wrong_server",
    "wrong_broker",
    "wrong_database_id",
    "wrong_release",
    "wrong_table",
    "wrong_object_id",
    "wrong_modified",
    "wrong_type",
    "wrong_nullable",
    "missing_column",
    "wide",
    "inherited",
    "invalid_password",
    "proxy",
    "bad_proxy",
    "after",
)
HOST = "catalog.sq.test"
ALIAS = "unlisted.sq.test"


def require(condition):
    if not condition:
        raise SystemExit("SQL Server fixture or evidence refused")


def required(name):
    value = os.environ.get("TAOMNI_QA_SQLSERVER_" + name, "")
    require(value and "\0" not in value)
    return value


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs))
    return obj


def settings():
    require(os.environ.get("GITHUB_ACTIONS") == "true")
    require(os.environ.get("RUNNER_OS") == "Linux" and os.getuid() != 0)
    require(required("DISPOSABLE") == "isolated-tds")
    require(Path("Cargo.toml").is_file() and Path("tests/fixtures/sqlserver-session.py").is_file())
    port = int(required("PORT"))
    require(port == 1433)
    for host in (HOST, ALIAS):
        answers = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
        require(answers and all(row[4][0] == "127.0.0.1" for row in answers))
    pin = json.loads(required("PIN"), object_pairs_hook=unique)
    require(pin["release"].startswith("16.0.") and pin["serverName"]=="QA-SQL")
    require(pin["columns"]==[{"dataType":"int","maxBytes":4,"nullable":False},{"dataType":"nvarchar","maxBytes":96,"nullable":True}])
    require(pin["databaseId"] >= 5 and pin["objectId"] > 0)
    require(len(pin["rootSha256"])==64)
    sids={pin["loginSidSha256"],required("WIDE_SID_SHA256"),required("INHERITED_SID_SHA256")}
    require(len(sids)==3 and all(len(sid)==64 for sid in sids))
    secrets = {required(k) for k in ("PASSWORD", "WIDE_PASSWORD", "INHERITED_PASSWORD")}
    require(len(secrets)==3 and all(32 <= len(secret) <= 100 and all(33 <= ord(c) <= 126 for c in secret) for secret in secrets))
    return pin, port


def target(pin, port, event):
    pin = {**pin, "columns":[dict(c) for c in pin["columns"]]}
    if event == "wrong_server":
        pin["serverName"] = "another-server"
    if event == "wrong_broker":
        pin["brokerGuid"] = "272b8f3f-041b-414f-a1cf-7a65ef0dc424"
    if event == "wrong_database_id":
        pin["databaseId"] = 6 if pin["databaseId"] == 5 else 5
    if event == "wrong_release":
        pin["release"] = "16.0.1000.1" if pin["release"] != "16.0.1000.1" else "16.0.1000.2"
    if event == "wrong_object_id":
        pin["objectId"] = 25 if pin["objectId"] != 25 else 26
    if event == "wrong_modified":
        pin["modifiedAt"] = "2200-01-01 01:02:03.000"
    if event == "wrong_type":
        pin["columns"][0] = {"dataType":"bigint","maxBytes":8,"nullable":False}
    if event == "wrong_nullable":
        pin["columns"][1]["nullable"] = False
    if event in ("wide","inherited"):
        pin["loginSidSha256"]=required(event.upper()+"_SID_SHA256")
    for label,key in [("wrong_ca","rootSha256"),("wrong_sid","loginSidSha256")]:
        if event == label:
            pin[key] = hashlib.sha256(pin[key].encode()).hexdigest()
    return {
        "id": "sq_geometry",
        "sessionId": "feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        "credentialId": "9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
        "engine": "sqlserver", "environment": "test", "classification": "internal",
        "host": ALIAS if event == "wrong_host" else HOST, "port": port,
        "principal": "sq_reader_" + event if event in ("wide","inherited") else "sq_reader",
        "serverMajor": 16, "database": "sandbox", "schema": "geometry",
        "table": "unapproved" if event=="wrong_table" else "shapes",
        "columns": ["missing" if event == "missing_column" else "shape_id", "name"], "sqlserver": pin,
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
            if b"authorization" in raw.lower() or b"sq_reader" in raw.lower():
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
        env["TAOMNI_QA_SQLSERVER_PROXY"] = str(server.server_address[1])
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield
        finally:
            server.shutdown()
            worker.join(timeout=8)
        require(not worker.is_alive())
        require(server.attempts == 1)


def run():
    pin, port = settings()
    # The integration job builds this libtest binary at the pinned source SHA
    # before injecting secrets. No compilation runs with fixture credentials.
    binary = Path(required("LIBTEST")).resolve(strict=True)
    require(binary.is_file() and os.access(binary, os.X_OK))
    require(binary.name.startswith("taomni_lib-") and binary.parent.name == "deps")
    with binary.open("rb") as stream:
        require(hashlib.file_digest(stream, "sha256").hexdigest() == required("LIBTEST_SHA256"))
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="sq-catalog-") as private:
        for event in EVENTS:
            env = {
                "PATH": "/usr/bin:/bin", "LANG": "C.UTF-8", "HOME": private, "TMPDIR": private,
                "GITHUB_ACTIONS": "true", "RUNNER_OS": "Linux",
                "TAOMNI_QA_SQLSERVER_DISPOSABLE": "isolated-tds",
                "TAOMNI_QA_SQLSERVER_CASE": event,
                "TAOMNI_QA_SQLSERVER_PASSWORD": required(event.upper()+"_PASSWORD" if event in ("wide","inherited") else "PASSWORD"),
                "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target(pin, port, event)]),
            }
            if event not in ("columns","proxy","bad_proxy","invalid_password","after"):
                require(target(pin, port, event)!=target(pin, port, "columns"))
            if event=="invalid_password":
                # Single attempt on an isolated throwaway reader. No retries.
                env["TAOMNI_QA_SQLSERVER_PASSWORD"] = required("PASSWORD") + "_invalid"
            with local_proxy(event,port,env):
                result = subprocess.run(
                    [str(binary), TEST, "--exact", "--ignored", "--show-output", "--test-threads=1"],
                    stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                    timeout=120, env=env, text=True,
                )
            success = f"test {TEST} ... ok"
            summary = "test result: ok. 1 passed; 0 failed; 0 ignored"
            cancel = "SQL Server socket closed without claiming remote termination and fresh pickup revoked on lock"
            lines = result.stdout.splitlines()
            if (result.returncode or lines.count(success) != 1 or
                    sum(line.startswith(summary) for line in lines) != 1 or
                    lines.count(cancel) != int(event == "columns")):
                print(f"SQL Server fixture failed at {event}", file=sys.stderr)
                raise SystemExit(1)
            for line in lines:
                if line == success or line == cancel or line.startswith(summary):
                    print(line, flush=True)
            print(f"Checked SQL Server column authority {event}", flush=True)


if __name__ == "__main__":
    run()
