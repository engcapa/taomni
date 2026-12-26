"""Disposable TLS-negative fixture. No system trust configuration, remote
destination, or persistent private key. Preview only renders a model; native
must stop the real TLS load. Run only inside the isolated QA app."""
from __future__ import annotations
import http.server
import json
import ssl
import subprocess
import tempfile
import threading
from pathlib import Path

def setup(ctx):
    if ctx.cfg["app"]["mode"] == "browser":
        origin = "https://rejected.invalid"
        ctx.page.context.add_init_script("""try {
          const k='taomni.browser.qa.v1';const s=JSON.parse(localStorage.getItem(k)||'{}');
          s.rejectedTlsOrigin=%s;localStorage.setItem(k,JSON.stringify(s))
        } catch {}""" % json.dumps(origin))
    else:
        # Never put a key in the case directory: it may become an artifact.
        with tempfile.TemporaryDirectory(prefix="taomni-qa-tls-") as tmp:
            cert, key = Path(tmp)/"cert.pem", Path(tmp)/"key.pem"
            subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
                            "-days", "1", "-subj", "/CN=Taomni QA untrusted",
                            "-addext", "subjectAltName=IP:127.0.0.1", "-out", str(cert),
                            "-keyout", str(key)], check=True, capture_output=True, timeout=20)
            tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            tls.load_cert_chain(cert, key)
        class Rejected(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200); self.end_headers()
                self.wfile.write(b"unexpected trusted response")
            def log_message(self, *args):
                pass
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Rejected)
        try:
            server.socket=tls.wrap_socket(server.socket, server_side=True)
            thread=threading.Thread(target=server.serve_forever,daemon=True)
            thread.start()
        except Exception:
            server.server_close()
            raise
        ctx.rejected_tls_server, ctx.rejected_tls_thread = server, thread
        origin="https://127.0.0.1:%d" % server.server_address[1]
    ctx.values.update(rejected_tls_origin=origin,rejected_tls_url=origin+"/check?fixture=64")

def teardown(ctx):
    server = getattr(ctx, "rejected_tls_server", None)
    if server:
        server.shutdown()
        server.server_close()
        ctx.rejected_tls_thread.join(timeout=5)
