"""Controlled browser origin, search echo and system-URL recorder for browser QA.

Native mode serves a loopback HTTP origin with deterministic pages and records
every request (method, path, query, headers, connection close) so cases can
prove navigation, zero-request restore and download traffic.  Browser mode seeds
the browser-mode stub with the same origin/pages and never claims native
network or WebView evidence.

Both modes receive a ``$BROWSER`` recorder script pointing at a per-case log so
explicit system-browser opens can be observed and the host environment restored
on teardown.
"""
from __future__ import annotations

import hashlib
import json
import os
import socket
import stat
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit
from uuid import uuid4

from . import platform_workspace_root

DOWNLOAD_BYTES = (b"taomni-browser-download-" + bytes(range(64)) * 16) * 8
DOWNLOAD_SHA256 = hashlib.sha256(DOWNLOAD_BYTES).hexdigest()

PAGES = {
    "/": ("Browser QA Home", "Browser QA Home", "browser-site-home"),
    "/a": ("Page A", "Page A", "browser-site-page-a"),
    "/b": ("Page B", "Page B", "browser-site-page-b"),
    "/docs": ("Docs", "Docs", "browser-site-docs"),
    "/form": ("Form Page", "Form Page", "browser-site-form"),
    "/popup": ("Popup Page", "Popup Page", "browser-site-popup"),
    "/isolation": ("Isolation Probe", "Isolation Probe", "browser-site-isolation"),
    "/error": ("Server Error", "Server Error Page", "browser-site-error"),
    "/title-late": ("Lazy Title", "Late Title", "browser-site-title"),
    "/history": ("History Page", "History Step 1", "browser-site-history"),
    "/cookies": ("Cookie Page", "Cookie Page", "browser-site-cookies"),
    "/permissions": ("Permissions Blocked", "Permissions Blocked", "browser-site-permissions"),
}

ANCHORS = {
    "/a": '<a data-testid="browser-site-link-b" href="/b">Go to B</a>',
    "/b": '<a data-testid="browser-site-link-a" href="/a">Go to A</a>',
    "/": (
        '<a data-testid="browser-site-link-a" href="/a">Page A</a>'
        '<a data-testid="browser-site-link-b" href="/b">Page B</a>'
        '<a data-testid="browser-site-link-download" href="/download" download>Download file</a>'
        '<a data-testid="browser-site-link-popup" href="/b" target="_blank">Open B in new tab</a>'
        '<a data-testid="browser-site-link-external" href="https://qa-external.invalid/EXT">External</a>'
    ),
}


