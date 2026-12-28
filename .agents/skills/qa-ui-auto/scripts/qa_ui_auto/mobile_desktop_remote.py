"""Real native desktop screen capture, managed server browser and window input oracle."""
from __future__ import annotations

import base64
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import threading
import time

from . import mobile_wire
from .terminal_burst_probe import until

_HTML = """<!doctype html>
<meta charset="utf-8">
<title>QA Desktop Remote Target</title>
<body style="font-family:sans-serif;padding:24px;background:#102a43;color:#f0f4f8">
<h1>QA Target</h1>
<input id="qa-box" autofocus autocomplete="off" style="font-size:20px;padding:8px;width:320px" />
<pre id="qa-log"></pre>
<script>
  const box = document.getElementById('qa-box');
  const log = document.getElementById('qa-log');
  const post = (path, payload) => fetch(path, {
    method: 'POST',
    headers: {'Content-Type': 'application/json'},
    body: JSON.stringify(payload),
    keepalive: true,
  }).catch(() => {});
  const focusBox = () => { try { window.focus(); box.focus(); } catch {} };
  window.addEventListener('focus', focusBox);
  window.addEventListener('load', () => { focusBox(); post('/loaded', {}); });
  box.addEventListener('input', () => {
    log.textContent = box.value;
    post('/event', {type: 'input', value: box.value});
  });
  document.addEventListener('keydown', (e) => {
    post('/event', {type: 'keydown', key: e.key, value: box.value});
  }, true);
</script>
</body>
"""


def _start_target_server():
    lock = threading.Lock()
    state = {'document_gets': 0, 'loaded': 0, 'events': []}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format, *args):
            return None

        def do_GET(self):
            raw = _HTML.encode('utf-8')
            self.send_response(200)
            self.send_header('Content-Type', 'text/html; charset=utf-8')
            self.send_header('Content-Length', str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)
            if self.path == '/':
                with lock:
                    state['document_gets'] += 1

        def do_POST(self):
            length = int(self.headers.get('Content-Length', '0') or '0')
            body = json.loads(self.rfile.read(length).decode('utf-8')) if length > 0 else {}
            with lock:
                if self.path == '/loaded':
                    state['loaded'] += 1
                elif self.path == '/event':
                    state['events'].append(body)
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', '2')
            self.end_headers()
            self.wfile.write(b'{}')

    server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, lock, state


def _snapshot(lock, state):
    with lock:
        return {'document_gets': state['document_gets'], 'loaded': state['loaded'], 'events': list(state['events'])}


def _target_counts(snapshot):
    # Fixed counts only; never copy typed text, keys, endpoints or pairing material to a failure receipt.
    return {'target_document_gets': snapshot['document_gets'],
            'target_loaded_posts': snapshot['loaded'], 'target_event_posts': len(snapshot['events'])}


