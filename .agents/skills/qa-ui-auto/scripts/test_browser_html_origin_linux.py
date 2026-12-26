"""The GTK helper may only operate inside one owned, isolated QA run."""
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from qa_ui_auto.html_origin_linux import isolated_origin


class HtmlOriginOwnership(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.case = self.root / "TC-FILE-OPEN-009"
        self.case.mkdir()
        self.app = self.root / "test-binary"
        self.app.touch()
        self.origin = "http://127.0.0.1:32101"
        self.receipt = self.root / "native-isolation.json"
        self.manifest = self.case / "html-network-fixture.json"
        self.receipt.write_text(json.dumps({"identifier": "com.taomni.app.qa", "binary": str(self.app)}))
        self.manifest.write_text(json.dumps({"mode": "native", "origin": self.origin}))
        self.desktop = {"DISPLAY": ":512", "DBUS_SESSION_BUS_ADDRESS": "test-bus"}
        self.env = dict(self.desktop, NEWMOB_DATA_DIR=self.root / "native-appdata",
                        NEWMOB_CONFIG_DIR=self.root / "native-appconfig",
                        NEWMOB_CACHE_DIR=self.root / "native-appcache")

    def check_owner(self):
        resolve = Path.resolve
        app = self.app

        def resolve_process(path, **kwargs):
            if path == Path("/proc/74/exe"):
                return app
            return resolve(path, **kwargs)

        contents = b"".join(f"{key}={value}\0".encode() for key, value in self.env.items())
        with patch.dict(os.environ, self.desktop), patch.object(Path, "resolve", resolve_process), \
                patch.object(Path, "read_bytes", return_value=contents):
            return isolated_origin(74, self.case)

    def test_matching_qa_process_and_run_return_only_the_fixture_origin(self):
        self.assertEqual(self.check_owner(), self.origin)
        for key in self.env:
            with self.subTest(key=key), patch.dict(self.env, {key: "other"}):
                self.assertIsNone(self.check_owner())

    def test_primary_desktop_and_non_qa_identifier_are_rejected(self):
        with patch.dict(self.desktop, DISPLAY=":0"), patch.dict(self.env, DISPLAY=":0"):
            self.assertIsNone(self.check_owner())
        self.receipt.write_text(json.dumps({"identifier": "com.taomni.app", "binary": str(self.app)}))
        self.assertIsNone(self.check_owner())

    def test_no_external_or_credential_bearing_url_is_accepted(self):
        for origin in ("https://example.org", "http://user@127.0.0.1:32101", self.origin+"/path"):
            self.manifest.write_text(json.dumps({"mode": "native", "origin": origin}))
            self.assertIsNone(self.check_owner())
