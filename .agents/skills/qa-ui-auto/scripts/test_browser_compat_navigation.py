"""The origin's JavaScript receipt can beat CEF completion and the host frame."""
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.fixtures.browser_compat import desktop, routes
from qa_ui_auto.steps import StepError


class SameTabTests(unittest.TestCase):
    def setUp(self):
        lab = Mock()
        lab.count.return_value = 1
        lab.access.origin.return_value = "https://93.184.216.34:38574"
        self.page = dict(tabs=1, surfaces=1, mount="original", document=2, frame=7,
                         origin=lab.access.origin.return_value + "/", error="", loading=False,
                         lease=True, sandbox="enabled", transport="chromeDefault", colors=16,
                         detail=8000, width=978, height=636)
        self.before = dict(mount=desktop.redact("original"), document=1, frame=2)
        self.case = SimpleNamespace(lab=lab, direct_page=self.before)

    def navigate(self, *samples):
        with patch.object(desktop, "observe", side_effect=samples), patch.object(desktop.time, "sleep") as sleep:
            result = routes.navigation(self.case, None, "ipv4")
            sleep.assert_called_with(.25)
            return result

    def test_wait_for_new_document_frame_and_origin_before_sampling(self):
        page = self.page
        result = self.navigate(dict(page, document=1), dict(page, frame=2),
                               dict(page, origin="https://other.invalid/"),
                               dict(page, loading=True), page, dict(page, frame=8))
        self.assertEqual(result["frame"], 8)
        self.assertEqual(result["document"], 2)
        self.assertEqual(result["mount"], self.before["mount"])
        self.assertIs(self.case.direct_page, result)
        self.case.lab.access.origin.assert_called_once_with(routes.IP, secure=True)
        self.case.lab.wait.assert_any_call("ipv4", "bridge-absent", 1)

    def test_no_recovery_after_replacement_or_after_first_complete_sample(self):
        for change in (dict(mount="other"), dict(document=3), dict(frame=6), dict(loading=True),
                       dict(origin="https://wrong.invalid"), dict(lease=False), dict(sandbox="disabled"),
                       dict(error="network"), dict(detail=0)):
            with self.subTest(change=change), self.assertRaises(StepError):
                self.navigate(self.page, dict(self.page, **change), self.page)
            self.assertIs(self.case.direct_page, self.before)
        with self.assertRaisesRegex(StepError, "replaced"):
            self.navigate(dict(self.page, mount="other", document=1), self.page, self.page)

    def test_repeated_or_misrouted_request_still_fails(self):
        for counts in ([1, 2], [0, 1]):
            self.case.lab.count.side_effect = counts
            with self.assertRaisesRegex(StepError, "request count"):
                self.navigate(self.page, self.page)
