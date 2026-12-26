"""Observers and real OS input for the controlled browser origin fixture.

Native mode reads the independent loopback origin/proxy JSONL log and dispatches
real OS pointer input at fixture-known page coordinates relative to the shell's
native-view slot.  Browser mode only reads the browser stub's request projection
or clicks a stub DOM control; it never claims native network, identity, proxy or
OS-input evidence.
"""
from __future__ import annotations

import json
import os
import platform
import re
import shutil
import subprocess
import time
from pathlib import Path
from typing import Any, Callable
from urllib.parse import urlsplit

from .browser_x11_client_geometry import read as _window_geometry, require_same as _require_same_client
from .steps import StepError

REQUESTS_KEYS = {
    "path", "query_contains", "tag", "method", "route", "role", "identity",
    "auth", "persist", "session", "cookie", "has_cookie", "cookie_valid", "stale_auth",
    "authorization", "status", "range_contains", "if_range_contains", "count", "at_least", "at_most",
    "timeout_sec", "log",
}
EVENTS_KEYS = {
    "event", "path", "tag", "method", "route", "role", "status",
    "count", "at_least", "at_most", "timeout_sec", "log",
}
QUIESCENT_KEYS = {
    "path", "tag", "event", "method", "route", "role", "idle_ms", "settle_ms",
    "timeout_sec", "log",
}
BROWSER_REQUESTS_KEYS = {"path", "url_contains", "count", "at_least", "at_most", "timeout_sec"}
SITE_CLICK_KEYS = {"linux_shift", "browser_selector", "native_page", "native_target", "settle_ms", "timeout_sec"}
SITE_TYPE_KEYS = {"native_page", "native_target", "keys", "click", "settle_ms", "timeout_sec"}


def _is_dict(args: Any) -> bool:
    return isinstance(args, dict)


def _validate_keys(verb: str, args: Any, allowed: set[str]) -> dict:
    if not _is_dict(args):
        raise StepError(f"{verb}: expected a mapping")
    extra = set(args) - allowed
    if extra:
        raise StepError(f"{verb}: unsupported argument(s): {sorted(extra)}")
    return args


def _validate_counts(verb: str, args: dict) -> None:
    count, least, most = args.get("count"), args.get("at_least"), args.get("at_most")
    for name, value in (("count", count), ("at_least", least), ("at_most", most)):
        if value is not None and (type(value) is not int or value < 0):
            raise StepError(f"{verb}: {name} must be a non-negative integer")
    if count is not None and (least is not None or most is not None):
        raise StepError(f"{verb}: count cannot be combined with at_least/at_most")
    if count is None and least is None and most is None:
        raise StepError(f"{verb}: requires count, at_least or at_most")
    if least is not None and most is not None and least > most:
        raise StepError(f"{verb}: at_least cannot exceed at_most")
    timeout = args.get("timeout_sec")
    if timeout is not None and (type(timeout) not in (int, float) or timeout <= 0):
        raise StepError(f"{verb}: timeout_sec must be positive")


def _read_manifest(ctx: Any) -> dict:
    path = Path(ctx.case_dir) / "browser-site-fixture.json"
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise StepError(f"browser fixture manifest unavailable: {error}") from error
    if value.get("schema") not in ("qa.browser-site.v1", "qa.browser-site.v2"):
        raise StepError("browser fixture manifest is from an unsupported schema")
    return value


def _read_events(log_path: Path) -> list[dict]:
    try:
        raw = log_path.read_text(encoding="utf-8")
    except FileNotFoundError as error:
        raise StepError(f"browser fixture log missing: {log_path}") from error
    events: list[dict] = []
    for line in raw.splitlines():
        if not line.strip():
            continue
        try:
            value = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(value, dict):
            events.append(value)
    return events


def _record(ctx: Any, receipt: dict) -> None:
    with (Path(ctx.case_dir) / "browser-site-observations.jsonl").open("a", encoding="utf-8") as stream:
        stream.write(json.dumps(receipt, ensure_ascii=False) + "\n")


def _filter_fields(args: dict, allowed: tuple[str, ...]) -> dict:
    return {key: args[key] for key in allowed if key in args}


def _match_common(record: dict, args: dict) -> bool:
    if "path" in args and record.get("path") != args["path"]:
        return False
    if "method" in args and str(record.get("method", "")).upper() != str(args["method"]).upper():
        return False
    if "tag" in args and record.get("tag") != args["tag"]:
        return False
    if "route" in args and args["route"] != "any":
        via = record.get("via") if record.get("via") is not None else record.get("server")
        if via != args["route"]:
            return False
    if "role" in args and args["role"] != "any" and record.get("role") != args["role"]:
        return False
    if "status" in args and record.get("status") != args["status"]:
        return False
    return True


