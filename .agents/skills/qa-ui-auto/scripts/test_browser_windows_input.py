import unittest

from qa_ui_auto.browser_leave import validate
from qa_ui_auto.browser_windows_input import _point
from qa_ui_auto.steps import StepError


class BrowserInputTests(unittest.TestCase):
    def test_only_single_controlled_prompt_is_accepted(self):
        site = "http://127.0.0.1:9000"
        prompt = dict(intent="exit", sources=[site, site], count=1, other=False,
                      enabled=True, generic="true")
        validate(prompt, "exit", site)
        for override in (dict(sources=[]), dict(sources=[site, site + "1"]),
                         dict(count=2), dict(intent="switch"), dict(generic="false"),
                         dict(other=True), dict(enabled=False)):
            with self.subTest(override=override), self.assertRaises(StepError):
                validate({**prompt, **override}, "exit", site)

    def test_child_point_respects_scale_and_client_bounds(self):
        viewport = dict(width=1000, height=600)
        slot = dict(x=250, y=50)
        self.assertEqual(_point(slot, viewport, dict(x=30, y=50), 1500, 900), (420, 150))
        with self.assertRaises(StepError):
            _point(slot, viewport, dict(x=750, y=1), 1500, 900)
