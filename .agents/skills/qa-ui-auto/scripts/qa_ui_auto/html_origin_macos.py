"""Approve only the active run-owned local HTML fixture in its actual AppKit alert."""
from __future__ import annotations

import json
import os
import subprocess
from concurrent.futures import ThreadPoolExecutor
from contextvars import copy_context
from pathlib import Path

import native_macos_process

from .deadline import budget_time as time, remaining_timeout
from .fixtures.html_network_test import Servers
from .html_preview_observation import manifest
from .steps import StepError


def owner(ctx):
    """Bind the process to the binary and all three private roots of this run."""
    pid = getattr(ctx.session, "owned_app_pid", None)
    case = Path(ctx.case_dir).resolve(strict=True)
    if type(pid) is not int or pid < 2 or case.name != "TC-FILE-OPEN-009":
        raise StepError("Cannot prove ownership of the native HTML QA process")
    receipt = json.loads((case.parent / "native-isolation.json").read_text())
    app = Path(ctx.session.application).resolve(strict=True)
    required = {f"NEWMOB_{key}_DIR": str(case.parent / f"native-app{value}")
                for key, value in (("DATA", "data"), ("CONFIG", "config"), ("CACHE", "cache"))}
    observed = native_macos_process.identity(pid)
    if (receipt.get("identifier") != "com.taomni.app.qa"
            or Path(receipt["binary"]).resolve(strict=True) != app
            or receipt.get("environment") != required
            or observed is None or Path(observed["executable"]).resolve(strict=True) != app
            or native_macos_process.environment(pid, set(required)) != required
            or native_macos_process.identity(pid) != observed):
        raise StepError("Native HTML approval is not bound to this isolated QA run")
    return observed, app


def fixture_document(ctx, phase):
    fixture = manifest(ctx, "native")
    servers = ctx.fixture_context.html_network_servers
    if (not isinstance(servers, Servers) or servers.stopping.is_set() or not servers.servers
            or servers.directory.resolve() != Path(ctx.case_dir).resolve()
            or fixture["nonce"] != servers.nonce
            or fixture["root"] != ctx.fixture_context.values["html_network_root"]
            or ctx.cfg["app"]["mode"] != "native"):
        raise StepError("The original native HTML fixture is no longer available")
    origin = servers.origin
    if (origin != f"http://127.0.0.1:{servers.origin_port}" or not 1024 <= servers.origin_port <= 65535
            or fixture["origin"] != origin
            or servers.servers[0].socket.getsockname() != ("127.0.0.1", servers.origin_port)):
        raise StepError("Native HTML approval requires the owned fixture's loopback listener")
    path = Path(fixture["root"]) / (phase + ".html")
    if path.resolve() != path or not path.is_file() or path.parent.name != "html-network-" + fixture["nonce"][:10]:
        raise StepError("Unexpected local HTML fixture document")
    return path, origin


def run(ctx, phase):
    if getattr(ctx.fixture_context, "case_id", None) != "TC-FILE-OPEN-009" or phase not in (
            "default", "custom", "none", "invalid", "slow"):
        raise StepError("Unexpected development origin review")
    if getattr(ctx, "dry_run", False):
        return "dry-run"
    identity, app = owner(ctx)
    path, origin = fixture_document(ctx, phase)
    env = {**os.environ, "QA_HTML_ORIGIN_PID": str(identity["pid"]),
           "QA_HTML_ORIGIN_APPLICATION": str(app), "QA_HTML_ORIGIN": origin}
    helper = Path(__file__).with_name("html_origin_macos.js")
    # Check Accessibility and the owned foreground window before opening a
    # real modal. Missing permission must fail without leaving a prompt open.
    argv = ["/usr/bin/osascript", "-l", "JavaScript", str(helper)]
    preflight = subprocess.run(argv, env={**env, "QA_HTML_ORIGIN_MODE": "check"},
                               capture_output=True, text=True, timeout=15)
    (Path(ctx.case_dir) / f"html-origin-{phase}-preflight.log").write_text(preflight.stderr, encoding="utf-8")
    if preflight.returncode or preflight.stdout.strip() != "ready":
        raise StepError("Native HTML origin review needs the owned AppKit window and authorized Accessibility: "
                        + preflight.stderr.strip())
    session = ctx.session
    address = """return document.querySelector('[data-testid="html-address"]')?.value"""
    current = """return document.querySelector('[data-testid="html-network-origin-current"]')?.textContent"""
    input_value = """return document.querySelector('[data-testid="html-network-origin-input"]')?.value"""
    if session.execute(address) != path.as_uri():
        raise StepError("Local preview is not showing the owned fixture")
    session.click('[data-testid="html-network-scope"] summary')
    if session.execute(current) != "No local origin allowed":
        raise StepError("The document already has local network access")
    session.fill('[data-testid="html-network-origin-input"]', origin)
    if session.execute(address) != path.as_uri() or session.execute(input_value) != origin or owner(ctx)[0] != identity:
        raise StepError("Original fixture or process changed before review")
    # The real alert can block the triggering IPC; do not wait for the click
    # response before inspecting and approving that exact scoped modal.
    with ThreadPoolExecutor(max_workers=1, thread_name_prefix="qa-html-origin") as executor:
        click = executor.submit(copy_context().run, session.click, '[data-testid="html-network-origin-review"]:enabled')
        result = subprocess.run(argv, env={**env, "QA_HTML_ORIGIN_MODE": "approve"},
                                capture_output=True, text=True, timeout=20)
        log = Path(ctx.case_dir) / f"html-origin-{phase}-appkit.log"
        log.write_text(result.stderr, encoding="utf-8")
        if result.returncode or result.stdout.strip() != "approved":
            raise StepError("Could not verify the exact run-owned AppKit development origin prompt: "
                            + result.stderr.strip())
        click.result(timeout=remaining_timeout(30))
    if owner(ctx)[0] != identity:
        raise StepError("Native HTML approval process changed")
    for _ in range(60):
        if session.execute(address) == path.as_uri() and session.execute(current) == origin:
            if session.count('[data-testid="html-network-scope"][open]'):
                session.click('[data-testid="html-network-scope"] summary')
            return f"AppKit confirmed the fixture origin for {phase}.html"
        time.sleep(.1)
    raise StepError("Origin approval did not reach the original document")