def _match_request(record: dict, args: dict) -> bool:
    if not _match_common(record, args):
        return False
    if "query_contains" in args and args["query_contains"] not in str(record.get("query") or ""):
        return False
    if "identity" in args and record.get("identity") != args["identity"]:
        return False
    if "range_contains" in args and args["range_contains"] not in str(record.get("range") or ""):
        return False
    if "if_range_contains" in args and args["if_range_contains"] not in str(record.get("if_range") or ""):
        return False
    for key in ("auth", "persist", "session", "cookie", "has_cookie", "cookie_valid", "stale_auth", "authorization"):
        if key in args and bool(record.get(key)) is not bool(args[key]):
            return False
    return True


def _summarize(records: list[dict]) -> list[dict]:
    keys = ("seq", "method", "path", "query", "via", "identity", "status", "range", "if_range", "tag", "event")
    return [{key: record.get(key) for key in keys if record.get(key) is not None} for record in records[-8:]]


def _poll_count(ctx: Any, verb: str, args: dict, fetch: Callable[[], list[dict]],
                match: Callable[[dict], bool]) -> tuple[int, list[dict]]:
    count, least, most = args.get("count"), args.get("at_least"), args.get("at_most")
    default_timeout = 1.5 if count == 0 else 15.0
    timeout = float(args.get("timeout_sec", default_timeout))
    started = time.monotonic()
    deadline = started + timeout
    last: list[dict] = []
    while True:
        matched = [record for record in fetch() if match(record)]
        last = matched
        observed = len(matched)
        if count is not None:
            if observed > count:
                raise StepError(f"{verb}: expected exactly {count} matching record(s), observed {observed}: {_summarize(matched)}")
            if observed == count:
                if count > 0:
                    return observed, matched
                if time.monotonic() >= deadline:
                    return observed, matched
            elif time.monotonic() >= deadline:
                raise StepError(f"{verb}: expected exactly {count} matching record(s), observed {observed}: {_summarize(matched)}")
        else:
            too_many = most is not None and observed > most
            enough = least is None or observed >= least
            if too_many:
                raise StepError(f"{verb}: expected at most {most} matching record(s), observed {observed}: {_summarize(matched)}")
            if enough and most is None:
                return observed, matched
            if time.monotonic() >= deadline:
                if enough:
                    return observed, matched
                raise StepError(f"{verb}: expected at least {least} matching record(s), observed {observed}: {_summarize(matched)}")
        time.sleep(0.1)


def _require_native_manifest(ctx: Any) -> dict:
    manifest = _read_manifest(ctx)
    if manifest.get("mode") != "native":
        raise StepError("real origin/proxy/identity evidence requires native mode; the browser stub cannot certify it")
    return manifest


# ── origin/proxy request assertions (native-only) ───────────────────────

def assert_site_requests(ctx: Any, args: Any) -> str:
    args = _validate_keys("assert_site_requests", args, REQUESTS_KEYS)
    _validate_counts("assert_site_requests", args)
    manifest = _require_native_manifest(ctx)
    log = Path(args.get("log") or manifest["serverLog"])
    role = args.get("role", "origin")
    filters = dict(args)
    filters["role"] = role
    count, matched = _poll_count(
        ctx, "assert_site_requests", args,
        lambda: [record for record in _read_events(log) if record.get("event") == "request"],
        lambda record: _match_request(record, filters),
    )
    receipt = {"verb": "assert_site_requests", "args": args, "role": role, "observed": count,
               "seqs": [record.get("seq") for record in matched], "source": str(log), "passed": True}
    _record(ctx, receipt)
    return f"origin/proxy log observed {count} matching request(s) for {_filter_fields(args, ('path', 'method', 'route', 'role', 'identity', 'auth', 'persist', 'session', 'tag'))}"


# ── generic log event assertions (native-only) ──────────────────────────

def assert_site_events(ctx: Any, args: Any) -> str:
    args = _validate_keys("assert_site_events", args, EVENTS_KEYS)
    if not isinstance(args.get("event"), str) or not args["event"]:
        raise StepError("assert_site_events: event is required")
    _validate_counts("assert_site_events", args)
    manifest = _require_native_manifest(ctx)
    log = Path(args.get("log") or manifest["serverLog"])
    count, matched = _poll_count(
        ctx, "assert_site_events", args,
        lambda: _read_events(log),
        lambda record: record.get("event") == args["event"] and _match_common(record, args),
    )
    receipt = {"verb": "assert_site_events", "args": args, "observed": count,
               "events": _summarize(matched), "source": str(log), "passed": True}
    _record(ctx, receipt)
    return f"origin/proxy log observed {count} {args['event']!r} event(s)"


