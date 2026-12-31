"""One read-only in-memory HTML file served on the Windows or Linux QA loopback.

The PTY request only keeps the attached SFTP session alive. No command
interpreter, port forwarding, host files or existing accounts are involved.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import posixpath
import socket
import stat
import threading
from typing import Any
from uuid import uuid4

import paramiko

CASE = "TC-BV2-OFFLINE-SFTP-001"
USER = "localviewer"
DIRECTORY = "/reports"
NAME = "offline-review.htm"
REMOTE = DIRECTORY + "/" + NAME
REPORT = (
    b'<!doctype html><meta charset="utf-8">\n'
    b'<h1>Read-only SFTP report</h1>\n'
    b'<p>Shared source, original bytes</p>\n'
)
DIGEST = hashlib.sha256(REPORT).hexdigest()


class _Session(paramiko.ServerInterface):
    def __init__(self, password: str):
        self.password = password

    def get_allowed_auths(self, username):
        return "password"

    def check_auth_password(self, username, password):
        if username == USER and password == self.password:
            return paramiko.AUTH_SUCCESSFUL
        return paramiko.AUTH_FAILED

    def check_channel_request(self, kind, chanid):
        return paramiko.OPEN_SUCCEEDED if kind == "session" else paramiko.OPEN_FAILED_ADMINISTRATIVELY_PROHIBITED

    def check_channel_pty_request(self, channel, term, width, height, pixelwidth, pixelheight, modes):
        return True

    def check_channel_shell_request(self, channel):
        # The terminal is a fixed banner. Input is never interpreted.
        channel.sendall(b"Local read-only SFTP fixture\r\nlocalviewer@qa:/reports$ ")
        return True

    def check_channel_window_change_request(self, channel, width, height, pixelwidth, pixelheight):
        return True


def _attrs(directory: bool):
    result = paramiko.SFTPAttributes()
    result.filename = "reports" if directory else NAME
    result.st_mode = (stat.S_IFDIR | 0o555) if directory else (stat.S_IFREG | 0o444)
    result.st_size = 0 if directory else len(REPORT)
    result.st_uid = result.st_gid = 1000
    result.st_atime = result.st_mtime = 1700000000
    return result


class _Reader(paramiko.SFTPHandle):
    def __init__(self, server: Endpoint):
        super().__init__()
        self.server = server
        self.coverage = bytearray(len(REPORT))
        self.closed = False

    def read(self, offset, length):
        if offset < 0 or length < 0 or self.closed:
            return paramiko.SFTP_FAILURE
        data = REPORT[offset:offset + length]
        if data:
            self.coverage[offset:offset + len(data)] = b"\x01" * len(data)
        return data

    def stat(self):
        return _attrs(False)

    def close(self):
        if not self.closed:
            self.closed = True
            with self.server.changed:
                self.server.complete.append(all(self.coverage))
                self.server.changed.notify_all()
        return paramiko.SFTP_OK


class _Files(paramiko.SFTPServerInterface):
    def __init__(self, session, *, endpoint):
        super().__init__(session)
        self.endpoint = endpoint

    def canonicalize(self, path):
        return posixpath.normpath(posixpath.join(DIRECTORY, path))

    def list_folder(self, path):
        name = self.canonicalize(path)
        if name in {"/", DIRECTORY}:
            return [_attrs(name == "/")]
        return paramiko.SFTP_NO_SUCH_FILE

    def stat(self, path):
        name = self.canonicalize(path)
        if name in {"/", DIRECTORY, REMOTE}:
            return _attrs(name != REMOTE)
        return paramiko.SFTP_NO_SUCH_FILE

    lstat = stat

    def open(self, path, flags, attr):
        if flags & (os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_TRUNC | os.O_APPEND | os.O_EXCL):
            return paramiko.SFTP_PERMISSION_DENIED
        if self.canonicalize(path) != REMOTE:
            return paramiko.SFTP_NO_SUCH_FILE
        with self.endpoint.changed:
            self.endpoint.opens += 1
            self.endpoint.changed.notify_all()
        return _Reader(self.endpoint)


class Endpoint:
    def __init__(self):
        self.password = uuid4().hex
        self.key = paramiko.ECDSAKey.generate()
        self.changed = threading.Condition()
        self.stop = threading.Event()
        self.opens = 0
        self.complete: list[bool] = []
        self.connections: list[paramiko.Transport] = []
        self.workers: list[threading.Thread] = []
        self.listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            self.listener.bind(("127.0.0.1", 0))
            self.port = self.listener.getsockname()[1]
            self.listener.settimeout(0.2)
            self.listener.listen(4)
            self.worker = threading.Thread(target=self._accept, name="html-qa-listener", daemon=True)
            self.worker.start()
        except BaseException:
            self.listener.close()
            raise

    def _accept(self):
        while not self.stop.is_set():
            try:
                peer, address = self.listener.accept()
            except socket.timeout:
                continue
            except OSError:
                return
            if self.stop.is_set() or address[0] != "127.0.0.1" or len(self.workers) >= 16:
                peer.close()
                continue
            transport = paramiko.Transport(peer)
            self.connections.append(transport)
            worker = threading.Thread(target=self._serve, args=(transport,), daemon=True)
            self.workers.append(worker)
            worker.start()

    def _serve(self, transport):
        try:
            transport.add_server_key(self.key)
            transport.set_subsystem_handler("sftp", paramiko.SFTPServer, _Files, endpoint=self)
            transport.start_server(server=_Session(self.password))
            channels = []
            while not self.stop.is_set() and transport.is_active():
                channel = transport.accept(0.2)
                channels = [c for c in channels if not c.closed]
                if channel is not None:
                    channels.append(channel)
        except (EOFError, OSError, paramiko.SSHException):
            # The only durable result is a completed read observed by _Reader.
            return
        finally:
            transport.close()

    def snapshot(self, expected: int | None = None):
        with self.changed:
            # The last SFTP CLOSE can trail publication to the UI. Wait only
            # for that receipt. A duplicate OPEN or a partial read still fails.
            if expected is not None and self.opens == expected:
                self.changed.wait_for(lambda: self.opens != expected or len(self.complete) == expected, timeout=2)
            return {"opens": self.opens, "complete": list(self.complete), "sha256": DIGEST, "size": len(REPORT)}

    def close(self):
        self.stop.set()
        self.listener.close()
        self.worker.join(timeout=5)
        for transport in self.connections:
            transport.close()
        for worker in self.workers:
            worker.join(timeout=5)
        if self.worker.is_alive() or any(worker.is_alive() for worker in self.workers):
            raise RuntimeError("The isolated SFTP fixture did not stop")


def setup(ctx: Any) -> None:
    if ctx.case_id != CASE or ctx.cfg["app"]["mode"] != "native":
        raise ValueError("This fixture requires the dedicated native SFTP report case")
    endpoint = Endpoint()
    ctx._html_sftp = endpoint
    ctx.values.update(html_sftp_url=f"ssh://{USER}@127.0.0.1:{endpoint.port}",
                      html_sftp_password=endpoint.password, html_sftp_sha=DIGEST)


def teardown(ctx: Any) -> None:
    endpoint = getattr(ctx, "_html_sftp", None)
    if endpoint is None:
        return
    try:
        endpoint.close()
    finally:
        ctx.values.pop("html_sftp_password", None)
        del ctx._html_sftp
    (Path(ctx.case_dir) / "sftp-report-receipt.json").write_text(
        json.dumps({**endpoint.snapshot(), "stopped": True}, sort_keys=True), encoding="utf-8")


def assert_reads(ctx: Any, count: int) -> str:
    from ..steps import StepError
    if type(count) is not int or count not in (1, 2) or ctx.case_dir.name != CASE:
        raise StepError("Expected an exact report download count in the native SFTP case")
    endpoint = getattr(ctx.fixture_context, "_html_sftp", None)
    if endpoint is None or endpoint.stop.is_set():
        raise StepError("Missing active loopback SFTP endpoint")
    snapshot = endpoint.snapshot(count)
    with (ctx.case_dir / "sftp-report-reads.jsonl").open("a", encoding="utf-8") as out:
        out.write(json.dumps(snapshot, sort_keys=True) + "\n")
    if snapshot["opens"] != count or snapshot["complete"] != [True] * count:
        raise StepError(f"Expected {count} complete SFTP reads, saw {snapshot}")
    return f"Observed {count} complete report downloads from the fixture"
