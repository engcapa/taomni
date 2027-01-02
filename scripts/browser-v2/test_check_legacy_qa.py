"""Regression tests for the static Phase 0 retention ledger."""
from copy import deepcopy
import unittest

from unittest.mock import patch

from check_legacy_qa import CASES, ROOT, compare, decode, frozen
from document_retention import ADDITIONAL_CHECKS, CASES as DOCUMENTS


class RetentionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.original = {case["id"]: case for case in frozen().values()}

    def candidate(self, number):
        case_id = f"TC-BROWSER-{number}"
        path, = (ROOT / CASES).glob(f"{case_id}-*.testcase.yaml")
        return self.original[case_id], decode(path.read_bytes())

    def test_every_original_step_and_checkpoint_maps_once(self):
        moves = points = 0
        self.assertEqual(len(self.original), 70)
        for name in self.original:
            old, new = self.candidate(name.removeprefix("TC-BROWSER-"))
            result = compare(old, new)
            with self.subTest(case=name):
                self.assertEqual([s["original"] for s in result["steps"]], list(range(1, len(old["steps"]) + 1)))
                moved = {s["original"]: s["current"] for s in result["steps"]}
                self.assertEqual(sorted(list(moved.values()) + result["added_steps"]),
                                 list(range(1, len(new["steps"]) + 1)))
                moves += len(moved)
                observed = {r["id"]: {point["step"] for point in r["checkpoints"]}
                            for r in new["verification"]["requirements"]}
                for old_row, rec in zip(old["verification"]["requirements"], result["requirements"], strict=True):
                    self.assertEqual(rec["id"], old_row["id"])
                    before = [c["step"] for c in old_row["checkpoints"]]
                    after = [c["current"] for c in rec["checkpoints"]]
                    self.assertEqual([c["original"] for c in rec["checkpoints"]], before)
                    self.assertEqual([moved[i] for i in before], after)
                    self.assertTrue(set(after) <= observed[rec["id"]])
                    self.assertEqual(len(after), len(set(after)))
                    points += len(after)
        self.assertEqual((moves, points), (3567, 1550))

    def test_both_external_anchor_clicks_only_correct_the_windows_baseline(self):
        old, new = self.candidate("008")
        for n in (59, 69):
            with self.subTest(step=n):
                expected = deepcopy(old["steps"][n - 1])
                expected["click_in_frame"]["windows_point"]["y"] = 107
                self.assertEqual(new["steps"][n - 1], expected)
                reverted = deepcopy(new)
                reverted["steps"][n - 1] = old["steps"][n - 1]
                with self.assertRaisesRegex(ValueError, f"unreviewed step {n}"):
                    compare(old, reverted)

    def test_application_route_requires_both_transitions_and_original_file_evidence(self):
        old, new = self.candidate("008")
        record = compare(old, new)
        self.assertEqual(len(record["steps"]), 269)
        self.assertEqual(len(record["added_steps"]), 19)
        for i in set(record["added_steps"]) | {242, 243, 244, 267, 270, 271}:
            broken = deepcopy(new)
            broken["steps"][i - 1] = {"wait": 0.3}
            with self.subTest(step=i), self.assertRaises(ValueError):
                compare(old, broken)

    def test_document_owner_rejects_weakened_bytes_ids_preserved_and_added_steps(self):
        for name in sorted(DOCUMENTS):
            old, new = self.candidate(name[-3:])
            record = compare(old, new)
            steps = record["steps"]
            examples = [next(s["current"] for s in steps if s["change"] == kind)
                        for kind in ("preserved", "migrated" if name[-3:] not in ("070", "071")
                                     else "retired-and-replaced")]
            extra = record["added_steps"]
            starts = [i for i in extra if i - 1 not in extra]
            for i in examples + starts:
                changed = deepcopy(new)
                changed["steps"][i - 1] = {"wait": 0.1}
                with self.subTest(case=name, step=i), self.assertRaisesRegex(ValueError, "step"):
                    compare(old, changed)
            obsolete = deepcopy(old)
            altered = next(s for s in steps if s["change"] != "preserved")
            obsolete["steps"][altered["original"] - 1] = {"wait": 0.1}
            with self.subTest(case=name, baseline=True), self.assertRaisesRegex(ValueError, "step"):
                compare(obsolete, new)
            for verb in ("assert_file_open_bytes", "assert_browser_tabs"):
                changed = deepcopy(new)
                candidates = [s[verb] for s in changed["steps"] if verb in s]
                self.assertTrue(candidates, (name, verb))
                target = candidates[-1]
                if verb == "assert_file_open_bytes":
                    del target["sha256"]
                else:
                    target.clear()
                    target["count"] = 1
                with self.subTest(case=name, verb=verb), self.assertRaisesRegex(ValueError, "step"):
                    compare(old, changed)

    def test_document_owner_requires_fields_reviews_and_exact_result_mappings(self):
        for name in sorted(DOCUMENTS):
            old, new = self.candidate(name[-3:])
            for field in ("modes", "fixtures", "covers", "ui_standard"):
                changed = deepcopy(new)
                del changed[field]
                with self.subTest(case=name, field=field), self.assertRaisesRegex(ValueError, "fields"):
                    compare(old, changed)
            for field in ("review", "visual", "native"):
                changed = deepcopy(new)
                changed["verification"][field] = "skip"
                with self.subTest(case=name, review=field), self.assertRaisesRegex(ValueError, field):
                    compare(old, changed)
            for field in ("results", "checkpoints", "actions"):
                changed = deepcopy(new)
                requirement = changed["verification"]["requirements"][-1]
                requirement[field] = []
                with self.subTest(case=name, mapping=field), self.assertRaisesRegex(ValueError, "requirement"):
                    compare(old, changed)

    def test_supplementary_checks_must_be_distinct_observed_results(self):
        old, new = self.candidate("002")
        for invalid in ([150], [151], [152, 152], [999], []):
            with patch.dict(ADDITIONAL_CHECKS, {"TC-BROWSER-002": {148: invalid}}), \
                    self.subTest(extra=invalid), self.assertRaisesRegex(ValueError, "supplementary"):
                compare(old, new)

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
        # Follow the frozen address assertion across both document transfers.
        target = report["steps"][222]
        self.assertEqual(target["original"], 223)
        self.assertEqual(target["change"], "preserved")
        new["steps"][target["current"] - 1] = {"wait": 0.1}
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

    def test_settings_only_moves_one_group_and_retains_the_identity_and_security_workflows(self):
        old, new = self.candidate("063")
        result = compare(old, new)
        self.assertEqual(result["added_steps"], [5, 25, *range(35, 54)])
        self.assertEqual([s["original"] for s in result["steps"] if s["change"] != "preserved"], [5])
        self.assertEqual([len(r["checkpoints"]) for r in result["requirements"]], [6, 8])
        self.assertEqual(result["requirements"][1]["additional_checkpoints"], [25, 35, 37, 38, 40, 42, 43, 45, 47, 49, 51, 53])
        for index in range(54):
            invalid = deepcopy(new)
            invalid["steps"][index] = {"wait": 0.1}
            with self.subTest(step=index + 1), self.assertRaises(ValueError):
                compare(old, invalid)
        for index in (0, 1):
            invalid = deepcopy(new)
            invalid["verification"]["requirements"][index]["results"].pop()
            with self.subTest(requirement=index), self.assertRaisesRegex(ValueError, "requirement"):
                compare(old, invalid)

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