# ── quiescence: no new matching log records for an idle window ──────────

def assert_site_quiescent(ctx: Any, args: Any) -> str:
    args = _validate_keys("assert_site_quiescent", args, QUIESCENT_KEYS)
    if not any(key in args for key in ("path", "tag", "event", "route", "role")):
        raise StepError("assert_site_quiescent: requires at least one of path, tag, event, route or role")
    idle_ms = args.get("idle_ms", 1200)
    settle_ms = args.get("settle_ms", 0)
    timeout = args.get("timeout_sec", max(5.0, (idle_ms + settle_ms) / 1000.0 + 5.0))
    for name, value in (("idle_ms", idle_ms), ("settle_ms", settle_ms)):
        if type(value) not in (int, float) or value < 0:
            raise StepError(f"assert_site_quiescent: {name} must be non-negative")
    if type(timeout) not in (int, float) or timeout <= 0:
        raise StepError("assert_site_quiescent: timeout_sec must be positive")
    manifest = _require_native_manifest(ctx)
    log = Path(args.get("log") or manifest["serverLog"])
    started = time.monotonic()
    deadline = started + float(timeout)
    if settle_ms:
        time.sleep(float(settle_ms) / 1000.0)
    baseline = len(_read_events(log))
    idle_sec = float(idle_ms) / 1000.0
    last_change = time.monotonic()
    observed = 0
    new_records: list[dict] = []
    while True:
        events = _read_events(log)
        new_records = events[baseline:]
        matched = [record for record in new_records if (("event" not in args or record.get("event") == args["event"])
                                                         and _match_common(record, args))]
        if len(matched) != observed:
            observed = len(matched)
            last_change = time.monotonic()
        now = time.monotonic()
        if observed == 0 and now - started >= idle_sec and now - last_change >= idle_sec:
            break
        if observed > 0 and now - last_change >= idle_sec:
            receipt = {"verb": "assert_site_quiescent", "args": args, "passed": False,
                       "new_events": _summarize(matched), "baseline": baseline, "source": str(log)}
            _record(ctx, receipt)
            raise StepError(f"assert_site_quiescent: {observed} new matching record(s) arrived during the idle window: {_summarize(matched)}")
        if now >= deadline:
            receipt = {"verb": "assert_site_quiescent", "args": args, "passed": False,
                       "new_events": _summarize(matched), "baseline": baseline, "source": str(log)}
            _record(ctx, receipt)
            raise StepError(f"assert_site_quiescent: activity did not become quiescent within {timeout}s: {_summarize(matched)}")
        time.sleep(0.08)
    receipt = {"verb": "assert_site_quiescent", "args": args, "passed": True, "baseline": baseline,
               "new_events": [], "idle_ms": idle_ms, "source": str(log)}
    _record(ctx, receipt)
    return f"origin/proxy log stayed quiescent for {idle_ms}ms ({_filter_fields(args, ('path', 'tag', 'event', 'route', 'role'))})"


# ── cross-mode browser request count ────────────────────────────────────

def _validate_browser_request_args(args: Any) -> dict:
    args = _validate_keys("assert_browser_requests", args, BROWSER_REQUESTS_KEYS)
    if "path" not in args and "url_contains" not in args:
        raise StepError("assert_browser_requests: requires path or url_contains")
    _validate_counts("assert_browser_requests", args)
    return args


def assert_browser_requests_browser(ctx: Any, args: Any) -> str:
    args = _validate_browser_request_args(args)
    if getattr(ctx, "dry_run", False):
        return "dry-run: browser request projection not observed"

    def fetch() -> list[dict]:
        raw = ctx.page.evaluate("() => (window.__taomniBrowserQa && window.__taomniBrowserQa.requests) || []")
        if not isinstance(raw, list):
            return []
        return [{"url": str(entry.get("url", ""))} for entry in raw if isinstance(entry, dict)]

    def match(entry: dict) -> bool:
        url = entry["url"]
        if "url_contains" in args and args["url_contains"] not in url:
            return False
        if "path" in args:
            try:
                path = urlsplit(url).path
            except ValueError:
                return False
            if path != args["path"]:
                return False
        return True

    count, matched = _poll_count(ctx, "assert_browser_requests", args, fetch, match)
    receipt = {"verb": "assert_browser_requests", "mode": "browser-stub-projection", "args": args,
               "observed": count, "urls": [item["url"] for item in matched[-8:]], "passed": True}
    _record(ctx, receipt)
    return f"browser stub recorded {count} matching request projection(s) (not native network evidence)"


