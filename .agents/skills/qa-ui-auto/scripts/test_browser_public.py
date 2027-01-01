"""Offline checks for the live network case. These never contact a website."""
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
from urllib.parse import urlsplit

import yaml

from native_build import ROOT
from qa_ui_auto.fixtures import browser_public as public
from qa_ui_auto.steps import StepError


class PublicWorkbench(unittest.TestCase):
    def test_explicit_network_consent_required_before_install(self):
        owner = SimpleNamespace(case_id=public.CASE, fixtures=("reset_db", "browser_public"),
                                cfg={"app": {"mode": "native"}})
        with patch.dict(os.environ, TAOMNI_QA_BROWSER_PUBLIC=""):
            with self.assertRaisesRegex(StepError, "TAOMNI_QA_BROWSER_PUBLIC"):
                public.setup(owner)

    def test_all_sites_use_the_real_address_bar_and_close_before_the_next(self):
        file = next((ROOT / "qa-ui-auto-tests/cases").glob(public.CASE + "-*.testcase.yaml"))
        case = yaml.safe_load(file.read_bytes())
        self.assertEqual(case["modes"], ["native"])
        self.assertEqual(set(case["native_platforms"]), {"macOS", "Windows", "Linux"})
        self.assertEqual(len({urlsplit(url).hostname for url in public.SITES.values()}), 20)
        for i, (name, url) in enumerate(public.SITES.items()):
            parsed = urlsplit(url)
            self.assertEqual(parsed.scheme, "https")
            self.assertFalse(parsed.username or parsed.password or parsed.query or parsed.fragment)
            self.assertNotIn("google", parsed.hostname)
            start = 9 + 5 * i
            fill, submit, visit, close, closed = case["steps"][start:start + 5]
            self.assertEqual(fill["fill"], {"selector": '[data-testid="bv2-address"]',
                                            "value": "$" + "{fixture.public_" + name + "}"})
            self.assertEqual(submit["press"], {"selector": fill["fill"]["selector"], "key": "Enter"})
            self.assertEqual(visit, {"assert_browser_public": name})
            self.assertEqual(close, {"click": '[data-testid="bv2-private"] + button'})
            self.assertEqual(closed, {"assert_browser_public": "closed"})
        self.assertEqual(case["steps"][-2:], [{"assert_browser_public": "complete"},
                                              {"assert_no_runtime_errors": None}])

    def test_requires_destination_document_pixels_and_lease_together(self):
        good = dict(origin="https://cn.bing.com/", tabs=1, surfaces=1, document=1,
                    loading=False, error="", lease=True, frame=4, colors=11, detail=903,
                    width=1032, height=380)
        self.assertTrue(public.accepted("bing", good))
        self.assertTrue(public.accepted("bing", dict(good, origin="https://www.bing.com")))
        for change in [dict(loading=True), dict(origin="https://cn.bing.com.example.org"),
                       dict(origin="http://cn.bing.com"), dict(document=0), dict(error="certificate"),
                       dict(error="network"), dict(frame=0), dict(colors=1), dict(detail=2),
                       dict(lease=False), dict(surfaces=2), dict(width=0), dict(tabs=0)]:
            self.assertFalse(public.accepted("bing", {**good, **change}), change)

    def test_aggregate_retains_a_failed_site_and_missing_release(self):
        with TemporaryDirectory() as root:
            rows = [dict(key=k, passed=k != "bing", released=k != "gov") for k in public.SITES]
            owner = SimpleNamespace(case_dir=root, case_id=public.CASE, public_open=False,
                                    public_rows=rows, public_digest="a" * 64)
            ctx = SimpleNamespace(case_dir=root, fixture_context=owner, session=Mock())
            ctx.session.execute.return_value = public.ORIGIN[public.platform.system()]
            with self.assertRaisesRegex(StepError, "bing, gov"):
                public.run(ctx, "complete")
            report = json.loads((Path(root) / "public-matrix.json").read_bytes())
            self.assertEqual(report["failed"], ["bing", "gov"])
            self.assertEqual(len(report["sites"]), 20)
            owner.public_open = True
            with self.assertRaisesRegex(StepError, "Close"):
                public.run(ctx, "complete")
