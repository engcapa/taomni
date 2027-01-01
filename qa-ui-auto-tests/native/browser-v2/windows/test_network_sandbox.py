"""Check the private Chromium seed and network AppContainer scope."""
import os
from pathlib import Path
import secrets
import sys
import tempfile
import unittest

if sys.platform == "win32":
    from candidate import EXE
    from network_sandbox import (authorize_runtime, current_user_sid, inherited_rx, network_sid,
                                 profile_observation, seed_profile, state_after)
    from package_qa import PROFILE, VERSION


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class NetworkTests(unittest.TestCase):
    def test_sid_is_bound_to_the_exact_runtime(self):
        path = Path("C:/one/runtime/taomni_cef_qa.exe")
        self.assertEqual(network_sid(path), network_sid(path))
        self.assertNotEqual(network_sid(path), network_sid(Path("C:/two/runtime/taomni_cef_qa.exe")))

    def test_disposable_sid_inherits_read_and_execute_only_inside_the_runtime(self):
        root = Path(os.environ["LOCALAPPDATA"]) / "Temp" / ("TaomniCefQA-" + secrets.token_hex(16))
        self.assertFalse(root.exists())
        root.mkdir()
        # The test creates only two inert files. Remove exactly those and
        # their empty, test-owned parents even on failed assertions.
        self.addCleanup(root.rmdir)
        runtime = root
        for segment in (PROFILE, "plugins", "tao-browser", "runtime", VERSION + "-" + "1" * 16 + "-" + "2" * 16):
            runtime = runtime / segment
            runtime.mkdir()
            self.addCleanup(runtime.rmdir)
        code = runtime / EXE
        data = root / PROFILE / "unrelated.txt"
        for file in [code, data]:
            file.write_bytes(b"inert")
            self.addCleanup(file.unlink)
        sid = network_sid(code)
        self.assertFalse(inherited_rx(code, sid))
        self.assertEqual(authorize_runtime(runtime), sid)
        self.assertTrue(inherited_rx(code, sid))
        self.assertTrue(inherited_rx(code, current_user_sid(), exact=False))
        self.assertFalse(inherited_rx(data, sid))
        self.assertFalse(inherited_rx(code, network_sid(data)))

    def test_profile_seed_does_not_imply_actual_use_and_misplaced_state_is_detected(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            cwd = root / PROFILE / ("run-" + "a" * 16)
            cwd.mkdir(parents=True)
            runtime = root / "code"
            runtime.mkdir()
            seed_profile(cwd)
            observation = profile_observation(cwd, runtime)
            self.assertTrue(observation["requested"])
            self.assertFalse(observation["defaultCreated"])
            (cwd / "profile/Default").mkdir()
            self.assertTrue(profile_observation(cwd, runtime)["defaultCreated"])
            for name in ("profile", "Default", "Local State", "cef.log"):
                self.assertFalse(profile_observation(cwd, runtime)["stateBesideExecutable"])
                file = runtime / name
                file.touch()
                self.assertTrue(profile_observation(cwd, runtime)["stateBesideExecutable"])
                file.unlink()

    def test_only_a_fresh_profile_can_receive_the_sandbox_setting(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            cwd = root / PROFILE / ("run-" + "a" * 16)
            cwd.mkdir(parents=True)
            seed_profile(cwd)
            self.assertEqual(state_after(cwd), {"observed": True, "requested": True,
                                                "failedLaunchVersion": None})
            state = cwd / "profile/Local State"
            state.write_text('{"net":{"network_service_failed_launch_major_version":158}}', "utf-8")
            with self.assertRaises(FileExistsError):
                seed_profile(cwd)
            self.assertEqual(state_after(cwd)["failedLaunchVersion"], 158)
            with self.assertRaises(ValueError):
                seed_profile(root)

    def test_no_permission_changes_outside_the_disposable_binary_tree(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            for folder in ["data", "versions", "profile", "cache"]:
                path = root / PROFILE / "plugins/tao-browser" / folder
                path.mkdir(parents=True)
                with self.subTest(folder=folder), self.assertRaises(ValueError):
                    authorize_runtime(path)


if __name__ == "__main__":
    unittest.main()
