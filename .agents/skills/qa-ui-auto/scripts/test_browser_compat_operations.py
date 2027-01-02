"""Offline contracts for the installed common-browsing scenario. No desktop or network access."""
from __future__ import annotations

import asyncio
from html.parser import HTMLParser
from types import SimpleNamespace
import unittest
from unittest.mock import AsyncMock, Mock, patch

import yaml

from native_build import ROOT
from qa_ui_auto.fixtures.browser_compat import history_socket, operations as ops
from qa_ui_auto.fixtures.browser_compat.lab import Lab
from qa_ui_auto.fixtures.browser_compat.route_download import Payload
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
    if key == "journal" and kind == "navigate":
        case.lab.rows.append({"task": "journal-stream", "method": "GET", "route": "direct"})
        case.lab.notifications.append(("journal", "socket"))
    event = {"traversal": "loaded", "cached": "same", "reload": "network"}.get(kind)
    if event:
        case.lab.notifications.append((key, event))
    case.lab.notifications.extend([(key, "bridge-absent"), (key, "ready")])


class OperationTests(unittest.TestCase):
    def test_durable_download_requires_its_ready_profile_and_no_auto_replay(self):
        transfer = Payload(SimpleNamespace(lab=SimpleNamespace(extensions={})))
        transfer.index = 0
        transfer.events = [{"route": "direct", "first": 0, "mismatched": False}]
        count = 2 * 1024 * 1024
        row = {"phase": "paused", "text": f"{count} B", "ready": True}
        ctx = Mock()
        ctx.session.execute.return_value = row
        with patch.object(transfer, "partial", return_value=count), patch(
                "qa_ui_auto.fixtures.browser_compat.route_download.time.sleep"):
            self.assertEqual(transfer.suspended(ctx), {
                "paused": True, "profileReady": True, "offset": count, "oldConnections": 0})
            for change in ({"ready": False}, {"phase": "cancelled"}, {"text": "0 B"}):
                with self.subTest(change=change), self.assertRaises(StepError):
                    ctx.session.execute.return_value = row | change
                    transfer.suspended(ctx)
            ctx.session.execute.return_value = row
            transfer.events.append({"route": "http", "first": count, "mismatched": False})
            with self.assertRaises(StepError):
                transfer.suspended(ctx)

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


