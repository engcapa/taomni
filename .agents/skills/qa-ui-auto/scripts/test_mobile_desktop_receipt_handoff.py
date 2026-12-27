"""The existing native consumer must read only the receipt its own probe produced."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

import yaml

from qa_ui_auto.config import resolve
from qa_ui_auto.mobile_desktop_remote import _finish_receipt
from qa_ui_auto.native_steps import NativeStepContext, run_native_step

CASES = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests" / "cases"
KEY = "mobile_desktop_remote_receipt"
FILENAME = "mobile-desktop-remote-receipt.json"


def consumer(case, ctx):
    plan = yaml.safe_load(next(CASES.glob(f"{case}-*.testcase.yaml")).read_text(encoding="utf-8"))
    checks = [s for s in plan["steps"] if s.get("assert_file_contains", {}).get("path") == "${fixture." + KEY + "}"]
    assert len(checks) == 2
    for step in checks:
        verb, args = next(iter(step.items()))
        run_native_step(ctx, verb, resolve(args, cfg={}, fixture=ctx.fixture_context.values))


class NativeReceiptHandoff(unittest.TestCase):
    def test_both_original_consumers_read_their_own_result_without_preseeded_paths(self):
        with TemporaryDirectory() as tmp:
            for case in ("TC-BROWSER-033", "TC-MOBILE-021"):
                root = Path(tmp) / case
                root.mkdir()
                owner = SimpleNamespace(case_dir=root, values={})
                ctx = NativeStepContext(None, root, {}, fixture_context=owner)
                with self.assertRaisesRegex(KeyError, "fixture value not set"):
                    consumer(case, ctx)
                # Unit-only synthetic data, never a hosted receipt.
                receipt = {"passed": True, "browser_storage_capability_reported": True}
                _finish_receipt(ctx, receipt)
                self.assertEqual(owner.values, {KEY: str((root / FILENAME).resolve())})
                consumer(case, ctx)

    def test_incomplete_result_is_diagnostic_only_and_does_not_reuse_an_adjacent_success(self):
        with TemporaryDirectory() as tmp:
            a, b = Path(tmp) / "this", Path(tmp) / "other"
            a.mkdir()
            b.mkdir()
            owner = SimpleNamespace(case_dir=a, values={})
            ctx = NativeStepContext(None, a, {}, fixture_context=owner)
            other = b / FILENAME
            other.write_text('{"passed": true}', encoding="utf-8")
            _finish_receipt(ctx, {"passed": False})
            self.assertEqual(json.loads((a / FILENAME).read_text(encoding="utf-8")), {"passed": False})
            with self.assertRaisesRegex(KeyError, "fixture value not set"):
                consumer("TC-BROWSER-033", ctx)
            self.assertEqual(other.read_text(encoding="utf-8"), '{"passed": true}')
            with self.assertRaises(FileExistsError):
                _finish_receipt(ctx, {"passed": True})
            self.assertEqual(owner.values, {})

    def test_mismatched_owner_cannot_publish_a_path(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            owner = SimpleNamespace(case_dir=root / "other", values={})
            ctx = NativeStepContext(None, root, {}, fixture_context=owner)
            with self.assertRaisesRegex(ValueError, "case"):
                _finish_receipt(ctx, {"passed": True})
            self.assertFalse((root / FILENAME).exists())
            self.assertEqual(owner.values, {})
