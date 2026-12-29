"""Controlled browser origin, auth/cookie/download fixtures and system-URL recorder.

Native mode serves loopback HTTP pages, auth/cookie state, download variants,
periodic/stream/WebSocket probes and app/custom/system forward proxies, and
records every request independently so cases can prove navigation, identity,
route attribution, zero-request restore and download bytes.  Browser mode seeds
the trusted shell's browser stub with the same page metadata and never claims
native network, WebView or OS evidence.  Both modes receive a per-case ``$BROWSER``
recorder and isolated download directory.
"""
from __future__ import annotations

import json
import os
import platform
import socket
import stat
from pathlib import Path
from uuid import uuid4

from . import browser_pages as pages
from . import browser_http
from . import gtk_link_observation
from . import windows_handoff_observation
from . import browser_route_origin
from . import platform_workspace_root

# Kept for compatibility with fixtures that imported these names.
DOWNLOAD_BYTES = pages.DOWNLOAD_BYTES
DOWNLOAD_SHA256 = pages.PAYLOAD_META["download"]["sha256"]
PAGES = pages.PAGES

HERE = Path(__file__).resolve()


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
    origin_host = "127.0.0.1"
    fixtures = getattr(ctx, "fixtures", None)
    if fixtures is None:
        fixtures = getattr(ctx, "case", {}).get("fixtures", ())
    if native and platform.system() == "Linux" and "browser_system_proxy" in fixtures:
        # Pair with browser_system_proxy's NO_PROXY=127.0.0.1 (WebKitWebDriver
        # inspector exemption): keep the origin on 127.0.0.2 so any accidental
        # environment-proxy fallback still routes through the system proxy.
        origin_host = "127.0.0.2"
    servers = browser_http.BrowserServers(ctx.case_dir, nonce, origin_host=origin_host,
                                          hold_slow=native and ctx.case_id == "TC-BROWSER-002",
                                          observe_store=native and ctx.case_id == "TC-BROWSER-010" and "reset_db" in getattr(ctx, "fixtures", ()))
    ctx.browser_site_servers = servers
    servers.linux_upgrade = (native and platform.system() == "Linux"
                             and ctx.case_id == "TC-BV2-UPGRADE-002" and "browser_pre_v2" in fixtures)
    if native:
        browser_route_origin.configure_origin(ctx, servers)
        if platform.system() == "Windows" and ctx.case_id == "TC-BROWSER-052":
            from .browser_slow_transfer import DownloadBarrier
            servers.download_barrier = DownloadBarrier()
    # A loopback port that is guaranteed closed: bound then released, so the
    # port is not listening when a navigation attempts to connect.
    closed = socket.socket()
    closed.bind(("127.0.0.1", 0))
    closed_port = closed.getsockname()[1]
    closed.close()

    download_dir = (ctx.case_dir / "downloads").resolve()
    download_dir.mkdir(parents=True, exist_ok=True)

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
    previous_system_log = os.environ.get("TAOMNI_QA_SYSTEM_URL_LOG")
    os.environ["TAOMNI_QA_SYSTEM_URL_LOG"] = str(system_log.resolve())
    ctx.browser_site_previous_system_log = previous_system_log

    system = platform.system()
    gtk_link_observation.arm(ctx, servers.origin, native=native, system=system)
    windows_handoff_observation.arm(ctx, native=native, system=system)

    if native and ctx.case_id == "TC-BROWSER-018":
        ctx.browser_site_previous_popup_log = os.environ.get("TAOMNI_QA_POPUP_LOG")
        os.environ["TAOMNI_QA_POPUP_LOG"] = str((ctx.case_dir / "popup-evidence.jsonl").resolve())

    if native:
        platform_workspace_root.setup(ctx)
    else:
        scenario = {
            "version": 1,
            "origin": servers.origin,
            "nonce": nonce,
            "download": {
                "name": pages.DOWNLOAD_NAME,
                "size": len(pages.DOWNLOAD_BYTES),
                "sha256": pages.PAYLOAD_META["download"]["sha256"],
                # Enough transfer time for the stub pause/resume/cancel steps;
                # never used as native timing evidence.
                "slowMs": 12000 if ctx.case_id == "TC-BROWSER-039" else 1500,
            },
            "closedPort": closed_port,
            "pages": {path: {"title": title, "heading": heading, "testid": testid}
                      for path, (title, heading, testid) in pages.PAGES.items()},
        }
        if ctx.case_id == "TC-BROWSER-002":
            scenario["holdSlowDocumentUntilStop"] = True
        # Browser-mode stub projection for the leave/reload confirmation case:
        # scenario knobs are read by browserStubClose.ts; native mode uses the
        # real Linux beforeunload probe or reports the platform fallback.
        if ctx.case_id in ("TC-BROWSER-014", "TC-BROWSER-015"):
            supported = ctx.case_id == "TC-BROWSER-014"
            scenario.update({
                "leave": [{"url": servers.origin + "/guard", "source": servers.origin}],
                "platformLeaveSupported": supported,
                "transferRequiresReload": True,
            })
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

    if not native and ctx.case_id == "TC-BV2-008":
        from ..offline_request_history import setup as observe_offline_settings
        observe_offline_settings(ctx)

    manifest = {
        "schema": "qa.browser-site.v2",
        "mode": "native" if native else "browser",
        "origin": servers.origin,
        "nonce": nonce,
        "serverLog": str(servers.log),
        "systemUrlLog": str(system_log),
        "downloadDir": str(download_dir),
        "closedPort": closed_port,
        "download": {"name": pages.DOWNLOAD_NAME, "size": len(pages.DOWNLOAD_BYTES),
                     "sha256": pages.PAYLOAD_META["download"]["sha256"]},
        **pages.PAYLOAD_META,
        "proxies": {
            role: {"url": servers.proxy_origins[role], "port": servers.proxy_ports[role]}
            for role in ("app", "custom", "system")
        },
        "cookies": {
            "auth": browser_http.AUTH_COOKIE,
            "authAlias": browser_http.AUTH_ALIAS,
            "persist": browser_http.PERSIST_COOKIE,
            "session": browser_http.SESSION_COOKIE,
        },
        "clickTargets": pages.click_targets(),
        "endpoints": {
            "home": "/", "downloads": "/downloads", "login": "/login",
            "loginPage": "/login", "logout": "/logout", "authExpire": "/auth/expire",
            "authDownload": "/auth/download", "oneTimePage": "/one-time",
            "exportPage": "/export", "exportDownload": "/export/download",
            "download": "/download", "noLength": "/download/no-length",
            "htmlDownload": "/download/html", "loginRedirect": "/download/login-redirect",
            "changed": "/download/changing", "slow": "/download/slow",
            "slowChanged": "/download/slow-changed",
            "range": "/download/range", "probePage": "/probe-page",
            "stream": "/stream", "websocket": "/ws",
            "cookieSet": "/cookie/set", "cookieCheck": "/cookie/check",
            "cookieClear": "/cookie/clear", "cookieExpire": "/cookie/expire",
        },
        "targets": {path: title for path, (title, _heading, _testid) in pages.PAGES.items()},
    }
    manifest_path = ctx.case_dir / "browser-site-fixture.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    meta = pages.PAYLOAD_META
    proxy_kind = getattr(servers, "route_proxy_kind", "http")
    ctx.values.update(
        browser_site_proxy_kind=proxy_kind,
        browser_site_proxy_kind_position="last" if proxy_kind == "socks5" else "first",
        browser_site_origin=servers.origin,
        browser_site_log=str(servers.log),
        browser_site_manifest=str(manifest_path),
        browser_site_nonce=nonce,
        browser_site_download_dir=str(download_dir),
        browser_site_system_log=str(system_log),
        browser_site_closed_port=str(closed_port),
        browser_site_proxy_app_port=str(servers.proxy_ports["app"]),
        browser_site_proxy_custom_port=str(servers.proxy_ports["custom"]),
        browser_site_proxy_system_port=str(servers.proxy_ports["system"]),
        browser_site_proxy_app_url=servers.proxy_origins["app"],
        browser_site_proxy_custom_url=servers.proxy_origins["custom"],
        browser_site_proxy_system_url=servers.proxy_origins["system"],
        browser_site_login_page_sha256=meta["login_page"]["sha256"],
        browser_site_login_page_name=meta["login_page"]["name"],
        browser_site_download_name=pages.DOWNLOAD_NAME,
        browser_site_download_sha256=meta["download"]["sha256"],
        browser_site_download_size=str(meta["download"]["size"]),
    )
    for key, value in meta.items():
        if key == "download":
            continue
        family = "login" if key == "login_page" else key
        for suffix in ("name", "sha256", "size"):
            ctx.values[f"browser_site_download_{family}_{suffix}"] = str(value[suffix])
    ctx.values["browser_site_download_changed_name"] = pages.CHANGED_NAME
    ctx.values["browser_site_download_changed_size"] = str(len(pages.CHANGED_A_BYTES))