class HistorySocketTests(unittest.TestCase):
    def setUp(self):
        self.case = scenario()
        lab = self.lab = self.case.lab
        lab.paths, lab.channels, lab.extensions = set(), set(), {}
        lab.case = SimpleNamespace(record=Mock())
        lab.perform = asyncio.run
        lab.token = "once"
        lab.access = SimpleNamespace(origin=lambda secure: "http://fixture.test")
        self.sockets = history_socket.HistorySockets(lab)
        self.initial = dict(mount="one", document=1)
        self.next = dict(mount="one", document=2)
        self.back = dict(mount="one", document=3)

    def connect(self, key="journal", edition=1):
        item = history_socket.NavigationSocket()
        item.ws = Mock(closed=False, close_code=None)
        item.transport = Mock()
        item.transport.is_closing.return_value = False
        self.sockets.entries[key, edition] = item
        item.answered = True
        self.lab.channels.add(item.ws)
        arrive(self.case, key)
        if key == "map":
            self.lab.rows.append(dict(task="map-stream", method="GET", route="direct"))
            self.lab.notifications.append(("map", "socket"))
        ops.arrival(self.case, key, edition)
        return item

    def release(self, item):
        self.lab.channels.remove(item.ws)
        item.ws.closed = item.finished = True
        item.transport.is_closing.return_value = True
        item.ws.close_code = 1001
        item.ws.close.assert_not_called()

    def immediate(self, operation, reason, seconds):
        self.assertEqual(seconds, 8)
        result = operation()
        if not result:
            raise StepError(reason)
        return result

    def test_endpoints_preserve_no_store_article_and_never_close_or_reconnect_from_script(self):
        self.lab.paths.update(ops.DOCUMENTS)
        self.case.input = Mock()
        self.case.input.port.clipboard.return_value = ""
        self.case.stack = Mock()
        with patch.object(ops, "Lab", return_value=self.lab), patch.object(ops, "Input"):
            ops.prepare(self.case)
        for key in ops.DOCUMENTS:
            for edition in (1, 2):
                self.lab.rows.append(dict(task=key, route="direct", method="GET"))
                req = SimpleNamespace(match_info={"task": key}, method="GET", query={})
                response = asyncio.run(self.lab.extensions[key](req, "direct"))
                self.assertEqual(response.headers["Cache-Control"], "no-cache" if key == "journal" else "no-store")
                self.assertEqual(response.headers["Referrer-Policy"], "no-referrer")
                watched = key == "map" or (key == "journal" and edition == 1)
                self.assertEqual(response.text.count("new WebSocket("), int(watched))
                self.assertNotIn(".close(", response.text)
                self.assertNotIn("$", response.text)
                if watched:
                    self.assertIn('addEventListener("pagehide"', response.text)
                    self.assertIn("if (!event.isTrusted) return", response.text)

    def test_cached_history_must_be_the_original_and_close_by_back(self):
        item = self.connect()
        self.sockets.opened("journal", 1, self.initial)
        with patch.object(history_socket, "until", self.immediate):
            for hidden in ("not-observed", "not-persisted"):
                item.hidden = hidden
                with self.assertRaises(StepError):
                    self.sockets.history("second", self.next)
            item.hidden = "persisted"
            self.assertTrue(self.sockets.history("second", self.next)["original"])
            for bad in (self.initial, dict(mount="other", document=2)):
                with self.assertRaises(StepError):
                    self.sockets.history("second", bad)
            arrive(self.case, "journal", "cached")
            self.lab.notifications.append(("journal-stream", "same"))
            ops.arrival(self.case, "journal", 2, history=True)
            with self.assertRaises(StepError):
                self.sockets.history("returned", self.back)
            self.lab.channels.clear()
            with self.assertRaises(StepError):
                self.sockets.history("returned", self.back)
            self.lab.channels.add(item.ws)
            self.release(item)
            self.assertTrue(self.sockets.history("returned", self.back)["restoredOriginal"])
            item.hidden = "not-persisted"
            with self.assertRaises(StepError):
                self.sockets.history("returned", self.back)
            item.hidden = "persisted"
            self.lab.notifications.append(("journal-stream", "same"))
            with self.assertRaises(StepError):
                self.sockets.history("returned", self.back)

    def test_network_traversal_fetches_again_without_restarting_the_original_session(self):
        item = self.connect()
        self.sockets.opened("journal", 1, self.initial)
        self.release(item)
        self.assertTrue(self.sockets.history("second", self.next)["closed"])
        arrive(self.case, "journal", "traversal")
        ops.arrival(self.case, "journal", 2, history=True)
        self.assertFalse(self.sockets.history("returned", self.back)["restoredOriginal"])
        for row in (dict(task="journal-stream", route="direct", method="GET"),
                    dict(task="map-stream", route="direct", method="GET"),
                    dict(task="unknown", route="direct", method="GET")):
            self.lab.rows.append(row)
            with self.assertRaises(StepError):
                ops.traffic(self.lab, self.case.expected)
            self.lab.rows.pop()
        stream = self.lab.rows[1]
        for field, value in (("route", "proxy"), ("method", "POST")):
            with patch.dict(stream, {field: value}), self.assertRaises(StepError):
                ops.traffic(self.lab, self.case.expected)

    def test_each_map_requires_a_fresh_live_peer_and_a_real_close_before_retirement(self):
        item = self.connect()
        self.sockets.opened("journal", 1, self.initial)
        self.release(item)
        with patch.object(history_socket, "until", self.immediate):
            for i, start, end in ((1, "third", "original-intact"), (2, "reopened", "retained")):
                peer = self.connect("map", i)
                page = dict(mount=f"map-{i}", document=1)
                self.assertTrue(self.sockets.tab(start, page)["original"])
                self.assertTrue(self.sockets.tab("switched", self.next)["original"])
                self.assertTrue(self.sockets.tab("selected", page)["original"])
                with self.assertRaises(StepError):
                    self.sockets.tab("selected", self.initial)
                with self.assertRaises(StepError):
                    self.sockets.tab(start, page)
                peer.hidden = "persisted"
                with self.assertRaises(StepError):
                    self.sockets.tab("switched", self.next)
                with self.assertRaises(StepError):
                    self.sockets.tab(end, self.next)
                with self.assertRaises(StepError):
                    self.sockets.drained()
                self.release(peer)
                self.assertTrue(self.sockets.tab(end, self.next)["closed"])
            self.sockets.drained()

    def test_reject_cross_origin_wrong_order_wrong_route_and_overlapping_upgrades(self):
        from aiohttp import web
        req = SimpleNamespace(match_info={"task": "journal-stream"}, method="GET", query={},
                              headers={"Origin": "http://fixture.test"}, transport=Mock())
        self.lab.rows.extend([dict(task=k) for k in ("journal", "journal-stream")])
        with patch.dict(req.headers, {"Origin": "http://different.test"}), self.assertRaises(StepError):
            asyncio.run(self.sockets.serve(req, "direct"))
        with self.assertRaises(StepError):
            asyncio.run(self.sockets.serve(req, "proxy"))
        with patch.dict(req.match_info, {"task": "map-stream"}), self.assertRaises(StepError):
            asyncio.run(self.sockets.serve(req, "direct"))
        with patch.object(web, "WebSocketResponse") as upgrade:
            ws = upgrade.return_value = AsyncMock(closed=False)
            ws.__aiter__.return_value = [SimpleNamespace(data="open-once-journal-1")]
            asyncio.run(self.sockets.serve(req, "direct"))
            ws.send_str.assert_awaited_once_with("answer-once-journal-1")
            ws.close.assert_not_called()
            with self.assertRaises(StepError):
                asyncio.run(self.sockets.serve(req, "direct"))
            self.lab.rows.extend([dict(task=k) for k in ("map", "map-stream")])
            req.match_info["task"] = "map-stream"
            with self.assertRaises(StepError):
                asyncio.run(self.sockets.serve(req, "direct"))
            upgrade.assert_called_once()


if __name__ == "__main__":
    unittest.main()
