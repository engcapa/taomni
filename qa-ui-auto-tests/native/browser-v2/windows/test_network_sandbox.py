"""Check the private Chromium seed and network AppContainer scope."""
from pathlib import Path
import sys
import tempfile
import unittest

if sys.platform == "win32":
    from network_sandbox import authorize_runtime, network_sid, seed_profile, state_after
    from package_qa import PROFILE


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class NetworkTests(unittest.TestCase):
    def test_sid_is_bound_to_the_exact_runtime(self):
        path = Path("C:/one/runtime/taomni_cef_qa.exe")
        self.assertEqual(network_sid(path), network_sid(path))
        self.assertNotEqual(network_sid(path), network_sid(Path("C:/two/runtime/taomni_cef_qa.exe")))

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