def teardown(ctx):
    traffic = getattr(ctx, "offline_policy_traffic", None)
    if traffic is not None:
        traffic.close()
    gtk_link_observation.disarm(ctx)
    windows_handoff_observation.disarm(ctx)
    browser_route_origin.restore_origin(ctx)
    servers = getattr(ctx, "browser_site_servers", None)
    if servers:
        servers.close()
    if hasattr(ctx, "browser_site_previous_browser"):
        previous = ctx.browser_site_previous_browser
        if previous is None:
            os.environ.pop("BROWSER", None)
        else:
            os.environ["BROWSER"] = previous
    if hasattr(ctx, "browser_site_previous_system_log"):
        previous_log = ctx.browser_site_previous_system_log
        if previous_log is None:
            os.environ.pop("TAOMNI_QA_SYSTEM_URL_LOG", None)
        else:
            os.environ["TAOMNI_QA_SYSTEM_URL_LOG"] = previous_log
    if hasattr(ctx, "browser_site_previous_popup_log"):
        previous_popup_log = ctx.browser_site_previous_popup_log
        if previous_popup_log is None:
            os.environ.pop("TAOMNI_QA_POPUP_LOG", None)
        else:
            os.environ["TAOMNI_QA_POPUP_LOG"] = previous_popup_log
    if hasattr(ctx, "browser_site_previous_path"):
        os.environ["PATH"] = ctx.browser_site_previous_path
    if ctx.cfg["app"]["mode"] == "native":
        platform_workspace_root.teardown(ctx)
