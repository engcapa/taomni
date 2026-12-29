"""No desktop or socket access. Validate the scope and failure behavior of 06A receipts."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase, main
from unittest.mock import patch

from native_build import QA_APP_ID
from qa_ui_auto import browser_agent_observation as agent
from qa_ui_auto import browser_core_windows as core
from qa_ui_auto import browser_residue_observation as residue
from qa_ui_auto.fixtures import browser_residue as fixture
from qa_ui_auto.steps import StepError


class AgentBoundaryTests(TestCase):
    def setUp(self):
        work = TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.report = Path(work.name).resolve()
        self.case = self.report / fixture.AGENT_CASE
        self.case.mkdir()
        self.owner = SimpleNamespace(
            report_root=self.report, case_dir=self.case, case_id=fixture.AGENT_CASE,
            fixtures=["reset_db", "browser_site", "browser_residue"],
        )
        self.identity = self.report / "native-isolation.json"
        self.identity.write_text(json.dumps({"identifier": QA_APP_ID, "binary_sha256": "a" * 64}))
        self.ctx = SimpleNamespace(case_dir=self.case, fixture_context=self.owner, session=object())
        self.endpoints = {("127.0.0.1", 45842)}
        self.images = {"pid": 12, "created": 13, "binarySha256": "a" * 64}
        self.windows = {"main": True, "extra": False, "count": 1}

    def observe(self, phase, system="Windows"):
        def census(session, digest, *, listeners):
            self.assertIs(session, self.ctx.session)
            self.assertEqual(digest, "a" * 64)
            listeners.update(self.endpoints)
            return dict(self.images)

        record = {}
        entry = "observe_linux_core" if system == "Linux" else "observe_core"
        with patch.object(agent.platform, "system", return_value=system), \
                patch.object(agent, entry, side_effect=census), \
                patch.object(agent, "candidate_windows", return_value=dict(self.windows)):
            agent.observe_agent_boundary(self.ctx, phase, record)
        return record

    def test_fixture_can_only_seed_the_registered_case_and_expected_profile(self):
        with patch.object(fixture, "isolated_data_root", return_value=self.report):
            with self.assertRaises(RuntimeError):
                fixture.setup(SimpleNamespace(case_id=fixture.AGENT_CASE, fixtures=["reset_db"]))
            fixture.setup(self.owner)
        self.assertEqual(len(self.owner.browser_residue), 3)
        for phase in ("startup", "restart", {"name": "after-agent"}):
            with self.assertRaises(StepError):
                residue.run(self.ctx, phase)
        self.owner.case_id = fixture.CASE
        with self.assertRaises(StepError):
            residue.run(self.ctx, "before-agent")

    def test_owned_snapshot_compares_one_time_and_never_persists_listener_addresses(self):
        before = self.observe("before-agent")
        after = self.observe("after-agent")
        for item in (before, after):
            self.assertEqual(item["coreListenerCount"], 1)
            self.assertNotIn("127.0.0.1", json.dumps(item))
            self.assertNotIn("45842", json.dumps(item))
        for key in ["sameApplication", "sameCoreListeners", "sameWindows"]:
            self.assertIs(after[key], True)
        for phase in ("before-agent", "after-agent"):
            with self.assertRaises(StepError):
                self.observe(phase)

    def test_linux_requires_the_same_process_windows_and_listeners(self):
        with self.assertRaisesRegex(StepError, "platform-specific"):
            self.observe("before-agent", "unknown")
        first = self.observe("before-agent", "Linux")
        self.assertEqual(first["platform"], "Linux")
        with self.assertRaisesRegex(StepError, "changed"):
            self.observe("after-agent", "Windows")
        self.endpoints.add(("::1", 41813))
        with self.assertRaisesRegex(StepError, "changed"):
            self.observe("after-agent", "Linux")
        self.endpoints.remove(("::1", 41813))
        original = self.windows.copy()
        self.windows.update(extra=True, count=2)
        with self.assertRaisesRegex(StepError, "changed"):
            self.observe("after-agent", "Linux")
        self.windows = original
        last = self.observe("after-agent", "Linux")
        self.assertTrue(last["sameCoreListeners"])
        self.assertNotIn("45842", json.dumps(last))

    def test_no_after_receipt_without_matching_before(self):
        with self.assertRaises(StepError):
            self.observe("after-agent")
        self.observe("before-agent")
        with self.assertRaises(StepError):
            self.observe("before-agent")
        initial = dict(self.images)
        for key in ["pid", "created", "binarySha256"]:
            self.images = {**initial, key: "changed"}
            with self.assertRaises(StepError):
                self.observe("after-agent")
        self.images = initial
        self.windows["count"] = 2
        with self.assertRaises(StepError):
            self.observe("after-agent")
        self.windows["count"] = 1
        self.endpoints = {("127.0.0.1", 41770)}
        with self.assertRaises(StepError):
            self.observe("after-agent")

    def test_scope_requires_isolated_binary_case_and_directory(self):
        self.ctx.case_dir = self.report
        with self.assertRaises(StepError):
            self.observe("before-agent")
        self.ctx.case_dir = self.case
        self.owner.case_id = "TC-BV2-001"
        with self.assertRaises(StepError):
            self.observe("before-agent")
        self.owner.case_id = fixture.AGENT_CASE
        for identity in [{}, {"identifier": QA_APP_ID, "binary_sha256": "q" * 64},
                         {"identifier": "wrong.app", "binary_sha256": "a" * 64}]:
            self.identity.write_text(json.dumps(identity))
            with self.assertRaises(StepError):
                self.observe("before-agent")

    def test_reads_only_tcp_listeners_for_the_verified_application(self):
        import psutil
        local = SimpleNamespace(ip="127.0.0.1", port=41770)
        with patch.object(psutil, "Process") as process:
            process.return_value.net_connections.return_value = [
                SimpleNamespace(status=psutil.CONN_LISTEN, laddr=local),
                SimpleNamespace(status=psutil.CONN_ESTABLISHED, laddr=None),
            ]
            self.assertEqual(core._listeners(1234), {("127.0.0.1", 41770)})
            process.assert_called_once_with(1234)
            process.return_value.net_connections.assert_called_once_with(kind="tcp")


if __name__ == "__main__":
    main()