def assert_browser_requests_native(ctx: Any, args: Any) -> str:
    args = _validate_browser_request_args(args)
    manifest = _require_native_manifest(ctx)
    log = Path(manifest["serverLog"])

    def match(record: dict) -> bool:
        if record.get("event") != "request" or record.get("role") != "origin":
            return False
        if "path" in args and record.get("path") != args["path"]:
            return False
        if "url_contains" in args:
            haystack = str(record.get("path") or "") + ("?" + str(record.get("query")) if record.get("query") else "")
            if args["url_contains"] not in haystack:
                return False
        return True

    count, matched = _poll_count(ctx, "assert_browser_requests", args,
                                 lambda: _read_events(log), match)
    receipt = {"verb": "assert_browser_requests", "mode": "native-origin", "args": args,
               "observed": count, "seqs": [record.get("seq") for record in matched],
               "source": str(log), "passed": True}
    _record(ctx, receipt)
    return f"native origin log recorded {count} matching request(s)"


# ── real OS pointer click on a controlled native WebView page ───────────

NATIVE_PAGE_STATE_JS = r"""
(() => {
  const addr = document.querySelector('[data-testid="browser-address"]');
  const slot = document.querySelector('[data-testid="browser-native-view-slot"]');
  const content = document.querySelector('[data-testid="browser-content"]');
  const workspace = document.querySelector('[data-testid="browser-workspace"]');
  const tab = document.querySelector('[data-testid="browser-tab"][data-active="true"]');
  const el = slot || content;
  const r = el ? el.getBoundingClientRect() : null;
  return {
    address: addr ? addr.value : '',
    status: workspace ? workspace.getAttribute('data-status') : null,
    phase: tab ? tab.getAttribute('data-phase') : null,
    tabId: tab ? tab.getAttribute('data-tab-id') : null,
    slot: r ? {x: r.x, y: r.y, width: r.width, height: r.height} : null,
    viewport: {width: innerWidth, height: innerHeight},
  };
})()
"""


def _xdotool(*argv: str, timeout: float = 10.0) -> subprocess.CompletedProcess[str]:
    exe = shutil.which("xdotool")
    if not exe:
        raise StepError("browser_site_click: xdotool is required for real OS pointer input on Linux X11")
    return subprocess.run([exe, *argv], capture_output=True, text=True, timeout=timeout, check=False)


def _wid_number(value: str) -> int:
    text = value.strip()
    return int(text, 0) if text.lower().startswith("0x") else int(text, 0)


def _owned_window(application: Any, title: str) -> tuple[str, int]:
    # A GTK tooltip can disappear during XQueryTree. Discard partial output
    # and repeat only the read. Never replay an input or reuse an old owner.
    for attempt in range(3):
        search = _xdotool("search", "--onlyvisible", "--name", "^" + re.escape(title) + "$")
        if not search.returncode or "BadWindow" not in search.stderr or "X_QueryTree" not in search.stderr:
            break
        if attempt < 2:
            time.sleep(.05)
    if search.returncode:
        raise StepError(f"browser_site_click: no visible native window titled {title!r}: {search.stderr.strip()}")
    owned: list[tuple[str, int]] = []
    app_path = Path(application).resolve()
    for candidate in search.stdout.splitlines():
        candidate = candidate.strip()
        if not candidate:
            continue
        pid_res = _xdotool("getwindowpid", candidate)
        if pid_res.returncode:
            continue
        try:
            pid = int(pid_res.stdout.strip())
            exe = Path(f"/proc/{pid}/exe").resolve()
        except (ValueError, OSError):
            continue
        if exe == app_path:
            owned.append((candidate, pid))
    if len(owned) != 1:
        raise StepError(f"browser_site_click: expected one owned native window titled {title!r}, found {len(owned)}")
    return owned[0]


def _browser_click(ctx: Any, args: dict) -> str:
    selector = args.get("browser_selector")
    if not isinstance(selector, str) or not selector:
        raise StepError("browser_site_click: browser mode requires browser_selector (simulated stub link/input)")
    if getattr(ctx, "dry_run", False):
        return "dry-run: browser site click not dispatched"
    receipt = {"mode": "browser", "transport": "Playwright DOM click on browser stub control",
               "selector": selector, "target": None, "dispatched": False, "passed": False}
    try:
        locator = ctx.page.locator(selector).first
        locator.wait_for(state="visible", timeout=float(args.get("timeout_sec", 12)) * 1000)
        locator.click()
        receipt.update(dispatched=True, passed=True)
        return f"browser stub control {selector} clicked (simulated link/input; not OS input)"
    finally:
        with (Path(ctx.case_dir) / "browser-site-clicks.jsonl").open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(receipt, ensure_ascii=False) + "\n")


