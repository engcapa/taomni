"""Exercise offline case selection independently of browser and native runners."""
from hashlib import sha256
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from qa_ui_auto.security_case_contracts import reviewed_contracts
from qa_ui_auto.security_matrix import ROOT


class SelectedCaseContracts(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.case = "TC-BROWSER-037"
        self.raw = next((ROOT / "qa-ui-auto-tests/cases").glob(self.case + "-*.testcase.yaml")).read_bytes()
        self.path = self.root / "unrelated-filename.testcase.yaml"
        self.path.write_bytes(self.raw)

    def test_digest_tracks_exact_authored_revision_not_execution(self):
        record = reviewed_contracts(self.root, {self.case})[self.case]
        self.assertEqual(record, {"authoredFileSha256": sha256(self.raw).hexdigest(),
                                  "contractReview": "reviewed", "execution": "not-assessed"})
        self.path.write_bytes(self.raw + b"\n")
        changed = reviewed_contracts(self.root, {self.case})[self.case]
        self.assertNotEqual(changed["authoredFileSha256"], record["authoredFileSha256"])
        self.assertEqual(changed["execution"], "not-assessed")

    def test_a_second_declared_id_is_not_collapsed_by_a_set(self):
        (self.root / "copy.testcase.yaml").write_bytes(self.raw)
        with self.assertRaisesRegex(ValueError, "duplicate registered"):
            reviewed_contracts(self.root, {self.case})

    def test_pending_review_and_absent_ids_do_not_pass_static_evidence(self):
        self.path.write_bytes(self.raw.replace(b"review: reviewed", b"review: pending"))
        with self.assertRaisesRegex(ValueError, "semantic review"):
            reviewed_contracts(self.root, {self.case})
        with self.assertRaisesRegex(ValueError, "missing registered"):
            reviewed_contracts(self.root, {"TC-BROWSER-999"})

    def test_a_symlink_does_not_substitute_other_bytes_for_a_registered_case(self):
        # The guard itself must be tested even on runners without privileges
        # to create an actual symlink. Reading any target is a test failure.
        with patch.object(Path, "is_symlink", autospec=True, side_effect=lambda p: p == self.path), \
             patch.object(Path, "open", side_effect=AssertionError("must not read linked bytes")):
            with self.assertRaisesRegex(ValueError, "regular testcase"):
                reviewed_contracts(self.root, {self.case})
