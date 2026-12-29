"""Disposable Redis 7 server and a key-restricted account for hosted QA only."""
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile
import time

from hosted_tls import issue_certificate


def run_fixture(root, env):
    db = root / "db"
    db.mkdir()
    issue_certificate(root)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = str(listener.getsockname()[1])
    reader = secrets.token_hex(32)
    counter_reader = secrets.token_hex(32)
    setup = secrets.token_hex(32)
    config = root / "test.conf"
    config.write_text(f"""
bind 127.0.0.1
port 0
tls-port {port}
tls-cert-file "{db}/server.crt"
tls-key-file "{db}/server.key"
tls-ca-cert-file "{root}/ca.crt"
tls-auth-clients no
dir "{db}"
logfile "{root}/server.log"
daemonize no
save ""
appendonly no
user default off resetkeys -@all
user fixture on >{setup} resetkeys ~qa_flags:* ~qa_counts:* -@all +set +info +ping +get
user counter_reader on >{counter_reader} resetkeys %R~qa_counts:debt %R~qa_counts:total %R~qa_counts:missing -@all +acl|whoami +acl|dryrun +info +getrange
user flag_reader on >{reader} resetkeys %R~qa_flags:review %R~qa_flags:unused -@all +acl|whoami +acl|dryrun +info +exists +getrange
""")

    def cli(*args, private=False, counters=False):
        name, value = ("flag_reader", reader) if private else ("fixture", setup)
        if counters:
            name, value = "counter_reader", counter_reader
        result = subprocess.run(
            ["redis-cli", "-h", "127.0.0.1", "-p", port, "--tls", "--cacert", root / "ca.crt",
             "--user", name, "--raw", *args],
            env={**env, "REDISCLI_AUTH": value}, capture_output=True, text=True, timeout=5)
        return result.stdout.strip()

    process = subprocess.Popen(["redis-server", config], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(150):
            if process.poll() is not None:
                raise RuntimeError("Redis exited before the TLS fixture was ready")
            if cli("PING") == "PONG":
                break
            time.sleep(0.2)
        else:
            raise RuntimeError("Redis startup timed out")
        if cli("SET", "qa_flags:review", "false") != "OK":
            raise RuntimeError("cannot prepare synthetic Redis flag")
        info = dict(s.split(":", 1) for s in cli("INFO", "SERVER").splitlines() if ":" in s)
        version = info["redis_version"]
        if not version.startswith("7."):
            raise RuntimeError("the selected Redis fixture requires version 7")
        for denied in [("SET", "qa_flags:review", "true"), ("GETRANGE", "qa_flags:other", "0", "5"),
                       ("EXISTS", "qa_flags:review:child"), ("GET", "qa_flags:review")]:
            if "NOPERM" not in cli(*denied, private=True):
                raise RuntimeError("expected Redis ACL denial")
        print(f"Redis {version} TLS denied writes, full GET and out-of-scope keys", flush=True)
        ca = (root / "ca.crt").read_bytes()
        base = dict(engine="redis", sessionId="feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
                    credentialId="9cb3e4a7-a9f4-4400-88c8-0adb1ec84786", environment="test",
                    classification="internal", host="127.0.0.1", port=int(port), serverMajor=7, principal="flag_reader")
        pin = dict(serverVersion=version, databaseIndex=0, runId=info["run_id"], rootSha256=hashlib.sha256(ca).hexdigest())
        targets = [
            dict(base, id="keys", redis=dict(pin, projection="keys", keys=["qa_flags:review", "qa_flags:unused"])),
            dict(base, id="flag", redis=dict(pin, projection="boolean", keys=["qa_flags:review"])),
        ]
        subprocess.run(["cargo", "test", "--locked", "--lib", "orchestration_native_redis_acl_exact_keys_and_typed_flag",
                        "--", "--ignored", "--test-threads=1"], env={
                            **env, "TAOMNI_QA_REDIS_PASSWORD": reader, "TAOMNI_QA_REDIS_PORT": port,
                            "TAOMNI_ORCH_REDIS_CA_PEM": ca.decode("ascii"),
                            "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps(targets),
                        }, check=True, timeout=240)
        if cli("SET", "qa_counts:debt", "-9223372036854775808") != "OK":
            raise RuntimeError("cannot prepare the reviewed counter")
        for denied in [("GETRANGE", "qa_counts:other", "0", "20"), ("GET", "qa_counts:debt"),
                       ("GETRANGE", "qa_counts:debt:extra", "0", "20")]:
            if "NOPERM" not in cli(*denied, counters=True):
                raise RuntimeError("unexpected Redis counter access")
        cases = {
            "valid": "9223372036854775807", "denied": "1", "missing": "2",
            "prefix": "-9223372036854775808x", "negative_zero": "-0",
            "overflow": "9223372036854775808", "empty": "",
        }
        for case, value in cases.items():
            print(f"Redis counter case {case}", flush=True)
            if cli("SET", "qa_counts:total", value) != "OK":
                raise RuntimeError("cannot prepare the final counter")
            last = {"missing": "missing", "denied": "other"}.get(case, "total")
            counters = dict(base, id="counters", principal="counter_reader",
                            redis=dict(pin, projection="counters", keys=["qa_counts:debt", f"qa_counts:{last}"]))
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_redis_counter_group_requires_all_exact_values_and_exclusive_authority",
                            "--", "--ignored", "--test-threads=1"], env={
                                **env, "TAOMNI_QA_REDIS_PASSWORD": counter_reader, "TAOMNI_QA_REDIS_PORT": port,
                                "TAOMNI_QA_COUNTER_CASE": case, "TAOMNI_ORCH_REDIS_CA_PEM": ca.decode("ascii"),
                                "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([counters]),
                            }, check=True, timeout=240)
            if cli("GET", "qa_counts:debt") != "-9223372036854775808" or cli("GET", "qa_counts:total") != value:
                raise RuntimeError("a counter changed during the reviewed read")
        if cli("GET", "qa_flags:review") != "false":
            raise RuntimeError("the Redis fixture changed during read-only operations")
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)
                raise
        if process.returncode != 0:
            raise RuntimeError("Redis fixture did not exit cleanly")


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux" or os.getuid() == 0:
        raise SystemExit("requires the hosted unprivileged Linux workflow")
    if not all(shutil.which(tool) for tool in ("redis-server", "redis-cli", "openssl")):
        raise SystemExit("missing Redis 7 or OpenSSL")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="taomni-redis-") as directory:
        run_fixture(Path(directory), {k: v for k, v in os.environ.items() if not k.startswith("REDIS")})
