"""Error paths keep both diagnostics and still request platform restoration."""
from contextlib import contextmanager
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from package_qa import Package, guarded_cleanup, installed
from candidate import WORK
from probe import platform_trust, run


class ExternalTrustTests(unittest.TestCase):
    def setUp(self):
        self.pin = "BC" * 32
        self.payload = Package(Path("temporary"), "key", "digest",
                               {"signing": {"certificateSha256": self.pin}})
        self.receipt = {}
        self.ready = "READY " + self.pin
        self.restored = "RESTORED " + self.pin

    def scope(self):
        return platform_trust(self.payload, [Path("a"), Path("b")], self.receipt)

    def test_registration_diagnostic_cannot_be_combined_with_content_launches(self):
        with patch("probe.installed") as install:
            for modes in (["registered-deny", "window"], ["host-window", "registered-deny"],
                          ["registered-deny", "registered-deny"]):
                with self.assertRaisesRegex(ValueError, "separate deny-only"):
                    run(WORK / "candidate-test", "unused", modes, controller_sha256="unused")
            install.assert_not_called()

    def test_installation_comparison_is_one_copy_and_needs_a_distinct_operator_receipt(self):
        with patch("probe.installed") as install:
            for modes in (["install-window", "window"], ["install-window"] * 2):
                with self.assertRaisesRegex(ValueError, "single installation"):
                    run(WORK / "candidate-test", "unused", modes, controller_sha256="unused")
            install.assert_not_called()
        self.receipt["modes"] = ["install-window"]
        for signal, allowed in [(self.ready, False), ("READY-INSTALL " + self.pin, True)]:
            with patch("builtins.input", side_effect=[signal, self.restored]), \
                    patch("probe.verify_for_launch") as live, patch("probe.verify_active"):
                if allowed:
                    with platform_trust(self.payload, [Path("a")], self.receipt):
                        live.assert_called_once()
                else:
                    with self.assertRaisesRegex(ValueError, "authorization"):
                        with platform_trust(self.payload, [Path("a")], self.receipt):
                            self.fail("unexpected launch")
                    live.assert_not_called()
                self.assertTrue(self.receipt["platform"]["restored"])

    def test_profile_and_offscreen_require_their_own_exact_scope(self):
        for mode in ("install-profile", "install-osr", "install-workbench"):
            self.receipt["modes"] = [mode]
            for action in ("READY-INSTALL ", "READY-" + mode.upper() + " "):
                with patch("builtins.input", side_effect=[action + self.pin, self.restored]), \
                        patch("probe.verify_for_launch") as verify, patch("probe.verify_active"):
                    if action == "READY-INSTALL ":
                        with self.assertRaisesRegex(ValueError, "authorization"):
                            with platform_trust(self.payload, [Path("runtime")], self.receipt):
                                self.fail("incomplete scope")
                        verify.assert_not_called()
                    else:
                        with platform_trust(self.payload, [Path("runtime")], self.receipt):
                            verify.assert_called_once()

    def test_signals_do_not_replace_platform_checks(self):
        with patch("builtins.input", side_effect=[self.ready, self.restored]), \
                patch("probe.verify_for_launch") as live, patch("probe.verify_active") as restored:
            with self.scope():
                self.assertEqual(live.call_count, 2)
                restored.assert_not_called()
                self.assertTrue(self.receipt["platform"]["trusted"])
                self.assertFalse(self.receipt["platform"]["restored"])
            restored.assert_called_once_with(self.payload)
            self.assertTrue(self.receipt["platform"]["restored"])

    def test_mismatched_pin_cannot_start_a_single_process(self):
        with patch("builtins.input", side_effect=["READY other", self.restored]), \
                patch("probe.verify_for_launch") as live, patch("probe.verify_active") as restored:
            with self.assertRaisesRegex(ValueError, "authorization"):
                with self.scope():
                    self.fail("unexpected launch")
            live.assert_not_called()
            restored.assert_called_once_with(self.payload)

    def test_platform_rejection_takes_precedence_over_ready(self):
        with patch("builtins.input", side_effect=[self.ready, self.restored]), \
                patch("probe.verify_for_launch", side_effect=ValueError("untrusted")), \
                patch("probe.verify_active") as restored:
            with self.assertRaisesRegex(ValueError, "untrusted"):
                with self.scope():
                    self.fail("unexpected launch")
            restored.assert_called_once_with(self.payload)
            self.assertFalse(self.receipt["platform"]["trusted"])
            self.assertTrue(self.receipt["platform"]["restored"])

    def test_restored_message_cannot_mask_a_persistent_trust_change(self):
        with patch("builtins.input", side_effect=[self.ready, self.restored]), \
                patch("probe.verify_for_launch"), \
                patch("probe.verify_active", side_effect=ValueError("still trusted")):
            with self.assertRaises(ExceptionGroup) as error:
                with self.scope():
                    raise RuntimeError("bootstrap crashed")
            self.assertEqual([str(e) for e in error.exception.exceptions],
                             ["bootstrap crashed", "still trusted"])
            self.assertFalse(self.receipt["platform"]["restored"])

    def test_missing_restoration_ack_is_not_success(self):
        with patch("builtins.input", side_effect=[self.ready, EOFError()]), \
                patch("probe.verify_for_launch"), patch("probe.verify_active"):
            with self.assertRaises(EOFError):
                with self.scope():
                    pass
            self.assertFalse(self.receipt["platform"]["restored"])

    def test_wrong_restoration_identity_cannot_create_a_positive_receipt(self):
        with patch("builtins.input", side_effect=[self.ready, "RESTORED other"]), \
                patch("probe.verify_for_launch"), patch("probe.verify_active") as verify:
            with self.assertRaisesRegex(ValueError, "independent restoration"):
                with self.scope():
                    pass
            verify.assert_called_once_with(self.payload)
            self.assertFalse(self.receipt["platform"]["restored"])