def _wait_state(lock, state, predicate, message, timeout=15.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        snapshot = _snapshot(lock, state)
        if predicate(snapshot):
            return snapshot
        time.sleep(0.05)
    raise AssertionError(f'{message}: {_target_counts(_snapshot(lock, state))}')


def _observe_document(lock, state, timeout=15.0):
    # The original client load callback remains mandatory. An acknowledged open,
    # a favicon, a document HTTP response or an isolated POST alone is not a pass.
    return _wait_state(lock, state, lambda s: s['document_gets'] >= 1 and s['loaded'] >= 1,
                       'Remote browser did not load target URL', timeout)


def _focus_main_window(ctx):
    """Bring the desktop WebDriver window back in front of the opened browser before UI clicks."""
    try:
        handle = ctx.session.request('GET', ctx.session.endpoint('/window'))
        if handle:
            ctx.session.request('POST', ctx.session.endpoint('/window'), {'handle': handle})
    except Exception:
        pass
    activate = getattr(getattr(ctx.session, '_window_focus', None), 'activate_linux_window', None)
    if callable(activate):
        try:
            activate()
        except Exception:
            pass


def _open_controlled_window(endpoint, device_token, target_url, receipt):
    """One authenticated submission. Do not replay the open after uncertain delivery."""
    receipt['last_started_operation'] = 'open-managed-browser'
    try:
        status, _, opened = mobile_wire.http(
            endpoint, '/desktop/browser', device_token, {'url': target_url}, origin=endpoint,
        )
    except TimeoutError:
        # Never include the endpoint, pairing code, device token or response body.
        raise TimeoutError('Authenticated managed-browser open timed out before a native result') from None
    assert status == 200 and isinstance(opened, dict) and opened.get('ok') is True, (
        f'Managed-browser open failed (HTTP {status})'
    )
    receipt['last_completed_operation'] = 'open-managed-browser'
    return opened


def _finish_receipt(ctx, receipt):
    """Retain this attempt, then bind its successful result to this case only."""
    report = Path(ctx.case_dir).resolve()
    owner = ctx.fixture_context
    if owner is None or Path(owner.case_dir).resolve() != report:
        raise ValueError('desktop-remote receipt requires its original case context')
    path = report / 'mobile-desktop-remote-receipt.json'
    # Never overwrite or adopt an earlier result, even for the same case.
    with path.open('x', encoding='utf-8') as out:
        out.write(json.dumps(receipt, indent=2) + '\n')
    if receipt['passed'] is True:
        owner.values['mobile_desktop_remote_receipt'] = str(path)


def setup_target(ctx):
    import os
    import platform
    # Both Native desktop-remote cases need their owned Windows target origin
    # registered before the application and WebView driver start.
    if platform.system() != "Windows" or ctx.case_id not in {"TC-BROWSER-033", "TC-MOBILE-021"}:
        return
    from .fixtures.browser_route_origin import map_windows_fixture
    ctx.remote_target = _start_target_server()
    try:
        ctx.remote_origin = map_windows_fixture(ctx, ctx.remote_target[0])
        # The owned driver must inherit the current listener before launch.
        ctx.remote_previous_path = os.environ.get("PATH", "")
        empty = Path(ctx.case_dir).resolve() / "remote-driver-env"
        empty.mkdir()
        os.environ["PATH"] = ctx.remote_previous_path + os.pathsep + str(empty)
    except Exception:
        teardown_target(ctx)
        raise


def teardown_target(ctx):
    import os
    from .fixtures.browser_route_origin import restore_origin
    if hasattr(ctx, "remote_previous_path"):
        os.environ["PATH"] = ctx.remote_previous_path
        del ctx.remote_previous_path
    if hasattr(ctx, "remote_target"):
        restore_origin(ctx)
        server = ctx.remote_target[0]
        del ctx.remote_target
        server.shutdown()
        server.server_close()


def run(ctx, endpoint, pairing_code):
    # Planning and fixture registration must not import browser runtime dependencies.
    from playwright.sync_api import expect, sync_playwright

    report = Path(ctx.case_dir).resolve()
    receipt = {'passed': False, 'checks': [], 'window_count': 0, 'display_count': 0, 'event_count': 0}
    fixture = getattr(ctx, "fixture_context", None)
    owned = getattr(fixture, "remote_target", None)
    server, lock, state = owned or _start_target_server()
    target_url = fixture.remote_origin + "/" if owned else f'http://127.0.0.1:{server.server_address[1]}/'
    try:
        code_value = pairing_code.strip()
        status, _, pair_data = mobile_wire.http(
            endpoint,
            '/pair',
            None,
            {'endpoint_label': 'qa-desktop-probe', 'pairing_code': code_value},
            origin=endpoint,
        )
        assert status == 200 and pair_data and pair_data.get('token'), f'Pairing failed (HTTP {status})'
        token = pair_data['token']

        status, _, sessions = mobile_wire.http(endpoint, '/sessions', token, None, origin=endpoint)
        assert status == 200, (status, sessions)
        caps = (sessions or {}).get('capabilities') or {}
        assert caps.get('desktop_control') is True, caps
        assert caps.get('screen_capture') is False, caps

        status, _, blocked = mobile_wire.http(endpoint, '/desktop/screen', token, None, origin=endpoint)
        assert status == 403 and (blocked or {}).get('error') == 'screen_capture_disabled', (status, blocked)
        receipt['checks'].append('screen-capture-blocked-until-settings-opt-in')

        opened = _open_controlled_window(endpoint, token, target_url, receipt)
        assert opened.get('window_id') == 'tauri:mobile-remote-browser', opened
        assert opened.get('screen_capture_enabled') is False, opened
        assert isinstance(opened.get('persistent_sites'), bool), 'missing native storage capability'
        receipt['browser_storage_capability_reported'] = True
        receipt['persistent_sites'] = opened['persistent_sites']
        _observe_document(lock, state)

        status, _, win_list = mobile_wire.http(endpoint, '/desktop/windows', token, None, origin=endpoint)
        assert status == 200, (status, win_list)
        windows = (win_list or {}).get('windows') or []
        assert any(w.get('id') == 'tauri:mobile-remote-browser' and w.get('kind') == 'tauri_browser' for w in windows), windows
        receipt['window_count'] = len(windows)
        receipt['checks'].append('server-browser-opens-external-tauri-window-and-loads-url')

        _focus_main_window(ctx)
        ctx.session.click('[data-testid="mobile-settings-screen-capture"]')
        until(
            ctx.session,
            '(() => { const el = document.querySelector(\'[data-testid="mobile-settings-screen-capture"]\'); '
            'return !!el && el.checked && !el.disabled; })()',
        )

        status, _, sessions_after = mobile_wire.http(endpoint, '/sessions', token, None, origin=endpoint)
        assert status == 200 and sessions_after['capabilities']['screen_capture'] is True, sessions_after

        status, _, s1 = mobile_wire.http(endpoint, '/desktop/screen', token, None, origin=endpoint)
        assert status == 200 and s1['mime'] == 'image/png' and s1['width'] > 0 and s1['height'] > 0, (status, s1)
        raw_png = base64.b64decode(s1['image_b64'])
        assert raw_png.startswith(b'\x89PNG\r\n\x1a\n'), 'Captured screen is not valid PNG'
        (report / 'mobile-native-screen-sample.png').write_bytes(raw_png)

        status, _, s2 = mobile_wire.http(endpoint, '/desktop/screen', token, None, origin=endpoint)
        assert status == 200 and s2['captured_at'] >= s1['captured_at'] and len(s2['displays']) >= 1, (status, s2)
        receipt['display_count'] = len(s2['displays'])
        receipt['checks'].append('settings-opt-in-unlocks-live-png-screen-capture-and-refresh')

        win_path = '/desktop/windows/tauri%3Amobile-remote-browser/input'
        status, _, inp1 = mobile_wire.http(endpoint, win_path, token, {'text': 'QA_DESK_77', 'submit': True}, origin=endpoint)
        assert status == 200 and (inp1 or {}).get('ok') is True, (status, inp1)
        _wait_state(
            lock, state,
            lambda s: any('QA_DESK_77' in str(e.get('value', '')) for e in s['events'])
            and any(e.get('type') == 'keydown' and e.get('key') == 'Enter' for e in s['events']),
            'Target server browser window did not receive OS text + Enter',
        )

        status, _, inp2 = mobile_wire.http(
            endpoint, win_path, token, {'text': '', 'key': 'backspace', 'submit': False}, origin=endpoint,
        )
        assert status == 200 and (inp2 or {}).get('ok') is True, (status, inp2)
        snap = _wait_state(
            lock, state,
            lambda s: any(e.get('type') == 'keydown' and e.get('key') == 'Backspace' for e in s['events'])
            and any(e.get('type') == 'input' and str(e.get('value', '')).endswith('QA_DESK_7') for e in s['events']),
            'Target server browser window did not receive Backspace key edit',
        )
        receipt['checks'].append('targeted-window-input-activates-server-browser-and-delivers-keystrokes')

        _focus_main_window(ctx)
        ctx.session.click('[data-testid="mobile-settings-pair"]')
        until(
            ctx.session,
            '(() => { const el = document.querySelector(\'[data-testid="mobile-settings-code"]\'); '
            'const btn = document.querySelector(\'[data-testid="mobile-settings-pair"]\'); '
            'return !!el && !!btn && !btn.disabled && el.textContent.trim().length > 0 '
            '&& el.textContent.trim() !== ' + json.dumps(pairing_code) + '; })()',
        )
        pw_code = ctx.session.execute(
            'return document.querySelector(\'[data-testid="mobile-settings-code"]\').textContent.trim()'
        )

        with sync_playwright() as pw:
            browser = pw.chromium.launch(headless=True)
            context = browser.new_context(viewport={'width': 390, 'height': 844}, service_workers='block')
            page = context.new_page()
            errors = []
            page.on('pageerror', lambda err: errors.append(str(err)))
            try:
                page.goto(endpoint, wait_until='networkidle')
                page.get_by_test_id('mobile-first-instance').click()
                page.get_by_test_id('mobile-endpoint').fill(endpoint)
                page.get_by_test_id('mobile-label').fill('Desktop remote phone')
                page.get_by_test_id('mobile-pair-code').fill(pw_code)
                page.get_by_test_id('mobile-pair-submit').click()
                expect(page.get_by_test_id('mobile-open-desktop')).to_be_visible(timeout=15000)
                page.get_by_test_id('mobile-open-desktop').click()
                expect(page.get_by_test_id('mobile-desktop-view')).to_be_visible()
                expect(page.get_by_test_id('mobile-screen-image')).to_be_visible(timeout=15000)
                page.wait_for_function(
                    '() => { const img = document.querySelector("[data-testid=\'mobile-screen-image\']"); '
                    'return !!img && img.complete && img.naturalWidth > 0; }'
                )
                page.get_by_test_id('mobile-desktop-refresh').click()
                expect(page.locator('[data-testid="mobile-window-select"] option[value="tauri:mobile-remote-browser"]')).to_have_count(1)
                page.get_by_test_id('mobile-window-select').select_option('tauri:mobile-remote-browser')
                page.get_by_test_id('mobile-window-input').fill('PW_DESK_99')
                page.get_by_test_id('mobile-window-send').click()
                expect(page.get_by_test_id('mobile-window-result')).to_be_visible(timeout=15000)
                assert page.evaluate('document.documentElement.scrollWidth <= innerWidth')
                assert not errors, errors
                page.screenshot(path=str(report / 'mobile-native-desktop-phone.png'), full_page=True)
            except Exception:
                page.screenshot(
                    path=str(report / 'mobile-native-desktop-failure.png'),
                    full_page=True,
                    mask=[page.get_by_test_id('mobile-pair-code')],
                )
                raise
            finally:
                context.close()
                browser.close()

        snap = _wait_state(
            lock, state,
            lambda s: any('PW_DESK_99' in str(e.get('value', '')) for e in s['events']),
            'Mobile Web window send did not deliver text to server browser',
        )
        receipt['event_count'] = len(snap['events'])
        receipt['checks'].append('real-embedded-mobile-web-desktop-view-renders-screen-and-drives-window-input')
        _focus_main_window(ctx)
        receipt['passed'] = True
    finally:
        if not owned:
            server.shutdown()
            server.server_close()
        receipt.update(_target_counts(_snapshot(lock, state)))
        _finish_receipt(ctx, receipt)
    return ', '.join(receipt['checks'])
