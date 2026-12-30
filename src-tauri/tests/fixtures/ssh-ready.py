"""Disposable hosted SSH account with access to one public readiness route only."""
import json
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import time

CASE = "orchestration_native_tunnel_releases_one_public_readiness_value"
IMAGE = """FROM ubuntu:24.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install --no-install-recommends -y openssh-server python3-minimal && \\
    rm -rf /var/lib/apt/lists/* && mkdir -p /run/sshd && useradd -M -d / -s /usr/sbin/nologin taomni_preview
COPY sshd_config /etc/ssh/qa_only
COPY readiness.py /opt/qa_readiness.py
COPY start /opt/start
RUN chmod 755 /opt/start
ENTRYPOINT ["/opt/start"]
"""

CONFIG = """Port 2222
HostKey /run/qa_key
UsePAM no
PermitRootLogin no
PasswordAuthentication yes
KbdInteractiveAuthentication no
PubkeyAuthentication no
PermitEmptyPasswords no
PermitUserEnvironment no
AllowUsers taomni_preview
AllowAgentForwarding no
AllowTcpForwarding local
AllowStreamLocalForwarding no
GatewayPorts no
PermitOpen 127.0.0.1:48117
PermitListen none
X11Forwarding no
PermitTTY no
MaxSessions 0
MaxAuthTries 1
"""
START = """#!/bin/sh
set -eu
ssh-keygen -q -t ed25519 -N '' -f /run/qa_key
python3 -I /opt/qa_readiness.py &
exec /usr/sbin/sshd -D -e -f /etc/ssh/qa_only
"""

SERVER = r'''import socket
from pathlib import Path
from time import sleep

request = b"GET /ready HTTP/1.0\r\nHost: 127.0.0.1:48117\r\nConnection: close\r\n\r\n"
up = b"HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 6\r\nConnection: close\r\n\r\nready\n"
waiting = b"HTTP/1.0 503 Service Unavailable\r\nContent-Type: text/plain\r\nContent-Length: 8\r\nConnection: close\r\n\r\nwaiting\n"
with socket.socket() as server:
    server.bind(("127.0.0.1", 48117))
    server.listen(1)
    Path("/run/active").touch()
    while True:
        stream, source = server.accept()
        with stream:
            stream.settimeout(8)
            assert source[0] == "127.0.0.1"
            received = stream.makefile("rb").read(len(request)+1)
            assert received == request
            mode = Path("/run/mode").read_text()
            with open("/run/seen", "a") as out:
                out.write(mode+"\n")
            if mode == "slow":
                sleep(25)
            body = waiting if mode == "waiting" else up
            if mode == "surplus":
                body += b"x"
            if mode == "redirect":
                body = b"HTTP/1.0 302 Found\r\nLocation: /other\r\n\r\n"
            try:
                stream.sendall(body[:12])
                stream.sendall(body[12:])
            except (BrokenPipeError, ConnectionResetError):
                if mode != "slow":
                    raise
'''


def docker(*args, **kwargs):
    return subprocess.run(["docker", *args], text=True, capture_output=True,
                          timeout=300, check=True, **kwargs).stdout.strip()


def exercise(root, name, tag):
    for path, content in [("Dockerfile", IMAGE), ("sshd_config", CONFIG), ("start", START), ("readiness.py", SERVER)]:
        (root / path).write_text(content, encoding="utf-8")
    docker("build", "--tag", tag, str(root))
    docker("run", "--detach", "--name", name, "--publish", "127.0.0.1::2222", tag)
    password = secrets.token_hex(32)
    docker("exec", "--interactive", name, "chpasswd", input=f"taomni_preview:{password}\n")
    for _ in range(120):
        ready = docker("exec", name, "sh", "-c", "if test -f /run/active; then cat /proc/1/comm; fi")
        if ready == "sshd":
            break
        time.sleep(0.2)
    else:
        raise RuntimeError("Dedicated QA service did not start")
    effective = docker("exec", name, "/usr/sbin/sshd", "-T", "-f", "/etc/ssh/qa_only",
                       "-C", "user=taomni_preview,host=localhost,addr=127.0.0.1").splitlines()
    for item in ["allowtcpforwarding local", "maxsessions 0", "permittty no", "allowagentforwarding no",
                 "allowstreamlocalforwarding no", "gatewayports no", "permitopen 127.0.0.1:48117", "permitlisten none"]:
        if item not in effective:
            raise RuntimeError("Missing OpenSSH restriction " + item)
    host, port = docker("port", name, "2222/tcp").rsplit(":", 1)
    if host != "127.0.0.1" or not 1024 < int(port) <= 65535:
        raise RuntimeError("The SSH fixture must be loopback-only")
    fingerprint = docker("exec", name, "ssh-keygen", "-lf", "/run/qa_key.pub").split()[1]
    expected = []
    docker("exec", name, "touch", "/run/seen")
    for mode in ["ready", "waiting", "surplus", "redirect", "host", "stop", "expire", "slow"]:
        docker("exec", "--interactive", name, "sh", "-c", "cat >/run/mode", input=mode)
        pin = dict(hostKeySha256="SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE" if mode == "host" else fingerprint,
                   root="/", health=dict(protocol="http-ready-v1", address="127.0.0.1", port=48117, ttlSecs=30))
        row = dict(id="preview", sessionId="feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
                   credentialId="9cb3e4a7-a9f4-4400-88c8-0adb1ec84786", environment="test", classification="public",
                   host=host, port=int(port), engine="ssh", principal="taomni_preview", ssh=pin)
        env = dict(os.environ, TAOMNI_ORCH_SSH_CATALOG=json.dumps([row]),
                   TAOMNI_QA_HEALTH_MODE=mode, TAOMNI_QA_SSH_PASSWORD=password)
        cmd = ["cargo", "test", "--locked", "--lib", CASE, "--", "--ignored", "--test-threads=1"]
        if mode == "slow":
            with tempfile.TemporaryDirectory(prefix="taomni-qa-ready-") as gate:
                env["TAOMNI_QA_READY_GATE"] = gate
                with subprocess.Popen(cmd, env=env) as child:
                    try:
                        deadline = time.monotonic() + 180
                        while child.poll() is None and time.monotonic() < deadline:
                            if docker("exec", name, "cat", "/run/seen").splitlines() == expected + ["slow"]:
                                (Path(gate) / "received").touch(exist_ok=False)
                                break
                            time.sleep(0.1)
                        if child.wait(timeout=45) != 0 or not (Path(gate) / "received").is_file():
                            raise RuntimeError("Failed to capture cancellation during the remote response")
                    finally:
                        if child.poll() is None:
                            child.kill()
                            child.wait(timeout=10)
        else:
            subprocess.run(cmd, env=env, check=True, timeout=240)
        if mode not in ("stop", "host", "expire"):
            expected.append(mode)
        if docker("exec", name, "cat", "/run/seen").splitlines() != expected:
            raise RuntimeError("Incorrect number of public readiness requests")
        print("Verified one-shot readiness", mode, flush=True)


def main():
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux":
        raise RuntimeError("Requires the isolated hosted Linux QA job")
    name = "taomni-qa-public-health-" + secrets.token_hex(8)
    tag = name + ":temporary"
    try:
        with tempfile.TemporaryDirectory() as root:
            exercise(Path(root), name, tag)
    finally:
        for args in [["rm", "--force", name], ["image", "rm", tag]]:
            subprocess.run(["docker", *args], check=False, capture_output=True, timeout=30)


if __name__ == "__main__":
    main()
