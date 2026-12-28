"""Contracts for producer admission, broad sweeps and retained evidence."""
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import Mock, patch

from ci_live_shards import blocked_entries, publish_progress
from qa_ui_auto.ci_lanes import lanes, producers, MODULES
from qa_ui_auto.ci_sharding import schedule, validate_partition
from test_ci_sharding import cases, entry


class LaneTest(TestCase):
    def test_real_capabilities_and_module_names(self):
        expected = {
            "module": "hello-plugin", "mfa": "mfa", "mail": "mail", "calculator": "calculator",
            "rdp": "rdp-client", "vnc": "vnc-client", "screenshot": "screenshot",
            "local-rdp": "rdp-server", "local-vnc": "vnc-server", "local-servers": "servers",
            "local-voice": "ai-voice-local", "sockscap": "sockscap",
            **{f"taoffice-{name}": f"taoffice-{name}" for name in
               ("excel", "pdf", "video", "word", "visio", "image", "ppt", "project")},
        }
        self.assertEqual({cap[7:]: module for cap, (_, module, _) in MODULES.items()}, expected)
        for os in ("windows", "macos", "linux"):
            builds = [{"platform_key": os, "capabilities": list(MODULES)}] * 2
            rows = producers(builds, os, "key", False)
            self.assertEqual(len(rows), 20)
            self.assertEqual(len({r["key"] for r in rows.values()}), 20)
            self.assertTrue(all(row["caller"].endswith("-" + os) for row in rows.values()))
            self.assertEqual({row["module"] for row in rows.values() if row["apple"]},
                             {"rdp-server", "taoffice-excel", "taoffice-video", "calculator"}
                             if os == "macos" else set())
        self.assertNotIn("signed-mail", producers(builds, "linux", "key", True))
        self.assertFalse(producers(builds, "windows", "key", True))

    def plan(self):
        ids = list("ABCDEFGHIJKL")
        fixtures = {name: ["module_signed_mail_archive"] for name in "IJKL"}
        fixtures["I"].append("module_signed_screenshot_archive")
        shards, groups, builds = schedule([entry(ids)], cases(ids, fixtures), {"I": ["H"]},
            scope="all", costs={"windows-native": dict.fromkeys(ids, 300)})
        validate_partition(groups, shards)
        self.assertEqual(len(builds), 1)
        self.assertTrue(all(row["workers"] == 1 for row in shards))
        self.assertTrue(any("I" in e["selected_ids"] and "H" in e["selected_ids"] for e in shards))
        return {"entries": shards, "builds": builds, "scope": "all"}

    def test_late_matrix_has_only_universal_prerequisites(self):
        plan = self.plan()
        result = lanes(plan, "windows", "k")
        self.assertEqual(len(result["early"]), 2)
        self.assertEqual(len(result["extra"]), 2)
        self.assertCountEqual([e["id"] for e in plan["entries"]],
                              [e["id"] for e in result["extra"] + result["early"]])
        self.assertTrue(all("signed-mail" not in e["capabilities"] for e in result["early"]))
        self.assertEqual([r["module"] for r in result["shared"]], ["mail"])
        self.assertEqual([r["module"] for r in result["independent"]], ["screenshot"])
        plan["scope"] = "selected"
        result = lanes(plan, "windows", "k")
        self.assertFalse(result["extra"])
        self.assertEqual(len(result["early"]), 4)

    def test_expiring_credentials_precede_slow_cases_without_moving_prerequisites_behind_users(self):
        ids = ["slow", "pre", "another", "ssh", "after"]
        by_id = cases(ids, {"ssh": ["ssh_features_required"]})
        deps = {"ssh": ["pre"], "after": ["ssh"]}
        shards, groups, _ = schedule([entry(ids)], by_id, deps, scope="all", shards="1", costs={})
        self.assertEqual(shards[0]["selected_ids"], ["pre", "ssh", "after", "slow", "another"])
        validate_partition(groups, shards)

    def test_no_intersection_never_introduces_unrelated_waits(self):
        plan = self.plan()
        for row in plan["entries"]:
            if "signed-screenshot" in row["capabilities"]:
                row["capabilities"].remove("signed-mail")
        result = lanes(plan, "windows", "k")
        self.assertEqual(len(result["early"]), 4)
        self.assertFalse(result["shared"])
        self.assertFalse(result["extra"])

    def test_live_view_retains_raw_evidence_and_knows_extra_matrix(self):
        e = self.plan()["entries"][-1]
        name = "execute-windows-native-extra / " + e["id"]
        self.assertEqual(blocked_entries({e["id"]: e}, [{"name": name, "status": "completed"}]), {e["id"]})
        with TemporaryDirectory() as tmp:
            destination = Path(tmp) / "live"
            publish_progress(Path("windows-native"), {"cases": [
                {"id": "TC-001", "status": "passed"}, {"id": "TC-002", "status": "failed"},
                {"id": "TC-003", "status": "skipped"}]}, destination)
            text = destination.read_text(encoding="utf-8")
            self.assertIn("Passed 1 · failed 1 · skipped 1", text)
            self.assertIn("TC-002", text)
            self.assertNotIn("TC-001", text)


