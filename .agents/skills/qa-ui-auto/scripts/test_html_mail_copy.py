"""MIME and disk contracts for the Notepad attachment case."""
from email import policy
from email.parser import BytesParser
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto import file_open_observation as files, mail_fake_server
from qa_ui_auto.fixtures import file_open_files as fixture
from qa_ui_auto.steps import StepError


class MailReportTests(unittest.TestCase):
    def setUp(self):
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        directory = Path(root.name) / fixture.MAIL_REPORT_CASE
        directory.mkdir()
        (directory / "file-open-fixture.json").write_text(json.dumps({
            "schema": "qa.file-open-fixture.v1", "root": str(directory), "mode": "native",
        }), encoding="utf8")
        self.ctx = SimpleNamespace(case_dir=directory, session=Mock())

    def message(self, case_id):
        ctx = SimpleNamespace(cfg={"app": {"mode": "native"}}, values={}, case_id=case_id)
        with patch.object(fixture.mail_server, "setup"), patch.object(mail_fake_server, "ACTIVE") as server:
            fixture.setup_mail(ctx)
            server.state.append_raw.assert_called_once()
            folder, raw, flags = server.state.append_raw.call_args.args
        self.assertEqual(folder, "INBOX")
        self.assertEqual(flags, [])
        msg = BytesParser(policy=policy.default).parsebytes(raw)
        self.assertFalse(msg.defects)
        return ctx.values, list(msg.iter_attachments())

    def test_report_is_the_second_attachment_for_only_the_new_native_case(self):
        old, text = self.message("TC-FILE-OPEN-049")
        new, parts = self.message(fixture.MAIL_REPORT_CASE)
        self.assertNotIn("file_open_mail_report_sha", old)
        self.assertEqual([part.get_filename() for part in text], ["policy.txt"])
        self.assertEqual([part.get_filename() for part in parts], ["policy.txt", "report.htm"])
        self.assertEqual(text[0].as_bytes(), parts[0].as_bytes())
        self.assertEqual(text[0].get_payload(decode=True), fixture.MAIL_TEXT.encode())
        self.assertEqual(parts[1].get_content_type(), "text/html")
        report = parts[1].get_payload(decode=True)
        self.assertEqual(report, fixture.MAIL_REPORT)
        self.assertEqual(hashlib.sha256(report).hexdigest(), new["file_open_mail_report_sha"])

    def test_exact_path_reuse_and_both_directory_removals_are_required(self):
        with TemporaryDirectory(prefix="taomni-viewer-") as root, TemporaryDirectory(prefix="taomni-viewer-") as other:
            paths = [Path(directory) / "report.htm" for directory in [root, other]]
            for path in paths:
                path.write_bytes(fixture.MAIL_REPORT)
            control = {"selector": '[data-testid="file-viewer"]', "equals": fixture.MAIL_REPORT.decode()}
            self.ctx.session.execute.return_value = [str(paths[0])]
            files.native(self.ctx, {**control, "remember": "first"})
            files.native(self.ctx, {**control, "same_path_as": "first"})
            sibling = paths[0].with_name("policy.txt")
            sibling.write_bytes(fixture.MAIL_TEXT.encode())
            with self.assertRaisesRegex(StepError, "unexpected Mail siblings"):
                files.native(self.ctx, control)
            self.ctx.session.execute.return_value = [str(sibling)]
            with self.assertRaisesRegex(StepError, "controlled Mail report"):
                files.native(self.ctx, control)
            self.ctx.session.execute.return_value = [str(paths[1])]
            with self.assertRaisesRegex(StepError, "does not match the retained path"):
                files.native(self.ctx, {**control, "same_path_as": "first"})
            files.native(self.ctx, {**control, "remember": "second"})
            for label, path in zip(("first", "second"), paths):
                path.unlink()
                with self.assertRaisesRegex(StepError, "bytes/existence differ"):
                    files.native(self.ctx, {"remember": label, "absent": True, "timeout_sec": 0})
        for label in ("first", "second"):
            files.native(self.ctx, {"remember": label, "absent": True})
