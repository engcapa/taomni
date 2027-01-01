"""Fail closed when an entry could run outside its original owner's lifetime."""
import ctypes
import signal
import unittest
from unittest.mock import Mock, patch

import control_spawn


class GuardTests(unittest.TestCase):
    def test_only_single_threaded_leader_is_eligible(self):
        with (patch("control_spawn.os.getpid", return_value=15),
              patch("control_spawn.threading.get_native_id", return_value=15) as tid,
              patch("control_spawn.os.listdir") as tasks):
            for tasks.return_value in ([], ["17"], ["15", "17"]):
                with self.assertRaisesRegex(ValueError, "single-threaded"):
                    control_spawn.entry_guard()
            tasks.return_value = ["15"]
            tid.return_value = 17
            with self.assertRaisesRegex(ValueError, "single-threaded"):
                control_spawn.entry_guard()

    def invoke(self, parents, failed=None, inherited=signal.SIGKILL):
        def prctl(option, value, a, b, c):
            self.assertEqual((a, b, c), (0, 0, 0))
            if option == 1:
                self.assertEqual(value, signal.SIGKILL)
            else:
                self.assertEqual(option, 2)
                ctypes.cast(value, ctypes.POINTER(ctypes.c_int))[0] = inherited
            return -1 if option == failed else 0

        libc = Mock()
        libc.prctl.side_effect = prctl
        with (patch("control_spawn.ctypes.CDLL", return_value=libc),
              patch("control_spawn.os.getpid", return_value=15),
              patch("control_spawn.threading.get_native_id", return_value=15),
              patch("control_spawn.os.listdir", return_value=["15"]),
              patch("control_spawn.os.getppid", side_effect=parents),
              patch("control_spawn.os._exit", side_effect=SystemExit(125))):
            control_spawn.entry_guard()()
        return [args[0][0] for args in libc.prctl.call_args_list]

    def test_original_parent_and_both_syscalls_required(self):
        self.assertEqual(self.invoke([15, 15]), [1, 2])
        for values in (([14],), ([15, 16],), ([15, 15], 1), ([15, 15], 2),
                       ([15, 15], None, 0), ([15, 15], None, signal.SIGTERM)):
            with self.subTest(values=values), self.assertRaises(SystemExit) as error:
                self.invoke(*values)
            self.assertEqual(error.exception.code, 125)
