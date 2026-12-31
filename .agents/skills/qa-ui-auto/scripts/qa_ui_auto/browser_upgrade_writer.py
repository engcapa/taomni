"""Launch a pinned historical Windows or Linux QA release for a registered upgrade case.

The calling fixture owns the data directory and a fixed loopback site. This
process runs in the previous worktree, so its own NativeHarness checks its
own source, QA build identity and platform helper digests before any launch.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import time
from types import SimpleNamespace

SOURCE = "9cc7e79f69beaa6f6d25f7352ad8d11ef1b6a0b7"
CASE = "TC-BV2-UPGRADE-001"
BASELINE = "TC-BV2-UPGRADE-002"
BEFORE_V2 = "36fd55db92fccb9659924669f1d1d244352ac3d6"
REVISIONS = {CASE: (SOURCE, "0.6.13"), BASELINE: (BEFORE_V2, "0.6.14")}
DRAFT = "Browser v2 draft 草稿 <h1>unchanged</h1>"
QA_ID = "com.taomni.app.qa"
PROJECT = Path(__file__).resolve().parents[5]


def require(condition, message):
    if not condition:
        raise ValueError(message)


def verify_checkout(root: Path, case: str) -> None:
    source, version = REVISIONS[case]
    def git(*args):
        return subprocess.check_output(["git", "-C", str(root), *args],
                                       text=True, timeout=20).strip()

    require(root.is_absolute() and root.resolve() == root and root != PROJECT
            and Path(git("rev-parse", "--show-toplevel")).resolve() == root,
            "expected an independent previous release worktree")
    require(git("rev-parse", "HEAD") == source, "wrong legacy revision")
    if case == CASE:
        require(git("rev-parse", "v0.6.13^{commit}") == source, "wrong release tag")
    require(not git("status", "--porcelain", "--untracked-files=normal"),
            "historical worktree is dirty")
    require((root / "package.json").resolve() == root / "package.json"
            and json.loads((root / "package.json").read_bytes())["version"] == version,
            "unexpected release version")


def validate_args(args: dict) -> tuple[Path, str]:
    require(set(args) == {"report", "origin", "drivers", "case"} and args["case"] in REVISIONS, "unexpected writer inputs")
    report = Path(args["report"])
    require(report.is_absolute() and report.resolve() == report
            and report.is_relative_to(PROJECT / "qa-ui-auto-report")
            and re.fullmatch(r"run-\d{8}-\d{6}-\d+", report.name),
            "expected the current QA run")
    case = report / args["case"]
    require(case.resolve() == case and case.is_dir(), "expected the isolated upgrade case")
    origin = args["origin"]
    linux = sys.platform == "linux"
    named = not linux and args["case"] == BASELINE
    host = "browser.taomni.test" if named else "127.0.0.1"
    require(re.fullmatch(r"http://" + re.escape(host) + r":[1-9]\d{3,4}", origin)
            and 1024 <= int(origin.split(":")[-1]) <= 65535,
            "only the case-owned loopback origin is supported")
    if named:
        require(os.environ.get("TAOMNI_QA_BROWSER_SITE_PORT") == origin.split(":")[-1],
                "missing Windows QA port mapping")
    manifest = json.loads((case / "browser-site-fixture.json").read_bytes())
    require(manifest["schema"] == "qa.browser-site.v2" and manifest["mode"] == "native"
            and manifest["origin"] == origin, "origin does not match the current site")
    require(set(args["drivers"]) == {"tauri_driver", "native_driver"}, "wrong driver settings")
    names = ("tauri-driver", "WebKitWebDriver") if linux else ("tauri-driver.exe", "msedgedriver.exe")
    for key, name in zip(("tauri_driver", "native_driver"), names, strict=True):
        path = Path(args["drivers"][key])
        require(path.name == name and path.is_absolute() and path.resolve() == path and path.is_file(),
                "expected a fixed local QA driver for the current platform")
    return report, origin


def driver_settings(drivers):
    # The candidate's driver is already listening. The old harness owns
    # independent sockets and must stop before the candidate creates a session.
    with socket.socket() as outer, socket.socket() as inner:
        outer.bind(("127.0.0.1", 0))
        inner.bind(("127.0.0.1", 0))
        return {**drivers, "port": outer.getsockname()[1], "native_port": inner.getsockname()[1],
                "host": "127.0.0.1", "startup_timeout": 60}


TEMPORARY = """
(async () => {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const pathData = await invoke("viewer_create_temp", {
    fileName: "upgrade-temporary.htm",
    bytes: Array.from(new TextEncoder().encode("<h1>Temporary preview</h1>"))
  });
  const path = pathData.path;
  const requestId = "upgrade-temp-" + crypto.randomUUID();
  let ok = false;
  try {
    const entry = await invoke("viewer_stat", {path});
    const grant = await invoke("browser_local_grant",
      {path, requestId, source: "remote-temp", readOnlyReason: "Temporary QA copy"});
    ok = entry.isFile && entry.size === 26 && grant.source === "remote-temp" && grant.path === entry.path
      && grant.name === "upgrade-temporary.htm" && grant.readOnlyReason === "Temporary QA copy"
      && Boolean(grant.grantId) && grant.expiresAt > Date.now();
  } finally {
    await invoke("viewer_release_temp", {path});
  }
  try {
    await invoke("viewer_stat", {path});
    return false;
  } catch {
    return ok;
  }
})()
"""


def verify_temp_selection(session):
    # The WebView holds the grant and path. Neither is logged or copied to the next app.
    session.execute("window.__qaUpgradeTemp = null; " + TEMPORARY +
                    ".then(v => window.__qaUpgradeTemp = v, () => window.__qaUpgradeTemp = false); return true;")
    try:
        end = time.monotonic() + 12
        while time.monotonic() < end:
            result = session.execute("return window.__qaUpgradeTemp;")
            if result is not None:
                require(result is True, "legacy temporary grant or release failed")
                return
            time.sleep(.05)
        raise TimeoutError("no temporary grant observation")
    finally:
        session.execute("delete window.__qaUpgradeTemp; return true;")


def visit_private_partition(session, step, case_dir, data, origin, receipt):
    """Observe the actual transient store while its private WebView is open."""
    from qa_ui_auto import browser_leave

    step("click", '[data-testid="browser-identity"]')
    step("click", '[data-testid="browser-private-new"]')
    step("switch_window", {"selector": '[data-testid="browser-private-badge"]', "timeout_sec": 45})
    step("assert_visible", '[data-testid="browser-private-badge"]')
    step("assert_not_visible", '[data-testid="browser-identity-create"]')
    address = '[data-testid="browser-address"]'
    step("fill", {"selector": address, "value": origin + "/three"})
    step("press", {"selector": address, "key": "Enter"})
    step("assert_text", {"selector": '[data-testid="browser-tab"][data-active="true"]',
                         "contains": "Site Three", "timeout_sec": 20})
    step("assert_no_runtime_errors", None)
    base = data / "browser/private-sessions"
    require(base.resolve() == base and base.is_dir(), "missing temporary identity root")
    entries = list(base.iterdir())
    require(len(entries) == 1 and re.fullmatch(r"priv-[a-f0-9]{32}", entries[0].name)
            and entries[0].resolve() == entries[0] and entries[0].is_dir(),
            "expected one temporary identity")
    marker = entries[0] / ".session-owner-v1"
    require(marker.resolve() == marker and marker.is_file() and marker.stat().st_nlink == 1
            and marker.stat().st_size == len(entries[0].name), "missing private-session owner")
    receipt["privateLoaded"] = True
    session.screenshot(case_dir / "legacy-private.png")
    if sys.platform == "linux":
        # WebKitGTK checks beforeunload directly on these inert pages. The
        # historical runner verifies that the exact source handle disappears.
        require(not os.path.lexists(entries[0] / "sites"), "private WebKit site data persisted")
        receipt["privateSiteTreeAbsent"] = True
        step("switch_window", {"selector": '[data-testid="sidebar-rail"]',
                               "close_with": '[data-testid="window-close"]', "timeout_sec": 30})
        receipt["privateWindowClosed"] = True
    else:
        # Windows asks for a generic leave confirmation on a loaded site.
        # Never click a dialog without first verifying its origin.
        step("click", '[data-testid="window-close"]')
        step("wait_for", '[data-testid="browser-leave-dialog"][open]')
        dialog = session.execute(browser_leave.OBSERVE)
        browser_leave.validate(dialog, "close", origin)
        require(dialog["sources"] == [origin], "unexpected private leave target")
        step("switch_window", {"selector": '[data-testid="sidebar-rail"]',
                               "close_with": browser_leave.SELECTOR, "timeout_sec": 30})
    step("assert_not_visible", '[data-testid="browser-private-badge"]')
    step("assert_text", {"selector": '[data-testid="browser-tab"][data-active="true"]',
                         "contains": "Site One", "timeout_sec": 20})
    step("assert_no_runtime_errors", None)
    receipt["privateClosed"] = True
    # WebView2 can retain its private data directory past the native close.
    # Use the original app's own reviewed retry action, never remove files
    # from the test harness or let the candidate hide a pre-existing residue.
    end = time.monotonic() + 2
    while time.monotonic() < end and entries[0].exists():
        time.sleep(.1)
    receipt["privateRetry"] = entries[0].exists()
    if receipt["privateRetry"]:
        retry = '[data-testid="browser-private-cleanup-retry"]'
        step("click", '[data-testid="browser-identity"]')
        step("wait_for", {"selector": retry, "timeout_sec": 10})
        session.screenshot(case_dir / "legacy-cleanup-pending.png")
        # The Windows site-store release observation allows eight seconds.
        # Retain the original pending state and dispatch the retry only once.
        step("wait", 8)
        step("click", retry)
        step("wait_for", {"selector": retry, "state": "detached", "timeout_sec": 12})
        step("click", '[data-testid="browser-identity-current"]')
        step("wait_for", {"selector": '[data-testid="browser-identity-current"]', "state": "detached"})
    require(not any(base.iterdir()), "private partition not released by the original browser")
    receipt["privateReleased"] = True


def save_document_choices(step, case):
    """Give the later reader real, distinct choices through the pinned Settings UI."""
    step("click", '[data-testid="ribbon-settings"]')
    step("wait_for", '[data-testid="settings-group-toggle-browser"]')
    step("click", '[data-testid="settings-group-toggle-browser"]')
    step("wait_for", '[data-testid="browser-local-html-scripts"][aria-checked="true"]:enabled')
    step("eval_readonly", {
        "expression": """JSON.parse(localStorage.getItem('taomni.browser.localHtmlMigrated.v1')||'{}').status==='none'""",
        "expect_truthy": True,
        "timeout_sec": 10,
    })
    step("click", '[data-testid="browser-local-html-scripts"]')
    step("wait_for", '[data-testid="browser-local-html-scripts"][aria-checked="false"]:enabled')
    step("assert_attribute", {"selector": '[data-testid="browser-link-default-internal"]',
                              "name": "aria-checked", "equals": "true"})
    if case == BASELINE:
        step("click", '[data-testid="browser-link-default-system"]')
        step("wait_for", '[data-testid="browser-link-default-system"][aria-checked="true"]:enabled')
        step("assert_visible", '[data-testid="browser-settings-modified-links"]')
    step("assert_no_runtime_errors", None)
    step("click", '[data-testid="tab-item"][data-tab-type="settings"] [data-testid="tab-close"]')
    step("assert_not_visible", '[data-testid="tab-item"][data-tab-type="settings"]')


def exercise(session, case_dir, cfg, origin, receipt, data, case):
    from qa_ui_auto.native_steps import NativeStepContext, run_native_step

    fixture = SimpleNamespace(case_id=case, case_dir=case_dir, values={}, step_index=0,
                              cfg=cfg, env={}, dry_run=False)
    ctx = NativeStepContext(session, case_dir, cfg, fixture_context=fixture)

    def step(verb, args):
        fixture.step_index += 1
        receipt["currentStep"] = [fixture.step_index, verb]
        run_native_step(ctx, verb, args)

    step("open", cfg["app"]["base_url"])
    step("vault_first_run", "qa-bv2-upgrade")
    step("click", '[data-testid="side-tab-explorer"]')
    step("wait_for", '[data-testid="explorer-tab"][data-active="true"]')
    step("click", '[data-testid="explorer-tab-new-notepad"]')
    step("fill", {"selector": '[data-testid="viewer-editor"] .cm-content', "value": DRAFT})
    step("assert_localstorage", {"key": "taomni.viewer.drafts.v1", "contains": DRAFT})
    step("assert_localstorage", {"key": "taomni.explorer.tabs.v1", "contains": "untitled:"})
    step("assert_attribute", {"selector": '[data-testid="file-viewer"][data-active="true"]',
                              "name": "data-dirty", "equals": "true"})
    step("assert_no_runtime_errors", None)
    session.screenshot(case_dir / "legacy-draft.png")
    receipt["draftCreated"] = True
    save_document_choices(step, case)
    receipt["documentChoicesSaved"] = True
    step("click", '[data-testid="side-tab-browser"]')
    step("wait_for", '[data-testid="browser-workspace"]')
    verify_temp_selection(session)
    receipt["temporaryReleased"] = True
    address = '[data-testid="browser-address"]'
    step("fill", {"selector": address, "value": origin + "/one"})
    step("press", {"selector": address, "key": "Enter"})
    step("assert_text", {"selector": '[data-testid="browser-tab"][data-active="true"]',
                         "contains": "Site One", "timeout_sec": 20})
    step("assert_no_runtime_errors", None)
    session.screenshot(case_dir / "legacy-ordinary.png")
    receipt["ordinaryLoaded"] = True
    if case == BASELINE:
        visit_private_partition(session, step, case_dir, data, origin, receipt)


def write_profile(args: dict) -> None:
    require(sys.platform in ("linux", "win32"), "Windows or Linux QA required")
    linux = sys.platform == "linux"
    if linux:
        require(os.getppid() == 1 and os.readlink("/proc/1/exe").endswith("/bwrap")
                and [s.split(":")[0].strip() for s in
                     Path("/proc/net/dev").read_text().splitlines()[2:]] == ["lo"]
                and os.environ.get("XDG_SESSION_TYPE") == "x11"
                and not os.environ.get("WAYLAND_DISPLAY")
                and not os.environ.get("WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS"),
                "isolated offline X11 writer required")
    old = Path.cwd()
    report, origin = validate_args(args)
    case = args["case"]
    verify_checkout(old, case)
    source, version = REVISIONS[case]
    case_dir = report / case / "previous"
    case_dir.mkdir()
    scripts = old / ".agents/skills/qa-ui-auto/scripts"
    sys.path.insert(0, str(scripts))
    from native_build import verify_identity
    from native_application_restart import close_application_window, wait_for_application_shutdown
    from tauri_webdriver import NativeHarness, native_isolation_env

    binary = old / "src-tauri/target/qa-ui-auto/release" / ("taomni" if linux else "taomni.exe")
    require(binary.resolve() == binary, "redirected legacy binary")
    identity = verify_identity(binary)
    require(identity["platform"] == ("Linux" if linux else "Windows")
            and identity["identifier"] == QA_ID and identity["profile"] == "release"
            and identity["source_sha256"], "missing historical QA release identity")
    isolated = native_isolation_env(report)
    require(all(os.environ.get(key) == value for key, value in isolated.items())
            and not os.environ.get("TAOMNI_QA_WEBVIEW_DIR"), "missing parent isolation")
    data = Path(isolated["NEWMOB_DATA_DIR"]) / QA_ID
    require(data.is_dir() and not any(data.iterdir()), "expected an empty legacy QA profile")
    cfg = {"app": {"mode": "native", "native_binary": str(binary), "base_url": "http://127.0.0.1:5000"},
           "webdriver": driver_settings(args["drivers"])}
    receipt = {"sourceCommit": source, "sourceSha256": identity["source_sha256"],
               "binarySha256": identity["binary_sha256"], "identifier": QA_ID,
               "version": version, "profile": "release", "platform": identity["platform"], "closed": False}
    try:
        with NativeHarness(cfg, case_dir, shared_data_env=isolated) as harness:
            require(all(os.environ.get(key) == value for key, value in isolated.items()),
                    "unexpected profile override")
            session = harness.create_session()
            try:
                exercise(session, case_dir, cfg, origin, receipt, data, case)
                receipt["currentStep"] = ["exit", "normal-close"]
                session.application_restart_observation = {}
                processes = {}
                if linux:
                    from native_application_shutdown import linux_storage_processes
                    from native_window_close_x11 import owned_application_pid
                    processes = linux_storage_processes(harness.driver, binary)
                    owner = owned_application_pid(binary, processes)
                    observed = set()
                    for pid, stamp in processes.items():
                        proc = Path("/proc") / str(pid)
                        observed.add((proc / "exe").resolve(strict=True).name)
                        fields = (proc / "stat").read_text().rsplit(")", 1)[1].split()
                        require(fields[0] != "Z" and fields[19] == stamp, "storage owner changed")
                    require({"WebKitWebProcess", "WebKitNetworkProcess"} <= observed,
                            "missing historical WebKit child")
                    receipt["webkitStorage"] = True
                closed = close_application_window(
                    session, timeout=30, browser_origin=None if linux else origin,
                    processes=processes if linux else None,
                    expect_exit_confirmation={
                        "title": "Exit",
                        "message": "There are 2 open tabs. Exit Taomni and close them?",
                        "confirm_label": "Exit",
                    },
                )
                session.session_id = None
                shutdown = wait_for_application_shutdown(harness.driver, session, processes)
                if linux:
                    require(closed and closed.get("pid") == owner and closed.get("window_closed") is True
                            and closed.get("transport") == "X11 window-manager close",
                            "historical X11 client did not close normally")
                    receipt["nativeClose"] = True
                    require(shutdown.get("process_ids") == sorted(processes)
                            and not linux_storage_processes(harness.driver, binary),
                            "historical WebKit processes did not exit")
                    receipt["linuxWriterExited"] = True
                receipt["closed"] = True
                receipt.pop("currentStep")
            except BaseException:
                if session.session_id:
                    try:
                        session.screenshot(case_dir / "legacy-failure.png")
                    except Exception:
                        pass
                raise
            finally:
                session.close()
    finally:
        (case_dir / "writer.json").write_text(json.dumps(receipt, sort_keys=True, indent=2), "utf-8")


if __name__ == "__main__":
    write_profile(json.load(sys.stdin))
