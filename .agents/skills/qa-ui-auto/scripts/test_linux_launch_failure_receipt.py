"""Negative-only evidence for the original protected-launch failure shell."""
from pathlib import Path
import json
import tempfile
import unittest
from qa_ui_auto.linux_launch_failure_receipt import capture_html

def hint(cause=None):
    attr = '' if cause is None else f' data-sandbox-cause="{cause}"'
    return '<p data-testid="browser-error-hint" data-sandbox-state="sandboxLaunchUnverified"' + attr + '>private page text</p>'

class ProtectedLaunchEvidence(unittest.TestCase):
    def capture(self, html, platform="Linux", case="TC-BROWSER-065"):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        directory = Path(td.name) / case
        directory.mkdir()
        out = {}
        capture_html(directory, platform, html, out)
        self.assertEqual(Path(out["html"]).read_text(), html)
        return out

    def test_only_one_observed_negative_cause_and_no_page_or_machine_details(self):
        for cause in (None, "host-denied", "display-unavailable"):
            with self.subTest(cause=cause):
                path = self.capture('<html>' + hint(cause) + '</html>')["protected_launch"]
                obj = json.loads(Path(path).read_text())
                self.assertEqual(set(obj), {"schema","source","cause","sandboxLaunchConfirmed","functionalCasePassed"})
                self.assertEqual(obj["cause"], cause or "unverified")
                self.assertIs(obj["sandboxLaunchConfirmed"], False)
                self.assertIs(obj["functionalCasePassed"], False)
                self.assertNotIn("private", Path(path).read_text())

    def test_other_targets_cannot_become_host_attribution(self):
        for html, platform, case in [
            (hint(), "Darwin", "TC-BROWSER-002"), (hint(), "Windows", "TC-BROWSER-002"),
            (hint(), "Linux", "TC-MOBILE-022"), (hint("open"), "Linux", "TC-BROWSER-002"),
            (hint()+hint("host-denied"), "Linux", "TC-BROWSER-002"),
            (hint().replace("<p ", '<p data-testid="unrelated" '), "Linux", "TC-BROWSER-002"),
            (hint().replace("Unverified", "Confirmed"), "Linux", "TC-BROWSER-002"),
            (hint().replace("<p", "<div"), "Linux", "TC-BROWSER-002"),
            (hint()+"x"*(4*1024*1024), "Linux", "TC-BROWSER-002"),
        ]:
            self.assertNotIn("protected_launch", self.capture(html, platform, case))

    def test_existing_evidence_never_replaced_despite_second_capture(self):
        with tempfile.TemporaryDirectory() as td:
            case = Path(td)/"TC-BROWSER-007"
            case.mkdir()
            first, second = {}, {}
            capture_html(case, "Linux", hint("host-denied"), first)
            evidence = Path(first["protected_launch"])
            raw = evidence.read_bytes()
            capture_html(case, "Linux", hint("display-unavailable"), second)
            self.assertNotIn("protected_launch", second)
            self.assertEqual(evidence.read_bytes(), raw)
            self.assertEqual(Path(second["html"]).read_text(), hint("display-unavailable"))
