"""A stopped control never infers the state of a thread group from its leader."""
from pathlib import Path
import unittest
from unittest.mock import patch

from control_targets import stopped_group


class StoppedGroup(unittest.TestCase):
    def setUp(self):
        self.leader = Path("/proc/16")
        self.tasks = self.leader / "task"
        self.children = [self.tasks / "16", self.tasks / "19"]
        self.ids = {self.leader: (77, 12, "T"), self.children[0]: (77, 12, "T"),
                    self.children[1]: (88, 12, "T")}

    def test_two_identical_scans_of_all_threads(self):
        with patch("pathlib.Path.iterdir", side_effect=(self.children, self.children[::-1])), \
                patch("control_targets.identity", side_effect=self.ids.__getitem__):
            self.assertEqual(stopped_group(self.leader, (77, 12)), 2)

    def test_wrong_parent_changed_birth_and_running_or_traced_worker_are_not_stopped(self):
        for snapshot in ((77, 7, "T"), (99, 12, "R"), (88, 12, "t"), (88, 12, "Z")):
            with self.subTest(snapshot=snapshot), patch("pathlib.Path.iterdir", return_value=self.children), \
                    patch("control_targets.identity", side_effect={**self.ids, self.children[1]: snapshot}.__getitem__):
                self.assertIsNone(stopped_group(self.leader, (77, 12)))
        with patch("pathlib.Path.iterdir", return_value=self.children), \
                patch("control_targets.identity", side_effect=self.ids.__getitem__):
            with self.assertRaises(ValueError):
                stopped_group(self.leader, (76, 12))

    def test_thread_churn_never_proves_a_stop(self):
        for other in (self.children[:1], self.children[1:], []):
            with self.subTest(other=other), patch("pathlib.Path.iterdir", side_effect=(self.children, other)), \
                    patch("control_targets.identity", side_effect=self.ids.__getitem__):
                self.assertIsNone(stopped_group(self.leader, (77, 12)))
        with patch("pathlib.Path.iterdir", return_value=self.children), \
                patch("control_targets.identity", side_effect=(
                    self.ids[self.leader], self.ids[self.leader], FileNotFoundError())):
            self.assertIsNone(stopped_group(self.leader, (77, 12)))
