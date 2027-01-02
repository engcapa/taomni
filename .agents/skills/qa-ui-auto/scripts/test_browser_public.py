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
    def test_close_timeout_keeps_the_lease_failure_and_only_records_bounded_categories(self):
        from qa_ui_auto.fixtures.browser_compat import windows_admission
        with TemporaryDirectory() as directory, patch.object(public.platform, "system", return_value="Windows"), \
                patch.dict(os.environ, TAOMNI_QA_BROWSER_COMPAT_STAGE="qa"):
            folder = Path(directory).resolve()
            owner = SimpleNamespace(case_id=public.CASE, case_dir=folder, public_open=True,
                                    workbench_marker=folder / "data/profile.lock", public_rows=[{"key": "ithome"}])
            ctx = SimpleNamespace(fixture_context=owner, case_dir=folder, session=Mock())
            ctx.session.execute.return_value = public.ORIGIN["Windows"]
            watch = folder / "data/.qa-browser-watch"
            watch.mkdir(parents=True)
            file = watch / "11111111-2222-4333-8444-555555555555.json"
            denied = dict(schema=1, stage="exit-census", line=817, kind="refused")
            file.write_text(json.dumps(denied))
            row = dict(tabs=1, surfaces=0, empty=True, lease=True, error="private detail",
                       mount="private token", sandbox="", transport="", origin="private site")
            with patch.object(public, "observe", return_value=row), \
                    patch.object(public.time, "monotonic", side_effect=[0, 25]), \
                    self.assertRaisesRegex(StepError, "did not release.*ithome"):
                public.run(ctx, "closed")
            self.assertTrue(owner.public_open)
            self.assertNotIn("released", owner.public_rows[-1])
            result = json.loads((folder / "public-ithome-close.json").read_bytes())
            self.assertEqual(result, dict(lease=True, mount=True, error=True, singleTab=True,
                                          empty=True, surfaces=False, transport=False, sandbox=False,
                                          windowsWatchFailures=[denied]))
            for stage in ("exit-code", "exit-ack", "exit-census", "exit-intents", "exit-ownership",
                          "exit-dictionaries", "exit-container", "exit-files"):
                valid = dict(denied, stage=stage)
                self.assertEqual(windows_admission.project_watch(json.dumps(valid)), valid)
            with self.assertRaises(StepError):
                windows_admission.project_watch(json.dumps(dict(denied, stage="exit-path/private")))
            with self.assertRaises(StepError):
                public.save_close_failure(ctx, "../private", row)

    def test_mac_comparison_requires_unique_clean_exit_in_addition_to_profile_release(self):
        from qa_ui_auto.fixtures.browser_compat import posix_metrics
        with TemporaryDirectory() as directory, patch.object(public.platform, "system", return_value="Darwin"), \
                patch.object(posix_metrics, "target", return_value="darwin-aarch64"), \
                patch.dict(os.environ, TAOMNI_QA_BROWSER_COMPAT_STAGE="qa"):
            folder = Path(directory).resolve()
            owner = SimpleNamespace(case_id=public.CASE, case_dir=folder, public_open=True,
                                    workbench_marker=folder / "data/.cef-owner", public_rows=[{"key": "baidumap"}])
            ctx = SimpleNamespace(fixture_context=owner, case_dir=folder, session=Mock())
            ctx.session.execute.return_value = public.ORIGIN["Darwin"]
            metrics = folder / "data/.qa-browser-metrics"
            metrics.mkdir(parents=True)
            file = metrics / "11111111-2222-4333-8444-555555555555.json"
            evidence = {"intent": [[0, 0], [1, 1], [1, 1], [1, 1], [1, 1], [0, 0], [0, 0]]}
            good = dict(schema=1, platform="darwin-aarch64", binding="b" * 64, phase="shutdown",
                        diagnostic=False, admitted=True, retired=True, exitCode=0, notices=[],
                        failure=None, evidence=evidence)
            denied = dict(good, exitCode=None, phase="live", failure="browser-apple-udp-peer")
            file.write_text(json.dumps(denied))
            blank = dict(tabs=1, surfaces=0, empty=True, lease=False, error="")
            with patch.object(public, "observe", return_value=dict(blank, lease=True)), \
                    patch.object(public.time, "monotonic", side_effect=[0, 25]), \
                    self.assertRaisesRegex(StepError, "did not release.*baidumap"):
                public.run(ctx, "closed")
            result = json.loads((folder / "public-baidumap-close.json").read_bytes())
            self.assertEqual(result["posixRetirements"], [denied])
            self.assertTrue(owner.public_open)
            self.assertFalse((folder / "public-baidumap-release.json").exists())
            with patch.object(public, "observe", return_value=blank):
                owner.public_rows = [{"key": "gov"}]
                with self.assertRaisesRegex(StepError, "orderly"):
                    public.run(ctx, "closed")
                self.assertFalse((folder / "public-gov-release.json").exists())
                self.assertNotIn("released", owner.public_rows[-1])
                file.write_text(json.dumps(good))
                public.run(ctx, "closed")
                self.assertEqual(owner.public_rows[-1]["nativeExit"], good)
                self.assertTrue(owner.public_rows[-1]["released"])
                path = folder / "public-gov-release.json"
                raw = path.read_bytes()
                self.assertEqual(json.loads(raw), dict(key="gov", released=True, nativeExit=good,
                                                        seconds=owner.public_rows[-1]["releaseSeconds"]))
                owner.public_open = True
                owner.public_rows.append({"key": "bing"})
                with self.assertRaisesRegex(StepError, "orderly"):
                    public.run(ctx, "closed")
                self.assertTrue(owner.public_open)
                self.assertEqual(path.read_bytes(), raw)
                self.assertFalse((folder / "public-bing-release.json").exists())
                self.assertNotIn("released", owner.public_rows[-1])

    def test_explicit_network_consent_required_before_install(self):
        owner = SimpleNamespace(case_id=public.CASE, fixtures=("reset_db", "browser_public"),
                                cfg={"app": {"mode": "native"}})
        with patch.dict(os.environ, TAOMNI_QA_BROWSER_PUBLIC=""):
            with self.assertRaisesRegex(StepError, "TAOMNI_QA_BROWSER_PUBLIC"):
                public.setup(owner)

    def reviewed(self, case):
        steps = case["steps"]
        if case["id"] in public.REGRESSIONS:
            self.assertEqual(steps[3], {"assert_browser_public": "installed"})
            steps = steps[:3] + steps[4:]
        self.assertEqual(steps[5:12], [
            {"click": '[data-testid="settings-browser-manage"]'},
            {"fill": {"selector": '[data-testid="settings-search-input"]', "value": "module store"}},
            {"wait_for": {"selector": '[data-testid="module-action-enable-tao-browser"]:enabled:not([aria-busy=true])', "timeout_sec": 135}},
            {"click": '[data-testid="module-action-enable-tao-browser"]:enabled'},
            {"wait_for": {"selector": '[data-testid="module-action-disable-tao-browser"]:enabled:not([aria-busy=true])', "timeout_sec": 135}},
            {"fill": {"selector": '[data-testid="settings-search-input"]', "value": "browser proxy"}},
            {"wait_for": {"selector": '[data-testid="bv2-control"][data-engine="ready"]', "timeout_sec": 150}},
        ])
        steps = steps[:5] + steps[8:9] + steps[12:]
        self.assertEqual(steps[7:10], [
            {"wait_for": '[data-testid="bv2-transport-policy"][data-policy="chromeDefault"]'},
            {"wait_for": '[data-testid="bv2-effective-route"][data-route="notRunning"]'},
            {"assert_attribute": {"selector": '[data-testid="bv2-effective-route"]',
                                  "name": "data-review-required", "equals": "true"}},
        ])
        self.assertIn("press", steps[13])
        self.assertEqual(steps[14], {"assert_focus_on": '[data-testid="bv2-route-cancel"]'})
        self.assertEqual([item["assert_text"]["contains"] for item in steps[15:18]],
                         ["outside the web proxy", "never retry directly", "Affected tabs 0"])
        self.assertEqual(steps[18], {"assert_count": {"selector": '[data-testid="bv2-surface"]', "equal": 0}})
        self.assertEqual(steps[19], {"click": '[data-testid="bv2-route-accept"]'})
        self.assertEqual(steps[20], {"assert_not_visible": '[data-testid="bv2-route-review"]'})
        return steps[:7] + steps[10:14] + steps[21:]

    def test_all_sites_use_the_real_address_bar_and_close_before_the_next(self):
        file = next((ROOT / "qa-ui-auto-tests/cases").glob(public.CASE + "-*.testcase.yaml"))
        case = yaml.safe_load(file.read_bytes())
        self.assertEqual(case["modes"], ["native"])
        self.assertEqual(set(case["native_platforms"]), {"macOS", "Windows", "Linux"})
        self.assertEqual(len({urlsplit(url).hostname for url in public.SITES.values()}), 20)
        checked = self.reviewed(case)
        self.assertEqual(len(checked), 111)
        for i, (name, url) in enumerate(public.SITES.items()):
            parsed = urlsplit(url)
            self.assertEqual(parsed.scheme, "https")
            self.assertFalse(parsed.username or parsed.password or parsed.query or parsed.fragment)
            self.assertNotIn("google", parsed.hostname)
            start = 9 + 5 * i
            fill, submit, visit, close, closed = checked[start:start + 5]
            self.assertEqual(fill["fill"], {"selector": '[data-testid="bv2-address"]',
                                            "value": "$" + "{fixture.public_" + name + "}"})
            self.assertEqual(submit["press"], {"selector": fill["fill"]["selector"], "key": "Enter"})
            self.assertEqual(visit, {"assert_browser_public": name})
            self.assertEqual(close, {"click": '[data-testid="bv2-close-tab"]'})
            self.assertEqual(closed, {"assert_browser_public": "closed"})
        self.assertEqual(case["steps"][-2:], [{"assert_browser_public": "complete"},
                                              {"assert_no_runtime_errors": None}])

    def test_each_crash_has_an_isolated_native_case_and_its_own_verdict(self):
        self.assertEqual(len(public.ALL_SITES), 22)
        self.assertEqual(set(public.REGRESSIONS), {"TC-BV2-PUBLIC-002", "TC-BV2-PUBLIC-003"})
        for case_id, sites in public.REGRESSIONS.items():
            key, = sites
            self.assertNotIn(key, public.SITES)
            file, = (ROOT / "qa-ui-auto-tests/cases").glob(case_id + "-*.testcase.yaml")
            case = yaml.safe_load(file.read_bytes())
            self.assertEqual(case["modes"], ["native"])
            self.assertIn("crash-regression", case["tags"])
            self.assertEqual(set(case["native_platforms"]), {"macOS", "Windows", "Linux"})
            self.assertEqual(case["steps"][3], {"assert_browser_public": "installed"})
            checked = self.reviewed(case)
            self.assertEqual(checked[9]["fill"]["value"], "${fixture.public_" + key + "}")
            self.assertEqual(checked[11:], [
                {"assert_browser_public": key},
                {"click": '[data-testid="bv2-close-tab"]'},
                {"assert_browser_public": "closed"},
                {"assert_browser_public": "complete"},
                {"assert_visible": '[data-testid="bv2-workbench"]'},
                {"assert_no_runtime_errors": None},
            ])
            with TemporaryDirectory() as root:
                owner = SimpleNamespace(case_dir=root, case_id=case_id, public_open=False,
                                        public_rows=[], public_digest="a" * 64)
                ctx = SimpleNamespace(case_dir=root, fixture_context=owner, session=Mock())
                ctx.session.execute.return_value = public.ORIGIN[public.platform.system()]
                with self.assertRaisesRegex(StepError, "Out-of-order"):
                    public.run(ctx, "bing")
                owner.public_rows.append(dict(key=key, passed=True, released=True))
                public.run(ctx, "complete")
                report = json.loads((Path(root) / "public-matrix.json").read_bytes())
                self.assertEqual(report["sites"], owner.public_rows)
                self.assertEqual(report["failed"], [])
                html = (Path(root) / "public-matrix.html").read_text(encoding="utf8")
                self.assertIn("1 / 1", html)
                self.assertEqual(html.count("<article>"), 1)

    def test_site_failure_is_reported_without_a_webdriver_error_envelope(self):
        with TemporaryDirectory() as root:
            owner = SimpleNamespace(workbench_marker=Path(root) / "absent")
            ctx = SimpleNamespace(fixture_context=owner, session=Mock())
            ctx.session.execute.return_value = {"pageError": "certificate"}
            result = public.observe(ctx)
            self.assertEqual(result, {"error": "certificate", "lease": False})
            script = ctx.session.execute.call_args.args[0]
            self.assertIn("pageError:", script)
            self.assertNotIn(" error:", script)

    def test_unix_snapshot_is_bound_to_the_qa_archive_and_cannot_carry_user_data(self):
        name = "bv2-package-0123456789abcdef"
        identity = {"profile": "release", "identifier": public.QA_APP_ID}
        with TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            source = root / "qa-ui-auto-report/_local" / name / "installed" / public.QA_APP_ID
            module = source / "plugins/tao-browser"
            active = module / "versions/0.1.0"
            proof = active / ".taomni-trust"
            proof.mkdir(parents=True)
            (module / "active.json").write_text('{"activeVersion":"0.1.0"}', encoding="utf8")
            manifest = dict(id="taomni-plugin-tao-browser", version="0.1.0", permissions=["network.egress"])
            (active / "module.json").write_text(json.dumps(manifest), encoding="utf8")
            (proof / "signature.minisig").write_bytes(b"test proof")
            archive = proof / "package.taomni-plugin"
            archive.write_bytes(b"test input")
            digest = public.digest_file(archive)
            for platform in ("Linux", "Darwin"):
                owner = SimpleNamespace(case_id=public.CASE, fixtures=("reset_db", "browser_public"),
                                        values={}, cfg={"app": {"mode": "native"}})
                data = root / platform
                with (patch.dict(os.environ, TAOMNI_QA_BROWSER_PUBLIC="1",
                                 TAOMNI_QA_BROWSER_PUBLIC_SNAPSHOT=name,
                                 TAOMNI_QA_BROWSER_PUBLIC_SHA256=digest),
                      patch.object(public, "ROOT", root),
                      patch.object(public.platform, "system", return_value=platform),
                      patch.object(public, "native_binary"),
                      patch.object(public, "verify_identity", return_value=identity),
                      patch.object(public, "isolated_data_root", return_value=data)):
                    (module / "data").mkdir()
                    with self.assertRaisesRegex(StepError, "clean installed"):
                        public.setup(owner)
                    (module / "data").rmdir()
                    with patch.dict(os.environ, TAOMNI_QA_BROWSER_PUBLIC_SHA256="0" * 64):
                        with self.assertRaisesRegex(StepError, "signed proof"):
                            public.setup(owner)
                    self.assertFalse(data.exists())
                    public.setup(owner)
                    self.assertEqual(owner.public_digest, digest)
                    self.assertEqual(len(owner.values), 20)
                    self.assertTrue((data / "plugins/tao-browser/active.json").is_file())
                    with self.assertRaisesRegex(StepError, "clean installed"):
                        public.setup(owner)

    def test_requires_destination_document_pixels_and_lease_together(self):
        good = dict(origin="https://cn.bing.com/", tabs=1, surfaces=1, document=1,
                    loading=False, error="", lease=True, frame=4, colors=11, detail=903,
                    width=1032, height=380, mount="A", transport="chromeDefault", sandbox="enabled")
        self.assertTrue(public.continuity("A", good))
        self.assertFalse(public.continuity("B", good))
        self.assertFalse(public.continuity("A", dict(good, error="renderer-terminated")))
        self.assertTrue(public.accepted("bing", good))
        self.assertTrue(public.accepted("bing", dict(good, origin="https://www.bing.com")))
        for change in [dict(loading=True), dict(origin="https://cn.bing.com.example.org"),
                       dict(origin="http://cn.bing.com"), dict(document=0), dict(error="certificate"),
                       dict(error="network"), dict(frame=0), dict(colors=1), dict(detail=2),
                       dict(lease=False), dict(transport="restrictedFixture"), dict(mount=""),
                       dict(sandbox="unknown"), dict(surfaces=2), dict(width=0), dict(tabs=0)]:
            self.assertFalse(public.accepted("bing", {**good, **change}), change)

    @staticmethod
    def frame(**kwargs):
        row = dict(origin="https://www.amap.com/", tabs=1, surfaces=1, document=1, loading=False,
                   error="", lease=True, frame=3, colors=11, detail=390, width=320, height=180,
                   mount="A", transport="chromeDefault", sandbox="enabled")
        row.update(kwargs)
        return row

    def test_hosted_redirects_are_exact_https_origins_and_site_specific(self):
        for key, host, other in [("jd", "corporate.jd.com", "aliyun"),
                                 ("aliyun", "www.alibabacloud.com", "jd")]:
            row = self.frame(origin="https://" + host + "/")
            self.assertTrue(public.accepted(key, row))
            self.assertFalse(public.accepted(other, row))
            for origin in ("http://" + host, "https://another." + host, "https://" + host + ".other",
                           "https://" + host + ":4443/", "https://user@" + host):
                self.assertFalse(public.accepted(key, dict(row, origin=origin)))
            for changed in (dict(loading=True), dict(document=0), dict(colors=1), dict(lease=False)):
                self.assertFalse(public.accepted(key, dict(row, **changed)))

    def visit(self, *, frame=20, complete=41, platform="Windows", replaced=None, error=None):
        clock = Mock(now=0)
        clock.monotonic.side_effect = lambda: clock.now
        clock.sleep.side_effect = lambda seconds: setattr(clock, "now", clock.now + seconds)

        def observe(_, capture=False):
            row = self.frame(document=int(clock.now >= complete), loading=clock.now < complete,
                             frame=int(clock.now >= frame), mount="A" if clock.now >= frame else "")
            if replaced is not None and clock.now >= replaced:
                row["mount"] = "B"
            if error is not None and clock.now >= error:
                row["error"] = "other"
            if capture and row["frame"]:
                row["preview"] = "cGl4ZWxz"
            return row

        with TemporaryDirectory() as root, patch.object(public, "time", clock), \
                patch.object(public.platform, "system", return_value=platform), \
                patch.dict(os.environ, TAOMNI_QA_BROWSER_COMPAT_STAGE=""), \
                patch.object(public, "observe", side_effect=observe):
            return public.visit(SimpleNamespace(case_dir=root), "amap")

    def test_windows_cold_start_and_page_completion_are_independently_bounded(self):
        success = self.visit()
        self.assertEqual((success["firstFrameSeconds"], success["seconds"]), (20, 42))
        self.assertTrue(success["passed"])
        self.assertEqual(success["milestoneSeconds"], dict(origin=20, detail=20, document=41, complete=41))
        partial = self.visit(complete=56)
        self.assertFalse(partial["passed"])
        self.assertEqual(partial["milestoneSeconds"], dict(origin=20, detail=20, document=None, complete=None))
        # Never renew the network budget on subsequent paints or a mount change.
        for changes, end in ((dict(frame=36), 35), (dict(complete=56), 55),
                             (dict(complete=54.5), 55), (dict(replaced=23), 42),
                             (dict(error=11), 11), (dict(platform="Linux"), 35),
                             (dict(platform="Darwin"), 35)):
            with self.subTest(changes=changes):
                row = self.visit(**changes)
                self.assertFalse(row["passed"])
                self.assertEqual(row["seconds"], end)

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
            html = (Path(root) / "public-matrix.html").read_text(encoding="utf8")
            self.assertEqual(html.count("<article>"), 20)
            self.assertIn("18 / 20", html)
            self.assertIn("default-src 'none'", html)
            self.assertNotIn("<script", html)
            self.assertNotIn('src="http', html)
            owner.public_open = True
            with self.assertRaisesRegex(StepError, "Close"):
                public.run(ctx, "complete")
