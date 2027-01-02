"""TC-BV2-COMPAT-009/011 require both terminal and retained debugger evidence."""
from dataclasses import replace
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import yaml

from native_build import ROOT
from qa_ui_auto.behavior_contract import validate_contract
from qa_ui_auto.fixtures.browser_compat import isolation, monitor, tools
from qa_ui_auto.steps import StepError


class DebuggerRetirementTests(unittest.TestCase):
    def test_ordered_debugger_scenarios_still_have_all_reviewed_checkpoints(self):
        for number, module in ((9, tools), (11, isolation)):
            path, = (ROOT / "qa-ui-auto-tests/cases").glob(f"TC-BV2-COMPAT-{number:03}-*.testcase.yaml")
            doc = yaml.safe_load(path.read_bytes())
            self.assertEqual(validate_contract(doc, require_review=True), [])
            self.assertEqual(module.plan(number), tuple(("!" if k == "browser_compat_action" else "") + v
                             for step in doc["steps"] for k, v in step.items()
                             if k in ("assert_browser_compat", "browser_compat_action")))

    def test_selected_requires_real_native_tool_and_no_residual_host_error_or_menu(self):
        case = SimpleNamespace(tool="native", lab=object(), input=object())
        ctx = SimpleNamespace(session=Mock())
        with patch.object(tools, "visible", return_value=("native", "tree")), \
                patch.object(tools, "text") as text, patch.object(tools, "no_listener", return_value=7):
            ctx.session.execute.return_value = True
            with self.assertRaises(StepError):
                tools.run(case, ctx, "selected")
            ctx.session.execute.return_value = False
            self.assertEqual(tools.run(case, ctx, "selected")["checked"], 7)
            self.assertEqual([call.args[1] for call in text.call_args_list],
                             ["inspecttoola", "orchid", "inspecttoola", "orchid"])

    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        data = Path(folder.name)
        original = data / ".cef-runtime-one"
        self.atlas = data / "engines" / "second"
        self.atlas.mkdir(parents=True)
        self.image = self.atlas / ".cef-runtime-two"
        self.base = monitor.Census("desktop", "host", ["first"], {original: {}},
                                   {"first": (data, original)}, {})
        self.case = SimpleNamespace(package=object(), base=self.base)
        self.tree = replace(self.base, children=["first", "second"],
                            roles={original: {}, self.image: {}},
                            roots={**self.base.roots, "second": (self.atlas, self.image)})
        def resolve(_, process, roots):
            return roots[process][1], "engine"
        for target, value in (("alive", Mock(return_value=True)), ("engine_tree", resolve)):
            context = patch.object(isolation, target, value)
            context.start()
            self.addCleanup(context.stop)
        self.case.retiring = isolation.additional_owner(self.case, self.tree, private=False)

    def test_waits_for_exact_owner_even_after_execution_manifest_disappears(self):
        self.assertEqual(self.case.retiring.children, ["second"])
        self.assertEqual(set(self.case.retiring.roles), {self.image})
        owner = self.atlas / ".cef-owner"
        owner.touch()
        self.image.mkdir()
        def cleanup(seconds):
            self.assertEqual(seconds, .25)
            if self.image.exists():
                self.image.rmdir()
            elif owner.exists():
                owner.unlink()
        with patch.object(monitor, "alive", side_effect=lambda proc: proc != "second"), \
                patch.object(monitor, "time") as clock, patch.object(isolation, "census") as sample:
            clock.monotonic.return_value = 0
            clock.sleep.side_effect = cleanup
            def complete(_):
                self.assertFalse(owner.exists())
                self.assertFalse(self.image.exists())
                return self.base
            sample.side_effect = complete
            self.assertIs(isolation.retained_owner(self.case), self.base)
            self.assertEqual(clock.sleep.call_count, 2)
            sample.assert_called_once_with(self.case.package)

    def test_original_deadline_covers_terminal_and_retained_census(self):
        for exited in (False, True):
            with self.subTest(exited=exited), patch.object(monitor, "time") as clock, \
                    patch.object(monitor, "alive", side_effect=lambda proc: not exited or proc != "second"), \
                    patch.object(isolation, "census", return_value=None) as sample:
                clock.monotonic.side_effect = [30, 48]
                with self.assertRaises(StepError):
                    isolation.retained_owner(self.case)
                self.assertEqual(sample.call_count, int(exited))
                clock.sleep.assert_not_called()

    def test_rejects_replaced_or_ambiguous_owners_and_surviving_corruption(self):
        for tree in (replace(self.tree, host="other"),
                     replace(self.tree, roots={"second": (self.atlas, self.image)}),
                     replace(self.tree, children=["first"]), self.base):
            with self.subTest(tree=tree), self.assertRaises(StepError):
                isolation.additional_owner(self.case, tree, private=False)
        with self.assertRaises(StepError):
            isolation.additional_owner(self.case, self.tree, private=True)
        with patch.object(monitor, "alive", side_effect=lambda proc: proc != "second"), \
                patch.object(isolation, "census", side_effect=FileNotFoundError):
            with self.assertRaises(FileNotFoundError):
                isolation.retained_owner(self.case)


if __name__ == "__main__":
    unittest.main()
