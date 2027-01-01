"""Opt-in HTTPS reachability for the fixed public test matrix on GitHub hosts.

No CEF, cookies, local profiles, redirects, JavaScript or remote response bodies
are supplied to the runner. These observations are not native case receipts.
"""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import http.client
import ipaddress
import json
import os
from pathlib import Path
import platform
import re
import socket
import ssl
import time
from urllib.parse import urlsplit

from qa_ui_auto.fixtures.browser_public import MATRICES

# Changing any case, key or URL requires review of the hosted network scope.
MATRIX_SHA256 = "0952a6358b6c0f9ec8d1735f91bb9d2c12792649cf70d8c9e9cdab6c4346dd9e"


def destinations(matrices):
    digest = hashlib.sha256(json.dumps(matrices, sort_keys=True).encode()).hexdigest()
    if digest != MATRIX_SHA256:
        raise ValueError("Review the new public site list before enabling hosted traffic")
    for case, sites in matrices.items():
        for key, address in sites.items():
            url = urlsplit(address)
            if (url.scheme != "https" or url.netloc != url.hostname or url.query or url.fragment
                    or not url.path.startswith("/") or "google" in url.hostname):
                raise ValueError("Expected a fixed public HTTPS homepage")
            yield case, key, url


def public_addresses(host):
    # Do not look up a second time between admission and connect. Refuse
    # mixed results even if the first answer is an ordinary public address.
    answers = socket.getaddrinfo(host, 443, type=socket.SOCK_STREAM)
    values = []
    for family, _, _, _, peer in answers:
        address = ipaddress.ip_address(peer[0])
        if (peer[1] != 443 or family not in (socket.AF_INET, socket.AF_INET6)
                or not address.is_global or address.is_multicast
                or getattr(address, "ipv4_mapped", None) is not None):
            raise ValueError("Excluded address")
        if (family, peer) not in values:
            values.append((family, peer))
    return sorted(values, key=lambda item: item[0] != socket.AF_INET)


def observe(item):
    case, key, url = item
    start = time.monotonic()
    result = {"case": case, "site": key, "url": url.geturl(),
              "dns": False, "tls": False, "status": None, "html": False}
    stage = "dns"
    try:
        addresses = public_addresses(url.hostname)
        result["dns"] = bool(addresses)
        if not addresses:
            return result
        context = ssl.create_default_context()
        # Only retry a TCP connect failure, on one already checked address.
        for family, peer in addresses[:2]:
            stage = "tcp"
            with socket.socket(family, socket.SOCK_STREAM) as raw:
                raw.settimeout(7)
                try:
                    raw.connect(peer)
                except OSError:
                    continue
                stage = "tls"
                with context.wrap_socket(raw, server_hostname=url.hostname) as stream:
                    result["tls"] = True
                    stage = "http"
                    request = (f"GET {url.path} HTTP/1.1\r\nHost: {url.hostname}\r\n"
                               "User-Agent: Taomni-QA/1.0\r\nAccept: text/html\r\n"
                               "Accept-Encoding: identity\r\nConnection: close\r\n\r\n")
                    stream.sendall(request.encode("ascii"))
                    with http.client.HTTPResponse(stream) as response:
                        response.begin()
                        result["status"] = response.status
                        mime = response.getheader("Content-Type", "").partition(";")[0].lower().strip()
                        if 200 <= response.status < 300 and mime in ("text/html", "application/xhtml+xml"):
                            stage = "content"
                            result["html"] = bool(response.read(1024).strip())
                    stage = "response"
                    return result
    except (OSError, ValueError, http.client.HTTPException) as exc:
        # Never print remote header content, certificate names or network addresses.
        result["error"] = type(exc).__name__
    finally:
        result["stage"] = stage
        result["seconds"] = round(time.monotonic() - start, 2)
    return result


def main():
    if (os.environ.get("GITHUB_ACTIONS") != "true"
            or os.environ.get("GITHUB_EVENT_NAME") != "workflow_dispatch"
            or os.environ.get("QA_BROWSER_PUBLIC_PREFLIGHT") != "1"
            or platform.system() not in ("Linux", "Darwin")
            or not re.fullmatch("[0-9a-f]{40}", os.environ.get("GITHUB_SHA", ""))):
        raise SystemExit("An explicit hosted preflight is required")
    sites = list(destinations(MATRICES))
    with ThreadPoolExecutor(max_workers=3) as pool:
        rows = list(pool.map(observe, sites))
    totals = {"sites": len(rows), "dns": sum(r["dns"] for r in rows),
              "tls": sum(r["tls"] for r in rows),
              "responses": sum(r["status"] is not None for r in rows),
              "html2xx": sum(r["html"] for r in rows)}
    report = {"type": "browser-public-preflight-v1", "nativeCasesExecuted": 0,
              "head": os.environ["GITHUB_SHA"], "runId": os.environ["GITHUB_RUN_ID"],
              "attempt": os.environ["GITHUB_RUN_ATTEMPT"], "system": platform.system(),
              "arch": platform.machine(), "image": os.getenv("ImageVersion"),
              "matrixSha256": MATRIX_SHA256, "totals": totals, "sites": rows}
    with (Path(os.environ["RUNNER_TEMP"]) / "browser-public-preflight.json").open("x") as out:
        json.dump(report, out, indent=2)
    with Path(os.environ["GITHUB_STEP_SUMMARY"]).open("a", encoding="utf8") as out:
        print("## Public HTTPS reachability", file=out)
        print("Network diagnostic only. No Taomni or CEF pages were launched.", file=out)
        print("Redirects are recorded without following them. Response bodies are discarded.", file=out)
        print("\n| Site | DNS | TLS | HTTP | Nonempty 2xx HTML | Stage |", file=out)
        print("| --- | --- | --- | --- | --- | --- |", file=out)
        for r in rows:
            print(f'| {r["site"]} | {r["dns"]} | {r["tls"]} | {r["status"] or "—"} '
                  f'| {r["html"]} | {r["stage"]} |', file=out)
    print(json.dumps(totals))
    if not totals["responses"]:
        raise SystemExit("No verified HTTPS response on this runner")
    if totals["html2xx"] < totals["sites"]:
        print("::warning::Some sites did not return nonempty 2xx HTML. Inspect the per-site report.")


if __name__ == "__main__":
    main()
