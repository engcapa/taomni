"""No pre-existing profile, live Job or unusual path can trigger deletion."""
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

if sys.platform == "win32":
    from candidate import EXE
    from network_profile import network_profile, verify_folder
    from network_sandbox import network_name, network_sid


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class ProfileTests(unittest.TestCase):
    def setUp(self):
        self.runtime = Path.cwd()
        self.sid = network_sid(self.runtime / EXE)
        self.before = {"registered": False, "folder": False}
        self.record = {"expectedNetworkSid": self.sid, "remainingAfterCleanup": []}

    def test_wrong_owner_and_unrelated_sid_do_not_touch_user_profiles(self):
        with patch("network_profile.remove_profile") as remove:
            with self.assertRaisesRegex(ValueError, "isolated"):
                with network_profile(self.runtime, self.record):
                    self.fail("unauthorized launch")
            self.record["expectedNetworkSid"] = "another"
            with patch("network_profile.validate_runtime"), self.assertRaisesRegex(ValueError, "identity"):
                with network_profile(self.runtime, self.record):
                    self.fail("wrong SID")
            remove.assert_not_called()

    def test_existing_container_or_files_must_survive_without_a_client_launch(self):
        for part in self.before:
            with patch("network_profile.validate_runtime"), \
                    patch("network_profile.observe", return_value={**self.before, part: True}), \
                    patch("network_profile.remove_profile") as remove:
                with self.assertRaisesRegex(ValueError, "pre-existing"):
                    with network_profile(self.runtime, self.record):
                        self.fail("profile is not disposable")
                remove.assert_not_called()

    def test_unchanged_environment_requires_no_cleanup(self):
        with patch("network_profile.validate_runtime"), \
                patch("network_profile.observe", return_value=self.before), \
                patch("network_profile.remove_profile") as remove:
            with network_profile(self.runtime, self.record):
                pass
            remove.assert_not_called()
        self.assertTrue(self.record["appContainerLifecycle"]["restored"])

    def test_creation_is_bound_to_exact_runtime_and_cleanup_is_rechecked(self):
        created = {"registered": True, "folder": True}
        with patch("network_profile.validate_runtime"), \
                patch("network_profile.observe", side_effect=[self.before, created, self.before]), \
                patch("network_profile.remove_profile", return_value=0) as remove, \
                patch("network_profile.verify_folder") as verify:
            with self.assertRaisesRegex(RuntimeError, "client"):
                with network_profile(self.runtime, self.record):
                    raise RuntimeError("client")
            remove.assert_called_once_with(network_name(self.runtime / EXE))
            verify.assert_called_once()
        self.assertTrue(self.record["appContainerLifecycle"]["restored"])

    def test_unconfirmed_job_never_triggers_cleanup(self):
        self.record["remainingAfterCleanup"] = [301]
        with patch("network_profile.validate_runtime"), \
                patch("network_profile.observe", return_value=self.before), \
                patch("network_profile.remove_profile") as remove:
            with self.assertRaisesRegex(ValueError, "Job cleanup"):
                with network_profile(self.runtime, self.record):
                    pass
            remove.assert_not_called()

    def test_even_a_successful_api_response_cannot_hide_a_persistent_registration(self):
        created = {"registered": True, "folder": False}
        with patch("network_profile.validate_runtime"), \
                patch("network_profile.observe", side_effect=[self.before, created, created]), \
                patch("network_profile.remove_profile", return_value=0):
            with self.assertRaises(ExceptionGroup) as errors:
                with network_profile(self.runtime, self.record):
                    raise RuntimeError("engine failure")
            self.assertIn("engine failure", str(errors.exception.exceptions[0]))
            self.assertIn("not removed", str(errors.exception.exceptions[1]))
        self.assertFalse(self.record["appContainerLifecycle"]["restored"])

    def test_shared_profile_file_is_rejected_before_the_platform_call(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory).resolve()
            file = folder / "data"
            file.touch()
            verify_folder(folder)
            alias = folder / "alias"
            alias.hardlink_to(file)
            with self.assertRaisesRegex(ValueError, "shared network"):
                verify_folder(folder)

    def test_unique_empty_profile_is_observed_before_launch_and_removed_after_failure(self):
        created = {"registered": True, "folder": True}
        def create(name, display, description, capabilities, count, result):
            self.assertEqual((name, capabilities, count), (network_name(self.runtime / EXE), None, 0))
            result._obj.value = 14
            return 0

        with patch("network_profile.validate_runtime"), \
                patch("network_profile.create_profile", side_effect=create) as prepare, \
                patch("network_profile.display_sid", return_value=self.sid), \
                patch("network_profile.free_sid") as free, patch("network_profile.verify_folder"), \
                patch("network_profile.observe", side_effect=[self.before, created, created, self.before]), \
                patch("network_profile.remove_profile", return_value=0) as remove:
            with self.assertRaisesRegex(RuntimeError, "probe"):
                with network_profile(self.runtime, self.record, precreate=True):
                    self.assertEqual(self.record["appContainerLifecycle"]["beforeProcess"], created)
                    raise RuntimeError("probe")
            prepare.assert_called_once()
            free.assert_called_once()
            remove.assert_called_once_with(network_name(self.runtime / EXE))
        self.assertTrue(self.record["appContainerLifecycle"]["restored"])

    def test_a_racing_existing_registration_never_becomes_our_cleanup_target(self):
        created = {"registered": True, "folder": True}
        with patch("network_profile.validate_runtime"), \
                patch("network_profile.observe", side_effect=[self.before, created]), \
                patch("network_profile.create_profile", return_value=-2147024713), \
                patch("network_profile.remove_profile") as remove:
            with self.assertRaisesRegex(ValueError, "creation failed"):
                with network_profile(self.runtime, self.record, precreate=True):
                    self.fail("a pre-existing registration cannot launch a process")
            remove.assert_not_called()
        self.assertFalse(self.record["appContainerLifecycle"]["restored"])

    def test_missing_registration_evidence_retires_only_a_confirmed_creation(self):
        def create(*args):
            args[-1]._obj.value = 14
            return 0

        partial = {"registered": True, "folder": False}
        self.record.pop("remainingAfterCleanup")
        with patch("network_profile.validate_runtime"), \
                patch("network_profile.observe", side_effect=[self.before, partial, partial, self.before]), \
                patch("network_profile.display_sid", return_value=self.sid), patch("network_profile.free_sid"), \
                patch("network_profile.create_profile", side_effect=create), \
                patch("network_profile.remove_profile", return_value=0) as remove:
            with self.assertRaisesRegex(ValueError, "incomplete"):
                with network_profile(self.runtime, self.record, precreate=True):
                    self.fail("incomplete profile")
            remove.assert_called_once_with(network_name(self.runtime / EXE))
        self.assertTrue(self.record["appContainerLifecycle"]["restored"])


if __name__ == "__main__":
    unittest.main()
