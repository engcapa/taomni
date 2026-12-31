"""An original SDK comparison cannot enter the signed candidate pipeline."""
import json
from pathlib import Path
import tempfile
import unittest
import sys
from unittest.mock import patch

import candidate
from sdk_blank import check_images, installation_comparison, run


class SdkBlankTests(unittest.TestCase):
    def test_original_sdk_comparisons_require_separate_approvals(self):
        with patch("sdk_blank.build") as build:
            for mode in ("registered-deny", "registered-network", "network-appcontainer", "network-service-only",
                         "install-profile", "install-osr", "install-workbench"):
                with self.assertRaises(ValueError):
                    run(Path(), candidate.VERSION, mode=mode)
            for mode in ("install-profile", "install-osr", "install-workbench", "host-window",
                         "network-ac-osr", "network-ac-d3d11"):
                with self.assertRaises(ValueError):
                    run(Path(), candidate.VERSION, mode=mode, installation_rx=True)
            with self.assertRaises(ValueError):
                run(Path(), candidate.VERSION, mode="deny", installation_rx=True, approved_empty_dirs=True)
            with self.assertRaisesRegex(ValueError, "two empty startup directories"):
                run(Path(), candidate.VERSION, mode="network-ac-osr", serial_rx=True)
            build.assert_not_called()

    def test_serial_approval_cannot_enable_other_modes_or_reuse_single_copy_consent(self):
        with patch("sdk_blank.build") as build:
            for mode in ("registered-network", "network-service-only", "deny", "install-osr"):
                with self.assertRaisesRegex(ValueError, "serial approval"):
                    run(Path(), candidate.VERSION, mode=mode, serial_rx=True)
            with self.assertRaisesRegex(ValueError, "serial approval"):
                run(Path(), candidate.VERSION, mode="network-appcontainer", serial_rx=True,
                    installation_rx=True)
            with self.assertRaisesRegex(ValueError, "requires CEF 158"):
                run(Path(), candidate.COMPARISON, mode="network-appcontainer", serial_rx=True)
            build.assert_not_called()

    def test_installation_comparison_refuses_the_other_sdk_before_build(self):
        with patch("sdk_blank.build") as build, self.assertRaisesRegex(ValueError, "requires CEF 158"):
            run(Path(), candidate.COMPARISON, installation_rx=True)
        build.assert_not_called()

    @unittest.skipUnless(sys.platform == "win32", "Windows runtime path policy")
    def test_installation_comparison_cannot_modify_an_arbitrary_directory(self):
        with tempfile.TemporaryDirectory() as tmp, patch("sdk_blank.subprocess.run") as modify:
            with self.assertRaises(ValueError):
                installation_comparison(None, Path(tmp).resolve(), {})
            modify.assert_not_called()

    def test_requires_exact_unsigned_sdk_and_preserved_vendor_signature(self):
        expected = {**dict.fromkeys(candidate.QA_IMAGES, "NotSigned"), candidate.VENDOR: "Microsoft"}
        check_images(expected)
        for name in expected:
            with self.subTest(name=name):
                for changed in ({key: value for key, value in expected.items() if key != name},
                                {**expected, name: "UnknownError"}, {**expected, name: "Valid"}):
                    with self.assertRaises(ValueError):
                        check_images(changed)
        for changes in ({candidate.VENDOR: "NotSigned"}, {"other.exe": "NotSigned"}):
            with self.assertRaises(ValueError):
                check_images({**expected, **changes})

    def test_original_sdk_receipt_has_no_authority_for_signed_probe(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            output = root / "sdk-blank"
            output.mkdir()
            receipt = output / "build.json"
            receipt.write_text(json.dumps({
                "platform": "windows-x86_64", "cef": candidate.VERSION,
                "distributionSha256": candidate.WINDOWS_SDK[candidate.VERSION].digest,
                "purpose": "sdk-blank-only", "releaseEligible": False, "inventory": {},
            }), encoding="utf8")
            with patch.object(candidate, "WORK", root), patch.object(candidate, "authenticode") as auth:
                with self.assertRaisesRegex(ValueError, "signed candidate"):
                    candidate.read_candidate(output, candidate.file_digest(receipt))
                auth.assert_not_called()
