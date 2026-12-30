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

    def test_one_snapshot_covers_the_whole_descriptor_walk(self):
        import signal
        from unittest.mock import call
        from control_targets import desktop_descriptors
        from sandbox_observer import CLIENT

        original = {16: 77, 19: 88}
        for after in (original, {16: 77, 20: 88}, {16: 77, 19: 89}, None):
            progress = {}
            with self.subTest(after=after), patch("os.pidfd_open", return_value=400), \
                    patch("os.close"), patch("os.readlink", return_value=CLIENT), \
                    patch("pathlib.Path.samefile", return_value=True), \
                    patch("signal.pidfd_send_signal") as send, \
                    patch("control_targets.identity", return_value=(77, 12, "S")), \
                    patch("control_targets.stopped_threads", side_effect=(original, after)), \
                    patch("control_channels.collect", return_value={}) as collect:
                if after == original:
                    result = desktop_descriptors(self.leader, (77, 12), {}, progress)
                    self.assertEqual(result["desktopHold"]["threads"], 2)
                else:
                    with self.assertRaisesRegex(ValueError, "changed stopped threads"):
                        desktop_descriptors(self.leader, (77, 12), {}, progress)
                    self.assertEqual(progress, {"stage": "desktop-workers"})
                collect.assert_called_once()
                self.assertEqual(send.call_args_list, [call(400, signal.SIGSTOP), call(400, signal.SIGCONT)])
