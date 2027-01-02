"""Offline contracts for the installed common-browsing scenario. No desktop or network access."""
from __future__ import annotations

from html.parser import HTMLParser
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import yaml

from native_build import ROOT
from qa_ui_auto.fixtures.browser_compat import operations as ops
from qa_ui_auto.fixtures.browser_compat.lab import Lab
from qa_ui_auto.steps import StepError


class Anchors(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []

    def handle_starttag(self, tag, attrs):
        if tag == "a":
            self.links.append(dict(attrs))


def scenario():
    lab = Lab.__new__(Lab)
    lab.notifications, lab.rows, lab.errors = [], [], []
    return SimpleNamespace(lab=lab, expected={key: 0 for key in ops.DOCUMENTS})


def arrive(case, key, kind="navigate", *, route="direct", method="GET"):
    if kind != "cached":
        case.lab.rows.append({"task": key, "method": method, "route": route})
    event = {"traversal": "loaded", "cached": "same", "reload": "network"}.get(kind)
    if event:
        case.lab.notifications.append((key, event))
    case.lab.notifications.extend([(key, "bridge-absent"), (key, "ready")])


class OperationTests(unittest.TestCase):
    def test_case_and_fixture_order_and_owned_html(self):
        path, = (ROOT / "qa-ui-auto-tests/cases").glob("TC-BV2-COMPAT-016-*.testcase.yaml")
        doc = yaml.safe_load(path.read_bytes())
        self.assertEqual(doc["modes"], ["native"])
        self.assertEqual(set(doc["native_platforms"]), {"Windows", "Linux", "macOS"})
        self.assertEqual(doc["fixtures"], ["reset_db", "browser_compat_installed", "browser_compat_desktop"])
        phases = tuple(("!" if key == "browser_compat_action" else "") + value for step in doc["steps"]
                       for key, value in step.items() if key in ("browser_compat_action", "assert_browser_compat"))
        self.assertEqual(ops.plan(16), phases)
        with self.assertRaises(StepError):
            ops.plan(15)
        parser = Anchors()
        for key in ops.DOCUMENTS:
            page = ops.document(key, 2)
            self.assertIn("Edition 2", page)
            self.assertNotIn("$", page)
            self.assertIn("event.persisted", page)
            self.assertIn("bridge-absent", page)
            parser.feed(page)
        self.assertEqual(parser.links, [{"href": "article"}])
        self.assertEqual(ops.document("article", 1).count("Fjordstone"), 2)

    def test_history_requires_actual_restoration_and_reload_requires_a_fresh_get(self):
        for mode, reads in (("cached", 2), ("traversal", 3)):
            with self.subTest(mode=mode):
                case = scenario()
                arrive(case, "article")
                ops.arrival(case, "article", 1)
                arrive(case, "article", mode)
                ops.arrival(case, "article", 2, history=True)
                arrive(case, "article", "reload")
                ops.arrival(case, "article", 3, reload=True)
                self.assertEqual(case.expected["article"], reads)
                case.lab.rows.pop()
                with self.assertRaises(StepError):
                    ops.traffic(case.lab, case.expected)

    def test_duplicate_get_automatic_navigation_unverified_bridge_and_wrong_route_are_rejected(self):
        for failure in ("duplicate", "other-page", "no-bridge", "wrong-route", "post", "wrong-history"):
            with self.subTest(failure=failure), self.assertRaises(StepError):
                case = scenario()
                arrive(case, "journal", route="proxy" if failure == "wrong-route" else "direct",
                       method="POST" if failure == "post" else "GET")
                if failure == "duplicate":
                    case.lab.rows.append(case.lab.rows[0])
                elif failure == "other-page":
                    arrive(case, "map")
                elif failure == "no-bridge":
                    case.lab.notifications.remove(("journal", "bridge-absent"))
                ops.arrival(case, "journal", 1, history=failure == "wrong-history")

    def test_requires_the_expected_painted_document_and_matching_history_controls(self):
        state = {"back": True, "forward": False, "reload": True, "color": [11, 117, 87, 255]}
        self.assertTrue(ops.controls(state, "article", True, False))
        self.assertFalse(ops.controls(state, "journal", True, False))
        self.assertFalse(ops.controls(state, "article", False, True))
        self.assertFalse(ops.controls(dict(state, reload=False), "article", True, False))
        self.assertFalse(ops.controls(dict(state, color=[11, 117, 87, 0]), "article", True, False))

    def test_clipboard_is_exact_private_and_cleaned_on_success_or_failure(self):
        url = "http://test.invalid/secret/journal"
        for mismatch in (False, True):
            with self.subTest(mismatch=mismatch):
                io = Mock()
                io.port.clipboard.return_value = ""
                io.clipboard.return_value = url + ("extra" if mismatch else "")
                io.desktop.return_value = "owned-window"
                case = SimpleNamespace(input=io, owner=SimpleNamespace(values={"compat_journal": url}),
                                       lab=SimpleNamespace(rows=[]))
                states = [{"value": url, "selected": True}, {"value": ""}, {"value": url}]
                with patch.object(ops, "address", side_effect=states):
                    if mismatch:
                        with self.assertRaises(StepError):
                            ops.clipboard(case, None)
                    else:
                        result = ops.clipboard(case, None)
                        self.assertNotIn("secret", repr(result))
                        self.assertEqual([item.args[1] for item in io.key.call_args_list],
                                         [ops.CTRL + "+l", ops.CTRL + "+c", "BackSpace", ops.CTRL + "+v"])
                io.clear.assert_called_once()
        io = Mock()
        io.port.clipboard.return_value = "unowned"
        with self.assertRaises(StepError):
            ops.clipboard(SimpleNamespace(input=io, owner=case.owner), None)
        io.key.assert_not_called()
        io.clear.assert_not_called()

    def test_find_distinguishes_both_targets_and_the_reverse_traversal(self):
        io, lab, session = Mock(), Mock(), Mock()
        window = io.desktop.return_value
        session.execute.side_effect = ["Fjordstone"] * 4 + ["", True]
        lab.seen.side_effect = [0, 0, 2, 1]
        result = ops.find(SimpleNamespace(input=io, lab=lab), SimpleNamespace(session=session))
        self.assertTrue(result["focusReturned"])
        self.assertEqual([item.args for item in io.key.call_args_list],
                         [(window, key) for key in ("Enter", "Enter", "Shift+Enter", "Escape", "Escape")])
        self.assertEqual([item.args for item in lab.wait.call_args_list],
                         [("north", "scrolled", 1), ("south", "scrolled", 1), ("north", "scrolled", 2)])


if __name__ == "__main__":
    unittest.main()
