"""Opt-in Chrome 158 reference. Never treat this as a signed Tao Browser result."""
from __future__ import annotations

import argparse
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import platform
import secrets
import subprocess
import tempfile
import threading
from urllib.parse import urlsplit

from chrome import VERSION, fingerprint, provision, require
from qa_ui_auto.fixtures.browser_compat import chrome_reference
from qa_ui_auto.fixtures.browser_public import SITES

# Only existing PUBLIC-001 homepages. No arbitrary target, redirect, page
# script, proxy, temporary CA, certificate exception or QUIC override.
TARGETS = {
    "ctrip": "https://www.ctrip.com/",
    "weather": "https://www.weather.com.cn/",
    "runoob": "https://www.runoob.com/",
}
# Fetch rejects no-cors with redirect:error before sending a request. CORS
# allows the GET onto the wire but may deny access to the response body.
# Only NetLog is used for evidence, never the JavaScript promise outcome.
FETCH = dict(mode="cors", credentials="omit", referrerPolicy="no-referrer", cache="no-store", redirect="error")
HOSTS = {urlsplit(url).hostname: key for key, url in TARGETS.items()}
CERT = "QUIC_SESSION_CERTIFICATE_VERIFIED"
BAD = "QUIC_SESSION_CERTIFICATE_VERIFY_FAILED"
READY = "QUIC_SESSION_CRYPTO_HANDSHAKE_COMPLETE"
SENT = "HTTP3_HEADERS_SENT"
REPLY = "HTTP3_HEADERS_DECODED"
DATA = "HTTP3_DATA_FRAME_RECEIVED"


def pseudo(headers):
    fields = {}
    for line in headers:
        if line.startswith(":"):
            key, sep, value = line.partition(": ")
            require(sep and key not in fields, "Ambiguous HTTP/3 headers")
            fields[key] = value
    return fields


def attempts(log, names):
    # Classify fallback separately. The mere advertisement of Alt-Svc,
    # receipt of HTTP headers or even a verified QUIC handshake never passes.
    urls = {url: site for site, url in TARGETS.items()}
    result = {site: dict(requested=0, responses=0, advertisedH3=0) for site in TARGETS}
    active = {}
    for event in log["events"]:
        kind = names.get(event["type"])
        source = event["source"]["id"]
        params = event.get("params", {})
        if kind == "URL_REQUEST_START_JOB" and "url" in params:
            active[source] = urls.get(params["url"]) if params.get("method") == "GET" else None
            if active[source]:
                result[active[source]]["requested"] += 1
        if kind == "HTTP_TRANSACTION_READ_RESPONSE_HEADERS" and active.get(source):
            row = result[active.pop(source)]
            row["responses"] += 1
            if any(k.lower().startswith("alt-svc: ") and 'h3=":443"' in k for k in params.get("headers", [])):
                row["advertisedH3"] += 1
    return result


def reduce_log(log):
    # Chromium 158 net/quic/quic_http3_logger.cc emits request, decoded
    # response and DATA events on the owning QUIC_SESSION. Stream numbers
    # restart at zero on each connection. Ignore all non-QUIC sources.
    constants = log["constants"]
    names = {n: k for k, n in constants["logEventTypes"].items()}
    source_type = constants["logSourceType"]["QUIC_SESSION"]
    verified, ready, failed = set(), set(), set()
    streams = {}
    for event in log["events"]:
        if event["source"]["type"] != source_type:
            continue
        session = event["source"]["id"]
        kind = names.get(event["type"])
        if kind in (CERT, BAD, READY):
            {CERT: verified, BAD: failed, READY: ready}[kind].add(session)
            continue
        if kind not in (SENT, REPLY, DATA):
            continue
        values = event["params"]
        stream = values["stream_id"]
        require(type(stream) is int and stream >= 0, "Invalid QUIC stream")
        key = session, stream
        if kind == SENT:
            require(key not in streams, "Duplicate HTTP/3 stream")
            fields = pseudo(values["headers"])
            site = HOSTS.get(fields.pop(":authority", ""))
            if site and not stream % 4 and fields == {":method": "GET", ":scheme": "https", ":path": "/"}:
                streams[key] = dict(site=site, status=None, bytes=0)
        elif key in streams:
            row = streams[key]
            if kind == REPLY:
                status = pseudo(values["headers"]).get(":status")
                if status and not status.startswith("1"):
                    require(row["status"] is None, "Duplicate HTTP/3 response")
                    row["status"] = status
            elif row["status"] == "200":
                size = values["payload_length"]
                require(type(size) is int and size >= 0, "Invalid HTTP/3 payload length")
                row["bytes"] += size
    eligible = (verified & ready) - failed
    results = {key: dict(get=0, ok=0, declaredDataBytes=0) for key in TARGETS}
    for (session, _), row in streams.items():
        totals = results[row["site"]]
        totals["get"] += 1
        if session in eligible and row["status"] == "200" and row["bytes"]:
            totals["ok"] += 1
            totals["declaredDataBytes"] += row["bytes"]
    return dict(sites=results, attempts=attempts(log, names), passed=any(row["ok"] for row in results.values()))


