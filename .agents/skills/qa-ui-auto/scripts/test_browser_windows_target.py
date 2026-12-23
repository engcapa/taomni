"""Independent receipt checks; never start a window, visit a site or send OS input."""
from ctypes import sizeof, c_void_p
from html.parser import HTMLParser
import subprocess
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.browser_windows_target import NativeInput, _read_anchor, observe_fixture_anchor, send_pointer_pair
from qa_ui_auto.fixtures import browser_pages
from qa_ui_auto.steps import StepError


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "a" and "data-click" in attrs:
            self.links.append(attrs)


class FixtureAnchor(unittest.TestCase):
    def test_all_projected_ids_exist_once_on_the_actual_static_fixture_link(self):
        count = 0
        for path, targets in browser_pages.TARGET_RECTS.items():
            parsed = Links()
            parsed.feed(browser_pages.page(path, "http://localhost:48888", "unit-fixture"))
            for target in targets:
                anchor = browser_pages.native_anchor_id(path, target)
                if anchor:
                    hits = [a for a in parsed.links if a.get("id") == anchor]
                    self.assertEqual(len(hits), 1, (path, target))
                    self.assertEqual(anchor, "qa-fixture-link-" + hits[0]["data-testid"])
                    self.assertTrue(hits[0]["href"])
                    count += 1
        self.assertGreaterEqual(count, 20)
        self.assertIsNone(browser_pages.native_anchor_id("/new-window", "timer"))
        self.assertIsNone(browser_pages.native_anchor_id("/unknown", "same"))

    def test_measured_anchor_does_not_accept_ambiguity_offscreen_wrong_or_unbounded_values(self):
        self.assertEqual(_read_anchor({"state": "exact", "x": -26, "y": 121}), ("exact", (-26, 121)))
        for phase in ("not-exposed", "no-provider"):
            self.assertEqual(_read_anchor({"state": phase}), (phase, None))
        for v in (None, {"state": "ambiguous"}, {"state": "occluded"}, {"state": "not-usable"},
                  {"state": "exact", "x": True, "y": 1}, {"state": "exact", "x": 1, "y": 200000},
                  {"state": "exact", "x": 1, "y": 2, "unexpected": "fixture-private"}):
            with self.assertRaises(StepError) as failure:
                _read_anchor(v)
            self.assertNotIn("fixture-private", str(failure.exception))

    @patch("qa_ui_auto.browser_windows_target.subprocess.run")
    def test_only_owned_static_identifier_is_sent_and_provider_output_is_never_logged(self, run):
        self.assertEqual(observe_fixture_anchor(5, None), ("not-an-authored-anchor", None))
        for handle, name in ((0, "qa-fixture-link-same"), (42, "not-a-fixture"), (True, "qa-fixture-link-same")):
            with self.assertRaises(StepError):
                observe_fixture_anchor(handle, name)
        run.assert_not_called()
        run.return_value = Mock(returncode=0, stdout=b'{"state":"exact","x":53,"y":100}')
        self.assertEqual(observe_fixture_anchor(42, "qa-fixture-link-same"), ("exact", (53, 100)))
        self.assertEqual(run.call_args.args[0][-4:], ["-ChildHandle", "42", "-Anchor", "qa-fixture-link-same"])
        self.assertNotIn("-Command", run.call_args.args[0])
        run.return_value.stdout = b'provider printed fixture-private'
        with self.assertRaises(StepError) as failure:
            observe_fixture_anchor(42, "qa-fixture-link-same")
        self.assertNotIn("fixture-private", str(failure.exception))
        run.return_value = Mock(returncode=1, stdout=b"", stderr=b"fixture-private")
        with self.assertRaisesRegex(StepError, "observer failed") as error:
            observe_fixture_anchor(42, "qa-fixture-link-same")
        self.assertNotIn("fixture-private", str(error.exception))
        run.side_effect = subprocess.TimeoutExpired("powershell", 6)
        self.assertEqual(observe_fixture_anchor(42, "qa-fixture-link-same"), ("no-provider", None))


class CheckedWin32Input(unittest.TestCase):
    def _send(self, returns, owns=True):
        user = Mock(); batches = []; it = iter(returns); receipt = {}; check = Mock(return_value=owns)
        def submit(count, inputs, width):
            batches.append([inputs[i].mouse.flags for i in range(count)])
            self.assertEqual(width, 40 if sizeof(c_void_p) == 8 else 28)
            self.assertEqual(width, sizeof(NativeInput))
            self.assertTrue(all(inputs[i].kind == 0 for i in range(count)))
            return next(it)
        user.SendInput.side_effect = submit
        return lambda: send_pointer_pair(user, check, receipt), batches, receipt, check

    def test_accepts_only_two_inserted_events_in_one_ordered_submission(self):
        send, batches, receipt, check = self._send([2]);send()
        self.assertEqual(batches, [[2, 4]])
        self.assertEqual(receipt, {"os_pointer_inputs_accepted": 2})
        check.assert_not_called()

    def test_zero_input_never_falls_back_and_partial_input_never_posts_a_second_press(self):
        for returns, owns, expected in [([0], True, [[2, 4]]), ([1], False, [[2, 4]]),
                                         ([1, 1], True, [[2, 4], [4]])]:
            send, batches, receipt, _ = self._send(returns, owns)
            with self.assertRaisesRegex(StepError, "complete original pointer pair"):
                send()
            self.assertEqual(batches, expected)
            self.assertEqual(receipt["os_pointer_inputs_accepted"], returns[0])
            self.assertNotIn("passed", receipt)
