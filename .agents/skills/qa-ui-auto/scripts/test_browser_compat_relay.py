"""Offline contracts for the installed POSIX desktop relay. No native or network access."""
from __future__ import annotations

from collections import Counter
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import yaml

from native_build import ROOT
from qa_ui_auto.fixtures.browser_compat import relay_desktop as relay
from qa_ui_auto.fixtures.browser_compat.lab import Lab
from qa_ui_auto.steps import StepError


def scenario(home, platform=relay.LINUX):
    lab = Lab.__new__(Lab)
    lab.rows, lab.notifications, lab.errors = [], [], []
    for task in relay.PAGES:
        lab.rows.append(dict(task=task, method="GET", route="direct", milestone=158, tls=task != "opening"))
        lab.notifications.extend([(task, "ready"), (task, "bridge-absent")])
    package = SimpleNamespace(home=home, active="current", release=False,
                              record={"platform": platform, "relayDesktop": True})
    return SimpleNamespace(number=19, package=package, lab=lab, owner_pair=("desktop", "host"))


def receipt(platform=relay.LINUX):
    proof = {"intent": [[0, 2], [1, 1], [1, 1], [1, 1], [3, 3], [0, 0], [0, 0]]}
    if platform == relay.LINUX:
        proof.update(namespaceSdk=False, trafficOrder=relay.TRAFFIC.copy(),
                     inbound=[0, 2, 0, 101, 0, 0, 0, 0, 0], outbound=[1, 4, 0, 97, 0, 0, 0, 0, 0])
    return {"nativeExit": [dict(platform=platform, binding="signed", diagnostic=False, phase="shutdown",
                                admitted=True, retired=True, exitCode=0, failure=None, evidence=proof)]}


def census():
    return SimpleNamespace(roots={"lease": (Path("/test/data"), Path("/test/runtime"))},
                           roles={"tree": Counter(browser=1, gpu=1, network=1, renderer=2, zygote=2)},
                           executions=("signed",), desktop="desktop", host="host")


