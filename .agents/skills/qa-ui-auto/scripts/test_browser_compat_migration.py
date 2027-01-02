"""The pre-upgrade control must prove readiness on its own signed version."""
from __future__ import annotations

import unittest
from unittest.mock import patch

from qa_ui_auto.fixtures.browser_compat import migration
from qa_ui_auto.steps import StepError


class MigrationTests(unittest.TestCase):
    def test_windows_legacy_ready_state_is_exclusive_to_the_exact_v2_snapshot(self):
        proof = dict(migrationSource=migration.V2, platform="windows-x86_64",
                     versions={"legacy": {"version": "0.1.0"}})
        with patch.object(migration, "WINDOWS", True):
            selector = migration.base_selector(proof)
            for required in ('[data-plugin-version="0.1.0"]', '[data-plugin-slug="tao-browser"]',
                             ':not([data-engine])', ':not([data-version])',
                             ':not(:has([data-testid="bv2-gate"], [role="alert"]))',
                             '[data-testid="bv2-identity"]:enabled', 'fieldset:enabled',
                             '[data-testid="bv2-proxy-mode"][data-value="none"]:enabled'):
                self.assertIn(required, selector)
            for change in (dict(migrationSource="reconstructed"), dict(platform="darwin-aarch64"),
                           dict(versions={}), dict(versions={"legacy": {"version": "0.2.0"}})):
                with self.subTest(change=change), self.assertRaises(StepError):
                    migration.base_selector(dict(proof, **change))

    def test_current_comparison_must_report_the_real_engine_and_version(self):
        with patch.object(migration, "WINDOWS", False):
            self.assertEqual(migration.base_selector({"versions": {"current": {}}}),
                             '[data-engine="ready"][data-version="0.2.0"]')
            with self.assertRaises(StepError):
                migration.base_selector({"versions": {"legacy": {}}})
            with self.assertRaises(StepError):
                migration.base_selector({"versions": {}, "migrationSource": migration.V2})