def _native_click(ctx: Any, args: dict) -> str:
    page = args.get("native_page")
    target_name = args.get("native_target")
    if not isinstance(page, str) or not page or not isinstance(target_name, str) or not target_name:
        raise StepError("browser_site_click: native mode requires native_page and native_target")
    system = platform.system()
    windows = system == "Windows"
    if system not in {"Darwin", "Linux", "Windows"}:
        raise StepError(f"browser_site_click: no OS pointer implementation for {system}")
    if system == "Linux" and (
        not os.environ.get("DISPLAY") or os.environ.get("GDK_BACKEND", "").split(",")[0] == "wayland"
    ):
        raise StepError("browser_site_click: real OS pointer input requires a Linux X11 display")
    manifest = _require_native_manifest(ctx)
    targets = manifest.get("clickTargets", {}).get(page, {})
    target = targets.get(target_name)
    if not isinstance(target, dict):
        raise StepError(f"browser_site_click: unknown native page target {page!r}/{target_name!r}")
    origin = manifest["origin"]
    timeout = float(args.get("timeout_sec", 15))
    settle_ms = int(args.get("settle_ms", 250))
    deadline = time.monotonic() + timeout
    state: dict | None = None
    last_error = "no observation"
    while time.monotonic() < deadline:
        try:
            state = ctx.session.execute("return (" + NATIVE_PAGE_STATE_JS.strip() + ");")
        except Exception as error:  # noqa: BLE001
            last_error = f"state read failed: {error}"
            time.sleep(0.15)
            continue
        if not isinstance(state, dict):
            last_error = f"unexpected page state {state!r}"
            time.sleep(0.15)
            continue
        address = str(state.get("address") or "")
        slot = state.get("slot") or {}
        parsed = urlsplit(address)
        same_page = parsed.path == page and f"{parsed.scheme}://{parsed.netloc}" == origin
        ready = state.get("phase") == "ready" and float(slot.get("width") or 0) > 0 and float(slot.get("height") or 0) > 0
        if same_page and ready and state.get("status") in (None, "ready"):
            break
        last_error = f"address={address!r} phase={state.get('phase')!r} status={state.get('status')!r} slot={slot}"
        time.sleep(0.15)
    else:
        raise StepError(f"browser_site_click: native controlled page {page} did not become ready on the view slot ({last_error})")
    assert state is not None
    if state.get("status") not in (None, "ready"):
        raise StepError(f"browser_site_click: browser workspace is not ready ({state.get('status')!r})")
    if settle_ms:
        time.sleep(settle_ms / 1000.0)
    state = ctx.session.execute("return (" + NATIVE_PAGE_STATE_JS.strip() + ");")
    slot = state.get("slot") or {}
    viewport = state.get("viewport") or {}
    if state.get("address") != address or state.get("status") not in (None, "ready"):
        raise StepError("browser_site_click: controlled page changed before input")
    if state.get("phase") != "ready" or float(slot.get("width") or 0) <= 0 or float(slot.get("height") or 0) <= 0:
        raise StepError(f"browser_site_click: view slot changed before input: {state!r}")
    if int(slot["width"]) <= target["x"] or int(slot["height"]) <= target["y"]:
        raise StepError(f"browser_site_click: target {target_name} lies outside the native view slot {slot}")
    vx = float(slot["x"]) + float(target["x"])
    vy = float(slot["y"]) + float(target["y"])
    if not (0 <= vx < viewport["width"] and 0 <= vy < viewport["height"]):
        raise StepError(f"browser_site_click: computed viewport point ({vx},{vy}) is outside {viewport}")
    if system == "Darwin":
        from .browser_macos_original_main import click_checked
        current = urlsplit(str(state.get("address") or ""))
        if current.path != page or f"{current.scheme}://{current.netloc}" != origin:
            raise StepError("browser_site_click: controlled page changed before input")
        point = {"x": vx, "y": vy, "viewport": viewport}
        receipt = {
            "mode": "native", "page": page, "target": target_name, "slot": slot,
            "viewport_point": point, "dispatched": False, "passed": False,
        }
        try:
            click_checked(ctx, point, receipt, state, NATIVE_PAGE_STATE_JS)
            receipt["passed"] = True
            return f"OS pointer clicked {page} target {target_name}"
        finally:
            with (Path(ctx.case_dir) / "browser-site-clicks.jsonl").open("a", encoding="utf-8") as stream:
                stream.write(json.dumps(receipt) + "\n")
    # Own the native top-level window before any pointer input.
    try:
        from native_pointer_buttons import _native_window
        window = _native_window(ctx.session)
    except Exception as error:  # noqa: BLE001
        raise StepError(f"browser_site_click: could not identify the owned native window: {error}") from error
    title = window.get("title")
    if not isinstance(title, str) or not title:
        raise StepError(f"browser_site_click: native window title unavailable: {window!r}")
    if windows:
        from .browser_windows_input import click_site
        return click_site(ctx, title, state, page, target_name, target)
    window_id, pid = _owned_window(ctx.session.application, title)
    geometry = _window_geometry(window_id)
    local_x = round(vx * geometry["width"] / viewport["width"])
    local_y = round(vy * geometry["height"] / viewport["height"])
    root_x, root_y = geometry["x"] + local_x, geometry["y"] + local_y
    receipt: dict[str, Any] = {
        "mode": "native", "transport": "X11 xdotool OS pointer on native browser WebView",
        "window_id": window_id, "pid": pid, "window_title": title, "window_geometry": geometry,
        "viewport": viewport, "slot": slot, "page": page, "target": target_name,
        "address": state.get("address"), "page_point": {"x": target["x"], "y": target["y"]},
        "viewport_point": {"x": round(vx, 1), "y": round(vy, 1)},
        "root_point": {"x": root_x, "y": root_y}, "dispatched": False, "passed": False,
        "started_at_unix_ms": round(time.time() * 1000),
    }
    try:
        activate = _xdotool("windowactivate", "--sync", window_id)
        if activate.returncode:
            raise StepError(f"browser_site_click: could not activate owned window: {activate.stderr.strip()}")
        time.sleep(0.12)
        active = _xdotool("getactivewindow")
        if active.returncode or _wid_number(active.stdout) != _wid_number(window_id):
            raise StepError(f"browser_site_click: owned window did not become active (observed {active.stdout.strip()!r}, expected {window_id!r})")
        _require_same_client(geometry, _window_geometry(window_id))
        from .browser_x11_target import confirm, lookup, original_slot_point
        from .fixtures.browser_pages import native_anchor_id
        from .fixtures.gtk_link_observation import original_socket_case
        anchor = native_anchor_id(page, target_name)
        scope = original_slot_point(anchor, geometry, viewport, slot, root_x, root_y)
        if scope is not None and not isinstance(state.get("tabId"), str):
            raise StepError("browser_site_click: original active tab unavailable")
        options = {"socket_child": True} if scope and original_socket_case(ctx, origin, page, target_name) else {}
        observed = lookup(pid, title, geometry, anchor, audit=receipt, slot_point=scope, **options)
        receipt["native_anchor_observation"] = observed[0]
        if observed[1] is not None:
            root_x, root_y = observed[1]
            receipt["root_point"] = {"x": root_x, "y": root_y}
        # `xdotool mousemove --sync` can block forever on Xvfb when pointer
        # motion events are coalesced; issue the move and verify the resulting
        # location explicitly below instead.
        moved = _xdotool("mousemove", str(root_x), str(root_y))
        if moved.returncode:
            raise StepError(f"browser_site_click: pointer move failed: {moved.stderr.strip()}")
        time.sleep(0.08)
        location = _xdotool("getmouselocation", "--shell")
        if location.returncode:
            raise StepError(f"browser_site_click: pointer location unavailable: {location.stderr.strip()}")
        fields = dict(line.split("=", 1) for line in location.stdout.splitlines() if "=" in line)
        try:
            actual = (int(fields["X"]), int(fields["Y"]))
        except (KeyError, ValueError) as error:
            raise StepError(f"browser_site_click: invalid pointer location {location.stdout!r}") from error
        if abs(actual[0] - root_x) > 1 or abs(actual[1] - root_y) > 1:
            raise StepError(f"browser_site_click: physical pointer at {actual}, expected {(root_x, root_y)}")
        receipt["pointer_location"] = {"x": actual[0], "y": actual[1]}
        if observed[0] == "exact":
            if options and not original_socket_case(ctx, origin, page, target_name):
                raise StepError("browser_site_click: original fixture ownership changed before input")
            confirm(observed, lookup(pid, title, geometry, anchor, slot_point=scope, **options))
        current = ctx.session.execute("return (" + NATIVE_PAGE_STATE_JS.strip() + ");")
        if not isinstance(current, dict):
            raise StepError("browser_site_click: original X11 document observations unavailable")
        address = urlsplit(str(current.get("address") or ""))
        active = _xdotool("getactivewindow")
        if (active.returncode or _wid_number(active.stdout) != _wid_number(window_id)
                or address.path != page or f"{address.scheme}://{address.netloc}" != origin
                or (scope is not None and (not state["tabId"] or current.get("tabId") != state["tabId"]
                    or current.get("slot") != slot or current.get("viewport") != viewport))
                or current.get("phase") != "ready" or current.get("status") not in (None, "ready")):
            raise StepError("browser_site_click: original X11 window or controlled document changed")
        if _owned_window(ctx.session.application, title) != (window_id, pid):
            raise StepError("browser_site_click: original X11 window owner changed; no click sent")
        _require_same_client(geometry, _window_geometry(window_id))
        receipt["linux_shift"] = args.get("linux_shift", False)
        clicked = _pointer_click(receipt["linux_shift"])
        if clicked.returncode:
            raise StepError(f"browser_site_click: OS pointer click failed: {clicked.stderr.strip()}")
        receipt.update(dispatched=True, passed=True,
                       finished_at_unix_ms=round(time.time() * 1000))
        return (f"native OS pointer clicked controlled page {page} target {target_name} "
                f"at root ({root_x},{root_y}) via one X11 xdotool click")
    finally:
        receipt["finished_at_unix_ms"] = receipt.get("finished_at_unix_ms") or round(time.time() * 1000)
        with (Path(ctx.case_dir) / "browser-site-clicks.jsonl").open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(receipt, ensure_ascii=False) + "\n")


