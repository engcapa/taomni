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

TEST = "orchestration::worker_sessions::tests::hosted::oracle_cases::orchestration_native_oracle_bound_metadata_https_tcps_cancel_and_lock"
EVENTS = [
    "columns",
    "wrong_host",
    "wrong_ca",
    "wrong_leaf",
    "wrong_service",
    "wrong_role",
    "wrong_pdb",
    "wrong_release",
    "changed_table",
    "changed_type",
    "changed_nullable",
    "changed_order",
    "changed_user",
    "changed_object",
    "changed_stamp",
    "proxy",
    "bad_proxy",
    "after"
]
HOST = "catalog.or.test"
ALIAS = "unlisted.or.test"


def require(condition):
    if not condition:
        raise SystemExit("Oracle fixture or evidence refused")


def required(name):
    value = os.environ.get("TAOMNI_QA_ORACLE_" + name, "")
    require(value and "\0" not in value)
    return value


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs))
    return obj


def settings():
    require(os.environ.get("GITHUB_ACTIONS") == "true")
    require(os.environ.get("RUNNER_OS") == "Linux" and os.getuid() != 0)
    require(required("DISPOSABLE") == "isolated-tcps")
    require(Path("Cargo.toml").is_file() and Path("tests/fixtures/oracle-session.py").is_file())
    port = int(required("PORT"))
    require(port == 9443)
    for host in (HOST, ALIAS):
        answers = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
        require(answers and all(row[4][0] == "127.0.0.1" for row in answers))
    pin = json.loads(required("PIN"), object_pairs_hook=unique)
    require(pin["release"].startswith("19.") and pin["sessionPort"]==2484)
    require(pin["columns"]==[{"dataType":"number","maxBytes":22,"precision":9,"nullable":False},
                             {"dataType":"varchar2","maxBytes":48,"precision":0,"nullable":True}])
    require(hashlib.sha256(required("TOKEN").encode()).hexdigest()==pin["tokenSha256"])
    require(hashlib.sha256(required("CA_PEM").encode()).hexdigest()==pin["rootSha256"])
    return pin, port


def target(pin, port, event):
    pin={**pin,"columns":[dict(c) for c in pin["columns"]]}
    if event=="wrong_service":
        pin["serviceId"]="32bf48c1-0caf-48c9-9d44-e74e543ea512"
    if event=="wrong_leaf":
        pin["certificateSha256"]="4"*64
    if event=="wrong_pdb":
        pin["pdbName"]="different"
    if event=="wrong_release":
        pin["release"]="19.24.0.0.0" if pin["release"]!="19.24.0.0.0" else "19.27.0.0.0"
    if event=="changed_type":
        pin["columns"][0]["precision"]=12
    if event=="changed_nullable":
        pin["columns"][0]["nullable"]=True
    if event=="changed_user":
        pin["userId"]=max(pin["ownerId"],pin["userId"])+1
    if event=="changed_object":
        pin["objectId"]+=1
    if event=="changed_stamp":
        pin["lastDdlAt"]="2099-01-01 00:00:00"
    return {
        "id":"or_geometry","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        "credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
        "engine":"oracle","environment":"test","classification":"internal",
        "host":ALIAS if event=="wrong_host" else HOST,"port":port,
        "principal":"or_other" if event=="wrong_role" else "or_reader",
        "serverMajor":19,"database":"sandbox","schema":"geometry",
        "table":"unapproved" if event=="changed_table" else "shapes",
        "columns":["name","shape_id"] if event=="changed_order" else ["shape_id","name"],
        "oracle":pin,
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
            if b"authorization" in raw.lower() or b"or_reader" in raw.lower():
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
        env["TAOMNI_QA_ORACLE_PROXY"] = str(server.server_address[1])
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
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="or-catalog-") as private:
        for event in EVENTS:
            env = {
                "PATH": "/usr/bin:/bin", "LANG": "C.UTF-8", "HOME": private, "TMPDIR": private,
                "GITHUB_ACTIONS": "true", "RUNNER_OS": "Linux",
                "TAOMNI_QA_ORACLE_DISPOSABLE": "isolated-tcps",
                "TAOMNI_QA_ORACLE_CASE": event,
                "TAOMNI_QA_ORACLE_TOKEN": required("TOKEN"),
                "TAOMNI_ORCH_ORACLE_CA_PEM": required("CA_PEM") + (" " if event=="wrong_ca" else ""),
                "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target(pin, port, event)]),
            }
            if event not in ("columns","proxy","bad_proxy","wrong_ca","after"):
                require(target(pin, port, event)!=target(pin, port, "columns"))
            with local_proxy(event,port,env):
                result = subprocess.run(
                    [str(binary), TEST, "--exact", "--ignored", "--show-output", "--test-threads=1"],
                    stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                    timeout=120, env=env, text=True,
                )
            success = f"test {TEST} ... ok"
            summary = "test result: ok. 1 passed; 0 failed; 0 ignored"
            cancel = "Oracle desktop cancelled without claiming remote termination and fresh pickup revoked on lock"
            lines = result.stdout.splitlines()
            if (result.returncode or lines.count(success) != 1 or
                    sum(line.startswith(summary) for line in lines) != 1 or
                    lines.count(cancel) != int(event == "columns")):
                print(f"Oracle fixture failed at {event}", file=sys.stderr)
                raise SystemExit(1)
            for line in lines:
                if line == success or line == cancel or line.startswith(summary):
                    print(line, flush=True)
            print(f"Checked Oracle column authority {event}", flush=True)


if __name__ == "__main__":
    run()
