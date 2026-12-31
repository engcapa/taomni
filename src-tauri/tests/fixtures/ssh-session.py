"""Provision loopback-only OpenSSH inside a disposable hosted Linux container."""
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time

CASE = "orchestration_native_independent_ssh_revision_and_sftp_file"
IMAGE = """FROM ubuntu:24.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install --no-install-recommends -y openssh-server git && \\
    rm -rf /var/lib/apt/lists/* && mkdir -p /run/sshd /srv/taomni/example /srv/transfer && \\
    useradd -M -d / -s /bin/sh project_reader && useradd -M -d / -s /bin/sh tree_reader && useradd -M -d / -s /usr/sbin/nologin release_reader
COPY sshd_config /etc/ssh/taomni_config
COPY start check check-tree /usr/local/bin/
RUN chmod 755 /usr/local/bin/start /usr/local/bin/check /usr/local/bin/check-tree
ENTRYPOINT ["/usr/local/bin/start"]
"""
START = """#!/bin/sh
set -eu
ssh-keygen -q -t ed25519 -N '' -f /run/fixture_key
if test "$TAOMNI_QA_SFTP_PUBLIC" = 0; then
    printf 'public release sample' >/srv/transfer/release.bin
    ln -s release.bin /srv/transfer/link.bin
    chmod 444 /srv/transfer/release.bin
fi
cd /srv/taomni/example
git init -q -b main
printf 'example' > sample
git add sample
git -c user.name=QA -c user.email=qa@example.invalid commit -q -m fixture
git rev-parse HEAD >/run/expected_commit
git rev-parse 'HEAD^{tree}' >/run/expected_tree
cp -a /srv/taomni/example /srv/taomni/snapshot
printf 'uncommitted' >/srv/taomni/snapshot/sample
chown -R tree_reader:tree_reader /srv/taomni/snapshot
chmod -R a-w /srv/taomni/snapshot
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
AllowUsers project_reader tree_reader release_reader
DisableForwarding yes
PermitTTY no
MaxAuthTries 1
MaxSessions 1
Subsystem sftp internal-sftp
Match User project_reader
    ForceCommand /usr/local/bin/check
Match User tree_reader
    ForceCommand /usr/local/bin/check-tree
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


def check_publication(name, target, fingerprint, password):
    """Only an isolated, read-only publication root, with one ordinary member."""
    case = "orchestration_native_sftp_public_release_uses_one_verified_snapshot"
    public = "version=2.14.7\nchannel=stable\nstatus=ready\n"
    folder = "/srv/transfer"
    path = folder + "/release.txt"
    effective = docker("exec", name, "/usr/sbin/sshd", "-T", "-f", "/etc/ssh/taomni_config",
                       "-C", "user=release_reader,host=localhost,addr=127.0.0.1")
    required = {"chrootdirectory /srv/transfer", "forcecommand internal-sftp -R -d /",
                "disableforwarding yes", "permittty no", "pubkeyauthentication no"}
    if not required.issubset(set(effective.splitlines())):
        raise RuntimeError("dedicated read-only SFTP restrictions missing")
    if docker("exec", name, "ls", "-A", folder):
        raise RuntimeError("expected an empty dedicated publication root")
    # Keep the link example last. The early interruption pauses only this
    # disposable server. No user SSH keys, public interfaces or live data.
    for mode in ("match", "withdraw", "different", "extra", "size", "modified", "host",
                 "interrupt", "file-mode", "root-mode", "link"):
        text = public + ("extra=1\n" if mode == "extra" else "")
        docker("exec", "--interactive", name, "sh", "-ec",
               "cat > /srv/transfer/release.txt", input=text)
        docker("exec", name, "chmod", "644" if mode == "file-mode" else "444", path)
        docker("exec", name, "chmod", "755" if mode == "root-mode" else "555", folder)
        if mode == "link":
            docker("exec", name, "mv", path, folder + "/other.txt")
            docker("exec", name, "ln", "-s", "other.txt", path)
        if mode == "match":
            if docker("exec", name, "stat", "-c", "%u:%g:%a:%h", path) != "0:0:444:1":
                raise RuntimeError("unexpected release ownership, permissions or links")
            if docker("exec", name, "stat", "-c", "%u:%g:%a", folder) != "0:0:555":
                raise RuntimeError("unexpected publication root")
            docker("exec", "--user", "release_reader", name, "sh", "-ec",
                   "test -r /srv/transfer/release.txt && test ! -w /srv/transfer/release.txt && test ! -w /srv/transfer")
        root_time = int(docker("exec", name, "stat", "-c", "%Y", folder))
        file_time = int(docker("exec", name, "stat", "-c", "%Y", path))
        record = dict(format="release-v1", rootModifiedSeconds=root_time,
                      fileModifiedSeconds=file_time - int(mode == "modified"))
        pin = dict(root="/", fileName="release.txt", bytes=len(text.encode()) + int(mode == "size"),
                   fileSha256=hashlib.sha256(("other" if mode == "different" else text).encode()).hexdigest(),
                   hostKeySha256="SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE" if mode == "host" else fingerprint,
                   publicRelease=record)
        catalog = [{**target, "engine": "sftp", "principal": "release_reader",
                    "classification": "public", "ssh": pin}]
        env = dict(os.environ, TAOMNI_ORCH_SSH_CATALOG=json.dumps(catalog),
                   TAOMNI_QA_PUBLIC_MODE=mode, TAOMNI_QA_SSH_PASSWORD=password)
        if mode == "interrupt":
            docker("pause", name)
        try:
            subprocess.run(["cargo", "test", "--locked", "--lib", case, "--", "--ignored", "--test-threads=1"],
                           env=env, check=True, timeout=240)
        finally:
            if mode == "interrupt":
                docker("unpause", name)
        print("Checked public release", mode, flush=True)


def public_text_runner(name, mode, env, replacement, mtime):
    """Force the change only after the first independent read is complete."""
    case = "orchestration_native_sftp_public_text_requires_two_reads_and_owner_consent"
    args = ["cargo", "test", "--locked", "--lib", case, "--", "--ignored", "--test-threads=1"]
    if not mode.endswith("-second"):
        subprocess.run(args, env=env, check=True, timeout=240)
        return
    with tempfile.TemporaryDirectory(prefix="taomni-qa-text-") as directory:
        gate = Path(directory).resolve()
        env["TAOMNI_QA_TEXT_GATE"] = str(gate)
        process = subprocess.Popen(args, env=env)
        paused = False
        try:
            deadline = time.monotonic() + 210
            while not (gate / "reviewed").is_file():
                if time.monotonic() > deadline or process.poll() is not None:
                    raise RuntimeError("first public text review unavailable")
                time.sleep(0.05)
            member = "/srv/transfer/public.txt"
            if mode == "change-second":
                # Hold name, length, mode and mtime fixed. Require a fresh
                # byte comparison even when all listed metadata matches.
                docker("exec", "--interactive", name, "sh", "-ec",
                       "cat > /srv/transfer/public.txt", input=replacement)
                docker("exec", name, "touch", "-d", f"@{mtime}", member)
            elif mode == "permission-second":
                docker("exec", name, "chmod", "644", member)
            elif mode == "time-second":
                docker("exec", name, "touch", "-d", f"@{mtime - 1}", member)
            elif mode == "interrupt-second":
                docker("pause", name)
                paused = True
            else:
                raise RuntimeError("unrecognized second-read mode")
            (gate / "continue").touch(exist_ok=False)
            if process.wait(timeout=60):
                raise RuntimeError("second-read contract failed")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=10)
            if paused:
                docker("unpause", name)


def check_public_text(name, target, fingerprint, password):
    cli = Path(os.environ["TAOMNI_QA_CLI"])
    if not cli.is_absolute() or cli.name != "taomni-cli" or not os.access(cli, os.X_OK):
        raise RuntimeError("matching Linux CLI required")
    public = "Bulletin for QA <b>read only</b>\n公开说明一\n"
    replacement = public.replace("一", "二")
    assert len(public.encode()) == len(replacement.encode())
    root = "/srv/transfer"
    path = root + "/public.txt"
    effective = docker("exec", name, "/usr/sbin/sshd", "-T", "-f", "/etc/ssh/taomni_config",
                       "-C", "user=release_reader,host=localhost,addr=127.0.0.1")
    required = {"chrootdirectory /srv/transfer", "forcecommand internal-sftp -R -d /",
                "disableforwarding yes", "permittty no", "pubkeyauthentication no"}
    if not required.issubset(set(effective.splitlines())) or docker("exec", name, "ls", "-A", root):
        raise RuntimeError("expected an empty, dedicated read-only chroot")
    for mode in ("match", "withdraw", "withdraw-ready", "different", "control", "size",
                 "modified", "host", "root-mode", "file-mode", "change-second",
                 "permission-second", "time-second", "interrupt-second", "link"):
        text = public + ("\x1b[2J" if mode == "control" else "")
        docker("exec", "--interactive", name, "sh", "-ec",
               "cat > /srv/transfer/public.txt", input=text)
        docker("exec", name, "chmod", "644" if mode == "file-mode" else "444", path)
        docker("exec", name, "chmod", "755" if mode == "root-mode" else "555", root)
        if mode == "link":
            docker("exec", name, "mv", path, root + "/other.txt")
            docker("exec", name, "ln", "-s", "other.txt", path)
        if mode not in ("link", "file-mode", "root-mode"):
            if docker("exec", name, "stat", "-c", "%u:%g:%a:%h", path) != "0:0:444:1":
                raise RuntimeError("unexpected published file")
            if docker("exec", name, "stat", "-c", "%u:%g:%a", root) != "0:0:555":
                raise RuntimeError("unexpected published root")
            if docker("exec", name, "ls", "-A", root) != "public.txt":
                raise RuntimeError("unexpected second member")
            docker("exec", "--user", "release_reader", name, "sh", "-ec",
                   "test -r /srv/transfer/public.txt && test ! -w /srv/transfer/public.txt && test ! -w /srv/transfer")
        root_time = int(docker("exec", name, "stat", "-c", "%Y", root))
        file_time = int(docker("exec", name, "stat", "-c", "%Y", path))
        record = dict(format="public-text-v1", rootModifiedSeconds=root_time,
                      fileModifiedSeconds=file_time - int(mode == "modified"))
        pin = dict(root="/", fileName="public.txt", bytes=len(text.encode()) + int(mode == "size"),
                   fileSha256=hashlib.sha256((replacement if mode == "different" else text).encode()).hexdigest(),
                   hostKeySha256="SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE" if mode == "host" else fingerprint,
                   publicText=record)
        catalog = [{**target, "engine": "sftp", "principal": "release_reader",
                    "classification": "public", "ssh": pin}]
        env = dict(os.environ, TAOMNI_ORCH_SSH_CATALOG=json.dumps(catalog),
                   TAOMNI_QA_TEXT_MODE=mode, TAOMNI_QA_SSH_PASSWORD=password)
        public_text_runner(name, mode, env, replacement, file_time)
        print("Checked isolated public text", mode, flush=True)


def check_runner(root, image, name, publication, public_text):
    check_tree = CHECK.replace("HEAD^{commit}", "HEAD^{tree}").replace("/srv/taomni/example", "/srv/taomni/snapshot")
    for filename, data in [("Dockerfile", IMAGE), ("start", START), ("sshd_config", CONFIG),
                           ("check", CHECK), ("check-tree", check_tree)]:
        (root / filename).write_text(data, encoding="utf-8")
    docker("build", "--tag", image, str(root))
    docker("run", "--detach", "--name", name, "--env", f"TAOMNI_QA_SFTP_PUBLIC={int(publication or public_text)}",
           "--publish", "127.0.0.1::2222", image)
    # A one-time password travels only over standard input. Do not bake it
    # into an image or pass it as a command argument.
    password = secrets.token_hex(32)
    tree_password = secrets.token_hex(32)
    docker("exec", "--interactive", name, "chpasswd",
           input=f"project_reader:{password}\nrelease_reader:{password}\ntree_reader:{tree_password}\n")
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
    if public_text:
        return check_public_text(name, target, fingerprint, password)
    if publication:
        return check_publication(name, target, fingerprint, password)
    sample = b"public release sample"
    tree = docker("exec", name, "cat", "/run/expected_tree")
    if tree == revision or len(tree) != 40:
        raise RuntimeError("missing independent Git tree fixture")
    for engine, modes in [("ssh", ["match", "different", "replaced", "cancel"]),
                          ("tree", ["match", "different", "replaced", "cancel"]),
                          ("sftp", ["match", "different", "link"])]:
        for mode in modes:
            if engine == "ssh":
                expected = "b" * 40 if mode == "different" else revision
                pin = dict(root="/srv/taomni/example", expectedRevision=expected)
                user = "project_reader"
            elif engine == "tree":
                pin = dict(root="/srv/taomni/snapshot", expectedTree=revision if mode == "different" else tree)
                user = "tree_reader"
            else:
                pin = dict(root="/", fileName="link.bin" if mode == "link" else "release.bin", bytes=len(sample),
                           fileSha256=hashlib.sha256(sample if mode == "match" else b"other").hexdigest())
                user = "release_reader"
            pin["hostKeySha256"] = "SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE" if mode == "replaced" else fingerprint
            if mode == "cancel":
                docker("exec", name, "touch", "/run/wait")
            else:
                docker("exec", name, "rm", "-f", "/run/wait")
            catalog = [{**target, "engine": "ssh" if engine == "tree" else engine, "principal": user, "ssh": pin}]
            env = dict(os.environ, TAOMNI_ORCH_SSH_CATALOG=json.dumps(catalog), TAOMNI_QA_SSH_MODE=mode,
                       TAOMNI_QA_SSH_PASSWORD=tree_password if engine == "tree" else password)
            subprocess.run(["cargo", "test", "--locked", "--lib", CASE, "--", "--ignored", "--test-threads=1"],
                           env=env, check=True, timeout=240)
            print("Verified OpenSSH", engine, mode, flush=True)


def main():
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux":
        raise RuntimeError("Only the hosted Linux QA job may provision the disposable service")
    if sys.argv[1:] not in ([], ["--public-release"], ["--public-text"]):
        raise RuntimeError("unrecognized fixture mode")
    name = "taomni-qa-ssh-" + secrets.token_hex(8)
    image = name + ":temporary"
    try:
        with tempfile.TemporaryDirectory() as root:
            check_runner(Path(root), image, name, sys.argv[1:] == ["--public-release"],
                         sys.argv[1:] == ["--public-text"])
    finally:
        for args in [["rm", "--force", name], ["image", "rm", image]]:
            subprocess.run(["docker", *args], check=False, capture_output=True, timeout=30)


if __name__ == "__main__":
    main()
