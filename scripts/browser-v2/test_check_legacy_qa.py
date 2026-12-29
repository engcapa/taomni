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

    def test_mail_reviews_map_only_the_first_manual_item_and_keep_every_step(self):
        for number, total in (("053", 13), ("054", 17)):
            with self.subTest(number=number):
                old, new = self.candidate(number)
                report = compare(old, new)
                self.assertEqual(old["steps"], new["steps"])
                self.assertEqual(old["verification"]["requirements"], new["verification"]["requirements"])
                self.assertEqual(len(report["steps"]), total)
                self.assertTrue(all(s["original"] == s["current"] and s["change"] == "preserved"
                                    for s in report["steps"]))
                self.assertEqual(report["added_steps"], [])
                rows = report["native_reviews"]
                self.assertEqual(len(rows), 2 if number == "053" else 1)
                self.assertEqual([r["original"] for r in rows], [r["current"] for r in rows])
                self.assertEqual(rows[0]["original"], 1)
                self.assertEqual(rows[0]["change"], "core-profile")
                self.assertNotEqual(rows[0]["original_sha256"], rows[0]["current_sha256"])
                self.assertNotIn("check", rows[0])
                if number == "053":
                    self.assertEqual(rows[1]["change"], "preserved")
                    self.assertEqual(rows[1]["original_sha256"], rows[1]["current_sha256"])

    def test_mail_notes_reject_weakening_reordering_or_a_different_baseline(self):
        for number in ("053", "054"):
            old, new = self.candidate(number)
            original = old["verification"]["native"]
            current = new["verification"]["native"]
            for side, source in (("before", original), ("after", current)):
                for i in range(len(source)):
                    for key, replacement in (("check", "always true"), ("method", "automated"),
                                             ("reason", "preview only"), ("extra", "skip")):
                        changed = deepcopy(source)
                        changed[i][key] = replacement
                        a, b = deepcopy(old), deepcopy(new)
                        target = a if side == "before" else b
                        target["verification"]["native"] = changed
                        with self.subTest(number=number, side=side, row=i, key=key), \
                                self.assertRaisesRegex(ValueError, "native"):
                            compare(a, b)
            for replacement in (None, [], current[:-1], current + current[:1], original):
                changed = deepcopy(new)
                changed["verification"]["native"] = replacement
                with self.subTest(number=number, replacement=replacement), self.assertRaisesRegex(ValueError, "native"):
                    compare(old, changed)
            if len(current) > 1:
                changed = deepcopy(new)
                changed["verification"]["native"].reverse()
                with self.assertRaisesRegex(ValueError, "native"):
                    compare(old, changed)

    def test_mail_manual_mapping_cannot_mask_changed_actions_or_other_reviews(self):
        for number in ("053", "054"):
            old, new = self.candidate(number)
            for field in ("visual", "native"):
                changed = deepcopy(new)
                del changed["verification"][field]
                with self.subTest(number=number, field=field), self.assertRaisesRegex(ValueError, field):
                    compare(old, changed)
            changed = deepcopy(new)
            changed["steps"][-1] = {"wait": 0.1}
            with self.assertRaisesRegex(ValueError, "step"):
                compare(old, changed)
            changed = deepcopy(new)
            changed["verification"]["requirements"][0]["checkpoints"][-1]["expectation"] = "true"
            with self.assertRaisesRegex(ValueError, "requirement R1"):
                compare(old, changed)

    def test_other_cases_cannot_reuse_a_reviewed_mail_native_row(self):
        old, new = self.candidate("004")
        before, after = self.candidate("054")
        old = deepcopy(old)
        old["verification"]["native"] = before["verification"]["native"]
        new["verification"]["native"] = after["verification"]["native"]
        with self.assertRaisesRegex(ValueError, "changed native"):
            compare(old, new)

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

    def test_legacy_remote_browser_preserves_the_peer_and_requires_exact_refusal(self):
        old, new = self.candidate("033")
        mapped = compare(old, new)
        self.assertEqual([i["original"] for i in mapped["steps"]
                          if i["change"] == "retired-and-replaced"], [12, 13])
        self.assertEqual(mapped["added_steps"], [16, 17, 18])
        self.assertEqual([c["current"] for c in mapped["requirements"][0]["checkpoints"]],
                         [6, 9, 13, 14, 15])
        for index in range(18):
            changed = deepcopy(new)
            changed["steps"][index] = {"wait": 0.01}
            with self.subTest(step=index+1), self.assertRaisesRegex(ValueError, "TC-BROWSER-033"):
                compare(old, changed)
        for field in ("native", "visual", "requirements"):
            changed = deepcopy(new)
            changed["verification"][field] = []
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, "retirement"):
                compare(old, changed)
        changed = deepcopy(new)
        changed["steps"][15]["assert_json_file"]["expect"]["target_requests"] = 1
        with self.assertRaisesRegex(ValueError, "no-contact"):
            compare(old, changed)

    def test_restore_additions_cannot_lose_an_archive_assertion(self):
        old, new = self.candidate("049")
        new["steps"][21] = {"wait": 0.1}
        with self.assertRaisesRegex(ValueError, "cleanup"):
            compare(old, new)

    def test_web_links_preserve_every_frozen_step_and_checkpoint_mapping(self):
        old, new = self.candidate("009")
        report = compare(old, new)
        self.assertEqual(len(report["steps"]), 145)
        self.assertEqual(len(report["added_steps"]), 81)
        self.assertEqual([len(r["checkpoints"]) for r in report["requirements"]], [6, 7, 12, 34])
        self.assertEqual(sum(len(r["additional_checkpoints"]) for r in report["requirements"]), 43)
        self.assertEqual([i["original"] for i in report["steps"] if i["change"] == "migrated"],
                         [18, *range(24, 32), 123, 125, 126, 127, 132, 136, 137, 138, 141])
        self.assertEqual(sorted(report["added_steps"] + [i["current"] for i in report["steps"]]),
                         list(range(1, 227)))

    def test_web_link_replacement_and_inserted_checks_remain_individually_enforced(self):
        old, new = self.candidate("009")
        for step in (14, 16, 36, 45, 69, 126, 138, 165, 174, 178, 185, 191, 210, 216, 223, 226):
            changed = deepcopy(new)
            changed["steps"][step - 1] = {"wait": 0.1}
            with self.subTest(step=step), self.assertRaisesRegex(ValueError, "step"):
                compare(old, changed)
        for kind in ("native", "visual"):
            changed = deepcopy(new)
            changed["verification"][kind][0]["check"] = "always true"
            with self.subTest(kind=kind), self.assertRaisesRegex(ValueError, kind):
                compare(old, changed)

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
