"""One-use loopback origin for a trusted, ordinary HTTP/3 text GET."""
from __future__ import annotations

import base64
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import threading

from . import chrome_reference
from .monitor import alive, until
from .package import check, target

URL = "https://cdn.jsdelivr.net/npm/is-number@7.0.0/LICENSE"
SHA256 = "35bdd8a44339719441900fb50fbefc5e2dca1ca662cbaed7a687de842c8b70f2"
SIZE = 1091
ATTEMPTS = 6
PLATFORMS = {"linux-x86_64": "linux64", "windows-x86_64": "win64",
             "darwin-x86_64": "mac-x64", "darwin-aarch64": "mac-arm64"}


def page(token, nonce, hold):
    # No remote HTML or script, credentials, redirects, proxy override,
    # certificate exceptions, QUIC forcing, or access to another document.
    markup = """<!doctype html><meta charset=utf-8><title>HTTP/3</title>
<style>body{margin:8%;font:28px sans-serif;color:#16385b;background:#eee8db}
h1{background:#18526a;padding:30px;color:white}</style>
<h1>HTTP/3 network verification</h1><p>Verifying a public text file</p>HOLD
<script nonce="NONCE">
(async () => {
  const url = "TARGET", rows = [];
  for (let index = 0; index < COUNT; index++) {
    const previous = performance.getEntriesByName(url, "resource").length;
    try {
      const reply = await fetch(url, {method:"GET", mode:"cors", credentials:"omit",
        referrerPolicy:"no-referrer", cache:"no-store", redirect:"error",
        integrity:"sha256-INTEGRITY", signal:AbortSignal.timeout(5500)});
      const bytes = await reply.arrayBuffer();
      const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
      const entries = performance.getEntriesByName(url, "resource");
      const entry = entries[previous];
      if (reply.status !== 200 || reply.redirected || reply.url !== url ||
          reply.type !== "cors" || entries.length !== previous + 1 ||
          entry.initiatorType !== "fetch" || entry.transferSize <= 0 ||
          entry.decodedBodySize !== bytes.byteLength || entry.workerStart !== 0 ||
          !["h3","h2","http/1.1"].includes(entry.nextHopProtocol)) {
        rows.push("invalid");
        break;
      }
      rows.push({protocol:entry.nextHopProtocol, status:reply.status, bytes:bytes.byteLength,
        digest:[...hash].map(n=>n.toString(16).padStart(2,"0")).join("")});
      if (entry.nextHopProtocol === "h3") break;
    } catch (_) { rows.push("failed"); }
    await new Promise(resolve => setTimeout(resolve, 650));
  }
  await fetch("TOKEN/result", {method:"POST", credentials:"omit",
    redirect:"error", headers:{"Content-Type":"application/json"}, body:JSON.stringify(rows)});
})();
</script>"""
    return (markup.replace("HOLD", '<img alt="" src="TOKEN/hold">' if hold else "")
            .replace("NONCE", nonce).replace("TARGET", URL).replace("TOKEN", token)
            .replace("COUNT", str(ATTEMPTS))
            .replace("INTEGRITY", base64.b64encode(bytes.fromhex(SHA256)).decode())).encode()


def reduce_rows(rows):
    check(type(rows) is list and 1 <= len(rows) <= ATTEMPTS, "Invalid GET count")
    protocols = []
    for item in rows:
        if item == "failed":
            protocols.append("failed")
            continue
        check(type(item) is dict and set(item) == {"protocol", "status", "bytes", "digest"}
              and type(item["status"]) is int and item["status"] == 200
              and type(item["bytes"]) is int and item["bytes"] == SIZE
              and item["digest"] == SHA256 and item["protocol"] in ("http/1.1", "h2", "h3"),
              "Invalid trusted GET evidence")
        protocols.append(item["protocol"])
    check("h3" not in protocols[:-1], "Unexpected requests after HTTP/3 success")
    return dict(protocols=protocols, passed=protocols[-1] == "h3")


