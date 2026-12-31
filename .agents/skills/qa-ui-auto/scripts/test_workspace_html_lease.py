"""A real pending read is required before a Linux workspace fixture may release."""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

from qa_ui_auto.fixtures import workspace_html_lease as gate
from qa_ui_auto.fixtures.workspace_language_files import FILES
from qa_ui_auto.steps import StepError


@unittest.skipUnless(sys.platform == "linux", "Linux file leases")
class WorkspaceLease(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name).resolve()
        self.fixture = SimpleNamespace(case_id=gate.CASE, cfg={"app": {"mode": "native"}},
                                       values={}, worker_id=0, report_root=root)
        gate.setup(self.fixture)
        self.addCleanup(gate.teardown, self.fixture)
        self.ctx = SimpleNamespace(fixture_context=self.fixture, case_dir=root,
                                   session=SimpleNamespace(execute=lambda script: self.state))
        self.lease = self.fixture.html_read_lease
        self.report()

    def report(self, *statuses):
        self.state = dict(valid=True, transport="tauri-fetch-callbacks",
                          fileReads=[dict(index=i, status=x, command="workspace_read_file")
                                     for i, x in enumerate(statuses)])

    def test_pending_read_is_blocked_until_a_distinct_second_request_completed(self):
        gate.run(self.ctx, "hold")
        with ThreadPoolExecutor(1) as pool:
            try:
                read = pool.submit(self.lease.path.read_bytes)
                self.report("pending")
                gate.run(self.ctx, "pending")
                self.assertFalse(read.done())
                with self.assertRaises(StepError):
                    gate.run(self.ctx, "release")
                self.report("pending", "fulfilled")
                transitions = iter([self.state, {**self.state, "fileReads": [
                    dict(entry, status="fulfilled") for entry in self.state["fileReads"]]}])
                self.ctx.session.execute = lambda script: next(transitions)
                gate.run(self.ctx, "release")
                self.assertEqual(read.result(timeout=3), FILES[gate.NAME].encode())
                self.ctx.session.execute = lambda script: self.state
                self.report("fulfilled", "fulfilled", "fulfilled")
                with self.assertRaises(StepError):
                    gate.run(self.ctx, "settled")
                self.report("fulfilled", "fulfilled")
                gate.run(self.ctx, "settled")
                self.assertEqual(self.lease.phase, "settled")
            finally:
                gate.teardown(self.fixture)

    def test_teardown_releases_a_real_reader_even_after_failure(self):
        gate.run(self.ctx, "hold")
        with ThreadPoolExecutor(1) as pool:
            try:
                pending = pool.submit(self.lease.path.read_bytes)
                with self.assertRaises(StepError):
                    gate.run(self.ctx, "pending")
                self.assertFalse(pending.done())
            finally:
                gate.teardown(self.fixture)
            self.assertEqual(pending.result(timeout=3), FILES[gate.NAME].encode())

    def test_wrong_mode_order_invalid_observer_and_replaced_path_are_refused(self):
        for phase in ("release", "pending", "settled", "anything"):
            with self.assertRaises(StepError):
                gate.run(self.ctx, phase)
        self.state["valid"] = False
        with self.assertRaises(StepError):
            gate.run(self.ctx, "hold")
        self.report()
        self.lease.path.rename(self.lease.path.with_name("prior.html"))
        self.lease.path.write_text(FILES[gate.NAME])
        with self.assertRaises(StepError):
            gate.run(self.ctx, "hold")
        self.fixture.cfg = {"app": {"mode": "browser"}}
        with self.assertRaises(ValueError):
            gate.setup(self.fixture)

    def test_no_second_link_or_redirected_fixture_can_be_held(self):
        path = self.lease.path
        other = path.with_name("other.html")
        other.hardlink_to(path)
        with self.assertRaises(ValueError):
            gate.Lease(self.fixture, self.lease.expected)
        path.unlink()
        path.symlink_to(other)
        with self.assertRaises(ValueError):
            gate.Lease(self.fixture, self.lease.expected)
