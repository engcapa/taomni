"""Additional disposable version-only fixture. No external service or access key."""
import hashlib
import json
import os
import re
import secrets
import subprocess
import uuid

TEST = ("orchestration::worker_sessions::tests::object_flows::paths::hosted::"
        "orchestration_native_storage_versioned_public_paths_are_atomic_and_single_use")
NAME = "qa/reports/approved/Q1.json"
RELEASE = b'{"release":{"metrics":{"units":42},"status":{"stable":true}}}'
NEWER = b'{"release":{"metrics":{"units":43},"status":{"stable":false}}}'


def require(valid):
    if not valid:
        raise RuntimeError("Invalid isolated public object fixture")


def metadata(mc, body):
    result = json.loads(mc("stat", NAME).stdout)
    require(result.get("status") == "success" and result.get("size") == len(body))
    version = result.get("versionID") or result.get("versionId")
    tag = result.get("etag", "")
    require(isinstance(version, str) and len(version) == 36 and version == str(uuid.UUID(version, version=4)))
    require(isinstance(tag, str) and re.fullmatch('[0-9a-f]{32}', tag))
    return version, '"' + tag + '"'


def upload(mc, body):
    mc("pipe", "--attr", "Content-Type=application/json", NAME, data=body)
    version, tag = metadata(mc, body)
    require(mc("cat", "--version-id", version, NAME).stdout == body)
    return version, tag


def identity(mc, private, version):
    key = "versions" + secrets.token_hex(6)
    secret = secrets.token_hex(32)
    policy = {
        "Version": "2012-10-17",
        "Statement": [{
            "Effect": "Allow",
            "Action": ["s3:GetObjectVersion"],
            "Resource": ["arn:aws:s3:::reports/approved/Q1.json"],
            "Condition": {"StringEquals": {"s3:versionid": version}},
        }],
    }
    filename = key + ".json"
    (private / filename).write_text(json.dumps(policy))
    mc("admin", "user", "add", "qa", key, secret)
    mc("admin", "policy", "create", "qa", key, "/qa/" + filename)
    mc("admin", "policy", "attach", "qa", key, "--user", key)
    return key, secret


def versioned_cases(mc, private, ca, port):
    require(os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("RUNNER_OS") == "Linux")
    require(os.environ.get("TAOMNI_QA_OBJECT_PATHS") == "versioned-loopback")
    require(1024 < port < 65536)
    mc("version", "enable", "qa/reports")
    contents = {
        "original": RELEASE,
        "duplicates": RELEASE.replace(b'"units":42', b'"units":42,"units":43'),
        "array": RELEASE.replace(b'"units":42', b'"units":[42]'),
        "extra": RELEASE.replace(b'"units":42', b'"units":42,"hidden":22'),
        "incomplete": RELEASE.replace(b'"units":42', b''),
    }
    revisions = {name: upload(mc, body) for name, body in contents.items()}
    latest = upload(mc, NEWER)
    require(len({version for version, _ in [*revisions.values(), latest]}) == len(revisions) + 1)
    readers = {name: identity(mc, private, version) for name, (version, _) in revisions.items()}
    for case in ["historical", "wrong_tag", "forbidden_version", "mismatch",
                 "duplicates", "array", "extra", "incomplete", "after"]:
        name = case if case in contents else "original"
        version, tag = revisions[name]
        raw = contents[name]
        account, credential = readers[name]
        if case == "forbidden_version":
            version, tag = latest
            raw = NEWER
        elif case == "wrong_tag":
            tag = latest[1]
            require(tag != revisions[name][1])
        digest = hashlib.sha256(NEWER if case == "mismatch" else raw).hexdigest()
        pin = dict(provider="minio", region="us-east-1", bucket="reports", prefix="approved/",
                   key="approved/Q1.json", rootSha256=hashlib.sha256(ca).hexdigest(),
                   verify=dict(bytes=len(raw), sha256=digest),
                   paths=dict(versionId=version, etag=tag, select=[
                       dict(name="count", segments=["release", "metrics", "units"], kind="integer"),
                       dict(name="ready", segments=["release", "status", "stable"], kind="boolean"),
                   ]))
        target = dict(engine="s3", id="size_reader", sessionId="feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
                      credentialId="9cb3e4a7-a9f4-4400-88c8-0adb1ec84786", environment="test",
                      classification="public", host="127.0.0.1", port=port, object=pin, principal=account)
        env = dict(os.environ, TAOMNI_ORCH_STORAGE_CATALOG=json.dumps([target]),
                   TAOMNI_QA_OBJECT_MODE=case, TAOMNI_QA_OBJECT_SECRET=credential,
                   TAOMNI_ORCH_STORAGE_CA_PEM=ca.decode("ascii"))
        completed = subprocess.run(
            ["cargo", "test", "--locked", "--lib", TEST, "--", "--exact", "--ignored", "--test-threads=1"],
            env=env, capture_output=True, timeout=240, text=True,
        )
        passed = "test " + TEST + " ... ok"
        require(completed.returncode == 0 and completed.stdout.splitlines().count(passed) == 1)
        require(completed.stdout.count("test result: ok. 1 passed; 0 failed; 0 ignored") == 1)
        require(metadata(mc, NEWER) == latest and mc("cat", NAME).stdout == NEWER)
        require(mc("cat", "--version-id", version, NAME).stdout == raw)
        # Retain only the two exact result lines returned by libtest.
        for line in completed.stdout.splitlines():
            if line == passed or line.startswith("test result: ok. 1 passed; 0 failed; 0 ignored"):
                print(line, flush=True)
        print(f"Verified immutable storage {case}", flush=True)
