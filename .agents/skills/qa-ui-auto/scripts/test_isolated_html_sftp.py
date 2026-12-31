"""Read the loopback fixture through a pinned, disposable client."""
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

import paramiko

from qa_ui_auto import file_open_observation as files
from qa_ui_auto.fixtures import isolated_html_sftp as remote
from qa_ui_auto.steps import StepError


class SftpReportTests(unittest.TestCase):
    def setUp(self):
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        folder = Path(root.name) / remote.CASE
        folder.mkdir()
        fx = SimpleNamespace(cfg={"app": {"mode": "native"}}, values={}, case_id=remote.CASE, case_dir=folder)
        self.ctx = SimpleNamespace(case_dir=folder, fixture_context=fx, session=Mock())
        remote.setup(fx)
        self.addCleanup(remote.teardown, fx)
        self.endpoint = fx._html_sftp

    def client(self):
        endpoint = self.endpoint
        client = paramiko.SSHClient()
        client.get_host_keys().add(f"[127.0.0.1]:{endpoint.port}", endpoint.key.get_name(), endpoint.key)
        client.connect("127.0.0.1", port=endpoint.port, username=remote.USER, password=endpoint.password,
                       allow_agent=False, look_for_keys=False, timeout=5, banner_timeout=5, auth_timeout=5)
        return client

    def test_reads_match_the_served_bytes_and_teardown_omits_ephemeral_credentials(self):
        with self.client() as client, client.invoke_shell() as terminal, client.open_sftp() as sftp:
            terminal.settimeout(5)
            self.assertIn(b"Local read-only SFTP fixture", terminal.recv(100))
            self.assertEqual(sftp.normalize("."), remote.DIRECTORY)
            self.assertEqual(sftp.listdir("."), [remote.NAME])
            self.assertEqual(sftp.stat(remote.REMOTE).st_size, len(remote.REPORT))
            with sftp.open(remote.REMOTE, "rb") as stream:
                self.assertEqual(stream.read(), remote.REPORT)
            remote.assert_reads(self.ctx, 1)
            with self.assertRaises(StepError):
                remote.assert_reads(self.ctx, 2)
        fx = self.ctx.fixture_context
        remote.teardown(fx)
        self.assertNotIn("html_sftp_password", fx.values)
        self.assertFalse(self.endpoint.worker.is_alive())
        self.assertTrue(all(not task.is_alive() for task in self.endpoint.workers))
        receipt = (self.ctx.case_dir / "sftp-report-receipt.json").read_text(encoding="utf-8")
        self.assertNotIn(self.endpoint.password, receipt)
        self.assertEqual(json.loads(receipt), {
            "complete": [True], "opens": 1, "sha256": remote.DIGEST, "size": len(remote.REPORT), "stopped": True,
        })

    def test_an_incomplete_read_or_an_extra_download_cannot_count_as_reuse(self):
        with self.client() as client, client.open_sftp() as sftp:
            with sftp.open(remote.REMOTE, "rb") as file:
                self.assertEqual(file.read(2), remote.REPORT[:2])
            with self.assertRaisesRegex(StepError, "complete SFTP reads"):
                remote.assert_reads(self.ctx, 1)
            with sftp.open(remote.REMOTE, "rb") as file:
                self.assertEqual(file.read(), remote.REPORT)
            with self.assertRaisesRegex(StepError, "complete SFTP reads"):
                remote.assert_reads(self.ctx, 2)
        self.assertEqual(self.endpoint.snapshot()["complete"], [False, True])

    def test_independent_sessions_share_one_read_counter(self):
        def read_once(_):
            with self.client() as client, client.open_sftp() as sftp:
                with sftp.open(remote.REMOTE, "rb") as stream:
                    return stream.read()
        with ThreadPoolExecutor(max_workers=2) as pool:
            self.assertEqual(list(pool.map(read_once, range(2))), [remote.REPORT, remote.REPORT])
        remote.assert_reads(self.ctx, 2)
        with self.assertRaisesRegex(StepError, "complete SFTP reads"):
            remote.assert_reads(self.ctx, 1)

    def test_wrong_case_or_inactive_fixture_cannot_supply_a_verdict(self):
        for count in [True, 0, 3, "2"]:
            with self.subTest(count=count), self.assertRaises(StepError):
                remote.assert_reads(self.ctx, count)
        fx = self.ctx.fixture_context
        remote.teardown(fx)
        with self.assertRaisesRegex(StepError, "active loopback"):
            remote.assert_reads(self.ctx, 1)
        fx.case_id = "OTHER"
        with self.assertRaises(ValueError):
            remote.setup(fx)

    def test_source_and_preview_must_observe_one_matching_registered_member(self):
        (self.ctx.case_dir / "file-open-fixture.json").write_text(json.dumps({
            "schema": "qa.file-open-fixture.v1", "root": str(self.ctx.case_dir), "mode": "native",
        }), encoding="utf-8")
        with TemporaryDirectory(prefix="taomni-viewer-") as folder:
            path = Path(folder) / remote.NAME
            path.write_bytes(remote.REPORT)
            self.ctx.session.execute.return_value = [str(path)]
            source = {"selector": '[data-testid="file-viewer"]', "remember": "source", "sha256": remote.DIGEST}
            preview = {"selector": '[data-testid="html-preview"][data-local-source="remote-temp"]',
                       "same_path_as": "source", "sha256": remote.DIGEST}
            files.native(self.ctx, source)
            self.assertIn("getAttribute('data-path')", self.ctx.session.execute.call_args.args[0])
            files.native(self.ctx, preview)
            self.assertIn("data-local-path", self.ctx.session.execute.call_args.args[0])
            sibling = path.with_name("unselected.htm")
            sibling.write_bytes(remote.REPORT)
            with self.assertRaisesRegex(StepError, "unexpected SFTP siblings"):
                files.native(self.ctx, preview)
            self.ctx.session.execute.return_value = [str(sibling)]
            with self.assertRaisesRegex(StepError, "controlled SFTP report"):
                files.native(self.ctx, source)
            sibling.unlink()
            path.unlink()
            with self.assertRaisesRegex(StepError, "bytes/existence differ"):
                files.native(self.ctx, {"remember": "source", "absent": True, "timeout_sec": 0})
        files.native(self.ctx, {"remember": "source", "absent": True})
