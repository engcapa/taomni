import copy
import json
from pathlib import Path
import tempfile
import unittest

from qa_frontend_unit_evidence import merge, verify


class FrontendEvidenceTest(unittest.TestCase):
    def receipt(self, shard=1, failed=False):
        case = {"id": "case-1", "name": "retains focus", "state": "failed" if failed else "passed",
                "errors": [{"name": "AssertionError", "message": "expected focus"}] if failed else []}
        raw = {"head": "head", "run_id": "42", "run_attempt": "1", "shard": str(shard),
               "global_selected": ["module-1"], "selected": ["module-1"], "reason": case["state"], "unhandled_errors": [],
               "modules": [{"id": "module-1", "file": "VideoExport.test.jsx", "state": case["state"],
                            "errors": [], "cases": [case]}]}
        return raw, {"runner_exit": int(failed), "log_exit": 0}

    def checked(self, raw, execution):
        return verify(raw, execution, "head", "42", "1", 1)

    def test_complete_assertion_failure_is_not_an_execution_error(self):
        for failed in (False, True):
            raw, execution = self.receipt(failed=failed)
            result = self.checked(raw, execution)
            self.assertEqual(result["totals"]["failed"], int(failed))
            self.assertEqual(len(result["failures"]), int(failed))

    def test_incomplete_and_nonassertion_results_rejected(self):
        raw, execution = self.receipt(failed=True)
        mutations = (
            lambda r: r.update(reason="interrupted"),
            lambda r: r.update(unhandled_errors=[{"name": "Error"}]),
            lambda r: r.update(selected=["module-1", "missing"]),
            lambda r: r.update(global_selected=["other"]),
            lambda r: r["modules"][0].update(errors=[{"name": "Error"}]),
            lambda r: r["modules"][0]["cases"][0].update(state="pending"),
            lambda r: r["modules"][0]["cases"][0]["errors"][0].update(name="TypeError"),
            lambda r: r.update(head="other"),
        )
        for mutate in mutations:
            modified = copy.deepcopy(raw)
            mutate(modified)
            with self.subTest(raw=modified), self.assertRaises(ValueError):
                self.checked(modified, execution)
        for invalid in ({"runner_exit": 137, "log_exit": 0}, {"runner_exit": 1, "log_exit": 1}):
            with self.assertRaises(ValueError):
                self.checked(raw, invalid)

    def test_merge_retains_strict_case_failure_and_missing_shard_is_red(self):
        for expected in (1, 2):
            with self.subTest(expected=expected), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                directory = root / "frontend-unit-shard-1"
                directory.mkdir()
                raw, execution = self.receipt(failed=True)
                (directory / "vitest-receipt.json").write_text(json.dumps(raw))
                (directory / "vitest-execution.json").write_text(json.dumps(execution))
                path = root / "ci-summary.json"
                path.write_text(json.dumps({"head": "head", "run_id": "42", "attempt": "1",
                                            "passed": True, "report_ok": True,
                                            "failures": [], "infrastructure_errors": []}))
                self.assertEqual(merge(root, "head", "42", "1", expected), expected == 1)
                summary = json.loads(path.read_text())
                self.assertFalse(summary["passed"])
                self.assertEqual(summary["report_ok"], expected == 1)
                self.assertEqual(summary["failures"][0 if expected == 1 else 1]["case"],
                                 "VideoExport.test.jsx > retains focus")

    def test_merge_rejects_overlapping_shards(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for shard in (1, 2):
                directory = root / f"frontend-unit-shard-{shard}"
                directory.mkdir()
                raw, execution = self.receipt(shard=shard)
                (directory / "vitest-receipt.json").write_text(json.dumps(raw))
                (directory / "vitest-execution.json").write_text(json.dumps(execution))
            path = root / "ci-summary.json"
            path.write_text(json.dumps({"head": "head", "run_id": "42", "attempt": "1",
                                        "passed": True, "report_ok": True,
                                        "failures": [], "infrastructure_errors": []}))
            self.assertFalse(merge(root, "head", "42", "1", 2))
            self.assertFalse(json.loads(path.read_text())["report_ok"])

    def test_merge_rejects_another_runs_summary(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "ci-summary.json"
            path.write_text(json.dumps({"head": "other", "run_id": "42", "attempt": "1",
                                        "passed": True, "report_ok": True,
                                        "failures": [], "infrastructure_errors": []}))
            self.assertFalse(merge(root, "head", "42", "1", 1))
            summary = json.loads(path.read_text())
            self.assertFalse(summary["report_ok"])
            self.assertEqual(summary["infrastructure_errors"][0]["message"], "QA summary identity mismatch")

    def test_merge_checks_global_shard_coverage(self):
        for global_ids in (["module-1", "module-2"], ["module-1", "module-2", "unrun"]):
            with self.subTest(global_ids=global_ids), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                for shard in (1, 2):
                    directory = root / f"frontend-unit-shard-{shard}"
                    directory.mkdir()
                    raw, execution = self.receipt(shard=shard)
                    module_id = f"module-{shard}"
                    raw["global_selected"] = global_ids
                    raw["selected"] = [module_id]
                    raw["modules"][0]["id"] = module_id
                    (directory / "vitest-receipt.json").write_text(json.dumps(raw))
                    (directory / "vitest-execution.json").write_text(json.dumps(execution))
                path = root / "ci-summary.json"
                path.write_text(json.dumps({"head": "head", "run_id": "42", "attempt": "1",
                                            "passed": True, "report_ok": True,
                                            "failures": [], "infrastructure_errors": []}))
                self.assertEqual(merge(root, "head", "42", "1", 2), len(global_ids) == 2)
                summary = json.loads(path.read_text())
                self.assertEqual(summary["frontend_unit_selection"]["unrun_modules"], len(global_ids) - 2)
                self.assertEqual(summary["report_ok"], len(global_ids) == 2)


if __name__ == "__main__":
    unittest.main()
