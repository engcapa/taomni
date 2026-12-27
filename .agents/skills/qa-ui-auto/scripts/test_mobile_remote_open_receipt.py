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


class MobileOpenReceipt(unittest.TestCase):
    def test_success_and_uncertain_delivery_are_distinct_without_private_payloads(self):
        token, address = 'unit-only-device-marker', 'https://controlled.invalid/qa-target'
        endpoint = 'http://127.0.0.1:9876'
        saved = {}
        answer = {'ok': True, 'persistent_sites': False}
        with patch.object(remote.mobile_wire, 'http', return_value=(200, {}, answer)) as http:
            self.assertIs(remote._open_controlled_window(endpoint, token, address, saved), answer)
            http.assert_called_once_with(endpoint, '/desktop/browser', token, {'url': address}, origin=endpoint)
        self.assertEqual(saved, {'last_started_operation': 'open-managed-browser',
                                 'last_completed_operation': 'open-managed-browser'})
        for failure in (TimeoutError(token + address), (503, {}, {'token': token, 'url': address})):
            with self.subTest(failure=type(failure).__name__):
                saved = {}
                opts = {'side_effect': failure} if isinstance(failure, Exception) else {'return_value': failure}
                with patch.object(remote.mobile_wire, 'http', **opts) as http, self.assertRaises((TimeoutError, AssertionError)) as raised:
                    remote._open_controlled_window(endpoint, token, address, saved)
                http.assert_called_once()
                self.assertEqual(saved, {'last_started_operation': 'open-managed-browser'})
                for private in (endpoint, token, address):
                    self.assertNotIn(private, str(raised.exception) + json.dumps(saved))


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
    def test_requires_both_the_real_loopback_target_response_and_the_original_client_load_post(self):
        server, lock, state = remote._start_target_server()
        def request(method, path, data=None):
            client = http.client.HTTPConnection("127.0.0.1", server.server_port, timeout=2)
            try:
                client.request(method, path, body=json.dumps(data) if data is not None else None)
                response = client.getresponse()
                self.assertEqual(response.status, 200)
                return response.read()
            finally:
                client.close()
        try:
            request("GET", "/favicon.ico")
            request("POST", "/event", {"type": "input", "value": "private-unit-only-marker"})
            with self.assertRaises(AssertionError) as failure:
                remote._observe_document(lock, state, timeout=.01)
            self.assertNotIn("private-unit-only-marker", str(failure.exception))
            self.assertEqual(remote._target_counts(remote._snapshot(lock, state)),
                             {"target_document_gets": 0, "target_loaded_posts": 0, "target_event_posts": 1})
            self.assertIn(b"QA Desktop Remote Target", request("GET", "/"))
            with self.assertRaisesRegex(AssertionError, "'target_loaded_posts': 0"):
                remote._observe_document(lock, state, timeout=.01)
            request("POST", "/loaded", {})
            self.assertEqual(remote._target_counts(remote._observe_document(lock, state)),
                             {"target_document_gets": 1, "target_loaded_posts": 1, "target_event_posts": 1})
            with lock:
                state["document_gets"] = 0  # A previous load callback alone cannot stand in for the document.
            with self.assertRaisesRegex(AssertionError, "'target_document_gets': 0"):
                remote._observe_document(lock, state, timeout=.01)
        finally:
            server.shutdown()
            server.server_close()