class RelayTests(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.case = scenario(Path(folder.name))
        self.enterContext(patch.dict("os.environ", {"TAOMNI_QA_BROWSER_PUBLIC": "",
                                                   "TAOMNI_QA_BROWSER_DIAGNOSTIC": ""}))
        self.platform = self.enterContext(patch.object(relay, "target", return_value=relay.LINUX))

    def test_native_only_plan_reuses_the_exact_installed_desktop_fixtures(self):
        path, = (ROOT / "qa-ui-auto-tests/cases").glob("TC-BV2-COMPAT-019-*.testcase.yaml")
        doc = yaml.safe_load(path.read_bytes())
        self.assertEqual(doc["modes"], ["native"])
        self.assertEqual(set(doc["native_platforms"]), {"Linux", "macOS"})
        self.assertEqual(doc["fixtures"], ["reset_db", "browser_compat_installed", "browser_compat_desktop"])
        phases = tuple(("!" if key == "browser_compat_action" else "") + value for step in doc["steps"]
                       for key, value in step.items() if key in ("browser_compat_action", "assert_browser_compat"))
        self.assertEqual(phases, relay.plan(19))
        self.assertEqual(phases[-4:], ("before-close", "closed", "receipts", "stopped"))
        self.assertEqual(doc["steps"][-1], {"assert_no_runtime_errors": None})
        for prefix in ("data-policy", "data-transport"):
            self.assertIn(f'{prefix}="restrictedFixture"', path.read_text())
        self.assertNotIn("chromeDefault", path.read_text())
        with self.assertRaises(StepError):
            relay.plan(14)

    def test_role_rejects_controlled_diagnostic_and_counterfeit_inputs(self):
        relay.role(self.case)
        for key, value in [("namespaceSdk", None), ("mediaSource", True), ("failureProbes", True),
                           ("relayDesktop", 1), ("relayDesktop", False), ("platform", "windows-x86_64")]:
            with self.subTest(key=key), patch.dict(self.case.package.record, {key: value}), self.assertRaises(StepError):
                relay.role(self.case)
        for key in ("PUBLIC", "DIAGNOSTIC"):
            with patch.dict("os.environ", {"TAOMNI_QA_BROWSER_" + key: "1"}), self.assertRaises(StepError):
                relay.role(self.case)
        marker = self.case.package.home / "data/.qa-restrict-fixture"
        marker.parent.mkdir()
        marker.touch()
        with self.assertRaises(StepError):
            relay.role(self.case)

    def test_requests_are_ordered_exactly_once_and_bind_tls_chromium_and_bridge(self):
        lab = self.case.lab
        visits = relay.arrivals(lab, relay.PAGES)
        self.assertEqual([row["tls"] for row in visits], [False, True, True])
        self.assertTrue(all("route" not in row for row in visits))
        for key, value in [("tls", False), ("milestone", None), ("route", "socks"),
                           ("method", "POST"), ("task", "automatic")]:
            with self.subTest(key=key), patch.dict(lab.rows[1], {key: value}), self.assertRaises(StepError):
                relay.arrivals(lab, relay.PAGES)
        lab.rows.append(lab.rows[1].copy())
        with self.assertRaises(StepError):
            relay.arrivals(lab, relay.PAGES)
        lab.rows.pop()
        lab.notifications.remove(("child", "bridge-absent"))
        with self.assertRaises(StepError):
            relay.arrivals(lab, relay.PAGES)

    def test_global_settings_and_full_workbench_have_distinct_stable_view_sessions(self):
        ctx = Mock()
        settings = dict(session="settings", closed=0, retired=0, trouble=False)
        workspace = dict(settings, session="workspace")
        self.case.package.installed = Mock()
        self.case.lab.rows.clear()
        with patch.object(relay.recovery, "ready", return_value=settings), \
                patch.object(relay, "discover", return_value=self.case.owner_pair):
            result = relay.installed(self.case, ctx)
        self.assertEqual(result["view"], "global-settings")
        self.assertIs(self.case.settings_panel, settings)
        self.assertFalse(hasattr(self.case, "panel"))
        ctx.session.execute.return_value = "workspace"
        with patch.object(relay.recovery, "ready", return_value=workspace):
            self.assertEqual(relay.workbench_session(self.case, ctx), relay.redact("workspace"))
        self.assertIs(self.case.panel, workspace)
        later = dict(workspace, closed=1)
        with patch.object(relay.recovery, "ready", return_value=later):
            relay.workbench_session(self.case, ctx)
        self.assertEqual(self.case.panel["closed"], 0)
        self.assertEqual(self.case.panel["retired"], 0)
        for visible, session in [(None, "workspace"), ("settings", "settings"),
                                 ("workspace", "settings"), ("new-owner", "new-owner")]:
            ctx.session.execute.return_value = visible
            with self.subTest(visible=visible, session=session), \
                    patch.object(relay.recovery, "ready", return_value=dict(later, session=session)), \
                    self.assertRaises(StepError):
                relay.workbench_session(self.case, ctx)
        self.assertIs(self.case.panel, workspace)

    def test_workbench_baseline_rejects_a_prior_retirement_or_failed_navigation(self):
        ctx = Mock()
        self.case.settings_panel = dict(session="settings", closed=0, retired=0)
        ctx.session.execute.return_value = "workspace"
        for field in ("closed", "retired", "trouble"):
            panel = dict(session="workspace", closed=0, retired=0, trouble=False)
            panel[field] = 1
            with self.subTest(field=field), patch.object(relay.recovery, "ready", return_value=panel), \
                    self.assertRaises(StepError):
                relay.workbench_session(self.case, ctx)
        self.assertFalse(hasattr(self.case, "panel"))

    def test_verified_stock_process_tree_cannot_migrate_or_lose_a_service(self):
        first = census()
        with patch.object(relay, "sample", return_value=first) as check:
            self.assertIs(relay.census(self.case), first)
            check.assert_called_once_with(self.case.package, chrome=False)
        for key in ("browser", "renderer", "gpu", "network", "zygote"):
            changed = census()
            del changed.roles["tree"][key]
            with self.subTest(role=key), patch.object(relay, "sample", return_value=changed), self.assertRaises(StepError):
                relay.census(self.case)
        for key, value in [("desktop", "another"), ("host", "another"), ("executions", ("foreign",))]:
            changed = census()
            setattr(changed, key, value)
            with self.subTest(key=key), patch.object(relay, "sample", return_value=changed), self.assertRaises(StepError):
                relay.census(self.case)

    def test_linux_rejects_each_direct_protocol_both_ways_and_requires_a_live_relay(self):
        outcome = relay.retirement(receipt(), "signed")
        self.assertEqual(outcome["proxyPackets"], {"inbound": 101, "outbound": 97})
        self.assertEqual(outcome["directPackets"], 0)
        for direction in ("inbound", "outbound"):
            for key in ("proxy", "dns", "webTcp", "quic", "ice", "turn", "rtc"):
                result = receipt()
                result["nativeExit"][0]["evidence"][direction][relay.TRAFFIC.index(key)] = int(key != "proxy")
                with self.subTest(direction=direction, protocol=key), self.assertRaises(StepError):
                    relay.retirement(result, "signed")
        for key, value in [("namespaceSdk", True), ("trafficOrder", relay.TRAFFIC[::-1])]:
            result = receipt()
            result["nativeExit"][0]["evidence"][key] = value
            with self.subTest(key=key), self.assertRaises(StepError):
                relay.retirement(result, "signed")

    def test_shutdown_requires_one_bound_retirement_and_full_native_role_reconciliation(self):
        for key, value in [("diagnostic", True), ("binding", "another"), ("admitted", False), ("retired", False),
                           ("exitCode", 2), ("phase", "live"), ("failure", "interrupted")]:
            result = receipt()
            result["nativeExit"][0][key] = value
            with self.subTest(key=key), self.assertRaises(StepError):
                relay.retirement(result, "signed")
        result = receipt()
        result["nativeExit"].append(result["nativeExit"][0])
        with self.assertRaises(StepError):
            relay.retirement(result, "signed")
        for position in (1, 2, 4):
            for pair in ([0, 0], [1, 0]):
                result = receipt()
                result["nativeExit"][0]["evidence"]["intent"][position] = pair
                with self.subTest(position=position, pair=pair), self.assertRaises(StepError):
                    relay.retirement(result, "signed")

    def test_macos_never_borrows_linux_packet_or_namespace_evidence(self):
        for platform in relay.MACOS:
            self.platform.return_value = platform
            result = receipt(platform)
            outcome = relay.retirement(result, "signed")
            self.assertTrue(outcome["processesReconciled"])
            self.assertNotIn("directPackets", outcome)
            result["nativeExit"][0]["evidence"] = receipt()["nativeExit"][0]["evidence"]
            with self.assertRaises(StepError):
                relay.retirement(result, "signed")

    def test_receipts_always_check_two_real_pages_and_one_native_engine(self):
        self.case.active = census()
        ctx = Mock()
        with patch.object(relay.recovery, "receipts", return_value=receipt()) as query:
            result = relay.run(self.case, ctx, "receipts")
            query.assert_called_once_with(self.case, ctx, pages=2, engines=1)
            self.assertEqual(result["relay"]["directPackets"], 0)


if __name__ == "__main__":
    unittest.main()
