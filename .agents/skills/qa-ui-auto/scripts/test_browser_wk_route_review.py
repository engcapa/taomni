"""A macOS hosted route transition must not pass without its original reviewed impact."""
import json
import socket
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import patch

from qa_ui_auto.browser_leave import ROUTE_STATUS, complete_route
from qa_ui_auto.fixtures.browser_http import BrowserServers
from qa_ui_auto.native_steps import NativeStepContext
from qa_ui_auto.steps import StepError


class Session:
    def __init__(self, mode):
        self.mode = mode
        self.review = {"state": "shown", "isolated": True, "originalSource": True,
                       "visibleDestination": True, "ownerMatches": True, "enabled": True,
                       "oneView": True, "presentation": "17"}
        self.settled = False
        self.clicks = []

    def execute(self, script):
        if script == ROUTE_STATUS:
            return {"warning": not self.settled, "editing": not self.settled,
                    "ready": self.settled, "mode": self.mode}
        if "qa-original-wk-route-review" in script:
            return self.review
        raise AssertionError("unexpected driver operation")

    def click(self, selector):
        self.clicks.append(selector)
        self.settled = True


class WkRouteApprovalTests(TestCase):
    @classmethod
    def setUpClass(cls):
        td = TemporaryDirectory()
        cls.addClassCleanup(td.cleanup)
        cls.root = Path(td.name) / "TC-BROWSER-006"
        cls.root.mkdir()
        cls.servers = BrowserServers(cls.root, "route-review-fixture")
        cls.addClassCleanup(cls.servers.close)
        with socket.socket() as closed:
            closed.bind(("127.0.0.1", 0))
            cls.closed = closed.getsockname()[1]
        cls.manifest = {"schema": "qa.browser-site.v2", "mode": "native", "origin": cls.servers.origin,
                        "closedPort": cls.closed}
        (cls.root / "browser-site-fixture.json").write_text(json.dumps(cls.manifest), encoding="utf-8")

    def setUp(self):
        host = patch("qa_ui_auto.browser_leave.platform.system", return_value="Darwin")
        host.start(); self.addCleanup(host.stop)
        self.s = Session("custom")
        cfg = {"app": {"mode": "native"}}
        self.fc = SimpleNamespace(case_id="TC-BROWSER-006", case_dir=self.root, cfg=cfg, browser_site_servers=self.servers,
                                  values={"browser_site_origin": self.servers.origin, "browser_site_closed_port": str(self.closed),
                                          "browser_site_proxy_app_port": str(self.servers.proxy_ports["app"])})
        self.ctx = NativeStepContext(self.s, self.root, cfg, fixture_context=self.fc)

    def test_both_fixed_original_transitions_require_the_one_identified_review(self):
        for target in ("custom", "app"):
            with self.subTest(target=target):
                self.s.mode = target; self.s.settled = False; self.s.clicks.clear()
                self.assertIn(target, complete_route(self.ctx, target))
                self.assertEqual(len(self.s.clicks), 1)
                self.assertIn('[data-presentation="17"]', self.s.clicks[0])

    def test_settled_preference_without_review_is_a_failure_not_a_shortcut(self):
        self.s.review = {"state": "settled-without-review"}; self.s.settled = True
        with self.assertRaises(StepError): complete_route(self.ctx, "custom")
        self.assertEqual(self.s.clicks, [])

    def test_refuses_every_unqualified_or_unidentified_review_without_clicking(self):
        good = self.s.review.copy()
        for field in ("isolated","originalSource","visibleDestination","ownerMatches","enabled","oneView","presentation"):
            with self.subTest(field=field):
                self.s.review = {**good, field: False}
                with self.assertRaises(StepError): complete_route(self.ctx, "custom")
                self.assertEqual(self.s.clicks, [])

    def test_replacement_after_original_click_never_receives_a_second_confirmation(self):
        def replaced(selector):
            self.s.clicks.append(selector)
            self.s.review = {**self.s.review, "presentation": "18"}
        self.s.click = replaced
        with self.assertRaisesRegex(StepError, "different route review"): complete_route(self.ctx, "custom")
        self.assertEqual(len(self.s.clicks), 1)
        self.assertIn('[data-presentation="17"]', self.s.clicks[0])

    def test_unowned_case_directory_origin_or_different_recorded_port_never_acts(self):
        for name, change in [("case", lambda: setattr(self.fc,"case_id","OTHER")),
                             ("root", lambda: setattr(self.fc,"case_dir",self.root.parent)),
                             ("origin", lambda: self.fc.values.update(browser_site_origin="https://example.invalid")),
                             ("port", lambda: self.fc.values.update(browser_site_closed_port="1"))]:
            with self.subTest(name=name):
                self.fc.case_id="TC-BROWSER-006";self.fc.case_dir=self.root
                self.fc.values.update(browser_site_origin=self.servers.origin,browser_site_closed_port=str(self.closed))
                change()
                with self.assertRaises(StepError): complete_route(self.ctx, "custom")
                self.assertEqual(self.s.clicks, [])