class CleanupTests(unittest.TestCase):
    def test_user_interrupt_still_runs_cleanup(self):
        cleaned = []
        with self.assertRaises(KeyboardInterrupt):
            with guarded_cleanup("cleanup", lambda: cleaned.append(True)):
                raise KeyboardInterrupt()
        self.assertEqual(cleaned, [True])

    def test_refusal_and_uninstall_failures_are_distinct_and_cleanup_is_recorded(self):
        @contextmanager
        def temp():
            with tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                (root / "test.taomni-plugin").write_bytes(b"qa")
                (root / "test.minisig").write_text("fixture", "utf-8")
                yield root

        def fake_package(_, record, root, *, signer):
            self.assertIsNone(signer)
            return Package(root, "key", "digest", record)

        with tempfile.TemporaryDirectory() as directory, \
                patch("package_qa.read_candidate", return_value={}), \
                patch("package_qa.check_rejections", return_value={}), \
                patch("package_qa.disposable_root", temp), \
                patch("package_qa.make_package", fake_package), \
                patch("package_qa.installer", side_effect=[0.5, OSError("uninstall")]), \
                patch("package_qa.verify_active"):
            output = Path(directory)
            with self.assertRaises(ExceptionGroup) as error:
                with installed(output, "receipt", output) as package:
                    pending = json.loads((output / "package.json").read_bytes())
                    self.assertEqual(pending["temporaryName"], package.root.name)
                    self.assertEqual(pending["phase"], "installed")
                    self.assertEqual(pending["signingPublicKey"], "key")
                    self.assertTrue(pending["reopened"])
                    self.assertFalse(pending["cleaned"] or pending["removed"])
                    self.assertFalse((output / "package.partial").exists())
                    raise RuntimeError("probe")
            self.assertEqual([str(e) for e in error.exception.exceptions], ["probe", "uninstall"])
            receipt = json.loads((output / "package.json").read_bytes())
            self.assertEqual(receipt["phase"], "finalized")
            self.assertTrue(receipt["cleaned"])
            self.assertTrue(receipt["reopened"])
            self.assertFalse(receipt["removed"])


if __name__ == "__main__":
    unittest.main()
