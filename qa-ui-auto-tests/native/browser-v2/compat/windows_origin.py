"""Exercise the actual dual-stack HTTPS aliases with Chrome before compiling CEF."""
from __future__ import annotations

from contextlib import ExitStack
import json
import os
from pathlib import Path
import socket
import ssl
import tempfile
from types import SimpleNamespace

from chrome import provision
from qa_ui_auto.fixtures.browser_compat import chrome_reference
from qa_ui_auto.fixtures.browser_compat.lab import Lab
from qa_ui_auto.fixtures.browser_compat.lab_access import IP, V6, TLS, hosted
from qa_ui_auto.fixtures.browser_compat.package import check

TASK = "chrome-preflight"


def tls_alias(lab, address):
    context = ssl.create_default_context()
    with socket.create_connection((address, TLS), timeout=6) as raw:
        with context.wrap_socket(raw, server_hostname=lab.access.name) as channel:
            check(channel.getpeercert() and channel.getpeername()[0] == address,
                  "Expected the named origin on the selected Windows alias")
            channel.sendall(f"GET /favicon.ico HTTP/1.1\r\nHost: {lab.access.name}:{TLS}\r\n"
                            "Connection: close\r\n\r\n".encode("ascii"))
            with channel.makefile("rb") as stream:
                check(stream.readline(256).startswith(b"HTTP/1.1 204 "), "Missing local HTTPS endpoint")


def verify_document(lab):
    entries = [row for row in lab.rows if row["task"] == TASK]
    check(len(entries) == 1 and entries[0]["route"] == "direct" and entries[0]["method"] == "GET"
          and entries[0]["tls"] and entries[0]["milestone"] == int(chrome_reference.VERSION.split(".")[0])
          and lab.access.reference_hello > 0 and lab.seen(TASK, "ready") == 1,
          "Missing the fresh, direct Chrome HTTPS document")
    return "IPv6" if entries[0]["v6"] else "IPv4"


def observe_literals(case, result):
    from qa_ui_auto.fixtures.browser_compat.chrome_preflight_log import CONTROL_NAMES
    from qa_ui_auto.steps import StepError
    try:
        with chrome_reference.opened(case, "chrome-origin-check", "direct"):
            result["literalPhase"] = "completed"
    except StepError:
        result["literalPhase"] = "incomplete"
    finally:
        result["literalRequests"] = {key: case.lab.count(key, "direct") for key in CONTROL_NAMES}


def exercise(result):
    # This independent lab is retired before the campaign starts. It shares no
    # counters, browser, profile, relay, signed package or socket with the case.
    def record(key, data):
        for field in ("startup", "network", "desktop", "install"):
            if key == TASK + "-" + field:
                result[field] = data
            if key == "chrome-origin-check-" + field:
                result["literal" + field.capitalize()] = data

    with ExitStack() as stack:
        case = SimpleNamespace(number=35, stack=stack, owner=SimpleNamespace(values={}), record=record)
        result["phase"] = "network"
        lab = Lab(case)
        for version, address in (("IPv4", IP), ("IPv6", V6)):
            result["phase"] = version
            tls_alias(lab, address)
            result[version] = True
        result["phase"] = "chrome"
        try:
            with chrome_reference.opened(case, TASK, "direct"):
                result["document"] = verify_document(lab)
        except Exception:
            if result.get("startup", {}).get("requests") == 0 and hosted() and os.name == "nt":
                observe_literals(case, result)
            raise
        result["phase"] = "cleanup"
    result["phase"] = "verified"


def main():
    check(os.name == "nt" and hosted() and os.getenv("QA_GROUP") == "stock"
          and not any(os.getenv(name) for name in ("TAOMNI_QA_BROWSER_PUBLIC",
                      "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_CHROME")),
          "Only the Windows hosted stock comparison can run the origin check")
    base = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    target = base / "tao-reference-origin.json"
    result = {"phase": "archive", "reference": chrome_reference.VERSION}
    try:
        with tempfile.TemporaryDirectory(prefix="tao-origin-", dir=base) as folder:
            browser = provision(base / "tao-verified-sdk", Path(folder) / "reference")
            os.environ["TAOMNI_QA_BROWSER_CHROME"] = str(browser)
            try:
                exercise(result)
            finally:
                del os.environ["TAOMNI_QA_BROWSER_CHROME"]
    except Exception as exc:
        result["failure"] = type(exc).__name__
        raise
    finally:
        with target.open("x", encoding="utf-8") as stream:
            json.dump(result, stream, sort_keys=True)
        print(json.dumps(result, sort_keys=True), flush=True)


if __name__ == "__main__":
    main()