@contextmanager
def origin():
    """Serve a single local document. No remote document or script is loaded."""
    token = "/" + secrets.token_hex(16)
    ready = threading.Event()
    done = threading.Event()
    release = threading.Event()
    # Keep --dump-dom waiting for the load event until the fetches and
    # sandbox checks have completed. Chrome then exits and flushes NetLog.
    document = ("""<!doctype html><img src="TOKEN/hold"><script>
    (async () => {
      for (let i = 0; i < 4; i++) {
        await Promise.allSettled(URLS.map(url => fetch(url, {
          ...OPTIONS, signal: AbortSignal.timeout(8000)
        })));
        await new Promise(resolve => setTimeout(resolve, 600));
      }
      await fetch("TOKEN/done", {method: "POST"});
    })();
    </script>""".replace("TOKEN", token).replace("OPTIONS", json.dumps(FETCH))
        .replace("URLS", json.dumps(list(TARGETS.values())))).encode()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def response(self, status, body=b""):
            self.send_response(status)
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Referrer-Policy", "no-referrer")
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path == token:
                self.response(200, document)
            elif self.path == token + "/hold":
                ready.set()
                release.wait(55)
                self.response(204)
            else:
                self.response(404)

        def do_POST(self):
            if self.path == token + "/done" and self.headers.get("Origin") == base:
                self.response(204)
                done.set()
            else:
                self.response(404)

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        base = f"http://127.0.0.1:{server.server_port}"
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield base + token, ready, done, release
        finally:
            release.set()
            server.shutdown()
            thread.join(5)


def probe(browser, folder, proof):
    import psutil

    proof["stage"] = "policy"
    chrome_reference.unmanaged()
    proof["stage"] = "launch"
    capture = folder / "netlog.json"
    env = {k: v for k, v in os.environ.items() if k in (
        "PATH", "LANG", "LC_ALL", "TMPDIR", "SYSTEMROOT", "SystemRoot")}
    env["HOME"] = str(folder)
    with origin() as (url, ready, done, release):
        command = [str(browser), "--headless", "--dump-dom", "--no-first-run",
                   "--user-data-dir=" + str(folder / "profile"), "--no-default-browser-check",
                   "--disable-extensions", "--disable-background-networking", "--disable-sync",
                   "--disable-component-update", "--no-proxy-server", "--log-net-log=" + str(capture), url]
        process = subprocess.Popen(command, env=env, cwd=folder, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        owner = psutil.Process(process.pid)
        try:
            proof["stage"] = "document"
            require(ready.wait(10), "No isolated Chrome document")
            proof["stage"] = "sandbox"
            chrome_reference.check_running(owner, browser)
            proof["stage"] = "requests"
            require(done.wait(40), "Incomplete trusted reference")
            chrome_reference.check_running(owner, browser)
            chrome_reference.unmanaged()
            proof["stage"] = "retirement"
            release.set()
            require(process.wait(timeout=10) == 0, "Chrome did not exit normally")
        finally:
            chrome_reference.retire(process, owner)
    proof["stage"] = "netlog"
    require(0 < capture.stat().st_size < 32 * 1024 * 1024, "Invalid NetLog size")
    result = reduce_log(json.loads(capture.read_bytes()))
    if any(not row["requested"] for row in result["attempts"].values()):
        proof["stage"] = "missing-get"
        result["passed"] = False
    else:
        proof["stage"] = "complete"
    return result


def scope(local, public, env):
    require(public and all(SITES.get(k) == url for k, url in TARGETS.items())
            and not any(v for k, v in env.items() if k.startswith(("TAOMNI_QA_BROWSER_", "TAOMNI_CEF_")))
            and not env.get("QA_BROWSER_PUBLIC_PREFLIGHT"), "Expected independent public authorization")
    require((local and platform.system() == "Linux" and not env.get("GITHUB_ACTIONS")) or
            (not local and env.get("GITHUB_ACTIONS") == "true" and env.get("QA_GROUP") == "trusted-h3"
             and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
             and env.get("GITHUB_EVENT_NAME") == "workflow_dispatch"
             and platform.system() in ("Linux", "Darwin")), "Unexpected public Chrome runner")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--authorize-public", action="store_true")
    parser.add_argument("--local", action="store_true")
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    scope(args.local, args.authorize_public, os.environ)
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    require(args.local or head == os.environ["GITHUB_SHA"], "Unexpected reference source")
    proof = dict(type="chrome-public-http3-get-v1", nativeCasesExecuted=0, chromeVersion=VERSION,
                 system=platform.system(), arch=platform.machine(), source=head, passed=False,
                 run=os.getenv("GITHUB_RUN_ID"), attempt=os.getenv("GITHUB_RUN_ATTEMPT"),
                 image=os.getenv("ImageVersion"), stage="provision")
    try:
        with tempfile.TemporaryDirectory(prefix="trusted-h3-") as scratch:
            folder = Path(scratch).resolve()
            browser = provision(args.cache.resolve(), folder / "chrome")
            proof["executable"] = fingerprint(browser)
            proof.update(probe(browser, folder, proof))
    except Exception as exc:
        # Never echo raw headers, URLs, credentials, user addresses or NetLog.
        proof.update(passed=False, error=type(exc).__name__)
    with args.output.open("x", encoding="utf-8") as out:
        json.dump(proof, out, indent=2)
    if not proof["passed"]:
        raise SystemExit("No verified public Chrome HTTP/3 GET response. Inspect the reduced evidence.")


if __name__ == "__main__":
    main()
