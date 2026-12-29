"""Run the Windows CEF supervisor against disposable, inert descendants.

This is a control for OS cleanup. It cannot establish CEF startup, sandbox,
renderer shutdown or the production host topology.
"""
from __future__ import annotations

from contextlib import ExitStack
import ctypes
from ctypes import wintypes
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

if sys.platform == "win32":
    import _winapi
    from inert_tree import HERE, PYTHON, SCENARIOS, WORK, Job, await_file, launch
    from job_timeline import open_member, process_status, query_image
    from win_process import checked, close


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class Lifetime(unittest.TestCase):
    def assert_inert_image(self, handle: int):
        buffer = ctypes.create_unicode_buffer(32768)
        size = wintypes.DWORD(len(buffer))
        checked(query_image(handle, 0, buffer, ctypes.byref(size)))
        self.assertTrue(Path(buffer.value).samefile(PYTHON), "unexpected inert process image")

    def test_empty_census_does_not_settle_a_process_that_is_still_exiting(self):
        job = Mock(process=105)
        job.members.return_value = set()
        job.exit_status.side_effect = [None, 92]
        with patch("win_process.time.sleep") as pause:
            Job.wait_empty(job)
        self.assertEqual(job.exit_status.call_count, 2)
        self.assertEqual(job.members.call_count, 2)
        pause.assert_called_once()

    def test_timeout_and_no_launch_remain_distinct(self):
        job = Mock(process=105)
        job.members.return_value = set()
        job.exit_status.return_value = None
        with self.assertRaisesRegex(ValueError, "owner"):
            Job.wait_empty(job, timeout=0)
        job.process = None
        job.exit_status.reset_mock()
        Job.wait_empty(job, timeout=0)
        job.exit_status.assert_not_called()
        job.members.return_value = {28}
        with self.assertRaisesRegex(ValueError, "live processes"):
            Job.wait_empty(job, timeout=0)

    def exercise(self, root: Path, mode: str) -> dict:
        # Keep the observer's outer Job alive throughout all assertions. Its
        # fallback cleanup must never be the reason an inner tree looks empty.
        with Job() as unrelated, Job() as outer, ExitStack() as cleanup:
            launch(unrelated, root, "independent", mode)
            await_file(root / "independent.ready", 5)
            launch(outer, root, "supervisor", mode)
            await_file(root / "ready.json", 8)
            roles = json.loads((root / "ready.json").read_text("utf-8"))
            self.assertEqual(set(roles), {"supervisor", "owner", "leaf"})
            self.assertEqual(roles["supervisor"], outer.pid)
            self.assertEqual(len(set(roles.values())), 3)
            self.assertEqual(outer.members(), set(roles.values()))
            self.assertEqual(unrelated.members(), {unrelated.pid})
            self.assertIsNone(unrelated.exit_status())
            self.assert_inert_image(unrelated.process)
            self.assertNotIn(unrelated.pid, outer.members())
            with self.assertRaisesRegex(ValueError, "no longer a member"):
                open_member(outer, unrelated.pid)
            handles = {}
            for role, pid in roles.items():
                handle = open_member(outer, pid)
                cleanup.callback(close, handle)
                self.assertIsNone(process_status(handle))
                self.assert_inert_image(handle)
                handles[role] = handle

            ready = time.monotonic()
            (root / "go").touch(exist_ok=False)
            for role, handle in handles.items():
                self.assertEqual(_winapi.WaitForSingleObject(handle, 6000), 0, role)
            outer.wait_empty(2)
            elapsed = round((time.monotonic() - ready) * 1000)
            self.assertFalse(outer.members())
            exits = {role: process_status(handle) for role, handle in handles.items()}
            self.assertEqual(outer.exit_status(), exits["supervisor"])
            self.assertEqual(exits["supervisor"], 73 if mode == "supervisor-loss" else 0)
            if mode == "supervisor-loss":
                self.assertFalse((root / "finished.json").exists())
                self.assertFalse((root / "release").exists())
            else:
                finished = json.loads((root / "finished.json").read_text("utf-8"))
                self.assertEqual(finished, {"remaining": [], "ownerExit": exits["owner"]})
                self.assertEqual(exits["owner"], {"orderly": 0, "stop": 92, "owner-loss": 71}[mode])
                self.assertEqual(exits["leaf"], 0 if mode == "orderly" else 92)
            self.assertEqual((root / "leaf.exit").exists(), mode == "orderly")

            # Same image, different Job. Prove survival and then require its
            # own independent, normal exit. No name- or PID-based termination.
            self.assertIsNone(unrelated.exit_status())
            self.assertEqual(unrelated.members(), {unrelated.pid})
            (root / "independent.exit").touch(exist_ok=False)
            self.assertEqual(_winapi.WaitForSingleObject(unrelated.process, 5000), 0)
            self.assertEqual(unrelated.exit_status(), 0)
            unrelated.wait_empty()
            return {
                "mode": mode, "roles": roles, "exits": exits, "exitMs": elapsed,
                "outerEmptyBeforeCleanup": True, "independentPid": unrelated.pid,
                "crossJobMembershipRejected": True, "independentNormalExit": True,
                "verifiedInterpreterImages": len(handles) + 1,
            }

    def test_repeated_close_stop_and_loss_with_an_independent_same_image_control(self):
        WORK.mkdir(parents=True, exist_ok=True)
        inputs = [HERE, Path(__file__), HERE.parents[1] / "windows" / "win_process.py",
                  HERE.parents[1] / "windows" / "job_timeline.py", PYTHON]
        hashes = {path.name: digest(path) for path in inputs}
        results = []
        for run in range(3):
            for mode in SCENARIOS:
                with self.subTest(run=run, mode=mode):
                    with tempfile.TemporaryDirectory(dir=WORK, prefix="job-lifetime-") as directory:
                        root = Path(directory)
                        results.append(self.exercise(root, mode))
                    self.assertFalse(root.exists())
        self.assertEqual(len(results), 3 * len(SCENARIOS))
        self.assertEqual({path.name: digest(path) for path in inputs}, hashes)
        print(json.dumps({
            "scope": "windows-inert-job-control", "platform": sys.platform,
            "inputs": hashes, "runs": results,
        }, sort_keys=True))


if __name__ == "__main__":
    unittest.main()
