"""Offline evidence and one-shot submission only. No mobile service or browser runs."""
import http.client
import json
import os
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

from qa_ui_auto import mobile_desktop_remote as remote
from qa_ui_auto import mobile_desktop_checks as checks


class MobileOpenReceipt(unittest.TestCase):
    def test_fixed_refusal_and_uncertain_delivery_are_distinct_without_private_payloads(self):
        token, address = 'unit-only-device-marker', 'https://controlled.invalid/qa-target'
        endpoint = 'http://127.0.0.1:9876'
        saved = {}
        answer = {'error': 'desktop_browser_unsupported'}
        for enabled in (False, True):
            with patch.object(remote.mobile_wire, 'http', return_value=(410, {}, answer)) as http:
                checks.refuse(endpoint, token, address, saved, enabled=enabled)
                http.assert_called_once_with(endpoint, '/desktop/browser', token, {'url': address}, origin=endpoint)
            self.assertEqual(saved['last_started_operation'], saved['last_completed_operation'])
            self.assertTrue(saved['browser_unsupported'] and saved['storage_capability_absent'])
        self.assertEqual([saved['disabled_status'], saved['enabled_status']], [410, 410])
        for failure in (TimeoutError(token + address), (503, {}, {'token': token, 'url': address}),
                        (200, {}, {'ok': True}), (410, {}, {**answer, 'persistent_sites': False}),
                        (410, {}, {**answer, 'url': address}), (404, {}, answer), (410, {}, {})):
            with self.subTest(failure=type(failure).__name__):
                saved = {}
                opts = {'side_effect': failure} if isinstance(failure, Exception) else {'return_value': failure}
                with patch.object(remote.mobile_wire, 'http', **opts) as http, self.assertRaises((TimeoutError, AssertionError)) as raised:
                    checks.refuse(endpoint, token, address, saved, enabled=False)
                http.assert_called_once()
                self.assertEqual(saved, {'last_started_operation': 'retired-open-without-screen'})
                for private in (endpoint, token, address):
                    self.assertNotIn(private, str(raised.exception) + json.dumps(saved))

    def test_window_listing_must_match_consent_and_omit_the_old_id_and_kind(self):
        main = {'id': 'tauri:main', 'kind': 'tauri'}
        for enabled, windows in ((True, [main]), (False, []), (False, [main, main]),
                                 (False, [main, {'id': checks.RETIRED, 'kind': 'tauri'}]),
                                 (False, [main, {'id': 'other', 'kind': 'tauri_browser'}])):
            wire = {'screen_capture_enabled': enabled, 'windows': windows}
            with patch.object(remote.mobile_wire, 'http', return_value=(200, {}, wire)), self.assertRaises(AssertionError):
                checks.window_checks('unused', 'unused', {}, enabled=False)
        with patch.object(remote.mobile_wire, 'http', return_value=(200, {}, {'ok': True})), self.assertRaises(AssertionError):
            checks.check_retired_input('unused', 'unused', {})

    def test_delivery_requires_the_exact_owner_text_and_real_trusted_events(self):
        session = Mock()
        session.execute.side_effect = [
            None, {'input': 1, 'enter': 0, 'backspace': 0}, {'input': 2, 'enter': 1, 'backspace': 0},
        ]
        with patch.object(checks.time, "sleep"):
            self.assertEqual(checks.observed_input(session, "sample", enters=1, backspaces=0, after=1), 2)
        self.assertEqual(session.execute.call_count, 3)
        session.execute.side_effect = [True]
        checks.watch_draft(session)
        script = session.execute.call_args.args[0]
        self.assertIn("e.isTrusted", script)
        self.assertIn("e.target !== target", script)
        self.assertIn("target.value === expected", script)
        self.assertNotIn("dispatchEvent", script)
        self.assertNotIn("setAttribute", script)
        self.assertNotIn("clipboard", script.lower())


class OwnedWindowsTargetFixture(unittest.TestCase):
    def test_only_two_native_remote_cases_map_the_owned_target_before_start(self):
        for system, case_id, expected in (
            ("Windows", "TC-BROWSER-033", True),
            ("Windows", "TC-MOBILE-021", True),
            ("Windows", "TC-MOBILE-020", False),
            ("Linux", "TC-MOBILE-021", False),
        ):
            with self.subTest(system=system, case_id=case_id), tempfile.TemporaryDirectory() as directory:
                ctx = SimpleNamespace(case_dir=directory, case_id=case_id)
                target = (Mock(), object(), {})
                original_path = os.environ.get("PATH", "")
                with patch("platform.system", return_value=system), \
                     patch.object(remote, "_start_target_server", return_value=target) as start, \
                     patch("qa_ui_auto.fixtures.browser_route_origin.map_windows_fixture", return_value="http://browser.taomni.test:12345") as map_origin, \
                     patch("qa_ui_auto.fixtures.browser_route_origin.restore_origin") as restore:
                    try:
                        remote.setup_target(ctx)
                        if expected:
                            start.assert_called_once_with()
                            map_origin.assert_called_once_with(ctx, target[0])
                            self.assertIs(ctx.remote_target, target)
                            self.assertEqual(ctx.remote_origin, "http://browser.taomni.test:12345")
                            driver_env = Path(directory) / "remote-driver-env"
                            self.assertTrue(driver_env.is_dir())
                            self.assertEqual(os.environ["PATH"], original_path + os.pathsep + str(driver_env.resolve()))
                        else:
                            start.assert_not_called()
                            map_origin.assert_not_called()
                            self.assertFalse(hasattr(ctx, "remote_target"))
                    finally:
                        remote.teardown_target(ctx)
                    if expected:
                        restore.assert_called_once_with(ctx)
                        target[0].shutdown.assert_called_once_with()
                        target[0].server_close.assert_called_once_with()
                    else:
                        restore.assert_not_called()
                    self.assertFalse(hasattr(ctx, "remote_target"))
                    self.assertEqual(os.environ.get("PATH", ""), original_path)


class IndependentDocumentReceipt(unittest.TestCase):
    def test_any_contact_including_a_single_request_without_a_load_post_fails(self):
        for method, uri in (('GET', '/favicon.ico'), ('GET', '/'), ('POST', '/loaded'), ('POST', '/event')):
            server, lock, state = remote._start_target_server()
            try:
                receipt = {}
                checks.no_navigation(lock, state, receipt, quiet_seconds=0)
                self.assertTrue(all(v == 0 for v in receipt.values()))
                client = http.client.HTTPConnection("127.0.0.1", server.server_port, timeout=2)
                try:
                    payload = {"private": "do not retain"} if method == 'POST' else None
                    client.request(method, uri, body=json.dumps(payload) if payload else None)
                    response = client.getresponse()
                    self.assertEqual(response.status, 200)
                    response.read()
                finally:
                    client.close()
                with self.subTest(uri=uri), self.assertRaisesRegex(AssertionError, "contacted") as failure:
                    checks.no_navigation(lock, state, receipt, quiet_seconds=0)
                self.assertEqual(receipt['target_requests'], 1)
                self.assertNotIn("do not retain", str(failure.exception) + json.dumps(receipt) + json.dumps(state))
            finally:
                server.shutdown()
                server.server_close()
