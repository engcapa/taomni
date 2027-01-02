"""Bind source isolation to the complete interval starting before the menu opens."""
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto.fixtures.browser_compat import source
from qa_ui_auto.steps import StepError


class SourceTrafficTests(unittest.TestCase):
    def setUp(self):
        self.lab = SimpleNamespace(rows=[{}], notifications=[{}], healthy=Mock(),
                                   proxies=SimpleNamespace(connects=["http"]))
        self.case = SimpleNamespace(lab=self.lab, baseline=1, signals=1, tunnels=1)

    def test_startup_rejection_requires_a_new_quiet_interval(self):
        self.lab.proxies.connects.append("unrelated")
        with patch.object(source.time, "monotonic", side_effect=[0, 0, 2, 3, 3, 5]), \
                patch.object(source.time, "sleep") as sleep:
            source.settle_proxy(self.case)
        sleep.assert_called_once()
        self.assertEqual(self.case.tunnels, 2)
        self.lab.proxies.connects.append("unrelated")
        with self.assertRaisesRegex(StepError, "proxy attempts"):
            source.unchanged(self.case)

    def test_no_network_or_script_side_effect_can_enter_the_baseline(self):
        for target, value in [(self.lab.rows, {}), (self.lab.notifications, {}),
                              *((self.lab.proxies.connects, kind)
                                for kind in ("http", "socks", "refused", "offline", "system"))]:
            with self.subTest(value=value):
                target.append(value)
                with self.assertRaises(StepError):
                    source.settle_proxy(self.case)
                with self.assertRaises(StepError):
                    source.unchanged(self.case)
                target.pop()

    def test_continuous_startup_noise_fails_closed(self):
        self.lab.proxies.connects.append("unrelated")
        with patch.object(source.time, "monotonic", side_effect=[0, 0, 13, 13, 13]), \
                self.assertRaisesRegex(StepError, "not quiet"):
            source.settle_proxy(self.case)