class Origin:
    def __init__(self, *, chrome=False):
        token = "/" + secrets.token_hex(24)
        nonce = secrets.token_hex(16)
        content = page(token, nonce, chrome)
        self.done = threading.Event()
        self.release = threading.Event()
        self.result = None
        self.started = False
        self.lock = threading.Lock()
        owner = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def reply(self, status, body=b""):
                self.send_response(status)
                self.send_header("Cache-Control", "no-store")
                self.send_header("Referrer-Policy", "no-referrer")
                self.send_header("Content-Security-Policy",
                    f"default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; "
                    f"img-src 'self'; connect-src 'self' {URL}; frame-ancestors 'none'; base-uri 'none'")
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                if body:
                    self.wfile.write(body)

            def do_GET(self):
                if self.headers.get("Host") != owner.host:
                    return self.reply(403)
                if chrome and self.path == token + "/hold":
                    owner.release.wait(55)
                    return self.reply(204)
                with owner.lock:
                    if self.path != token or owner.started:
                        return self.reply(404)
                    owner.started = True
                self.reply(200, content)

            def do_POST(self):
                length = self.headers.get("Content-Length", "")
                if (self.headers.get("Host") != owner.host or self.path != token + "/result"
                        or self.headers.get("Origin") != owner.origin
                        or self.headers.get("Content-Type") != "application/json"
                        or "Transfer-Encoding" in self.headers or not length.isdecimal()
                        or len(length) > 4 or not 0 < int(length) <= 2048):
                    return self.reply(403)
                self.connection.settimeout(3)
                raw = self.rfile.read(int(length))
                with owner.lock:
                    if not owner.started or owner.done.is_set():
                        return self.reply(409)
                    owner.result = raw
                    owner.done.set()
                self.reply(204)

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.host = f"127.0.0.1:{self.server.server_port}"
        self.origin = "http://" + self.host
        self.address = self.origin + token
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def read(self):
        check(self.done.wait(45), "Missing browser GET receipt")
        return reduce_rows(json.loads(self.result))

    def close(self):
        self.release.set()
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(4)
        check(not self.thread.is_alive(), "Public comparison listener did not close")


def chrome_environment(source, runtime, home):
    # Preserve OS discovery for the Windows sandbox, never the runner's
    # credentials, managed browser flags, local lab trust or network overrides.
    check(runtime in PLATFORMS, "Unknown reference runtime")
    keys = {"PATH", "LANG", "LC_ALL", "TMPDIR"}
    if runtime == "windows-x86_64":
        keys.update({"SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "TEMP", "TMP", "USERPROFILE", "LOCALAPPDATA",
                     "APPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMW6432", "PROGRAMDATA"})
    env = {k: v for k, v in source.items() if k.upper() in keys}
    env["HOME"] = str(home)
    if runtime.startswith("darwin-"):
        env["CFFIXED_USER_HOME"] = str(home)
    return env


def reference():
    import psutil
    runtime = target()
    browser, proof, policies = chrome_reference.inputs()
    check(proof["platform"] == PLATFORMS[runtime], "Chrome does not match the signed desktop")
    with tempfile.TemporaryDirectory(prefix="trusted-chrome-") as raw:
        folder = Path(raw).resolve(strict=True)
        env = chrome_environment(os.environ, runtime, folder)
        origin = Origin(chrome=True)
        try:
            cmd = [str(browser), "--headless", "--dump-dom", "--no-first-run", "--no-default-browser-check",
                   "--user-data-dir=" + str(folder / "profile"), "--disable-extensions",
                   "--disable-background-networking", "--disable-component-update", "--disable-sync",
                   "--no-proxy-server", origin.address]
            child = subprocess.Popen(cmd, env=env, cwd=folder, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            process = psutil.Process(child.pid)
            try:
                result = origin.read()
                chrome_reference.check_running(process, browser)
                check(chrome_reference.unmanaged() == policies, "Chrome policy changed during the GET")
                children = process.children(recursive=True)
                origin.release.set()
                check(child.wait(timeout=10) == 0, "Reference Chrome failed to retire")
                until(lambda: not any(map(alive, children)), "Reference Chrome retained a child", 8)
                return dict(result, version=proof["version"], executable=proof["executable"],
                            platform=proof["platform"], retired=True)
            finally:
                chrome_reference.retire(child, process)
        finally:
            origin.close()
