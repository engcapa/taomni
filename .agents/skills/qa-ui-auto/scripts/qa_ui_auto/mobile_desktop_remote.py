"""Real native desktop screen capture, retired browser refusal and window input."""
from __future__ import annotations

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import threading

from . import mobile_desktop_checks as checks
from . import mobile_wire
from .terminal_burst_probe import until

_HTML = """<!doctype html><meta charset="utf-8"><title>QA Desktop Remote Target</title>
<script>addEventListener('load', () => fetch('/loaded', {method:'POST'}));</script>
"""


def _start_target_server():
    lock = threading.Lock()
    state = {'requests': 0, 'document_gets': 0, 'loaded': 0, 'events': 0}

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format, *args):
            return None

        def parse_request(self):
            accepted = super().parse_request()
            if accepted:
                with lock:
                    state['requests'] += 1
            return accepted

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
            with lock:
                if self.path == '/loaded':
                    state['loaded'] += 1
                elif self.path == '/event':
                    state['events'] += 1
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', '2')
            self.end_headers()
            self.wfile.write(b'{}')

    server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, lock, state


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


def _phone_input(ctx, endpoint, code, report, api):
    # Mask the real screen, window names and the one-time pairing code even
    # when the phone fails to complete an operation.
    expect = api.expect
    with api.sync_playwright() as pw:
        browser = pw.chromium.launch(headless=True)
        context = browser.new_context(viewport={'width': 390, 'height': 844}, service_workers='block')
        page = context.new_page()
        errors, requests = [], []
        page.on('pageerror', lambda _: errors.append('runtime-error'))
        page.on('request', lambda request: requests.append('browser') if
                request.url.split('?')[0].endswith('/api/v1/desktop/browser') else None)
        mask = [page.get_by_test_id(name) for name in (
            'mobile-pair-code', 'mobile-screen-image', 'mobile-window-select', 'mobile-window-item',
            'mobile-window-result', 'mobile-window-input',
        )]
        mask.append(page.locator('[data-testid="mobile-windows-card"] label'))
        try:
            page.goto(endpoint, wait_until='networkidle')
            page.get_by_test_id('mobile-first-instance').click()
            page.get_by_test_id('mobile-endpoint').fill(endpoint)
            page.get_by_test_id('mobile-label').fill('Desktop remote phone')
            page.get_by_test_id('mobile-pair-code').fill(code)
            page.get_by_test_id('mobile-pair-submit').click()
            expect(page.get_by_test_id('mobile-open-desktop')).to_be_visible(timeout=15000)
            page.get_by_test_id('mobile-open-desktop').click()
            expect(page.get_by_test_id('mobile-desktop-view')).to_be_visible()
            expect(page.locator('[data-testid^="mobile-browser-"]')).to_have_count(0)
            expect(page.get_by_test_id('mobile-screen-image')).to_be_visible(timeout=15000)
            page.wait_for_function("""() => {
                const img = document.querySelector('[data-testid="mobile-screen-image"]');
                return img && img.complete && img.naturalWidth > 0 && img.naturalHeight > 0;
            }""")
            page.get_by_test_id('mobile-desktop-refresh').click()
            selector = page.get_by_test_id('mobile-window-select')
            expect(selector.locator('option[value="tauri:mobile-remote-browser"]')).to_have_count(0)
            expect(selector.locator('option[value="tauri:main"]')).to_have_count(1)
            selector.select_option(checks.MAIN)
            expect(selector).to_have_value(checks.MAIN)
            page.get_by_test_id('mobile-window-input').fill('PW_DESK_99')
            ctx.session.focus(checks.DRAFT)
            page.get_by_test_id('mobile-window-send').click()
            expect(page.get_by_test_id('mobile-window-result')).to_be_visible(timeout=15000)
            assert page.evaluate('document.documentElement.scrollWidth <= innerWidth'), 'Phone view overflowed'
            assert not requests, 'Phone contacted the retired endpoint'
            assert not errors, 'Embedded Mobile Web runtime error'
            page.screenshot(path=str(report / 'mobile-native-desktop-phone.png'), full_page=True, mask=mask)
        except Exception:
            page.screenshot(path=str(report / 'mobile-native-desktop-failure.png'), full_page=True, mask=mask)
            raise
        finally:
            context.close()
            browser.close()


