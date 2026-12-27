"""The registered browser-download verb must never search for generic desktop dialogs."""
from __future__ import annotations

from http.client import HTTPConnection
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from qa_ui_auto.fixtures.browser_http import BrowserServers
from qa_ui_auto.native_steps import NativeStepContext
from qa_ui_auto.browser_observations import save_path_native
from qa_ui_auto.steps import StepError


class BrowserOfferCaptionTests(unittest.TestCase):
    def setUp(self):
        td = TemporaryDirectory(); self.addCleanup(td.cleanup)
        self.directory = Path(td.name) / "case"; self.directory.mkdir()
        self.cfg = {"app": {"mode": "native"}}
        self.servers = BrowserServers(self.directory, "fixture-caption")
        self.addCleanup(self.servers.close)
        self.fc = SimpleNamespace(case_dir=self.directory, cfg=self.cfg, browser_site_servers=self.servers,
                                  values={"browser_site_origin": self.servers.origin})
        self.ctx = NativeStepContext(None, self.directory, self.cfg, fixture_context=self.fc)

    def test_registered_request_uses_current_original_binary_provenance_for_cancel_and_choose(self):
        dest = str(self.directory / "original.bin")
        for args in ({"action": "cancel"}, {"action": "choose", "path": dest}):
            with self.subTest(action=args["action"]), patch("qa_ui_auto.file_dialog.run", return_value="not a native receipt") as real:
                self.assertEqual(save_path_native(self.ctx, {**args, "offer_media": "binary"}), "not a native receipt")
                real.assert_called_once_with(self.ctx, {"kind": "save", **args,
                    "title": f"Save from {self.servers.origin} · application/octet-stream"})

    def test_linux_fixture_html_caption_preserves_its_response_content_type(self):
        with patch("qa_ui_auto.file_dialog.run", return_value="unit call") as real:
            save_path_native(self.ctx, {"action": "choose", "path": str(self.directory / "fixture.html"), "offer_media": "html-utf8"})
            self.assertEqual(real.call_args.args[1]["title"], f"Save from {self.servers.origin} · text/html; charset=utf-8")

    def test_missing_or_unknown_fixture_media_or_arbitrary_caption_never_reaches_native_dialog(self):
        for other in ({}, {"offer_media": "other"}, {"offer_media": "binary", "title": "Save as"},
                      {"offer_media": "binary", "origin": "elsewhere"}):
            with self.subTest(other=other), patch("qa_ui_auto.file_dialog.run") as real:
                with self.assertRaises(StepError): save_path_native(self.ctx, {"action": "cancel", **other})
                real.assert_not_called()

    def test_stale_fixture_record_or_unrelated_context_cannot_choose(self):
        for change in ("other-dir", "stale-origin", "no-owner", "browser-mode", "wrong-server-address"):
            ctx = NativeStepContext(None, self.directory, self.cfg, fixture_context=self.fc)
            cfg = {"app": {"mode": "browser"}} if change == "browser-mode" else self.cfg
            fc = SimpleNamespace(case_dir=self.directory.parent if change=="other-dir" else self.directory, cfg=cfg,
                browser_site_servers=self.servers if change!="no-owner" else None,
                values={"browser_site_origin":self.servers.origin if change!="stale-origin" else "http://127.0.0.1:1"})
            ctx.fixture_context = fc
            with self.subTest(change=change), patch("qa_ui_auto.file_dialog.run") as real, patch.object(
                self.servers, "origin_port", 1 if change=="wrong-server-address" else self.servers.origin_port
            ):
                with self.assertRaises(StepError): save_path_native(ctx, {"action": "cancel", "offer_media": "binary"})
                real.assert_not_called()

    def test_fixture_response_headers_independently_match_the_declared_caption_types(self):
        # Unit-level requests to this test's own original server, not a hosted
        # WebView, body transfer, or a fallback request for a product download.
        for route, media in (("/download", "binary"), ("/download/html", "html-utf8")):
            with self.subTest(route=route):
                conn = HTTPConnection(self.servers.origin_host, self.servers.origin_port, timeout=3)
                try:
                    conn.request("GET", route)
                    response = conn.getresponse()
                    self.assertEqual(response.status, 200)
                    self.assertTrue(response.getheader("Content-Disposition", "").startswith("attachment;"))
                    header = response.getheader("Content-Type")
                    self.assertTrue(response.read())
                finally:
                    conn.close()
                with patch("qa_ui_auto.file_dialog.run") as chooser:
                    save_path_native(self.ctx, {"action": "cancel", "offer_media": media})
                    self.assertEqual(chooser.call_args.args[1]["title"], f"Save from {self.servers.origin} · {header}")

    def test_retired_fixture_or_non_origin_listener_never_opens_an_os_chooser(self):
        with patch("qa_ui_auto.file_dialog.run") as chooser:
            with patch.object(self.servers.servers[0], "role", "not-origin"):
                with self.assertRaises(StepError):
                    save_path_native(self.ctx, {"action": "cancel", "offer_media": "binary"})
            self.servers.stopping.set()
            with self.assertRaises(StepError):
                save_path_native(self.ctx, {"action": "cancel", "offer_media": "binary"})
            chooser.assert_not_called()

    def test_every_registered_native_browser_save_declares_the_original_response(self):
        import yaml
        cases = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests/cases"
        count, html = 0, 0
        for source in sorted(cases.glob("TC-BROWSER-*.testcase.yaml")):
            c = yaml.safe_load(source.read_text(encoding="utf-8"))
            if "native" not in c["modes"]:
                continue
            latest = None
            for step in c["steps"]:
                if "browser_site_click" in step:
                    latest = step["browser_site_click"].get("native_target")
                if "save_download_path" not in step:
                    continue
                with self.subTest(case=c["id"], action=count):
                    self.assertIn("browser_site", c["fixtures"])
                    self.assertTrue(latest)
                    media = step["save_download_path"].get("offer_media")
                    self.assertEqual(media, "html-utf8" if latest == "html" else "binary")
                    if media == "html-utf8":
                        self.assertEqual(c["native_platforms"], ["Linux"])
                        html += 1
                    count += 1
        self.assertGreaterEqual(count, 19)
        self.assertGreaterEqual(html, 1)

    def test_schema_distinguishes_native_offer_media_from_browser_only_dialogs(self):
        import json
        from jsonschema import Draft202012Validator
        schema = Path(__file__).resolve().parents[1] / "schema" / "testcase.schema.json"
        check = Draft202012Validator(json.loads(schema.read_text(encoding="utf-8")))
        base = {"id":"TC-BROWSER-CAPTION", "title":"Owned chooser", "steps":[{"save_download_path":{"action":"cancel"}}]}
        self.assertTrue(check.is_valid({**base, "modes":["browser"]}))
        self.assertFalse(check.is_valid({**base, "modes":["browser","native"]}))
        for media, ok in (("binary", True), ("html-utf8", True), ("free-form", False)):
            request = {"save_download_path":{"action":"cancel", "offer_media":media}}
            self.assertEqual(check.is_valid({**base, "modes":["native"], "steps":[request]}), ok)
