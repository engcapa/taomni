"""Trusted Linux runner only. Never install, modify or seed the vendor service."""
import hashlib
import json
import os
import socket
import subprocess
import sys
import tempfile
from pathlib import Path

TEST = "orchestration::worker_sessions::tests::hosted::panwei_cases::orchestration_native_panwei_strict_tls_release_authority_and_exact_backend_cancel"
EVENTS = (
    "columns", "wrong_host", "wrong_leaf", "wrong_ca", "wrong_release",
    "wrong_role", "wrong_database", "wrong_schema", "wrong_table", "wrong_node",
    "wrong_number", "missing_column", "wide", "after",
)
HOST = "catalog.pw.test"
ALIAS = "unlisted.pw.test"


def require(condition):
    if not condition:
        raise SystemExit("PanWeiDB fixture or evidence refused")


def required(name):
    value = os.environ.get("TAOMNI_QA_PANWEI_" + name, "")
    require(value and "\0" not in value)
    return value


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs))
    return obj


def settings():
    require(os.environ.get("GITHUB_ACTIONS") == "true")
    require(os.environ.get("RUNNER_OS") == "Linux" and os.getuid() != 0)
    require(required("DISPOSABLE") == "licensed-loopback")
    require(Path("Cargo.toml").is_file() and Path("tests/fixtures/panweidb-session.py").is_file())
    port = int(required("PORT"))
    require(1024 < port < 65536)
    for host in (HOST, ALIAS):
        answers = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
        require(answers and all(row[4][0] == "127.0.0.1" for row in answers))
    pin = json.loads(required("PIN"), object_pairs_hook=unique)
    require(pin["attributeNumbers"] == [2, 1])
    require(pin["rootSha256"] == hashlib.sha256(required("CA_PEM").encode()).hexdigest())
    require(int(required("WIDE_ROLE_OID")) != pin["roleOid"])
    require(len(required("PASSWORD")) >= 32 and len(required("WIDE_PASSWORD")) >= 32)
    require(required("PASSWORD") != required("WIDE_PASSWORD"))
    return pin, port


def target(pin, port, event):
    pin = dict(pin)
    for label, key in [
        ("wrong_role", "roleOid"), ("wrong_database", "databaseOid"),
        ("wrong_schema", "namespaceOid"), ("wrong_table", "relationOid"),
        ("wrong_node", "fileNode"),
    ]:
        if event == label:
            pin[key] ^= 1
    for label, key in [
        ("wrong_release", "versionSha256"), ("wrong_ca", "rootSha256"),
        ("wrong_leaf", "certificateSha256"),
    ]:
        if event == label:
            pin[key] = hashlib.sha256(pin[key].encode()).hexdigest()
    if event == "wrong_number":
        pin["attributeNumbers"] = [3, 1]
    if event == "wide":
        pin["roleOid"] = int(required("WIDE_ROLE_OID"))
    return {
        "id": "panwei_geometry",
        "sessionId": "feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        "credentialId": "9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
        "host": ALIAS if event == "wrong_host" else HOST, "port": port,
        "engine": "panweidb", "serverMajor": 3, "panwei": pin,
        "database": "geometry", "schema": "approved", "table": "shapes",
        "principal": "pw_reader_wide" if event == "wide" else "pw_reader",
        "columns": ["missing" if event == "missing_column" else "shape_id", "name"],
        "classification": "internal", "environment": "test",
    }


def run():
    pin, port = settings()
    # The integration job builds this libtest binary at the pinned source SHA
    # before injecting secrets. No compilation runs with fixture credentials.
    binary = Path(required("LIBTEST")).resolve(strict=True)
    require(binary.is_file() and os.access(binary, os.X_OK))
    require(binary.name.startswith("taomni_lib-") and binary.parent.name == "deps")
    with binary.open("rb") as stream:
        require(hashlib.file_digest(stream, "sha256").hexdigest() == required("LIBTEST_SHA256"))
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="pw-catalog-") as private:
        for event in EVENTS:
            env = {
                "PATH": "/usr/bin:/bin", "LANG": "C.UTF-8", "HOME": private, "TMPDIR": private,
                "GITHUB_ACTIONS": "true", "RUNNER_OS": "Linux",
                "TAOMNI_QA_PANWEI_DISPOSABLE": "licensed-loopback",
                "TAOMNI_QA_PANWEI_CASE": event,
                "TAOMNI_ORCH_PANWEI_CA_PEM": required("CA_PEM"),
                "TAOMNI_QA_PANWEI_PASSWORD": required("WIDE_PASSWORD" if event == "wide" else "PASSWORD"),
                "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target(pin, port, event)]),
            }
            result = subprocess.run(
                [str(binary), TEST, "--exact", "--ignored", "--show-output", "--test-threads=1"],
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                timeout=120, env=env, text=True,
            )
            success = f"test {TEST} ... ok"
            summary = "test result: ok. 1 passed; 0 failed; 0 ignored"
            cancel = "PanWeiDB original backend cancelled before timeout and fresh pickup revoked on lock"
            lines = result.stdout.splitlines()
            if (result.returncode or lines.count(success) != 1 or
                    sum(line.startswith(summary) for line in lines) != 1 or
                    lines.count(cancel) != int(event == "columns")):
                print(f"PanWeiDB fixture failed at {event}", file=sys.stderr)
                raise SystemExit(1)
            for line in lines:
                if line == success or line == cancel or line.startswith(summary):
                    print(line, flush=True)
            print(f"Checked PanWeiDB column authority {event}", flush=True)


if __name__ == "__main__":
    run()