def page(path: str, origin: str, nonce: str) -> str:
    # Paths not in PAGES may still carry a query string.
    route = urlsplit(path).path
    title, heading, testid = PAGES.get(route, ("Browser QA", "Browser QA", "browser-site-generic"))
    anchors = ANCHORS.get(route, "")
    extra = ""
    script = ""
    if route == "/search":
        query = parse_qs(urlsplit(path).query).get("q", [""])[0]
        title, heading, testid = "Search Result", "Search Result", "browser-site-search"
        extra = f'<p data-testid="browser-site-search-echo">{query}</p>'
    elif route == "/redirect":
        return ""
    elif route == "/title-late":
        script = "setTimeout(()=>{document.title='Late Title'},450);"
    elif route == "/history":
        script = (
            "setTimeout(()=>{history.pushState({step:2},'', '/history/step2');"
            "document.querySelector('[data-testid=browser-site-heading]').textContent='History Step 2';},200);"
        )
    elif route == "/popup":
        script = "setTimeout(()=>window.open('/b','_blank'),300);"
    elif route == "/isolation":
        script = (
            ";(async()=>{const checks={tauri:typeof window.__TAURI_INTERNALS__!=='undefined',"
            "ipc:typeof window.ipc!=='undefined',"
            "parent:(()=>{if(parent===window)return false;try{return parent.document.title!==undefined}catch(_){return false}})()};"
            "const ok=!checks.tauri&&!checks.ipc&&!checks.parent;"
            "document.title=ok?'Isolation OK':'Isolation Failed';"
            "document.querySelector('[data-testid=browser-site-isolation-result]').textContent=JSON.stringify(checks);"
            "try{await fetch('/isolation-report?nonce='+encodeURIComponent(" + json.dumps(nonce) + ")+'&ok='+ok)}catch(_){}})();"
        )
    elif route == "/permissions":
        script = (
            ";(async()=>{let geo='unsupported',media='unsupported';"
            "if(navigator.geolocation){geo=await new Promise(r=>{const t=setTimeout(()=>r('timeout'),1800);"
            "navigator.geolocation.getCurrentPosition(()=>{clearTimeout(t);r('allowed')},()=>{clearTimeout(t);r('denied')},{timeout:1500})})}"
            "if(navigator.mediaDevices&&navigator.mediaDevices.getUserMedia){try{const s=await navigator.mediaDevices.getUserMedia({audio:true});"
            "s.getTracks().forEach(t=>t.stop());media='allowed'}catch(_){media='denied'}}"
            "document.title='Permissions Blocked';"
            "document.querySelector('[data-testid=\"browser-site-permissions-result\"]').textContent='geo='+geo+' media='+media;"
            "try{await fetch('/permission-report?nonce='+encodeURIComponent(" + json.dumps(nonce) + ")+'&geo='+geo+'&media='+media)}catch(_){}})();"
        )
    elif route == "/cookies":
        script = (
            "document.cookie='browser_qa_cookie=" + nonce + "; path=/; max-age=3600';"
            "fetch('/cookie-report?nonce='+encodeURIComponent(" + json.dumps(nonce) + ")+'&cookie='+encodeURIComponent(document.cookie.includes('browser_qa_cookie')?'present':'absent')).catch(()=>{});"
        )
    return f"""<!doctype html><html><head><meta charset="utf-8"><title>{title}</title>
<style>body{{font:16px sans-serif;margin:24px}} a{{display:block;margin:8px 0}}</style></head>
<body data-testid="{testid}"><h1 data-testid="browser-site-heading">{heading}</h1>
{anchors}{extra}<div data-testid="browser-site-isolation-result"></div><div data-testid="browser-site-permissions-result"></div>
<script>window.__BROWSER_QA_NONCE={json.dumps(nonce)};{script}</script></body></html>"""


