"""Disposable Redis 7 server and a key-restricted account for hosted QA only."""
from concurrent.futures import ThreadPoolExecutor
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
import redis_scores


def run_fixture(root, env):
    db = root / "db"
    db.mkdir()
    issue_certificate(root)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = str(listener.getsockname()[1])
    reader = secrets.token_hex(32)
    counter_reader = secrets.token_hex(32)
    hash_reader = secrets.token_hex(32)
    broad_reader = secrets.token_hex(32)
    setup = secrets.token_hex(32)
    hash_setup = secrets.token_hex(32)
    set_setup = secrets.token_hex(32)
    sets = {name: secrets.token_hex(32) for name in ("set_reader", "broad_set_reader", "sibling_set_reader")}
    scores = redis_scores.credentials()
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
{redis_scores.roles(scores)}
user fixture on >{setup} resetkeys ~qa_flags:* ~qa_counts:* -@all +set +info +ping +get
user hash_reader on >{hash_reader} resetkeys %R~public_flags:checkout -@all +acl|whoami +acl|dryrun +info +watch +multi +exec +hstrlen +hget
user broad_hash_reader on >{broad_reader} resetkeys %R~public_flags:checkout -@all +acl|whoami +acl|dryrun +info +watch +multi +exec +hstrlen +hget +hgetall
user set_reader on >{sets["set_reader"]} resetkeys %R~public_set:shipping -@all +acl|whoami +acl|dryrun +info +watch +type +multi +exec +smismember
user broad_set_reader on >{sets["broad_set_reader"]} resetkeys %R~public_set:shipping -@all +acl|whoami +acl|dryrun +info +watch +type +multi +exec +smismember +smembers
user sibling_set_reader on >{sets["sibling_set_reader"]} resetkeys %R~public_set:shipping %R~public_set:shipping:* -@all +acl|whoami +acl|dryrun +info +watch +type +multi +exec +smismember
user set_setup on >{set_setup} resetkeys ~public_set:shipping -@all +del +set +sadd +srem +type +smembers +get
user hash_setup on >{hash_setup} resetkeys ~public_flags:checkout -@all +hset +hget +del +set
user counter_reader on >{counter_reader} resetkeys %R~qa_counts:debt %R~qa_counts:total %R~qa_counts:missing -@all +acl|whoami +acl|dryrun +info +getrange
user flag_reader on >{reader} resetkeys %R~qa_flags:review %R~qa_flags:unused -@all +acl|whoami +acl|dryrun +info +exists +getrange
""")

    def cli(*args, private=False, counters=False, hashing=None, set_role=None, score_role=None):
        name, value = ("flag_reader", reader) if private else ("fixture", setup)
        if counters:
            name, value = "counter_reader", counter_reader
        if hashing == "setup":
            name, value = "hash_setup", hash_setup
        elif hashing == "reader":
            name, value = "hash_reader", hash_reader
        if set_role == "setup":
            name, value = "set_setup", set_setup
        elif set_role == "reader":
            name, value = "set_reader", sets["set_reader"]
        if score_role in scores:
            name, value = score_role, scores[score_role]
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
        check_hashes(root, env, cli, base, pin, hash_reader, broad_reader)
        check_sets(root, env, cli, base, pin, sets)
        redis_scores.check_scores(root, env, cli, base, pin, scores, command_stats)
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


def command_stats(cli):
    raw = cli("INFO", "commandstats")
    stats = {}
    for line in raw.splitlines():
        if not line.startswith("cmdstat_"):
            continue
        action, metrics = line.split(":", 1)
        stats[action[8:]] = int(dict(entry.split("=", 1) for entry in metrics.split(","))["calls"])
    if "get" not in stats:
        raise RuntimeError("missing Redis command counts")
    return stats
def check_hashes(root, env, cli, base, pin, reader, broader):
    """Only the fixture owner has a write credential. The Rust test can request
    a single fixed conflicting change through a local, private signal."""
    key = "public_flags:checkout"
    test = "orchestration_native_redis_hash_flags_bound_fields_and_watch_are_required_for_one_claim"
    setup = lambda *words: cli(*words, hashing="setup")

    counts = lambda: command_stats(cli)

    def change(signal):
        connection, _ = signal.accept()
        with connection:
            connection.settimeout(12)
            if connection.recv(6, socket.MSG_WAITALL) != b"change":
                raise RuntimeError("unexpected transaction synchronization")
            if setup("HSET", key, "preview", "false") != "0":
                raise RuntimeError("the independent fixture update failed")
            connection.sendall(b"ok")

    if not Path(env["TAOMNI_QA_CLI"]).is_file():
        raise RuntimeError("matching CLI is required")
    for command in [("HGET", "public_flags:other", "preview"), ("HGET", key + ":child", "preview"),
                    ("HGETALL", key), ("HMGET", key, "preview"), ("HKEYS", key), ("HSET", key, "preview", "true")]:
        if "NOPERM" not in cli(*command, hashing="reader"):
            raise RuntimeError("the dedicated hash account is too broad")
    for case in ("valid", "denied", "broader_acl", "missing", "empty", "oversized", "trailing",
                 "untyped", "wrong_type", "changed"):
        print(f"Redis public hash case {case}", flush=True)
        if setup("DEL", key) not in {"0", "1"}:
            raise RuntimeError("synthetic key reset failed")
        value = {"empty": "", "oversized": "x" * 2048, "trailing": "false!", "untyped": "null"}.get(case, "false")
        if case == "wrong_type":
            if setup("SET", key, "true") != "OK":
                raise RuntimeError("wrong type fixture failed")
        else:
            words = ["HSET", key, "preview", "true", "not_reviewed", "true"]
            if case != "missing":
                words.extend(["new_cart", value])
            if setup(*words) != ("2" if case == "missing" else "3"):
                raise RuntimeError("cannot populate public feature flags")
        target = dict(base, id="checkout_flags", classification="public",
                      principal="broad_hash_reader" if case == "broader_acl" else "hash_reader",
                      redis=dict(pin, keys=["public_flags:other" if case == "denied" else key], projection="hashFlags",
                                 publicHash=dict(allFieldsPublic=True, fields=["preview", "new_cart"])))
        args = ["cargo", "test", "--locked", "--lib", test, "--", "--ignored", "--test-threads=1"]
        test_env = {**env, "TAOMNI_QA_HASH_CASE": case, "TAOMNI_QA_REDIS_PORT": str(base["port"]),
                    "TAOMNI_QA_REDIS_PASSWORD": broader if case == "broader_acl" else reader,
                    "TAOMNI_ORCH_REDIS_CA_PEM": (root / "ca.crt").read_text(encoding="ascii"),
                    "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target])}
        before = counts()
        if case == "changed":
            with socket.socket(socket.AF_UNIX) as signal:
                path = str(root / "change.sock")
                signal.bind(path)
                signal.listen(1)
                signal.settimeout(90)
                with ThreadPoolExecutor(max_workers=1) as executor:
                    update = executor.submit(change, signal)
                    subprocess.run(args, env={**test_env, "TAOMNI_QA_HASH_CHANGE": path}, check=True, timeout=240)
                    update.result(timeout=15)
        else:
            subprocess.run(args, env=test_env, check=True, timeout=240)
        after = counts()

        def increase(action):
            return after.get(action, 0) - before.get(action, 0)

        reads = {"valid": 4, "untyped": 2}.get(case, 0)
        if increase("hget") != reads or increase("hgetall") or increase("hscan"):
            raise RuntimeError(f"unexpected executed hash command count for {case}")
        if increase("hset") != int(case == "changed") or increase("del"):
            raise RuntimeError("unexpected writer in Worker flow")
        if case == "changed" and not (increase("watch") == 1 and increase("exec") == 1):
            raise RuntimeError("the conflicting update was not watched")
        if case != "wrong_type":
            if setup("HGET", key, "preview") != ("false" if case == "changed" else "true"):
                raise RuntimeError("the selected flag changed")
            if setup("HGET", key, "not_reviewed") != "true":
                raise RuntimeError("an unselected flag changed")
            if case != "missing" and setup("HGET", key, "new_cart") != value:
                raise RuntimeError("the second flag changed")
        print(f"Verified public hash case {case} executed {reads} HGET", flush=True)


def check_sets(root, env, cli, base, pin, credentials):
    """Only these disposable fixture operations have write access. The
    isolated Rust client gets the reader password and a private signal."""
    key = "public_set:shipping"
    test = "orchestration_native_redis_set_members_requires_a_live_set_unchanged_watch_and_one_bound_cli_claim"
    setup = lambda *args: cli(*args, set_role="setup")

    def change(signal, case):
        peer, _ = signal.accept()
        with peer:
            peer.settimeout(12)
            if peer.recv(6, socket.MSG_WAITALL) != b"change":
                raise RuntimeError("invalid conflict signal")
            if case == "removed":
                if setup("DEL", key) != "1":
                    raise RuntimeError("fixture deletion failed")
            else:
                if setup("SADD", key, "express") != "1":
                    raise RuntimeError("fixture change failed")
                if case == "aba" and setup("SREM", key, "express") != "1":
                    raise RuntimeError("fixture ABA change failed")
            peer.sendall(b"ok")

    for command in [("SMEMBERS", key), ("SISMEMBER", key, "pickup"), ("SCARD", key),
                    ("SSCAN", key, "0"), ("SMISMEMBER", key + ":child", "pickup"),
                    ("SMISMEMBER", "public_set:other", "express")]:
        if "NOPERM" not in cli(*command, set_role="reader"):
            raise RuntimeError("the dedicated set reader is too broad")
    for case in ["valid", "no_match", "denied", "broader_acl", "sibling_acl",
                 "missing", "wrong_type", "changed", "aba", "removed"]:
        setup("DEL", key)
        entries = ["not_reviewed"]
        if case != "no_match":
            entries += ["standard", "pickup"]
        if case == "wrong_type":
            if setup("SET", key, "wrong-type") != "OK":
                raise RuntimeError("cannot prepare wrong set type")
        elif case != "missing" and setup("SADD", key, *entries) != str(len(entries)):
            raise RuntimeError("cannot prepare isolated set")
        role = {"broader_acl": "broad_set_reader", "sibling_acl": "sibling_set_reader"}.get(case, "set_reader")
        target = dict(base, id="shipping_methods", classification="public", principal=role,
                      redis=dict(pin, keys=["public_set:other" if case == "denied" else key], projection="setMembers",
                                 publicSet=dict(allMembersPublic=True, members=["standard", "express", "pickup"])))
        args = ["cargo", "test", "--locked", "--lib", test, "--", "--ignored", "--test-threads=1"]
        test_env = {**env, "TAOMNI_QA_SET_CASE": case, "TAOMNI_QA_REDIS_PORT": str(base["port"]),
                    "TAOMNI_QA_REDIS_PASSWORD": credentials[role],
                    "TAOMNI_ORCH_REDIS_CA_PEM": (root / "ca.crt").read_text(encoding="ascii"),
                    "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target])}
        before = command_stats(cli)
        conflict = case in ("changed", "aba", "removed")
        if conflict:
            with socket.socket(socket.AF_UNIX) as signal:
                path = str(root / f"set-{case}.sock")
                signal.bind(path)
                signal.listen(1)
                signal.settimeout(90)
                with ThreadPoolExecutor(max_workers=1) as executor:
                    update = executor.submit(change, signal, case)
                    subprocess.run(args, env={**test_env, "TAOMNI_QA_SET_CHANGE": path}, check=True, timeout=240)
                    update.result(timeout=15)
        else:
            subprocess.run(args, env=test_env, check=True, timeout=240)
        after = command_stats(cli)

        def increase(action):
            return after.get(action, 0) - before.get(action, 0)

        reads = 2 if case in ("valid", "no_match") else 0
        if increase("smismember") != reads or increase("smembers") or increase("sscan") or increase("sismember"):
            raise RuntimeError(f"unexpected set read for {case}")
        if (increase("sadd") != int(case in ("changed", "aba")) or increase("srem") != int(case == "aba")
                or increase("del") != int(case == "removed") or increase("set") or increase("spop")):
            raise RuntimeError("unexpected set mutation")
        if increase("exec") != reads + int(conflict):
            raise RuntimeError("unexpected set transaction count")
        if increase("watch") != reads + int(conflict or case in ("missing", "wrong_type")):
            raise RuntimeError("unexpected WATCH count")
        if case == "changed":
            entries.append("express")
        if case in ("removed", "missing"):
            if setup("TYPE", key) != "none":
                raise RuntimeError("a missing key was recreated")
        elif case == "wrong_type":
            if setup("GET", key) != "wrong-type":
                raise RuntimeError("the wrong type key changed")
        elif sorted(setup("SMEMBERS", key).splitlines()) != sorted(entries):
            raise RuntimeError("a selected or unselected member changed")
        print(f"Verified public set case {case} executed {reads} SMISMEMBER", flush=True)


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux" or os.getuid() == 0:
        raise SystemExit("requires the hosted unprivileged Linux workflow")
    if not all(shutil.which(tool) for tool in ("redis-server", "redis-cli", "openssl")):
        raise SystemExit("missing Redis 7 or OpenSSL")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="taomni-redis-") as directory:
        run_fixture(Path(directory), {k: v for k, v in os.environ.items() if not k.startswith("REDIS")})
