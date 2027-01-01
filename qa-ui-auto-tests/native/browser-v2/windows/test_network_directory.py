"""Only mock ACL and platform operations. Never change user or profile access."""
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

if sys.platform == "win32":
    import network_directory as policy


@unittest.skipUnless(sys.platform == "win32", "Windows path semantics")
class StartupDirectoryTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        owner = Path(tmp.name).resolve()
        self.runtime = owner / "plugins/tao-browser/runtime/version"
        self.cwd = owner / ("run-" + "c" * 16)
        self.cwd.mkdir()
        self.root = self.cwd / "network-startup"
        self.dictionaries = self.root / "Dictionaries"
        self.enterContext(patch.object(policy, "validate_runtime"))
        self.enterContext(patch.object(policy, "network_sid", return_value="package"))
        self.aces = {}
        self.calls = self.enterContext(patch.object(policy.subprocess, "run"))
        self.enterContext(patch.object(policy, "file_allow_entries",
                                       side_effect=lambda path, sid, **kwargs: self.aces.get(path, [])))

        def grant(command, **kwargs):
            self.assertEqual(command[2:], ["/grant", "*package:(RX)"])
            self.aces[Path(command[1])] = [(0, policy.READ_EXECUTE)]
        self.calls.side_effect = grant

    def test_empty_folders_only_and_unchanged_profile(self):
        policy.prepare_directory(self.cwd, self.runtime)
        self.assertEqual(set(self.aces), {self.root, self.dictionaries})
        for path in (self.cwd, self.cwd / "profile", self.cwd / "profile/Local State"):
            self.aces[path] = [(0, policy.READ_EXECUTE)]
            with self.assertRaisesRegex(ValueError, "escaped"):
                policy.check_directory(self.cwd, self.runtime)
            del self.aces[path]
        (self.dictionaries / "unexpected").write_bytes(b"x")
        with self.assertRaisesRegex(ValueError, "unexpected network startup data"):
            policy.check_directory(self.cwd, self.runtime)

    def test_compact_runtime_must_match_the_same_disposable_profile_owner(self):
        code = self.cwd.parent / ("g-" + "b" * 12)
        profile = self.cwd.parent / policy.PROFILE / self.cwd.name
        profile.mkdir(parents=True)
        self.assertEqual(policy.directory(profile, code), profile / "network-startup")
        with self.assertRaisesRegex(ValueError, "owner"):
            policy.prepare_directory(self.cwd, code)
        self.calls.assert_not_called()

    def test_wrong_owner_or_reused_directory_gets_no_grant(self):
        with self.assertRaisesRegex(ValueError, "owner"):
            policy.prepare_directory(self.cwd, self.runtime.parent)
        self.root.mkdir()
        with self.assertRaises(FileExistsError):
            policy.prepare_directory(self.cwd, self.runtime)
        self.calls.assert_not_called()

    def test_inheritable_and_writable_grants_fail(self):
        policy.prepare_directory(self.cwd, self.runtime)
        for flags, mask in ((3, policy.READ_EXECUTE), (0, policy.READ_EXECUTE | 2)):
            self.aces[self.root] = [(flags, mask)]
            with self.assertRaisesRegex(ValueError, "access"):
                policy.check_directory(self.cwd, self.runtime)