class Servers:
    def __init__(self, directory: Path, nonce: str):
        self.directory, self.nonce = directory, nonce
        self.log = directory / "browser-site.jsonl"
        self.log.write_text("", encoding="utf-8")
        self.lock, self.stopping = threading.Lock(), threading.Event()
        self.server = None
        self.thread = None
        self.connections: set[socket.socket] = set()
        owner = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_):
                pass

            def emit(self, event: str, **fields):
                owner.record(event, method=self.command, path=urlsplit(self.path).path,
                             query=urlsplit(self.path).query, **fields)

            def _write(self, status: int, body: bytes, content_type: str, headers: dict[str, str] | None = None):
                self.send_response(status)
                self.send_header("Content-Type", content_type)
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Cache-Control", "no-store")
                for key, value in (headers or {}).items():
                    self.send_header(key, value)
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(body)
                self.close_connection = True

            def do_HEAD(self):
                self.do_GET()

            def do_GET(self):
                target = urlsplit(self.path)
                self.emit("request", headers={
                    "cookie": bool(self.headers.get("Cookie")),
                    "user-agent": self.headers.get("User-Agent", ""),
                    "authorization": bool(self.headers.get("Authorization")),
                })
                with owner.lock:
                    owner.connections.add(self.connection)
                try:
                    if target.path == "/redirect":
                        self.send_response(302)
                        self.send_header("Location", "/b")
                        self.send_header("Content-Length", "0")
                        self.send_header("Connection", "close")
                        self.end_headers()
                        self.close_connection = True
                        self.emit("redirect", location="/b")
                        return
                    if target.path == "/slow":
                        time.sleep(2.5)
                        self._write(200, b"<html><head><title>Slow Page</title></head><body><h1>Slow Page</h1></body></html>", "text/html; charset=utf-8")
                        return
                    if target.path == "/error":
                        self._write(500, b"<html><head><title>Server Error</title></head><body><h1>Server Error Page</h1></body></html>", "text/html; charset=utf-8")
                        return
                    if target.path == "/download":
                        self._write(200, DOWNLOAD_BYTES, "application/octet-stream", {
                            "Content-Disposition": 'attachment; filename="browser-qa.bin"',
                            "ETag": '"browser-qa-v1"',
                        })
                        self.emit("download", size=len(DOWNLOAD_BYTES), sha256=DOWNLOAD_SHA256)
                        return
                    if target.path.startswith("/download/range"):
                        self._range_download()
                        return
                    if target.path == "/logo.png":
                        self._write(200, PNG, "image/png")
                        return
                    if target.path in ("/isolation-report", "/cookie-report", "/permission-report"):
                        self._write(200, b"ok", "text/plain")
                        return
                    if target.path == "/search":
                        self._write(200, page(self.path, owner.origin, owner.nonce).encode(), "text/html; charset=utf-8")
                        return
                    body = page(self.path, owner.origin, owner.nonce).encode()
                    self._write(200, body, "text/html; charset=utf-8")
                    self.emit("completed", bytes=len(body))
                except (OSError, BrokenPipeError):
                    self.emit("cancelled")
                finally:
                    with owner.lock:
                        owner.connections.discard(self.connection)

            def _range_download(self):
                match = None
                header = self.headers.get("Range", "")
                etag = self.headers.get("If-Range", "")
                data = DOWNLOAD_BYTES
                if header.startswith("bytes=") and header[6:].endswith("-"):
                    try:
                        start = int(header[6:-1])
                        if 0 <= start < len(data) and (not etag or etag == '"browser-qa-v1"'):
                            match = start
                    except ValueError:
                        match = None
                if match is None:
                    if header:
                        self.emit("range-rejected", header=header, if_range=etag)
                    self._write(200, data, "application/octet-stream", {
                        "Content-Disposition": 'attachment; filename="browser-qa.bin"',
                        "ETag": '"browser-qa-v1"',
                    })
                    return
                part = data[match:]
                self.emit("range-served", start=match, total=len(data))
                self._write(206, part, "application/octet-stream", {
                    "Content-Disposition": 'attachment; filename="browser-qa.bin"',
                    "ETag": '"browser-qa-v1"',
                    "Content-Range": f"bytes {match}-{len(data) - 1}/{len(data)}",
                })

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.origin = f"http://127.0.0.1:{self.server.server_port}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def record(self, event: str, **fields):
        with self.lock, self.log.open("a", encoding="utf-8") as stream:
            stream.write(json.dumps({"event": event, "time": time.monotonic(), **fields}) + "\n")

    def close(self):
        self.stopping.set()
        with self.lock:
            connections = list(self.connections)
        for connection in connections:
            try:
                connection.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
        if self.server:
            self.server.shutdown()
            self.server.server_close()
        if self.thread:
            self.thread.join(5)


from .explorer_files import PNG  # noqa: E402  (reused only for /logo.png)


def setup(ctx):
    try:
        _setup(ctx)
    except Exception:
        teardown(ctx)
        raise


