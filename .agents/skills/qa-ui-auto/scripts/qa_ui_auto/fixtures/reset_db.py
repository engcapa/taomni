"""Reset Taomni persistent state per case.

Browser mode: clear localStorage keys (taomni.sessions.v1, taomni.groups.v1,
taomni.tunnels.v1, taomni.appTheme.v1, taomni.terminalProfile.v1, taomni.compactMode,
taomni.sftp.*).

Native mode: clear only the QA application's state under the current run's
verified data/config/cache roots, including Linux's taomni configuration and
cache namespaces. Never resolve or clear the production profile.
"""

from __future__ import annotations

import errno
import json
import os
import platform
import shutil
import time
import urllib.error
from pathlib import Path
from typing import Any

from native_build import QA_APP_ID
from tauri_webdriver import WebDriverError, native_isolation_env

LOCAL_STORAGE_KEYS = [
    "taomni.module-catalog-source.v1",
    "taomni.preview.marketplace.v1",
    "taomni.preview.module-downloads.v1",
    "taomni.preview.module-network.v1",
    "taomni.preview.module-network-fail-once",
    "taomni.preview.modules.v1",
    "taomni.preview.modules.sockscap.v1",
    "taomni.plugin-tabs.v1",
    "taomni.plugin-registry-revision.v1",
    "qa.recovery.bootstrap",
    "taomni.qa.backup.v1",
    "taomni.backup.policy",
    "taomni.welcome.directoryUsage.v1",
    "taomni.welcome.sessionResume.v1",
    "taomni.welcome.sessionResumeRevision.v1",
    "taomni.welcome.sessionResumeSequence.v1",
    "taomni.welcome.sessionResumeCleared.v1",
    "taomni.sessions.v1",
    "taomni.groups.v1",
    "taomni.tunnels.v1",
    "taomni.appTheme.v1",
    "taomni.terminalProfile.v1",
    "taomni.compactMode",
    "taomni.stub.sdkRegistry.v1",
    "taomni.ai.config.v1",
    "taomni.platformWorkspaces.v1",
    "taomni.workspaceDocuments.recovery.v1",
    "taomni.platform.rightContextWidth.v1",
    "taomni.mergeToolWindowRail",
    "taomni.sidebarCollapsed",
    "taomni.sidebarCollapsedByGroup.v1",
    "taomni.quickConnectVisible",
    "taomni.uiFontFamily",
    "taomni.uiFontSize",
    "taomni.terminalSplitLayout",
    "taomni.recentWorkspaces.v1",
    "taomni.fileOpen.preferences.v1",
    "taomni.core.localHtmlAccess.v1",
    "taomni.viewer.tabs.v1",
    "taomni.viewer.drafts.v1",
]
LOCAL_STORAGE_PREFIXES = [
    "taomni.mail.archive.",
    "taomni.sftp.",
    "taomni.tab.",
    "taomni.recent.",
    "taomni.codeWorkspace.",
]

# WebView2 can mutate its LevelDB/profile directory while EdgeDriver is
# acknowledging session deletion. These Windows errors are transient only for
# this already-validated run-owned profile; unrelated filesystem errors must
# still fail setup instead of being hidden.
_WINDOWS_PROFILE_TRANSIENT_ERRORS = {2, 3, 5, 32, 33, 145}


def setup(ctx: Any) -> None:
    cfg = getattr(ctx, "cfg", {}) or {}
    mode = (cfg.get("app") or {}).get("mode", "browser")
    if mode == "browser":
        _reset_browser(ctx)
    else:
        _reset_native(ctx)


def teardown(ctx: Any) -> None:
    # No-op; setup before next case is enough for clean isolation.
    return None


def _reset_browser(ctx: Any) -> None:
    """Reset once per isolated case, preserving state during reload/reopen checks.

    Each runner case owns a fresh browser context. A sessionStorage marker
    prevents the init script from deleting the very persistence being tested
    on subsequent navigation in that case. It never escapes the case context.
    """
    page = getattr(ctx, "page", None)
    if page is None:
        return
    keys_payload = LOCAL_STORAGE_KEYS
    prefixes_payload = LOCAL_STORAGE_PREFIXES
    init_script = (
        "(() => { "
        "try { if (sessionStorage.getItem('qa-ui-auto.reset-complete')) return; "
        "sessionStorage.setItem('qa-ui-auto.reset-complete', '1'); } catch (_) { return; } "
        "const keys = " + repr(keys_payload) + ";"
        "const prefixes = " + repr(prefixes_payload) + ";"
        "try { for (const k of keys) localStorage.removeItem(k); }"
        " catch (_) {} "
        "try { for (let i = localStorage.length - 1; i >= 0; i--) {"
        "  const k = localStorage.key(i);"
        "  if (k && prefixes.some((p) => k.startsWith(p))) {"
        "    localStorage.removeItem(k);"
        "  } } }"
        " catch (_) {} "
        "})();"
    )
    # The page may already have something open; clear immediately too.
    try:
        page.context.add_init_script(init_script)  # type: ignore[attr-defined]
    except Exception:  # noqa: BLE001
        pass
    try:
        page.evaluate(init_script)  # type: ignore[attr-defined]
    except Exception:  # noqa: BLE001
        pass


