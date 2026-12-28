"""Provision loopback-only OpenSSH inside a disposable hosted Linux container."""
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import time

CASE = "orchestration_native_independent_ssh_revision_and_sftp_file"
IMAGE = """FROM ubuntu:24.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install --no-install-recommends -y openssh-server git && \\
    rm -rf /var/lib/apt/lists/* && mkdir -p /run/sshd /srv/taomni/example /srv/transfer && \\
    useradd -M -d / -s /bin/sh project_reader && useradd -M -d / -s /usr/sbin/nologin release_reader
COPY sshd_config /etc/ssh/taomni_config
COPY start check /usr/local/bin/
RUN chmod 755 /usr/local/bin/start /usr/local/bin/check
ENTRYPOINT ["/usr/local/bin/start"]
"""
START = """#!/bin/sh
set -eu
ssh-keygen -q -t ed25519 -N '' -f /run/fixture_key
printf 'public release sample' >/srv/transfer/release.bin
ln -s release.bin /srv/transfer/link.bin
chmod 444 /srv/transfer/release.bin
cd /srv/taomni/example
git init -q -b main
printf 'example' > sample
git add sample
git -c user.name=QA -c user.email=qa@example.invalid commit -q -m fixture
git rev-parse HEAD >/run/expected_commit
chown -R project_reader:project_reader /srv/taomni/example
chmod -R a-w /srv/taomni/example
exec /usr/sbin/sshd -D -e -f /etc/ssh/taomni_config
"""
CONFIG = """Port 2222
HostKey /run/fixture_key
UsePAM no
PermitRootLogin no
PasswordAuthentication yes
KbdInteractiveAuthentication no
PubkeyAuthentication no
PermitEmptyPasswords no
PermitUserEnvironment no
AllowUsers project_reader release_reader
DisableForwarding yes
PermitTTY no
MaxAuthTries 1
MaxSessions 1
Subsystem sftp internal-sftp
Match User project_reader
    ForceCommand /usr/local/bin/check
Match User release_reader
    ChrootDirectory /srv/transfer
    ForceCommand internal-sftp -R -d /
"""
# Compare the exact instruction and run only the server-defined operation.
CHECK = """#!/bin/sh
set -eu
expected=$(cat <<'COMMAND'
cd '/srv/taomni/example' && test "$(pwd -P)" = '/srv/taomni/example' && test -d .git && test ! -L .git && exec /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C GIT_DIR=./.git GIT_CONFIG_NOSYSTEM=1 GIT_NO_LAZY_FETCH=1 GIT_OPTIONAL_LOCKS=0 GIT_NO_REPLACE_OBJECTS=1 GIT_ALLOW_PROTOCOL= GIT_TERMINAL_PROMPT=0 /usr/bin/git -c core.hooksPath=/dev/null -c core.fsmonitor=false rev-parse --verify --end-of-options 'HEAD^{commit}'
COMMAND
)
test "$SSH_ORIGINAL_COMMAND" = "$expected"
if test -e /run/wait; then sleep 4; fi
cd /srv/taomni/example
exec /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C GIT_DIR=./.git GIT_CONFIG_NOSYSTEM=1 GIT_NO_LAZY_FETCH=1 GIT_OPTIONAL_LOCKS=0 GIT_NO_REPLACE_OBJECTS=1 GIT_ALLOW_PROTOCOL= GIT_TERMINAL_PROMPT=0 /usr/bin/git -c core.hooksPath=/dev/null -c core.fsmonitor=false rev-parse --verify --end-of-options 'HEAD^{commit}'
"""


def docker(*args, **kwargs):
    return subprocess.run(
        ["docker", *args], check=True, text=True, capture_output=True, timeout=300, **kwargs
    ).stdout.strip()


def check_runner(root, image, name):
    for filename, data in [("Dockerfile", IMAGE), ("start", START), ("sshd_config", CONFIG), ("check", CHECK)]:
        (root / filename).write_text(data, encoding="utf-8")
    docker("build", "--tag", image, str(root))
    docker("run", "--detach", "--name", name, "--publish", "127.0.0.1::2222", image)
    # A one-time password travels only over standard input. Do not bake it
    # into an image or pass it as a command argument.
    password = secrets.token_hex(32)
    docker("exec", "--interactive", name, "chpasswd", input=f"project_reader:{password}\nrelease_reader:{password}\n")
    for _ in range(100):
        if docker("inspect", "--format={{.State.Running}}", name) != "true":
            raise RuntimeError("isolated SSH server stopped")
        if docker("exec", name, "sh", "-c", "cat /proc/1/comm").strip() == "sshd":
            break
        time.sleep(0.15)
    else:
        raise RuntimeError("isolated SSH server unavailable")
    address = docker("port", name, "2222/tcp")
    host, port = address.rsplit(":", 1)
    if host != "127.0.0.1" or not 1024 < int(port) <= 65535:
        raise RuntimeError("expected a loopback-only fixture")
    fingerprint = docker("exec", name, "ssh-keygen", "-lf", "/run/fixture_key.pub").split()[1]
    revision = docker("exec", name, "cat", "/run/expected_commit")
    target = dict(
        id="release", sessionId="feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        credentialId="9cb3e4a7-a9f4-4400-88c8-0adb1ec84786", environment="test",
        classification="internal", host=host, port=int(port),
    )
    sample = b"public release sample"
    for engine, modes in [("ssh", ["match", "different", "replaced", "cancel"]),
                          ("sftp", ["match", "different", "link"])]:
        for mode in modes:
            if engine == "ssh":
                expected = "b" * 40 if mode == "different" else revision
                pin = dict(root="/srv/taomni/example", expectedRevision=expected)
                user = "project_reader"
            else:
                pin = dict(root="/", fileName="link.bin" if mode == "link" else "release.bin", bytes=len(sample),
                           fileSha256=hashlib.sha256(sample if mode == "match" else b"other").hexdigest())
                user = "release_reader"
            pin["hostKeySha256"] = "SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE" if mode == "replaced" else fingerprint
            if mode == "cancel":
                docker("exec", name, "touch", "/run/wait")
            catalog = [{**target, "engine": engine, "principal": user, "ssh": pin}]
            env = dict(os.environ, TAOMNI_ORCH_SSH_CATALOG=json.dumps(catalog), TAOMNI_QA_SSH_MODE=mode,
                       TAOMNI_QA_SSH_PASSWORD=password)
            subprocess.run(["cargo", "test", "--locked", "--lib", CASE, "--", "--ignored", "--test-threads=1"],
                           env=env, check=True, timeout=240)
            print("Verified OpenSSH", engine, mode, flush=True)


def main():
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux":
        raise RuntimeError("Only the hosted Linux QA job may provision the disposable service")
    name = "taomni-qa-ssh-" + secrets.token_hex(8)
    image = name + ":temporary"
    try:
        with tempfile.TemporaryDirectory() as root:
            check_runner(Path(root), image, name)
    finally:
        for args in [["rm", "--force", name], ["image", "rm", image]]:
            subprocess.run(["docker", *args], check=False, capture_output=True, timeout=30)


if __name__ == "__main__":
    main()
