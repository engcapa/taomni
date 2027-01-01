"""Unit tests for the native same-name directory observer."""
from copy import deepcopy
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase, main
from unittest.mock import patch

from qa_ui_auto.browser_residue_observation import check, run
from qa_ui_auto.fixtures import browser_residue as fixture
from qa_ui_auto.steps import StepError


def disabled():
    return [{"state": "disabled", "reason": "untrusted", "dataRetained": True,
             "manifest": {"slug": fixture.SLUG, "name": fixture.SLUG, "version": "0.0.0",
                          "entry": {"host": None, "frontend": None, "protocol": 0},
                          "tabs": [], "commands": [], "permissions": []}}]


class ResidueTests(TestCase):
    def setUp(self):
        work = TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.data = Path(work.name).resolve()
        self.root = self.data / "plugins" / fixture.SLUG
        self.owner = SimpleNamespace(case_id=fixture.CASE, case_dir=self.data)
        with patch.object(fixture, "isolated_data_root", return_value=self.data):
            fixture.setup(self.owner)

    def test_unknown_profile_and_case_are_not_writable(self):
        with self.assertRaises(RuntimeError):
            fixture.setup(SimpleNamespace(case_id="other"))
        with self.assertRaises(RuntimeError):
            fixture.setup(SimpleNamespace(case_id=fixture.CASE, cfg={"app": {"mode": "browser"}}))
        with patch.object(fixture, "isolated_data_root", return_value=self.data):
            with self.assertRaises(FileExistsError):
                fixture.setup(self.owner)
        self.assertEqual(fixture.inventory(self.root), self.owner.browser_residue)

    def test_untrusted_browser_requests_egress_but_cannot_get_it(self):
        manifest = json.loads((self.root / "versions/0.0.7/module.json").read_bytes())
        self.assertEqual(manifest["status"], "stable")
        self.assertIn("network.egress", manifest["permissions"])
        self.assertIn("browser/openPage", manifest["commands"])
        rows = disabled()
        rows[0]["manifest"]["permissions"] = ["network.egress"]
        with self.assertRaises(StepError):
            check(rows)

    def test_inventory_rejects_new_artifacts_changed_bytes_and_removed_data(self):
        marker = self.root / "data/previous.txt"
        original = marker.read_bytes()
        marker.write_bytes(b"x" * len(original))
        with self.assertRaisesRegex(ValueError, "contents"):
            fixture.inventory(self.root)
        marker.unlink()
        with self.assertRaisesRegex(ValueError, "incomplete"):
            fixture.inventory(self.root)
        marker.write_bytes(original)
        (self.root / "runtime").mkdir()
        with self.assertRaisesRegex(ValueError, "artifact"):
            fixture.inventory(self.root)

    def test_a_disabled_record_alone_is_insufficient(self):
        valid = disabled()
        self.assertEqual(check(valid)["state"], "disabled")
        for records in [[], valid * 2, None, [{}]]:
            with self.assertRaises(StepError):
                check(records)
        for field, value in [("state", "enabled"), ("reason", None), ("dataRetained", False),
                             ("version", "0.0.7"), ("slug", "other"), ("tabs", ["x"]),
                             ("permissions", ["x"]), ("commands", ["x"]),
                             ("entry", {"host": "host", "frontend": None, "protocol": 0})]:
            rows = deepcopy(valid)
            target = rows[0] if field in rows[0] else rows[0]["manifest"]
            target[field] = value
            with self.subTest(field=field), self.assertRaises(StepError):
                check(rows)

    def test_observation_uses_only_the_fixed_slug_and_read_only_command(self):
        ctx = SimpleNamespace(fixture_context=self.owner, session=object(), case_dir=self.data)
        with patch("qa_ui_auto.browser_residue_observation.plugin_root", return_value=self.root.parent), \
                patch("qa_ui_auto.browser_residue_observation.invoke", return_value={"value": disabled()}) as invoke:
            for phase in ["startup", "restart"]:
                run(ctx, phase)
                invoke.assert_called_with(ctx.session, "plugin_list", {"slugs": ["tao-browser"]})
            with self.assertRaises(StepError):
                run(ctx, {"phase": "startup", "slug": "other"})
            self.assertEqual(invoke.call_count, 2)


if __name__ == "__main__":
    main()
