from contextlib import closing
import hashlib
from io import BytesIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from PIL import Image

from qa_ui_auto.fixtures.browser_http import BrowserServers
from qa_ui_auto.offline_workspace_report import (
    COLORS, CONTROL, prepare, report_assets, verify_report, verify_requests,
)
from qa_ui_auto.steps import StepError


class WorkspaceReportTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.case = Path(temp.name) / "TC-BV2-005"
        self.case.mkdir()
        self.log = self.case / "browser-site.jsonl"
        self.origin = "http://127.0.0.1:35011"

    def test_explorer_phases_are_bound_to_the_named_fixture(self):
        files = {name: hashlib.sha256(data).hexdigest() for name, data in report_assets(self.origin).items()}
        for case, phases in (
            ("TC-FILE-OPEN-005", ("explorer", "refreshed", "reopened")),
            ("TC-BROWSER-070", ("explorer", "refreshed")),
            ("TC-BROWSER-071", ("explorer", "cancelled", "reopened")),
        ):
            folder = self.case.parent / case
            folder.mkdir()
            site = {"origin": self.origin, "mode": "native", "schema": "qa.browser-site.v2",
                    "serverLog": str(folder / "browser-site.jsonl")}
            (folder / "browser-site-fixture.json").write_text(json.dumps(site), encoding="utf8")
            for phase in ("workspace", "after-save", "explorer", "reopened", "cancelled", "refreshed"):
                with self.subTest(case=case, phase=phase):
                    if phase in phases:
                        verify_report(folder, {"files": files}, "native", phase)
                    else:
                        with self.assertRaises(StepError):
                            verify_report(folder, {"files": files}, "native", phase)

    def test_rendered_probe_contains_original_heading_script_and_one_pixel_png(self):
        files = report_assets(self.origin)
        page = files["report.html"]
        for value in (b"File open HTML", b"FILE_OPEN_RESOURCES", b"FILE_OPEN_PARENT_BLOCKED",
                      b"FILE_OPEN_NETWORK_BLOCKED", b"document.body.replaceChildren()", b"/offline-image",
                      b"/offline-fetch", b"assets/local.css", b"assets/pixel.png", b"assets/block.svg"):
            self.assertIn(value, page)
        self.assertIn(b"/offline-background", files["assets/local.css"])
        self.assertIn(b"currentColor", files["assets/local.css"])
        with Image.open(BytesIO(files["assets/pixel.png"])) as png:
            self.assertEqual(png.size, (1, 1))
            self.assertEqual(png.getpixel((0, 0)), COLORS[1])

    def test_server_identity_and_exact_origin_checked_before_any_request(self):
        for origin in ("http://localhost:8123", "http://127.0.0.1:80", "http://127.0.0.1:65536",
                       self.origin + "/b", "http://127.0.0.1:35011@other.invalid", self.origin):
            server = SimpleNamespace(origin=origin, origin_port=35012, origin_host="127.0.0.1")
            with self.subTest(origin=origin), patch("qa_ui_auto.offline_workspace_report.HTTPConnection") as http:
                with self.assertRaises(StepError):
                    prepare(SimpleNamespace(browser_site_servers=server), {})
                http.assert_not_called()

    def test_live_loopback_control_and_any_additional_request(self):
        from http.client import HTTPConnection
        server = BrowserServers(self.case, "workspace-test")
        self.addCleanup(server.close)
        files = {}
        prepare(SimpleNamespace(browser_site_servers=server), files)
        self.assertEqual(verify_requests(self.case), {"controlRequests": 1, "previewRequests": 0})
        with closing(HTTPConnection("127.0.0.1", server.origin_port, timeout=3)) as connection:
            connection.request("GET", "/offline-image")
            connection.getresponse().read()
        with self.assertRaisesRegex(StepError, "no preview or proxy"):
            verify_requests(self.case)

    def test_missing_stale_or_wrong_role_control_is_not_evidence(self):
        control = {"event": "request", "role": "origin", "method": "GET",
                   "path": "/a", "query": CONTROL, "status": 200}
        for edits in ({"role": "app"}, {"query": ""}, {"status": 404}, {"event": "response"}, {"path": "/b"}):
            self.log.write_text(json.dumps({**control, **edits}), encoding="utf8")
            with self.subTest(edits=edits), self.assertRaises(StepError):
                verify_requests(self.case)

    def test_phase_origin_log_and_all_four_asset_hashes_are_bound_to_the_case(self):
        site = {"schema": "qa.browser-site.v2", "mode": "native", "origin": self.origin,
                "serverLog": str(self.log)}
        site_path = self.case / "browser-site-fixture.json"
        site_path.write_text(json.dumps(site), encoding="utf8")
        files = {k: hashlib.sha256(v).hexdigest() for k, v in report_assets(self.origin).items()}
        for phase in ("workspace", "before-save", "after-save"):
            verify_report(self.case, {"files": files}, "native", phase)
        for name in files:
            with self.subTest(name=name), self.assertRaises(StepError):
                verify_report(self.case, {"files": {**files, name: "0" * 64}}, "native", "workspace")
        with self.assertRaises(StepError):
            verify_report(self.case, {"files": files}, "native", "detached")
        for change in ({"origin": "http://127.0.0.1:12345"}, {"serverLog": "other"}, {"mode": "browser"}):
            site_path.write_text(json.dumps({**site, **change}), encoding="utf8")
            with self.subTest(change=change), self.assertRaises(StepError):
                verify_report(self.case, {"files": files}, "native", "workspace")
