"""Offline evidence and one-shot submission only. No mobile service or browser runs."""
import json
import unittest
from unittest.mock import patch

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