def _native_profile_targets(ctx: Any) -> list[Path]:
    report_root = getattr(ctx, "report_root", None)
    if report_root is None:
        raise RuntimeError("reset_db requires a native run directory; refusing profile cleanup")
    expected = native_isolation_env(Path(report_root))
    if any(os.environ.get(key) != value for key, value in expected.items()):
        raise RuntimeError("reset_db requires the current run's native isolation environment")
    targets = [Path(value) / QA_APP_ID for value in set(expected.values())]
    # Linux config/cache helpers use XDG_*/taomni directly, outside the
    # Tauri application ID. AI gateway cases leave a loopback app proxy here;
    # retaining it after the fixture closes breaks subsequent network cases.
    for key in ("XDG_CONFIG_HOME", "XDG_CACHE_HOME"):
        if key in expected:
            targets.append(Path(expected[key]) / "taomni")
    # Validate every target before deleting any; rmtree does not follow child symlinks.
    if any(target.resolve() != target for target in targets):
        raise RuntimeError("reset_db refuses symlinked QA profile paths")
    return targets


def _reset_native(ctx: Any) -> None:
    targets = _native_profile_targets(ctx)
    for target in targets:
        _remove_native_profile(target)


def reset_case_renderer(ctx: Any, session: Any, fixtures: list[str], tooling_java_home: str | None) -> float | None:
    """Reset only the persistent WKWebView belonging to an isolated QA case."""
    if platform.system() != "Darwin" or "reset_db" not in fixtures:
        return None
    started = time.monotonic()
    reset_native_renderer(ctx, session, tooling_java_home=tooling_java_home)
    return time.monotonic() - started


def reset_native_renderer(ctx: Any, session: Any, timeout_sec: float = 20.0,
                          tooling_java_home: str | None = None) -> None:
    """Reset macOS WKWebView state once before this case's steps.

    WKWebView's persistent website data store can outlive the run-owned app
    directories. Clear Taomni's renderer namespace in the verified QA session,
    restore the current case's tooling JDK, then reload renderer singletons.
    Later reloads in the case must retain state for persistence assertions.
    """
    targets = _native_profile_targets(ctx)
    # Remove any Notepad disk backups/sessions written during the pre-reset
    # WKWebView boot window before reloading, otherwise startup recovery
    # restores the previous case's unsaved tab from disk back into localStorage.
    for target in targets:
        notepad_dir = target / "notepad"
        if notepad_dir.exists():
            _remove_native_profile(notepad_dir)
    session.execute(
        "const keys = " + json.dumps(LOCAL_STORAGE_KEYS) + ";"
        "const prefixes = " + json.dumps(["taomni."]) + ";"
        "for (const key of keys) localStorage.removeItem(key);"
        "for (let i = localStorage.length - 1; i >= 0; i--) {"
        " const key = localStorage.key(i);"
        " if (key && prefixes.some(prefix => key.startsWith(prefix))) localStorage.removeItem(key);"
        "}"
        "const toolingJavaHome = " + json.dumps(tooling_java_home) + ";"
        "if (toolingJavaHome) localStorage.setItem('taomni.codeWorkspace.lspJavaHome.v1', toolingJavaHome);"
        "window.__QA_UI_AUTO_RESET_PENDING__ = true;"
        "window.setTimeout(() => window.location.reload(), 0); return true;"
    )
    end = time.monotonic() + timeout_sec
    last_error = "new document is not mounted"
    while time.monotonic() < end:
        try:
            ready = session.execute(
                "return window.__QA_UI_AUTO_RESET_PENDING__ !== true && "
                "document.readyState === 'complete' && !!document.querySelector('#root > *');"
            )
        except (WebDriverError, urllib.error.URLError, OSError, json.JSONDecodeError) as exc:
            last_error = str(exc)
        else:
            if ready is True:
                session.install_console_hook()
                return
        time.sleep(max(0.0, min(0.1, end - time.monotonic())))
    raise WebDriverError(f"reset_db renderer reload did not complete within {timeout_sec:.1f}s: {last_error}")


def _remove_native_profile(target: Path, timeout_sec: float = 10.0) -> None:
    """Remove one run-owned profile after the previous WebView exits.

    EdgeDriver can acknowledge DELETE /session shortly before WebView2 releases
    chrome_debug.log. Retrying the same already-validated profile keeps case
    isolation deterministic without broadening the cleanup boundary.
    """
    # Native Rust can write mail-cache paths longer than MAX_PATH even when
    # Python's normal Win32 namespace cannot address those files. Keep the
    # validated target unchanged and use its verbatim equivalent for cleanup.
    if os.name == "nt":
        raw = os.path.abspath(target)
        if not raw.startswith("\\\\?\\"):
            raw = "\\\\?\\UNC\\" + raw[2:] if raw.startswith("\\\\") else "\\\\?\\" + raw
        target = Path(raw)
    deadline = time.monotonic() + timeout_sec
    while target.exists():
        try:
            shutil.rmtree(target)
            return
        except OSError as error:
            # A concurrent WebView2 cleanup can remove the file between
            # rmtree's scan and unlink, or briefly leave the directory nonempty
            # while releasing a handle. Treat only those known transient cases
            # as retryable and re-check the validated target boundary.
            winerror = getattr(error, "winerror", None)
            # POSIX: the exiting app can still create files (SQLite journals,
            # WebKit caches) while rmtree walks, leaving ENOTEMPTY/EBUSY.
            transient = isinstance(error, (FileNotFoundError, PermissionError)) or (
                winerror in _WINDOWS_PROFILE_TRANSIENT_ERRORS
            ) or getattr(error, "errno", None) in (errno.ENOTEMPTY, errno.EBUSY)
            if not transient:
                raise
            if not target.exists():
                return
            if time.monotonic() >= deadline:
                raise
            time.sleep(min(0.2, max(0.0, deadline - time.monotonic())))