def _pointer_click(shift: bool):
    if not shift:
        return _xdotool("click", "1")
    try:
        if _xdotool("keydown", "Shift_L").returncode:
            raise StepError("browser_site_click: could not press Shift")
        return _xdotool("click", "1")
    finally:
        if _xdotool("keyup", "Shift_L").returncode:
            raise StepError("browser_site_click: could not release Shift")


def browser_site_click_browser(ctx: Any, args: Any) -> str:
    args = _validate_keys("browser_site_click", args, SITE_CLICK_KEYS)
    if "linux_shift" in args:
        raise StepError("browser_site_click: linux_shift requires native mode")
    return _browser_click(ctx, args)


def browser_site_click_native(ctx: Any, args: Any) -> str:
    args = _validate_keys("browser_site_click", args, SITE_CLICK_KEYS)
    if not isinstance(args.get("linux_shift", False), bool):
        raise StepError("browser_site_click: linux_shift must be a boolean")
    return _native_click(ctx, args)


def browser_site_type_native(ctx: Any, args: Any) -> str:
    """Click a fixture target, then deliver real X11 XTest keys to the native page.

    ``click: false`` skips the pointer step so a case can prove that focus
    returned to the page (for example after cancelling a leave warning).
    """
    args = _validate_keys("browser_site_type", args, SITE_TYPE_KEYS)
    keys = args.get("keys")
    if not isinstance(keys, list) or not keys or not all(isinstance(key, str) and key for key in keys):
        raise StepError("browser_site_type: keys must be a non-empty list of key chords")
    do_click = args.get("click", True)
    if not isinstance(do_click, bool):
        raise StepError("browser_site_type: click must be a boolean")
    page = args.get("native_page")
    target = args.get("native_target")
    if not isinstance(page, str) or not page:
        raise StepError("browser_site_type: native_page is required")
    if do_click and (not isinstance(target, str) or not target):
        raise StepError("browser_site_type: clicking requires native_target")
    if target is not None and not isinstance(target, str):
        raise StepError("browser_site_type: native_target must be a string")
    if getattr(ctx, "dry_run", False):
        return "dry-run: native browser page keys not injected"
    if platform.system() != "Linux":
        raise StepError(
            f"browser_site_type: real OS keyboard input for native browser content is only implemented on Linux X11 "
            f"(got {platform.system()})"
        )
    if not os.environ.get("DISPLAY") or os.environ.get("GDK_BACKEND", "").split(",")[0] == "wayland":
        raise StepError("browser_site_type: real OS keyboard input requires a Linux X11 display")
    started = round(time.time() * 1000)
    receipt: dict[str, Any] = {
        "mode": "native", "transport": "X11 XTest keys on native browser WebView",
        "page": page, "target": target, "click": do_click,
        "keys": keys, "dispatched": False, "passed": False, "started_at_unix_ms": started,
    }
    try:
        if do_click:
            _native_click(ctx, {
                "native_page": page,
                "native_target": target,
                "settle_ms": args.get("settle_ms", 250),
                "timeout_sec": args.get("timeout_sec", 15),
            })
        state = ctx.session.execute("return (" + NATIVE_PAGE_STATE_JS.strip() + ");")
        if not isinstance(state, dict):
            raise StepError(f"browser_site_type: unexpected native page state {state!r}")
        address = str(state.get("address") or "")
        parsed = urlsplit(address)
        if parsed.path != page:
            raise StepError(
                f"browser_site_type: active native page {parsed.path!r} does not match expected {page!r}"
            )
        from native_pointer_buttons import _native_window
        window = _native_window(ctx.session)
        title = window.get("title")
        if not isinstance(title, str) or not title:
            raise StepError(f"browser_site_type: native window title unavailable: {window!r}")
        window_id, pid = _owned_window(ctx.session.application, title)
        activate = _xdotool("windowactivate", "--sync", window_id)
        if activate.returncode:
            raise StepError(f"browser_site_type: could not activate owned window: {activate.stderr.strip()}")
        focus = _xdotool("windowfocus", "--sync", window_id)
        if focus.returncode:
            raise StepError(f"browser_site_type: could not focus owned window: {focus.stderr.strip()}")
        time.sleep(0.12)
        from .native_steps import _inject_x11_keys
        _inject_x11_keys(keys)
        time.sleep(0.12)
        receipt.update(
            dispatched=True, passed=True, window_id=window_id, pid=pid,
            window_title=title, address=address,
            finished_at_unix_ms=round(time.time() * 1000),
        )
        return f"native OS keys {keys!r} injected into controlled page {page}"
    finally:
        receipt["finished_at_unix_ms"] = receipt.get("finished_at_unix_ms") or round(time.time() * 1000)
        with (Path(ctx.case_dir) / "browser-site-input.jsonl").open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(receipt, ensure_ascii=False) + "\n")


