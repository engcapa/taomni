"""Keep the comparison observer independent of the signed host's token code."""
import ctypes as ct
import os
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.fixtures.browser_compat import windows_identity as win
from qa_ui_auto.steps import StepError


class WindowsIdentityTests(unittest.TestCase):
    def test_fixed_information_classes_use_the_windows_abi_exactly(self):
        self.assertEqual(ct.sizeof(win.Statistics), 56)
        self.assertEqual(win.Statistics.authentication.offset, 8)
        requested = []

        def get(token, kind, buffer, capacity, count):
            expected = 56 if kind == 10 else 4
            requested.append((kind, capacity))
            if not buffer or capacity != expected:
                return False
            count._obj.value = expected
            if kind == 10:
                ct.memmove(ct.addressof(buffer) + 8, b"testluid", 8)
            return True

        security = SimpleNamespace(GetTokenInformation=get)
        for kind in (12, 20, 26, 29):
            self.assertEqual(win.token_information(security, 7, kind).raw, bytes(4))
        stats = win.Statistics.from_buffer(win.token_information(security, 7, 10))
        self.assertEqual(bytes(stats.authentication), b"testluid")
        self.assertEqual(requested, [(12, 4), (20, 4), (26, 4), (29, 4), (10, 56)])

    def test_variable_records_must_have_a_bounded_stable_size(self):
        for kind in (1, 25):
            for needed, returned, error in [(32, 32, 122), (32, 31, 122), (32, 33, 122),
                                            (32, 32, 5), (2049, 2049, 122), (4, 4, 122)]:
                asked = []

                def query(token, field, data, size, count):
                    asked.append(size)
                    count._obj.value = needed if data is None else returned
                    return data is not None

                api = SimpleNamespace(GetTokenInformation=query)
                with self.subTest(kind=kind, needed=needed, returned=returned, error=error), \
                        patch.object(ct, "get_last_error", return_value=error, create=True):
                    if (needed, returned, error) == (32, 32, 122):
                        self.assertEqual(len(win.token_information(api, 1, kind)), 32)
                        self.assertEqual(asked, [0, 32])
                    else:
                        with self.assertRaises(StepError):
                            win.token_information(api, 1, kind)
                        self.assertEqual(asked, [0, 32] if needed == 32 and error == 122 else [0])

    def test_partial_fixed_fields_fail_with_no_token_or_process_material(self):
        for kind in (10, 12, 20, 26, 29):
            for delta, success in [(-1, True), (1, True), (0, False)]:
                def get(token, field, data, size, count):
                    count._obj.value = size + delta
                    return success

                with self.subTest(kind=kind, delta=delta), self.assertRaises(StepError) as error:
                    win.token_information(SimpleNamespace(GetTokenInformation=get), 543213, kind)
                self.assertIn(win.FIELDS[kind], str(error.exception))
                self.assertNotIn("543213", str(error.exception))
        api = Mock()
        with self.assertRaises(StepError):
            win.token_information(api, 1, 999)
        api.GetTokenInformation.assert_not_called()

    @unittest.skipUnless(os.name == "nt", "requires Win32 process and token APIs")
    def test_current_windows_runner_token_is_readable_and_stable(self):
        import psutil

        proc = psutil.Process()
        first = win.read_token(proc)
        self.assertEqual(first, win.read_token(proc))
        self.assertTrue(first.user and first.logon and len(first.logon) == 8)
        self.assertEqual(repr(first).find("logon="), -1)
