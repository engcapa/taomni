"""Disposable hosted TLS storage fixture. Nothing is sent to a cloud account."""
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile
import threading
import time

from hosted_tls import issue_certificate


IMAGE = "quay.io/minio/minio:RELEASE.2025-09-07T16-13-09Z"
CASE = "orchestration_native_storage_object_size_verification_and_denial"
FIELDS_CASE = "orchestration_native_ordered_json_fields_bind_the_verified_object_and_direct_claim"


def run(root, name):
    db = root / "db"
    db.mkdir()
    issue_certificate(root)
    certs = root / "certs"
    certs.mkdir()
    shutil.copyfile(db / "server.crt", certs / "public.crt")
    shutil.copyfile(db / "server.key", certs / "private.key")
    (certs / "private.key").chmod(0o600)
    ca = (root / "ca.crt").read_bytes()
    shutil.copyfile(root / "ca.crt", certs / "ca.crt")
    policy = {"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::reports/approved/Q1.json"]},
        {"Effect": "Allow", "Action": ["s3:ListBucket"], "Resource": ["arn:aws:s3:::reports"],
         "Condition": {"StringEquals": {"s3:prefix": "public/"}}},
    ]}
    (certs / "reader.json").write_text(json.dumps(policy))
    setup = secrets.token_hex(32)
    reader = secrets.token_hex(32)
    user = "qa" + secrets.token_hex(10)
    admin = "setup" + secrets.token_hex(10)
    env = dict(os.environ, MINIO_ROOT_USER=admin, MINIO_ROOT_PASSWORD=setup)
    subprocess.run([
        "docker", "run", "-d", "--name", name, "--publish", "127.0.0.1::9000",
        "--env", "MINIO_ROOT_USER", "--env", "MINIO_ROOT_PASSWORD", "--env", "MINIO_BROWSER=off",
        "--env", "MINIO_UPDATE=off", "--mount", f"type=bind,source={certs},target=/qa,readonly",
        IMAGE, "server", "--certs-dir", "/qa", "/data",
    ], check=True, timeout=120, env=env, stdout=subprocess.DEVNULL)
    endpoint = subprocess.check_output(["docker", "port", name, "9000/tcp"], timeout=15, text=True).strip()
    if not endpoint.startswith("127.0.0.1:"):
        raise RuntimeError("storage fixture must be bound only to loopback")
    port = int(endpoint.split(":")[1])

    def mc(*args, data=None, restricted=False, check=True):
        key, secret = (user, reader) if restricted else (admin, setup)
        # Keep any admin secrets and raw output out of hosted logs.
        result = subprocess.run(
            ["docker", "exec", "-i", "-e", "MC_HOST_qa", "-e", "SSL_CERT_FILE=/qa/ca.crt", name,
             "mc", "--json", *args], input=data, capture_output=True, timeout=15,
            env=dict(os.environ, MC_HOST_qa=f"https://{key}:{secret}@127.0.0.1:9000"))
        if check and result.returncode != 0:
            raise RuntimeError("MinIO fixture setup failed")
        return result

    for _ in range(60):
        if mc("ls", "qa", check=False).returncode == 0:
            break
        time.sleep(0.25)
    else:
        raise RuntimeError("TLS MinIO startup timed out")
    mc("mb", "qa/reports")
    if os.environ.get("TAOMNI_QA_OBJECT_PATHS") == "versioned-loopback":
        from storage_paths import versioned_cases
        versioned_cases(mc, certs, ca, port)
        return
    mc("pipe", "qa/reports/approved/Q1.json", data=b"test")
    mc("pipe", "qa/reports/approved/private.json", data=b"nope")
    for index in range(11):
        mc("pipe", f"qa/reports/public/daily/report-{index:02}.txt", data=b"z" * (index + 1))
    mc("admin", "user", "add", "qa", user, reader)
    mc("admin", "policy", "create", "qa", "singleobject", "/qa/reader.json")
    mc("admin", "policy", "attach", "qa", "singleobject", "--user", user)
    if mc("cat", "qa/reports/approved/Q1.json", restricted=True).stdout != b"test":
        raise RuntimeError("read role unavailable")
    if mc("pipe", "qa/reports/approved/Q1.json", data=b"nope", restricted=True, check=False).returncode == 0:
        raise RuntimeError("read role can write")
    if mc("cat", "qa/reports/approved/private.json", restricted=True, check=False).returncode == 0:
        raise RuntimeError("read role exceeds its exact key")

    if mc("cat", "qa/reports/public/daily/report-00.txt", restricted=True, check=False).returncode == 0:
        raise RuntimeError("a list-only prefix also grants content reads")

    def scenario(mode, address, body=None):
        pin = dict(provider="minio", region="us-east-1", bucket="reports", prefix="approved/",
                   key="approved/private.json" if mode == "forbidden" else "approved/Q1.json",
                   rootSha256=hashlib.sha256(ca).hexdigest())
        if mode.startswith("fields"):
            if mode == "fields-denied":
                pin["key"] = "approved/private.json"
            pin["fields"] = [dict(name="available_units", kind="integer"), dict(name="ready", kind="boolean")]
            expected = body.replace(b"-2407", b"-2406") if mode == "fields-changed" else body
            pin["verify"] = dict(bytes=len(expected), sha256=hashlib.sha256(expected).hexdigest())
        elif mode.startswith("list"):
            pin.pop("key")
            pin["prefix"] = "approved/" if mode == "list-forbidden" else "public/"
            pin["list"] = dict(maxKeys=9 if mode == "list-limited" else 16, maxPages=2)
        elif mode != "size":
            pin["verify"] = dict(bytes=4, sha256=hashlib.sha256(b"diff" if mode == "mismatch" else b"test").hexdigest())
        target = dict(engine="s3", id="quarter", sessionId="feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
                      credentialId="9cb3e4a7-a9f4-4400-88c8-0adb1ec84786", environment="test",
                      classification="internal", host="127.0.0.1", port=address, object=pin, principal=user)
        child_env = dict(os.environ, TAOMNI_ORCH_STORAGE_CATALOG=json.dumps([target]),
                         TAOMNI_QA_OBJECT_MODE=mode, TAOMNI_QA_OBJECT_SECRET=reader,
                         TAOMNI_ORCH_STORAGE_CA_PEM=ca.decode("ascii"))
        case = FIELDS_CASE if mode.startswith("fields") else CASE
        subprocess.run(["cargo", "test", "--locked", "--lib", case, "--", "--ignored", "--test-threads=1"],
                       env=child_env, check=True, timeout=240)
        print(f"Verified restricted storage {mode}", flush=True)

    for mode in ["size", "match", "mismatch", "forbidden", "list", "list-limited", "list-forbidden"]:
        scenario(mode, port)
    if mc("cat", "qa/reports/approved/Q1.json", restricted=True).stdout != b"test":
        raise RuntimeError("object changed unexpectedly")

    # Keep the original principal and its single approved key. The fixture
    # owner changes the test data between isolated runs. A reader never writes.
    sample = b'{"ready":true,"unrelated":"not_disclosed","available_units":-2407}'
    for mode, body in [
        ("fields", sample), ("fields-changed", sample), ("fields-denied", sample),
        ("fields-missing", b'{"ready":true,"unrelated":0}'),
        ("fields-duplicate", b'{"ready":true,"available_units":1,"available_units":2}'),
    ]:
        mc("pipe", "--attr", "Content-Type=application/json", "qa/reports/approved/Q1.json", data=body)
        scenario(mode, port, body)
        if mc("cat", "qa/reports/approved/Q1.json", restricted=True).stdout != body:
            raise RuntimeError("field review changed the fixture")
    mc("pipe", "qa/reports/approved/Q1.json", data=b"test")

    # A separate listener holds the TLS handshake. Cancellation must close
    # the socket without sending an HTTP request or retrying another route.
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        listener.settimeout(30)
        stopped = threading.Event()

        def drain():
            with listener.accept()[0] as stream:
                stream.settimeout(8)
                if stream.recv(1) != b"\x16":
                    return
                while stream.recv(4096):
                    pass
                stopped.set()

        probe = threading.Thread(target=drain, daemon=True)
        probe.start()
        scenario("cancel", listener.getsockname()[1])
        if not stopped.wait(3):
            raise RuntimeError("cancel did not release the TLS connection")


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux":
        raise SystemExit("hosted Linux QA only")
    name = "taomni-storage-" + secrets.token_hex(8)
    existing = subprocess.run(["docker", "image", "inspect", IMAGE], capture_output=True).returncode == 0
    try:
        with tempfile.TemporaryDirectory(prefix="taomni-objects-") as directory:
            run(Path(directory), name)
    finally:
        subprocess.run(["docker", "rm", "-fv", name], capture_output=True, timeout=30)
        if not existing:
            subprocess.run(["docker", "image", "rm", IMAGE], capture_output=True, timeout=30)