def _ordinary_desktop(ctx, endpoint, token, target_url, pairing_code, receipt, api):
    from .mobile_native import code

    session = ctx.session
    checks.watch_draft(session)
    try:
        # Ordinary window input remains independently available before opt-in.
        checks.send(endpoint, token, {'text': 'QA_DESK_77', 'submit': True})
        count = checks.observed_input(session, 'QA_DESK_77\n', enters=1, backspaces=0)
        for backspaces, expected in enumerate(('QA_DESK_77', 'QA_DESK_7'), 1):
            checks.send(endpoint, token, {'text': '', 'key': 'backspace', 'submit': False})
            count = checks.observed_input(session, expected, enters=1, backspaces=backspaces, after=count)
        receipt['checks'].append('original-window-received-text-enter-and-two-backspaces-without-screen')
        session.click('[data-testid="mobile-settings-screen-capture"]')
        until(session, """(() => {
          const el = document.querySelector('[data-testid="mobile-settings-screen-capture"]');
          return !!el && el.checked && !el.disabled;
        })()""")
        status, _, after = mobile_wire.http(endpoint, '/sessions', token, origin=endpoint)
        assert status == 200 and after['capabilities']['screen_capture'] is True, 'Missing capture opt-in'
        checks.refuse(endpoint, token, target_url, receipt, enabled=True)
        main = checks.window_checks(endpoint, token, receipt, enabled=True)
        checks.verify_main(session, main)
        checks.check_retired_input(endpoint, token, receipt)
        first, _, size1 = checks.screen_image(endpoint, token)
        second, displays, size2 = checks.screen_image(endpoint, token)
        assert second >= first, 'Screen capture timestamp went backwards'
        receipt.update(display_count=displays, png_bytes=[size1, size2])
        receipt['checks'].append('screen-opt-in-unlocks-two-decoded-pngs-without-navigation')
        phone_code = code(ctx)
        assert phone_code and phone_code != pairing_code, 'A fresh pairing code is required'
        _phone_input(ctx, endpoint, phone_code, Path(ctx.case_dir), api)
        final = checks.observed_input(session, 'QA_DESK_7PW_DESK_99\n', enters=2, backspaces=2, after=count)
        receipt.update(event_count=final + 4, trusted_input_events=final, enter_count=2, backspace_count=2,
                       embedded_phone_delivered=True)
        receipt['checks'].append('paired-phone-edited-only-the-original-window')
    finally:
        session.execute('window.__qaMobileDraft?.dispose()')


def run(ctx, endpoint, pairing_code, *, refusal_only=False):
    if not refusal_only:
        # Fail before any opt-in or input if the phone cannot be exercised.
        from playwright import sync_api
    receipt = {'passed': False, 'checks': [], 'window_count': 0, 'display_count': 0, 'event_count': 0}
    fixture = ctx.fixture_context
    expected = 'TC-BROWSER-033' if refusal_only else 'TC-MOBILE-021'
    if fixture.case_id != expected or Path(fixture.case_dir).resolve() != Path(ctx.case_dir).resolve():
        raise ValueError('Wrong desktop probe for this case')
    owned = getattr(fixture, 'remote_target', None)
    server, lock, state = owned or _start_target_server()
    target_url = fixture.remote_origin + '/' if owned else f'http://127.0.0.1:{server.server_address[1]}/'
    try:
        status, _, pair = mobile_wire.http(
            endpoint, '/pair', None, {'endpoint_label': 'qa-desktop-probe', 'pairing_code': pairing_code.strip()},
            origin=endpoint,
        )
        assert status == 200 and pair and pair.get('token'), f'Pairing failed (HTTP {status})'
        token = pair['token']
        status, _, sessions = mobile_wire.http(endpoint, '/sessions', token, origin=endpoint)
        assert status == 200, f'Session listing failed (HTTP {status})'
        caps = sessions.get('capabilities') or {}
        assert caps.get('desktop_control') is True and caps.get('screen_capture') is False, 'Wrong desktop consent'
        checks.authentication_checks(endpoint, target_url, receipt)
        checks.refuse(endpoint, token, target_url, receipt, enabled=False)
        main = checks.window_checks(endpoint, token, receipt, enabled=False)
        checks.verify_main(ctx.session, main)
        checks.check_retired_input(endpoint, token, receipt)
        status, _, blocked = mobile_wire.http(endpoint, '/desktop/screen', token, origin=endpoint)
        assert status == 403 and blocked == {'error': 'screen_capture_disabled'}, 'Expected disabled screen'
        receipt['screen_disabled_status'] = status
        receipt['checks'].append('anonymous-rejected-and-paired-browser-gone-without-window-or-storage')
        if not refusal_only:
            _ordinary_desktop(ctx, endpoint, token, target_url, pairing_code, receipt, sync_api)
        checks.no_navigation(lock, state, receipt)
        receipt['checks'].append('controlled-listener-received-zero-requests')
        receipt['passed'] = True
    finally:
        if not owned:
            server.shutdown()
            server.server_close()
        _finish_receipt(ctx, receipt)
    return ', '.join(receipt['checks'])
