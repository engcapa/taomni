"""Static plan and ordinary test-file checks. These cannot attest consent."""
from __future__ import annotations

from pathlib import Path
import tempfile
import unittest

from qa_ui_auto.native_steps import VERBS
from qa_ui_auto.steps import StepError

from return_attachment import DIGEST, MAIL_REPORT, OPEN, MailCopy, file_identity, steps


class ReturnChecks(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="taomni-viewer-")
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name).resolve()
        self.path = self.directory / "report.htm"
        self.path.write_bytes(MAIL_REPORT)

    def version(self, generation: int, phase: str = "ready", **changes):
        return {
            "id": "registered", "generation": generation, "path": str(self.path),
            "phase": phase, **changes,
        }

    def test_plans_only_open_the_returned_card_and_the_optional_child(self):
        for open_child in (False, True):
            plan = steps(open_child=open_child)
            self.assertTrue(all(len(step) == 1 for step in plan))
            verbs = {next(iter(item)) for item in plan}
            self.assertEqual(verbs - set(VERBS), {"observe_copy"})
            self.assertEqual(verbs - {"observe_copy"}, {
                "wait_for", "record_browser_tabs", "assert_browser_tabs", "assert_count",
                "assert_text", "assert_attribute", "assert_no_runtime_errors", "click",
                "switch_window", "assert_enabled", "assert_disabled", "fill",
            })
            clicks = [item["click"] for item in plan if "click" in item]
            self.assertEqual(clicks.count(OPEN), 2 if open_child else 1)
            self.assertFalse(any("mail-attachment-open" in selector or "confirm" in selector for selector in clicks))
            expected = ["ready", "pending", *(["ready"] if open_child else []),
                        "pending", "ready", "ready", "closed"]
            self.assertEqual([item["observe_copy"] for item in plan if "observe_copy" in item], expected)
            self.assertTrue(all(step["assert_browser_tabs"].get("same_ids_as") for step in plan
                                if "assert_browser_tabs" in step))
            self.assertEqual(plan[-1], {"assert_no_runtime_errors": None})

    def test_identity_and_contents_survive_both_transfers_and_expire_with_the_directory(self):
        self.assertEqual(DIGEST, "ba87798211323ad36cf1e94c6993a2980857edda54efe9554c7db47a84af296c")
        copy = MailCopy()
        with self.assertRaises(StepError):
            copy.expired()
        for generation, phase in enumerate(("ready", "pending", "ready", "pending", "ready"), 1):
            copy.record(self.version(generation, phase), phase)
            self.assertFalse(copy.expired())
        self.path.unlink()
        self.assertFalse(copy.expired())
        self.directory.rmdir()
        self.assertTrue(copy.expired())

    def test_wrong_phase_reused_generation_replaced_document_and_same_bytes_are_detected(self):
        copy = MailCopy()
        copy.record(self.version(3), "ready")
        for invalid in [self.version(True), self.version(2), self.version(3),
                        self.version(4, "pending"), self.version(4, id="different"),
                        self.version(4, path=str(self.path.with_name("other.htm")))]:
            with self.subTest(version=invalid["generation"]), self.assertRaises(StepError):
                copy.record(invalid, "ready")
        replacement = self.directory / "replacement"
        replacement.write_bytes(MAIL_REPORT)
        replacement.replace(self.path)
        with self.assertRaisesRegex(StepError, "replaced"):
            copy.record(self.version(4), "ready")

    def test_mime_digest_and_single_file_scope_are_both_mandatory(self):
        for wrong in (b"", MAIL_REPORT[:-1] + b" ", MAIL_REPORT + b"extra"):
            self.path.write_bytes(wrong)
            with self.assertRaises(StepError):
                file_identity(self.path)
        self.path.write_bytes(MAIL_REPORT)
        sibling = self.path.with_name("other.htm")
        sibling.write_bytes(MAIL_REPORT)
        for path in (sibling, self.path, self.path.parent / ".." / self.directory.name / "report.htm"):
            with self.assertRaises(StepError):
                file_identity(path)


if __name__ == "__main__":
    unittest.main()
