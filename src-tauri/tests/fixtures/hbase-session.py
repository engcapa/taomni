"""Hosted HTTPS transport only. No HBase cluster or production login."""
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import ssl
import subprocess
import tempfile
from threading import Thread

from hosted_tls import issue_certificate

MEDIA = "application/vnd.taomni.hbase-flag.v1"
CASES = ("refused", "redirect", "old-nonce", "other-cell", "extra", "short",
         "enabled", "disabled", "cancel", "locked")
SCOPE = "f2d29a5bd0c0bdff1fff58d978a112183517fa277bbdd30a153cc9bcc1107b57"


class Reader(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass  # Keep credentials, names and request lines out of evidence.

    def do_GET(self):
        server = self.server
        nonce = self.headers.get("X-Taomni-Nonce", "")
        required = {
            "Host": f"127.0.0.1:{server.server_port}",
            "X-Taomni-Scope": SCOPE,
            "Authorization": "Bearer " + server.token,
            "Cache-Control": "no-store",
            "X-Taomni-Nonce": nonce,
            "Connection": "close",
            "Accept": MEDIA,
            "Accept-Encoding": "identity",
        }
        if (not re.fullmatch(r"[0-9a-f]{32}", nonce) or nonce in server.nonces
                or self.path != "/taomni/hbase/v1/flag" or self.request_version != "HTTP/1.1"
                or any(self.headers.get_all(k) != [v] for k, v in required.items())
                or self.headers.get("Content-Length", "0") != "0" or "Transfer-Encoding" in self.headers
                or "Cookie" in self.headers or "Proxy-Authorization" in self.headers):
            server.errors.append("unexpected request")
            self.send_error(400)
            return
        server.nonces.add(nonce)
        scenario = CASES[len(server.completed)]
        self.close_connection = True
        if scenario == "cancel":
            server.ready.touch(exist_ok=False)
            if self.connection.recv(1) != b"":
                raise RuntimeError("expected TLS close")
        else:
            body = f"{nonce} {SCOPE} {int(scenario != 'disabled')}\n".encode("ascii")
            if scenario == "old-nonce":
                body = b"0" * 32 + body[32:]
            if scenario == "other-cell":
                body = body[:33] + b"b" * 64 + body[97:]
            if scenario == "extra":
                body += b"x"
            self.send_response({"redirect": 307, "refused": 403}.get(scenario, 200))
            self.send_header("Connection", "close")
            self.send_header("Content-Type", MEDIA)
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Length", str(len(body)))
            if scenario == "redirect":
                self.send_header("Location", "/unapproved")
            self.end_headers()
            self.wfile.write(body[:-1] if scenario == "short" else body)
        server.completed.append(scenario)


class Fixture(HTTPServer):
    def get_request(self):
        client, address = super().get_request()
        client.settimeout(10)
        return self.tls.wrap_socket(client, server_side=True), address

    def handle_error(self, request, client_address):
        self.errors.append("bad transport or closed connection")

    def finish_request(self, request, client_address):
        if self.first:
            self.first = False
            if request.recv(1) == b"":
                self.before_http = True
            else:
                self.errors.append("credential released before pin verification")
        else:
            super().finish_request(request, client_address)


def run_fixture(root):
    (root / "db").mkdir()
    issue_certificate(root)
    ca = (root / "ca.crt").read_bytes()
    cert = root / "db/server.crt"
    digest = hashlib.sha256(ssl.PEM_cert_to_DER_cert(cert.read_text())).hexdigest()
    with Fixture(("127.0.0.1", 0), Reader) as server:
        server.ready = root / "requested"
        server.token = secrets.token_hex(32)
        server.nonces = set()
        server.first, server.before_http = True, False
        server.completed, server.errors = [], []
        server.tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        server.tls.load_cert_chain(cert, root / "db/server.key")
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            for name, leaf in [("leaf_mismatch_exposes_no_http_request", "d" * 64),
                               ("https_checks_identity_framing_and_cancellation", digest)]:
                target = dict(id="feature_status", engine="hbase", host="127.0.0.1", port=server.server_port,
                              sessionId="feab64e5-9bdb-43ec-b9dd-c92a5154e97f", principal="worker_ro",
                              credentialId="9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
                              environment="test", classification="internal",
                              hbase=dict(serviceId="a" * 32, namespace="qa", table="rollout",
                                         row="builds", family="config", qualifier="active",
                                         rootSha256=hashlib.sha256(ca).hexdigest(), certificateSha256=leaf))
                subprocess.run(
                    ["cargo", "test", "--locked", "--lib", "orchestration_native_hbase_" + name,
                     "--", "--ignored", "--test-threads=1"], timeout=240, check=True,
                    env={**os.environ, "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target]),
                         "TAOMNI_ORCH_HBASE_CA_PEM": ca.decode("ascii"),
                         "TAOMNI_QA_HBASE_TOKEN": server.token, "TAOMNI_QA_HBASE_READY": str(server.ready)})
        finally:
            server.shutdown()
            thread.join(10)
        if (thread.is_alive() or not server.before_http or server.errors
                or tuple(server.completed) != CASES or len(server.nonces) != len(CASES)):
            raise RuntimeError("incomplete HBase TLS receipt")
        print("HBase HTTPS transport only, no live HBase", *server.completed)


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux" or os.getuid() == 0:
        raise SystemExit("Disposable Linux hosted fixture only")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="agent-hbase-") as folder:
        run_fixture(Path(folder).resolve())