def _setup(ctx):
    native = ctx.cfg["app"]["mode"] == "native"
    ctx.case_dir.mkdir(parents=True, exist_ok=True)
    nonce = uuid4().hex
    servers = Servers(ctx.case_dir, nonce)
    ctx.browser_site_servers = servers
    # A loopback port that is guaranteed closed: bound then released, so the
    # port is not listening when a navigation attempts to connect.
    closed = socket.socket()
    closed.bind(("127.0.0.1", 0))
    closed_port = closed.getsockname()[1]
    closed.close()

    # System-browser recorder: xdg-open honors $BROWSER on Linux, and the
    # runner restores os.environ in teardown. The app inherits this env because
    # fixtures run before the native session/app launch.
    system_log = ctx.case_dir / "browser-system-urls.log"
    system_log.write_text("", encoding="utf-8")
    recorder_bin = ctx.case_dir / "browser-system-bin"
    recorder_bin.mkdir(parents=True, exist_ok=True)
    shim = (
        "#!/bin/sh\n"
        "for arg in \"$@\"; do\n"
        "  case \"$arg\" in\n"
        "    -*) ;;\n"
        "    *) printf '%s\\n' \"$arg\" >> \"" + str(system_log) + "\"; break ;;\n"
        "  esac\n"
        "done\n"
        "exit 0\n"
    )
    for name in ("xdg-open", "open"):
        recorder = recorder_bin / name
        recorder.write_text(shim, encoding="utf-8")
        recorder.chmod(recorder.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    # tauri-driver is started before fixtures and spawns the app as its child,
    # so changing $BROWSER alone cannot reach the app. Prepending a PATH shim
    # makes the native driver restart with the new environment before the
    # session/app launches; teardown restores PATH so later cases do not see it.
    previous_path = os.environ.get("PATH", "")
    os.environ["PATH"] = str(recorder_bin) + os.pathsep + previous_path
    ctx.browser_site_previous_path = previous_path
    previous_browser = os.environ.get("BROWSER")
    os.environ["BROWSER"] = str(recorder_bin / "xdg-open")
    ctx.browser_site_previous_browser = previous_browser

    if native:
        platform_workspace_root.setup(ctx)
    else:
        scenario = {
            "version": 1,
            "origin": servers.origin,
            "nonce": nonce,
            "download": {
                "name": "browser-qa.bin",
                "size": len(DOWNLOAD_BYTES),
                "sha256": DOWNLOAD_SHA256,
            },
            "closedPort": closed_port,
            "pages": {path: {"title": title, "heading": heading, "testid": testid}
                      for path, (title, heading, testid) in PAGES.items()},
        }
        # Fixtures run before the first `open` step; navigate to the app origin
        # so localStorage belongs to the trusted shell instead of about:blank.
        page = getattr(ctx, "page", None)
        if page is not None:
            page.goto(ctx.cfg["app"]["base_url"], wait_until="domcontentloaded")
            platform_workspace_root.browser_eval(
                page,
                "scenario => localStorage.setItem('taomni.browser.qa.v1', JSON.stringify(scenario))",
                scenario,
            )

    ctx.values.update(
        browser_site_origin=servers.origin,
        browser_site_log=str(servers.log),
        browser_site_nonce=nonce,
        browser_site_download_name="browser-qa.bin",
        browser_site_download_sha256=DOWNLOAD_SHA256,
        browser_site_download_size=str(len(DOWNLOAD_BYTES)),
        browser_site_system_log=str(system_log),
        browser_site_closed_port=str(closed_port),
    )
    manifest = {
        "schema": "qa.browser-site.v1",
        "mode": "native" if native else "browser",
        "origin": servers.origin,
        "nonce": nonce,
        "serverLog": str(servers.log),
        "systemUrlLog": str(system_log),
        "closedPort": closed_port,
        "download": {"name": "browser-qa.bin", "size": len(DOWNLOAD_BYTES), "sha256": DOWNLOAD_SHA256},
        "targets": {path: title for path, (title, _, _) in PAGES.items()},
    }
    (ctx.case_dir / "browser-site-fixture.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")


def teardown(ctx):
    servers = getattr(ctx, "browser_site_servers", None)
    if servers:
        servers.close()
    if hasattr(ctx, "browser_site_previous_browser"):
        previous = ctx.browser_site_previous_browser
        if previous is None:
            os.environ.pop("BROWSER", None)
        else:
            os.environ["BROWSER"] = previous
    if hasattr(ctx, "browser_site_previous_path"):
        os.environ["PATH"] = ctx.browser_site_previous_path
    if ctx.cfg["app"]["mode"] == "native":
        platform_workspace_root.teardown(ctx)
