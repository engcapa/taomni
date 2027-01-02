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
            ctx.session.execute.side_effect = [False, True, False, False]
            with self.assertRaises(StepError):
                tools.run(case, ctx, "selected")
            self.assertEqual(tools.run(case, ctx, "selected")["checked"], 7)
            self.assertEqual([call.args[1] for call in text.call_args_list],
                             ["inspecttoola", "orchid", "inspecttoola", "orchid"])

    def test_inspect_distinguishes_a_rejected_hit_from_a_focus_failure(self):
        ctx = SimpleNamespace(session=Mock())
        ctx.session.execute.return_value = True
        with patch.object(tools, "visible") as visible, self.assertRaisesRegex(StepError, "Inspect was rejected"):
            tools.run(SimpleNamespace(input=object(), lab=object()), ctx, "selected")
        visible.assert_not_called()

    def test_inspect_waits_for_hover_and_fade_before_one_secondary_press(self):
        lab = SimpleNamespace(geometry=dict(x=101, y=202, moved=True, zoomed=True), seen=Mock(return_value=2))
        case = SimpleNamespace(lab=lab, input=Mock(), base=dict(document=1, mount=monitor.redact("active"), frame=5))
        row = dict(mount="active", document=1, frame=6, error="", loading=False,
                   lease=True, surfaces=1, sandbox="enabled")
        ctx = object()
        clock = [0]
        def tick(_):
            clock[0] += .5
        with patch.object(tools.time, "sleep", side_effect=tick), \
                patch.object(tools.time, "monotonic", side_effect=lambda: clock[0]), \
                patch.object(tools, "observe", side_effect=[row, row, *[dict(row, frame=7)] * 4]) as read:
            self.assertEqual(tools.inspect(case, ctx)["frame"], 7)
            self.assertEqual(read.call_count, 6)
        deliveries = case.input.page.call_args_list
        self.assertEqual(len(deliveries), 4)
        self.assertEqual(deliveries[0].args, (ctx, 12, 20))
        self.assertEqual(deliveries[1].args, (ctx, 310, 170, 5))
        self.assertEqual([call.kwargs for call in deliveries[-2:]], [{"button": None}, {"button": 3}])
        self.assertTrue(all(call.args == (ctx, 101, 202) for call in deliveries[-2:]))
        for change in (dict(mount="other"), dict(document=2), dict(lease=False), dict(frame=4)):
            case.input.reset_mock()
            with patch.object(tools.time, "sleep"), patch.object(tools, "observe", return_value=dict(row, **change)), \
                    self.assertRaisesRegex(StepError, "owner changed"):
                tools.inspect(case, ctx)
            self.assertFalse(any(call.kwargs.get("button") == 3 for call in case.input.page.call_args_list))

    def test_inspect_refuses_a_blinking_or_still_focused_input_without_any_secondary_press(self):
        for reason in ("repaints", "focus"):
            clock = [0]
            def tick(_):
                clock[0] += .5

            def sample(_):
                return dict(mount="active", document=1, frame=6 + (int(clock[0] * 2) if reason == "repaints" else 0),
                            error="", loading=False, lease=True, surfaces=1, sandbox="enabled")

            def seen(key, event):
                self.assertEqual(key, "tool-a")
                return {"focus": 3 if reason == "focus" else 2, "blur": 2}[event]

            lab = SimpleNamespace(geometry=dict(x=101, y=202, moved=True, zoomed=True), seen=seen)
            case = SimpleNamespace(lab=lab, input=Mock(),
                                   base=dict(document=1, mount=monitor.redact("active"), frame=5))
            with self.subTest(reason=reason), patch.object(tools.time, "sleep", side_effect=tick), \
                    patch.object(tools.time, "monotonic", side_effect=lambda: clock[0]), \
                    patch.object(tools, "observe", side_effect=sample), \
                    self.assertRaisesRegex(StepError, "No stable zoomed frame"):
                tools.inspect(case, object())
            self.assertEqual(case.input.page.call_count, 3)
            self.assertFalse(any(call.kwargs.get("button") == 3 for call in case.input.page.call_args_list))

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