def assert_site_quiescent_browser(ctx: Any, args: Any) -> str:
    """Browser-mode projection of native origin quiescence (not network proof)."""
    args = _validate_keys("assert_site_quiescent", args, QUIESCENT_KEYS)
    unsupported = set(args) - {"path", "url_contains", "idle_ms", "timeout_sec"}
    if unsupported:
        raise StepError(
            "assert_site_quiescent(browser): only path/url_contains/idle_ms/timeout_sec "
            f"are projected by the browser stub; native-only keys: {sorted(unsupported)}"
        )
    if "path" not in args and "url_contains" not in args:
        raise StepError("assert_site_quiescent(browser): requires path or url_contains")
    idle_ms = args.get("idle_ms", 1200)
    if type(idle_ms) not in (int, float) or idle_ms < 0:
        raise StepError("assert_site_quiescent(browser): idle_ms must be non-negative")
    timeout = args.get("timeout_sec", max(5.0, idle_ms / 1000.0 + 5.0))
    if type(timeout) not in (int, float) or timeout <= 0:
        raise StepError("assert_site_quiescent(browser): timeout_sec must be positive")

    def matching() -> list[str]:
        raw = ctx.page.evaluate("() => (window.__taomniBrowserQa && window.__taomniBrowserQa.requests) || []")
        out: list[str] = []
        if not isinstance(raw, list):
            return out
        for entry in raw:
            if not isinstance(entry, dict):
                continue
            url = str(entry.get("url", ""))
            if "path" in args and urlsplit(url).path != args["path"]:
                continue
            if "url_contains" in args and args["url_contains"] not in url:
                continue
            out.append(url)
        return out

    started = time.monotonic()
    deadline = started + float(timeout)
    baseline = len(matching())
    last_change = started
    observed = 0
    idle_sec = float(idle_ms) / 1000.0
    while True:
        count = len(matching()) - baseline
        if count != observed:
            observed = count
            last_change = time.monotonic()
        now = time.monotonic()
        if observed == 0 and now - last_change >= idle_sec:
            break
        if observed > 0 and now - last_change >= idle_sec:
            receipt = {"verb": "assert_site_quiescent", "mode": "browser-stub-projection",
                       "args": args, "passed": False, "new_requests": observed}
            _record(ctx, receipt)
            raise StepError(
                f"assert_site_quiescent(browser): {observed} new stub request projection(s) arrived during idle window"
            )
        if now >= deadline:
            receipt = {"verb": "assert_site_quiescent", "mode": "browser-stub-projection",
                       "args": args, "passed": False, "new_requests": observed}
            _record(ctx, receipt)
            raise StepError(
                f"assert_site_quiescent(browser): activity did not become quiescent within {timeout}s"
            )
        time.sleep(0.08)
    receipt = {"verb": "assert_site_quiescent", "mode": "browser-stub-projection", "args": args,
               "passed": True, "baseline": baseline, "new_requests": 0}
    _record(ctx, receipt)
    return "browser stub projection quiescent (not native network evidence)"
