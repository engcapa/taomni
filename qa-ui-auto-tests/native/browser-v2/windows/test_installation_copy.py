"""Installation access is narrower than granting a package directory."""
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

if sys.platform == "win32":
    import installation_copy as copy
    from candidate import EXE
    from loader_install import INSTALL_SID
    from network_sandbox import READ_EXECUTE


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class InstallationCopyTests(unittest.TestCase):
    def test_unreviewed_public_names_never_reach_an_acl_operation(self):
        for names in ([EXE], [f"locales/{i}.pak" for i in range(236)] + ["profile/Local State"]):
            with patch.object(copy, "validate_runtime"), patch.object(copy, "inventory", return_value=names), \
                    patch.object(copy, "verify_for_launch") as verify, \
                    patch("installation_copy.subprocess.run") as apply:
                with self.assertRaisesRegex(ValueError, "public code inventory"):
                    copy.authorize_installation_copy(None, Path("runtime"))
                verify.assert_not_called()
                apply.assert_not_called()

    def test_failed_location_trust_or_acl_readback_never_reaches_a_write(self):
        with patch("installation_copy.subprocess.run") as apply:
            with self.assertRaises(ValueError):
                copy.authorize_installation_copy(None, Path("versions"))
            with patch.object(copy, "validate_runtime"), patch.object(copy, "public_files", return_value=[EXE]), \
                    patch.object(copy, "verify_for_launch", side_effect=ValueError("signature")) as verify, \
                    patch.object(copy, "check_permissions", side_effect=ValueError("pre-existing")) as acl:
                with self.assertRaisesRegex(ValueError, "signature"):
                    copy.authorize_installation_copy(None, Path("runtime"))
                acl.assert_not_called()
                verify.side_effect = None
                with self.assertRaisesRegex(ValueError, "pre-existing"):
                    copy.authorize_installation_copy(None, Path("runtime"))
                apply.assert_not_called()

    def test_each_inherited_permission_must_be_exactly_read_and_execute(self):
        def grants(path, sid, *, directory):
            if sid != INSTALL_SID:
                return []
            if not directory:
                return [(0x10, READ_EXECUTE)]
            return [(0x13 if path.name == "locales" else 3, READ_EXECUTE)]

        with patch.object(copy, "validate_runtime"), patch.object(copy, "network_sid", return_value="package"), \
                patch.object(copy, "file_allow_entries", side_effect=grants) as entries, \
                patch.object(copy, "inherited_rx", return_value=True):
            copy.check_permissions(Path("runtime"), [EXE], applied=True)
            with self.assertRaisesRegex(ValueError, "installation permission"):
                copy.check_permissions(Path("runtime"), [EXE], applied=False)
            for wrong in ([], [(0x10, READ_EXECUTE | 2)], [(0, READ_EXECUTE)], [(0x10, READ_EXECUTE)] * 2):
                entries.side_effect = lambda path, sid, **kwargs: (
                    wrong if sid == INSTALL_SID and path.name == EXE else grants(path, sid, **kwargs))
                with self.assertRaisesRegex(ValueError, "installation permission"):
                    copy.check_permissions(Path("runtime"), [EXE], applied=True)
            entries.side_effect = lambda *args, **kwargs: [(3, READ_EXECUTE)]
            with self.assertRaisesRegex(ValueError, "package-specific"):
                copy.check_permissions(Path("runtime"), [EXE], applied=True)

    def test_missing_low_reader_never_allows_launch_after_the_scoped_change(self):
        with patch.object(copy, "validate_runtime"), patch.object(copy, "public_files", return_value=[EXE]), \
                patch.object(copy, "verify_for_launch"), patch.object(copy, "check_permissions") as acl, \
                patch.object(copy, "compare_readers", return_value={"normal": {EXE: True}}), \
                patch.object(copy, "current_user_sid", return_value="self"), \
                patch("installation_copy.subprocess.run") as apply:
            with self.assertRaisesRegex(ValueError, "unavailable"):
                copy.authorize_installation_copy(None, Path("runtime"))
            self.assertEqual([args.kwargs for args in acl.call_args_list], [{"applied": False}, {"applied": True}])
            self.assertEqual(apply.call_args.args[0][1:], [
                "runtime", "/grant", f"*{INSTALL_SID}:(OI)(CI)(RX)", "*self:(OI)(CI)(RX)",
            ])
            self.assertEqual(apply.call_count, 1)
