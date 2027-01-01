"""An AppKit QA approval must never target a different process or run."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from qa_ui_auto.html_origin_macos import owner, run
from qa_ui_auto.steps import StepError


class MacHtmlOriginOwnership(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        case = root / "TC-FILE-OPEN-009"
        case.mkdir()
        self.app = root / "qa"
        self.app.touch()
        self.env = {f"NEWMOB_{key}_DIR": str(root / f"native-app{value}")
                    for key, value in (("DATA", "data"), ("CONFIG", "config"), ("CACHE", "cache"))}
        self.receipt = root / "native-isolation.json"
        self.record = {"identifier": "com.taomni.app.qa", "binary": str(self.app), "environment": self.env.copy()}
        self.receipt.write_text(json.dumps(self.record))
        self.context = SimpleNamespace(case_dir=case, session=SimpleNamespace(owned_app_pid=74, application=self.app))
        self.observed = {"pid": 74, "executable": str(self.app), "start_sec": 100, "start_usec": 1}

    def check_owner(self, observed=None, env=None, identities=None):
        with patch("native_macos_process.identity", return_value=observed or self.observed, side_effect=identities), \
                patch("native_macos_process.environment", return_value=self.env if env is None else env):
            return owner(self.context)

    def test_owner_requires_the_exact_qa_binary_and_all_isolated_roots(self):
        self.assertEqual(self.check_owner(), (self.observed, self.app))
        for key in self.env:
            with self.subTest(key=key):
                with self.assertRaises(StepError):
                    self.check_owner(env={**self.env, key: "/other"})
        with self.assertRaises(StepError):
            self.check_owner(observed={**self.observed, "executable": str(self.receipt)})
        self.record["identifier"] = "com.taomni.app"
        self.receipt.write_text(json.dumps(self.record))
        with self.assertRaises(StepError):
            self.check_owner()

    def test_pid_reuse_and_missing_owner_are_rejected(self):
        with self.assertRaises(StepError):
            self.check_owner(identities=[self.observed, {**self.observed, "start_sec": 101}])
        for pid in (True, None, 1):
            self.context.session.owned_app_pid = pid
            with self.assertRaises(StepError):
                self.check_owner()

    def test_wrong_case_or_phase_never_accesses_the_desktop(self):
        self.context.fixture_context = SimpleNamespace(case_id="TC-FILE-OPEN-007")
        with patch("qa_ui_auto.html_origin_macos.owner") as check:
            with self.assertRaises(StepError):
                run(self.context, "default")
            self.context.fixture_context.case_id = "TC-FILE-OPEN-009"
            with self.assertRaises(StepError):
                run(self.context, "security")
            check.assert_not_called()
