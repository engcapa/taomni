import importlib.util
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[4]
SPEC = importlib.util.spec_from_file_location(
    "qa_wait_artifact", ROOT / ".github/actions/qa-wait-artifact/wait_artifact.py")
assert SPEC is not None and SPEC.loader is not None
wait_artifact = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(wait_artifact)


class WaitArtifactTests(unittest.TestCase):
    def test_derives_signed_module_and_runtime_producers_from_artifact_names(self):
        cases = {
            "qa-modular-package-linux-x86_64-abc123-mail": "signed-mail / ",
            "qa-modular-package-darwin-aarch64-abc123-taoffice-pdf": "signed-taoffice-pdf / ",
            "qa-modular-package-windows-x86_64-123-mfa": "signed-mfa-windows / ",
            "qa-modular-package-linux-x86_64-abc123-rdp-server": "signed-rdp-server-linux / ",
            "qa-modular-package-linux-x86_64-abc123": "signed-modular-packages / ",
            "runtime-native-build-windows-x64-release-abc123": "build-windows / ",
            "selection-abc123": None,
        }
        for name, expected in cases.items():
            with self.subTest(name=name):
                self.assertEqual(wait_artifact.producing_job_prefix(name), expected)

    def test_classifies_ready_wait_and_fast_fail_states(self):
        name = "qa-modular-package-linux-x86_64-key-mail"
        self.assertEqual(wait_artifact.classify(name, [(name, False)], []), "ready")
        self.assertEqual(wait_artifact.classify(name, [], [("signed-mail / Build", "in_progress", "")]), "wait")
        failed = wait_artifact.classify(
            name, [], [("signed-mail / Build unsigned mail (linux-x86_64)", "completed", "cancelled")])
        self.assertIn("cancelled", failed)
        missing = wait_artifact.classify(
            name, [], [("signed-mail / Build unsigned mail (linux-x86_64)", "completed", "success")])
        self.assertIn("without producing", missing)
        # An unrelated failed module must not fail a shard waiting on another one.
        unrelated = [("signed-screenshot / Build unsigned screenshot (darwin-aarch64)", "completed", "cancelled")]
        self.assertEqual(wait_artifact.classify(name, [], unrelated), "wait")


if __name__ == "__main__":
    unittest.main()
