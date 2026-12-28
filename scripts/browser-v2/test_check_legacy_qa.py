"""Regression tests for the static Phase 0 retention ledger."""
from copy import deepcopy
import unittest

from check_legacy_qa import CASES, ROOT, compare, decode, frozen


class RetentionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.original = {case["id"]: case for case in frozen().values()}

    def candidate(self, number):
        case_id = f"TC-BROWSER-{number}"
        path, = (ROOT / CASES).glob(f"{case_id}-*.testcase.yaml")
        return self.original[case_id], decode(path.read_bytes())

    def test_ordinary_steps_and_requirements_are_not_exempt(self):
        old, new = self.candidate("004")
        report = compare(old, new)
        self.assertEqual(len(report["steps"]), 228)
        self.assertEqual(len(report["requirements"]), 3)
        new["steps"][222] = {"wait": 0.1}
        with self.assertRaisesRegex(ValueError, "step 223"):
            compare(old, new)

    def test_only_the_reviewed_thumbnail_predicate_can_replace_the_original(self):
        old, new = self.candidate("008")
        report = compare(old, new)
        self.assertEqual([i["original"] for i in report["steps"]
                          if i["change"] == "strengthened"], [14])
        new["steps"][13]["eval_readonly"]["expression"] = "true"
        with self.assertRaisesRegex(ValueError, "step 14"):
            compare(old, new)

    def test_restore_insertion_preserves_every_original_action_and_checkpoint(self):
        old, new = self.candidate("049")
        report = compare(old, new)
        self.assertEqual(report["steps"][17]["current"], 18)
        self.assertEqual(report["steps"][18]["current"], 23)
        self.assertEqual(report["steps"][31]["current"], 36)
        self.assertEqual(len(report["added_steps"]), 17)
        new["verification"]["requirements"][0]["results"][-1] = 32
        with self.assertRaisesRegex(ValueError, "requirement R1"):
            compare(old, new)

    def test_restore_additions_cannot_lose_an_archive_assertion(self):
        old, new = self.candidate("049")
        new["steps"][21] = {"wait": 0.1}
        with self.assertRaisesRegex(ValueError, "cleanup"):
            compare(old, new)

    def test_mode_fixture_and_review_loss_are_visible_even_if_step_count_is_constant(self):
        old, new = self.candidate("009")
        for field in ("modes", "fixtures", "tags", "covers", "ui_standard"):
            changed = deepcopy(new)
            changed[field].pop()
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, field):
                compare(old, changed)
        new["verification"]["requirements"][0]["checkpoints"][0]["expectation"] = "always true"
        with self.assertRaisesRegex(ValueError, "requirement"):
            compare(old, new)


if __name__ == "__main__":
    unittest.main()