class DialogTest(TestCase):
    def test_platform_choice_uses_visible_state_and_fails_on_invalid_evidence(self):
        from qa_ui_auto.rdp_steps import _do_platform_choice, StepError
        ctx = Mock()
        args = dict(dialog="#dialog", click="#yes", platforms=["macOS"], absent_sec=0.01)
        with patch("platform.system", return_value="Linux"):
            ctx.session.execute.return_value = {"found": True, "visible": False}
            self.assertIn("stayed absent", _do_platform_choice(ctx, args))
            ctx.session.execute.return_value = {"found": True, "visible": True}
            with self.assertRaisesRegex(StepError, "appeared"):
                _do_platform_choice(ctx, args)
            ctx.session.execute.return_value = None
            with self.assertRaises(ValueError):
                _do_platform_choice(ctx, args)
            ctx.session.click.assert_not_called()
        with patch("platform.system", return_value="Darwin"):
            ctx.session.execute.return_value = {"found": True, "visible": True}
            _do_platform_choice(ctx, args)
            ctx.session.click.assert_called_once_with("#yes")


class CapacityTest(TestCase):
    def test_only_unassigned_arm64_and_no_recursive_retry(self):
        from qa_ui_auto.ci_macos_recovery import capacity_jobs, retry_inputs
        import json
        job = {"labels": ["macos-26"], "runner_name": "", "conclusion": "cancelled", "id": 17}
        annotations = Mock(return_value=[{"message": "The job was not acquired by Runner"}])
        failures = list(capacity_jobs([job, dict(job, runner_name="host")], "macos-26", annotations))
        self.assertEqual(failures, [17])
        annotations.assert_called_once_with(17)
        entry = dict(id="macos-native", platform_key="macos", runner="macos-26", arch="ARM64",
                     selected_ids=["TC-001"], mode="native")
        identity = dict(head="a"*40, run_id="11", attempt="1")
        plan = dict(**identity, macos_runner="macos-26", native_release=True, modular_rdp_p95=False,
                    entries=[entry, dict(entry, id="already")])
        raw = json.dumps(dict(**identity, report_ok=False, entries=[
            dict(id="macos-native", counts={}), dict(id="already", counts={"failed": 1})])).encode()
        rows = dict(retry_inputs(plan, raw, failures))
        self.assertEqual(list(rows), ["macos-native"])
        self.assertEqual(rows["macos-native"]["macos_runner"], "macos-15")
        for change in (dict(paired_selection={"source": 11}), dict(macos_runner="macos-15-intel")):
            self.assertFalse(list(retry_inputs({**plan, **change}, raw, failures)))
